## Socket transport: turns a connected TCP socket into the `Transport` the
## handshake expects, then into an encrypted request/response channel.
##
## Read discipline: helpers loop until they have a complete frame.  A single
## `recv` returns only whatever the kernel has buffered, which may be half a
## frame or three frames at once; assuming otherwise is the classic source of
## "works on localhost, breaks over the internet" bugs.  Since the client is
## expected to be on a different network, partial reads are the normal case.

import std/net
import ./connector_crypto
import ./connector_framing
import ./connector_protocol
import ./connector_handshake
import ./connector_commands

type
  ChannelError* = object of CatchableError

  WireState* = ref object
    ## Shared mutable state for a connection.  Held behind a `ref` so the
    ## closure procs below mutate the *same* framer; Nim copies value types
    ## into closures, which would silently fork the buffer.
    socket*: Socket
    framer*: Framer
    session*: Session
    hasSession*: bool

proc fail(msg: string) {.noreturn.} =
  raise newException(ChannelError, msg)

proc newWireState*(socket: Socket): WireState =
  ## State for a connection that has not handshaken yet.
  WireState(socket: socket, framer: newFramer(), hasSession: false)

proc rawRecv(state: WireState): string =
  ## One socket read.  An empty string means the peer closed.
  ##
  ## The socket must be unbuffered: `net.recv(socket, size)` on a *buffered*
  ## socket keeps reading until it has `size` bytes, so `recv(65536)` would
  ## block until the peer happened to send 64 KiB -- which during a handshake
  ## means deadlock, since the peer is waiting for us.  `newSocket(buffered =
  ## false)` makes it return whatever the kernel has available.
  state.socket.recv(65536)

# --------------------------------------------------------------------------
# buffered transport (used during the handshake)
# --------------------------------------------------------------------------

proc makeTransport*(state: WireState): Transport =
  Transport(
    sendFn: proc(data: string) =
      if data.len > DefaultMaxFrameLen:
        fail("outgoing handshake message exceeds frame limit")
      state.socket.send(encodeFrame(data)),
    recvFn: proc(): string =
      while true:
        let (ready, payload) = state.framer.nextFrame()
        if ready:
          return payload
        let chunk = rawRecv(state)
        if chunk.len == 0:
          fail("peer closed the connection during the handshake")
        state.framer.feed(chunk)
  )

proc setSession*(state: WireState, session: Session) =
  state.session = session
  state.hasSession = true

# --------------------------------------------------------------------------
# encrypted session
# --------------------------------------------------------------------------

type
  Connection* = ref object
    ## A live, authenticated, encrypted connection.
    state*: WireState
    requestCounter*: uint32

proc openConnection*(state: WireState, session: Session): Connection =
  ## Continues an existing wire state as an encrypted connection.
  ##
  ## This is the form the handshake path must use: the framer may already hold
  ## bytes that arrived in the same TCP segment as the last handshake frame, and
  ## building a fresh `WireState` here would silently discard them, leaving both
  ## sides disagreeing about where the first record starts.
  state.setSession(session)
  Connection(state: state, requestCounter: 0)

proc openConnection*(socket: Socket, session: Session): Connection =
  ## Convenience form for callers that have no buffered state to preserve.
  openConnection(newWireState(socket), session)

proc recvRecord(conn: Connection): string =
  ## Next complete frame payload from the wire, blocking as needed.
  ##
  ## An empty string is returned only for an empty *frame*, so EOF must be
  ## signalled by an exception rather than by length zero.
  while true:
    let (ready, payload) = conn.state.framer.nextFrame()
    if ready:
      return payload
    let chunk = rawRecv(conn.state)
    if chunk.len == 0:
      fail("peer closed the connection")
    conn.state.framer.feed(chunk)

proc exchange*(conn: Connection, command: string,
               args: seq[string]): CommandResult =
  ## Sends one encrypted request and waits for its encrypted response.
  ##
  ## The request id is checked against the reply, so a mismatched or replayed
  ## response is rejected rather than returned as if it belonged to this call.
  conn.requestCounter = conn.requestCounter + 1
  let requestId = conn.requestCounter

  let request = encodeRequest(command, args, requestId)
  conn.state.socket.send(
    encodeFrame(encryptRecord(conn.state.session, 'Q', request)))

  let payload = recvRecord(conn)
  let (kind, plaintext) = decryptRecord(conn.state.session, payload)
  if kind != 'A':
    fail("unexpected record type: " & $kind)
  let (gotId, ok, text) = decodeResponse(plaintext)
  if gotId != requestId:
    fail("response id " & $gotId & " does not match request " & $requestId)
  CommandResult(ok: ok, text: text)

proc serveRequests*(state: WireState, session: Session,
                    onRequest: proc(command: string, args: seq[string],
                                    peerKey: string): CommandResult {.gcsafe.},
                    onLog: proc(message: string) {.gcsafe.}) {.gcsafe.} =
  ## Server-side request loop for one connection.
  ##
  ## Takes the `WireState` created before the handshake, so bytes that arrived
  ## in the same TCP segment as the client's final handshake message are not
  ## lost.
  ##
  ## Runs until the peer closes or violates the protocol.  A protocol violation
  ## tears the connection down: once a peer has sent a malformed or
  ## unauthenticated record there is no safe way to resynchronise the stream.
  state.setSession(session)
  let conn = Connection(state: state, requestCounter: 0)
  let socket = state.socket
  while true:
    var payload: string
    try:
      payload = recvRecord(conn)
    except CatchableError:
      return  # normal EOF or reset

    var kind: char
    var plaintext: string
    try:
      (kind, plaintext) = decryptRecord(conn.state.session, payload)
    except CatchableError as exc:
      onLog("rejected record from " & toHex(session.peerPublicKey)[0 .. 15] &
            ": " & exc.msg)
      return

    if kind == 'C':
      return  # orderly shutdown
    if kind != 'Q':
      onLog("unexpected record type '" & $kind & "'; closing")
      return

    var requestId: uint32
    var command: string
    var args: seq[string]
    try:
      (requestId, command, args) = decodeRequest(plaintext)
    except CatchableError as exc:
      onLog("malformed request: " & exc.msg)
      return

    # A handler rejects a bad argument by raising `CommandError`, which is a
    # caller mistake and must come back as an ordinary error response. Catching
    # it here rather than in each handler is what keeps the promise in
    # `connector_commands`: one malformed command does not cost the client its
    # connection.
    #
    # Any other exception is a genuine fault in the arbiter (an unavailable
    # dependency, a failed HTTP fetch). It is reported as an error response
    # rather than propagated, because this runs on a worker thread and letting
    # it escape would tear down the whole process over one failing command. The
    # message is passed through so the failure stays visible to the operator
    # instead of being flattened into a generic "internal error".
    var result: CommandResult
    try:
      result = onRequest(command, args, session.peerPublicKey)
    except CommandError as exc:
      result = CommandResult(ok: false, text: exc.msg)
    except CatchableError as exc:
      onLog("handler fault in '" & command & "': " & exc.msg)
      result = CommandResult(ok: false, text: command & " failed: " & exc.msg)
    except Defect as exc:
      # A defect is a bug, not a bad input, but it still must not take the
      # listener down with it.
      onLog("handler defect in '" & command & "': " & exc.msg)
      result = CommandResult(ok: false, text: command & " failed: internal defect")

    let record =
      encryptRecord(conn.state.session, 'A', encodeResponse(requestId, result))
    socket.send(encodeFrame(record))

proc closeGracefully*(conn: Connection) =
  ## Best-effort encrypted close so the server can distinguish an orderly
  ## shutdown from a dropped connection in its logs.
  try:
    let record = encryptRecord(conn.state.session, 'C', "")
    conn.state.socket.send(encodeFrame(record))
  except CatchableError:
    discard

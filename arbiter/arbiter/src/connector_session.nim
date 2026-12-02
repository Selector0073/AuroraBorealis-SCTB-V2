## Per-connection session handling and worker bookkeeping.
##
## Splitting this out of `connector.nim` keeps the dispatch table readable: that
## file describes *what* a client may ask for, this one describes *how* a
## connection is accepted, authenticated and drained.
##
## ## Why threads, and why they are owned by a heap object
##
## Each connection gets its own thread so a slow handshake cannot delay other
## clients.  `createThread` passes `addr(t)` to the new thread, which reads it
## asynchronously — so the `Thread` handle must not live in the accept loop's
## stack frame.  `Worker` is a `ref` that owns the handle, and workers are
## pruned only once their thread has exited, so the address stays valid for
## exactly as long as it is needed.

import std/[net, posix, strutils, locks, times, monotimes]

import ./connector_channel
import ./connector_commands
import ./connector_crypto as crenc
import ./connector_handshake
import ./connector_protocol

type
  SessionBox* = ref object
    ## One accepted connection awaiting handshake.  Heap-allocated because the
    ## worker outlives the accept loop iteration that created it.
    socket*: Socket
    peer*: string

  Worker = ref object
    thread: Thread[Job]
    finished: bool
    reaper: Reaper

  Reaper = ref object
    lock: Lock
    active: int
    workers: seq[Worker]

  RequestHandler* = proc(command: string, args: seq[string],
                         peerKey: string): CommandResult {.gcsafe.}

  WorkerPool = ref object
    reaper: Reaper
    identity: Identity
    allowed: seq[string]
    verbose: bool
    handshakeTimeoutMs: int
    handler: RequestHandler

  Job = tuple[pool: WorkerPool, session: SessionBox, worker: Worker]

var
  poolLock: Lock
  pool {.guard: poolLock.}: WorkerPool
  uptimeEpoch: float

proc initSessionSupport*() =
  ## Prepares the global worker pool and records the start time.
  initLock(poolLock)
  withLock poolLock:
    if pool.isNil:
      pool = WorkerPool(reaper: Reaper())
      initLock(pool.reaper.lock)
  uptimeEpoch = epochTime()

proc uptimeSeconds*(): int64 =
  ## Seconds since `initSessionSupport`.
  if uptimeEpoch == 0.0:
    return 0
  result = int64(epochTime() - uptimeEpoch)

proc reportTo(verbose: bool, message: string) {.gcsafe.} =
  ## Timestamped stderr logging.  Stdout stays clean so the process can run
  ## under a supervisor that parses it.
  let stamp = getTime().utc.format("yyyy-MM-dd' 'HH:mm:ss'Z'")
  if verbose or message.len > 0:
    stderr.writeLine("[" & stamp & "] " & message)

proc setRecvTimeout(socket: Socket, milliseconds: int) {.gcsafe.} =
  ## std/net has no receive-timeout option, so `SO_RCVTIMEO` is set directly.
  ## Without it a peer that completes the TCP handshake and then goes silent
  ## holds a thread and a slot indefinitely — a trivial denial of service.
  var tv = Timeval(tv_sec: posix.Time(milliseconds div 1000),
                   tv_usec: Suseconds((milliseconds mod 1000) * 1000))
  if setsockopt(socket.getFd(), cint(SOL_SOCKET), cint(SO_RCVTIMEO),
                addr tv, SockLen(sizeof(tv))) != 0:
    stderr.writeLine("warning: could not set receive timeout")

proc shortKey(key: string): string =
  let hex = crenc.toHex(key)
  if hex.len > 16: hex[0 .. 15] & "..." else: hex

# ---------------------------------------------------------------------------
# One connection
# ---------------------------------------------------------------------------

proc handleClient(pool: WorkerPool, session: SessionBox) {.gcsafe.} =
  ## Authenticates, then serves requests until the peer disconnects.
  let started = getMonoTime()
  let socket = session.socket
  let peer = session.peer
  try:
    setRecvTimeout(socket, pool.handshakeTimeoutMs)

    let state = newWireState(socket)
    let transport = makeTransport(state)

    let wire = serverHandshake(
      transport, pool.identity,
      proc(clientPublicKey: string): bool {.gcsafe.} =
        for allowed in pool.allowed:
          if constantTimeEq(allowed, clientPublicKey):
            return true
        false)

    # Only now is anything worth logging: unauthenticated probes cannot fill
    # the log.
    let clientKey = crenc.toHex(wire.peerPublicKey)
    reportTo(true, "authenticated " & peer & " as " & shortKey(wire.peerPublicKey))

    # A generous timeout after authentication: an idle interactive client is
    # fine, a hung one should not hold a thread forever.
    setRecvTimeout(socket, 3_600_000)

    serveRequests(state, wire,
      proc(command: string, args: seq[string],
           peerKey: string): CommandResult {.gcsafe.} =
        let began = getMonoTime()
        # The handler deals in text, and the raw key is binary: any byte above
        # 0x7f would make the response fail to decode as UTF-8 on the client.
        result = pool.handler(command, args, clientKey)
        if pool.verbose:
          let elapsed = (getMonoTime() - began).inMicroseconds
          reportTo(true, "  " & clientKey[0 .. 7] & " " & command &
                " (" & $args.len & " args) -> " &
                (if result.ok: "ok" else: "error") & " in " & $elapsed & "us"),
      proc(message: string) {.gcsafe.} =
        reportTo(pool.verbose, "  " & clientKey[0 .. 7] & " " & message))

    if pool.verbose:
      let seconds = (getMonoTime() - started).inMilliseconds.float / 1000
      reportTo(true, "session closed for " & shortKey(wire.peerPublicKey) &
            " after " & formatFloat(seconds, ffDecimal, 1) & "s")
  except HandshakeError as exc:
    reportTo(true, "handshake failed from " & peer & ": " & exc.msg)
  except CatchableError as exc:
    reportTo(true, "connection error from " & peer & ": " & exc.msg)
  finally:
    try:
      socket.close()
    except CatchableError:
      discard

proc handleClientThread(job: Job) {.thread.} =
  ## Last line of defence for one connection.
  ##
  ## An exception escaping a thread body terminates the process, so a single
  ## misbehaving session must be contained here. `handleClient` already reports
  ## ordinary failures; this catches the ones it does not, and always releases
  ## the worker slot so the pool cannot leak capacity.
  try:
    handleClient(job.pool, job.session)
  except CatchableError as exc:
    reportTo(true, "session aborted: " & exc.msg)
  except Defect as exc:
    reportTo(true, "session aborted by defect: " & exc.msg)
  finally:
    let reaper = job.worker.reaper
    withLock reaper.lock:
      dec reaper.active
      job.worker.finished = true

# ---------------------------------------------------------------------------
# Accepting connections
# ---------------------------------------------------------------------------

proc newWorkerPool*(identity: Identity, allowed: seq[string],
                    handler: RequestHandler, verbose = false,
                    handshakeTimeoutMs = 10_000) =
  ## Installs the configuration every worker thread will read.  Called once
  ## before the accept loop starts.
  initSessionSupport()
  withLock poolLock:
    pool.identity = identity
    pool.allowed = allowed
    pool.verbose = verbose
    pool.handshakeTimeoutMs = handshakeTimeoutMs
    pool.handler = handler

proc activeConnections*(): int =
  withLock poolLock:
    if pool.isNil or pool.reaper.isNil: return 0
    withLock pool.reaper.lock:
      result = pool.reaper.active

proc acceptSession*(socket: Socket, peer: string, maxConnections: int): bool =
  ## Hands one accepted socket to a worker thread.
  ##
  ## Returns false when the concurrency limit is already reached, in which case
  ## the caller should close the socket.  The counter is incremented before the
  ## thread is spawned and decremented by the worker on exit, so an accept flood
  ## is refused rather than allowed to allocate unbounded threads.
  withLock poolLock:
    if pool.isNil:
      return false
    let reaper = pool.reaper

    var accepted = false
    withLock reaper.lock:
      if reaper.active < maxConnections:
        inc reaper.active
        accepted = true
    if not accepted:
      return false

    let session = SessionBox(socket: socket, peer: peer)
    let worker = Worker(reaper: reaper)
    let job: Job = (pool: pool, session: session, worker: worker)
    createThread(worker.thread, handleClientThread, job)
    withLock reaper.lock:
      reaper.workers.add worker

    # Join threads that have already exited so the list stays small.  Joining a
    # finished thread does not block.
    var live: seq[Worker]
    withLock reaper.lock:
      for w in reaper.workers:
        if w.finished:
          if w.thread.running:
            joinThread(w.thread)
        else:
          live.add w
      reaper.workers = live
    result = true

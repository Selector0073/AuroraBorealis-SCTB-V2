## Length-prefixed record framing over a TCP stream.
##
## Every message on the wire is `u32 big-endian length || payload`.  TCP is a
## byte stream, so a single `recv` may return half a record or three of them;
## `Framer` accumulates bytes and hands back complete payloads.
##
## The length prefix is attacker-controlled until the handshake completes, so
## `maxFrameLen` is enforced *before* any buffer is sized from it.  Without that
## check a peer could announce a 4 GiB frame and exhaust server memory.


type
  FrameError* = object of CatchableError

  Framer* = object
    buffer*: string      ## bytes received but not yet consumed
    cursor*: int         ## read offset into `buffer`
    maxFrameLen*: int    ## largest payload we will accept
    closed*: bool        ## peer reached EOF

const
  HeaderLen* = 4
  DefaultMaxFrameLen* = 8 * 1024 * 1024

proc newFramer*(maxFrameLen = DefaultMaxFrameLen): Framer =
  ## Creates a framer.  `maxFrameLen` also bounds how much memory a stalled or
  ## hostile peer can make us allocate.
  Framer(buffer: "", cursor: 0, maxFrameLen: maxFrameLen, closed: false)

proc encodeFrame*(payload: string): string =
  ## Big-endian u32 length prefix, hand-assembled.  `cast[string]` on a
  ## `array[4, byte]` compiles but segfaults, so the bytes are written directly.
  let n = uint32(payload.len)
  result = newStringOfCap(HeaderLen + payload.len)
  result.add char((n shr 24) and 0xff)
  result.add char((n shr 16) and 0xff)
  result.add char((n shr 8) and 0xff)
  result.add char(n and 0xff)
  result.add payload

proc feed*(framer: var Framer, data: string) =
  ## Appends freshly received bytes to the internal buffer.
  if data.len == 0:
    return
  # Compact before growing so the buffer cannot ratchet upward forever.
  if framer.cursor > 0:
    framer.buffer = framer.buffer[framer.cursor .. ^1]
    framer.cursor = 0
  framer.buffer.add data

proc pendingBytes*(framer: Framer): int =
  ## Bytes buffered but not yet returned as a frame.
  framer.buffer.len - framer.cursor

proc nextFrame*(framer: var Framer): tuple[ok: bool, payload: string] =
  ## Returns the next complete frame if one is buffered.
  ##
  ## `ok` is false when more bytes are needed.  Raises `FrameError` when the
  ## declared length exceeds `maxFrameLen`, which is a protocol violation and
  ## not something the caller should retry.
  if framer.pendingBytes < HeaderLen:
    return (false, "")

  let base = framer.cursor
  let declared = (uint32(ord(framer.buffer[base])) shl 24) or
                 (uint32(ord(framer.buffer[base + 1])) shl 16) or
                 (uint32(ord(framer.buffer[base + 2])) shl 8) or
                 uint32(ord(framer.buffer[base + 3]))

  if int64(declared) > int64(framer.maxFrameLen):
    raise newException(FrameError,
      "frame length " & $declared & " exceeds limit " & $framer.maxFrameLen)

  let total = HeaderLen + int(declared)
  if framer.pendingBytes < total:
    return (false, "")

  result.payload = framer.buffer[base + HeaderLen ..< base + total]
  result.ok = true
  framer.cursor += total
  if framer.cursor == framer.buffer.len:
    framer.buffer.setLen(0)
    framer.cursor = 0

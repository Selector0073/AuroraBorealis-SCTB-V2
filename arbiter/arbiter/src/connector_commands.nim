## Wire encoding for command arguments and results.
##
## ## Why not JSON
##
## The client and server must agree byte-for-byte, and the interesting part of
## this exercise is the routing, not a serialiser.  The encoding below is a tiny
## length-prefixed tuple format that is trivial to implement identically in Nim
## and Rust and impossible to get subtly wrong (no number formatting, no key
## ordering, no float representation differences).
##
## ```
##   request :=  id(u32) len(u32) command { count(u16) len(u32) value }
##   resp    :=  id(u32) ok(u8)   len(u32) text
## ```
##
## ## Dispatch
##
## `dispatch` lives in `connector.nim`: it is a single `case` over the command
## name, and each branch calls into the arbiter module it belongs to.  Errors are
## raised as `CommandError` and turned into an `ok = 0` response by the channel,
## so a caller mistake never tears the connection down.


type
  CommandError* = object of CatchableError
    ## Raised by handlers for caller mistakes (wrong arity, bad number).
    ## Always surfaced to the client as an `ok = 0` response.

  Args* = object
    ## Immutable view over a decoded argument list.
    values*: seq[string]

  CommandSpec* = object
    name*: string
    args*: string
    summary*: string

  CommandResult* = object
    ok*: bool
    text*: string

proc fail(msg: string) {.noreturn.} =
  raise newException(CommandError, msg)

# --------------------------------------------------------------------------
# Encoding
# --------------------------------------------------------------------------

proc putU16(buffer: var string, value: int) =
  buffer.add char((value shr 8) and 0xff)
  buffer.add char(value and 0xff)

proc putU32(buffer: var string, value: int) =
  buffer.add char((value shr 24) and 0xff)
  buffer.add char((value shr 16) and 0xff)
  buffer.add char((value shr 8) and 0xff)
  buffer.add char(value and 0xff)

proc readU16(data: string, index: var int): int =
  if index + 2 > data.len:
    fail("truncated argument count")
  result = (ord(data[index]) shl 8) or ord(data[index + 1])
  index += 2

proc readU32(data: string, index: var int): int =
  if index + 4 > data.len:
    fail("truncated length prefix")
  result = (ord(data[index]) shl 24) or (ord(data[index + 1]) shl 16) or
           (ord(data[index + 2]) shl 8) or ord(data[index + 3])
  index += 4

proc encodeRequest*(command: string, args: seq[string],
                    requestId: uint32 = 1): string =
  putU32(result, int(requestId))
  putU32(result, command.len)
  result.add command
  putU16(result, args.len)
  for value in args:
    putU32(result, value.len)
    result.add value

proc decodeRequest*(payload: string):
    tuple[requestId: uint32, command: string, args: seq[string]] =
  var index = 0
  let id = readU32(payload, index)
  let commandLen = readU32(payload, index)
  if commandLen < 0 or index + commandLen > payload.len:
    fail("truncated command name")
  let command = payload[index ..< index + commandLen]
  index += commandLen
  let count = readU16(payload, index)
  var args: seq[string] = @[]
  for _ in 0 ..< count:
    let valueLen = readU32(payload, index)
    if valueLen < 0 or index + valueLen > payload.len:
      fail("truncated argument value")
    args.add payload[index ..< index + valueLen]
    index += valueLen
  if index != payload.len:
    fail("trailing bytes after request")
  result = (uint32(id), command, args)

proc encodeResponse*(requestId: uint32, res: CommandResult): string =
  putU32(result, int(requestId))
  result.add char(if res.ok: 1 else: 0)
  putU32(result, res.text.len)
  result.add res.text

proc decodeResponse*(payload: string):
    tuple[requestId: uint32, ok: bool, text: string] =
  var index = 0
  let id = readU32(payload, index)
  if index >= payload.len:
    fail("truncated response status")
  let ok = ord(payload[index]) != 0
  index += 1
  let textLen = readU32(payload, index)
  if textLen < 0 or index + textLen > payload.len:
    fail("truncated response text")
  let text = payload[index ..< index + textLen]
  index += textLen
  if index != payload.len:
    fail("trailing bytes after response")
  result = (uint32(id), ok, text)

# --------------------------------------------------------------------------
# Typo suggestions
# --------------------------------------------------------------------------

proc levenshtein(a, b: string): int =
  ## Edit distance between two short command names.  Used only to suggest a
  ## correction for a typo, so the simple two-row DP is plenty.
  if a.len == 0: return b.len
  if b.len == 0: return a.len
  var previous = newSeq[int](b.len + 1)
  var current = newSeq[int](b.len + 1)
  for j in 0 .. b.len:
    previous[j] = j
  for i in 1 .. a.len:
    current[0] = i
    for j in 1 .. b.len:
      let cost = if a[i - 1] == b[j - 1]: 0 else: 1
      current[j] = min(min(current[j - 1] + 1, previous[j] + 1),
                       previous[j - 1] + cost)
    swap(previous, current)
  previous[b.len]

proc suggestFrom*(attempt: string, known: openArray[string],
                  maxDistance = 2): string =
  ## Returns the closest known name within `maxDistance` edits, or "" when the
  ## attempt is too far from anything to be worth guessing at.
  var best = maxDistance + 1
  for candidate in known:
    let distance = levenshtein(attempt, candidate)
    if distance < best:
      best = distance
      result = candidate
  if best > maxDistance:
    result = ""

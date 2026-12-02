## Long-term Ed25519 identity persistence.
##
## The identity file holds a single 32-byte seed as hex on one line.  It is the
## only long-lived secret in the system, so it is written atomically with mode
## 0600 — a world-readable identity file would let any local user impersonate
## the server (or the client) to its peer.

import std/[os, posix, strutils]
import ./connector_crypto as crenc
import ./connector_protocol

type
  IdentityError* = object of CatchableError

proc fail(msg: string) {.noreturn.} =
  raise newException(IdentityError, msg)

proc loadOrCreateIdentity*(path: string): Identity =
  ## Reads the identity at `path`, creating one if it does not exist.
  ##
  ## A malformed file is an error, never silently replaced: overwriting it would
  ## change the fingerprint and break every configured pin.
  if fileExists(path):
    var seed: string
    try:
      seed = crenc.fromHex(strip(readFile(path)))
    except CryptoError as exc:
      fail("identity file " & path & " is not valid hex: " & exc.msg)
    if seed.len != KeyLen:
      fail("identity file " & path & " must contain 32 bytes, got " &
           $seed.len)
    result.privateKey = seed
    result.publicKey = ed25519PublicFromPrivate(seed)
    # Loudly report a permissive mode instead of failing: the file may predate
    # this check and the operator still needs to be able to restart.
    let risky = {fpGroupRead, fpOthersRead, fpGroupWrite,
                 fpOthersWrite} * getFilePermissions(path)
    if risky != {}:
      stderr.writeLine("warning: " & path &
                       " is readable by other users; run: chmod 600 " & path)
    return

  let pair = ed25519Keypair()
  result = Identity(publicKey: pair.publicKey, privateKey: pair.privateKey)

  # Write to a temp file then rename, so an interrupted write cannot leave a
  # truncated identity behind.
  let tmpPath = path & ".tmp"
  createDir(parentDir(path))
  let fd = open(tmpPath, fmWrite)
  defer: close(fd)
  write(fd, crenc.toHex(result.privateKey) & "\n")
  flushFile(fd)
  # chmod before rename, so the file is never briefly readable by others.
  if chmod(tmpPath.cstring, 0o600) != 0:
    removeFile(tmpPath)
    fail("could not restrict permissions on " & tmpPath)
  moveFile(tmpPath, path)

proc fingerprint*(publicKey: string): string =
  ## Human-comparable short form of a public key: lowercase hex, grouped in
  ## fours.  64 hex characters is short enough to read over a phone and long
  ## enough that a collision is infeasible.
  let full = crenc.toHex(publicKey)
  result = newStringOfCap(64 + 15)
  for i, ch in full:
    if i > 0 and i mod 4 == 0:
      result.add ' '
    result.add ch

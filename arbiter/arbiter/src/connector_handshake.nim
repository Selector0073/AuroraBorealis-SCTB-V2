## The authenticated key exchange.
##
## ## Wire exchange
##
## ```
##   client                                              server
##     |  ---- clientHello ------------------------------>  |
##     |      version, client ephemeral pub,              |
##     |      client identity pub                         |
##     |  <---------------------------- serverHello ----  |
##     |      server ephemeral pub, server identity pub   |
##     |  ---- clientFinish --------------------------->   |
##     |      Ed25519(clientSecret, transcript)           |
##     |  <---------------------------- serverFinish --   |
##     |      Ed25519(serverSecret, transcript)           |
##     |  ========== encrypted records ==========         |
## ```
##
## `transcript = version || len:clientHello || len:serverHello`, signed by both
## sides with their long-term keys.
##
## ## What each check buys
##
## * The client verifies the server's signature against a **pinned** public key.
##   An attacker relaying the exchange cannot forge this signature, so a MITM is
##   detected no matter how cleverly it manipulates the ephemeral keys.
## * The server verifies the client's signature against a **pinned** client key.
##   Without this, anyone who learns the server's public key could connect; with
##   it, authorisation and authentication are the same step.
## * Both signatures cover both ephemeral keys, so an attacker cannot splice a
##   handshake together from two different connections (a "triple handshake").
## * The ECDH secret is fed through HKDF with a direction-tagged `info` string,
##   producing two independent keys. Reusing one key for both directions would
##   let a reflected message decrypt as a valid record.
##
## ## What this does *not* protect against
##
## An attacker who holds both identity private keys, or who can modify the pin
## before the first connection, defeats this (as it would SSH or TLS with a
## planted CA). Keeping the pin out of band is the operator's job.

import std/strutils
import ./connector_crypto
import ./connector_protocol

type
  HandshakeError* = object of CatchableError
    ## Authentication failure or malformed handshake.  Always fatal to the
    ## connection: there is no retry, because a retry after a bad signature just
    ## gives an attacker more attempts.

  Transport* = object
    ## Callbacks the handshake needs, so it can run over any byte stream.
    sendFn*: proc(data: string) {.closure, gcsafe.}
    recvFn*: proc(): string {.closure, gcsafe.}

proc fail(msg: string) {.noreturn.} =
  raise newException(HandshakeError, msg)

const
  ExcessMsg = "peer failed authentication"

proc buildHello(myEphemeralPub, myIdentityPub: string): string =
  ## `version | ephemeralPub | identityPub`, each length-prefixed.
  result = ""
  for part in [ProtocolVersion, myEphemeralPub, myIdentityPub]:
    result.add $part.len & ":" & part

proc parseHello(hello: string): tuple[ephemeralPub, identityPub: string] =
  ## Strict parser: exactly three length-prefixed fields, nothing trailing.
  ## Hand-rolled rather than injected because these bytes feed a signature.
  var fields: seq[string]
  var index = 0
  while index < hello.len:
    let colon = hello.find(':', index)
    if colon < 0:
      fail("malformed hello: missing length prefix")
    let lengthText = hello[index ..< colon]
    if lengthText.len == 0 or lengthText.len > 4:
      fail("malformed hello: bad length field")
    var declared = 0
    for ch in lengthText:
      if ch notin {'0' .. '9'}:
        fail("malformed hello: non-numeric length")
      declared = declared * 10 + (ord(ch) - ord('0'))
    let start = colon + 1
    if start + declared > hello.len:
      fail("malformed hello: truncated field")
    fields.add hello[start ..< start + declared]
    index = start + declared

  if fields.len != 3:
    fail("malformed hello: expected 3 fields, got " & $fields.len)
  if fields[0] != ProtocolVersion:
    fail("unsupported protocol version: '" & fields[0] & "'")
  if fields[1].len != PubKeyLen:
    fail("malformed hello: ephemeral key is " & $fields[1].len & " bytes")
  if fields[2].len != PubKeyLen:
    fail("malformed hello: identity key is " & $fields[2].len & " bytes")
  result = (fields[1], fields[2])

proc deriveSession(myEphemeralPriv, peerEphemeralPub, clientHello,
                   serverHello: string, isClient: bool): Session =
  ## Runs ECDH + HKDF and splits the output into two directional keys.
  ##
  ## Public keys are fed into the salt as well as the ECDH secret, so the derived
  ## keys are bound to the exact handshake rather than to the shared secret
  ## alone.  This is what TLS 1.3 does with its `HelloRetryRequest` transcript.
  let shared = x25519SharedSecret(myEphemeralPriv, peerEphemeralPub)
  if shared.len != KeyLen:
    fail("key agreement produced no secret")

  let salt = clientHello & "|" & serverHello
  let c2s = hkdfSha256(shared, salt, "connector c2s", KeyLen)
  let s2c = hkdfSha256(shared, salt, "connector s2c", KeyLen)

  if isClient:
    result.sendKey = c2s
    result.recvKey = s2c
  else:
    result.sendKey = s2c
    result.recvKey = c2s
  result.sendSeq = 0
  result.recvSeq = 0
  result.established = true
  result.peerPublicKey = ""

proc clientHandshake*(transport: Transport, identity: Identity,
                      serverPin: string): Session =
  ## Client side.  `serverPin` is the server's pinned 32-byte public key; a
  ## mismatch aborts the connection before any application data is sent.
  if serverPin.len != PubKeyLen:
    fail("server pin must be 32 bytes (64 hex characters)")

  let ephemeral = x25519Keypair()
  var ephemeralPriv = ephemeral.privateKey
  defer: wipe(ephemeralPriv)

  let clientHello = buildHello(ephemeral.publicKey, identity.publicKey)
  transport.sendFn(clientHello)
  let serverHello = transport.recvFn()

  let (serverEphemeralPub, serverIdentityPub) = parseHello(serverHello)

  # Constant-time comparison: the pin is secret-ish (it is the only thing
  # distinguishing the real server from an impostor), so a byte-by-byte early
  # exit would leak a prefix.
  if not constantTimeEq(serverIdentityPub, serverPin):
    fail(ExcessMsg)

  let signed = transcript(clientHello, serverHello)
  let serverSig = transport.recvFn()
  if not ed25519Verify(serverPin, signed, serverSig):
    fail(ExcessMsg)

  # Only after the server has proven itself do we reveal our own signature.
  # Reversing this order would give an attacker a free oracle to test stolen
  # client keys against.
  transport.sendFn(ed25519Sign(identity.privateKey, signed))

  result = deriveSession(ephemeralPriv, serverEphemeralPub, clientHello,
                         serverHello, isClient = true)
  result.peerPublicKey = serverIdentityPub

proc serverHandshake*(transport: Transport, identity: Identity,
                      isClientAllowed: proc(clientPublicKey: string): bool {.gcsafe.}):
    Session {.gcsafe.} =
  ## Server side.  `isClientAllowed` decides whether an authenticated client key
  ## is authorised to connect, so the caller can hold a whole set of pins.
  let clientHello = transport.recvFn()
  let (clientEphemeralPub, clientIdentityPub) = parseHello(clientHello)

  let ephemeral = x25519Keypair()
  var ephemeralPriv = ephemeral.privateKey
  defer: wipe(ephemeralPriv)

  let serverHello = buildHello(ephemeral.publicKey, identity.publicKey)
  transport.sendFn(serverHello)
  transport.sendFn(
    ed25519Sign(identity.privateKey, transcript(clientHello, serverHello)))

  let signed = transcript(clientHello, serverHello)
  let clientSig = transport.recvFn()
  if not ed25519Verify(clientIdentityPub, signed, clientSig):
    fail(ExcessMsg)
  if not isClientAllowed(clientIdentityPub):
    # Deliberately the same message as a bad signature: whether a key is
    # *recognised* but *unauthorised* is not something an unauthenticated peer
    # should be able to distinguish.
    fail(ExcessMsg)

  result = deriveSession(ephemeralPriv, clientEphemeralPub, clientHello,
                         serverHello, isClient = false)
  result.peerPublicKey = clientIdentityPub

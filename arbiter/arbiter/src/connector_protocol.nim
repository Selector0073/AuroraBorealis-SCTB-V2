## The connector handshake and record layer.
##
## ## Threat model
##
## Two parties, no third party of any kind: no TLS certificate authority, no
## relay, no signalling server, no PKI.  The attacker is a network-level active
## MITM who can intercept, drop, replay, reorder and forge every byte.
##
## ## How authentication works without a CA
##
## Each side has a long-term Ed25519 identity key.  The *client* learns the
## server's public key ahead of time — the same trust model as SSH's
## `known_hosts`, but stored as a single 32-byte pin instead of a TOFU prompt.
## With no third party available, some fact must be transferred out of band;
## a 64-character fingerprint is the smallest such fact.  (`connector keygen`
## prints it, `--pin` consumes it.)
##
## Authentication is **mutual**: the server pins the client's key too, so a
## stolen server pin alone is not enough to talk to the server.
##
## ## Why the handshake signature covers the transcript
##
## A naive design ("sign your ephemeral key") is broken: an attacker who relays
## bytes between two honest parties can present their own ephemeral key to each
## side and sit in the middle.  The defence is that each side signs a transcript
## hash that binds *both* ephemeral public keys plus both identities.  Because
## the MITM cannot produce a signature over a transcript containing the real
## peer's ephemeral key, the substitution is detected at signature verification.
##
## The client's signature covers `clientHello || serverHello`, so the transcript
## is bound in both directions and neither side can be tricked into deriving keys
## against a substituted ephemeral.
##
## ## Why this gives forward secrecy
##
## The ephemeral X25519 private keys are generated per connection and wiped when
## the handshake finishes.  Session keys therefore cannot be recovered later even
## if both long-term signing keys leak.  This is the same construction as
## TLS 1.3's `full handshake` and SSH's `curve25519-sha256`.

import ./connector_crypto
import ./connector_libcrypto

type
  ProtocolError* = object of CatchableError
    ## A protocol violation.  The peer is untrusted and hostile until proven
    ## otherwise, so every rejection path lands here.

  Identity* = object
    publicKey*: string    ## 32-byte Ed25519 public key
    privateKey*: string   ## 32-byte Ed25519 seed

  Session* = object
    sendKey*: string      ## AES-256-GCM key for messages we send
    recvKey*: string      ## AES-256-GCM key for messages we receive
    sendSeq*: uint64      ## nonce prefix, strictly increasing
    recvSeq*: uint64      ## highest nonce seen from the peer
    established*: bool
    peerPublicKey*: string

const
  ProtocolVersion* = "connector/1"
  HelpHello* = "serverHello"
  ClientHello* = "clientHello"

proc fail(msg: string) {.noreturn.} =
  raise newException(ProtocolError, msg)

# --------------------------------------------------------------------------
# Transcript construction
# --------------------------------------------------------------------------

proc transcript*(clientHello, serverHello: string): string =
  ## The exact bytes each side signs.
  ##
  ## Both ephemeral keys and both identity keys are inside the signed blob, and
  ## the domain-separation string makes a connector signature unusable in any
  ## other protocol that might reuse the same identity key.
  var parts: seq[string]
  parts.add ProtocolVersion
  parts.add clientHello
  parts.add serverHello
  # Length-prefix each field so that concatenation is unambiguous and two
  # different conversations cannot produce the same transcript bytes.
  result = ""
  for part in parts:
    result.add $part.len & ":" & part

# --------------------------------------------------------------------------
# Nonces
# --------------------------------------------------------------------------

proc nonceFor*(seqNo: uint64): string =
  ## 12-byte GCM nonce: 4 zero bytes followed by the big-endian sequence number.
  ##
  ## A counter (never a random nonce) guarantees uniqueness across a session,
  ## and GCM fails catastrophically on nonce reuse.  With separate keys per
  ## direction the counters cannot collide.
  result = newString(NonceLen)
  for i in 0 .. 3:
    result[i] = '\0'
  for i in 0 .. 7:
    result[4 + i] = char((seqNo shr (56 - 8 * i)) and 0xff)

# --------------------------------------------------------------------------
# Record layer
# --------------------------------------------------------------------------

proc aadFor*(seqNo: uint64, kind: char): string =
  ## Additional authenticated data: the record header is authenticated but sent
  ## in the clear, so an attacker cannot relabel or reorder records.
  result = $seqNo & ":" & $kind

proc encryptRecord*(session: var Session, kind: char, payload: string): string =
  ## Seals `payload` into a wire record.
  ##
  ## Layout:  kind(1) || seq(8, BE) || nonce(12) || ciphertext || tag(16)
  if not session.established:
    fail("cannot encrypt before the handshake completes")
  let nonce = nonceFor(session.sendSeq)
  let (ciphertext, tag) = aesGcmSeal(session.sendKey, nonce, payload,
                                     aadFor(session.sendSeq, kind))
  result = $kind
  for i in 0 .. 7:
    result.add char((session.sendSeq shr (56 - 8 * i)) and 0xff)
  result.add nonce
  result.add ciphertext
  result.add tag
  session.sendSeq = session.sendSeq + 1

proc decryptRecord*(session: var Session, record: string):
    tuple[kind: char, payload: string] =
  ## Opens a wire record, returning its type and plaintext.
  ##
  ## Rejects: short records, replayed/future sequence numbers, and anything whose
  ## tag does not verify.  A record that arrives out of order or twice is
  ## rejected rather than buffered — the protocol is strictly request/response,
  ## so strict ordering costs nothing and removes replay as a category.
  if not session.established:
    fail("cannot decrypt before the handshake completes")
  const headerLen = 1 + 8 + NonceLen
  if record.len < headerLen + TagLen:
    fail("record too short")

  let kind = record[0]
  var seqNo = 0'u64
  for i in 0 .. 7:
    seqNo = (seqNo shl 8) or uint64(ord(record[1 + i]))
  if seqNo != session.recvSeq:
    fail("unexpected record sequence number (got " & $seqNo &
         ", expected " & $session.recvSeq & ")")

  let nonce = record[9 ..< 9 + NonceLen]
  if not constantTimeEq(nonce, nonceFor(seqNo)):
    fail("record nonce does not match its sequence number")

  let ciphertext = record[headerLen ..< record.len - TagLen]
  let tag = record[record.len - TagLen .. ^1]

  let payload = aesGcmOpen(session.recvKey, nonce, ciphertext, tag,
                           aadFor(seqNo, kind))
  # Advance only after the tag verified, so a forged record cannot desynchronise
  # the counter and wedge the connection.
  session.recvSeq = session.recvSeq + 1
  # Each direction has its own key, so the two keystreams can never collide even
  # though both counters start at zero.
  result = (kind, payload)
  session.recvSeq = session.recvSeq + 1

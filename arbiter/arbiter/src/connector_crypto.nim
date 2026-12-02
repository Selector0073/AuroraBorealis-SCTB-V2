## High-level cryptographic operations used by the connector protocol.
##
## Everything here is a thin, checked wrapper over `libcrypto.nim`.  The wrappers
## exist so the protocol code never has to reason about OpenSSL return codes or
## pointer lifetimes, and so that the primitives in use are listed in exactly one
## place for auditing.
##
## Primitives:
##   - X25519        ephemeral ECDH (forward secrecy)
##   - Ed25519       authentication signatures (server and client)
##   - HKDF-SHA256   key derivation from the shared secret
##   - AES-256-GCM   authenticated encryption of every message after the handshake

import ./connector_libcrypto

type
  CryptoError* = object of CatchableError

const
  KeyLen* = 32
  NonceLen* = 12
  TagLen* = 16
  SigLen* = 64
  PubKeyLen* = 32

proc fail(msg: string) {.noreturn.} =
  raise newException(CryptoError, msg)

# --------------------------------------------------------------------------
# encoding helpers
# --------------------------------------------------------------------------

proc toHex*(data: string): string =
  ## Lower-case hex encoding, matching the Rust side's `hex::encode`.
  result = newStringOfCap(data.len * 2)
  const digits = "0123456789abcdef"
  for ch in data:
    result.add digits[(ord(ch) shr 4) and 0x0f]
    result.add digits[ord(ch) and 0x0f]

proc fromHex*(text: string): string =
  ## Decodes hex, raising `CryptoError` on odd length or non-hex characters.
  if text.len mod 2 != 0:
    fail("hex string has odd length")
  result = newStringOfCap(text.len div 2)
  var i = 0
  while i < text.len:
    var value = 0
    for offset in 0 .. 1:
      let ch = text[i + offset]
      value = value shl 4
      case ch
      of '0' .. '9': value = value or (ord(ch) - ord('0'))
      of 'a' .. 'f': value = value or (ord(ch) - ord('a') + 10)
      of 'A' .. 'F': value = value or (ord(ch) - ord('A') + 10)
      else: fail("invalid hex character: " & $ch)
    result.add char(value)
    i += 2

proc secureRandom*(count: int): string =
  ## `count` bytes from the CSPRNG.  Fails loudly rather than returning weak data.
  result = newString(count)
  if count == 0:
    return
  if randBytes(addr result[0], cint(count)) != 1:
    fail("RAND_bytes failed")

proc constantTimeEq*(a, b: string): bool =
  ## Equality that does not short-circuit, so a tag comparison cannot be
  ## attacked by timing.  Length is compared first because a length mismatch
  ## has no secret-dependent content.
  if a.len != b.len:
    return false
  var diff = 0
  for i in 0 ..< a.len:
    diff = diff or (ord(a[i]) xor ord(b[i]))
  result = diff == 0

proc wipe*(value: var string) =
  ## Best-effort erasure of secret material.  Never reallocates.
  if value.len == 0:
    return
  for i in 0 ..< value.len:
    value[i] = '\0'

# --------------------------------------------------------------------------
# X25519
# --------------------------------------------------------------------------

proc x25519PublicFromPrivate*(privateKey: string): string =
  ## Derives the 32-byte public key for a raw X25519 private key.
  if privateKey.len != KeyLen:
    fail("X25519 private key must be 32 bytes")
  let key = pkeyNewRawPrivateKey(PkeyX25519, nil, unsafeAddr privateKey[0],
                                 csize_t(privateKey.len))
  if cast[pointer](key) == nil:
    fail("X25519 key import failed")
  defer: pkeyFree(key)
  result = newString(PubKeyLen)
  var length = csize_t(PubKeyLen)
  if pkeyGetRawPublicKey(key, addr result[0], length) != 1:
    fail("X25519 public key extraction failed")

proc x25519SharedSecret*(privateKey, peerPublic: string): string =
  ## ECDH between our private key and the peer's public key.
  ## Returns the raw 32-byte shared secret; callers must KDF it before use.
  if privateKey.len != KeyLen or peerPublic.len != PubKeyLen:
    fail("X25519 inputs have the wrong length")

  let ourKey = pkeyNewRawPrivateKey(PkeyX25519, nil,
                                    unsafeAddr privateKey[0],
                                    csize_t(privateKey.len))
  if cast[pointer](ourKey) == nil:
    fail("X25519 private key import failed")
  defer: pkeyFree(ourKey)

  let theirKey = pkeyNewRawPublicKey(PkeyX25519, nil,
                                     unsafeAddr peerPublic[0],
                                     csize_t(peerPublic.len))
  if cast[pointer](theirKey) == nil:
    fail("X25519 peer key import failed")
  defer: pkeyFree(theirKey)

  let ctx = pkeyCtxNewFromPkey(nil, ourKey, nil)
  if cast[pointer](ctx) == nil:
    fail("X25519 context allocation failed")
  defer: pkeyCtxFree(ctx)

  if pkeyDeriveInit(ctx) != 1:
    fail("X25519 derive init failed")
  if pkeyDeriveSetPeer(ctx, theirKey) != 1:
    fail("X25519 derive set peer failed")

  result = newString(KeyLen)
  var length = csize_t(KeyLen)
  if pkeyDerive(ctx, addr result[0], length) != 1:
    fail("X25519 derive failed")

proc x25519Keypair*(): tuple[publicKey, privateKey: string] =
  ## Fresh ephemeral keypair.  The private half is caller-owned secret data.
  let ctx = pkeyCtxNewFromName(nil, "X25519".cstring, nil)
  if cast[pointer](ctx) == nil:
    fail("X25519 context allocation failed")
  defer: pkeyCtxFree(ctx)
  if pkeyKeygenInit(ctx) != 1:
    fail("X25519 keygen init failed")
  var key: Pkey
  if pkeyKeygen(ctx, key) != 1:
    fail("X25519 keygen failed")
  defer: pkeyFree(key)

  result.privateKey = newString(KeyLen)
  var privLen = csize_t(KeyLen)
  if pkeyGetRawPrivateKey(key, addr result.privateKey[0], privLen) != 1:
    fail("X25519 private key extraction failed")
  result.publicKey = newString(PubKeyLen)
  var pubLen = csize_t(PubKeyLen)
  if pkeyGetRawPublicKey(key, addr result.publicKey[0], pubLen) != 1:
    fail("X25519 public key extraction failed")

# --------------------------------------------------------------------------
# HKDF-SHA256
# --------------------------------------------------------------------------

proc hkdfSha256*(secret, salt, info: string, outLen: int): string =
  ## HKDF with SHA-256.  `info` binds the derived key to a specific purpose so
  ## the same ECDH secret can safely yield independent keys.
  let kdf = kdfFetch(nil, "HKDF".cstring, nil)
  if cast[pointer](kdf) == nil:
    fail("HKDF fetch failed")
  defer: kdfFree(kdf)

  let ctx = kdfCtxNew(kdf)
  if cast[pointer](ctx) == nil:
    fail("HKDF context allocation failed")
  defer: kdfCtxFree(ctx)

  var digest = "SHA256"
  var params = [
    paramConstructUtf8String("digest".cstring, digest.cstring,
                             csize_t(digest.len)),
    paramConstructOctetString("salt".cstring, unsafeAddr salt[0],
                              csize_t(salt.len)),
    paramConstructOctetString("key".cstring, unsafeAddr secret[0],
                              csize_t(secret.len)),
    paramConstructOctetString("info".cstring, unsafeAddr info[0],
                              csize_t(info.len)),
    paramConstructEnd()
  ]

  result = newString(outLen)
  if kdfDerive(ctx, addr result[0], csize_t(outLen), addr params[0]) != 1:
    fail("HKDF derive failed")

# --------------------------------------------------------------------------
# Ed25519
# --------------------------------------------------------------------------

proc ed25519PublicFromPrivate*(privateKey: string): string =
  ## Derives the Ed25519 public key from a 32-byte seed.
  if privateKey.len != KeyLen:
    fail("Ed25519 private key must be 32 bytes")
  let key = pkeyNewRawPrivateKey(PkeyEd25519, nil, unsafeAddr privateKey[0],
                                 csize_t(privateKey.len))
  if cast[pointer](key) == nil:
    fail("Ed25519 key import failed")
  defer: pkeyFree(key)
  result = newString(PubKeyLen)
  var length = csize_t(PubKeyLen)
  if pkeyGetRawPublicKey(key, addr result[0], length) != 1:
    fail("Ed25519 public key extraction failed")

proc ed25519Keypair*(): tuple[publicKey, privateKey: string] =
  ## Fresh Ed25519 keypair from a random seed.
  result.privateKey = secureRandom(KeyLen)
  result.publicKey = ed25519PublicFromPrivate(result.privateKey)

proc ed25519Sign*(privateKey, message: string): string =
  ## Signs `message`.  Ed25519 is one-shot, so the whole message is passed in a
  ## single EVP_DigestSign call (Update/Final fail on pure Ed25519 keys).
  if privateKey.len != KeyLen:
    fail("Ed25519 private key must be 32 bytes")
  let key = pkeyNewRawPrivateKey(PkeyEd25519, nil, unsafeAddr privateKey[0],
                                 csize_t(privateKey.len))
  if cast[pointer](key) == nil:
    fail("Ed25519 key import failed")
  defer: pkeyFree(key)

  let ctx = mdCtxNew()
  if cast[pointer](ctx) == nil:
    fail("Ed25519 digest context allocation failed")
  defer: mdCtxFree(ctx)

  if digestSignInitEx(ctx, nil, nil, nil, nil, key, nil) != 1:
    fail("Ed25519 sign init failed")
  result = newString(SigLen)
  var length = csize_t(SigLen)
  if digestSign(ctx, addr result[0], length, unsafeAddr message[0],
                csize_t(message.len)) != 1:
    fail("Ed25519 sign failed")
  result.setLen(int(length))

proc ed25519Verify*(publicKey, message, signature: string): bool =
  ## Verifies a signature.  Returns false, never raises, so callers can turn a
  ## bad signature into a protocol error of their choosing.
  if publicKey.len != PubKeyLen or signature.len != SigLen:
    return false
  let key = pkeyNewRawPublicKey(PkeyEd25519, nil, unsafeAddr publicKey[0],
                                csize_t(publicKey.len))
  if cast[pointer](key) == nil:
    return false
  defer: pkeyFree(key)

  let ctx = mdCtxNew()
  if cast[pointer](ctx) == nil:
    return false
  defer: mdCtxFree(ctx)

  if digestVerifyInitEx(ctx, nil, nil, nil, nil, key, nil) != 1:
    return false
  result = digestVerify(ctx, unsafeAddr signature[0], csize_t(signature.len),
                        unsafeAddr message[0], csize_t(message.len)) == 1

# --------------------------------------------------------------------------
# AES-256-GCM
# --------------------------------------------------------------------------

proc aesGcmSeal*(key, nonce, plaintext, aad: string):
    tuple[ciphertext, tag: string] =
  ## Encrypts and authenticates.  `aad` is authenticated but not encrypted, and
  ## is where the protocol puts the sequence number and message type.
  if key.len != KeyLen:
    fail("AES-GCM key must be 32 bytes")
  if nonce.len != NonceLen:
    fail("AES-GCM nonce must be 12 bytes")

  let cipher = cipherFetch(nil, "AES-256-GCM".cstring, nil)
  if cast[pointer](cipher) == nil:
    fail("AES-256-GCM fetch failed")
  defer: cipherFree(cipher)

  let ctx = cipherCtxNew()
  if cast[pointer](ctx) == nil:
    fail("AES-GCM context allocation failed")
  defer: cipherCtxFree(ctx)

  if encryptInitEx(ctx, cast[pointer](cipher), nil, nil, nil) != 1:
    fail("AES-GCM encrypt init failed")
  if cipherCtxCtrl(ctx, CtrlAeadSetIvLen, cint(nonce.len), nil) != 1:
    fail("AES-GCM nonce length rejected")
  if encryptInitEx(ctx, nil, nil, unsafeAddr key[0], unsafeAddr nonce[0]) != 1:
    fail("AES-GCM key/iv rejected")

  var written: cint
  if aad.len > 0:
    if encryptUpdate(ctx, nil, addr written, unsafeAddr aad[0],
                     cint(aad.len)) != 1:
      fail("AES-GCM aad update failed")

  result.ciphertext = newString(plaintext.len + int(TagLen))
  var total = 0
  if plaintext.len > 0:
    if encryptUpdate(ctx, addr result.ciphertext[0], addr written,
                     unsafeAddr plaintext[0], cint(plaintext.len)) != 1:
      fail("AES-GCM encrypt update failed")
    total = int(written)

  var finalLen: cint
  if encryptFinalEx(ctx, addr result.ciphertext[total], addr finalLen) != 1:
    fail("AES-GCM encrypt final failed")
  total += int(finalLen)
  result.ciphertext.setLen(total)

  result.tag = newString(TagLen)
  if cipherCtxCtrl(ctx, CtrlAeadGetTag, cint(TagLen), addr result.tag[0]) != 1:
    fail("AES-GCM tag extraction failed")

proc aesGcmOpen*(key, nonce, ciphertext, tag, aad: string): string =
  ## Verifies and decrypts.  Raises `CryptoError` if authentication fails, so a
  ## caller can never accidentally use unauthenticated plaintext.
  if key.len != KeyLen:
    fail("AES-GCM key must be 32 bytes")
  if nonce.len != NonceLen:
    fail("AES-GCM nonce must be 12 bytes")
  if tag.len != TagLen:
    fail("AES-GCM tag must be 16 bytes")

  let cipher = cipherFetch(nil, "AES-256-GCM".cstring, nil)
  if cast[pointer](cipher) == nil:
    fail("AES-256-GCM fetch failed")
  defer: cipherFree(cipher)

  let ctx = cipherCtxNew()
  if cast[pointer](ctx) == nil:
    fail("AES-GCM context allocation failed")
  defer: cipherCtxFree(ctx)

  if decryptInitEx(ctx, cast[pointer](cipher), nil, nil, nil) != 1:
    fail("AES-GCM decrypt init failed")
  if cipherCtxCtrl(ctx, CtrlAeadSetIvLen, cint(nonce.len), nil) != 1:
    fail("AES-GCM nonce length rejected")
  if decryptInitEx(ctx, nil, nil, unsafeAddr key[0], unsafeAddr nonce[0]) != 1:
    fail("AES-GCM key/iv rejected")

  var written: cint
  if aad.len > 0:
    if decryptUpdate(ctx, nil, addr written, unsafeAddr aad[0],
                     cint(aad.len)) != 1:
      fail("AES-GCM aad update failed")

  result = newString(ciphertext.len + 1)
  var total = 0
  if ciphertext.len > 0:
    if decryptUpdate(ctx, addr result[0], addr written,
                     unsafeAddr ciphertext[0], cint(ciphertext.len)) != 1:
      fail("AES-GCM decrypt update failed")
    total = int(written)

  if cipherCtxCtrl(ctx, CtrlAeadSetTag, cint(TagLen), unsafeAddr tag[0]) != 1:
    fail("AES-GCM tag restore failed")

  var finalLen: cint
  if decryptFinalEx(ctx, addr result[total], addr finalLen) != 1:
    # This is the authentication failure path: a forged or tampered message.
    wipe(result)
    fail("AES-GCM authentication failed")
  total += int(finalLen)
  result.setLen(total)

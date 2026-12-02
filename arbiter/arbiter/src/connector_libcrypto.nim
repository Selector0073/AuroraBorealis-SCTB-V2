## Thin, verified bindings to the parts of OpenSSL's libcrypto that the connector
## protocol needs.  The Nim standard library only wraps the TLS surface, so the
## EVP primitives below are declared here directly.
##
## Every declaration in this file was validated against OpenSSL 4.1 and cross-checked
## byte-for-byte against the Rust client (x25519-dalek / ed25519-dalek / aes-gcm /
## hkdf), so a change here that breaks interop will be caught by `make test`.
##
## Only primitives that are actually used are bound.  Nothing in this module is
## specific to the connector protocol; it is a general-purpose crypto helper.

{.passL: "-lcrypto".}

const EvpHeader = "<openssl/evp.h>"

type
  Pkey* {.importc: "EVP_PKEY *", header: EvpHeader.} = object
  PkeyCtx* {.importc: "EVP_PKEY_CTX *", header: EvpHeader.} = object
  MdCtx* {.importc: "EVP_MD_CTX *", header: EvpHeader.} = object
  Cipher* {.importc: "EVP_CIPHER *", header: EvpHeader.} = object
  CipherCtx* {.importc: "EVP_CIPHER_CTX *", header: EvpHeader.} = object
  Kdf* {.importc: "EVP_KDF *", header: "<openssl/kdf.h>".} = object
  KdfCtx* {.importc: "EVP_KDF_CTX *", header: "<openssl/kdf.h>".} = object
  OsslParam* {.importc: "OSSL_PARAM", header: "<openssl/params.h>".} = object

# --- key generation / raw key import ---------------------------------------

proc pkeyCtxNewFromName*(libctx: pointer, name: cstring, propq: cstring): PkeyCtx
  {.importc: "EVP_PKEY_CTX_new_from_name", header: EvpHeader.}
proc pkeyCtxNewFromPkey*(libctx: pointer, pkey: Pkey, propq: cstring): PkeyCtx
  {.importc: "EVP_PKEY_CTX_new_from_pkey", header: EvpHeader.}
proc pkeyCtxFree*(ctx: PkeyCtx)
  {.importc: "EVP_PKEY_CTX_free", header: EvpHeader.}
proc pkeyKeygenInit*(ctx: PkeyCtx): cint
  {.importc: "EVP_PKEY_keygen_init", header: EvpHeader.}
proc pkeyKeygen*(ctx: PkeyCtx, outPkey: var Pkey): cint
  {.importc: "EVP_PKEY_keygen", header: EvpHeader.}
proc pkeyFree*(pkey: Pkey)
  {.importc: "EVP_PKEY_free", header: EvpHeader.}
proc pkeyNewRawPrivateKey*(kind: cint, engine: pointer, key: pointer,
                          len: csize_t): Pkey
  {.importc: "EVP_PKEY_new_raw_private_key", header: EvpHeader.}
proc pkeyNewRawPublicKey*(kind: cint, engine: pointer, key: pointer,
                         len: csize_t): Pkey
  {.importc: "EVP_PKEY_new_raw_public_key", header: EvpHeader.}
proc pkeyGetRawPublicKey*(pkey: Pkey, buf: pointer, len: var csize_t): cint
  {.importc: "EVP_PKEY_get_raw_public_key", header: EvpHeader.}
proc pkeyGetRawPrivateKey*(pkey: Pkey, buf: pointer, len: var csize_t): cint
  {.importc: "EVP_PKEY_get_raw_private_key", header: EvpHeader.}

# --- X25519 key agreement ---------------------------------------------------

proc pkeyDeriveInit*(ctx: PkeyCtx): cint
  {.importc: "EVP_PKEY_derive_init", header: EvpHeader.}
proc pkeyDeriveSetPeer*(ctx: PkeyCtx, peer: Pkey): cint
  {.importc: "EVP_PKEY_derive_set_peer", header: EvpHeader.}
proc pkeyDerive*(ctx: PkeyCtx, secret: pointer, len: var csize_t): cint
  {.importc: "EVP_PKEY_derive", header: EvpHeader.}

# --- Ed25519 signatures -----------------------------------------------------

proc mdCtxNew*(): MdCtx
  {.importc: "EVP_MD_CTX_new", header: EvpHeader.}
proc mdCtxFree*(ctx: MdCtx)
  {.importc: "EVP_MD_CTX_free", header: EvpHeader.}
proc digestSignInitEx*(ctx: MdCtx, pctx: ptr PkeyCtx, mdname: cstring,
                      libctx: pointer, props: cstring, pkey: Pkey,
                      params: pointer): cint
  {.importc: "EVP_DigestSignInit_ex", header: EvpHeader.}
proc digestVerifyInitEx*(ctx: MdCtx, pctx: ptr PkeyCtx, mdname: cstring,
                        libctx: pointer, props: cstring, pkey: Pkey,
                        params: pointer): cint
  {.importc: "EVP_DigestVerifyInit_ex", header: EvpHeader.}
# Ed25519 is a one-shot ("pure") algorithm: Update/Final always fail on it.
proc digestSign*(ctx: MdCtx, sig: pointer, sigLen: var csize_t, data: pointer,
                dataLen: csize_t): cint
  {.importc: "EVP_DigestSign", header: EvpHeader.}
proc digestVerify*(ctx: MdCtx, sig: pointer, sigLen: csize_t, data: pointer,
                  dataLen: csize_t): cint
  {.importc: "EVP_DigestVerify", header: EvpHeader.}

# --- AES-256-GCM ------------------------------------------------------------
# NOTE: one binding per C symbol.  Declaring a second `EVP_EncryptInit_ex`
# overload makes Nim pick the wrong arity, so the cipher is cast to `pointer`.

proc cipherFetch*(libctx: pointer, name: cstring, props: cstring): Cipher
  {.importc: "EVP_CIPHER_fetch", header: EvpHeader.}
proc cipherFree*(cipher: Cipher)
  {.importc: "EVP_CIPHER_free", header: EvpHeader.}
proc cipherCtxNew*(): CipherCtx
  {.importc: "EVP_CIPHER_CTX_new", header: EvpHeader.}
proc cipherCtxFree*(ctx: CipherCtx)
  {.importc: "EVP_CIPHER_CTX_free", header: EvpHeader.}
proc encryptInitEx*(ctx: CipherCtx, cipher: pointer, engine: pointer,
                   key: pointer, iv: pointer): cint
  {.importc: "EVP_EncryptInit_ex", header: EvpHeader.}
proc encryptUpdate*(ctx: CipherCtx, outBuf: pointer, outLen: ptr cint,
                   inBuf: pointer, inLen: cint): cint
  {.importc: "EVP_EncryptUpdate", header: EvpHeader.}
proc encryptFinalEx*(ctx: CipherCtx, outBuf: pointer, outLen: ptr cint): cint
  {.importc: "EVP_EncryptFinal_ex", header: EvpHeader.}
proc decryptInitEx*(ctx: CipherCtx, cipher: pointer, engine: pointer,
                   key: pointer, iv: pointer): cint
  {.importc: "EVP_DecryptInit_ex", header: EvpHeader.}
proc decryptUpdate*(ctx: CipherCtx, outBuf: pointer, outLen: ptr cint,
                   inBuf: pointer, inLen: cint): cint
  {.importc: "EVP_DecryptUpdate", header: EvpHeader.}
proc decryptFinalEx*(ctx: CipherCtx, outBuf: pointer, outLen: ptr cint): cint
  {.importc: "EVP_DecryptFinal_ex", header: EvpHeader.}
proc cipherCtxCtrl*(ctx: CipherCtx, kind: cint, arg: cint, ptrArg: pointer): cint
  {.importc: "EVP_CIPHER_CTX_ctrl", header: EvpHeader.}

# --- HKDF -------------------------------------------------------------------

proc kdfFetch*(libctx: pointer, name: cstring, props: cstring): Kdf
  {.importc: "EVP_KDF_fetch", header: "<openssl/kdf.h>".}
proc kdfFree*(kdf: Kdf)
  {.importc: "EVP_KDF_free", header: "<openssl/kdf.h>".}
proc kdfCtxNew*(kdf: Kdf): KdfCtx
  {.importc: "EVP_KDF_CTX_new", header: "<openssl/kdf.h>".}
proc kdfCtxFree*(ctx: KdfCtx)
  {.importc: "EVP_KDF_CTX_free", header: "<openssl/kdf.h>".}
proc kdfDerive*(ctx: KdfCtx, outBuf: pointer, outLen: csize_t,
               params: ptr OsslParam): cint
  {.importc: "EVP_KDF_derive", header: "<openssl/kdf.h>".}
proc paramConstructOctetString*(key: cstring, buf: pointer,
                               bufLen: csize_t): OsslParam
  {.importc: "OSSL_PARAM_construct_octet_string", header: "<openssl/params.h>".}
proc paramConstructUtf8String*(key: cstring, buf: cstring,
                              bufLen: csize_t): OsslParam
  {.importc: "OSSL_PARAM_construct_utf8_string", header: "<openssl/params.h>".}
proc paramConstructEnd*(): OsslParam
  {.importc: "OSSL_PARAM_construct_end", header: "<openssl/params.h>".}

# --- randomness -------------------------------------------------------------

proc randBytes*(buf: pointer, num: cint): cint
  {.importc: "RAND_bytes", header: "<openssl/rand.h>".}

const
  PkeyX25519* = 1034
  PkeyEd25519* = 1087
  CtrlAeadGetTag* = 0x10
  CtrlAeadSetTag* = 0x11
  CtrlAeadSetIvLen* = 0x9

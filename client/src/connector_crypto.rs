//! The cryptographic primitives, chosen to match the Nim server byte for byte.
//!
//! * Identity keys are Ed25519 (long-term; these are the pins).
//! * Key agreement is ephemeral X25519.
//! * The shared secret goes through HKDF-SHA256 to produce two directional keys.
//! * Records are sealed with AES-256-GCM.

use aes_gcm::aead::consts::U12;
use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Nonce};
use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use hkdf::Hkdf;
use sha2::Sha256;
use std::io;

pub const KEY_LEN: usize = 32;
pub const NONCE_LEN: usize = 12;
pub const TAG_LEN: usize = 16;
pub const SIG_LEN: usize = 64;
pub const PUB_KEY_LEN: usize = 32;
pub const SECRET_KEY_LEN: usize = 32;

#[derive(Debug)]
pub struct CryptoError(pub String);

impl std::fmt::Display for CryptoError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl std::error::Error for CryptoError {}

impl From<CryptoError> for io::Error {
    fn from(value: CryptoError) -> Self {
        io::Error::new(io::ErrorKind::InvalidData, value.0)
    }
}

impl From<io::Error> for CryptoError {
    /// A transport failure during the handshake is surfaced as a crypto error
    /// because the handshake as a whole is all-or-nothing: either it completed
    /// and we share keys, or it did not and there is nothing to continue with.
    fn from(value: io::Error) -> Self {
        CryptoError(value.to_string())
    }
}

/// Hex-encodes bytes, lowercase, matching the Nim `toHex`.
pub fn to_hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

/// Decodes hex, rejecting odd lengths and non-hex characters.
pub fn from_hex(text: &str) -> Result<Vec<u8>, CryptoError> {
    let trimmed = text.trim();
    if !trimmed.len().is_multiple_of(2) {
        return Err(CryptoError("hex string has an odd number of digits".into()));
    }
    let mut out = Vec::with_capacity(trimmed.len() / 2);
    let bytes = trimmed.as_bytes();
    for pair in bytes.chunks(2) {
        let hi = hex_value(pair[0])?;
        let lo = hex_value(pair[1])?;
        out.push((hi << 4) | lo);
    }
    Ok(out)
}

fn hex_value(byte: u8) -> Result<u8, CryptoError> {
    match byte {
        b'0'..=b'9' => Ok(byte - b'0'),
        b'a'..=b'f' => Ok(byte - b'a' + 10),
        b'A'..=b'F' => Ok(byte - b'A' + 10),
        _ => Err(CryptoError(format!(
            "invalid hex character '{}'",
            byte as char
        ))),
    }
}

/// A long-term Ed25519 identity.
pub struct Identity {
    signing: SigningKey,
}

impl Identity {
    /// Creates an identity from fresh OS entropy.
    ///
    /// The seed is drawn with `getrandom` directly and turned into a key from
    /// bytes, rather than going through a `CryptoRng` adapter: the dalek crates
    /// want `rand_core` 0.10, whose RNG traits changed incompatibly with the
    /// `rand` crate, and threading a version mismatch through here would be a
    /// silent footgun if the adapter ever read the wrong entropy source.
    pub fn generate() -> Self {
        let mut seed = [0u8; SECRET_KEY_LEN];
        getrandom::fill(&mut seed).expect("the OS entropy source must be available");
        Self {
            signing: SigningKey::from_bytes(&seed),
        }
    }

    pub fn from_seed(seed: &[u8]) -> Result<Self, CryptoError> {
        if seed.len() != SECRET_KEY_LEN {
            return Err(CryptoError(format!(
                "identity seed must be {SECRET_KEY_LEN} bytes, got {}",
                seed.len()
            )));
        }
        let mut bytes = [0u8; SECRET_KEY_LEN];
        bytes.copy_from_slice(seed);
        Ok(Self {
            signing: SigningKey::from_bytes(&bytes),
        })
    }

    pub fn seed(&self) -> [u8; SECRET_KEY_LEN] {
        self.signing.to_bytes()
    }

    pub fn public_key(&self) -> [u8; PUB_KEY_LEN] {
        self.signing.verifying_key().to_bytes()
    }

    pub fn public_hex(&self) -> String {
        to_hex(&self.public_key())
    }

    pub fn sign(&self, message: &[u8]) -> [u8; SIG_LEN] {
        self.signing.sign(message).to_bytes()
    }

    /// Reads an identity from a key file.
    ///
    /// The on-disk format is a single hex-encoded 32-byte seed, matching what
    /// the Nim server writes, so one file can be moved between the two
    /// implementations during testing.
    pub fn load(path: &std::path::Path) -> Result<Self, CryptoError> {
        let text = std::fs::read_to_string(path)
            .map_err(|error| CryptoError(format!("cannot read {}: {error}", path.display())))?;
        let seed = from_hex(text.trim())?;
        Self::from_seed(&seed)
    }

    /// Generates a fresh identity and writes it to `path` with mode 0600.
    ///
    /// The private key *is* this client's authorisation -- anyone who can read
    /// the file can impersonate it -- so it is never created word-readable.
    pub fn generate_and_save(path: &std::path::Path) -> Result<Self, CryptoError> {
        let identity = Self::generate();
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|error| {
                CryptoError(format!("cannot create {}: {error}", parent.display()))
            })?;
        }
        write_private(path, &to_hex(&identity.seed()))?;
        Ok(identity)
    }
}

#[cfg(unix)]
fn write_private(path: &std::path::Path, contents: &str) -> Result<(), CryptoError> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;

    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(path)
        .map_err(|error| CryptoError(format!("cannot write {}: {error}", path.display())))?;
    file.write_all(contents.as_bytes())
        .map_err(|error| CryptoError(format!("cannot write {}: {error}", path.display())))
}

#[cfg(not(unix))]
fn write_private(path: &std::path::Path, contents: &str) -> Result<(), CryptoError> {
    std::fs::write(path, contents)
        .map_err(|error| CryptoError(format!("cannot write {}: {error}", path.display())))
}

/// Verifies an Ed25519 signature.
///
/// Uses `verify_strict`, which additionally rejects small-order public keys and
/// non-canonical signatures. Plain verification accepts some malleable
/// encodings; there is no reason to allow that here.
pub fn verify(public_key: &[u8], message: &[u8], signature: &[u8]) -> Result<(), CryptoError> {
    if public_key.len() != PUB_KEY_LEN {
        return Err(CryptoError(format!(
            "public key must be {PUB_KEY_LEN} bytes, got {}",
            public_key.len()
        )));
    }
    if signature.len() != SIG_LEN {
        return Err(CryptoError(format!(
            "signature must be {SIG_LEN} bytes, got {}",
            signature.len()
        )));
    }
    let mut key_bytes = [0u8; PUB_KEY_LEN];
    key_bytes.copy_from_slice(public_key);
    let verifying = VerifyingKey::from_bytes(&key_bytes)
        .map_err(|exc| CryptoError(format!("invalid public key: {exc}")))?;
    let mut sig_bytes = [0u8; SIG_LEN];
    sig_bytes.copy_from_slice(signature);
    let sig = Signature::from_bytes(&sig_bytes);
    verifying
        .verify_strict(message, &sig)
        .map_err(|_| CryptoError("signature verification failed".into()))
}

/// An ephemeral X25519 key pair for one connection.
pub struct Ephemeral {
    secret: x25519_dalek::StaticSecret,
    public: x25519_dalek::PublicKey,
}

impl Ephemeral {
    pub fn generate() -> Self {
        let mut bytes = [0u8; KEY_LEN];
        getrandom::fill(&mut bytes).expect("the OS entropy source must be available");
        let secret = x25519_dalek::StaticSecret::from(bytes);
        let public = x25519_dalek::PublicKey::from(&secret);
        Self { secret, public }
    }

    pub fn public_key(&self) -> [u8; PUB_KEY_LEN] {
        self.public.to_bytes()
    }

    /// Computes the shared secret with the peer's ephemeral public key.
    ///
    /// A peer that sends a low-order point produces an all-zero secret; X25519
    /// in this crate already rejects that case, and we check again because a
    /// zero secret would make the derived keys attacker-known.
    pub fn diffie_hellman(&self, peer_public: &[u8]) -> Result<[u8; KEY_LEN], CryptoError> {
        if peer_public.len() != PUB_KEY_LEN {
            return Err(CryptoError(format!(
                "ephemeral public key must be {PUB_KEY_LEN} bytes, got {}",
                peer_public.len()
            )));
        }
        let mut peer_bytes = [0u8; PUB_KEY_LEN];
        peer_bytes.copy_from_slice(peer_public);
        let peer = x25519_dalek::PublicKey::from(peer_bytes);
        let shared = self.secret.diffie_hellman(&peer);
        if !shared.was_contributory() {
            return Err(CryptoError(
                "key agreement produced a non-contributory (all-zero) secret".into(),
            ));
        }
        Ok(shared.to_bytes())
    }
}

/// HKDF-SHA256 expansion.
pub fn hkdf_sha256(
    secret: &[u8],
    salt: &[u8],
    info: &[u8],
    length: usize,
) -> Result<Vec<u8>, CryptoError> {
    let hk = Hkdf::<Sha256>::new(Some(salt), secret);
    let mut out = vec![0u8; length];
    hk.expand(info, &mut out)
        .map_err(|_| CryptoError(format!("hkdf cannot expand to {length} bytes")))?;
    Ok(out)
}

/// AES-256-GCM seal. Returns `ciphertext || tag`, the same layout OpenSSL's
/// EVP interface produces on the Nim side.
pub fn aes_gcm_seal(
    key: &[u8],
    nonce: &[u8],
    plaintext: &[u8],
    aad: &[u8],
) -> Result<Vec<u8>, CryptoError> {
    let cipher = make_cipher(key, nonce)?;
    cipher
        .encrypt(
            nonce_ref(nonce)?,
            Payload {
                msg: plaintext,
                aad,
            },
        )
        .map_err(|_| CryptoError("aead encryption failed".into()))
}

/// AES-256-GCM open. Input is `ciphertext || tag`.
pub fn aes_gcm_open(
    key: &[u8],
    nonce: &[u8],
    sealed: &[u8],
    aad: &[u8],
) -> Result<Vec<u8>, CryptoError> {
    let cipher = make_cipher(key, nonce)?;
    cipher
        .decrypt(nonce_ref(nonce)?, Payload { msg: sealed, aad })
        .map_err(|_| CryptoError("record authentication failed".into()))
}

/// Builds the 96-bit GCM nonce from a byte slice.
///
/// `Nonce::from_slice` is deprecated in favour of `TryFrom`, which returns a
/// result instead of panicking on a wrong length.
fn nonce_ref(nonce: &[u8]) -> Result<&Nonce<U12>, CryptoError> {
    <&Nonce<U12>>::try_from(nonce)
        .map_err(|_| CryptoError(format!("nonce must be {NONCE_LEN} bytes")))
}

fn make_cipher(key: &[u8], nonce: &[u8]) -> Result<Aes256Gcm, CryptoError> {
    if key.len() != KEY_LEN {
        return Err(CryptoError(format!(
            "aes key must be {KEY_LEN} bytes, got {}",
            key.len()
        )));
    }
    if nonce.len() != NONCE_LEN {
        return Err(CryptoError(format!(
            "nonce must be {NONCE_LEN} bytes, got {}",
            nonce.len()
        )));
    }
    Aes256Gcm::new_from_slice(key).map_err(|_| CryptoError("bad aes key".into()))
}

/// Constant-time byte comparison.
///
/// The pin comparison must not leak a matching prefix through timing, so this
/// never exits early.
pub fn constant_time_eq(left: &[u8], right: &[u8]) -> bool {
    use subtle::ConstantTimeEq;
    if left.len() != right.len() {
        return false;
    }
    left.ct_eq(right).into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_round_trips() {
        let bytes = [0x00, 0x0f, 0xa5, 0xff];
        assert_eq!(to_hex(&bytes), "000fa5ff");
        assert_eq!(from_hex("000fa5ff").unwrap(), bytes);
        assert!(from_hex("abc").is_err());
        assert!(from_hex("zz").is_err());
    }

    #[test]
    fn signature_round_trips_and_rejects_tampering() {
        let identity = Identity::generate();
        let message = b"connector/1";
        let signature = identity.sign(message);
        assert!(verify(&identity.public_key(), message, &signature).is_ok());
        assert!(verify(&identity.public_key(), b"other", &signature).is_err());

        let other = Identity::generate();
        assert!(verify(&other.public_key(), message, &signature).is_err());
    }

    #[test]
    fn aead_round_trips_and_detects_tampering() {
        let key = [7u8; KEY_LEN];
        let nonce = [0u8; NONCE_LEN];
        let sealed = aes_gcm_seal(&key, &nonce, b"secret bytes", b"aad").unwrap();
        assert_eq!(
            aes_gcm_open(&key, &nonce, &sealed, b"aad").unwrap(),
            b"secret bytes"
        );
        assert!(aes_gcm_open(&key, &nonce, &sealed, b"other aad").is_err());

        let mut tampered = sealed.clone();
        tampered[0] ^= 1;
        assert!(aes_gcm_open(&key, &nonce, &tampered, b"aad").is_err());
    }

    #[test]
    fn ecdh_agrees_both_ways() {
        let alice = Ephemeral::generate();
        let bob = Ephemeral::generate();
        let a = alice.diffie_hellman(&bob.public_key()).unwrap();
        let b = bob.diffie_hellman(&alice.public_key()).unwrap();
        assert_eq!(a, b);
    }

    #[test]
    fn ecdh_rejects_low_order_point() {
        let alice = Ephemeral::generate();
        assert!(alice.diffie_hellman(&[0u8; PUB_KEY_LEN]).is_err());
    }

    #[test]
    fn hkdf_is_deterministic_and_separates_info() {
        let a = hkdf_sha256(b"secret", b"salt", b"connector c2s", KEY_LEN).unwrap();
        let b = hkdf_sha256(b"secret", b"salt", b"connector s2c", KEY_LEN).unwrap();
        let c = hkdf_sha256(b"secret", b"salt", b"connector c2s", KEY_LEN).unwrap();
        assert_eq!(a, c);
        assert_ne!(a, b);
    }
}

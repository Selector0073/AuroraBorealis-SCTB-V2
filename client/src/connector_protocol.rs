//! The connector protocol: transcript, record layer, and authenticated
//! key exchange.
//!
//! ## Wire exchange
//!
//! ```text
//!   client                                              server
//!     |  ---- clientHello ------------------------------>  |
//!     |      version, client ephemeral pub,              |
//!     |      client identity pub                         |
//!     |  <---------------------------- serverHello ----  |
//!     |      server ephemeral pub, server identity pub   |
//!     |  <---------------------------- serverFinish --   |
//!     |      Ed25519(serverSecret, transcript)           |
//!     |  ---- clientFinish --------------------------->   |
//!     |      Ed25519(clientSecret, transcript)           |
//!     |  ========== encrypted records ==========         |
//! ```
//!
//! `transcript = version || len:clientHello || len:serverHello`, signed by both
//! sides with their long-term keys.
//!
//! ## What each check buys
//!
//! * The client verifies the server's signature against a **pinned** public key.
//!   An attacker relaying the exchange cannot forge it, so a MITM is detected no
//!   matter how the ephemeral keys are manipulated.
//! * Both signatures cover both ephemeral keys, so an attacker cannot splice a
//!   handshake together from two different connections ("triple handshake").
//! * The ECDH secret is fed through HKDF with a direction-tagged `info` string,
//!   producing two independent keys. One key for both directions would let a
//!   reflected message decrypt as a valid record.
//! * Sequence numbers are implicit (never on the wire) for TX and explicit in the
//!   record header for RX, and are authenticated as AAD, so reordering, replay
//!   and truncation all fail.

use crate::connector_crypto as crypto;
use crate::connector_crypto::{
    CryptoError, Ephemeral, Identity, KEY_LEN, NONCE_LEN, PUB_KEY_LEN, TAG_LEN,
};
use crate::connector_framing::Channel;
use std::io::{self, Read, Write};

pub const PROTOCOL_VERSION: &str = "connector/1";

/// Record type bytes carried in the authenticated header.
///
/// The server sends `KIND_CLOSE` when it is shutting a connection down; a client
/// never originates it, so there is no constant for it here.
pub const KIND_QUERY: u8 = b'Q';
pub const KIND_ANSWER: u8 = b'A';

/// One direction's keys plus the counters that keep nonces unique.
pub struct Session {
    pub send_key: Vec<u8>,
    pub recv_key: Vec<u8>,
    pub send_seq: u64,
    pub recv_seq: u64,
    pub peer_public_key: Vec<u8>,
}

/// Builds the exact bytes both sides sign.
pub fn transcript(client_hello: &[u8], server_hello: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    for part in [PROTOCOL_VERSION.as_bytes(), client_hello, server_hello] {
        out.extend_from_slice(format!("{}:", part.len()).as_bytes());
        out.extend_from_slice(part);
    }
    out
}

/// `version | ephemeralPub | identityPub`, each length-prefixed.
pub fn build_hello(ephemeral_pub: &[u8], identity_pub: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    for part in [PROTOCOL_VERSION.as_bytes(), ephemeral_pub, identity_pub] {
        out.extend_from_slice(format!("{}:", part.len()).as_bytes());
        out.extend_from_slice(part);
    }
    out
}

/// Parses a hello, returning `(ephemeralPub, identityPub)`.
///
/// Strict: both fields must be exactly 32 bytes and there must be no trailing
/// bytes. A lenient parser here would let a peer smuggle data past the
/// transcript that both sides believe they agreed on.
pub fn parse_hello(hello: &[u8]) -> Result<(Vec<u8>, Vec<u8>), CryptoError> {
    let mut parts = Vec::new();
    let mut index = 0usize;
    for _ in 0..3 {
        let colon = hello[index..]
            .iter()
            .position(|byte| *byte == b':')
            .ok_or_else(|| CryptoError("malformed hello: missing length prefix".into()))?;
        let length_text = std::str::from_utf8(&hello[index..index + colon])
            .map_err(|_| CryptoError("malformed hello: non-numeric length".into()))?;
        let length: usize = length_text
            .parse()
            .map_err(|_| CryptoError("malformed hello: non-numeric length".into()))?;
        let start = index + colon + 1;
        if start + length > hello.len() {
            return Err(CryptoError(
                "malformed hello: field overruns message".into(),
            ));
        }
        parts.push(hello[start..start + length].to_vec());
        index = start + length;
    }
    if index != hello.len() {
        return Err(CryptoError("malformed hello: trailing bytes".into()));
    }
    if parts[0] != PROTOCOL_VERSION.as_bytes() {
        return Err(CryptoError(format!(
            "protocol version mismatch: peer offered '{}'",
            String::from_utf8_lossy(&parts[0])
        )));
    }
    if parts[1].len() != PUB_KEY_LEN || parts[2].len() != PUB_KEY_LEN {
        return Err(CryptoError("malformed hello: keys must be 32 bytes".into()));
    }
    Ok((parts[1].clone(), parts[2].clone()))
}

/// 12-byte GCM nonce: four zero bytes then the big-endian sequence number.
///
/// A counter, never a random nonce, guarantees uniqueness within a session, and
/// GCM fails catastrophically on nonce reuse. Separate keys per direction mean
/// the two counters cannot collide.
pub fn nonce_for(seq: u64) -> [u8; NONCE_LEN] {
    let mut nonce = [0u8; NONCE_LEN];
    nonce[4..].copy_from_slice(&seq.to_be_bytes());
    nonce
}

/// Additional authenticated data: the record header, sent in the clear but
/// covered by the tag so an attacker cannot relabel or reorder records.
fn aad_for(seq: u64, kind: u8) -> Vec<u8> {
    format!("{seq}:{}", kind as char).into_bytes()
}

impl Session {
    /// Seals a payload into a wire record.
    ///
    /// Layout: `kind(1) || seq(8, BE) || nonce(12) || ciphertext || tag(16)`
    pub fn encrypt_record(&mut self, kind: u8, payload: &[u8]) -> Result<Vec<u8>, CryptoError> {
        let nonce = nonce_for(self.send_seq);
        let sealed = crypto::aes_gcm_seal(
            &self.send_key,
            &nonce,
            payload,
            &aad_for(self.send_seq, kind),
        )?;
        let mut record = Vec::with_capacity(1 + 8 + NONCE_LEN + sealed.len());
        record.push(kind);
        record.extend_from_slice(&self.send_seq.to_be_bytes());
        record.extend_from_slice(&nonce);
        record.extend_from_slice(&sealed);
        self.send_seq += 1;
        Ok(record)
    }

    /// Opens a wire record, returning its type and plaintext.
    ///
    /// Rejects short records, replayed or future sequence numbers, and anything
    /// whose tag does not verify. Out-of-order records are rejected rather than
    /// buffered: the protocol is strictly request/response, so strict ordering
    /// costs nothing and removes replay as a category.
    pub fn decrypt_record(&mut self, record: &[u8]) -> Result<(u8, Vec<u8>), CryptoError> {
        const HEADER_LEN: usize = 1 + 8 + NONCE_LEN;
        if record.len() < HEADER_LEN + TAG_LEN {
            return Err(CryptoError("record too short".into()));
        }
        let kind = record[0];
        let mut seq_bytes = [0u8; 8];
        seq_bytes.copy_from_slice(&record[1..9]);
        let seq = u64::from_be_bytes(seq_bytes);
        if seq != self.recv_seq {
            return Err(CryptoError(format!(
                "unexpected record sequence number (got {seq}, expected {})",
                self.recv_seq
            )));
        }
        let nonce = &record[9..9 + NONCE_LEN];
        if !crypto::constant_time_eq(nonce, &nonce_for(seq)) {
            return Err(CryptoError(
                "record nonce does not match its sequence number".into(),
            ));
        }
        let sealed = &record[HEADER_LEN..];
        let plaintext = crypto::aes_gcm_open(&self.recv_key, nonce, sealed, &aad_for(seq, kind))?;
        // Advance only after the tag verified, so a forged record cannot
        // desynchronise the counter and wedge the connection.
        self.recv_seq += 1;
        Ok((kind, plaintext))
    }
}

/// Runs ECDH + HKDF and splits the output into two directional keys.
///
/// Public hellos are fed into the salt as well as the ECDH secret, so the keys
/// are bound to the exact handshake rather than to the shared secret alone.
fn derive_session(
    ephemeral: &Ephemeral,
    peer_ephemeral_pub: &[u8],
    client_hello: &[u8],
    server_hello: &[u8],
) -> Result<Session, CryptoError> {
    let shared = ephemeral.diffie_hellman(peer_ephemeral_pub)?;
    let mut salt = client_hello.to_vec();
    salt.push(b'|');
    salt.extend_from_slice(server_hello);

    let c2s = crypto::hkdf_sha256(&shared, &salt, b"connector c2s", KEY_LEN)?;
    let s2c = crypto::hkdf_sha256(&shared, &salt, b"connector s2c", KEY_LEN)?;

    Ok(Session {
        send_key: c2s,
        recv_key: s2c,
        send_seq: 0,
        recv_seq: 0,
        peer_public_key: Vec::new(),
    })
}

/// Client side of the handshake.
///
/// `server_pin` is the server's pinned 32-byte Ed25519 public key; a mismatch
/// aborts before any application data is sent. The client sends its own
/// signature only *after* the server has proven itself, so an impostor cannot
/// farm our signature to test stolen keys offline.
pub fn client_handshake<S: Read + Write>(
    channel: &mut Channel<S>,
    identity: &Identity,
    server_pin: &[u8],
) -> Result<Session, CryptoError> {
    if server_pin.len() != PUB_KEY_LEN {
        return Err(CryptoError(format!(
            "server pin must be {PUB_KEY_LEN} bytes (64 hex characters)"
        )));
    }

    let ephemeral = Ephemeral::generate();
    let client_hello = build_hello(&ephemeral.public_key(), &identity.public_key());
    channel.send(&client_hello)?;

    let server_hello = channel.recv()?;
    let (server_ephemeral_pub, server_identity_pub) = parse_hello(&server_hello)?;

    // Constant-time comparison: the pin is the only thing distinguishing the real
    // server from an impostor, so a byte-by-byte early exit would leak a prefix.
    if !crypto::constant_time_eq(&server_identity_pub, server_pin) {
        return Err(CryptoError("peer failed authentication".into()));
    }

    let signed = transcript(&client_hello, &server_hello);
    let server_sig = channel.recv()?;
    crypto::verify(server_pin, &signed, &server_sig)
        .map_err(|_| CryptoError("peer failed authentication".into()))?;

    channel.send(&identity.sign(&signed))?;

    let mut session = derive_session(
        &ephemeral,
        &server_ephemeral_pub,
        &client_hello,
        &server_hello,
    )?;
    session.peer_public_key = server_identity_pub;
    Ok(session)
}

/// Wraps a session into a request/response exchange over an established
/// channel, keeping the framer state that the handshake left behind.
pub struct Connection<S> {
    channel: Channel<S>,
    session: Session,
    request_counter: u32,
}

impl<S: Read + Write> Connection<S> {
    pub fn new(channel: Channel<S>, session: Session) -> Self {
        Self {
            channel,
            session,
            request_counter: 0,
        }
    }

    /// Sends one command and returns `(ok, text)`.
    pub fn exchange(
        &mut self,
        command: &str,
        args: &[String],
    ) -> Result<(bool, String), io::Error> {
        self.request_counter = self.request_counter.wrapping_add(1);
        let request_id = self.request_counter;
        let request = crate::connector_commands::encode_request(command, args, request_id);
        let record = self.session.encrypt_record(KIND_QUERY, &request)?;
        self.channel.send(&record)?;

        // The protocol is strictly request/response: exactly one answer record is
        // expected, and anything else is an error rather than something to skip.
        let payload = self.channel.recv()?;
        let (kind, plaintext) = self.session.decrypt_record(&payload)?;
        match kind {
            KIND_ANSWER => {
                let (got_id, ok, text) = crate::connector_commands::decode_response(&plaintext)?;
                if got_id != request_id {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        format!("response id {got_id} does not match request {request_id}"),
                    ));
                }
                Ok((ok, text))
            }
            other => Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("unexpected record type '{}'", other as char),
            )),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transcript_is_unambiguous() {
        let a = transcript(b"ab", b"c");
        let b = transcript(b"a", b"bc");
        assert_ne!(a, b);
    }

    #[test]
    fn hello_round_trips() {
        let hello = build_hello(&[1u8; 32], &[2u8; 32]);
        let (eph, id) = parse_hello(&hello).unwrap();
        assert_eq!(eph, vec![1u8; 32]);
        assert_eq!(id, vec![2u8; 32]);
    }

    #[test]
    fn hello_rejects_trailing_bytes_and_bad_lengths() {
        let mut hello = build_hello(&[1u8; 32], &[2u8; 32]);
        hello.push(b'x');
        assert!(parse_hello(&hello).is_err());
        assert!(parse_hello(b"connector/1").is_err());
    }

    #[test]
    fn nonce_encodes_sequence_big_endian() {
        let nonce = nonce_for(0x0102_0304_0506_0708);
        assert_eq!(&nonce[..4], &[0, 0, 0, 0]);
        assert_eq!(&nonce[4..], &[1, 2, 3, 4, 5, 6, 7, 8]);
    }

    #[test]
    fn records_round_trip_and_reject_replay_and_reorder() {
        let mut sender = Session {
            send_key: vec![9u8; KEY_LEN],
            recv_key: vec![9u8; KEY_LEN],
            send_seq: 0,
            recv_seq: 0,
            peer_public_key: Vec::new(),
        };
        let mut receiver = Session {
            send_key: vec![9u8; KEY_LEN],
            recv_key: vec![9u8; KEY_LEN],
            send_seq: 0,
            recv_seq: 0,
            peer_public_key: Vec::new(),
        };

        let first = sender.encrypt_record(KIND_QUERY, b"one").unwrap();
        let second = sender.encrypt_record(KIND_QUERY, b"two").unwrap();

        // Replay of the first record after the second was consumed must fail.
        assert_eq!(receiver.decrypt_record(&first).unwrap().1, b"one");
        let (kind, payload) = receiver.decrypt_record(&second).unwrap();
        assert_eq!(kind, KIND_QUERY);
        assert_eq!(payload, b"two");
        assert!(receiver.decrypt_record(&first).is_err());
    }

    #[test]
    fn record_rejects_wrong_kind_relabel() {
        let mut sender = Session {
            send_key: vec![3u8; KEY_LEN],
            recv_key: vec![3u8; KEY_LEN],
            send_seq: 0,
            recv_seq: 0,
            peer_public_key: Vec::new(),
        };
        let mut receiver = Session {
            send_key: vec![3u8; KEY_LEN],
            recv_key: vec![3u8; KEY_LEN],
            send_seq: 0,
            recv_seq: 0,
            peer_public_key: Vec::new(),
        };
        let mut record = sender.encrypt_record(KIND_QUERY, b"payload").unwrap();
        record[0] = KIND_ANSWER; // attacker relabels the record
        assert!(receiver.decrypt_record(&record).is_err());
    }
}

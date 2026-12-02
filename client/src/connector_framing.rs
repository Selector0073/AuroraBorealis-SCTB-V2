//! Length-prefixed record framing over a TCP stream.
//!
//! Every message is `u32 big-endian length || payload`. TCP is a byte stream, so
//! one read may deliver half a record or three of them; [`Framer`] accumulates
//! bytes and hands back complete payloads.
//!
//! The length prefix is attacker-controlled until the handshake completes, so
//! [`MAX_FRAME_LEN`] is enforced *before* any buffer is sized from it. Without
//! that check a peer could announce a 4 GiB frame and exhaust our memory.

use std::io::{self, Read, Write};

/// Size of the big-endian length prefix.
pub const HEADER_LEN: usize = 4;

/// Largest payload we will accept. Matches the Nim server.
pub const MAX_FRAME_LEN: usize = 8 * 1024 * 1024;

/// Accumulates stream bytes and yields complete frames.
pub struct Framer {
    buffer: Vec<u8>,
    cursor: usize,
    max_frame_len: usize,
}

impl Default for Framer {
    fn default() -> Self {
        Self::new(MAX_FRAME_LEN)
    }
}

impl Framer {
    pub fn new(max_frame_len: usize) -> Self {
        Self {
            buffer: Vec::new(),
            cursor: 0,
            max_frame_len,
        }
    }

    /// Bytes received but not yet consumed.
    pub fn pending(&self) -> usize {
        self.buffer.len() - self.cursor
    }

    /// Appends bytes read from the socket.
    pub fn feed(&mut self, chunk: &[u8]) {
        // Compact before growing: otherwise a long-lived connection would keep
        // the whole history in memory while the cursor creeps forward.
        if self.cursor > 0 {
            self.buffer.drain(..self.cursor);
            self.cursor = 0;
        }
        self.buffer.extend_from_slice(chunk);
    }

    /// Returns the next complete payload, or `None` if more bytes are needed.
    ///
    /// A `Some(Err(_))` result is fatal: the length prefix asked for a frame
    /// larger than `max_frame_len`, and the stream cannot be resynchronised.
    pub fn next_frame(&mut self) -> Option<io::Result<Vec<u8>>> {
        let available = self.pending();
        if available < HEADER_LEN {
            return None;
        }
        let mut len_bytes = [0u8; HEADER_LEN];
        len_bytes.copy_from_slice(&self.buffer[self.cursor..self.cursor + HEADER_LEN]);
        let len = u32::from_be_bytes(len_bytes) as usize;

        if len > self.max_frame_len {
            return Some(Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "frame of {len} bytes exceeds the {}-byte limit",
                    self.max_frame_len
                ),
            )));
        }
        if available < HEADER_LEN + len {
            return None;
        }

        let start = self.cursor + HEADER_LEN;
        let payload = self.buffer[start..start + len].to_vec();
        self.cursor = start + len;
        if self.cursor == self.buffer.len() {
            self.buffer.clear();
            self.cursor = 0;
        }
        Some(Ok(payload))
    }
}

/// Wraps a payload in its length prefix.
pub fn encode_frame(payload: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(HEADER_LEN + payload.len());
    out.extend_from_slice(&(payload.len() as u32).to_be_bytes());
    out.extend_from_slice(payload);
    out
}

/// A framed, unbuffered byte channel over any readable/writable stream.
///
/// Deliberately unbuffered at the transport level: the framer *is* our buffer,
/// and layering a second one on top would break the one-frame-at-a-time
/// handshake ordering.
pub struct Channel<S> {
    stream: S,
    framer: Framer,
}

impl<S: Read + Write> Channel<S> {
    pub fn new(stream: S) -> Self {
        Self {
            stream,
            framer: Framer::default(),
        }
    }

    /// Sends one framed message.
    pub fn send(&mut self, payload: &[u8]) -> io::Result<()> {
        self.stream.write_all(&encode_frame(payload))?;
        self.stream.flush()
    }

    /// Reads the next complete message, blocking as needed.
    pub fn recv(&mut self) -> io::Result<Vec<u8>> {
        loop {
            if let Some(frame) = self.framer.next_frame() {
                return frame;
            }
            let mut chunk = [0u8; 16 * 1024];
            let n = self.stream.read(&mut chunk)?;
            if n == 0 {
                return Err(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "peer closed the connection",
                ));
            }
            self.framer.feed(&chunk[..n]);
        }
    }
}

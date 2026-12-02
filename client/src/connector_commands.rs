//! Command request/response encoding.
//!
//! The server owns the command set; the client only needs to frame requests and
//! parse replies. Both layouts are explicit and strict, so two peers can never
//! disagree about where a message ends.

use std::io;

/// `id(u32) | len(u32) command | count(u16) { len(u32) arg }`
pub fn encode_request(command: &str, args: &[String], request_id: u32) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&request_id.to_be_bytes());
    out.extend_from_slice(&(command.len() as u32).to_be_bytes());
    out.extend_from_slice(command.as_bytes());
    out.extend_from_slice(&(args.len() as u16).to_be_bytes());
    for arg in args {
        out.extend_from_slice(&(arg.len() as u32).to_be_bytes());
        out.extend_from_slice(arg.as_bytes());
    }
    out
}

/// `id(u32) | ok(u8) | len(u32) text`
///
/// The server is the only side that emits responses, so this lives here to
/// document the layout next to `decode_response` rather than to be called by
/// the client. The tests use it to round-trip the encoding.
#[cfg(test)]
pub fn encode_response(request_id: u32, ok: bool, text: &str) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&request_id.to_be_bytes());
    out.push(u8::from(ok));
    out.extend_from_slice(&(text.len() as u32).to_be_bytes());
    out.extend_from_slice(text.as_bytes());
    out
}

fn take<'a>(data: &'a [u8], index: &mut usize, count: usize) -> io::Result<&'a [u8]> {
    if *index + count > data.len() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "truncated response",
        ));
    }
    let slice = &data[*index..*index + count];
    *index += count;
    Ok(slice)
}

fn read_u32(data: &[u8], index: &mut usize) -> io::Result<u32> {
    let raw = take(data, index, 4)?;
    Ok(u32::from_be_bytes([raw[0], raw[1], raw[2], raw[3]]))
}

/// Strict decoder: trailing bytes are an error.
pub fn decode_response(payload: &[u8]) -> io::Result<(u32, bool, String)> {
    let mut index = 0usize;
    let request_id = read_u32(payload, &mut index)?;
    let ok_byte = take(payload, &mut index, 1)?[0];
    if ok_byte > 1 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("invalid ok flag {ok_byte}"),
        ));
    }
    let text_len = read_u32(payload, &mut index)? as usize;
    let text = take(payload, &mut index, text_len)?;
    if index != payload.len() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "trailing bytes after response",
        ));
    }
    let text = String::from_utf8(text.to_vec())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "response is not UTF-8"))?;
    Ok((request_id, ok_byte == 1, text))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn request_layout_is_exact() {
        let args = vec!["alpha".to_string(), "beta".to_string()];
        let encoded = encode_request("echo", &args, 7);
        // 4 id + 4 name len + 4 name + 2 count + (4+5) + (4+4)
        assert_eq!(encoded.len(), 4 + 4 + 4 + 2 + 9 + 8);
        assert_eq!(&encoded[..4], &7u32.to_be_bytes());
        assert_eq!(&encoded[4..8], &4u32.to_be_bytes());
        assert_eq!(&encoded[8..12], b"echo");
        assert_eq!(&encoded[12..14], &2u16.to_be_bytes());
    }

    #[test]
    fn response_round_trips() {
        let encoded = encode_response(42, true, "pong");
        let (id, ok, text) = decode_response(&encoded).unwrap();
        assert_eq!(id, 42);
        assert!(ok);
        assert_eq!(text, "pong");
    }

    #[test]
    fn response_rejects_trailing_bytes_and_bad_flags() {
        let mut encoded = encode_response(1, false, "err");
        encoded.push(0);
        assert!(decode_response(&encoded).is_err());

        let mut bad_flag = encode_response(1, true, "x");
        bad_flag[4] = 9;
        assert!(decode_response(&bad_flag).is_err());
    }
}

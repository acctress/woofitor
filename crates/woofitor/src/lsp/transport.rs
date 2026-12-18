use serde_json::Value;
use std::io::{self, BufRead, ErrorKind, Write};

const MAX_MESSAGE_BYTES: usize = 256 * 1024 * 1024;

pub fn read_message(input: &mut impl BufRead) -> io::Result<Option<Value>> {
    let mut length = None;
    let mut line = String::new();
    loop {
        line.clear();
        if input.read_line(&mut line)? == 0 {
            return if length.is_none() {
                Ok(None)
            } else {
                Err(ErrorKind::UnexpectedEof.into())
            };
        }
        let header = line.trim_end_matches(['\r', '\n']);
        if header.is_empty() {
            break;
        }
        let Some((name, value)) = header.split_once(':') else {
            return Err(invalid(format!("malformed header {header:?}")));
        };
        if name.trim().eq_ignore_ascii_case("content-length") {
            let parsed: usize = value
                .trim()
                .parse()
                .map_err(|_| invalid(format!("bad Content-Length {value:?}")))?;
            if parsed > MAX_MESSAGE_BYTES {
                return Err(invalid(format!("message of {parsed} bytes is too large")));
            }
            length = Some(parsed);
        }
    }
    let length = length.ok_or_else(|| invalid("missing Content-Length".into()))?;
    let mut body = vec![0; length];
    input.read_exact(&mut body)?;
    serde_json::from_slice(&body)
        .map(Some)
        .map_err(|e| invalid(e.to_string()))
}

pub fn write_message(output: &mut impl Write, message: &Value) -> io::Result<()> {
    let body = serde_json::to_vec(message).map_err(|e| invalid(e.to_string()))?;
    write!(output, "Content-Length: {}\r\n\r\n", body.len())?;
    output.write_all(&body)?;
    output.flush()
}

fn invalid(message: String) -> io::Error {
    io::Error::new(ErrorKind::InvalidData, message)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::io::Cursor;

    #[test]
    fn round_trips_messages() {
        let mut wire = Vec::new();
        let first = json!({"jsonrpc": "2.0", "method": "a", "params": {"text": "é😀"}});
        let second = json!({"jsonrpc": "2.0", "id": 1, "result": null});
        write_message(&mut wire, &first).unwrap();
        write_message(&mut wire, &second).unwrap();

        let mut input = Cursor::new(wire);
        assert_eq!(read_message(&mut input).unwrap(), Some(first));
        assert_eq!(read_message(&mut input).unwrap(), Some(second));
        assert_eq!(read_message(&mut input).unwrap(), None);
    }

    #[test]
    fn accepts_extra_headers_in_any_case() {
        let body = r#"{"id":2}"#;
        let wire = format!(
            "content-length: {}\r\nContent-Type: application/vscode-jsonrpc; charset=utf-8\r\n\r\n{body}",
            body.len()
        );
        let message = read_message(&mut Cursor::new(wire)).unwrap();
        assert_eq!(message, Some(json!({"id": 2})));
    }

    #[test]
    fn rejects_broken_input() {
        for wire in [
            "Content-Length: 10\r\n\r\n{}",
            "Content-Length: x\r\n\r\n{}",
            "Bogus\r\n\r\n{}",
            "Content-Type: a\r\n\r\n{}",
            "Content-Length: 2\r\n\r\n{]",
            "Content-Length: 999999999999\r\n\r\n",
        ] {
            assert!(read_message(&mut Cursor::new(wire)).is_err(), "{wire:?}");
        }
    }
}

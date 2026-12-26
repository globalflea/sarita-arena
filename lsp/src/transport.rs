// Copyright (c) 2026 the Sarita project authors

//! LSP `Content-Length` message framing over byte streams.

use std::io::{self, BufRead, Write};

use serde_json::Value;
use thiserror::Error;

/// Largest LSP JSON-RPC payload accepted on input (16 MiB).
pub const MAX_MESSAGE_BYTES: usize = 16 * 1024 * 1024;

/// Maximum header lines accepted before the blank header separator.
const MAX_HEADER_LINES: usize = 32;

/// Maximum length of a single header line in bytes.
const MAX_HEADER_LINE_BYTES: usize = 1024;

/// Errors returned while reading or writing a framed LSP message.
#[derive(Debug, Error)]
pub enum TransportError {
    /// Underlying stream I/O failure.
    #[error("I/O error: {0}")]
    Io(#[from] io::Error),
    /// Missing `Content-Length` header.
    #[error("missing Content-Length header")]
    MissingContentLength,
    /// Unparseable `Content-Length` header value.
    #[error("invalid Content-Length header: {0}")]
    InvalidContentLength(String),
    /// Payload exceeds [`MAX_MESSAGE_BYTES`] or header block exceeds limits.
    #[error("LSP frame exceeds size limit ({0} bytes)")]
    FrameTooLarge(usize),
    /// Payload is not valid JSON.
    #[error("invalid JSON payload: {0}")]
    Json(#[from] serde_json::Error),
}

/// Reads one `Content-Length`-framed JSON-RPC message from `reader`, returning `Ok(None)` at clean EOF.
pub fn read_message(reader: &mut impl BufRead) -> Result<Option<Value>, TransportError> {
    let mut content_length: Option<usize> = None;
    let mut saw_any_byte = false;

    for _ in 0..MAX_HEADER_LINES {
        let mut line = String::new();
        let bytes_read = read_bounded_line(reader, &mut line)?;
        if bytes_read == 0 {
            return if saw_any_byte {
                Err(TransportError::Io(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "EOF inside LSP headers",
                )))
            } else {
                Ok(None)
            };
        }
        saw_any_byte = true;
        let trimmed = line.trim_end_matches(['\r', '\n']);
        if trimmed.is_empty() {
            let len = content_length.ok_or(TransportError::MissingContentLength)?;
            if len > MAX_MESSAGE_BYTES {
                return Err(TransportError::FrameTooLarge(len));
            }
            let mut body = vec![0_u8; len];
            reader.read_exact(&mut body)?;
            let parsed = serde_json::from_slice(&body)?;
            return Ok(Some(parsed));
        }
        if let Some((name, raw_value)) = trimmed.split_once(':')
            && name.trim().eq_ignore_ascii_case("Content-Length")
        {
            let value_text = raw_value.trim();
            let parsed_len = value_text
                .parse::<usize>()
                .map_err(|_| TransportError::InvalidContentLength(value_text.to_owned()))?;
            content_length = Some(parsed_len);
        }
    }

    Err(TransportError::FrameTooLarge(MAX_HEADER_LINES))
}

/// Writes one `Content-Length`-framed JSON-RPC message to `writer` and flushes it.
pub fn write_message(writer: &mut impl Write, message: &Value) -> Result<(), TransportError> {
    let payload = serde_json::to_vec(message)?;
    write!(writer, "Content-Length: {}\r\n\r\n", payload.len())?;
    writer.write_all(&payload)?;
    writer.flush()?;
    Ok(())
}

fn read_bounded_line(reader: &mut impl BufRead, out: &mut String) -> Result<usize, TransportError> {
    let mut raw = Vec::new();
    loop {
        let available = reader.fill_buf()?;
        if available.is_empty() {
            break;
        }
        if let Some(newline_pos) = available.iter().position(|&b| b == b'\n') {
            let take = newline_pos + 1;
            if raw.len().saturating_add(take) > MAX_HEADER_LINE_BYTES {
                return Err(TransportError::FrameTooLarge(MAX_HEADER_LINE_BYTES));
            }
            raw.extend_from_slice(&available[..take]);
            reader.consume(take);
            break;
        }
        let len = available.len();
        if raw.len().saturating_add(len) > MAX_HEADER_LINE_BYTES {
            return Err(TransportError::FrameTooLarge(MAX_HEADER_LINE_BYTES));
        }
        raw.extend_from_slice(available);
        reader.consume(len);
    }
    let total = raw.len();
    *out = String::from_utf8_lossy(&raw).into_owned();
    Ok(total)
}

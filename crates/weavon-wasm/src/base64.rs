//! A small base64 codec for binary inputs, outputs and media files.
//!
//! The decoder accepts the standard alphabet (`+` and `/`) and the URL-safe
//! alphabet (`-` and `_`), with or without `=` padding. It skips ASCII
//! white space, so text with line breaks also decodes. It stops as soon as
//! the output passes the limit, so a large input cannot use much memory.

#![forbid(unsafe_code)]

use std::fmt;

/// Why [`decode`] rejected its input.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DecodeError {
    /// The decoded bytes pass the limit.
    TooLarge {
        /// The limit in bytes.
        limit: usize,
    },
    /// A byte is not part of the base64 alphabet, or a byte follows the
    /// padding.
    InvalidByte {
        /// The byte position in the input text.
        index: usize,
    },
    /// The number of base64 characters or `=` characters is not valid.
    InvalidLength,
}

impl fmt::Display for DecodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DecodeError::TooLarge { limit } => {
                write!(f, "decodes to more than the limit of {limit} bytes")
            }
            DecodeError::InvalidByte { index } => {
                write!(f, "has a byte that is not base64 at position {index}")
            }
            DecodeError::InvalidLength => f.write_str("has a length that is not valid base64"),
        }
    }
}

/// Returns the 6-bit value of one base64 character.
fn sextet(byte: u8) -> Option<u8> {
    match byte {
        b'A'..=b'Z' => Some(byte - b'A'),
        b'a'..=b'z' => Some(byte - b'a' + 26),
        b'0'..=b'9' => Some(byte - b'0' + 52),
        b'+' | b'-' => Some(62),
        b'/' | b'_' => Some(63),
        _ => None,
    }
}

/// Decodes base64 text. The result has at most `limit` bytes.
pub(crate) fn decode(text: &str, limit: usize) -> Result<Vec<u8>, DecodeError> {
    let mut out = Vec::with_capacity((text.len() / 4 * 3).min(limit));
    let mut group = [0u8; 4];
    let mut filled = 0;
    let mut padding = 0;
    for (index, byte) in text.bytes().enumerate() {
        if byte.is_ascii_whitespace() {
            continue;
        }
        if byte == b'=' {
            padding += 1;
            if padding > 2 {
                return Err(DecodeError::InvalidLength);
            }
            continue;
        }
        if padding > 0 {
            return Err(DecodeError::InvalidByte { index });
        }
        group[filled] = sextet(byte).ok_or(DecodeError::InvalidByte { index })?;
        filled += 1;
        if filled == 4 {
            push(&mut out, &group, 3, limit)?;
            filled = 0;
        }
    }
    let tail = match filled {
        0 => 0,
        2 => 1,
        3 => 2,
        _ => return Err(DecodeError::InvalidLength),
    };
    // Padding is optional. When it is present, it completes the last group.
    if padding > 0 && filled + padding != 4 {
        return Err(DecodeError::InvalidLength);
    }
    push(&mut out, &group, tail, limit)?;
    Ok(out)
}

/// Adds the first `count` bytes of a group of four characters.
fn push(out: &mut Vec<u8>, group: &[u8; 4], count: usize, limit: usize) -> Result<(), DecodeError> {
    if out.len() + count > limit {
        return Err(DecodeError::TooLarge { limit });
    }
    let bytes = [
        (group[0] << 2) | (group[1] >> 4),
        (group[1] << 4) | (group[2] >> 2),
        (group[2] << 6) | group[3],
    ];
    out.extend_from_slice(&bytes[..count]);
    Ok(())
}

/// Encodes bytes using the standard base64 alphabet with `=` padding.
pub(crate) fn encode(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b0 = u32::from(chunk[0]);
        let b1 = chunk.get(1).copied().map_or(0, u32::from);
        let b2 = chunk.get(2).copied().map_or(0, u32::from);
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(char::from(ALPHABET[((triple >> 18) & 63) as usize]));
        out.push(char::from(ALPHABET[((triple >> 12) & 63) as usize]));
        if chunk.len() > 1 {
            out.push(char::from(ALPHABET[((triple >> 6) & 63) as usize]));
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(char::from(ALPHABET[(triple & 63) as usize]));
        } else {
            out.push('=');
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_and_round_trips_each_tail_length() {
        assert_eq!(encode(b""), "");
        assert_eq!(encode(b"M"), "TQ==");
        assert_eq!(encode(b"Ma"), "TWE=");
        assert_eq!(encode(b"Man"), "TWFu");
        let bytes: Vec<u8> = (0u8..=255).collect();
        let encoded = encode(&bytes);
        assert_eq!(decode(&encoded, bytes.len()), Ok(bytes));
    }

    #[test]
    fn decodes_each_tail_length_with_and_without_padding() {
        assert_eq!(decode("", 10), Ok(Vec::new()));
        assert_eq!(decode("TWFu", 10), Ok(b"Man".to_vec()));
        assert_eq!(decode("TWE=", 10), Ok(b"Ma".to_vec()));
        assert_eq!(decode("TWE", 10), Ok(b"Ma".to_vec()));
        assert_eq!(decode("TQ==", 10), Ok(b"M".to_vec()));
        assert_eq!(decode("TQ", 10), Ok(b"M".to_vec()));
        assert_eq!(decode("TW\nFu\r\n", 10), Ok(b"Man".to_vec()));
    }

    #[test]
    fn decodes_both_alphabets() {
        assert_eq!(decode("+/8=", 10), Ok(vec![0xfb, 0xff]));
        assert_eq!(decode("-_8", 10), Ok(vec![0xfb, 0xff]));
    }

    #[test]
    fn rejects_bad_text_and_large_output() {
        assert_eq!(
            decode("TW!u", 10),
            Err(DecodeError::InvalidByte { index: 2 })
        );
        assert_eq!(
            decode("TQ==TQ==", 10),
            Err(DecodeError::InvalidByte { index: 4 })
        );
        assert_eq!(decode("T", 10), Err(DecodeError::InvalidLength));
        assert_eq!(decode("TWFu=", 10), Err(DecodeError::InvalidLength));
        assert_eq!(decode("TQ===", 10), Err(DecodeError::InvalidLength));
        assert_eq!(
            decode("TWFuTWFu", 5),
            Err(DecodeError::TooLarge { limit: 5 })
        );
    }
}

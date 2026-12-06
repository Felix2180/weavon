//! JSON string unescaping shared between the fast decoder and the tape parser.

use crate::Text;

/// Decodes the escapes of a JSON string literal, returning `None` on invalid escape syntax.
pub fn unescape(raw: &str) -> Option<Text> {
    let mut out = Text::default();
    let mut rest = raw;
    while let Some(index) = rest.find('\\') {
        out.push_str(&rest[..index]);
        let bytes = rest.as_bytes();
        let escape = bytes.get(index + 1).copied()?;
        let mut next = index + 2;
        match escape {
            b'"' => out.push('"'),
            b'\\' => out.push('\\'),
            b'/' => out.push('/'),
            b'b' => out.push('\u{8}'),
            b'f' => out.push('\u{c}'),
            b'n' => out.push('\n'),
            b'r' => out.push('\r'),
            b't' => out.push('\t'),
            b'u' => {
                let unit = hex4(bytes, next)?;
                next += 4;
                let code = match unit {
                    0xD800..=0xDBFF => {
                        if bytes.get(next) != Some(&b'\\') || bytes.get(next + 1) != Some(&b'u') {
                            return None;
                        }
                        let low = hex4(bytes, next + 2)?;
                        if !(0xDC00..=0xDFFF).contains(&low) {
                            return None;
                        }
                        next += 6;
                        0x10000 + ((unit - 0xD800) << 10) + (low - 0xDC00)
                    }
                    0xDC00..=0xDFFF => return None,
                    _ => unit,
                };
                out.push(char::from_u32(code)?);
            }
            _ => return None,
        }
        rest = rest.get(next..)?;
    }
    out.push_str(rest);
    Some(out)
}

fn hex4(bytes: &[u8], at: usize) -> Option<u32> {
    let digits = bytes.get(at..at + 4)?;
    digits.iter().try_fold(0u32, |acc, &byte| {
        let digit = (byte as char).to_digit(16)?;
        Some(acc * 16 + digit)
    })
}

//! JSON string unescaping shared between the fast decoder and the tape parser.

use crate::Text;

/// Decodes the escapes of a JSON string literal, returning `None` on invalid escape syntax.
pub fn unescape(raw: &str) -> Option<Text> {
    let mut out = Text::default();
    decode(raw, |part| out.push_str(part))?;
    Some(out)
}

/// Returns the length in bytes of the decoded text of a JSON string literal
/// without decoding it, or `None` on invalid escape syntax.
pub fn unescaped_len(raw: &str) -> Option<usize> {
    let mut len = 0;
    decode(raw, |part| len += part.len())?;
    Some(len)
}

fn decode(raw: &str, mut emit: impl FnMut(&str)) -> Option<()> {
    let mut rest = raw;
    while let Some(index) = rest.find('\\') {
        emit(&rest[..index]);
        let bytes = rest.as_bytes();
        let escape = bytes.get(index + 1).copied()?;
        let mut next = index + 2;
        match escape {
            b'"' => push_char('"', &mut emit),
            b'\\' => push_char('\\', &mut emit),
            b'/' => push_char('/', &mut emit),
            b'b' => push_char('\u{8}', &mut emit),
            b'f' => push_char('\u{c}', &mut emit),
            b'n' => push_char('\n', &mut emit),
            b'r' => push_char('\r', &mut emit),
            b't' => push_char('\t', &mut emit),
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
                push_char(char::from_u32(code)?, &mut emit);
            }
            _ => return None,
        }
        rest = rest.get(next..)?;
    }
    emit(rest);
    Some(())
}

fn push_char(c: char, emit: &mut impl FnMut(&str)) {
    emit(c.encode_utf8(&mut [0; 4]));
}

fn hex4(bytes: &[u8], at: usize) -> Option<u32> {
    let digits = bytes.get(at..at + 4)?;
    digits.iter().try_fold(0u32, |acc, &byte| {
        let digit = (byte as char).to_digit(16)?;
        Some(acc * 16 + digit)
    })
}

use super::*;

/// Truncates `text` to at most `max_bytes` UTF-8 bytes on a char boundary.
pub(super) fn truncate_utf8(text: &str, max_bytes: usize) -> &str {
    if text.len() <= max_bytes {
        return text;
    }
    let mut cut = max_bytes;
    while cut > 0 && !text.is_char_boundary(cut) {
        cut -= 1;
    }
    str_to(text, cut)
}

/// Splits `args` on top-level commas (outside nested parentheses and quotes).
pub(super) fn split_top_level_commas(args: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let bytes = args.as_bytes();
    let mut i = 0;
    let mut start = 0;
    let mut depth = 0usize;
    let mut quote: Option<u8> = None;
    while let Some(&b) = bytes.get(i) {
        if let Some(q) = quote {
            if b == b'\\' && i + 1 < bytes.len() {
                i += 2;
                continue;
            }
            if b == q {
                quote = None;
            }
            i += 1;
            continue;
        }
        match b {
            b'"' | b'\'' => quote = Some(b),
            b'(' => depth += 1,
            b')' => depth = depth.saturating_sub(1),
            b',' if depth == 0 => {
                out.push(str_range(args, start, i));
                start = i + 1;
            }
            _ => {}
        }
        i += 1;
    }
    out.push(str_from(args, start));
    out
}

pub(super) fn parse_css_string(s: &str, start: usize) -> Option<(String, usize)> {
    let bytes = s.as_bytes();
    let quote = *bytes.get(start)?;
    let mut i = start + 1;
    let mut out = String::new();
    while i < bytes.len() {
        let b = bytes[i];
        if b == quote {
            return Some((out, i + 1));
        }
        if b == b'\\' && i + 1 < bytes.len() {
            i += 1;
            let esc = bytes[i];
            match esc {
                b'n' | b'r' => {
                    out.push(' ');
                    i += 1;
                }
                b't' => {
                    out.push(' ');
                    i += 1;
                }
                b'"' | b'\'' | b'\\' => {
                    out.push(esc as char);
                    i += 1;
                }
                c if c.is_ascii_hexdigit() => {
                    let hex_start = i;
                    while i < bytes.len() && i - hex_start < 6 && bytes[i].is_ascii_hexdigit() {
                        i += 1;
                    }
                    if let Ok(code) = u32::from_str_radix(str_range(s, hex_start, i), 16)
                        && let Some(ch) = char::from_u32(code)
                    {
                        out.push(if ch == '\n' || ch == '\r' { ' ' } else { ch });
                    }
                    if bytes.get(i).is_some_and(u8::is_ascii_whitespace) {
                        i += 1;
                    }
                }
                _ => {
                    let ch = str_from(s, i).chars().next().unwrap_or('\0');
                    out.push(ch);
                    i += ch.len_utf8();
                }
            }
            continue;
        }
        let ch = str_from(s, i).chars().next().unwrap_or('\0');
        out.push(ch);
        i += ch.len_utf8();
    }
    Some((out, i))
}

pub(super) fn scan_parens(s: &str, open: usize) -> Option<(&str, usize)> {
    let bytes = s.as_bytes();
    if bytes.get(open) != Some(&b'(') {
        return None;
    }
    let mut depth = 1usize;
    let mut i = open + 1;
    let mut quote: Option<u8> = None;
    while let Some(&b) = bytes.get(i) {
        if let Some(q) = quote {
            if b == b'\\' && i + 1 < bytes.len() {
                i += 2;
                continue;
            }
            if b == q {
                quote = None;
            }
            i += 1;
            continue;
        }
        match b {
            b'"' | b'\'' => quote = Some(b),
            b'(' => depth += 1,
            b')' => {
                depth -= 1;
                if depth == 0 {
                    return Some((str_range(s, open + 1, i), i + 1));
                }
            }
            _ => {}
        }
        i += 1;
    }
    None
}

pub(super) fn is_css_ident(s: &str) -> bool {
    !s.is_empty()
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

pub(in super::super) fn split_tokens(value: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut depth = 0usize;
    let mut start: Option<usize> = None;
    for (idx, c) in value.char_indices() {
        match c {
            '(' => {
                if start.is_none() {
                    start = Some(idx);
                }
                depth += 1;
            }
            ')' => {
                if start.is_none() {
                    start = Some(idx);
                }
                depth = depth.saturating_sub(1);
            }
            c if c.is_ascii_whitespace() && depth == 0 => {
                if let Some(from) = start.take() {
                    out.push(str_range(value, from, idx));
                }
            }
            _ => {
                if start.is_none() {
                    start = Some(idx);
                }
            }
        }
    }
    if let Some(from) = start {
        out.push(str_from(value, from));
    }
    out
}

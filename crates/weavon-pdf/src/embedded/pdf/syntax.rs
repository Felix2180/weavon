use super::*;

/// A number in a content stream or a dictionary: at most two decimals and
/// no trailing zeros. A value that is not finite writes as `0`, and a very
/// large value writes as [`Num::LIMIT`], so the PDF syntax stays valid.
pub(in super::super) struct Num(pub(in super::super) f64);

impl Num {
    /// The largest absolute value. It is far above any page coordinate and
    /// far below the integer limit of PDF readers.
    pub(super) const LIMIT: f64 = 1e9;
}

impl fmt::Display for Num {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let value = if self.0.is_finite() {
            self.0.clamp(-Self::LIMIT, Self::LIMIT)
        } else {
            0.0
        };
        let value = (value * 100.0).round() / 100.0;
        if value.fract() == 0.0 {
            return write!(f, "{}", value as i64);
        }
        let text = format!("{value:.2}");
        f.write_str(text.trim_end_matches('0'))
    }
}

/// Appends bytes as a PDF literal string. Bytes outside printable ASCII
/// become octal escapes, so the content stream stays ASCII.
pub(in super::super) fn push_literal(out: &mut String, bytes: &[u8]) {
    out.push('(');
    for &byte in bytes {
        match byte {
            b'(' | b')' | b'\\' => {
                out.push('\\');
                out.push(char::from(byte));
            }
            0x20..=0x7E => out.push(char::from(byte)),
            _ => {
                let _ = write!(out, "\\{byte:03o}");
            }
        }
    }
    out.push(')');
}

/// Returns a PDF text string in UTF-16BE with a byte order mark.
pub(in super::super) fn text_string(text: &str) -> String {
    let mut out = String::from("<FEFF");
    for unit in text.encode_utf16() {
        let _ = write!(out, "{unit:04X}");
    }
    out.push('>');
    out
}

/// Returns a URI as a literal string. Bytes outside visible ASCII become
/// percent escapes, as the URI action requires 7-bit ASCII.
pub(super) fn uri_string(uri: &str) -> String {
    let mut ascii = Vec::with_capacity(uri.len());
    for &byte in uri.trim().as_bytes() {
        if (0x21..=0x7E).contains(&byte) {
            ascii.push(byte);
        } else {
            ascii.extend(format!("%{byte:02X}").bytes());
        }
    }
    let mut out = String::new();
    push_literal(&mut out, &ascii);
    out
}

/// Formats an `i64` in decimal into `out` without `core::fmt`.
#[inline(never)]
pub(crate) fn push_i64(out: &mut String, v: i64) {
    if v < 0 {
        out.push('-');
    }
    push_u64(out, v.unsigned_abs());
}

/// Appends 4 lowercase hex digits for `v` without `core::fmt`.
#[inline(never)]
pub(crate) fn push_hex_u16(out: &mut String, v: u16) {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    out.push(HEX[((v >> 12) & 0x0f) as usize] as char);
    out.push(HEX[((v >> 8) & 0x0f) as usize] as char);
    out.push(HEX[((v >> 4) & 0x0f) as usize] as char);
    out.push(HEX[(v & 0x0f) as usize] as char);
}

/// Formats a PDF number (`Num`) into `out` without `core::fmt`.
#[inline(never)]
pub(crate) fn push_num(out: &mut String, value: f64) {
    if !value.is_finite() {
        out.push('0');
        return;
    }
    let scaled = (value.clamp(-Num::LIMIT, Num::LIMIT) * 100.0).round();
    if scaled == 0.0 {
        out.push('0');
        return;
    }
    let neg = scaled < 0.0;
    let abs = scaled.abs() as u64;
    if neg {
        out.push('-');
    }
    let whole = abs / 100;
    let frac = abs % 100;
    push_u64(out, whole);
    if frac != 0 {
        out.push('.');
        if frac.is_multiple_of(10) {
            out.push((b'0' + (frac / 10) as u8) as char);
        } else {
            out.push((b'0' + (frac / 10) as u8) as char);
            out.push((b'0' + (frac % 10) as u8) as char);
        }
    }
}

/// Appends `nums` formatted with `push_num`, separated by spaces, followed by `op` and `term`.
#[inline(never)]
pub(crate) fn push_pdf_op_with(out: &mut String, nums: &[f64], op: &str, term: char) {
    for &n in nums {
        push_num(out, n);
        out.push(' ');
    }
    out.push_str(op);
    out.push(term);
}

/// Appends a PDF content-stream operator line: `n0 n1 ... op\n`.
#[inline(never)]
pub(crate) fn push_pdf_op(out: &mut String, nums: &[f64], op: &str) {
    push_pdf_op_with(out, nums, op, '\n');
}

/// Appends a PDF content-stream operator followed by a space: `n0 n1 ... op `.
#[inline(never)]
pub(crate) fn push_pdf_op_sp(out: &mut String, nums: &[f64], op: &str) {
    push_pdf_op_with(out, nums, op, ' ');
}

/// Appends `[x1 y1 x2 y2]` formatted with `push_num`.
#[inline(never)]
pub(crate) fn push_rect(out: &mut String, rect: [f64; 4]) {
    out.push('[');
    for (i, &v) in rect.iter().enumerate() {
        if i > 0 {
            out.push(' ');
        }
        push_num(out, v);
    }
    out.push(']');
}

/// Appends a slice of string parts without `core::fmt`.
#[inline(never)]
pub(crate) fn push_parts(out: &mut String, parts: &[&str]) {
    for part in parts {
        out.push_str(part);
    }
}

/// Concatenates string parts into a `String` without `core::fmt`.
#[inline(never)]
pub(crate) fn concat_parts(parts: &[&str]) -> String {
    let cap: usize = parts.iter().map(|p| p.len()).sum();
    let mut out = String::with_capacity(cap);
    push_parts(&mut out, parts);
    out
}

/// Concatenates two slices into a `String`.
#[inline(never)]
pub(crate) fn cat2(a: &str, b: &str) -> String {
    let mut out = String::with_capacity(a.len() + b.len());
    out.push_str(a);
    out.push_str(b);
    out
}

/// Concatenates three slices into a `String`.
#[inline(never)]
pub(crate) fn cat3(a: &str, b: &str, c: &str) -> String {
    let mut out = String::with_capacity(a.len() + b.len() + c.len());
    out.push_str(a);
    out.push_str(b);
    out.push_str(c);
    out
}

/// Formats `{a}{n}{b}` without `core::fmt`.
#[inline(never)]
pub(crate) fn cat_u(a: &str, n: u64, b: &str) -> String {
    let mut out = String::with_capacity(a.len() + b.len() + 20);
    out.push_str(a);
    push_u64(&mut out, n);
    out.push_str(b);
    out
}

/// Formats `{a}{n}{b}{m}{c}` without `core::fmt`.
#[inline(never)]
pub(crate) fn cat_u2(a: &str, n: u64, b: &str, m: u64, c: &str) -> String {
    let mut out = String::with_capacity(a.len() + b.len() + c.len() + 40);
    out.push_str(a);
    push_u64(&mut out, n);
    out.push_str(b);
    push_u64(&mut out, m);
    out.push_str(c);
    out
}

/// Formats `{a}{n}{b}{s}{c}` without `core::fmt`.
#[inline(never)]
pub(crate) fn cat_us(a: &str, n: u64, b: &str, s: &str, c: &str) -> String {
    let mut out = String::with_capacity(a.len() + b.len() + s.len() + c.len() + 20);
    out.push_str(a);
    push_u64(&mut out, n);
    out.push_str(b);
    out.push_str(s);
    out.push_str(c);
    out
}

/// The seconds of 0000-01-01 00:00:00 UTC.
pub(super) const FIRST_SECOND: i64 = -62_167_219_200;

/// The seconds of 9999-12-31 23:59:59 UTC.
pub(super) const LAST_SECOND: i64 = 253_402_300_799;

/// Returns the year, the month, the day and the seconds in the day. The
/// year is from 0 to 9999, as PDF and XMP dates have four digits.
pub(super) fn date_parts(seconds: i64) -> (i64, u8, u8, i64) {
    let seconds = seconds.clamp(FIRST_SECOND, LAST_SECOND);
    let (year, month, day) = civil_date(seconds.div_euclid(86_400));
    (year, month, day, seconds.rem_euclid(86_400))
}

/// Returns a PDF date, `D:YYYYMMDDHHmmSSZ`, in UTC.
pub(in super::super) fn pdf_date(seconds: i64) -> String {
    let (year, month, day, in_day) = date_parts(seconds);
    format!(
        "D:{year:04}{month:02}{day:02}{:02}{:02}{:02}Z",
        in_day / 3600,
        in_day % 3600 / 60,
        in_day % 60
    )
}

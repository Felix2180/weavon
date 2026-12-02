//! Packed string tables: `tools/rust_pack.py` writes them.
//!
//! A packed table keeps all its strings in one `&str` constant, the text of
//! the table. Each string of a row is a [`Span`] of that text. The rows hold
//! no pointers, so the loader does not rebase them at start.

/// A string of a packed table: its start and end byte offsets in the text of the table.
pub(super) type Span = (u16, u16);

/// Returns the string of `span` in `text`.
///
/// The tests of each table check that each span is a valid range of its text.
pub(super) fn text(text: &'static str, (start, end): Span) -> &'static str {
    text.get(usize::from(start)..usize::from(end))
        .unwrap_or_default()
}

/// Returns the value of `key` in a packed table of pairs sorted by key.
pub(super) fn lookup(
    text: &'static str,
    table: &[(Span, Span)],
    key: &str,
) -> Option<&'static str> {
    let index = table
        .binary_search_by(|&(k, _)| self::text(text, k).cmp(key))
        .ok()?;
    table.get(index).map(|&(_, value)| self::text(text, value))
}

/// FNV-1a 64 over each field of each row, in order, with 0xFF after each field.
///
/// The tests compare it with the fingerprint of the table before it was packed.
#[cfg(test)]
pub(super) fn fingerprint<'a>(fields: impl IntoIterator<Item = &'a str>) -> u64 {
    let mut value: u64 = 0xcbf2_9ce4_8422_2325;
    for field in fields {
        for byte in field.bytes().chain([0xFF]) {
            value = (value ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
        }
    }
    value
}

/// Checks that each span of a table is a range of its text with whole characters.
#[cfg(test)]
pub(super) fn assert_valid(text: &str, spans: impl IntoIterator<Item = Span>) {
    for (start, end) in spans {
        assert!(
            text.get(usize::from(start)..usize::from(end)).is_some(),
            "span {start}..{end}"
        );
    }
}

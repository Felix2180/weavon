//! HTML character references: named entities and numeric references.
//!
//! The name table is the table of `commonmark` 0.3.1 (`Commonmark.Entity`,
//! BSD-3-Clause, from TagSoup). The Markdown and CommonMark readers of Pandoc
//! 3.13 decode references with this table.

use super::packed::{self, Span};
use super::tables::{ENTITIES, ENTITIES_TEXT};

/// Returns the text of a named character reference.
///
/// `name` is the text after `&`, with the final `;` when the reference has
/// one. The table has each name with `;`, and the legacy names (for example
/// `amp` and `copy`) also without `;`. The Markdown and CommonMark readers of
/// Pandoc accept only the names with `;`.
///
/// ```
/// use weavon_core::shared::named_entity;
///
/// assert_eq!(named_entity("amp;"), Some("&"));
/// assert_eq!(named_entity("copy"), Some("\u{A9}"));
/// assert_eq!(named_entity("ngeqq;"), Some("\u{2267}\u{338}"));
/// assert_eq!(named_entity("nosuch;"), None);
/// ```
pub fn named_entity(name: &str) -> Option<&'static str> {
    packed::lookup(ENTITIES_TEXT, &ENTITIES, name)
}

/// Returns the preferred entity name of one non-ASCII character, without
/// `&` and `;`.
///
/// The name is the shortest name with `;` in the table of
/// [`named_entity`] whose text is the character alone. Of two names of
/// equal length, the first in byte order without case wins, then the first
/// in byte order: `die` for U+00A8, not `Dot`. These are the names of the
/// Markdown writer of Pandoc 3.13. An ASCII character, and a character
/// without a name, gives `None`.
///
/// ```
/// use weavon_core::shared::entity_name;
///
/// assert_eq!(entity_name('\u{A9}'), Some("COPY"));
/// assert_eq!(entity_name('\u{2192}'), Some("rarr"));
/// assert_eq!(entity_name('\u{A8}'), Some("die"));
/// assert_eq!(entity_name('&'), None);
/// assert_eq!(entity_name('\u{10FFFF}'), None);
/// ```
pub fn entity_name(c: char) -> Option<&'static str> {
    static NAMES: std::sync::OnceLock<Vec<(char, Span)>> = std::sync::OnceLock::new();
    let names = NAMES.get_or_init(preferred_names);
    let index = names.binary_search_by_key(&c, |&(key, _)| key).ok()?;
    names
        .get(index)
        .map(|&(_, (start, end))| packed::text(ENTITIES_TEXT, (start, end - 1)))
}

/// The preferred name of each non-ASCII character with a name, sorted by
/// character. Each span includes the final `;`.
fn preferred_names() -> Vec<(char, Span)> {
    let mut best: std::collections::BTreeMap<char, Span> = std::collections::BTreeMap::new();
    for &(name, value) in &ENTITIES {
        let name_text = packed::text(ENTITIES_TEXT, name);
        let mut chars = packed::text(ENTITIES_TEXT, value).chars();
        let (Some(c), None) = (chars.next(), chars.next()) else {
            continue;
        };
        if c.is_ascii() || !name_text.ends_with(';') {
            continue;
        }
        let order = |name: &'static str| {
            (
                name.len(),
                name.bytes().map(|b| b.to_ascii_lowercase()),
                name,
            )
        };
        let better = best.get(&c).is_none_or(|&current| {
            let (length, folded, exact) = order(name_text);
            let (current_length, current_folded, current_exact) =
                order(packed::text(ENTITIES_TEXT, current));
            length
                .cmp(&current_length)
                .then_with(|| folded.cmp(current_folded))
                .then_with(|| exact.cmp(current_exact))
                .is_lt()
        });
        if better {
            best.insert(c, name);
        }
    }
    best.into_iter().collect()
}

/// Returns the character of a numeric character reference.
///
/// `digits` is the text between `&#` (or `&#x` when `hex` is true) and `;`.
/// It must have one or more digits of the radix, and any number of them.
/// Code point 0, a surrogate and a value above U+10FFFF give U+FFFD. A
/// CommonMark parser must also check the CommonMark limit on the number of
/// digits (7 decimal digits, 6 hexadecimal digits) before it calls this
/// function.
///
/// ```
/// use weavon_core::shared::numeric_entity;
///
/// assert_eq!(numeric_entity("65", false), Some('A'));
/// assert_eq!(numeric_entity("4e", true), Some('N'));
/// assert_eq!(numeric_entity("0", false), Some('\u{FFFD}'));
/// assert_eq!(numeric_entity("99999999999", false), Some('\u{FFFD}'));
/// assert_eq!(numeric_entity("", false), None);
/// assert_eq!(numeric_entity("x41", false), None);
/// ```
pub fn numeric_entity(digits: &str, hex: bool) -> Option<char> {
    let radix = if hex { 16 } else { 10 };
    if digits.is_empty() {
        return None;
    }
    let mut value: u32 = 0;
    for c in digits.chars() {
        let digit = c.to_digit(radix)?;
        value = value.saturating_mul(radix).saturating_add(digit);
    }
    Some(
        char::from_u32(value)
            .filter(|&c| c != '\0')
            .unwrap_or(char::REPLACEMENT_CHARACTER),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entries() -> impl Iterator<Item = (&'static str, &'static str)> {
        ENTITIES.iter().map(|&(name, value)| {
            (
                packed::text(ENTITIES_TEXT, name),
                packed::text(ENTITIES_TEXT, value),
            )
        })
    }

    #[test]
    fn preferred_names_match_the_table_of_the_markdown_writer() {
        // The FNV-1a fingerprint of the table of `weavon-markdown-writer`
        // (`entities.rs`): each character as 4 little-endian bytes and each
        // name, with 0xFF after each field.
        let mut fp: u64 = 0xcbf2_9ce4_8422_2325;
        let names = preferred_names();
        assert_eq!(names.len(), 1414);
        for &(c, _) in &names {
            let name = entity_name(c).unwrap_or_default();
            for byte in u32::from(c).to_le_bytes().into_iter().chain([0xFF]) {
                fp = (fp ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
            }
            for byte in name.bytes().chain([0xFF]) {
                fp = (fp ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
            }
        }
        assert_eq!(fp, 0x350a_e4ac_7b78_40cf);
        for miss in ['\0', 'a', 'Z', '\u{9F}', '\u{10FFFF}'] {
            assert_eq!(entity_name(miss), None);
        }
    }

    #[test]
    fn table_is_sorted_for_binary_search() {
        packed::assert_valid(ENTITIES_TEXT, ENTITIES.iter().flat_map(|&(a, b)| [a, b]));
        assert!(entries().zip(entries().skip(1)).all(|(a, b)| a.0 < b.0));
        assert_eq!(ENTITIES.len(), 2231);
    }

    // The fingerprint of the `[(&str, &str)]` table before it was packed.
    #[test]
    fn each_name_gives_its_text() {
        let fields = entries().flat_map(|(name, value)| [name, value]);
        assert_eq!(packed::fingerprint(fields), 0x8139_41D2_107E_9B8F);
        for (name, value) in entries() {
            assert_eq!(named_entity(name), Some(value));
            assert_eq!(named_entity(&format!("{name}\0")), None);
        }
        assert_eq!(named_entity(""), None);
        assert_eq!(named_entity("AMP"), Some("&"));
        assert_eq!(named_entity("zwnj;"), Some("\u{200C}"));
        assert_eq!(named_entity("zwnj;;"), None);
    }

    // Pandoc 3.13, `-f markdown`: `&#xD800;` and `&#1114112;` give U+FFFD.
    #[test]
    fn invalid_code_points_give_the_replacement_character() {
        assert_eq!(numeric_entity("D800", true), Some('\u{FFFD}'));
        assert_eq!(numeric_entity("1114112", false), Some('\u{FFFD}'));
        assert_eq!(numeric_entity("10FFFF", true), Some('\u{10FFFF}'));
        assert_eq!(numeric_entity("FG", true), None);
    }
}

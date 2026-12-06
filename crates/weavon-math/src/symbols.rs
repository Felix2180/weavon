//! Lookups in the compressed math symbol tables.

use std::{io::Read, sync::OnceLock};

use crate::tree::Class;

/// Lists the symbol commands in name order with their class, MathML text, and inline text.
pub(crate) fn symbols() -> impl Iterator<Item = (&'static str, Class, &'static str, &'static str)> {
    let table = table();
    table.symbols.iter().map(|&(name, class, mathml, inline)| {
        (
            table.text(name),
            class,
            table.text(mathml),
            table.text(inline),
        )
    })
}

/// Returns the class and MathML text of a symbol command.
pub(crate) fn symbol(name: &str) -> Option<(Class, &'static str)> {
    let table = table();
    let index = table
        .symbols
        .binary_search_by(|&(key, ..)| table.text(key).cmp(name))
        .ok()?;
    table
        .symbols
        .get(index)
        .map(|&(_, class, mathml, _)| (class, table.text(mathml)))
}

/// Returns the class of a character in the symbol table.
pub(crate) fn char_class(c: char) -> Option<Class> {
    let table = table();
    let index = table.chars.binary_search_by_key(&c, |&(key, _)| key).ok()?;
    table.chars.get(index).map(|&(_, class)| class)
}

/// Returns the character pairs of a `mathvariant` value.
pub(crate) fn variant_chars(variant: &str) -> &'static [(char, char)] {
    let table = table();
    table
        .find(&table.variants, variant)
        .and_then(|(start, end)| {
            table
                .variant_chars
                .get(usize::from(start)..usize::from(end))
        })
        .unwrap_or(&[])
}

/// Returns the symbol that `\not` makes from a symbol.
pub(crate) fn negation(base: &str) -> Option<&'static str> {
    let table = table();
    table
        .find(&table.negations, base)
        .map(|span| table.text(span))
}

/// Returns `true` when `symbol` is an accent above or below a base.
pub(crate) fn is_accent_symbol(symbol: &str) -> bool {
    let table = table();
    table.contains(&table.accents, symbol)
}

/// Returns `true` when `name` is accepted by `\left`, `\right` or `\middle`.
pub(crate) fn is_delimiter(name: &str) -> bool {
    let table = table();
    table.contains(&table.delimiters, name)
}

/// Returns `true` when a sizing command such as `\big` accepts `name`.
pub(crate) fn is_sized_delimiter(name: &str) -> bool {
    let table = table();
    table.contains(&table.sized, name)
}

/// Returns `true` when `code` is in the MathML unprintable range table.
pub(crate) fn is_unprintable(code: u32) -> bool {
    table()
        .unprintable
        .binary_search_by(|&(start, end)| {
            if end < code {
                std::cmp::Ordering::Less
            } else if start > code {
                std::cmp::Ordering::Greater
            } else {
                std::cmp::Ordering::Equal
            }
        })
        .is_ok()
}

/// Returns the Typst symbol spelling for `text`, if mapped.
pub(crate) fn typst_name(text: &str) -> Option<&'static str> {
    let table = table();
    table.find_extra(&table.typst, text)
}

/// Returns the eqn symbol spelling for `text`, if mapped.
pub(crate) fn eqn_name(text: &str) -> Option<&'static str> {
    let table = table();
    table.find_extra(&table.eqn, text)
}

/// Returns the StarMath symbol spelling for `text`, if mapped.
pub(crate) fn starmath_name(text: &str) -> Option<&'static str> {
    let table = table();
    table.find_extra(&table.starmath, text)
}

type Span = (u16, u16);

static BLOB: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/symbols.zlib"));

#[derive(Default)]
struct Table {
    text: String,
    symbols: Vec<(Span, Class, Span, Span)>,
    chars: Vec<(char, Class)>,
    variant_chars: Vec<(char, char)>,
    variants: Vec<(Span, Span)>,
    negations: Vec<(Span, Span)>,
    accents: Vec<Span>,
    delimiters: Vec<Span>,
    sized: Vec<Span>,
    unprintable: Vec<(u32, u32)>,
    extra_text: String,
    typst: Vec<(Span, Span)>,
    eqn: Vec<(Span, Span)>,
    starmath: Vec<(Span, Span)>,
}

fn table() -> &'static Table {
    static TABLE: OnceLock<Table> = OnceLock::new();
    TABLE.get_or_init(|| Table::load().unwrap_or_default())
}

impl Table {
    fn load() -> Option<Self> {
        let mut bytes = Vec::new();
        flate2::read::ZlibDecoder::new(BLOB)
            .read_to_end(&mut bytes)
            .ok()?;
        let mut input = bytes.as_slice();
        let len = read_len(&mut input)?;
        let (text, rest) = input.split_at_checked(len)?;
        let text = std::str::from_utf8(text).ok()?.to_owned();
        input = rest;
        let symbols = read_rows(&mut input, |[a, b, c, d, kind, e, f, g, h, i, j, k, l]| {
            Some((
                span([a, b, c, d]),
                class(kind)?,
                span([e, f, g, h]),
                span([i, j, k, l]),
            ))
        })?;
        let chars = read_rows(&mut input, |[a, b, c, d, kind]| {
            Some((character([a, b, c, d])?, class(kind)?))
        })?;
        let variant_chars = read_rows(&mut input, |[a, b, c, d, e, f, g, h]| {
            Some((character([a, b, c, d])?, character([e, f, g, h])?))
        })?;
        let pair =
            |[a, b, c, d, e, f, g, h]: [u8; 8]| Some((span([a, b, c, d]), span([e, f, g, h])));
        let variants = read_rows(&mut input, pair)?;
        let negations = read_rows(&mut input, pair)?;
        let accents = read_rows(&mut input, |row| Some(span(row)))?;
        let delimiters = read_rows(&mut input, |row| Some(span(row)))?;
        let sized = read_rows(&mut input, |row| Some(span(row)))?;
        let unprintable_count = read_len(&mut input)?;
        let mut unprintable = Vec::with_capacity(unprintable_count);
        let mut prev = 0u32;
        for _ in 0..unprintable_count {
            let gap = read_varint(&mut input)?;
            let span_len = read_varint(&mut input)?;
            let start = prev.checked_add(gap)?;
            let end = start.checked_add(span_len)?;
            unprintable.push((start, end));
            prev = end;
        }
        let extra_len = read_len(&mut input)?;
        let (extra_bytes, rest) = input.split_at_checked(extra_len)?;
        let extra_text = std::str::from_utf8(extra_bytes).ok()?.to_owned();
        input = rest;
        let typst = read_rows(&mut input, pair)?;
        let eqn = read_rows(&mut input, pair)?;
        let starmath = read_rows(&mut input, pair)?;
        if !input.is_empty() {
            return None;
        }
        Some(Self {
            text,
            symbols,
            chars,
            variant_chars,
            variants,
            negations,
            accents,
            delimiters,
            sized,
            unprintable,
            extra_text,
            typst,
            eqn,
            starmath,
        })
    }

    fn text(&self, (start, end): Span) -> &str {
        self.text
            .get(usize::from(start)..usize::from(end))
            .unwrap_or_default()
    }

    fn extra(&self, (start, end): Span) -> &str {
        self.extra_text
            .get(usize::from(start)..usize::from(end))
            .unwrap_or_default()
    }

    fn find(&self, rows: &[(Span, Span)], name: &str) -> Option<Span> {
        let index = rows
            .binary_search_by(|&(key, _)| self.text(key).cmp(name))
            .ok()?;
        rows.get(index).map(|&(_, value)| value)
    }

    fn find_extra(&self, rows: &[(Span, Span)], name: &str) -> Option<&str> {
        let index = rows
            .binary_search_by(|&(key, _)| self.extra(key).cmp(name))
            .ok()?;
        rows.get(index).map(|&(_, value)| self.extra(value))
    }

    fn contains(&self, rows: &[Span], name: &str) -> bool {
        rows.binary_search_by(|&key| self.text(key).cmp(name))
            .is_ok()
    }
}

fn read_len(input: &mut &[u8]) -> Option<usize> {
    let (len, rest) = input.split_first_chunk()?;
    *input = rest;
    Some(usize::from(u16::from_le_bytes(*len)))
}

fn read_varint(input: &mut &[u8]) -> Option<u32> {
    let mut value = 0u32;
    let mut shift = 0u32;
    loop {
        let (&byte, rest) = input.split_first()?;
        *input = rest;
        value |= u32::from(byte & 0x7F).checked_shl(shift)?;
        if byte & 0x80 == 0 {
            return Some(value);
        }
        shift += 7;
        if shift >= 32 {
            return None;
        }
    }
}

fn read_rows<const N: usize, T>(
    input: &mut &[u8],
    decode: impl Fn([u8; N]) -> Option<T>,
) -> Option<Vec<T>> {
    let count = read_len(input)?;
    let (rows, rest) = input.split_at_checked(count * N)?;
    *input = rest;
    rows.as_chunks::<N>()
        .0
        .iter()
        .map(|&row| decode(row))
        .collect()
}

fn span([a, b, c, d]: [u8; 4]) -> Span {
    (u16::from_le_bytes([a, b]), u16::from_le_bytes([c, d]))
}

fn character(bytes: [u8; 4]) -> Option<char> {
    char::from_u32(u32::from_le_bytes(bytes))
}

fn class(tag: u8) -> Option<Class> {
    Class::ALL.get(usize::from(tag)).copied()
}

#[cfg(test)]
#[path = "../data/symbols.rs"]
mod original;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compressed_table_preserves_each_lookup() {
        let table = table();
        assert_eq!(table.text, original::SYMBOL_TEXT);
        assert_eq!(table.symbols, original::SYMBOLS);
        assert_eq!(table.chars, original::CHARS);
        assert_eq!(table.variant_chars, original::VARIANT_CHARS);
        assert_eq!(table.variants, original::VARIANTS);
        assert_eq!(table.negations, original::NEGATIONS);
        assert_eq!(table.accents, original::ACCENT_SYMBOLS);
        assert_eq!(table.delimiters, original::DELIMITERS);
        assert_eq!(table.sized, original::SIZED);
        for (name, class, mathml, _) in symbols() {
            assert_eq!(symbol(name), Some((class, mathml)), "{name}");
        }
        for (c, class) in original::CHARS {
            assert_eq!(char_class(c), Some(class), "{c}");
        }
        for (key, (start, end)) in original::VARIANTS {
            assert_eq!(
                variant_chars(table.text(key)),
                &original::VARIANT_CHARS[usize::from(start)..usize::from(end)]
            );
        }
        for (key, value) in original::NEGATIONS {
            assert_eq!(negation(table.text(key)), Some(table.text(value)));
        }
        for key in original::ACCENT_SYMBOLS {
            assert!(is_accent_symbol(table.text(key)));
        }
        for key in original::DELIMITERS {
            assert!(is_delimiter(table.text(key)));
        }
        for key in original::SIZED {
            assert!(is_sized_delimiter(table.text(key)));
        }
        assert_eq!(symbol("\0"), None);
        assert_eq!(char_class('\0'), None);
        assert_eq!(negation("\0"), None);
        assert!(variant_chars("\0").is_empty());
        assert!(!is_accent_symbol("\0"));
        assert!(!is_delimiter("\0"));
        assert!(!is_sized_delimiter("\0"));
    }

    use original::{ACCENT_SYMBOLS, DELIMITERS, NEGATIONS, SIZED, SYMBOL_TEXT, SYMBOLS, VARIANTS};

    fn text(span: Span) -> &'static str {
        table().text(span)
    }

    fn feed_bytes(fp: &mut u64, bytes: &[u8]) {
        for &b in bytes {
            *fp = (*fp ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3);
        }
        *fp = (*fp ^ 0xFF).wrapping_mul(0x0100_0000_01b3);
    }

    #[test]
    fn packed_tables_match_pre_pack_fingerprints() {
        let mut fp = 0xcbf2_9ce4_8422_2325_u64;
        for &(name, cls, mathml, inl) in &SYMBOLS {
            let n = SYMBOL_TEXT
                .get(usize::from(name.0)..usize::from(name.1))
                .expect("span");
            let m = SYMBOL_TEXT
                .get(usize::from(mathml.0)..usize::from(mathml.1))
                .expect("span");
            let i = SYMBOL_TEXT
                .get(usize::from(inl.0)..usize::from(inl.1))
                .expect("span");
            assert_eq!(symbol(n), Some((cls, m)));
            feed_bytes(&mut fp, n.as_bytes());
            feed_bytes(&mut fp, m.as_bytes());
            feed_bytes(&mut fp, i.as_bytes());
        }
        assert_eq!(fp, 0xe1fd_0cc0_bf70_b988);

        assert!(VARIANTS.windows(2).all(|w| text(w[0].0) < text(w[1].0)));
        let mut fp = 0xcbf2_9ce4_8422_2325_u64;
        for &(name, range) in &VARIANTS {
            let n = SYMBOL_TEXT
                .get(usize::from(name.0)..usize::from(name.1))
                .expect("span");
            let pairs = variant_chars(n);
            assert_eq!(pairs.len(), usize::from(range.1 - range.0));
            assert!(pairs.windows(2).all(|w| w[0].0 < w[1].0));
            feed_bytes(&mut fp, n.as_bytes());
            feed_bytes(&mut fp, &(pairs.len() as u32).to_le_bytes());
            for &(a, b) in pairs {
                feed_bytes(&mut fp, &u32::from(a).to_le_bytes());
                feed_bytes(&mut fp, &u32::from(b).to_le_bytes());
            }
        }
        assert_eq!(fp, 0xd136_3427_080d_8071);
        assert!(variant_chars("unknown").is_empty());

        assert!(NEGATIONS.windows(2).all(|w| text(w[0].0) < text(w[1].0)));
        let mut fp = 0xcbf2_9ce4_8422_2325_u64;
        for &(k, v) in &NEGATIONS {
            let ks = SYMBOL_TEXT
                .get(usize::from(k.0)..usize::from(k.1))
                .expect("span");
            let vs = SYMBOL_TEXT
                .get(usize::from(v.0)..usize::from(v.1))
                .expect("span");
            assert_eq!(negation(ks), Some(vs));
            feed_bytes(&mut fp, ks.as_bytes());
            feed_bytes(&mut fp, vs.as_bytes());
        }
        assert_eq!(fp, 0x98bc_570e_a964_a231);
        assert_eq!(negation("unknown"), None);

        let check_list = |table: &[Span], lookup: fn(&str) -> bool, expected: u64| {
            assert!(table.windows(2).all(|w| text(w[0]) < text(w[1])));
            let mut fp = 0xcbf2_9ce4_8422_2325_u64;
            for &sp in table {
                let s = SYMBOL_TEXT
                    .get(usize::from(sp.0)..usize::from(sp.1))
                    .expect("span");
                assert!(lookup(s), "{s}");
                feed_bytes(&mut fp, s.as_bytes());
            }
            assert_eq!(fp, expected);
            assert!(!lookup(""));
            assert!(!lookup("not-in-table"));
        };
        check_list(&ACCENT_SYMBOLS, is_accent_symbol, 0x2894_87ca_ec15_bf81);
        check_list(&DELIMITERS, is_delimiter, 0x8fcb_7c0d_c23a_db57);
        check_list(&SIZED, is_sized_delimiter, 0x8fcb_7c0d_c23a_db57);
    }
}

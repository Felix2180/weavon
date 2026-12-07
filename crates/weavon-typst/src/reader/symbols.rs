//! Typst symbol and emoji names from typst/codex v0.1.1 (Apache-2.0).
//! Source data: `src/modules/sym.txt` and `src/modules/emoji.txt`.
//! The entries use the first variant when the source has no default.

use std::sync::OnceLock;
use weavon_ast::SortCold as _;

/// Finds a symbol by its Typst path.
pub(super) fn lookup(path: &str) -> Option<&'static str> {
    let mut parts = path.splitn(3, '.');
    let module = parts.next()?;
    let name = parts.next()?;
    let normalized;
    let key = if let Some(modifiers) = parts.next() {
        let mut modifiers: Vec<_> = modifiers.split('.').collect();
        modifiers.sort_cold();
        normalized = weavon_data::concat5(module, ".", name, ".", &(modifiers.join(".")));
        normalized.as_str()
    } else {
        path
    };
    let table = table();
    let index = table
        .rows
        .binary_search_by(|&(name, _)| table.text(name).cmp(key))
        .ok()?;
    table.rows.get(index).map(|&(_, symbol)| table.text(symbol))
}

/// Start and end byte offsets in the packed text.
type Span = (u16, u16);

static BLOB: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/symbols.zlib"));

#[derive(Default)]
struct Table {
    text: String,
    rows: Vec<(Span, Span)>,
}

fn table() -> &'static Table {
    static TABLE: OnceLock<Table> = OnceLock::new();
    TABLE.get_or_init(|| Table::load().unwrap_or_default())
}

impl Table {
    fn load() -> Option<Self> {
        let bytes = weavon_data::inflate_zlib(BLOB).ok()?;
        let count = usize::from(u16::from_le_bytes(*bytes.first_chunk::<2>()?));
        let mut pos = 2usize;
        let mut text = String::new();
        let mut name_spans = Vec::with_capacity(count);
        let mut prev_start = 0usize;
        for _ in 0..count {
            let lcp = usize::from(*bytes.get(pos)?);
            pos += 1;
            let nul = bytes.get(pos..)?.iter().position(|&b| b == 0)?;
            let suffix = std::str::from_utf8(bytes.get(pos..pos + nul)?).ok()?;
            pos += nul + 1;
            let start = text.len();
            if lcp > 0 {
                let prefix_end = prev_start + lcp;
                let prefix = text.get(prev_start..prefix_end)?.to_owned();
                text.push_str(&prefix);
            }
            text.push_str(suffix);
            let end = text.len();
            prev_start = start;
            name_spans.push((u16::try_from(start).ok()?, u16::try_from(end).ok()?));
        }
        let cp_lens = bytes.get(pos..pos + count)?;
        pos += count;
        let mut rows = Vec::with_capacity(count);
        let mut prev_cp = 0i64;
        for (name_span, &cp_len) in name_spans.into_iter().zip(cp_lens) {
            let val_start = text.len();
            for _ in 0..cp_len {
                let mut v = 0u32;
                let mut shift = 0u32;
                loop {
                    let b = *bytes.get(pos)?;
                    pos += 1;
                    v |= u32::from(b & 0x7F) << shift;
                    if b < 128 {
                        break;
                    }
                    shift += 7;
                }
                let delta = (i64::from(v) >> 1) ^ -(i64::from(v) & 1);
                prev_cp += delta;
                text.push(char::from_u32(u32::try_from(prev_cp).ok()?)?);
            }
            let val_end = text.len();
            rows.push((
                name_span,
                (u16::try_from(val_start).ok()?, u16::try_from(val_end).ok()?),
            ));
        }
        Some(Self { text, rows })
    }

    fn text(&self, (start, end): Span) -> &str {
        self.text
            .get(usize::from(start)..usize::from(end))
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entries() -> impl Iterator<Item = (&'static str, &'static str)> {
        let table = table();
        table
            .rows
            .iter()
            .map(move |&(name, symbol)| (table.text(name), table.text(symbol)))
    }

    /// FNV-1a 64 over each field of each row, with 0xFF after each field.
    fn fingerprint() -> u64 {
        let mut value: u64 = 0xcbf2_9ce4_8422_2325;
        for field in entries().flat_map(|(name, symbol)| [name, symbol]) {
            for byte in field.bytes().chain([0xFF]) {
                value = (value ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
            }
        }
        value
    }

    // The fingerprint of the `[(&str, &str)]` table before it was packed.
    #[test]
    fn each_name_gives_its_symbol() {
        let table = table();
        for &(name, symbol) in &table.rows {
            for (start, end) in [name, symbol] {
                assert!(
                    table
                        .text
                        .get(usize::from(start)..usize::from(end))
                        .is_some()
                );
            }
        }
        assert!(entries().zip(entries().skip(1)).all(|(a, b)| a.0 < b.0));
        assert_eq!(table.rows.len(), 2457);
        assert_eq!(fingerprint(), 0x45EB_0433_721D_F260);
        for (name, symbol) in entries() {
            assert_eq!(lookup(name), Some(symbol), "{name}");
            assert_eq!(lookup(&format!("{name}\0")), None);
        }
        assert_eq!(lookup("sym.arrow.r.long"), lookup("sym.arrow.long.r"));
        assert_eq!(lookup("sym"), None);
        assert_eq!(lookup(""), None);
    }
}

//! The compressed data files. Each file is one zlib stream, which the
//! crate decompresses once, when a caller first asks for the file. The
//! label table has one stream for each language tag (see `build.rs`).

use std::io::Read;
use std::sync::OnceLock;

/// The zlib streams of all files, made by `build.rs`.
static BLOB: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/data.zlib"));

include!(concat!(env!("OUT_DIR"), "/data-index.rs"));

/// The text of the stream in `slot`. The build checks that each file is
/// UTF-8, so the result is empty only for a slot that does not exist.
pub(crate) fn text(slot: usize) -> &'static str {
    static CACHE: [OnceLock<String>; COUNT] = [const { OnceLock::new() }; COUNT];
    let Some(cell) = CACHE.get(slot) else {
        return "";
    };
    cell.get_or_init(|| {
        let inflate = |&(start, end, len): &(usize, usize, usize)| {
            let mut text = String::with_capacity(len);
            flate2::read::ZlibDecoder::new(BLOB.get(start..end)?)
                .read_to_string(&mut text)
                .ok()?;
            Some(text)
        };
        SLOTS.get(slot).and_then(inflate).unwrap_or_default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_file_decompresses_to_its_source() {
        let data = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("data");
        let private = [
            ("babel_aliases.tsv", BABEL_ALIASES),
            ("csl/locales.tsv", CSL_LOCALES),
            ("csl/terms.tsv", CSL_TERMS),
            ("csl/weavon-author-date.csl", CSL_STYLE),
        ];
        let files = FILES
            .iter()
            .map(|&(span, slot)| (index_text(span), slot))
            .chain(private);
        let mut count = 0;
        for (path, slot) in files {
            let source = std::fs::read_to_string(data.join(path)).unwrap_or_default();
            assert!(!source.is_empty(), "{path}");
            assert_eq!(text(slot), source, "{path}");
            count += 1;
        }
        // The other streams are the label table (see `terms.rs`).
        assert_eq!(count + TERM_TAGS.len(), COUNT);
        assert!(
            TERM_TAGS
                .iter()
                .all(|&(_, slot)| slot >= count && slot < COUNT)
        );
        assert_eq!(text(COUNT), "");
    }
}

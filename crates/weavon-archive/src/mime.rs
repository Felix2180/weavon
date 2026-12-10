//! MIME types observed with Pandoc 3.13 `--embed-resources`.
//!
//! The table comes from the black-box probe results in `embed-mime.tsv`.

use std::sync::OnceLock;

/// Returns the MIME type for an extension without its leading dot.
///
/// Matches ASCII letters without regard to case. Returns `None` for an
/// extension outside the table. For `gz`, remove that suffix and use the
/// extension of the remaining file name. Decompress `gz` and `svgz` in the
/// fetch layer.
pub fn by_extension(ext: &str) -> Option<&'static str> {
    let table = table();
    let index = table
        .rows
        .binary_search_by(|&(candidate, _)| {
            table
                .text(candidate)
                .bytes()
                .cmp(ext.bytes().map(|byte| byte.to_ascii_lowercase()))
        })
        .ok()?;
    table.rows.get(index).map(|&(_, mime)| table.text(mime))
}

/// Returns the MIME type that Pandoc knows for an extension.
///
/// The table gives `application/octet-stream` to each extension that
/// Pandoc does not know, because `--embed-resources` writes that type for
/// them. This function returns `None` for those extensions.
pub fn known_type(ext: &str) -> Option<&'static str> {
    let ext = ext.to_ascii_lowercase();
    if UNKNOWN_TO_PANDOC.binary_search(&ext.as_str()).is_ok() {
        return None;
    }
    by_extension(&ext)
}

/// The extensions of the table that Pandoc 3.14 does not know, sorted.
const UNKNOWN_TO_PANDOC: [&str; 65] = [
    "3gpp2",
    "a",
    "adoc",
    "adts",
    "asciidoc",
    "ass",
    "cjs",
    "csl",
    "fb2",
    "fits",
    "ggs",
    "glb",
    "gltf",
    "go",
    "h5",
    "heic",
    "heics",
    "heif",
    "heifs",
    "ipynb",
    "jp2",
    "jpx",
    "jsonld",
    "jsx",
    "ksh",
    "kt",
    "loas",
    "lua",
    "m2t",
    "m2ts",
    "m4p",
    "mac",
    "mht",
    "mhtml",
    "mpa",
    "nq",
    "nt",
    "nws",
    "pict",
    "pnt",
    "pntg",
    "ppa",
    "pwz",
    "qti",
    "qtif",
    "rb",
    "rst",
    "sfnt",
    "sqlite",
    "sqlite3",
    "svelte",
    "swift",
    "t38",
    "tfx",
    "toml",
    "trig",
    "tsx",
    "typ",
    "typst",
    "vue",
    "webmanifest",
    "wiz",
    "xpdl",
    "yaml",
    "yml",
];

/// Returns the MIME type for the extension of a file path.
pub fn by_path(path: &str) -> Option<&'static str> {
    by_extension(std::path::Path::new(path).extension()?.to_str()?)
}

/// Returns the file extension that Pandoc gives a MIME type: the last
/// extension of the type in the table, or the exception that the oracle
/// shows for it, for example `jpg` for `image/jpeg` and `so` for
/// `application/octet-stream`.
pub fn preferred_extension(mime: &str) -> Option<&'static str> {
    let mime = mime.split(';').next()?;
    let mut parts = crate::cold_tables::get(crate::cold_tables::MIME_EXCEPTIONS).split('\0');
    while let (Some(k), Some(v)) = (parts.next(), parts.next()) {
        if k == mime {
            return Some(v);
        }
    }
    let table = table();
    table
        .rows
        .iter()
        .rfind(|&&(_, kind)| table.text(kind) == mime)
        .map(|&(ext, _)| table.text(ext))
}

/// Start and end byte offsets in the packed text.
type Span = (u16, u16);

#[derive(Default)]
struct Table {
    text: &'static str,
    rows: Vec<(Span, Span)>,
}

fn table() -> &'static Table {
    static TABLE: OnceLock<Table> = OnceLock::new();
    TABLE.get_or_init(|| Table::load().unwrap_or_default())
}

impl Table {
    fn load() -> Option<Self> {
        let text = crate::cold_tables::get(crate::cold_tables::MIME_TYPES);
        let mut rows = Vec::new();
        let mut offset = 0usize;
        for line in text.split('\n') {
            if line.is_empty() {
                offset += 1;
                continue;
            }
            let tab = line.find('\t')?;
            let ext_start = u16::try_from(offset).ok()?;
            let ext_end = u16::try_from(offset + tab).ok()?;
            let mime_start = u16::try_from(offset + tab + 1).ok()?;
            let mime_end = u16::try_from(offset + line.len()).ok()?;
            rows.push(((ext_start, ext_end), (mime_start, mime_end)));
            offset += line.len() + 1;
        }
        Some(Self { text, rows })
    }

    fn text(&self, (start, end): Span) -> &'static str {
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
            .map(move |&(extension, mime)| (table.text(extension), table.text(mime)))
    }

    /// FNV-1a 64 over each field of each row, with 0xFF after each field.
    fn fingerprint() -> u64 {
        let mut value: u64 = 0xcbf2_9ce4_8422_2325;
        for field in entries().flat_map(|(extension, mime)| [extension, mime]) {
            for byte in field.bytes().chain([0xFF]) {
                value = (value ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
            }
        }
        value
    }

    // The fingerprint of the `[(&str, &str)]` table before it was packed.
    #[test]
    fn table_is_the_unpacked_table() {
        let table = table();
        for &(extension, mime) in &table.rows {
            for (start, end) in [extension, mime] {
                assert!(
                    table
                        .text
                        .get(usize::from(start)..usize::from(end))
                        .is_some()
                );
            }
        }
        assert_eq!(table.rows.len(), 1077);
        assert_eq!(fingerprint(), 0xE99B_85E3_5BC2_D9A5);
    }

    #[test]
    fn lookup_accepts_ascii_case_variants() {
        assert!(entries().zip(entries().skip(1)).all(|(a, b)| a.0 < b.0));
        for (extension, mime) in entries() {
            assert_eq!(by_extension(extension), Some(mime));
            assert_eq!(by_extension(&extension.to_ascii_uppercase()), Some(mime));
            assert_eq!(by_extension(&format!("{extension}\0")), None);
        }
        assert_eq!(by_path("assets/diagram.SvGz"), Some("image/svg+xml"));
        assert_eq!(by_path("assets/image.PNG"), Some("image/png"));
    }

    #[test]
    fn the_table_holds_each_extension_that_pandoc_knows_and_no_other() {
        assert_eq!(by_extension("pem"), Some("application/x-x509-ca-cert"));
        assert_eq!(by_extension("bak"), Some("application/x-trash"));
        assert_eq!(by_extension("key"), Some("application/pgp-keys"));
        assert_eq!(preferred_extension("application/x-trash"), Some("sik"));
        assert_eq!(by_extension("yaml"), None);
        assert_eq!(by_extension("heic"), None);
    }

    #[test]
    fn unknown_or_missing_extension_returns_none() {
        for path in [
            "diagram.svg.gz",
            "assets.v1/diagram",
            ".png",
            "name.unknown",
        ] {
            assert_eq!(by_path(path), None);
        }
        assert_eq!(by_extension(".png"), None);
    }
}

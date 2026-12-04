//! MIME types observed with Pandoc 3.13 `--embed-resources`.
//!
//! The table comes from the black-box probe results in `embed-mime.tsv`.

use std::{io::Read, sync::OnceLock};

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

/// Returns the MIME type for the extension of a file path.
pub fn by_path(path: &str) -> Option<&'static str> {
    by_extension(std::path::Path::new(path).extension()?.to_str()?)
}

// Pandoc normally uses the last extension in the table. These exceptions
// come from the file names that the oracle assigns to data URIs.
pub(crate) fn preferred_extension(mime: &str) -> Option<&'static str> {
    let mime = mime.split(';').next()?;
    let extension = match mime {
        "application/java-archive" => "war",
        "application/octet-stream" => "so",
        "application/ogg" => "ogg",
        "application/vnd.ms-excel" => "xlb",
        "application/vnd.stardivision.math" => "sdf",
        "application/x-cbr" => "cbz",
        "application/x-gtar" => "taz",
        "application/x-httpd-php" => "phtml",
        "application/x-lzh-compressed" => "lzh",
        "application/x-maker" => "frm",
        "application/x-msmediaview" => "mvb",
        "application/x-msmetafile" => "wmz",
        "application/x-perl" => "pm",
        "application/x-pkcs7-certificates" => "spc",
        "application/x-shockwave-flash" => "swfl",
        "application/x-tcl" => "tk",
        "application/x-x509-ca-cert" => "pem",
        "application/xml" => "xml",
        "audio/mpeg" => "mpega",
        "chemical/x-csml" => "csm",
        "chemical/x-gamess-input" => "inp",
        "chemical/x-macromodel-input" => "mmod",
        "chemical/x-mopac-input" => "zmt",
        "chemical/x-ncbi-asn1-binary" => "val",
        "image/svg+xml" => "svg",
        "text/calendar" => "icz",
        "text/css" => "less",
        "text/x-c" => "hh",
        "text/x-c++hdr" => "hxx",
        "video/mpeg" => "mpeg",
        "video/quicktime" => "mov",
        _ => {
            let table = table();
            return table
                .rows
                .iter()
                .rfind(|&&(_, kind)| table.text(kind) == mime)
                .map(|&(ext, _)| table.text(ext));
        }
    };
    Some(extension)
}

/// Start and end byte offsets in the packed text.
type Span = (u16, u16);

static BLOB: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/mime.zlib"));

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
        let bytes = inflate()?;
        let text = String::from_utf8(bytes).ok()?;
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

    fn text(&self, (start, end): Span) -> &str {
        self.text
            .get(usize::from(start)..usize::from(end))
            .unwrap_or_default()
    }
}

fn inflate() -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    flate2::read::ZlibDecoder::new(BLOB)
        .read_to_end(&mut bytes)
        .ok()?;
    Some(bytes)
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

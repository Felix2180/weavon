//! Recognition of OLE compound files ([MS-CFB]).
//!
//! An OLE compound file holds a legacy binary Office document (`.doc`,
//! `.xls`, `.ppt`) or a password-protected OOXML document. A protected
//! document keeps its encrypted package in the stream `EncryptedPackage`
//! ([MS-OFFCRYPTO] 2.3.4.4) and its key data in the stream `EncryptionInfo`.

use crate::Error;

const SIGNATURE: &[u8; 8] = b"\xD0\xCF\x11\xE0\xA1\xB1\x1A\xE1";
const HEADER_LEN: usize = 512;
const DIRECTORY_ENTRY_LEN: usize = 128;
const NAME_LEN_AT: usize = 64;
const OBJECT_TYPE_AT: usize = 66;
const STREAM_OBJECT: u8 = 2;

/// The kind of an OLE compound file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CompoundFile {
    /// A password-protected Office document. The file has the streams
    /// `EncryptionInfo` and `EncryptedPackage`.
    Encrypted,
    /// A different compound file, for example a Word 97-2003 document.
    Binary,
}

/// Returns the kind of compound file when `bytes` start with the compound
/// file signature.
pub fn sniff(bytes: &[u8]) -> Option<CompoundFile> {
    if !bytes.starts_with(SIGNATURE) {
        return None;
    }
    let encrypted = has_stream(bytes, "EncryptionInfo") && has_stream(bytes, "EncryptedPackage");
    Some(if encrypted {
        CompoundFile::Encrypted
    } else {
        CompoundFile::Binary
    })
}

/// Returns the native-mode refusal of the compound file `name` when no
/// reader takes it. An empty `name` is standard input.
pub fn refusal(file: CompoundFile, name: &str) -> Error {
    let subject = if name.is_empty() {
        "The input".to_owned()
    } else {
        format!("The file '{name}'")
    };
    let (program, format) = office_program(name);
    let message = match file {
        CompoundFile::Encrypted => format!(
            "{subject} is encrypted with a password. It is an encrypted OLE compound file, so Weavon cannot read it. Open it in {program} and save it with no password."
        ),
        CompoundFile::Binary => format!(
            "{subject} is a legacy binary Office file (an OLE compound file), which Weavon does not read. Open it in {program} and save it in the {format} format."
        ),
    };
    Error::Parse(message.into())
}

/// Returns the program that opens the file `name` and the format to save
/// it in, from the file extension.
fn office_program(name: &str) -> (&'static str, &'static str) {
    let file = name.rsplit(['/', '\\']).next().unwrap_or(name);
    let extension = file
        .rsplit_once('.')
        .map(|(_, extension)| extension.to_ascii_lowercase());
    match extension.as_deref() {
        Some("doc" | "dot") => ("Microsoft Word", "DOCX"),
        Some("xls" | "xlt") => ("Microsoft Excel", "XLSX"),
        Some("ppt" | "pps" | "pot") => ("Microsoft PowerPoint", "PPTX"),
        _ => ("Microsoft Office", "DOCX, PPTX or XLSX"),
    }
}

fn has_stream(bytes: &[u8], name: &str) -> bool {
    let wanted: Vec<u8> = name
        .encode_utf16()
        .chain([0])
        .flat_map(u16::to_le_bytes)
        .collect();
    let wanted_len = u16::try_from(wanted.len())
        .unwrap_or(u16::MAX)
        .to_le_bytes();
    bytes
        .get(HEADER_LEN..)
        .unwrap_or_default()
        .as_chunks::<DIRECTORY_ENTRY_LEN>()
        .0
        .iter()
        .any(|entry| {
            entry.starts_with(&wanted)
                && entry[NAME_LEN_AT..NAME_LEN_AT + 2] == wanted_len
                && entry[OBJECT_TYPE_AT] == STREAM_OBJECT
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with_entries(names: &[&str]) -> Vec<u8> {
        let mut file = SIGNATURE.to_vec();
        file.resize(HEADER_LEN, 0);
        for name in names {
            let mut entry: Vec<u8> = name
                .encode_utf16()
                .chain([0])
                .flat_map(u16::to_le_bytes)
                .collect();
            let name_len = entry.len() as u16;
            entry.resize(DIRECTORY_ENTRY_LEN, 0);
            entry[NAME_LEN_AT..NAME_LEN_AT + 2].copy_from_slice(&name_len.to_le_bytes());
            entry[OBJECT_TYPE_AT] = STREAM_OBJECT;
            file.extend(entry);
        }
        file
    }

    #[test]
    fn names_an_encrypted_package_and_a_binary_document() {
        let encrypted = with_entries(&["Root Entry", "EncryptionInfo", "EncryptedPackage"]);
        assert_eq!(sniff(&encrypted), Some(CompoundFile::Encrypted));
        let binary = with_entries(&["Root Entry", "WordDocument", "1Table"]);
        assert_eq!(sniff(&binary), Some(CompoundFile::Binary));
        let only_package = with_entries(&["Root Entry", "EncryptedPackage"]);
        assert_eq!(sniff(&only_package), Some(CompoundFile::Binary));
    }

    #[test]
    fn a_name_inside_stream_data_or_a_longer_name_does_not_count() {
        let mut shifted = with_entries(&["Root Entry"]);
        shifted.extend([0u8; 2]);
        shifted.extend(with_entries(&["EncryptionInfo", "EncryptedPackage"])[HEADER_LEN..].iter());
        assert_eq!(sniff(&shifted), Some(CompoundFile::Binary));
        let longer = with_entries(&["EncryptionInfoX", "EncryptedPackageX"]);
        assert_eq!(sniff(&longer), Some(CompoundFile::Binary));
        let mut not_streams = with_entries(&["Root Entry", "EncryptionInfo", "EncryptedPackage"]);
        for entry in not_streams[HEADER_LEN..]
            .as_chunks_mut::<DIRECTORY_ENTRY_LEN>()
            .0
        {
            entry[OBJECT_TYPE_AT] = 0;
        }
        assert_eq!(sniff(&not_streams), Some(CompoundFile::Binary));
    }

    #[test]
    fn other_bytes_are_not_a_compound_file() {
        assert_eq!(sniff(b"PK\x03\x04"), None);
        assert_eq!(sniff(&SIGNATURE[..7]), None);
        assert_eq!(sniff(SIGNATURE), Some(CompoundFile::Binary));
    }
}

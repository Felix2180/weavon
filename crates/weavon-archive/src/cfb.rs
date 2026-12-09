//! Recognition of OLE compound files ([MS-CFB]).
//!
//! An OLE compound file holds a legacy binary Office document (`.doc`,
//! `.xls`, `.ppt`) or a password-protected OOXML document. A protected
//! document keeps its encrypted package in the stream `EncryptedPackage` and
//! the key data in the stream `EncryptionInfo` ([MS-OFFCRYPTO] 2.3.4.4).

const SIGNATURE: &[u8; 8] = b"\xD0\xCF\x11\xE0\xA1\xB1\x1A\xE1";
const HEADER_LEN: usize = 512;
/// Directory entries are 128 bytes long. The scan steps by 64 bytes so that
/// it also finds the names in a directory that is not aligned.
const SLOT: usize = 64;

/// The kind of an OLE compound file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CompoundFile {
    /// A password-protected Office document: the file has the streams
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

/// Returns `true` when a directory slot starts with `name` in UTF-16LE with
/// its terminating NUL.
fn has_stream(bytes: &[u8], name: &str) -> bool {
    let wanted: Vec<u8> = name
        .encode_utf16()
        .chain([0])
        .flat_map(u16::to_le_bytes)
        .collect();
    bytes
        .get(HEADER_LEN..)
        .unwrap_or_default()
        .chunks(SLOT)
        .any(|slot| slot.starts_with(&wanted))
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
            entry.resize(128, 0);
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
    }

    #[test]
    fn other_bytes_are_not_a_compound_file() {
        assert_eq!(sniff(b"PK\x03\x04"), None);
        assert_eq!(sniff(&SIGNATURE[..7]), None);
        assert_eq!(sniff(SIGNATURE), Some(CompoundFile::Binary));
    }
}

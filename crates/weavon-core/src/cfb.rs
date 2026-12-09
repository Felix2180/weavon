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

    const FREE: u32 = 0xFFFF_FFFF;
    const END_OF_CHAIN: u32 = 0xFFFF_FFFE;
    const FAT_SECTOR: u32 = 0xFFFF_FFFD;
    const DIFAT_SECTOR: u32 = 0xFFFF_FFFC;
    const ROOT: u8 = 5;
    const STORAGE: u8 = 1;
    const STREAM: u8 = 2;

    /// A compound file in memory, laid out as MS-CFB 2.2 says.
    struct Cfb {
        shift: u32,
        bytes: Vec<u8>,
        fat: Vec<u32>,
    }

    impl Cfb {
        /// Makes a file with `sectors` sectors after the header. Sector 0 is
        /// the one FAT sector.
        fn new(shift: u32, sectors: usize) -> Self {
            let sector_len = 1usize << shift;
            let mut file = Cfb {
                shift,
                bytes: vec![0; sector_len * (sectors + 1)],
                fat: vec![0],
            };
            file.bytes[..8].copy_from_slice(SIGNATURE);
            let major: u16 = if shift == 12 { 4 } else { 3 };
            file.put_u16(0x18, 0x3E);
            file.put_u16(0x1A, major);
            file.put_u16(0x1C, 0xFFFE);
            file.put_u16(0x1E, shift as u16);
            file.put_u16(0x20, 6);
            file.put_u32(0x2C, 1);
            file.put_u32(0x30, END_OF_CHAIN);
            file.put_u32(0x38, 0x1000);
            file.put_u32(0x3C, END_OF_CHAIN);
            file.put_u32(0x44, END_OF_CHAIN);
            for slot in 0..109 {
                file.put_u32(0x4C + slot * 4, FREE);
            }
            file.put_u32(0x4C, 0);
            for index in 0..u32::try_from(sector_len / 4).unwrap() {
                file.set_next(index, FREE);
            }
            file.set_next(0, FAT_SECTOR);
            file
        }

        fn sector_len(&self) -> usize {
            1 << self.shift
        }

        fn put_u16(&mut self, at: usize, value: u16) {
            self.bytes[at..at + 2].copy_from_slice(&value.to_le_bytes());
        }

        fn put_u32(&mut self, at: usize, value: u32) {
            self.bytes[at..at + 4].copy_from_slice(&value.to_le_bytes());
        }

        fn sector_at(&self, index: u32) -> usize {
            (index as usize + 1) * self.sector_len()
        }

        /// Sets the FAT entry of sector `index`.
        fn set_next(&mut self, index: u32, next: u32) {
            let per_sector = self.sector_len() / 4;
            let fat_sector = self.fat[index as usize / per_sector];
            let at = self.sector_at(fat_sector) + (index as usize % per_sector) * 4;
            self.put_u32(at, next);
        }

        /// Writes `entries` into the directory chain `chain`, in order.
        fn directory(&mut self, chain: &[u32], entries: &[(&str, u8)]) {
            self.put_u32(0x30, chain[0]);
            for pair in chain.windows(2) {
                self.set_next(pair[0], pair[1]);
            }
            self.set_next(chain[chain.len() - 1], END_OF_CHAIN);
            let per_sector = self.sector_len() / DIRECTORY_ENTRY_LEN;
            for (position, entry) in entries.iter().enumerate() {
                let at = self.sector_at(chain[position / per_sector])
                    + (position % per_sector) * DIRECTORY_ENTRY_LEN;
                self.bytes[at..at + DIRECTORY_ENTRY_LEN].copy_from_slice(&entry_bytes(*entry));
            }
        }
    }

    fn entry_bytes((name, kind): (&str, u8)) -> [u8; DIRECTORY_ENTRY_LEN] {
        let mut entry = [0u8; DIRECTORY_ENTRY_LEN];
        let utf16: Vec<u8> = name
            .encode_utf16()
            .chain([0])
            .flat_map(u16::to_le_bytes)
            .collect();
        entry[..utf16.len()].copy_from_slice(&utf16);
        entry[NAME_LEN_AT..NAME_LEN_AT + 2].copy_from_slice(&(utf16.len() as u16).to_le_bytes());
        entry[OBJECT_TYPE_AT] = kind;
        entry
    }

    fn file(shift: u32, streams: &[(&str, u8)]) -> Vec<u8> {
        let mut cfb = Cfb::new(shift, 2);
        let entries: Vec<(&str, u8)> = std::iter::once(("Root Entry", ROOT))
            .chain(streams.iter().copied())
            .collect();
        cfb.directory(&[1], &entries);
        cfb.bytes
    }

    const ENCRYPTED: [(&str, u8); 2] = [("EncryptionInfo", STREAM), ("EncryptedPackage", STREAM)];
    const WORD_97: [(&str, u8); 2] = [("WordDocument", STREAM), ("1Table", STREAM)];

    #[test]
    fn names_an_encrypted_package_and_a_binary_document_at_each_sector_size() {
        for shift in [9, 12] {
            assert_eq!(
                sniff(&file(shift, &ENCRYPTED)),
                Some(CompoundFile::Encrypted)
            );
            assert_eq!(sniff(&file(shift, &WORD_97)), Some(CompoundFile::Binary));
            let only_package = [("EncryptedPackage", STREAM)];
            assert_eq!(
                sniff(&file(shift, &only_package)),
                Some(CompoundFile::Binary)
            );
        }
    }

    #[test]
    fn stream_names_compare_without_case() {
        let upper = [("ENCRYPTIONINFO", STREAM), ("encryptedpackage", STREAM)];
        assert_eq!(sniff(&file(9, &upper)), Some(CompoundFile::Encrypted));
        let longer = [("EncryptionInfoX", STREAM), ("EncryptedPackageX", STREAM)];
        assert_eq!(sniff(&file(9, &longer)), Some(CompoundFile::Binary));
    }

    #[test]
    fn only_a_stream_entry_counts() {
        for kind in [0, STORAGE, ROOT] {
            let entries = [("EncryptionInfo", kind), ("EncryptedPackage", kind)];
            assert_eq!(sniff(&file(9, &entries)), Some(CompoundFile::Binary));
        }
    }

    #[test]
    fn entry_bytes_inside_stream_data_do_not_count() {
        let mut cfb = Cfb::new(9, 3);
        let entries: Vec<(&str, u8)> = std::iter::once(("Root Entry", ROOT))
            .chain(WORD_97)
            .collect();
        cfb.directory(&[1], &entries);
        cfb.set_next(2, END_OF_CHAIN);
        let data = cfb.sector_at(2);
        for (position, entry) in ENCRYPTED.into_iter().enumerate() {
            let at = data + position * DIRECTORY_ENTRY_LEN;
            cfb.bytes[at..at + DIRECTORY_ENTRY_LEN].copy_from_slice(&entry_bytes(entry));
        }
        assert_eq!(sniff(&cfb.bytes), Some(CompoundFile::Binary));
    }

    #[test]
    fn the_directory_follows_its_fat_chain() {
        let mut cfb = Cfb::new(9, 4);
        let mut entries = vec![("Root Entry", ROOT), ("EncryptionInfo", STREAM)];
        entries.extend([("Pad", STREAM); 2]);
        entries.push(("EncryptedPackage", STREAM));
        cfb.directory(&[3, 1], &entries);
        assert_eq!(sniff(&cfb.bytes), Some(CompoundFile::Encrypted));
    }

    #[test]
    fn the_fat_sectors_after_the_header_come_from_the_difat_chain() {
        const HEADER_FAT_SECTORS: u32 = 109;
        const PER_SECTOR: u32 = 128;
        let far = HEADER_FAT_SECTORS * PER_SECTOR;
        let difat = 1 + HEADER_FAT_SECTORS;
        let mut cfb = Cfb::new(9, far as usize + 1);
        cfb.fat = (0..=HEADER_FAT_SECTORS).collect();
        for slot in 0..HEADER_FAT_SECTORS {
            cfb.put_u32(0x4C + slot as usize * 4, slot);
        }
        cfb.put_u32(0x2C, HEADER_FAT_SECTORS + 1);
        cfb.put_u32(0x44, difat);
        cfb.put_u32(0x48, 1);
        let difat_at = cfb.sector_at(difat);
        cfb.put_u32(difat_at, HEADER_FAT_SECTORS);
        for slot in 1..PER_SECTOR as usize {
            cfb.put_u32(difat_at + slot * 4, FREE);
        }
        cfb.put_u32(difat_at + (PER_SECTOR as usize - 1) * 4, END_OF_CHAIN);
        for fat_sector in 1..=HEADER_FAT_SECTORS {
            for index in 0..PER_SECTOR {
                let at = cfb.sector_at(fat_sector) + index as usize * 4;
                cfb.put_u32(at, FREE);
            }
        }
        for fat_sector in 0..=HEADER_FAT_SECTORS {
            cfb.set_next(fat_sector, FAT_SECTOR);
        }
        cfb.set_next(difat, DIFAT_SECTOR);
        let first = difat + 1;
        let entries = [
            ("Root Entry", ROOT),
            ("EncryptionInfo", STREAM),
            ("Pad", STREAM),
            ("Pad", STREAM),
            ("EncryptedPackage", STREAM),
        ];
        cfb.directory(&[first, far], &entries);
        assert_eq!(sniff(&cfb.bytes), Some(CompoundFile::Encrypted));
    }

    #[test]
    fn a_broken_chain_or_header_ends_the_walk() {
        let mut looped = Cfb::new(9, 2);
        looped.directory(&[1], &[("Root Entry", ROOT)]);
        looped.set_next(1, 1);
        assert_eq!(sniff(&looped.bytes), Some(CompoundFile::Binary));
        let mut far = file(9, &ENCRYPTED);
        far[0x30..0x34].copy_from_slice(&0x7FFF_FFFFu32.to_le_bytes());
        assert_eq!(sniff(&far), Some(CompoundFile::Binary));
        let mut many_fat = file(9, &WORD_97);
        many_fat[0x2C..0x30].copy_from_slice(&u32::MAX.to_le_bytes());
        assert_eq!(sniff(&many_fat), Some(CompoundFile::Binary));
        let mut bad_shift = file(9, &ENCRYPTED);
        bad_shift[0x1E] = 31;
        assert_eq!(sniff(&bad_shift), Some(CompoundFile::Binary));
    }

    #[test]
    fn a_cut_off_file_is_still_a_compound_file() {
        let whole = file(9, &ENCRYPTED);
        for length in 0..=600 {
            let expected = (length >= SIGNATURE.len()).then_some(CompoundFile::Binary);
            assert_eq!(sniff(&whole[..length]), expected, "{length}");
        }
    }

    #[test]
    fn other_bytes_are_not_a_compound_file() {
        assert_eq!(sniff(b"PK\x03\x04"), None);
        assert_eq!(sniff(&SIGNATURE[..7]), None);
        assert_eq!(sniff(SIGNATURE), Some(CompoundFile::Binary));
    }
}

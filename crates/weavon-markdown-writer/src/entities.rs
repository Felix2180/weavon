//! Preferred names for single non-ASCII characters.

pub(crate) use weavon_core::shared::entity_name as name;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_table_matches_pre_pack_fingerprint() {
        let mut fp: u64 = 0xcbf2_9ce4_8422_2325;
        let mut count = 0;
        for c in (0..=0x10FFFF).filter_map(char::from_u32) {
            let Some(s) = name(c) else { continue };
            count += 1;
            for byte in u32::from(c).to_le_bytes().into_iter().chain([0xFF]) {
                fp = (fp ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
            }
            for byte in s.bytes().chain([0xFF]) {
                fp = (fp ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
            }
        }
        assert_eq!(count, 1414);
        assert_eq!(fp, 0x350a_e4ac_7b78_40cf);
        for miss in ['\0', 'a', 'Z', '\u{9F}', '\u{10FFFF}'] {
            assert_eq!(name(miss), None);
        }
    }
}

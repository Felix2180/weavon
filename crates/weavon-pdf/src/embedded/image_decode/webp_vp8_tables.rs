//! RFC 6386 VP8 intra-frame quantization, tree, and probability tables.

use std::sync::OnceLock;

use crate::cold_tables;

pub(super) const VP8_COEFF_BANDS: [u8; 16] = [0, 1, 2, 3, 6, 4, 5, 6, 6, 6, 6, 6, 6, 6, 6, 7];
pub(super) const VP8_ZIGZAG: [u8; 16] = [0, 1, 4, 8, 5, 2, 3, 6, 9, 12, 13, 10, 7, 11, 14, 15];

pub(super) const VP8_KF_YMODE_TREE: [i8; 8] = [-4, 2, 4, 6, 0, -1, -2, -3];
pub(super) const VP8_KF_YMODE_PROBS: [u8; 4] = [145, 156, 163, 128];
pub(super) const VP8_UV_MODE_TREE: [i8; 6] = [0, 2, -1, 4, -2, -3];
pub(super) const VP8_KF_UV_PROBS: [u8; 3] = [142, 114, 183];
pub(super) const VP8_BMODE_TREE: [i8; 18] = [
    0, 2, -1, 4, -2, 6, 8, 12, -3, 10, -4, -5, -6, 14, -7, 16, -8, -9,
];
pub(super) const VP8_COEFF_TREE: [i8; 22] = [
    -11, 2, 0, 4, -1, 6, 8, 12, -2, 10, -3, -4, 14, 16, -5, -6, 18, 20, -7, -8, -9, -10,
];

pub(super) struct Vp8Tables {
    pub(super) dc_qlookup: [i16; 128],
    pub(super) ac_qlookup: [i16; 128],
    pub(super) default_coeff_probs: [[[[u8; 11]; 3]; 8]; 4],
    pub(super) coeff_update_probs: [[[[u8; 11]; 3]; 8]; 4],
    pub(super) kf_bmode_probs: [[[u8; 9]; 10]; 10],
}

#[inline(never)]
pub(super) fn vp8_tables() -> &'static Vp8Tables {
    static TABLES: OnceLock<Box<Vp8Tables>> = OnceLock::new();
    TABLES.get_or_init(|| {
        let raw = cold_tables::bytes(cold_tables::VP8_TABLES);
        let mut p = 0usize;
        let mut read_i16_128 = || {
            let mut out = [0i16; 128];
            for slot in &mut out {
                if let Some(pair) = raw.get(p..p + 2) {
                    *slot = i16::from_le_bytes([pair[0], pair[1]]);
                }
                p += 2;
            }
            out
        };
        let dc_qlookup = read_i16_128();
        let ac_qlookup = read_i16_128();
        let mut read_probs = || {
            let mut out = [[[[0u8; 11]; 3]; 8]; 4];
            for a in &mut out {
                for b in a {
                    for c in b {
                        if let Some(slice) = raw.get(p..p + 11) {
                            c.copy_from_slice(slice);
                        }
                        p += 11;
                    }
                }
            }
            out
        };
        let default_coeff_probs = read_probs();
        let coeff_update_probs = read_probs();
        let mut kf_bmode_probs = [[[0u8; 9]; 10]; 10];
        for a in &mut kf_bmode_probs {
            for b in a {
                if let Some(slice) = raw.get(p..p + 9) {
                    b.copy_from_slice(slice);
                }
                p += 9;
            }
        }
        Box::new(Vp8Tables {
            dc_qlookup,
            ac_qlookup,
            default_coeff_probs,
            coeff_update_probs,
            kf_bmode_probs,
        })
    })
}

//! The embedded core fonts, the sRGB ICC profile and the optional font packs.
//!
//! The core fonts are subsets of the Croscore fonts Arimo (regular and bold)
//! and Cousine (regular) under the Apache-2.0 licence. Together they cover
//! WGL4, Latin Extended-B, Latin Extended Additional (including Vietnamese),
//! Combining Diacritical Marks, Greek and polytonic Greek Extended, Cyrillic,
//! Hebrew, and common math symbols without hinting. `weavon-font` made them
//! with its own subsetter (the `croscore_subset` example). The ICC profile
//! comes from `tools/icc_gen.py` (MIT).
//!
//! The build compresses the files in one bundle. The crate decompresses and
//! caches the bundle on the first request.

use std::sync::OnceLock;

use crate::blob::inflate_zlib;

static FONTS_BUNDLE: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/fonts-bundle.zlib"));

struct FontBundle {
    items: [Vec<u8>; 4],
}

#[derive(Clone, Copy)]
struct Cursor<'a>(&'a [u8]);

impl<'a> Cursor<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let (head, tail) = self.0.split_at_checked(n)?;
        self.0 = tail;
        Some(head)
    }
    fn take_array<const N: usize>(&mut self) -> Option<&'a [u8; N]> {
        self.take(N)?.first_chunk()
    }
    fn u8(&mut self) -> Option<u8> {
        self.take(1)?.first().copied()
    }
    fn u16_le(&mut self) -> Option<u16> {
        Some(u16::from_le_bytes(*self.take_array()?))
    }
    fn u32_le(&mut self) -> Option<u32> {
        Some(u32::from_le_bytes(*self.take_array()?))
    }
    fn i16_be(&mut self) -> Option<i16> {
        Some(i16::from_be_bytes(*self.take_array()?))
    }
}

fn u16_be(bytes: &[u8], offset: usize) -> Option<u16> {
    Some(u16::from_be_bytes(*bytes.get(offset..)?.first_chunk()?))
}

fn u32_be(bytes: &[u8], offset: usize) -> Option<u32> {
    Some(u32::from_be_bytes(*bytes.get(offset..)?.first_chunk()?))
}

fn decode_ttf(streams: &mut [Cursor<'_>; 11]) -> Option<Vec<u8>> {
    let [
        headers,
        other,
        contours,
        endpoints,
        flags,
        x_short,
        x_long,
        y_short,
        y_long,
        boxes,
        composites,
    ] = streams;
    let file_len = headers.u32_le()? as usize;
    let sfnt = headers.take(12)?;
    let ntables = usize::from(u16_be(sfnt, 4)?);
    let recs = headers.take(ntables * 16)?;

    let mut out = vec![0u8; file_len];
    out.get_mut(..12)?.copy_from_slice(sfnt);
    out.get_mut(12..12 + ntables * 16)?.copy_from_slice(recs);

    let mut maxp_off = 0usize;
    let mut loca_off = 0usize;
    let mut glyf_off = 0usize;
    for rec in recs.as_chunks::<16>().0 {
        let tag = rec.first_chunk::<4>()?;
        let off = u32_be(rec, 8)? as usize;
        let len = u32_be(rec, 12)? as usize;
        match tag {
            b"loca" => loca_off = off,
            b"glyf" => glyf_off = off,
            _ => {
                if tag == b"maxp" {
                    maxp_off = off;
                }
                let src = other.take(len)?;
                out.get_mut(off..off + len)?.copy_from_slice(src);
            }
        }
    }

    let num_glyphs = usize::from(u16_be(&out, maxp_off + 4)?);
    let mut gpos = 0usize;
    let mut fl_list = Vec::new();
    let mut x_buf = Vec::new();
    let mut y_buf = Vec::new();

    for g in 0..num_glyphs {
        let loca_slot = loca_off + g * 2;
        out.get_mut(loca_slot..loca_slot + 2)?
            .copy_from_slice(&(u16::try_from(gpos / 2).ok()?).to_be_bytes());
        let nc = contours.i16_be()?;
        if nc == 0 {
            continue;
        }
        let start = glyf_off + gpos;
        if nc < 0 {
            let bbox = boxes.take(8)?;
            let rlen = usize::from(composites.u16_le()?);
            let rest = composites.take(rlen)?;
            let dst = out.get_mut(start..start + 10 + rlen)?;
            let (count, dst) = dst.split_at_mut_checked(2)?;
            let (bounds, data) = dst.split_at_mut_checked(8)?;
            count.copy_from_slice(&nc.to_be_bytes());
            bounds.copy_from_slice(bbox);
            data.copy_from_slice(rest);
            gpos += 10 + rlen;
            continue;
        }
        let nc_u = usize::try_from(nc).ok()?;
        let mut p = start + 10;
        let mut prev_ep = -1i32;
        for _ in 0..nc_u {
            let b0 = u16::from(endpoints.u8()?);
            let delta = if b0 & 0x80 != 0 {
                (b0 & 0x7F) | (u16::from(endpoints.u8()?) << 7)
            } else {
                b0
            };
            prev_ep += i32::from(delta);
            out.get_mut(p..p + 2)?
                .copy_from_slice(&u16::try_from(prev_ep).ok()?.to_be_bytes());
            p += 2;
        }
        let npts = usize::try_from(prev_ep + 1).ok()?;
        // instructionLength = 0 (already zero-initialized)
        p += 2;

        fl_list.clear();
        let f_start = flags.0;
        let mut f_consumed = 0usize;
        while fl_list.len() < npts {
            let fl = flags.u8()?;
            f_consumed += 1;
            fl_list.push(fl);
            if fl & 0x08 != 0 {
                let rep = usize::from(flags.u8()?);
                f_consumed += 1;
                fl_list.resize(fl_list.len() + rep, fl);
            }
        }
        out.get_mut(p..p + f_consumed)?
            .copy_from_slice(f_start.get(..f_consumed)?);
        p += f_consumed;

        x_buf.clear();
        let (mut x, mut cxmin, mut cxmax) = (0i32, i32::MAX, i32::MIN);
        for &fl in &fl_list {
            let dx = if fl & 0x02 != 0 {
                let v = x_short.u8()?;
                x_buf.push(v);
                if fl & 0x10 != 0 {
                    i32::from(v)
                } else {
                    -i32::from(v)
                }
            } else if fl & 0x10 != 0 {
                0
            } else {
                let bytes = x_long.take_array()?;
                x_buf.extend_from_slice(bytes);
                i32::from(i16::from_be_bytes(*bytes))
            };
            x += dx;
            cxmin = cxmin.min(x);
            cxmax = cxmax.max(x);
        }
        out.get_mut(p..p + x_buf.len())?.copy_from_slice(&x_buf);
        p += x_buf.len();

        y_buf.clear();
        let (mut y, mut cymin, mut cymax) = (0i32, i32::MAX, i32::MIN);
        for &fl in &fl_list {
            let dy = if fl & 0x04 != 0 {
                let v = y_short.u8()?;
                y_buf.push(v);
                if fl & 0x20 != 0 {
                    i32::from(v)
                } else {
                    -i32::from(v)
                }
            } else if fl & 0x20 != 0 {
                0
            } else {
                let bytes = y_long.take_array()?;
                y_buf.extend_from_slice(bytes);
                i32::from(i16::from_be_bytes(*bytes))
            };
            y += dy;
            cymin = cymin.min(y);
            cymax = cymax.max(y);
        }
        out.get_mut(p..p + y_buf.len())?.copy_from_slice(&y_buf);
        p += y_buf.len();

        let header = out.get_mut(start..start + 10)?;
        let bounds = [nc, cxmin as i16, cymin as i16, cxmax as i16, cymax as i16];
        for (dst, value) in header.as_chunks_mut::<2>().0.iter_mut().zip(bounds) {
            *dst = value.to_be_bytes();
        }

        let glyph_len = p - start;
        let pad = (4 - (glyph_len & 3)) & 3;
        gpos += glyph_len + pad;
    }
    let last_loca = loca_off + num_glyphs * 2;
    out.get_mut(last_loca..last_loca + 2)?
        .copy_from_slice(&(u16::try_from(gpos / 2).ok()?).to_be_bytes());
    Some(out)
}

fn decode_bundle(raw: &[u8]) -> Option<[Vec<u8>; 4]> {
    let mut head = Cursor(raw);
    let mut lengths = [0usize; 11];
    for len in &mut lengths {
        *len = head.u32_le()? as usize;
    }
    let icc_len = head.u32_le()? as usize;
    let mut cursors = [Cursor(&[]); 11];
    for (cursor, len) in cursors.iter_mut().zip(lengths) {
        *cursor = Cursor(head.take(len)?);
    }
    let icc = head.take(icc_len)?.to_vec();
    let f0 = decode_ttf(&mut cursors)?;
    let f1 = decode_ttf(&mut cursors)?;
    let f2 = decode_ttf(&mut cursors)?;
    Some([f0, f1, f2, icc])
}

fn bundle() -> &'static FontBundle {
    static CELL: OnceLock<FontBundle> = OnceLock::new();
    CELL.get_or_init(|| {
        let raw = inflate_zlib(FONTS_BUNDLE).unwrap_or_default();
        let items = decode_bundle(&raw).unwrap_or_default();
        FontBundle { items }
    })
}

fn slice_at(index: usize) -> &'static [u8] {
    bundle().items.get(index).map_or(&[], Vec::as_slice)
}

/// Returns the Arimo Regular subset (TrueType, Apache-2.0).
pub fn arimo_regular() -> &'static [u8] {
    slice_at(0)
}

/// Returns the Arimo Bold subset (TrueType, Apache-2.0).
pub fn arimo_bold() -> &'static [u8] {
    slice_at(1)
}

/// Returns the Cousine Regular subset (monospaced TrueType, Apache-2.0).
pub fn cousine_regular() -> &'static [u8] {
    slice_at(2)
}

/// Returns the ICC v2.1 sRGB display profile (MIT).
pub fn srgb_v2_icc() -> &'static [u8] {
    slice_at(3)
}

/// Returns the compressed size in bytes of the three core fonts and the
/// ICC profile together, as the binary embeds them.
pub fn compressed_size() -> usize {
    FONTS_BUNDLE.len()
}

/// A font pack that the program can download on demand.
///
/// The URL names an exact commit, so its content does not change. A
/// download must have the SHA-256 digest `sha256`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FontPackSpec {
    /// The pack name, for example `cjk`.
    pub id: &'static str,
    /// The file name of the font.
    pub filename: &'static str,
    /// The download URL at a fixed commit.
    pub url: &'static str,
    /// The SHA-256 digest of the file in lowercase hexadecimal.
    pub sha256: &'static str,
    /// The SPDX licence identifier.
    pub license: &'static str,
    /// What the pack covers.
    pub description: &'static str,
}

/// The font packs for scripts that the core fonts do not cover, in the
/// fallback order of the embedded PDF engine.
///
/// Each file is a static TrueType or name-keyed OpenType font, because the
/// engine cannot embed CID-keyed CFF fonts and the default instance of a
/// variable CJK font is often its thinnest weight.
pub const FONT_PACKS: &[FontPackSpec] = &[
    FontPackSpec {
        id: "japanese",
        filename: "Kosugi-Regular.ttf",
        url: "https://raw.githubusercontent.com/google/fonts/9fc4eac722cec1cbb58b3c85c2f687bc39eda180/apache/kosugi/Kosugi-Regular.ttf",
        sha256: "f5e81d6a6b865d9b88c54d2d3c16bcaa3b239dfcefaf2a62976ac9dc7574bab7",
        license: "Apache-2.0",
        description: "Kosugi Regular: Japanese kana and JIS kanji",
    },
    FontPackSpec {
        id: "chinese",
        filename: "ChocolateClassicalSans-Regular.ttf",
        url: "https://raw.githubusercontent.com/google/fonts/4662aa00aa3cbe69de11428b65ead922c2ab9683/ofl/chocolateclassicalsans/ChocolateClassicalSans-Regular.ttf",
        sha256: "e6345f3d92c7a9b7044c31a87d9b61f50220b08c0f1dcc2736e94c2aa587ce03",
        license: "OFL-1.1",
        description: "Chocolate Classical Sans Regular: Simplified and Traditional Chinese (GB 2312 and Big5 ideographs)",
    },
    FontPackSpec {
        id: "korean",
        filename: "NanumGothic-Regular.ttf",
        url: "https://raw.githubusercontent.com/google/fonts/4662aa00aa3cbe69de11428b65ead922c2ab9683/ofl/nanumgothic/NanumGothic-Regular.ttf",
        sha256: "76f45ef4a6bcff344c837c95a7dcc26e017e38b5846d5ae0cdcb5b86be2e2d31",
        license: "OFL-1.1",
        description: "Nanum Gothic Regular: Korean Hangul (all 11,172 syllables)",
    },
    FontPackSpec {
        id: "arabic",
        filename: "DroidNaskh-Regular.ttf",
        url: "https://raw.githubusercontent.com/google/fonts/90abd17b4f97671435798b6147b698aa9087612f/apache/droidarabicnaskh/DroidNaskh-Regular.ttf",
        sha256: "5f8a99466db9566c5248677741870b3d15c678d9c6e53bf803bc908063f0848b",
        license: "Apache-2.0",
        description: "Droid Naskh Regular: Arabic script",
    },
    FontPackSpec {
        id: "math",
        filename: "STIXTwoMath-Regular.otf",
        url: "https://raw.githubusercontent.com/stipub/stixfonts/744a22a4dd626cd14d75728aef34fc8ad7c85db0/fonts/static_otf/STIXTwoMath-Regular.otf",
        sha256: "3a5f3f26f40d5698b3c62dd085d48d6663696a3f80825aab8b553d5097518e8c",
        license: "OFL-1.1",
        description: "STIX Two Math: OpenType MATH font with CFF outlines",
    },
];

/// The names that select more than one font pack, with the packs that
/// each one selects. `cjk` selects all packs for Chinese, Japanese and
/// Korean text.
pub const FONT_PACK_GROUPS: &[(&str, &[&str])] = &[
    ("cjk", &["japanese", "chinese", "korean"]),
    ("hangul", &["korean"]),
];

#[cfg(test)]
mod tests {
    use super::*;

    fn source(name: &str) -> Vec<u8> {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("data")
            .join(name);
        std::fs::read(path).unwrap_or_default()
    }

    #[test]
    fn each_blob_inflates_to_its_source() {
        type Getter = fn() -> &'static [u8];
        let cases: [(&str, Getter); 4] = [
            ("fonts/arimo-regular.ttf", arimo_regular),
            ("fonts/arimo-bold.ttf", arimo_bold),
            ("fonts/cousine-regular.ttf", cousine_regular),
            ("srgb_v2.icc", srgb_v2_icc),
        ];
        for (name, get) in cases {
            let expected = source(name);
            assert!(!expected.is_empty(), "{name}");
            assert_eq!(get(), expected.as_slice(), "{name}");
            // The second call gives the cached bytes.
            assert_eq!(get().as_ptr(), get().as_ptr(), "{name}");
        }
    }

    #[test]
    fn compressed_blobs_fit_the_size_budget() {
        let total = compressed_size();
        assert!(total <= 115_000, "{total}");
        assert!(total > 0);
    }

    #[test]
    fn fonts_are_truetype_files() {
        for font in [arimo_regular(), arimo_bold(), cousine_regular()] {
            assert_eq!(font.get(..4), Some(&[0, 1, 0, 0][..]));
        }
    }

    #[test]
    fn icc_profile_header_is_valid() {
        let icc = srgb_v2_icc();
        let size = icc
            .get(..4)
            .map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]));
        assert_eq!(size, u32::try_from(icc.len()).ok());
        assert_eq!(icc.get(8..12), Some(&[2, 0x10, 0, 0][..]));
        assert_eq!(icc.get(12..24), Some(&b"mntrRGB XYZ "[..]));
        assert_eq!(icc.get(36..40), Some(&b"acsp"[..]));
        assert!(icc.len() < 1024);
    }

    #[test]
    fn font_packs_are_pinned() {
        let ids: Vec<&str> = FONT_PACKS.iter().map(|p| p.id).collect();
        assert_eq!(ids, ["japanese", "chinese", "korean", "arabic", "math"]);
        for pack in FONT_PACKS {
            assert_eq!(pack.sha256.len(), 64, "{}", pack.id);
            assert!(
                pack.sha256
                    .bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
            );
            assert!(pack.url.starts_with("https://raw.githubusercontent.com/"));
            assert!(pack.url.ends_with(pack.filename), "{}", pack.id);
            // The URL has a full 40-digit commit after the owner and repository.
            let commit = pack.url.split('/').nth(5).unwrap_or_default();
            assert_eq!(commit.len(), 40, "{}", pack.id);
            assert!(commit.bytes().all(|b| b.is_ascii_hexdigit()));
            assert!(
                matches!(pack.license, "Apache-2.0" | "OFL-1.1"),
                "{}",
                pack.id
            );
        }
    }

    #[test]
    fn each_group_names_known_packs() {
        for (group, members) in FONT_PACK_GROUPS {
            assert!(!members.is_empty(), "{group}");
            assert!(FONT_PACKS.iter().all(|pack| pack.id != *group), "{group}");
            for member in *members {
                assert!(FONT_PACKS.iter().any(|pack| pack.id == *member), "{member}");
            }
        }
        let cjk = FONT_PACK_GROUPS.iter().find(|(name, _)| *name == "cjk");
        assert_eq!(
            cjk.map(|(_, members)| *members),
            Some(&["japanese", "chinese", "korean"][..])
        );
    }
}

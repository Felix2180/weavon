//! Tests of font collections (`ttcf`) built from the synthetic test fonts.

use std::borrow::Cow;

use super::*;

/// An `OS/2` table (version 0, 78 bytes) with a weight class, a width class
/// and `fsSelection` bits.
fn os2(weight: u16, width: u16, selection: u16) -> Vec<u8> {
    let mut out = vec![0u8; 78];
    out[4..6].copy_from_slice(&weight.to_be_bytes());
    out[6..8].copy_from_slice(&width.to_be_bytes());
    out[62..64].copy_from_slice(&selection.to_be_bytes());
    out
}

/// A `name` table with the family name (ID 1) and the PostScript name
/// (ID 6) as Windows Unicode records.
fn name(family: &str, postscript: &str) -> Vec<u8> {
    let encode =
        |text: &str| -> Vec<u8> { text.encode_utf16().flat_map(u16::to_be_bytes).collect() };
    let strings = [(1u16, encode(family)), (6u16, encode(postscript))];
    let count = u16::try_from(strings.len()).unwrap_or(0);
    let mut out = u16s(&[0, count, 6 + 12 * count]);
    let mut storage: Vec<u8> = Vec::new();
    for (id, bytes) in &strings {
        let len = u16::try_from(bytes.len()).unwrap_or(0);
        let off = u16::try_from(storage.len()).unwrap_or(0);
        out.extend(u16s(&[3, 1, 0x409, *id, len, off]));
        storage.extend(bytes);
    }
    out.extend(storage);
    out
}

/// A synthetic TrueType face with the main test glyphs and a style.
fn styled(postscript: &str, weight: u16, selection: u16) -> Vec<u8> {
    let cmap = build_cmap(&[
        (u32::from('a'), 1),
        (u32::from('b'), 2),
        (u32::from('c'), 3),
    ])
    .unwrap_or_default();
    font(
        &test_glyphs(),
        cmap,
        vec![
            (*b"OS/2", os2(weight, 5, selection)),
            (*b"name", name("Test", postscript)),
        ],
    )
}

/// Joins single fonts into a collection with the `ttcf` version `major`.
/// Each font keeps its own tables; the table offsets change from offsets in
/// the font to offsets in the whole file, as the format requires.
fn ttc(major: u16, fonts: &[Vec<u8>]) -> Vec<u8> {
    let count = u32::try_from(fonts.len()).unwrap_or(0);
    let mut header = b"ttcf".to_vec();
    header.extend(u16s(&[major, 0]));
    header.extend(count.to_be_bytes());
    let mut base = 12 + 4 * fonts.len() + if major == 2 { 12 } else { 0 };
    let mut body = Vec::new();
    for font in fonts {
        header.extend(u32::try_from(base).unwrap_or(0).to_be_bytes());
        let mut copy = font.clone();
        let tables = usize::from(u16::from_be_bytes([copy[4], copy[5]]));
        for i in 0..tables {
            let pos = 12 + 16 * i + 8;
            let off = u32::from_be_bytes([copy[pos], copy[pos + 1], copy[pos + 2], copy[pos + 3]]);
            let moved = off + u32::try_from(base).unwrap_or(0);
            copy[pos..pos + 4].copy_from_slice(&moved.to_be_bytes());
        }
        base += copy.len();
        body.extend(copy);
    }
    if major == 2 {
        // No digital signature: ulDsigTag, ulDsigLength and ulDsigOffset are 0.
        header.extend([0u8; 12]);
    }
    header.extend(body);
    header
}

fn regular_and_bold(major: u16) -> Vec<u8> {
    ttc(
        major,
        &[
            styled("Test-Regular", 400, 0x40),
            styled("Test-Bold", 700, 0x20),
        ],
    )
}

#[test]
fn a_collection_lists_and_parses_each_face_in_version_1_and_2() {
    for major in [1, 2] {
        let data = regular_and_bold(major);
        let collection = Collection::parse(&data, &FontLimits::default()).expect("collection");
        assert_eq!(collection.len(), 2);
        assert!(!collection.is_empty());
        assert!(collection.is_collection());
        assert_eq!(collection.version(), Some(major));
        let regular = collection.face(0).expect("face 0");
        let bold = collection.face(1).expect("face 1");
        assert_eq!(regular.postscript_name().as_deref(), Some("Test-Regular"));
        assert_eq!(bold.postscript_name().as_deref(), Some("Test-Bold"));
        assert_eq!(bold.family_name().as_deref(), Some("Test"));
        assert_eq!(
            (bold.collection_index(), bold.is_collection_face()),
            (1, true)
        );
        // The table offsets count from the start of the file: the glyphs of
        // the second face read the same as the glyphs of the single font.
        let single_data = styled("Test-Bold", 700, 0x20);
        let single = Face::parse(&single_data, &FontLimits::default()).expect("single");
        assert_eq!(bold.glyph('b'), single.glyph('b'));
        assert_eq!(bold.advance(GlyphId(2)), single.advance(GlyphId(2)));
        let (mut a, mut b) = (Recorder::default(), Recorder::default());
        bold.outline(GlyphId(3), &mut a).expect("outline");
        single.outline(GlyphId(3), &mut b).expect("outline");
        assert_eq!(a.0, b.0);
        assert!(collection.face(2).is_err());
    }
}

#[test]
fn parse_reads_the_first_face_and_parse_index_reads_another() {
    let data = regular_and_bold(1);
    let limits = FontLimits::default();
    let first = Face::parse(&data, &limits).expect("face 0");
    assert_eq!(first.postscript_name().as_deref(), Some("Test-Regular"));
    let second = Face::parse_index(&data, 1, &limits).expect("face 1");
    assert_eq!(second.postscript_name().as_deref(), Some("Test-Bold"));
    assert_eq!(
        Face::parse_index(&data, 2, &limits).err(),
        Some(FontError::FaceIndexOutOfRange { index: 2, count: 2 })
    );
    // A single font has the face 0 only.
    let single = main_font();
    assert!(Face::parse_index(&single, 0, &limits).is_ok());
    assert_eq!(
        Face::parse_index(&single, 1, &limits).err(),
        Some(FontError::FaceIndexOutOfRange { index: 1, count: 1 })
    );
    let as_collection = Collection::parse(&single, &limits).expect("single");
    assert_eq!(
        (as_collection.len(), as_collection.is_collection()),
        (1, false)
    );
    assert_eq!(as_collection.version(), None);
}

#[test]
fn style_reads_os2_and_head_and_best_match_selects_by_style() {
    let data = ttc(
        2,
        &[
            styled("Test-Light", 300, 0x40),
            styled("Test-Regular", 400, 0x40),
            styled("Test-Italic", 400, 0x01),
            styled("Test-Bold", 700, 0x20),
            styled("Test-BoldOblique", 700, 0x0200),
        ],
    );
    let collection = Collection::parse(&data, &FontLimits::default()).expect("collection");
    let style = |index: usize| collection.face(index).expect("face").style();
    assert_eq!(
        style(0),
        FaceStyle {
            weight: 300,
            italic: false,
            width: 5
        }
    );
    assert!(style(2).italic, "fsSelection bit 0 is italic");
    assert!(style(4).italic && style(4).is_bold(), "bit 9 is oblique");
    assert_eq!(collection.best_match(FaceStyle::REGULAR), Some(1));
    assert_eq!(collection.best_match(FaceStyle::BOLD), Some(3));
    assert_eq!(collection.best_match(FaceStyle::ITALIC), Some(2));
    assert_eq!(collection.best_match(FaceStyle::BOLD_ITALIC), Some(4));
    assert_eq!(
        collection.best_match(FaceStyle {
            weight: 250,
            italic: false,
            width: 5
        }),
        Some(0)
    );

    // Without `OS/2`, the bits of `head.macStyle` give the style.
    let cmap = build_cmap(&[(u32::from('a'), 1)]).unwrap_or_default();
    let mut plain = font(&test_glyphs(), cmap, vec![]);
    let face = Face::parse(&plain, &FontLimits::default()).expect("plain");
    assert_eq!(face.style(), FaceStyle::REGULAR);
    let head = face.idx.head.off;
    plain[head + 44..head + 46].copy_from_slice(&3u16.to_be_bytes());
    let face = Face::parse(&plain, &FontLimits::default()).expect("plain");
    assert_eq!(face.style(), FaceStyle::BOLD_ITALIC);
}

#[test]
fn a_subset_of_a_collection_face_equals_the_subset_of_the_single_font() {
    let data = regular_and_bold(2);
    let face = Face::parse_index(&data, 1, &FontLimits::default()).expect("face 1");
    let single_data = styled("Test-Bold", 700, 0x20);
    let single = Face::parse(&single_data, &FontLimits::default()).expect("single");
    let used: GlyphSet = [(GlyphId(1), vec!['a']), (GlyphId(3), vec!['c'])]
        .into_iter()
        .collect();
    let from_collection = subset_truetype(&face, &used).expect("subset");
    let from_single = subset_truetype(&single, &used).expect("subset");
    assert_eq!(from_collection.bytes, from_single.bytes);
    assert_eq!(from_collection.gid_map, from_single.gid_map);
    assert_eq!(from_collection.to_unicode_cmap, from_single.to_unicode_cmap);
}

#[test]
fn standalone_sfnt_extracts_one_face_of_a_collection() {
    let data = regular_and_bold(1);
    let face = Face::parse_index(&data, 1, &FontLimits::default()).expect("face 1");
    let Ok(Cow::Owned(sfnt)) = face.standalone_sfnt() else {
        panic!("a collection face gives new bytes");
    };
    assert_eq!(
        u32::from_be_bytes([sfnt[0], sfnt[1], sfnt[2], sfnt[3]]),
        0x0001_0000
    );
    let alone = Face::parse(&sfnt, &FontLimits::default()).expect("extracted face");
    assert!(!alone.is_collection_face());
    assert_eq!(alone.postscript_name().as_deref(), Some("Test-Bold"));
    assert_eq!(alone.style(), face.style());
    assert_eq!(alone.num_glyphs(), face.num_glyphs());
    for g in 0..face.num_glyphs() {
        let (mut a, mut b) = (Recorder::default(), Recorder::default());
        let _ = alone.outline(GlyphId(g), &mut a);
        let _ = face.outline(GlyphId(g), &mut b);
        assert_eq!(a.0, b.0, "glyph {g}");
        assert_eq!(alone.advance(GlyphId(g)), face.advance(GlyphId(g)));
    }
    // A single font comes back as its own bytes.
    let single = main_font();
    let face = Face::parse(&single, &FontLimits::default()).expect("single");
    assert!(
        matches!(face.standalone_sfnt(), Ok(Cow::Borrowed(bytes)) if bytes == single.as_slice())
    );
}

/// The big-endian `u32` sum of `data`, zero padded.
fn u32_sum(data: &[u8]) -> u32 {
    data.chunks(4).fold(0u32, |sum, chunk| {
        let mut word = [0u8; 4];
        word[..chunk.len()].copy_from_slice(chunk);
        sum.wrapping_add(u32::from_be_bytes(word))
    })
}

/// The table checksums and `head.checkSumAdjustment` of an extracted face
/// follow the OpenType rule: both count `checkSumAdjustment` as 0, and the
/// sum of the whole file is `0xB1B0AFBA`.
#[test]
fn standalone_sfnt_writes_valid_checksums() {
    let data = regular_and_bold(1);
    let face = Face::parse_index(&data, 1, &FontLimits::default()).expect("face 1");
    let sfnt = face.standalone_sfnt().expect("extracted face");
    let word =
        |pos: usize| u32::from_be_bytes([sfnt[pos], sfnt[pos + 1], sfnt[pos + 2], sfnt[pos + 3]]);
    let tables = usize::from(u16::from_be_bytes([sfnt[4], sfnt[5]]));
    let mut saw_head = false;
    for i in 0..tables {
        let record = 12 + 16 * i;
        let (stored, offset, length) = (word(record + 4), word(record + 8), word(record + 12));
        let start = usize::try_from(offset).expect("offset");
        let mut table = sfnt[start..start + usize::try_from(length).expect("length")].to_vec();
        if sfnt[record..record + 4] == *b"head" {
            saw_head = true;
            assert_ne!(word(start + 8), 0, "the face has a checkSumAdjustment");
            table[8..12].fill(0);
        }
        assert_eq!(stored, u32_sum(&table), "table {i}");
    }
    assert!(saw_head);
    assert_eq!(u32_sum(&sfnt), 0xB1B0_AFBA);
}

#[test]
fn face_data_parses_collection_faces_that_share_bytes() {
    let data = Arc::new(regular_and_bold(2));
    let limits = FontLimits::default();
    let regular = FaceData::from_arc_index(Arc::clone(&data), 0, &limits).expect("face 0");
    let bold = FaceData::from_arc_index(Arc::clone(&data), 1, &limits).expect("face 1");
    assert!(Arc::ptr_eq(regular.shared_bytes(), bold.shared_bytes()));
    assert_eq!(bold.postscript_name(), Some("Test-Bold"));
    assert_eq!(bold.face().collection_index(), 1);
    let owned = FaceData::new_index(data.to_vec(), 1, &limits).expect("owned");
    assert_eq!(owned.postscript_name(), Some("Test-Bold"));
    assert!(FaceData::new_index(data.to_vec(), 5, &limits).is_err());
}

#[test]
fn damaged_collection_headers_give_errors() {
    let limits = FontLimits::default();
    let good = regular_and_bold(1);
    let header = |bytes: &[u8]| Collection::parse(bytes, &limits).err();
    assert_eq!(
        header(b"ttcf\0\x01"),
        Some(FontError::BadCollection("the header is truncated"))
    );
    assert_eq!(
        header(b"ttcf\0\x03\0\0\0\0\0\x01"),
        Some(FontError::BadCollection("the version is not 1.0 or 2.0"))
    );
    assert_eq!(
        header(b"ttcf\0\x01\0\0\0\0\0\0"),
        Some(FontError::BadCollection("the collection has no faces"))
    );
    assert_eq!(
        header(b"ttcf\0\x01\0\0\xFF\xFF\xFF\xFF"),
        Some(FontError::TooManyFaces(u32::MAX))
    );
    // The face count promises more offsets than the file has.
    assert_eq!(
        header(b"ttcf\0\x01\0\0\0\0\0\x09\0\0\0\x10"),
        Some(FontError::BadCollection("the header is truncated"))
    );
    // A face offset outside the file, and one inside the header.
    let mut outside = good.clone();
    outside[12..16].copy_from_slice(&u32::MAX.to_be_bytes());
    assert_eq!(
        header(&outside),
        Some(FontError::BadCollection(
            "a face offset is outside the file"
        ))
    );
    let mut inside = good.clone();
    inside[12..16].copy_from_slice(&4u32.to_be_bytes());
    assert_eq!(
        header(&inside),
        Some(FontError::BadCollection(
            "a face offset is outside the file"
        ))
    );
    // In version 2.0, a face offset in the `DSIG` fields of the header.
    let mut dsig = regular_and_bold(2);
    dsig[12..16].copy_from_slice(&(12u32 + 4 * 2).to_be_bytes());
    assert_eq!(
        header(&dsig),
        Some(FontError::BadCollection(
            "a face offset is outside the file"
        ))
    );
    assert!(Collection::parse(&regular_and_bold(2), &limits).is_ok());
    // A face that is itself a collection.
    let mut nested = good.clone();
    let dir =
        usize::try_from(u32::from_be_bytes([good[12], good[13], good[14], good[15]])).unwrap_or(0);
    nested[dir..dir + 4].copy_from_slice(b"ttcf");
    assert_eq!(
        Face::parse(&nested, &limits).err(),
        Some(FontError::BadCollection("a face is a nested collection"))
    );
    let small = FontLimits {
        max_collection_bytes: 64,
        ..FontLimits::default()
    };
    assert!(matches!(
        Collection::parse(&good, &small),
        Err(FontError::TooLarge { max: 64, .. })
    ));
    let few = FontLimits {
        max_collection_faces: 1,
        ..FontLimits::default()
    };
    assert_eq!(
        Collection::parse(&good, &few).err(),
        Some(FontError::TooManyFaces(2))
    );
}

#[test]
fn each_truncation_of_a_collection_fails_without_a_panic() {
    let data = regular_and_bold(2);
    let limits = FontLimits::default();
    for len in 0..data.len() {
        let part = &data[..len];
        if let Ok(collection) = Collection::parse(part, &limits) {
            for index in 0..collection.len() {
                if let Ok(face) = collection.face(index) {
                    let _ = face.standalone_sfnt();
                    let _ = face.style();
                }
            }
            let _ = collection.best_match(FaceStyle::BOLD);
        }
        let _ = Face::parse_index(part, 1, &limits);
    }
    // Overlapping tables that are larger than the file do not extract.
    let mut overlap = regular_and_bold(1);
    let dir = usize::try_from(u32::from_be_bytes([
        overlap[16],
        overlap[17],
        overlap[18],
        overlap[19],
    ]))
    .unwrap_or(0);
    let tables = usize::from(u16::from_be_bytes([overlap[dir + 4], overlap[dir + 5]]));
    let file_len = u32::try_from(overlap.len()).unwrap_or(0);
    for i in 0..tables {
        let rec = dir + 12 + 16 * i;
        let tag = [
            overlap[rec],
            overlap[rec + 1],
            overlap[rec + 2],
            overlap[rec + 3],
        ];
        if tag == *b"name" || tag == *b"OS/2" {
            // Each of these tables covers the whole file.
            overlap[rec + 8..rec + 12].copy_from_slice(&0u32.to_be_bytes());
            overlap[rec + 12..rec + 16].copy_from_slice(&file_len.to_be_bytes());
        }
    }
    let face = Face::parse_index(&overlap, 1, &limits).expect("face 1");
    assert!(matches!(
        face.standalone_sfnt(),
        Err(FontError::BadTable {
            reason: "the tables of the face are larger than the file",
            ..
        })
    ));
}

/// A `CFF ` table with one font name, the Top DICT `top` and a charset at
/// the offset that the Top DICT gives.
fn cff_with_charset(charset: &[u8]) -> Vec<u8> {
    // Header (4 bytes), Name INDEX "A" (6 bytes), Top DICT INDEX.
    let mut top = vec![139, 139, 139, 12, 30];
    // The charset offset as a 2-byte integer (28): after the Top DICT INDEX
    // and an empty String INDEX and Global Subr INDEX.
    // The Top DICT INDEX (5 bytes and the DICT with 4 more bytes), then 6
    // bytes for two empty INDEX structures and padding.
    let index_len = 5 + top.len() + 4 + 6;
    let offset = 4 + 6 + index_len;
    top.push(28);
    top.extend(u16::try_from(offset).unwrap_or(0).to_be_bytes());
    top.push(15);
    let mut out = vec![1, 0, 4, 1];
    out.extend([0, 1, 1, 1, 2, b'A']);
    out.extend([0, 1, 1, 1, 1 + u8::try_from(top.len()).unwrap_or(0)]);
    out.extend(&top);
    out.extend([0, 0, 0, 0, 0, 0]);
    assert_eq!(out.len(), offset);
    out.extend(charset);
    out
}

/// A CFF font with `glyphs` glyphs and a CFF table.
fn cff_face(glyphs: u16, cff: Vec<u8>) -> Vec<u8> {
    let mut head = vec![0u8; 54];
    head[12..16].copy_from_slice(&0x5F0F_3CF5u32.to_be_bytes());
    head[18..20].copy_from_slice(&1000u16.to_be_bytes());
    let mut hhea = vec![0u8; 36];
    hhea[34..36].copy_from_slice(&1u16.to_be_bytes());
    let mut maxp = u16s(&[0, 0x5000, glyphs]);
    maxp.extend([0, 0]);
    let tables = vec![
        (*b"CFF ", cff),
        (*b"head", head),
        (*b"hhea", hhea),
        (*b"hmtx", u16s(&[500, 0])),
        (*b"maxp", maxp),
    ];
    crate::subset::build_sfnt_version(0x4F54_544F, tables).unwrap_or_default()
}

#[test]
fn cid_map_reads_each_charset_format() {
    let limits = FontLimits::default();
    let cids = |glyphs: u16, charset: &[u8]| {
        let data = cff_face(glyphs, cff_with_charset(charset));
        let face = Face::parse(&data, &limits).expect("cff face");
        assert!(face.is_cid_keyed_cff());
        face.cid_map()
    };
    // Format 0: one CID for each glyph after `.notdef`.
    assert_eq!(
        cids(4, &[0, 0, 7, 0, 9, 0x12, 0x34]),
        Some(vec![0, 7, 9, 0x1234])
    );
    // Format 1: ranges with an 8-bit count of the glyphs that follow.
    assert_eq!(
        cids(5, &[1, 0, 100, 2, 0, 50, 0]),
        Some(vec![0, 100, 101, 102, 50])
    );
    // Format 2: ranges with a 16-bit count.
    assert_eq!(cids(4, &[2, 0, 1, 0, 2]), Some(vec![0, 1, 2, 3]));
    // A range with more glyphs than the font has left gives None.
    assert_eq!(cids(4, &[1, 0, 100, 3]), None);
    assert_eq!(cids(4, &[2, 0, 1, 0, 3]), None);
    assert_eq!(cids(5, &[1, 0, 100, 2, 0, 50, 1]), None);
    // A truncated charset, an unknown format and a repeated CID give None.
    assert_eq!(cids(4, &[0, 0, 7]), None);
    assert_eq!(cids(2, &[3, 0, 1]), None);
    assert_eq!(cids(3, &[0, 0, 7, 0, 7]), None);
    // A name-keyed font has no CID map.
    // The ROS of the test font names standard strings (SID 0).
    let data = cff_face(4, cff_with_charset(&[2, 0, 1, 0, 2]));
    let face = Face::parse(&data, &limits).expect("cff face");
    assert_eq!(face.cid_system_info(), None);
    let named = cff_face(1, {
        let mut out = vec![1, 0, 4, 1];
        out.extend([0, 1, 1, 1, 2, b'A', 0, 1, 1, 1, 3, 139, 17]);
        out
    });
    let face = Face::parse(&named, &limits).expect("named face");
    assert!(!face.is_cid_keyed_cff());
    assert_eq!(face.cid_map(), None);
}

/// A CID-keyed `CFF ` table whose `ROS` names the custom strings `Adobe`
/// and `Japan1` (SIDs 391 and 392) and the supplement 6.
fn cff_with_ros() -> Vec<u8> {
    // ROS: 391 and 392 as 2-byte integers (248 27, 248 28), 6 as 145.
    let top = [248, 27, 248, 28, 145, 12, 30];
    let mut out = vec![1, 0, 4, 1];
    out.extend([0, 1, 1, 1, 2, b'A']);
    out.extend([0, 1, 1, 1, 1 + u8::try_from(top.len()).unwrap_or(0)]);
    out.extend(top);
    // String INDEX: "Adobe" and "Japan1". Then an empty Global Subr INDEX.
    out.extend([0, 2, 1, 1, 6, 12]);
    out.extend(b"AdobeJapan1");
    out.extend([0, 0]);
    out
}

#[test]
fn cid_system_info_reads_the_ros_of_the_top_dict() {
    let limits = FontLimits::default();
    let data = cff_face(1, cff_with_ros());
    let face = Face::parse(&data, &limits).expect("cff face");
    assert!(face.is_cid_keyed_cff());
    assert_eq!(
        face.cid_system_info(),
        Some(CidSystemInfo {
            registry: "Adobe".to_owned(),
            ordering: "Japan1".to_owned(),
            supplement: 6,
        })
    );
    // A TrueType font has no character collection.
    let single = main_font();
    let face = Face::parse(&single, &limits).expect("single");
    assert_eq!(face.cid_system_info(), None);
}

//! The `CFF ` tables that the face reads: INDEX, strings, the Top DICT and the charset.

use super::Face;
use crate::reader::{i16_at, slice, u8_at, u16_at, u32_at};

/// The header of a CFF INDEX with at least one element.
struct CffIndex {
    pos: usize,
    count: usize,
    off_size: usize,
    /// The position one byte before the data (offsets are 1-based).
    data: usize,
}

impl CffIndex {
    /// Reads the header of the CFF INDEX at `pos`. Returns `Ok(None)` for
    /// an empty INDEX (2 bytes).
    fn at(cff: &[u8], pos: usize) -> Option<Option<Self>> {
        let count = usize::from(u16_at(cff, pos)?);
        if count == 0 {
            return Some(None);
        }
        let off_size = usize::from(u8_at(cff, pos + 2)?);
        if !(1..=4).contains(&off_size) {
            return None;
        }
        let data = (pos + 3 + (count + 1) * off_size).checked_sub(1)?;
        Some(Some(CffIndex {
            pos,
            count,
            off_size,
            data,
        }))
    }

    /// Returns offset `k` (from 0 to `count`) of the INDEX.
    fn offset(&self, cff: &[u8], k: usize) -> Option<usize> {
        let bytes = slice(cff, self.pos + 3 + k * self.off_size, self.off_size)?;
        Some(
            bytes
                .iter()
                .fold(0usize, |acc, b| (acc << 8) | usize::from(*b)),
        )
    }

    /// Returns the bounds of element `k`.
    fn item(&self, cff: &[u8], k: usize) -> Option<(usize, usize)> {
        if k >= self.count {
            return None;
        }
        let (start, end) = (self.offset(cff, k)?, self.offset(cff, k + 1)?);
        if start == 0 || end < start {
            return None;
        }
        Some((self.data.checked_add(start)?, self.data.checked_add(end)?))
    }
}

/// Returns the byte size of the CFF INDEX at `pos`, and the bounds of its
/// first element.
fn cff_index(cff: &[u8], pos: usize) -> Option<(usize, Option<(usize, usize)>)> {
    let Some(index) = CffIndex::at(cff, pos)? else {
        return Some((2, None));
    };
    let first = index.item(cff, 0)?;
    let end = index.data.checked_add(index.offset(cff, index.count)?)?;
    if end < first.1 {
        return None;
    }
    Some((end.checked_sub(pos)?, Some(first)))
}

/// The number of standard strings of CFF (SIDs 0 to 390). A larger SID
/// selects an element of the String INDEX.
const CFF_STANDARD_STRINGS: u16 = 391;

/// Returns the custom string `sid` of a `CFF ` table from its String INDEX
/// at `strings`. A standard string (SID below 391) gives `None`.
fn cff_custom_string(cff: &[u8], strings: usize, sid: i64) -> Option<String> {
    let sid = u16::try_from(sid).ok()?.checked_sub(CFF_STANDARD_STRINGS)?;
    let index = CffIndex::at(cff, strings)??;
    let (start, end) = index.item(cff, usize::from(sid))?;
    let bytes = cff.get(start..end)?;
    bytes
        .iter()
        .all(u8::is_ascii_graphic)
        .then(|| String::from_utf8_lossy(bytes).into_owned())
}

/// The character collection of a CID-keyed `CFF ` font: the operands of the
/// `ROS` operator of the Top DICT. A PDF gives these values in the
/// `/CIDSystemInfo` of the font.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CidSystemInfo {
    /// The issuer of the character collection, for example `Adobe`.
    pub registry: String,
    /// The name of the character collection, for example `Japan1`.
    pub ordering: String,
    /// The version of the character collection.
    pub supplement: i64,
}

/// The values of a CFF Top DICT that the face reads.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct TopDict {
    /// The DICT has the `ROS` operator (`12 30`): the font is CID-keyed.
    pub(crate) ros: bool,
    /// The registry SID, the ordering SID and the supplement of `ROS`,
    /// when the operator has these three operands.
    pub(crate) ros_operands: Option<[i64; 3]>,
    /// The offset of the charset from the start of the `CFF ` table.
    pub(crate) charset: Option<usize>,
    /// The offset of the String INDEX from the start of the `CFF ` table.
    pub(crate) strings: usize,
}

/// The largest number of operands before one DICT operator.
const MAX_DICT_OPERANDS: usize = 48;

/// Reads the Top DICT of a `CFF ` table. Returns `None` for a damaged table.
fn cff_top_dict(cff: &[u8]) -> Option<TopDict> {
    let header = usize::from(u8_at(cff, 2)?);
    let (names, _) = cff_index(cff, header)?;
    let top_pos = header.checked_add(names)?;
    let (top_size, top) = cff_index(cff, top_pos)?;
    let (start, end) = top?;
    let dict = cff.get(start..end)?;
    let mut out = TopDict {
        strings: top_pos.checked_add(top_size)?,
        ..TopDict::default()
    };
    let mut operands: Vec<i64> = Vec::new();
    let mut pos = 0;
    while let Some(&b0) = dict.get(pos) {
        let byte = |k: usize| dict.get(pos + k).copied().map(i64::from);
        let (operand, size) = match b0 {
            0..=21 => {
                let (op, size) = if b0 == 12 {
                    (1200 + byte(1)?, 2)
                } else {
                    (i64::from(b0), 1)
                };
                match op {
                    1230 => {
                        out.ros = true;
                        out.ros_operands = match operands.as_slice() {
                            &[registry, ordering, supplement] => {
                                Some([registry, ordering, supplement])
                            }
                            _ => None,
                        };
                    }
                    15 => {
                        out.charset = operands.last().and_then(|&v| usize::try_from(v).ok());
                    }
                    _ => {}
                }
                operands.clear();
                pos += size;
                continue;
            }
            28 => (i64::from(i16_at(dict, pos + 1)?), 3),
            29 => (
                i64::from(i32::from_be_bytes(u32_at(dict, pos + 1)?.to_be_bytes())),
                5,
            ),
            30 => {
                // A real number: nibbles up to the end nibble 0xF. No value
                // that the face reads is a real number.
                let len = dict
                    .get(pos + 1..)?
                    .iter()
                    .position(|b| b & 0x0F == 0x0F || b >> 4 == 0x0F)?;
                (0, len + 2)
            }
            32..=246 => (i64::from(b0) - 139, 1),
            247..=250 => ((i64::from(b0) - 247) * 256 + byte(1)? + 108, 2),
            251..=254 => (-(i64::from(b0) - 251) * 256 - byte(1)? - 108, 2),
            _ => return None,
        };
        operands.push(operand);
        if operands.len() > MAX_DICT_OPERANDS {
            return None;
        }
        pos += size;
    }
    Some(out)
}

/// Returns `true` when the Top DICT of a `CFF ` table has the `ROS`
/// operator (`12 30`), which makes the font CID-keyed.
pub(crate) fn cff_is_cid_keyed(cff: &[u8]) -> bool {
    cff_top_dict(cff).is_some_and(|dict| dict.ros)
}

/// Reads the charset at `offset` of a `CFF ` table: the SID or CID of each
/// glyph, by glyph ID. Glyph 0 is `.notdef` with the value 0. The offsets
/// 0, 1 and 2 select predefined charsets, which no CID-keyed font has.
fn cff_charset(cff: &[u8], offset: usize, num_glyphs: u16) -> Option<Vec<u16>> {
    if offset <= 2 {
        return None;
    }
    let count = usize::from(num_glyphs);
    let mut out = Vec::with_capacity(count);
    out.push(0u16);
    let format = u8_at(cff, offset)?;
    let mut pos = offset.checked_add(1)?;
    match format {
        0 => {
            while out.len() < count {
                out.push(u16_at(cff, pos)?);
                pos += 2;
            }
        }
        1 | 2 => {
            while out.len() < count {
                let first = u16_at(cff, pos)?;
                let left = if format == 1 {
                    u16::from(u8_at(cff, pos + 2)?)
                } else {
                    u16_at(cff, pos + 2)?
                };
                pos += if format == 1 { 3 } else { 4 };
                // A range with more glyphs than the font has left is damaged.
                if usize::from(left) >= count - out.len() {
                    return None;
                }
                for k in 0..=left {
                    out.push(first.checked_add(k)?);
                }
            }
        }
        _ => return None,
    }
    Some(out)
}

impl<'a> Face<'a> {
    /// Returns the CID of each glyph of a CID-keyed `CFF ` face, by glyph
    /// ID, from the charset of the font.
    ///
    /// A PDF that embeds such a face selects glyphs by CID, and the CID of
    /// a glyph can be different from its glyph ID. Returns `None` when the
    /// face is not CID-keyed, when the charset is damaged, or when two
    /// glyphs have the same CID.
    pub fn cid_map(&self) -> Option<Vec<u16>> {
        if !self.idx.cid_keyed {
            return None;
        }
        let cff = self.opt_table(self.idx.cff);
        let charset = cff_top_dict(cff)?.charset?;
        let cids = cff_charset(cff, charset, self.idx.num_glyphs)?;
        let mut seen = vec![false; usize::from(u16::MAX) + 1];
        for &cid in &cids {
            let slot = seen.get_mut(usize::from(cid))?;
            if *slot {
                return None;
            }
            *slot = true;
        }
        Some(cids)
    }

    /// Returns the character collection (`Registry`, `Ordering` and
    /// `Supplement`) of a CID-keyed `CFF ` face, from the `ROS` operator of
    /// the Top DICT. Returns `None` when the face is not CID-keyed, when the
    /// Top DICT is damaged, or when `ROS` names a standard string, which no
    /// real character collection uses.
    pub fn cid_system_info(&self) -> Option<CidSystemInfo> {
        if !self.idx.cid_keyed {
            return None;
        }
        let cff = self.opt_table(self.idx.cff);
        let top = cff_top_dict(cff)?;
        let [registry, ordering, supplement] = top.ros_operands?;
        Some(CidSystemInfo {
            registry: cff_custom_string(cff, top.strings, registry)?,
            ordering: cff_custom_string(cff, top.strings, ordering)?,
            supplement,
        })
    }
}

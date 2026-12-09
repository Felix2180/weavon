//! The SFNT table directory, the basic tables and TrueType outlines.

use std::borrow::Cow;
use std::cmp::Ordering;
use std::collections::HashSet;
use std::fmt;

use crate::collection::{self, FaceStyle, TTCF};
use crate::error::{FontError, FontLimits};
use crate::fallback::{ScriptId, is_cluster_visible};
use crate::otl;
use crate::reader::{binary_search, i16_at, slice, tag_at, u8_at, u16_at, u32_at};

/// A glyph index in a font.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct GlyphId(pub u16);

/// A glyph bounding box in font units.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rect {
    /// The minimum x coordinate.
    pub x_min: i16,
    /// The minimum y coordinate.
    pub y_min: i16,
    /// The maximum x coordinate.
    pub x_max: i16,
    /// The maximum y coordinate.
    pub y_max: i16,
}

/// Compact script and Unicode-page coverage summary extracted from a font's
/// `cmap` table for fast system-font indexing and cache serialization.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CoverageSummary {
    /// Bitmask of [`ScriptId`] values covered by this face (`1 << (script as u8)`).
    pub script_mask: u64,
    /// 256-bit bitmap covering BMP 256-code-point pages (`0x0000..=0xFFFF`).
    pub bmp_pages: [u64; 4],
    /// 64-bit bitmap covering SMP 1024-code-point blocks (`0x10000..=0x1FBFF`,
    /// bits `0..=62`) and supplementary ideographic/other planes (`>= 0x20000`,
    /// bit `63`).
    pub smp_pages: u64,
}

impl CoverageSummary {
    /// Marks a mapped Unicode scalar range `start..=end` in the page bitmaps.
    pub fn mark_range(&mut self, start: u32, end: u32) {
        if start > end {
            return;
        }
        if start <= 0xFFFF {
            let first_page = (start >> 8) as usize;
            let last_page = (end.min(0xFFFF) >> 8) as usize;
            for page in first_page..=last_page {
                self.bmp_pages[page / 64] |= 1u64 << (page % 64);
            }
        }
        if end >= 0x10000 {
            let smp_start = start.max(0x10000);
            if smp_start <= 0x1FBFF {
                let first_bit = ((smp_start - 0x10000) >> 10) as usize;
                let last_bit = ((end.min(0x1FBFF) - 0x10000) >> 10) as usize;
                for bit in first_bit..=last_bit.min(62) {
                    self.smp_pages |= 1u64 << bit;
                }
            }
            if end >= 0x20000 {
                self.smp_pages |= 1u64 << 63;
            }
        }
    }

    /// Returns `true` when the font's `cmap` maps at least one code point in
    /// the Unicode page containing `c`.
    pub fn may_cover_char(&self, c: char) -> bool {
        let cp = u32::from(c);
        if cp <= 0xFFFF {
            let page = (cp >> 8) as usize;
            (self.bmp_pages[page / 64] & (1u64 << (page % 64))) != 0
        } else if cp <= 0x1FBFF {
            let bit = ((cp - 0x10000) >> 10) as usize;
            (self.smp_pages & (1u64 << bit)) != 0
        } else {
            (self.smp_pages & (1u64 << 63)) != 0
        }
    }

    /// Returns `true` when the font's page bitmaps cover every visible code
    /// point in `cluster`.
    pub fn may_cover_cluster(&self, cluster: &str) -> bool {
        let mut any = false;
        for c in cluster.chars() {
            if is_cluster_visible(c) {
                any = true;
                if !self.may_cover_char(c) {
                    return false;
                }
            }
        }
        any
    }

    /// Returns `true` when `script` is marked in `script_mask`.
    pub const fn has_script(&self, script: ScriptId) -> bool {
        (self.script_mask & script.bit()) != 0
    }
}

/// The vertical metrics and style values of a font, in font units.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VMetrics {
    /// The number of font units in one em.
    pub units_per_em: u16,
    /// The distance from the baseline to the top of the line (positive).
    pub ascender: i16,
    /// The distance from the baseline to the bottom of the line (negative).
    pub descender: i16,
    /// The extra space between lines.
    pub line_gap: i16,
    /// The height of capital letters.
    pub cap_height: i16,
    /// The height of lowercase letters such as `x`.
    pub x_height: i16,
    /// The italic angle in degrees counterclockwise from vertical.
    pub italic_angle: f32,
    /// True when all glyphs have the same advance width.
    pub is_fixed_pitch: bool,
}

/// The kind of glyph outlines in a font.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OutlineFormat {
    /// Quadratic outlines in the `glyf` table.
    TrueType,
    /// Cubic outlines in the `CFF ` or `CFF2` table.
    Cff,
    /// Bitmap-only glyphs (`sbix`, `CBDT`/`CBLC`, or `EBDT`/`EBLC`) without
    /// vector `glyf` or `CFF`/`CFF2` outline tables.
    Bitmap,
}

/// Receives the segments of a glyph outline, in font units.
pub trait PathSink {
    /// Starts a new contour at (`x`, `y`).
    fn move_to(&mut self, x: f32, y: f32);
    /// Adds a straight line to (`x`, `y`).
    fn line_to(&mut self, x: f32, y: f32);
    /// Adds a quadratic curve with the control point (`x1`, `y1`).
    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32);
    /// Adds a cubic curve with two control points.
    fn cubic_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32);
    /// Closes the current contour.
    fn close(&mut self);
}

/// Table tags.
pub(crate) mod tag {
    pub(crate) const HEAD: [u8; 4] = *b"head";
    pub(crate) const HHEA: [u8; 4] = *b"hhea";
    pub(crate) const MAXP: [u8; 4] = *b"maxp";
    pub(crate) const HMTX: [u8; 4] = *b"hmtx";
    pub(crate) const CMAP: [u8; 4] = *b"cmap";
    pub(crate) const LOCA: [u8; 4] = *b"loca";
    pub(crate) const GLYF: [u8; 4] = *b"glyf";
    pub(crate) const KERN: [u8; 4] = *b"kern";
    pub(crate) const GPOS: [u8; 4] = *b"GPOS";
    pub(crate) const GSUB: [u8; 4] = *b"GSUB";
    pub(crate) const OS2: [u8; 4] = *b"OS/2";
    pub(crate) const POST: [u8; 4] = *b"post";
    pub(crate) const NAME: [u8; 4] = *b"name";
    pub(crate) const CFF: [u8; 4] = *b"CFF ";
    pub(crate) const CFF2: [u8; 4] = *b"CFF2";
    pub(crate) const SBIX: [u8; 4] = *b"sbix";
    pub(crate) const CBDT: [u8; 4] = *b"CBDT";
    pub(crate) const CBLC: [u8; 4] = *b"CBLC";
    pub(crate) const EBDT: [u8; 4] = *b"EBDT";
    pub(crate) const EBLC: [u8; 4] = *b"EBLC";
    pub(crate) const SFNT: [u8; 4] = *b"sfnt";
    pub(crate) const DSIG: [u8; 4] = *b"DSIG";
}

/// The location of a table in the font file.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Span {
    pub(crate) off: usize,
    pub(crate) len: usize,
}

/// The selected `cmap` subtable.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct CmapSub {
    span: Span,
    format: u16,
    symbol: bool,
}

/// The parsed table offsets and header values of a font. The index holds no
/// reference, so [`crate::FaceData`] can keep it next to the owned bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct FaceIndex {
    /// The offset of the table directory in the file: 0 for a single font.
    pub(crate) dir: usize,
    /// The index of the face in its collection: 0 for a single font.
    pub(crate) face_index: usize,
    /// True when the file is a font collection (`ttcf`).
    pub(crate) in_collection: bool,
    pub(crate) head: Span,
    pub(crate) hhea: Span,
    pub(crate) maxp: Span,
    pub(crate) hmtx: Span,
    pub(crate) loca: Option<Span>,
    pub(crate) glyf: Option<Span>,
    pub(crate) cmap: Option<CmapSub>,
    pub(crate) kern: Option<Span>,
    pub(crate) gpos: Option<Span>,
    pub(crate) gsub: Option<Span>,
    pub(crate) os2: Option<Span>,
    pub(crate) post: Option<Span>,
    pub(crate) name: Option<Span>,
    pub(crate) cff: Option<Span>,
    pub(crate) cff2: Option<Span>,
    pub(crate) units_per_em: u16,
    pub(crate) num_glyphs: u16,
    pub(crate) num_h_metrics: u16,
    pub(crate) loca_long: bool,
    pub(crate) outline: OutlineFormat,
    pub(crate) max_depth: u8,
    /// The `CFF ` table is CID-keyed: its Top DICT has the `ROS` operator.
    pub(crate) cid_keyed: bool,
    /// True when the font contains bitmap glyph tables (`sbix`, `CBDT`/`CBLC`,
    /// or `EBDT`/`EBLC`).
    pub(crate) has_bitmap: bool,
    /// True when the font has no usable vector outlines (`glyf`/`CFF`/`CFF2`)
    /// and relies on bitmap strikes (for example `sbix` or `CBDT`/`CBLC` emoji
    /// fonts, including `sbix` fonts whose `glyf` table holds only empty or
    /// degenerate dummy contours).
    pub(crate) bitmap_only: bool,
}

/// A parsed font that borrows its bytes.
///
/// Parsing checks the table directory and the header tables. Each lookup
/// checks its own bounds, so a damaged glyph or layout table gives `None`,
/// zero or an error, never a panic.
#[derive(Clone, Copy)]
pub struct Face<'a> {
    pub(crate) data: &'a [u8],
    pub(crate) idx: FaceIndex,
}

impl fmt::Debug for Face<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Face")
            .field("len", &self.data.len())
            .field("num_glyphs", &self.idx.num_glyphs)
            .field("outline", &self.idx.outline)
            .finish()
    }
}

/// The largest number of components that one outline call visits.
const MAX_COMPONENTS: usize = 4096;
/// The largest number of points that one outline call reads.
const MAX_POINTS: usize = 1 << 20;

/// The composite glyph flags.
pub(crate) mod comp {
    pub(crate) const ARG_1_AND_2_ARE_WORDS: u16 = 0x0001;
    pub(crate) const ARGS_ARE_XY_VALUES: u16 = 0x0002;
    pub(crate) const WE_HAVE_A_SCALE: u16 = 0x0008;
    pub(crate) const MORE_COMPONENTS: u16 = 0x0020;
    pub(crate) const WE_HAVE_AN_X_AND_Y_SCALE: u16 = 0x0040;
    pub(crate) const WE_HAVE_A_TWO_BY_TWO: u16 = 0x0080;
    pub(crate) const WE_HAVE_INSTRUCTIONS: u16 = 0x0100;
    pub(crate) const SCALED_COMPONENT_OFFSET: u16 = 0x0800;
}

/// One component of a composite glyph.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Component {
    /// The byte offset of the glyph ID in the glyph data.
    pub(crate) glyph_pos: usize,
    pub(crate) flags: u16,
    pub(crate) glyph: u16,
    transform: [f32; 6],
}

/// A parsed composite glyph.
pub(crate) struct Composite {
    pub(crate) components: Vec<Component>,
    /// The byte offset after the last component record.
    pub(crate) end: usize,
}

/// A parsed simple glyph.
pub(crate) struct Simple {
    end_pts: Vec<u16>,
    points: Vec<(i32, i32, bool)>,
    /// The byte range of the instructions.
    pub(crate) instructions: (usize, usize),
    /// The byte offset after the coordinates.
    pub(crate) end: usize,
}

/// The data of one glyph.
pub(crate) enum GlyphData<'a> {
    Empty,
    Simple(&'a [u8]),
    Composite(&'a [u8]),
}

fn bad(tag: [u8; 4], reason: &'static str) -> FontError {
    FontError::BadTable { tag, reason }
}

fn f2dot14(v: i16) -> f32 {
    f32::from(v) / 16384.0
}

/// Applies the affine transform `t` to a point.
fn apply(t: &[f32; 6], x: f32, y: f32) -> (f32, f32) {
    (t[0] * x + t[2] * y + t[4], t[1] * x + t[3] * y + t[5])
}

/// Returns the transform that applies `local` and then `parent`.
fn compose(p: &[f32; 6], l: &[f32; 6]) -> [f32; 6] {
    [
        p[0] * l[0] + p[2] * l[1],
        p[1] * l[0] + p[3] * l[1],
        p[0] * l[2] + p[2] * l[3],
        p[1] * l[2] + p[3] * l[3],
        p[0] * l[4] + p[2] * l[5] + p[4],
        p[1] * l[4] + p[3] * l[5] + p[5],
    ]
}

const IDENTITY: [f32; 6] = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];

/// Parses a simple glyph. `data` holds the whole glyph record.
pub(crate) fn parse_simple(data: &[u8]) -> Result<Simple, FontError> {
    let t = tag::GLYF;
    let trunc = FontError::Truncated(t);
    let n_contours = usize::try_from(i16_at(data, 0).ok_or(trunc.clone())?)
        .map_err(|_| bad(t, "negative contour count in simple glyph"))?;
    let mut end_pts = Vec::with_capacity(n_contours);
    let mut prev: Option<u16> = None;
    for i in 0..n_contours {
        let e = u16_at(data, 10 + 2 * i).ok_or(trunc.clone())?;
        if prev.is_some_and(|p| e <= p) {
            return Err(bad(t, "contour end points are not increasing"));
        }
        prev = Some(e);
        end_pts.push(e);
    }
    let n_points = prev.map_or(0, |p| usize::from(p) + 1);
    let ilen_pos = 10 + 2 * n_contours;
    let ilen = usize::from(u16_at(data, ilen_pos).ok_or(trunc.clone())?);
    let istart = ilen_pos + 2;
    let iend = istart + ilen;
    if iend > data.len() {
        return Err(trunc);
    }
    let mut pos = iend;
    let mut flags = Vec::with_capacity(n_points);
    while flags.len() < n_points {
        let f = u8_at(data, pos).ok_or(trunc.clone())?;
        pos += 1;
        let mut count = 1usize;
        if f & 0x08 != 0 {
            count += usize::from(u8_at(data, pos).ok_or(trunc.clone())?);
            pos += 1;
        }
        for _ in 0..count.min(n_points - flags.len()) {
            flags.push(f);
        }
    }
    let mut xs = Vec::with_capacity(n_points);
    let mut v = 0i32;
    for &f in &flags {
        if f & 0x02 != 0 {
            let b = i32::from(u8_at(data, pos).ok_or(trunc.clone())?);
            pos += 1;
            v += if f & 0x10 != 0 { b } else { -b };
        } else if f & 0x10 == 0 {
            v += i32::from(i16_at(data, pos).ok_or(trunc.clone())?);
            pos += 2;
        }
        xs.push(v);
    }
    let mut points = Vec::with_capacity(n_points);
    v = 0;
    for (&f, &x) in flags.iter().zip(&xs) {
        if f & 0x04 != 0 {
            let b = i32::from(u8_at(data, pos).ok_or(trunc.clone())?);
            pos += 1;
            v += if f & 0x20 != 0 { b } else { -b };
        } else if f & 0x20 == 0 {
            v += i32::from(i16_at(data, pos).ok_or(trunc.clone())?);
            pos += 2;
        }
        points.push((x, v, f & 0x01 != 0));
    }
    Ok(Simple {
        end_pts,
        points,
        instructions: (istart, iend),
        end: pos,
    })
}

/// Parses the component records of a composite glyph.
pub(crate) fn parse_composite(data: &[u8]) -> Result<Composite, FontError> {
    let trunc = FontError::Truncated(tag::GLYF);
    let mut pos = 10usize;
    let mut components = Vec::new();
    loop {
        let flags = u16_at(data, pos).ok_or(trunc.clone())?;
        let glyph = u16_at(data, pos + 2).ok_or(trunc.clone())?;
        let glyph_pos = pos + 2;
        pos += 4;
        let xy = flags & comp::ARGS_ARE_XY_VALUES != 0;
        let (dx, dy) = if flags & comp::ARG_1_AND_2_ARE_WORDS != 0 {
            let a = i16_at(data, pos).ok_or(trunc.clone())?;
            let b = i16_at(data, pos + 2).ok_or(trunc.clone())?;
            pos += 4;
            (f32::from(a), f32::from(b))
        } else {
            let a = u8_at(data, pos).ok_or(trunc.clone())?;
            let b = u8_at(data, pos + 1).ok_or(trunc.clone())?;
            pos += 2;
            (
                f32::from(i8::from_be_bytes([a])),
                f32::from(i8::from_be_bytes([b])),
            )
        };
        // Point matching is rare; it places the component without offset.
        let (dx, dy) = if xy { (dx, dy) } else { (0.0, 0.0) };
        let mut m = [1.0, 0.0, 0.0, 1.0];
        if flags & comp::WE_HAVE_A_SCALE != 0 {
            let s = f2dot14(i16_at(data, pos).ok_or(trunc.clone())?);
            pos += 2;
            m = [s, 0.0, 0.0, s];
        } else if flags & comp::WE_HAVE_AN_X_AND_Y_SCALE != 0 {
            let sx = f2dot14(i16_at(data, pos).ok_or(trunc.clone())?);
            let sy = f2dot14(i16_at(data, pos + 2).ok_or(trunc.clone())?);
            pos += 4;
            m = [sx, 0.0, 0.0, sy];
        } else if flags & comp::WE_HAVE_A_TWO_BY_TWO != 0 {
            for (k, slot) in m.iter_mut().enumerate() {
                *slot = f2dot14(i16_at(data, pos + 2 * k).ok_or(trunc.clone())?);
            }
            pos += 8;
        }
        let (ex, ey) = if flags & comp::SCALED_COMPONENT_OFFSET != 0 {
            (m[0] * dx + m[2] * dy, m[1] * dx + m[3] * dy)
        } else {
            (dx, dy)
        };
        components.push(Component {
            glyph_pos,
            flags,
            glyph,
            transform: [m[0], m[1], m[2], m[3], ex, ey],
        });
        if flags & comp::MORE_COMPONENTS == 0 {
            break;
        }
    }
    Ok(Composite {
        components,
        end: pos,
    })
}

/// Sends one closed contour of quadratic points to `sink`.
fn emit_contour(pts: &[(f32, f32, bool)], sink: &mut impl PathSink) {
    let n = pts.len();
    let (Some(&first), Some(&last)) = (pts.first(), pts.last()) else {
        return;
    };
    let mid = |a: (f32, f32), b: (f32, f32)| ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0);
    let first_on = pts.iter().position(|p| p.2);
    let (start, offset, count) = match first_on {
        Some(i) => {
            let p = pts.get(i).copied().unwrap_or(first);
            ((p.0, p.1), i + 1, n - 1)
        }
        None => (mid((last.0, last.1), (first.0, first.1)), 0, n),
    };
    sink.move_to(start.0, start.1);
    let mut pending: Option<(f32, f32)> = None;
    for k in 0..count {
        let Some(&(x, y, on)) = pts.get((offset + k) % n) else {
            continue;
        };
        if on {
            match pending.take() {
                Some(c) => sink.quad_to(c.0, c.1, x, y),
                None => sink.line_to(x, y),
            }
        } else {
            if let Some(c) = pending {
                let m = mid(c, (x, y));
                sink.quad_to(c.0, c.1, m.0, m.1);
            }
            pending = Some((x, y));
        }
    }
    if let Some(c) = pending {
        sink.quad_to(c.0, c.1, start.0, start.1);
    }
    sink.close();
}

/// The work budget of one outline call.
struct Budget {
    components: usize,
    points: usize,
}

/// Selects the best Unicode `cmap` subtable.
fn select_cmap(cmap: &[u8]) -> Option<CmapSub> {
    let count = usize::from(u16_at(cmap, 2)?);
    let mut best: Option<(u8, CmapSub)> = None;
    for i in 0..count {
        let rec = 4 + 8 * i;
        let (Some(platform), Some(encoding), Some(off)) = (
            u16_at(cmap, rec),
            u16_at(cmap, rec + 2),
            u32_at(cmap, rec + 4),
        ) else {
            break;
        };
        let Ok(off) = usize::try_from(off) else {
            continue;
        };
        let Some(format) = u16_at(cmap, off) else {
            continue;
        };
        let len = match format {
            4 | 6 => u16_at(cmap, off + 2).map(usize::from),
            12 | 13 => u32_at(cmap, off + 4).and_then(|l| usize::try_from(l).ok()),
            _ => None,
        };
        let Some(len) = len else { continue };
        if slice(cmap, off, len).is_none() {
            continue;
        }
        let unicode = platform == 0 || (platform == 3 && (encoding == 1 || encoding == 10));
        let symbol = platform == 3 && encoding == 0;
        let score = match (format, unicode, symbol) {
            (12, true, _) => 6,
            (4, true, _) => 5,
            (6, true, _) => 4,
            (13, true, _) => 3,
            (4 | 6 | 12, _, true) => 2,
            _ => 0,
        };
        if score > 0 && best.as_ref().is_none_or(|(s, _)| score > *s) {
            best = Some((
                score,
                CmapSub {
                    span: Span { off, len },
                    format,
                    symbol,
                },
            ));
        }
    }
    best.map(|(_, sub)| sub)
}

/// Looks up `code` in a `cmap` subtable.
fn cmap_lookup(sub: &[u8], format: u16, code: u32) -> Option<u16> {
    match format {
        4 => {
            let code = u16::try_from(code).ok()?;
            let seg_x2 = usize::from(u16_at(sub, 6)?);
            let seg = seg_x2 / 2;
            let ends = 14;
            let starts = ends + seg_x2 + 2;
            let deltas = starts + seg_x2;
            let ranges = deltas + seg_x2;
            // Find the first segment whose end code is not below `code`.
            let mut lo = 0usize;
            let mut hi = seg;
            while lo < hi {
                let mid = lo + (hi - lo) / 2;
                if u16_at(sub, ends + 2 * mid)? < code {
                    lo = mid + 1;
                } else {
                    hi = mid;
                }
            }
            let i = lo;
            if i >= seg {
                return None;
            }
            let start = u16_at(sub, starts + 2 * i)?;
            if code < start {
                return None;
            }
            let delta = u16_at(sub, deltas + 2 * i)?;
            let range_pos = ranges + 2 * i;
            let range = usize::from(u16_at(sub, range_pos)?);
            if range == 0 {
                return Some(code.wrapping_add(delta));
            }
            let pos = range_pos + range + 2 * usize::from(code - start);
            let g = u16_at(sub, pos)?;
            if g == 0 {
                None
            } else {
                Some(g.wrapping_add(delta))
            }
        }
        6 => {
            let first = u32::from(u16_at(sub, 6)?);
            let count = u32::from(u16_at(sub, 8)?);
            let i = code.checked_sub(first)?;
            if i >= count {
                return None;
            }
            u16_at(sub, 10 + 2 * usize::try_from(i).ok()?)
        }
        12 | 13 => {
            let n = usize::try_from(u32_at(sub, 12)?).ok()?;
            let n = n.min(sub.len().saturating_sub(16) / 12);
            let off = binary_search(sub, 16, n, 12, |o| {
                let s = u32_at(sub, o)?;
                let e = u32_at(sub, o + 4)?;
                Some(if e < code {
                    Ordering::Less
                } else if s > code {
                    Ordering::Greater
                } else {
                    Ordering::Equal
                })
            })?;
            let s = u32_at(sub, off)?;
            let g = u32_at(sub, off + 8)?;
            let g = if format == 12 {
                g.checked_add(code - s)?
            } else {
                g
            };
            u16::try_from(g).ok()
        }
        _ => None,
    }
}

/// Returns `true` when `gid` in a TrueType `glyf` table has a real vector
/// outline (a composite glyph, or a simple glyph with at least one contour of
/// three or more points). Color bitmap fonts such as Apple Color Emoji store
/// 1-point dummy contours in `glyf` solely to provide bounding boxes for
/// `sbix` strikes; those return `false`.
fn glyf_has_vector_outline(data: &[u8], loca: Span, glyf: Span, loca_long: bool, gid: u16) -> bool {
    let loca_bytes = data
        .get(loca.off..loca.off.saturating_add(loca.len))
        .unwrap_or_default();
    let glyf_bytes = data
        .get(glyf.off..glyf.off.saturating_add(glyf.len))
        .unwrap_or_default();
    let i = usize::from(gid);
    let (start, end) = if loca_long {
        (
            u32_at(loca_bytes, 4 * i).and_then(|v| usize::try_from(v).ok()),
            u32_at(loca_bytes, 4 * i + 4).and_then(|v| usize::try_from(v).ok()),
        )
    } else {
        (
            u16_at(loca_bytes, 2 * i).map(|v| 2 * usize::from(v)),
            u16_at(loca_bytes, 2 * i + 2).map(|v| 2 * usize::from(v)),
        )
    };
    let (Some(start), Some(end)) = (start, end) else {
        return false;
    };
    if start >= end {
        return false;
    }
    let Some(glyph) = glyf_bytes.get(start..end) else {
        return false;
    };
    if glyph.len() < 10 {
        return false;
    }
    let Some(n_contours) = i16_at(glyph, 0) else {
        return false;
    };
    if n_contours < 0 {
        return true;
    }
    let Ok(n_contours) = usize::try_from(n_contours) else {
        return false;
    };
    if n_contours == 0 {
        return false;
    }
    let mut prev: Option<u16> = None;
    for k in 0..n_contours {
        let Some(end_pt) = u16_at(glyph, 10 + 2 * k) else {
            return false;
        };
        let count = match prev {
            None => usize::from(end_pt) + 1,
            Some(p) if end_pt > p => usize::from(end_pt - p),
            Some(_) => return false,
        };
        if count >= 3 {
            return true;
        }
        prev = Some(end_pt);
    }
    false
}

/// Reads the table records of the directory at `dir`. The offsets in the
/// records count from the start of the file, also in a collection.
fn table_records(
    data: &[u8],
    dir: usize,
    limits: &FontLimits,
) -> Result<Vec<([u8; 4], Span)>, FontError> {
    let magic = u32_at(data, dir).ok_or(FontError::Truncated(tag::SFNT))?;
    match magic {
        0x0001_0000 | 0x7472_7565 | 0x4F54_544F => {}
        TTCF => return Err(FontError::BadCollection("a face is a nested collection")),
        other => return Err(FontError::BadMagic(other)),
    }
    let num_tables = u16_at(data, dir + 4).ok_or(FontError::Truncated(tag::SFNT))?;
    if num_tables > limits.max_table_count {
        return Err(FontError::TooManyTables(num_tables));
    }
    let mut tables: Vec<([u8; 4], Span)> = Vec::with_capacity(usize::from(num_tables));
    for i in 0..usize::from(num_tables) {
        let rec = dir + 12 + 16 * i;
        let t = tag_at(data, rec).ok_or(FontError::Truncated(tag::SFNT))?;
        let off = u32_at(data, rec + 8).ok_or(FontError::Truncated(tag::SFNT))?;
        let len = u32_at(data, rec + 12).ok_or(FontError::Truncated(tag::SFNT))?;
        let off = usize::try_from(off).map_err(|_| FontError::Truncated(t))?;
        let len = usize::try_from(len).map_err(|_| FontError::Truncated(t))?;
        if slice(data, off, len).is_none() {
            return Err(FontError::Truncated(t));
        }
        tables.push((t, Span { off, len }));
    }
    Ok(tables)
}

impl<'a> Face<'a> {
    /// Parses a TrueType or OpenType font. For a font collection (`.ttc`,
    /// `.otc`), parses the first face; [`Face::parse_index`] selects another
    /// face.
    ///
    /// # Errors
    ///
    /// Returns an error if the font is larger than a limit, if a required
    /// table is missing, or if a header table is truncated or not valid.
    pub fn parse(data: &'a [u8], limits: &FontLimits) -> Result<Self, FontError> {
        Self::parse_index(data, 0, limits)
    }

    /// Parses the face at `index` of a font collection. Index 0 is the only
    /// face of a single font.
    ///
    /// # Errors
    ///
    /// Returns [`FontError::FaceIndexOutOfRange`] for an index that the file
    /// does not have, an error for a damaged collection header, or the
    /// error of [`Face::parse`].
    pub fn parse_index(
        data: &'a [u8],
        index: usize,
        limits: &FontLimits,
    ) -> Result<Self, FontError> {
        let (dir, in_collection) = collection::directory(data, index, limits)?;
        Self::parse_at(data, dir, index, in_collection, limits)
    }

    /// Parses the face whose table directory starts at `dir`. The caller
    /// checks the size of the file.
    pub(crate) fn parse_at(
        data: &'a [u8],
        dir: usize,
        face_index: usize,
        in_collection: bool,
        limits: &FontLimits,
    ) -> Result<Self, FontError> {
        let tables = table_records(data, dir, limits)?;
        let find = |t: [u8; 4]| tables.iter().find(|(x, _)| *x == t).map(|(_, s)| *s);
        let need = |t: [u8; 4]| find(t).ok_or(FontError::MissingTable(t));
        let get = |s: Span| data.get(s.off..s.off + s.len).unwrap_or_default();

        let head = need(tag::HEAD)?;
        let head_d = get(head);
        if head_d.len() < 54 {
            return Err(FontError::Truncated(tag::HEAD));
        }
        let units_per_em = u16_at(head_d, 18).unwrap_or(0);
        if !(16..=16384).contains(&units_per_em) {
            return Err(bad(tag::HEAD, "unitsPerEm is out of range"));
        }
        let loca_long = match i16_at(head_d, 50) {
            Some(0) => false,
            Some(1) => true,
            _ => return Err(bad(tag::HEAD, "indexToLocFormat is not 0 or 1")),
        };
        let maxp = need(tag::MAXP)?;
        let num_glyphs = u16_at(get(maxp), 4).ok_or(FontError::Truncated(tag::MAXP))?;
        if num_glyphs == 0 {
            return Err(bad(tag::MAXP, "the font has no glyphs"));
        }
        if num_glyphs > limits.max_glyphs {
            return Err(FontError::TooManyGlyphs(num_glyphs));
        }
        let hhea = need(tag::HHEA)?;
        let hhea_d = get(hhea);
        if hhea_d.len() < 36 {
            return Err(FontError::Truncated(tag::HHEA));
        }
        let num_h_metrics = u16_at(hhea_d, 34).unwrap_or(0);
        if num_h_metrics == 0 || num_h_metrics > num_glyphs {
            return Err(bad(tag::HHEA, "numberOfHMetrics is out of range"));
        }
        let hmtx = need(tag::HMTX)?;
        if hmtx.len < 4 * usize::from(num_h_metrics) {
            return Err(FontError::Truncated(tag::HMTX));
        }
        let has_cff = find(tag::CFF).is_some() || find(tag::CFF2).is_some();
        let has_glyf = find(tag::GLYF).is_some() && find(tag::LOCA).is_some();
        let has_color_bitmap =
            find(tag::SBIX).is_some() || find(tag::CBDT).is_some() || find(tag::CBLC).is_some();
        let has_bitmap = has_color_bitmap || find(tag::EBDT).is_some() || find(tag::EBLC).is_some();
        let outline = if has_cff {
            OutlineFormat::Cff
        } else if has_glyf {
            OutlineFormat::TrueType
        } else if has_bitmap {
            OutlineFormat::Bitmap
        } else {
            OutlineFormat::TrueType
        };
        let (loca, glyf) = match outline {
            OutlineFormat::Cff => (find(tag::LOCA), find(tag::GLYF)),
            OutlineFormat::Bitmap => (None, None),
            OutlineFormat::TrueType => {
                let loca = need(tag::LOCA)?;
                let glyf = need(tag::GLYF)?;
                let entry = if loca_long { 4 } else { 2 };
                if loca.len < (usize::from(num_glyphs) + 1) * entry {
                    return Err(FontError::Truncated(tag::LOCA));
                }
                (Some(loca), Some(glyf))
            }
        };
        let bitmap_only = match outline {
            OutlineFormat::Bitmap => true,
            OutlineFormat::Cff => false,
            OutlineFormat::TrueType => {
                if !has_color_bitmap {
                    false
                } else if let (Some(loca_span), Some(glyf_span)) = (loca, glyf) {
                    let start_gid = if num_glyphs > 1 { 1 } else { 0 };
                    let total = usize::from(num_glyphs - start_gid).max(1);
                    let mut vector = 0usize;
                    for gid in start_gid..num_glyphs {
                        if glyf_has_vector_outline(data, loca_span, glyf_span, loca_long, gid) {
                            vector += 1;
                        }
                    }
                    vector == 0 || vector * 2 < total
                } else {
                    true
                }
            }
        };
        let cmap = find(tag::CMAP).and_then(|s| {
            let mut sub = select_cmap(get(s))?;
            sub.span.off += s.off;
            Some(sub)
        });
        Ok(Self {
            data,
            idx: FaceIndex {
                dir,
                face_index,
                in_collection,
                head,
                hhea,
                maxp,
                hmtx,
                loca,
                glyf,
                cmap,
                kern: find(tag::KERN),
                gpos: find(tag::GPOS),
                gsub: find(tag::GSUB),
                os2: find(tag::OS2),
                post: find(tag::POST),
                name: find(tag::NAME),
                cff: find(tag::CFF),
                cff2: find(tag::CFF2),
                units_per_em,
                num_glyphs,
                num_h_metrics,
                loca_long,
                outline,
                max_depth: limits.max_composite_depth,
                cid_keyed: find(tag::CFF).is_some_and(|span| cff_is_cid_keyed(get(span))),
                has_bitmap,
                bitmap_only,
            },
        })
    }

    /// Returns the bytes of the table at `span`.
    pub(crate) fn table(&self, span: Span) -> &'a [u8] {
        self.data
            .get(span.off..span.off.saturating_add(span.len))
            .unwrap_or_default()
    }

    /// Returns the bytes of an optional table, or an empty slice.
    pub(crate) fn opt_table(&self, span: Option<Span>) -> &'a [u8] {
        span.map_or(&[], |s| self.table(s))
    }

    /// Returns the index of the face in its font collection, or 0 for a
    /// single font.
    pub fn collection_index(&self) -> usize {
        self.idx.face_index
    }

    /// Returns true when the face is part of a font collection (`ttcf`).
    pub fn is_collection_face(&self) -> bool {
        self.idx.in_collection
    }

    /// Returns the weight, slope and width of the face.
    ///
    /// The values come from `OS/2` (`usWeightClass`, `usWidthClass` and the
    /// italic and oblique bits of `fsSelection`). Without a valid `OS/2`
    /// table, the bold and italic bits of `head.macStyle` give the values.
    pub fn style(&self) -> FaceStyle {
        let os2 = self.opt_table(self.idx.os2);
        let head = self.table(self.idx.head);
        let mac_style = u16_at(head, 44).unwrap_or(0);
        let weight = u16_at(os2, 4)
            .filter(|w| (1..=1000).contains(w))
            .unwrap_or(if mac_style & 0x01 != 0 { 700 } else { 400 });
        let width = u16_at(os2, 6).filter(|w| (1..=9).contains(w)).unwrap_or(5);
        let selection = u16_at(os2, 62).unwrap_or(0);
        let italic = selection & 0x0201 != 0 || mac_style & 0x02 != 0;
        FaceStyle {
            weight,
            italic,
            width,
        }
    }

    /// Returns the serif vs sans-serif classification from the `OS/2` table
    /// (`sFamilyClass` and `PANOSE` Latin Text serif style), or `None` when
    /// neither field specifies a serif or sans-serif class.
    ///
    /// Returns `Some(true)` for serif faces and `Some(false)` for sans-serif
    /// faces.
    pub fn os2_is_serif(&self) -> Option<bool> {
        let os2 = self.opt_table(self.idx.os2);
        if let Some(sfc) = u16_at(os2, 30) {
            match sfc >> 8 {
                1..=5 | 7 => return Some(true),
                8 => return Some(false),
                _ => {}
            }
        }
        if let (Some(&family_type), Some(&serif_style)) = (os2.get(32), os2.get(33))
            && family_type == 2
        {
            match serif_style {
                2..=10 => return Some(true),
                11..=15 => return Some(false),
                _ => {}
            }
        }
        None
    }

    /// Returns the face as a standalone TrueType or OpenType font.
    ///
    /// A single font comes back as its own bytes. A face of a collection
    /// comes back as a new SFNT file with a copy of each of its tables
    /// (without `DSIG`, because the signature is not valid for the copy),
    /// so a PDF can embed it or another parser can read it.
    ///
    /// # Errors
    ///
    /// Returns an error if the table directory is damaged, or if the
    /// tables together are larger than the collection file.
    pub fn standalone_sfnt(&self) -> Result<Cow<'a, [u8]>, FontError> {
        if !self.idx.in_collection {
            return Ok(Cow::Borrowed(self.data));
        }
        let limits = FontLimits {
            max_table_count: u16::MAX,
            ..FontLimits::default()
        };
        let records = table_records(self.data, self.idx.dir, &limits)?;
        let version = u32_at(self.data, self.idx.dir).ok_or(FontError::Truncated(tag::SFNT))?;
        let mut total = 0usize;
        let mut tables: Vec<([u8; 4], Vec<u8>)> = Vec::with_capacity(records.len());
        for (t, span) in records {
            if t == tag::DSIG || tables.iter().any(|(seen, _)| *seen == t) {
                continue;
            }
            // Tables can share bytes, but one face never needs more bytes
            // than the whole file has.
            total = total.saturating_add(span.len);
            if total > self.data.len() {
                return Err(bad(
                    tag::SFNT,
                    "the tables of the face are larger than the file",
                ));
            }
            tables.push((t, self.table(span).to_vec()));
        }
        crate::subset::build_sfnt_version(version, tables).map(Cow::Owned)
    }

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

    /// Returns the kind of outlines of the font.
    pub fn outline_format(&self) -> OutlineFormat {
        self.idx.outline
    }

    /// Returns `true` when the font has no usable vector outlines (`glyf`,
    /// `CFF `, or `CFF2`) and relies on bitmap tables (`sbix`, `CBDT`/`CBLC`,
    /// or `EBDT`/`EBLC`).
    pub fn is_bitmap_only(&self) -> bool {
        self.idx.bitmap_only
    }

    /// Returns `true` when the font carries embeddable vector outlines.
    pub fn has_vector_outlines(&self) -> bool {
        !self.idx.bitmap_only
    }

    /// Returns `true` when the font contains any bitmap glyph table (`sbix`,
    /// `CBDT`, `CBLC`, `EBDT`, or `EBLC`).
    pub fn has_bitmap_tables(&self) -> bool {
        self.idx.has_bitmap
    }

    /// Returns `true` when glyph `g` has a non-degenerate vector outline.
    pub fn has_glyph_outline(&self, g: GlyphId) -> bool {
        if g.0 >= self.idx.num_glyphs {
            return false;
        }
        match self.idx.outline {
            OutlineFormat::Bitmap => false,
            OutlineFormat::Cff => true,
            OutlineFormat::TrueType => {
                let (Some(loca), Some(glyf)) = (self.idx.loca, self.idx.glyf) else {
                    return false;
                };
                glyf_has_vector_outline(self.data, loca, glyf, self.idx.loca_long, g.0)
            }
        }
    }

    /// Returns `true` when the `CFF ` table is CID-keyed. The glyphs of
    /// such a font have CIDs that can differ from the glyph IDs.
    pub fn is_cid_keyed_cff(&self) -> bool {
        self.idx.cid_keyed
    }

    /// Returns the number of font units in one em.
    pub fn units_per_em(&self) -> u16 {
        self.idx.units_per_em
    }

    /// Returns the number of glyphs.
    pub fn num_glyphs(&self) -> u16 {
        self.idx.num_glyphs
    }

    /// Returns the PostScript name (`name` ID 6).
    pub fn postscript_name(&self) -> Option<String> {
        self.name_string(6)
    }

    /// Returns the family name (`name` ID 16, else ID 1).
    pub fn family_name(&self) -> Option<String> {
        self.name_string(16).or_else(|| self.name_string(1))
    }

    /// Returns the legacy family name (`name` ID 1).
    pub fn legacy_family_name(&self) -> Option<String> {
        self.name_string(1)
    }

    /// Returns the full font name (`name` ID 4).
    pub fn full_name(&self) -> Option<String> {
        self.name_string(4)
    }

    /// Returns all decodable names of `name` IDs 16, 1, 4, and 6 across
    /// Unicode and Mac Roman records (for example English and localized family
    /// names in a font collection).
    pub fn lookup_names(&self) -> Vec<(u16, String)> {
        const MAX_LOOKUP_NAMES: usize = 64;
        const MAX_LOOKUP_NAME_BYTES: usize = 64 * 1024;

        let name = self.opt_table(self.idx.name);
        let (Some(count), Some(storage)) = (u16_at(name, 2), u16_at(name, 4)) else {
            return Vec::new();
        };
        let count = usize::from(count);
        let storage = usize::from(storage);
        let mut out = Vec::new();
        let mut seen: HashSet<(u16, String)> = HashSet::new();
        let mut decoded_bytes = 0usize;
        for i in 0..count {
            if out.len() >= MAX_LOOKUP_NAMES || decoded_bytes >= MAX_LOOKUP_NAME_BYTES {
                break;
            }
            let r = 6 + 12 * i;
            let (Some(p), Some(e), Some(nid), Some(len), Some(off)) = (
                u16_at(name, r),
                u16_at(name, r + 2),
                u16_at(name, r + 6),
                u16_at(name, r + 8),
                u16_at(name, r + 10),
            ) else {
                break;
            };
            if !matches!(nid, 1 | 4 | 6 | 16) {
                continue;
            }
            let utf16 = match (p, e) {
                (3, 1 | 10) | (0, _) => true,
                (1, 0) => false,
                _ => continue,
            };
            let Some(bytes) = slice(name, storage + usize::from(off), usize::from(len)) else {
                continue;
            };
            if bytes.is_empty() {
                continue;
            }
            let remaining = MAX_LOOKUP_NAME_BYTES - decoded_bytes;
            if bytes.len() > remaining {
                continue;
            }
            let text: String = if utf16 {
                let units = bytes
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|&pair| u16::from_be_bytes(pair));
                char::decode_utf16(units)
                    .map(|r| r.unwrap_or(char::REPLACEMENT_CHARACTER))
                    .collect()
            } else {
                bytes
                    .iter()
                    .map(|&b| if b < 0x80 { char::from(b) } else { '?' })
                    .collect()
            };
            decoded_bytes = decoded_bytes.saturating_add(bytes.len().max(text.len()));
            if text.is_empty() || text.len() > remaining {
                continue;
            }
            let key = (nid, text);
            if !seen.contains(&key) {
                out.push(key.clone());
                seen.insert(key);
            }
        }
        out
    }

    /// Decodes the best record of a `name` ID.
    fn name_string(&self, id: u16) -> Option<String> {
        let name = self.opt_table(self.idx.name);
        let count = usize::from(u16_at(name, 2)?);
        let storage = usize::from(u16_at(name, 4)?);
        let mut best: Option<(u8, &[u8], bool)> = None;
        for i in 0..count {
            let r = 6 + 12 * i;
            let (Some(p), Some(e), Some(lang), Some(nid), Some(len), Some(off)) = (
                u16_at(name, r),
                u16_at(name, r + 2),
                u16_at(name, r + 4),
                u16_at(name, r + 6),
                u16_at(name, r + 8),
                u16_at(name, r + 10),
            ) else {
                break;
            };
            if nid != id {
                continue;
            }
            let (score, utf16) = match (p, e) {
                (3, 1 | 10) if lang == 0x409 => (4, true),
                (3, 1 | 10) => (3, true),
                (0, _) => (2, true),
                (1, 0) if lang == 0 => (1, false),
                _ => continue,
            };
            let Some(bytes) = slice(name, storage + usize::from(off), usize::from(len)) else {
                continue;
            };
            if best.is_none_or(|(s, _, _)| score > s) {
                best = Some((score, bytes, utf16));
            }
        }
        let (_, bytes, utf16) = best?;
        let text: String = if utf16 {
            let units = bytes
                .as_chunks::<2>()
                .0
                .iter()
                .map(|&pair| u16::from_be_bytes(pair));
            char::decode_utf16(units)
                .map(|r| r.unwrap_or(char::REPLACEMENT_CHARACTER))
                .collect()
        } else {
            bytes
                .iter()
                .map(|&b| if b < 0x80 { char::from(b) } else { '?' })
                .collect()
        };
        if text.is_empty() { None } else { Some(text) }
    }

    /// Returns `true` when the selected `cmap` subtable is format 13
    /// (many-to-one range mapping, used by placeholder fonts such as macOS
    /// `LastResort`).
    pub fn is_many_to_one_cmap(&self) -> bool {
        self.idx.cmap.is_some_and(|sub| sub.format == 13)
    }

    /// Extracts a compact [`CoverageSummary`] from the `cmap` table in
    /// `O(segments)` time without scanning individual glyphs.
    pub fn coverage_summary(&self) -> CoverageSummary {
        let mut summary = CoverageSummary::default();
        let Some(sub) = self.idx.cmap else {
            return summary;
        };
        if sub.format == 13 {
            return summary;
        }
        let data = self.table(sub.span);
        match sub.format {
            4 => {
                if let Some(seg_x2) = u16_at(data, 6).map(usize::from) {
                    let seg = seg_x2 / 2;
                    let ends = 14;
                    let starts = ends + seg_x2 + 2;
                    for i in 0..seg {
                        let (Some(start), Some(end)) =
                            (u16_at(data, starts + 2 * i), u16_at(data, ends + 2 * i))
                        else {
                            break;
                        };
                        if start == 0xFFFF && end == 0xFFFF {
                            continue;
                        }
                        summary.mark_range(u32::from(start), u32::from(end));
                    }
                }
            }
            6 => {
                if let (Some(first), Some(count)) = (
                    u16_at(data, 6).map(u32::from),
                    u16_at(data, 8).map(u32::from),
                ) && count > 0
                {
                    summary.mark_range(first, first.saturating_add(count - 1));
                }
            }
            12 => {
                if let Some(n) = u32_at(data, 12).and_then(|v| usize::try_from(v).ok()) {
                    let n = n.min(data.len().saturating_sub(16) / 12);
                    for i in 0..n {
                        let o = 16 + 12 * i;
                        let (Some(s), Some(e), Some(g)) =
                            (u32_at(data, o), u32_at(data, o + 4), u32_at(data, o + 8))
                        else {
                            break;
                        };
                        if g != 0 || e > s {
                            summary.mark_range(s, e);
                        }
                    }
                }
            }
            _ => {}
        }
        for &script in ScriptId::ALL {
            let probes = script.probe_chars();
            if probes.is_empty() {
                continue;
            }
            let min_hits = match script {
                ScriptId::Math
                | ScriptId::Symbols
                | ScriptId::Emoji
                | ScriptId::FullwidthPunct
                | ScriptId::RareHan => 1,
                _ => probes.len().min(2),
            };
            let hits = probes.iter().filter(|&&c| self.glyph(c).is_some()).count();
            if hits >= min_hits {
                summary.script_mask |= script.bit();
            }
        }
        summary
    }

    /// Returns the real measured x-height from `OS/2.sxHeight` or the `'x'`
    /// glyph bounding box, or `None` when the face provides neither.
    pub fn measured_x_height(&self) -> Option<i16> {
        let os2 = self.opt_table(self.idx.os2);
        let version = u16_at(os2, 0).unwrap_or(0);
        if version >= 2
            && let Some(xh) = i16_at(os2, 86).filter(|v| *v > 0)
        {
            return Some(xh);
        }
        self.glyph('x')
            .and_then(|g| self.bbox(g))
            .map(|r| r.y_max)
            .filter(|v| *v > 0)
    }

    /// Returns the measured ideographic glyph height (`y_max - y_min`) for CJK
    /// faces from representative ideographs/syllables, or `None` when no CJK
    /// glyph bounding box is available.
    pub fn measured_ideographic_height(&self) -> Option<i16> {
        for sample in ['\u{6C34}', '\u{4E2D}', '\u{D55C}', '\u{3042}'] {
            if let Some(g) = self.glyph(sample)
                && let Some(rect) = self.bbox(g)
            {
                let h = rect.y_max.saturating_sub(rect.y_min);
                if h > 0 {
                    return Some(h);
                }
            }
        }
        None
    }

    /// Returns the glyph that the `cmap` table maps `c` to.
    pub fn glyph(&self, c: char) -> Option<GlyphId> {
        let sub = self.idx.cmap?;
        let data = self.table(sub.span);
        let code = u32::from(c);
        let mut g = cmap_lookup(data, sub.format, code);
        if sub.symbol && g.is_none() && code <= 0xFF {
            g = cmap_lookup(data, sub.format, 0xF000 + code);
        }
        match g {
            Some(g) if g != 0 && g < self.idx.num_glyphs => Some(GlyphId(g)),
            _ => None,
        }
    }

    /// Returns the advance width of a glyph, or 0 for an unknown glyph.
    pub fn advance(&self, g: GlyphId) -> u16 {
        if g.0 >= self.idx.num_glyphs {
            return 0;
        }
        let hmtx = self.table(self.idx.hmtx);
        let i = usize::from(g.0.min(self.idx.num_h_metrics - 1));
        u16_at(hmtx, 4 * i).unwrap_or(0)
    }

    /// Returns the left side bearing of a glyph, or 0 for an unknown glyph.
    pub fn lsb(&self, g: GlyphId) -> i16 {
        if g.0 >= self.idx.num_glyphs {
            return 0;
        }
        let hmtx = self.table(self.idx.hmtx);
        let nhm = self.idx.num_h_metrics;
        let pos = if g.0 < nhm {
            4 * usize::from(g.0) + 2
        } else {
            4 * usize::from(nhm) + 2 * usize::from(g.0 - nhm)
        };
        i16_at(hmtx, pos).unwrap_or(0)
    }

    /// Returns `true` when the face contains either a `GPOS` or `kern` table.
    pub fn has_kerning(&self) -> bool {
        self.idx.gpos.is_some() || self.idx.kern.is_some()
    }

    /// Returns `(x_placement, x_advance)` in font units from OpenType `GPOS`
    /// `halt` (alternate half-widths), falling back to `palt` (proportional
    /// alternate widths), when the face defines either feature for `g`.
    pub fn punct_halfwidth_adjust(&self, g: GlyphId) -> Option<(i16, i16)> {
        let gpos = self.opt_table(self.idx.gpos);
        if gpos.is_empty() {
            return None;
        }
        let halt = otl::feature_lookups(gpos, *b"halt");
        if !halt.is_empty()
            && let Some(v) = otl::single_pos(gpos, &halt, g.0)
        {
            return Some(v);
        }
        let palt = otl::feature_lookups(gpos, *b"palt");
        if !palt.is_empty() {
            return otl::single_pos(gpos, &palt, g.0);
        }
        None
    }

    /// Returns the horizontal x-advance adjustment in font units from the
    /// OpenType `GPOS` `chws` (contextual half-width spacing) feature for pair
    /// `(a, b)`, when the face defines `chws` for that pair.
    pub fn chws_adjust(&self, a: GlyphId, b: GlyphId) -> Option<i16> {
        let gpos = self.opt_table(self.idx.gpos);
        if gpos.is_empty() {
            return None;
        }
        let lookups = otl::feature_lookups(gpos, *b"chws");
        if lookups.is_empty() {
            return None;
        }
        otl::pair_adjust(gpos, &lookups, a.0, b.0)
    }

    /// Returns the horizontal kerning between two glyphs in font units.
    ///
    /// The value comes from the `GPOS` `kern` feature (pair adjustment), or
    /// from the `kern` table when `GPOS` has no value for the pair.
    pub fn kern(&self, a: GlyphId, b: GlyphId) -> i16 {
        let gpos = self.opt_table(self.idx.gpos);
        if !gpos.is_empty() {
            let lookups = otl::feature_lookups(gpos, *b"kern");
            if let Some(v) = otl::pair_adjust(gpos, &lookups, a.0, b.0) {
                return v;
            }
        }
        self.kern_table(a, b)
    }

    /// Returns the kerning from the `kern` table (format 0 subtables).
    pub(crate) fn kern_table(&self, a: GlyphId, b: GlyphId) -> i16 {
        let kern = self.opt_table(self.idx.kern);
        if u16_at(kern, 0) != Some(0) {
            return 0;
        }
        let n = usize::from(u16_at(kern, 2).unwrap_or(0));
        let key = (u32::from(a.0) << 16) | u32::from(b.0);
        let mut pos = 4usize;
        let mut total = 0i16;
        for _ in 0..n {
            let (Some(len), Some(cov)) = (u16_at(kern, pos + 2), u16_at(kern, pos + 4)) else {
                break;
            };
            // Format 0, horizontal, not minimum values, not cross-stream.
            if cov >> 8 == 0 && cov & 0x07 == 0x01 {
                let pairs = usize::from(u16_at(kern, pos + 6).unwrap_or(0));
                let found = binary_search(kern, pos + 14, pairs, 6, |o| {
                    Some(u32_at(kern, o)?.cmp(&key))
                });
                if let Some(o) = found {
                    total = total.saturating_add(i16_at(kern, o + 4).unwrap_or(0));
                }
            }
            pos += usize::from(len).max(6);
        }
        total
    }

    /// Returns the vertical metrics of the font.
    pub fn metrics(&self) -> VMetrics {
        let hhea = self.table(self.idx.hhea);
        let os2 = self.opt_table(self.idx.os2);
        let post = self.opt_table(self.idx.post);
        let mut ascender = i16_at(hhea, 4).unwrap_or(0);
        let mut descender = i16_at(hhea, 6).unwrap_or(0);
        let mut line_gap = i16_at(hhea, 8).unwrap_or(0);
        let use_typo = u16_at(os2, 62).is_some_and(|s| s & 0x80 != 0);
        if (use_typo || (ascender == 0 && descender == 0))
            && let (Some(a), Some(d), Some(g)) = (i16_at(os2, 68), i16_at(os2, 70), i16_at(os2, 72))
        {
            ascender = a;
            descender = d;
            line_gap = g;
        }
        let version = u16_at(os2, 0).unwrap_or(0);
        let from_os2 = |pos: usize| {
            if version >= 2 {
                i16_at(os2, pos).filter(|v| *v > 0)
            } else {
                None
            }
        };
        let from_glyph = |c: char| self.glyph(c).and_then(|g| self.bbox(g)).map(|r| r.y_max);
        let upem = i32::from(self.idx.units_per_em);
        let fallback = |num: i32| i16::try_from(upem * num / 1000).unwrap_or(0);
        let cap_height = from_os2(88)
            .or_else(|| from_glyph('H'))
            .unwrap_or_else(|| fallback(700));
        let x_height = from_os2(86)
            .or_else(|| from_glyph('x'))
            .unwrap_or_else(|| fallback(500));
        let italic_angle = u32_at(post, 4).map_or(0.0, |v| {
            // 16.16 fixed point number.
            f64::from(i32::from_be_bytes(v.to_be_bytes())) / 65536.0
        });
        VMetrics {
            units_per_em: self.idx.units_per_em,
            ascender,
            descender,
            line_gap,
            cap_height,
            x_height,
            // An angle in degrees fits in f32 without visible loss.
            italic_angle: italic_angle as f32,
            is_fixed_pitch: u32_at(post, 12).is_some_and(|v| v != 0),
        }
    }

    /// Returns the `glyf` data of a glyph.
    pub(crate) fn glyph_data(&self, g: GlyphId) -> Result<GlyphData<'a>, FontError> {
        if g.0 >= self.idx.num_glyphs {
            return Err(FontError::GlyphOutOfRange(g.0));
        }
        if self.idx.outline != OutlineFormat::TrueType {
            return Err(FontError::UnsupportedOutline);
        }
        let loca = self.opt_table(self.idx.loca);
        let glyf = self.opt_table(self.idx.glyf);
        let i = usize::from(g.0);
        let (start, end) = if self.idx.loca_long {
            (
                u32_at(loca, 4 * i).and_then(|v| usize::try_from(v).ok()),
                u32_at(loca, 4 * i + 4).and_then(|v| usize::try_from(v).ok()),
            )
        } else {
            (
                u16_at(loca, 2 * i).map(|v| 2 * usize::from(v)),
                u16_at(loca, 2 * i + 2).map(|v| 2 * usize::from(v)),
            )
        };
        let (Some(start), Some(end)) = (start, end) else {
            return Err(FontError::Truncated(tag::LOCA));
        };
        if start == end {
            return Ok(GlyphData::Empty);
        }
        if start > end {
            return Err(bad(tag::LOCA, "glyph offsets are not increasing"));
        }
        let data = glyf
            .get(start..end)
            .ok_or(FontError::Truncated(tag::GLYF))?;
        let n = i16_at(data, 0).ok_or(FontError::Truncated(tag::GLYF))?;
        if data.len() < 10 {
            return Err(FontError::Truncated(tag::GLYF));
        }
        Ok(match n {
            0 => GlyphData::Empty,
            n if n > 0 => GlyphData::Simple(data),
            _ => GlyphData::Composite(data),
        })
    }

    /// Returns the bounding box of a glyph from its `glyf` header.
    ///
    /// The result is `None` for an empty glyph, an unknown glyph, a damaged
    /// glyph, or a font with CFF outlines.
    pub fn bbox(&self, g: GlyphId) -> Option<Rect> {
        let data = match self.glyph_data(g).ok()? {
            GlyphData::Empty => return None,
            GlyphData::Simple(d) | GlyphData::Composite(d) => d,
        };
        Some(Rect {
            x_min: i16_at(data, 2)?,
            y_min: i16_at(data, 4)?,
            x_max: i16_at(data, 6)?,
            y_max: i16_at(data, 8)?,
        })
    }

    /// Sends the outline of a glyph to `sink`.
    ///
    /// # Errors
    ///
    /// Returns an error for an unknown glyph, a font with CFF outlines, a
    /// damaged glyph, or composite glyphs that are nested too deeply.
    pub fn outline(&self, g: GlyphId, sink: &mut impl PathSink) -> Result<(), FontError> {
        let mut budget = Budget {
            components: 0,
            points: 0,
        };
        self.outline_rec(g, &IDENTITY, 0, &mut budget, sink)
    }

    fn outline_rec(
        &self,
        g: GlyphId,
        t: &[f32; 6],
        depth: u8,
        budget: &mut Budget,
        sink: &mut impl PathSink,
    ) -> Result<(), FontError> {
        match self.glyph_data(g)? {
            GlyphData::Empty => Ok(()),
            GlyphData::Simple(data) => {
                let simple = parse_simple(data)?;
                budget.points += simple.points.len();
                if budget.points > MAX_POINTS {
                    return Err(FontError::TooManyComponents);
                }
                let mut start = 0usize;
                let mut contour = Vec::new();
                for &end in &simple.end_pts {
                    let end = usize::from(end) + 1;
                    contour.clear();
                    for &(x, y, on) in simple.points.get(start..end).unwrap_or_default() {
                        // Glyph coordinates are small, so f32 holds them exactly.
                        let (px, py) = apply(t, x as f32, y as f32);
                        contour.push((px, py, on));
                    }
                    emit_contour(&contour, sink);
                    start = end;
                }
                Ok(())
            }
            GlyphData::Composite(data) => {
                if depth >= self.idx.max_depth {
                    return Err(FontError::CompositeTooDeep);
                }
                let composite = parse_composite(data)?;
                for c in &composite.components {
                    budget.components += 1;
                    if budget.components > MAX_COMPONENTS {
                        return Err(FontError::TooManyComponents);
                    }
                    let child = compose(t, &c.transform);
                    self.outline_rec(GlyphId(c.glyph), &child, depth + 1, budget, sink)?;
                }
                Ok(())
            }
        }
    }

    /// Applies the first single substitution (`GSUB` lookup type 1) of
    /// `feature` that covers `g`.
    pub fn gsub_single(&self, feature: [u8; 4], g: GlyphId) -> Option<GlyphId> {
        let gsub = self.opt_table(self.idx.gsub);
        if gsub.is_empty() {
            return None;
        }
        let lookups = otl::feature_lookups(gsub, feature);
        otl::single_subst(gsub, &lookups, g.0).map(GlyphId)
    }

    /// Applies the first ligature substitution (`GSUB` lookup type 4) of
    /// `feature` that matches the start of `glyphs`.
    ///
    /// The result is the ligature glyph and the number of input glyphs that
    /// it replaces.
    pub fn gsub_ligature(&self, feature: [u8; 4], glyphs: &[GlyphId]) -> Option<(GlyphId, usize)> {
        let gsub = self.opt_table(self.idx.gsub);
        if gsub.is_empty() {
            return None;
        }
        let lookups = otl::feature_lookups(gsub, feature);
        let ids: Vec<u16> = glyphs.iter().map(|g| g.0).collect();
        otl::ligature_subst(gsub, &lookups, &ids).map(|(g, n)| (GlyphId(g), n))
    }

    /// Returns true when the font has a `GSUB` table.
    pub fn has_gsub(&self) -> bool {
        self.idx.gsub.is_some()
    }
}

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
pub(crate) struct TopDict {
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
pub(crate) fn cff_top_dict(cff: &[u8]) -> Option<TopDict> {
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

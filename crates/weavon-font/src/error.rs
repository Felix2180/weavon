//! Errors and resource limits for font parsing.

use std::fmt;

/// Resource limits for untrusted font data.
///
/// The parser rejects a font that goes above a limit. The defaults accept all
/// normal fonts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FontLimits {
    /// The maximum size of a single font file in bytes.
    pub max_font_bytes: usize,
    /// The maximum size of a font collection file (`.ttc`, `.otc`) in bytes.
    /// A collection holds several faces, so it can be larger than one font.
    pub max_collection_bytes: usize,
    /// The maximum number of faces in a font collection (`numFonts`).
    pub max_collection_faces: u32,
    /// The maximum number of glyphs (`maxp.numGlyphs`).
    pub max_glyphs: u16,
    /// The maximum nesting depth of composite glyphs.
    pub max_composite_depth: u8,
    /// The maximum number of tables in the table directory.
    pub max_table_count: u16,
}

impl Default for FontLimits {
    fn default() -> Self {
        Self {
            max_font_bytes: 32 * 1024 * 1024,
            max_collection_bytes: 256 * 1024 * 1024,
            max_collection_faces: 1024,
            max_glyphs: u16::MAX,
            max_composite_depth: 16,
            max_table_count: 256,
        }
    }
}

/// A font parsing or subsetting error.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FontError {
    /// The font file is larger than [`FontLimits::max_font_bytes`], or the
    /// collection file is larger than [`FontLimits::max_collection_bytes`].
    TooLarge {
        /// The size of the font file.
        len: usize,
        /// The limit.
        max: usize,
    },
    /// The first four bytes are not a known SFNT version.
    BadMagic(u32),
    /// The header of a font collection (`ttcf`) is not valid.
    BadCollection(&'static str),
    /// A font collection has more faces than
    /// [`FontLimits::max_collection_faces`].
    TooManyFaces(u32),
    /// The requested face index is not smaller than the number of faces.
    FaceIndexOutOfRange {
        /// The requested index.
        index: usize,
        /// The number of faces in the file.
        count: usize,
    },
    /// The table directory has more tables than [`FontLimits::max_table_count`].
    TooManyTables(u16),
    /// The font has more glyphs than [`FontLimits::max_glyphs`].
    TooManyGlyphs(u16),
    /// A required table is missing.
    MissingTable([u8; 4]),
    /// A table or a structure in a table ends before its declared end.
    Truncated([u8; 4]),
    /// A table has a value that is not valid.
    BadTable {
        /// The tag of the table.
        tag: [u8; 4],
        /// What is wrong.
        reason: &'static str,
    },
    /// A glyph ID is not smaller than the number of glyphs.
    GlyphOutOfRange(u16),
    /// Composite glyphs are nested deeper than
    /// [`FontLimits::max_composite_depth`], or they make a cycle.
    CompositeTooDeep,
    /// A composite glyph has too many components in total.
    TooManyComponents,
    /// The operation needs TrueType (`glyf`) outlines, but the font has CFF
    /// outlines.
    UnsupportedOutline,
    /// A table that the subsetter writes is too large for its offset fields.
    Overflow([u8; 4]),
}

/// Writes a table tag as text.
fn tag_text(tag: &[u8; 4]) -> String {
    tag.iter()
        .map(|&b| {
            if b.is_ascii_graphic() || b == b' ' {
                char::from(b)
            } else {
                '?'
            }
        })
        .collect()
}

impl fmt::Display for FontError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooLarge { len, max } => {
                write!(
                    f,
                    "font has {len} bytes, which is more than the limit {max}"
                )
            }
            Self::BadMagic(v) => write!(f, "unknown SFNT version 0x{v:08X}"),
            Self::BadCollection(reason) => write!(f, "font collection is not valid: {reason}"),
            Self::TooManyFaces(n) => write!(f, "font collection has {n} faces, which is too many"),
            Self::FaceIndexOutOfRange { index, count } => write!(
                f,
                "face index {index} is out of range: the file has {count} faces"
            ),
            Self::TooManyTables(n) => write!(f, "font has {n} tables, which is too many"),
            Self::TooManyGlyphs(n) => write!(f, "font has {n} glyphs, which is too many"),
            Self::MissingTable(t) => write!(f, "required table '{}' is missing", tag_text(t)),
            Self::Truncated(t) => write!(f, "table '{}' is truncated", tag_text(t)),
            Self::BadTable { tag, reason } => {
                write!(f, "table '{}' is not valid: {reason}", tag_text(tag))
            }
            Self::GlyphOutOfRange(g) => write!(f, "glyph {g} is out of range"),
            Self::CompositeTooDeep => {
                f.write_str("composite glyphs are nested too deeply or make a cycle")
            }
            Self::TooManyComponents => f.write_str("composite glyph has too many components"),
            Self::UnsupportedOutline => f.write_str("the font does not have TrueType outlines"),
            Self::Overflow(t) => write!(f, "table '{}' is too large", tag_text(t)),
        }
    }
}

impl std::error::Error for FontError {}

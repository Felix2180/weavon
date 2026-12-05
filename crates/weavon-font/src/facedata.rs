//! An owned font with its parsed index.

use std::fmt;
use std::sync::Arc;

use crate::error::{FontError, FontLimits};
use crate::face::{Face, FaceIndex, OutlineFormat};

/// A parsed font that owns its bytes.
///
/// The value keeps the table index next to the bytes, so [`FaceData::face`]
/// gives a [`Face`] without parsing again. A [`crate::FontStack`] holds
/// `Arc<FaceData>` values.
pub struct FaceData {
    bytes: Arc<Vec<u8>>,
    idx: FaceIndex,
    family_name: Option<String>,
    postscript_name: Option<String>,
}

impl fmt::Debug for FaceData {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FaceData")
            .field("len", &self.bytes.len())
            .field("family_name", &self.family_name)
            .field("postscript_name", &self.postscript_name)
            .finish()
    }
}

impl FaceData {
    /// Parses a font from owned bytes.
    ///
    /// # Errors
    ///
    /// Returns the error of [`Face::parse`].
    pub fn new(bytes: Vec<u8>, limits: &FontLimits) -> Result<Self, FontError> {
        Self::from_arc(Arc::new(bytes), limits)
    }

    /// Parses a font from shared bytes.
    ///
    /// # Errors
    ///
    /// Returns the error of [`Face::parse`].
    pub fn from_arc(bytes: Arc<Vec<u8>>, limits: &FontLimits) -> Result<Self, FontError> {
        Self::from_arc_index(bytes, 0, limits)
    }

    /// Parses the face at `index` of a font collection from owned bytes.
    ///
    /// # Errors
    ///
    /// Returns the error of [`Face::parse_index`].
    pub fn new_index(bytes: Vec<u8>, index: usize, limits: &FontLimits) -> Result<Self, FontError> {
        Self::from_arc_index(Arc::new(bytes), index, limits)
    }

    /// Parses the face at `index` of a font collection from shared bytes.
    /// Several faces of one collection can share the same bytes.
    ///
    /// # Errors
    ///
    /// Returns the error of [`Face::parse_index`].
    pub fn from_arc_index(
        bytes: Arc<Vec<u8>>,
        index: usize,
        limits: &FontLimits,
    ) -> Result<Self, FontError> {
        let face = Face::parse_index(bytes.as_slice(), index, limits)?;
        let idx = face.idx;
        let family_name = face.family_name();
        let postscript_name = face.postscript_name();
        Ok(Self {
            bytes,
            idx,
            family_name,
            postscript_name,
        })
    }

    /// Returns the parsed font.
    pub fn face(&self) -> Face<'_> {
        Face {
            data: self.bytes.as_slice(),
            idx: self.idx,
        }
    }

    /// Returns the bytes of the font file. For a face of a collection, these
    /// are the bytes of the whole collection; [`Face::standalone_sfnt`]
    /// gives the face alone.
    pub fn bytes(&self) -> &[u8] {
        self.bytes.as_slice()
    }

    /// Returns the shared bytes of the font file.
    pub fn shared_bytes(&self) -> &Arc<Vec<u8>> {
        &self.bytes
    }

    /// Returns the family name.
    pub fn family_name(&self) -> Option<&str> {
        self.family_name.as_deref()
    }

    /// Returns the PostScript name.
    pub fn postscript_name(&self) -> Option<&str> {
        self.postscript_name.as_deref()
    }

    /// Returns true when the font has CFF outlines.
    pub fn is_cff(&self) -> bool {
        self.idx.outline == OutlineFormat::Cff
    }

    /// Returns true when the font has CID-keyed CFF outlines.
    pub fn is_cid_keyed_cff(&self) -> bool {
        self.idx.cid_keyed
    }
}

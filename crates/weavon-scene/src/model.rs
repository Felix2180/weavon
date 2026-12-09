use std::collections::BTreeSet;
use std::fmt;
use std::mem::{Discriminant, discriminant};
use std::num::{NonZeroU16, NonZeroU32};

use weavon_ast::{Block, Text};
use weavon_core::{BlockHash, hash_block};

/// A length. The unit is half an English Metric Unit (EMU), so one inch is
/// 1,828,800 units. An EMU, a twip, a point and an eighth of a point (the
/// unit of a Word border width) are each a whole number of units. The
/// constructors saturate at the limits of `i64`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct Length(i64);

impl Length {
    /// No length.
    pub const ZERO: Self = Self(0);

    /// A length of `n` EMU. One inch is 914,400 EMU.
    pub const fn emu(n: i64) -> Self {
        Self(n.saturating_mul(2))
    }

    /// A length of `n` twips. One point is 20 twips.
    pub const fn twips(n: i64) -> Self {
        Self(n.saturating_mul(1_270))
    }

    /// A length of `n` eighths of a point.
    pub const fn eighth_points(n: i64) -> Self {
        Self(n.saturating_mul(3_175))
    }

    /// A length of `n` points. One inch is 72 points.
    pub const fn points(n: i64) -> Self {
        Self(n.saturating_mul(25_400))
    }

    /// The length in half EMU.
    pub const fn half_emu(self) -> i64 {
        self.0
    }
}

/// The identifier of a source node. The reader gives each node of one
/// [`SceneDoc`] a different value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct NodeId(pub u64);

/// The identifier of a [`Comment`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CommentId(pub u32);

/// The link from a body node to the top-level tree block that the reader made
/// from it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct BlockRef {
    /// The index of the tree block in the tree that the reader returned, and
    /// so in [`SceneDoc::blocks`].
    pub ordinal: u32,
}

/// A top-level tree block as [`crate::link`] sees it: its hash and its kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TreeBlock {
    hash: BlockHash,
    kind: Discriminant<Block>,
}

impl TreeBlock {
    /// Reads the hash and the kind of `block`. The kind is the block variant.
    /// For a `Div` that holds exactly one block, the kind is the kind of that
    /// block, so a filter that wraps a paragraph in a `Div` keeps its kind.
    pub fn of(block: &Block) -> Self {
        let mut inner = block;
        while let Block::Div(div) = inner
            && let [only] = div.1.as_slice()
        {
            inner = only;
        }
        Self {
            hash: hash_block(block),
            kind: discriminant(inner),
        }
    }

    /// The [`weavon_core::hash_block`] value of the block.
    pub fn hash(&self) -> BlockHash {
        self.hash
    }

    /// True when the two blocks have the same kind.
    pub fn same_kind(&self, other: &Self) -> bool {
        self.kind == other.kind
    }
}

/// The source format of a [`SceneDoc`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Family {
    /// Word OpenXML. A section is a Word section.
    Docx,
    /// PowerPoint OpenXML. A section is one slide.
    Pptx,
    /// Excel OpenXML. A section is one sheet.
    Xlsx,
}

/// The layout model of one source document.
///
/// [`SceneDoc::new`] is the only constructor, so each value holds the link
/// invariants that [`crate::link`] relies on.
#[derive(Debug, Clone, PartialEq)]
pub struct SceneDoc {
    family: Family,
    blocks: Vec<TreeBlock>,
    sections: Vec<Section>,
    styles: Vec<NamedStyle>,
    comments: Vec<Comment>,
    fonts: Vec<Text>,
}

/// The parts of a [`SceneDoc`], given to [`SceneDoc::new`].
#[derive(Debug, Clone, PartialEq)]
pub struct SceneParts {
    /// The source format.
    pub family: Family,
    /// Each top-level block of the tree that the reader returned. The list
    /// also holds each block that no body node links to.
    pub blocks: Vec<TreeBlock>,
    /// The sections in source order.
    pub sections: Vec<Section>,
    /// The named paragraph styles of the source.
    pub styles: Vec<NamedStyle>,
    /// The comments that runs refer to.
    pub comments: Vec<Comment>,
    /// The font family names that the source uses.
    pub fonts: Vec<Text>,
}

/// A rule of [`SceneDoc`] that the parts break.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SceneError {
    /// Two nodes have this identifier.
    DuplicateNode(NodeId),
    /// The ordinal of this body node is lower than the ordinal of an earlier
    /// body node.
    OrdinalOrder(NodeId),
    /// The ordinal of this body node is not an index of the block list.
    OrdinalRange(NodeId),
    /// The `frame` of this node is not an earlier text box of the same story.
    /// A story is the header, the footer or the body nodes of one section.
    Frame(NodeId),
}

impl fmt::Display for SceneError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::DuplicateNode(id) => write!(f, "two scene nodes have the id {}", id.0),
            Self::OrdinalOrder(id) => {
                write!(
                    f,
                    "scene node {} has a lower block ordinal than an earlier node",
                    id.0
                )
            }
            Self::OrdinalRange(id) => {
                write!(
                    f,
                    "scene node {} has a block ordinal outside the block list",
                    id.0
                )
            }
            Self::Frame(id) => {
                write!(
                    f,
                    "scene node {} names a frame that is not an earlier text box of its story",
                    id.0
                )
            }
        }
    }
}

impl std::error::Error for SceneError {}

impl SceneDoc {
    /// Checks the parts and makes the document.
    ///
    /// # Errors
    ///
    /// Returns a [`SceneError`] when the parts break one of its rules. When
    /// the parts break more than one rule, the error names one of them.
    pub fn new(parts: SceneParts) -> Result<Self, SceneError> {
        let mut ids = BTreeSet::new();
        let mut last = BlockRef { ordinal: 0 };
        for section in &parts.sections {
            check_story(section.header.iter(), &mut ids)?;
            check_story(section.footer.iter(), &mut ids)?;
            check_story(section.nodes.iter().map(|body| &body.node), &mut ids)?;
            for body in &section.nodes {
                let Some(block) = body.block else { continue };
                if block < last {
                    return Err(SceneError::OrdinalOrder(body.node.id));
                }
                if block.ordinal as usize >= parts.blocks.len() {
                    return Err(SceneError::OrdinalRange(body.node.id));
                }
                last = block;
            }
        }
        Ok(Self {
            family: parts.family,
            blocks: parts.blocks,
            sections: parts.sections,
            styles: parts.styles,
            comments: parts.comments,
            fonts: parts.fonts,
        })
    }

    /// The source format.
    pub fn family(&self) -> Family {
        self.family
    }

    /// Each top-level block of the tree that the reader returned.
    pub fn blocks(&self) -> &[TreeBlock] {
        &self.blocks
    }

    /// The sections in source order.
    pub fn sections(&self) -> &[Section] {
        &self.sections
    }

    /// The named paragraph styles of the source.
    pub fn styles(&self) -> &[NamedStyle] {
        &self.styles
    }

    /// The comments that runs refer to.
    pub fn comments(&self) -> &[Comment] {
        &self.comments
    }

    /// The font family names that the source uses.
    pub fn fonts(&self) -> &[Text] {
        &self.fonts
    }
}

fn check_story<'a>(
    nodes: impl Iterator<Item = &'a SceneNode>,
    ids: &mut BTreeSet<NodeId>,
) -> Result<(), SceneError> {
    let mut frames = BTreeSet::new();
    for node in nodes {
        if !ids.insert(node.id) {
            return Err(SceneError::DuplicateNode(node.id));
        }
        if node.frame.is_some_and(|frame| !frames.contains(&frame)) {
            return Err(SceneError::Frame(node.id));
        }
        if matches!(node.kind, NodeKind::TextBox(_)) {
            frames.insert(node.id);
        }
    }
    Ok(())
}

/// One Word section, one slide or one sheet.
#[derive(Debug, Clone, PartialEq)]
pub struct Section {
    /// The page size, margins and columns.
    pub page: PageSetup,
    /// The nodes of the page header. They are not in the tree.
    pub header: Vec<SceneNode>,
    /// The nodes of the page footer. They are not in the tree.
    pub footer: Vec<SceneNode>,
    /// The body nodes in source order.
    pub nodes: Vec<BodyNode>,
}

/// A body node and its link to the tree.
#[derive(Debug, Clone, PartialEq)]
pub struct BodyNode {
    /// The tree block that the reader made from the node. `None` marks a node
    /// that is not in the tree. The DOCX reader of
    /// <!-- fact:pandoc_version -->Pandoc 3.14<!-- /fact --> makes no block for
    /// an empty spacer paragraph. It makes no block for a paragraph with only
    /// deleted text under the default `--track-changes=accept`, but it makes a
    /// `Para` under `all` and `reject`. A picture anchor on an empty paragraph
    /// is in the tree as a `Para` that holds the `Image`. A shape anchor on an
    /// empty paragraph makes no block, but a shape with a `v:rect` fallback
    /// makes a `HorizontalRule`.
    pub block: Option<BlockRef>,
    /// The node.
    pub node: SceneNode,
}

/// One layout item of the source.
#[derive(Debug, Clone, PartialEq)]
pub struct SceneNode {
    /// The identifier.
    pub id: NodeId,
    /// The text box that holds the node, or `None` for the page flow.
    pub frame: Option<NodeId>,
    /// The content and its format.
    pub kind: NodeKind,
}

/// The content of a [`SceneNode`].
#[derive(Debug, Clone, PartialEq)]
pub enum NodeKind {
    /// A paragraph.
    Para(ParaStyle, Vec<Run>),
    /// A table grid. The cell text is in the tree.
    Table(TableFormat),
    /// A floating picture or shape.
    Float(Anchor),
    /// A positioned frame. Nodes with this node as `frame` flow in it.
    TextBox(Anchor),
}

/// The page setup of a section.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PageSetup {
    /// The page size.
    pub size: Extent,
    /// The page margins.
    pub margins: Margins,
    /// The text columns.
    pub columns: Columns,
}

/// The orientation of a page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Orientation {
    /// The page is higher than it is wide, or square.
    Portrait,
    /// The page is wider than it is high.
    Landscape,
}

impl PageSetup {
    /// The orientation that the page size gives.
    pub fn orientation(&self) -> Orientation {
        if self.size.width > self.size.height {
            Orientation::Landscape
        } else {
            Orientation::Portrait
        }
    }
}

/// A width and a height.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Extent {
    /// The width.
    pub width: Length,
    /// The height.
    pub height: Length,
}

/// The margins of a page.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Margins {
    /// From the top edge to the body.
    pub top: Length,
    /// From the right edge to the body.
    pub right: Length,
    /// From the bottom edge to the body.
    pub bottom: Length,
    /// From the left edge to the body.
    pub left: Length,
    /// From the top edge to the header.
    pub header: Length,
    /// From the bottom edge to the footer.
    pub footer: Length,
}

/// The text columns of a section.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Columns {
    /// The number of columns.
    pub count: NonZeroU16,
    /// The space between two columns.
    pub gap: Length,
}

/// A paragraph style with a name.
#[derive(Debug, Clone, PartialEq)]
pub struct NamedStyle {
    /// The style name of the source.
    pub name: Text,
    /// The format.
    pub style: ParaStyle,
}

/// The format of one paragraph.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ParaStyle {
    /// The space before and after, and the line height.
    pub spacing: Spacing,
    /// The indents.
    pub indents: Indents,
    /// The alignment.
    pub align: Align,
    /// The tab stops.
    pub tabs: Vec<TabStop>,
    /// Keep the paragraph on the page of the next paragraph.
    pub keep_next: bool,
    /// The borders.
    pub borders: Borders,
    /// The background colour.
    pub shading: Option<Color>,
    /// The list label that the source shows before the text.
    pub list_label: Option<ListLabel>,
}

/// The vertical space of a paragraph.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Spacing {
    /// The space before the paragraph.
    pub before: Length,
    /// The space after the paragraph.
    pub after: Length,
    /// The line height.
    pub line: LineHeight,
}

/// The line height of a paragraph.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineHeight {
    /// A multiple of the font line height, in thousandths.
    Multiple(u32),
    /// At least this height.
    AtLeast(Length),
    /// This height.
    Exact(Length),
}

impl Default for LineHeight {
    fn default() -> Self {
        Self::Multiple(1000)
    }
}

/// The indents of a paragraph.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Indents {
    /// The indent at the start side.
    pub start: Length,
    /// The indent at the end side.
    pub end: Length,
    /// The first line indent. A negative value is a hanging indent.
    pub first_line: Length,
}

/// The alignment of a paragraph.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Align {
    /// At the start side.
    #[default]
    Start,
    /// At the end side.
    End,
    /// In the centre.
    Center,
    /// At both sides.
    Justify,
}

/// A tab stop.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TabStop {
    /// The position from the start indent.
    pub pos: Length,
    /// The alignment of the text at the stop.
    pub align: TabAlign,
    /// The characters that fill the space before the stop.
    pub leader: TabLeader,
}

/// The alignment of the text at a tab stop.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TabAlign {
    /// The text starts at the stop.
    Start,
    /// The text is centred on the stop.
    Center,
    /// The text ends at the stop.
    End,
    /// The decimal separator is at the stop.
    Decimal,
}

/// The fill before a tab stop.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TabLeader {
    /// Empty space.
    None,
    /// Dots.
    Dot,
    /// Hyphens.
    Hyphen,
    /// A line.
    Underscore,
}

/// The borders of a paragraph.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Borders {
    /// The top border.
    pub top: Option<Border>,
    /// The bottom border.
    pub bottom: Option<Border>,
    /// The start side border.
    pub start: Option<Border>,
    /// The end side border.
    pub end: Option<Border>,
}

/// One border line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Border {
    /// The line style.
    pub style: BorderStyle,
    /// The line width.
    pub width: Length,
    /// The line colour.
    pub color: Color,
}

/// The style of a border line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BorderStyle {
    /// One solid line.
    Single,
    /// Two solid lines.
    Double,
    /// Dots.
    Dotted,
    /// Dashes.
    Dashed,
}

/// An sRGB colour.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Color {
    /// Red.
    pub r: u8,
    /// Green.
    pub g: u8,
    /// Blue.
    pub b: u8,
}

/// The list label of a paragraph.
#[derive(Debug, Clone, PartialEq)]
pub struct ListLabel {
    /// The label text that the source shows, for example `2.` or `•`.
    pub text: Text,
    /// The list level. Level 0 is the outer level.
    pub level: u8,
}

/// A run of text with one format.
#[derive(Debug, Clone, PartialEq)]
pub struct Run {
    /// The text. For a field, the result text that the source stores.
    pub text: Text,
    /// The font family, or `None` for the paragraph font.
    pub font: Option<Text>,
    /// The font size, or `None` for the paragraph size.
    pub size: Option<Length>,
    /// The text colour, or `None` for the paragraph colour.
    pub color: Option<Color>,
    /// The character format.
    pub flags: RunFlags,
    /// The tracked change that holds the run.
    pub revision: Option<Revision>,
    /// The field that makes the run text.
    pub field: Option<Field>,
    /// The comments on the run.
    pub comment_ids: Vec<CommentId>,
}

/// The character format of a run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct RunFlags {
    /// Bold.
    pub bold: bool,
    /// Italic.
    pub italic: bool,
    /// Underline.
    pub underline: bool,
    /// A line through the text.
    pub strike: bool,
    /// Small capitals.
    pub small_caps: bool,
    /// The vertical position.
    pub baseline: Baseline,
}

/// The vertical position of a run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Baseline {
    /// On the line.
    #[default]
    Normal,
    /// Superscript.
    Super,
    /// Subscript.
    Sub,
}

/// A tracked change.
#[derive(Debug, Clone, PartialEq)]
pub struct Revision {
    /// What the change did.
    pub kind: RevisionKind,
    /// The author.
    pub author: Text,
    /// The date as the source gives it.
    pub date: Option<Text>,
}

/// The kind of a tracked change.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RevisionKind {
    /// The text was added.
    Insert,
    /// The text was removed.
    Delete,
}

/// A field that computes its text at layout time.
#[derive(Debug, Clone, PartialEq)]
pub enum Field {
    /// The number of the current page.
    PageNumber,
    /// The number of pages.
    PageCount,
    /// A different field, with its instruction text.
    Other(Text),
}

/// A comment.
#[derive(Debug, Clone, PartialEq)]
pub struct Comment {
    /// The identifier that runs refer to.
    pub id: CommentId,
    /// The author.
    pub author: Text,
    /// The comment text.
    pub text: Text,
}

/// The grid format of a table.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct TableFormat {
    /// The width of each column.
    pub columns: Vec<Length>,
    /// The height of each row, or `None` for the content height.
    pub rows: Vec<Option<Length>>,
    /// The merged cell ranges.
    pub merges: Vec<Merge>,
}

/// A range of merged cells.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Merge {
    /// The index of the top row.
    pub row: u32,
    /// The index of the left column.
    pub col: u32,
    /// The number of rows.
    pub rows: NonZeroU32,
    /// The number of columns.
    pub cols: NonZeroU32,
}

/// The position, wrap, layer and size of a float or a text box.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Anchor {
    /// The horizontal position.
    pub x: Offset,
    /// The vertical position.
    pub y: Offset,
    /// How the page text flows around the item.
    pub wrap: Wrap,
    /// The stack order. A higher value is in front.
    pub z: i32,
    /// The size.
    pub extent: Extent,
}

/// A position relative to a reference.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Offset {
    /// The reference.
    pub from: Origin,
    /// The distance from the reference.
    pub by: Length,
}

/// The reference of an [`Offset`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Origin {
    /// The page edge.
    Page,
    /// The margin edge.
    Margin,
    /// The column edge.
    Column,
    /// The anchor paragraph.
    Paragraph,
}

/// How the page text flows around a float.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wrap {
    /// Around the bounding box.
    Square,
    /// Around the outline.
    Tight,
    /// Above and below, not at the sides.
    TopAndBottom,
    /// No wrap. The item is behind the text.
    Behind,
    /// No wrap. The item is in front of the text.
    InFront,
}

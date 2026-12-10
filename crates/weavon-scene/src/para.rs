//! Paragraphs, runs and their formats.

use weavon_ast::Text;

use crate::ids::{
    CommentId, DrawingId, FontId, NoteId, ParaFormatId, RevisionId, RunFormatId, StyleId,
};
use crate::style::ListMark;
use crate::units::{
    Color, ColorRef, Indent, Length, LineSpacing, OutlineLevel, PositiveLength, SignedLength, Space,
};

/// A paragraph of a story.
#[non_exhaustive]
#[derive(Debug, Clone, PartialEq)]
pub struct Paragraph {
    /// The paragraph style (`w:pStyle`).
    pub style: Option<StyleId>,
    /// The resolved paragraph format.
    pub format: ParaFormatId,
    /// The format of the paragraph mark.
    pub mark: RunFormatId,
    /// The list label, when the paragraph is in a list.
    pub list: Option<ListMark>,
    /// The runs.
    pub runs: Vec<Run>,
    /// The tracked change of the paragraph mark.
    pub revision: Option<RevisionId>,
}

impl Paragraph {
    /// A paragraph with no style, no list and no runs.
    pub fn new(format: ParaFormatId, mark: RunFormatId) -> Self {
        Self {
            style: None,
            format,
            mark,
            list: None,
            runs: Vec::new(),
            revision: None,
        }
    }
}

/// A resolved paragraph format. No value is inherited.
#[non_exhaustive]
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default)]
pub struct ParaFormat {
    /// The space before the paragraph.
    pub space_before: Space,
    /// The space after the paragraph.
    pub space_after: Space,
    /// The line spacing.
    pub line: LineSpacing,
    /// No space between paragraphs of the same style (`w:contextualSpacing`).
    pub contextual_spacing: bool,
    /// The indent at the start of the line.
    pub start: Indent,
    /// The indent at the end of the line.
    pub end: Indent,
    /// The indent of the first line, negative for a hanging indent.
    pub first_line: Indent,
    /// The alignment.
    pub align: Align,
    /// The direction of the text.
    pub direction: Direction,
    /// The tab stops.
    pub tabs: TabStops,
    /// Keep with the next paragraph (`w:keepNext`).
    pub keep_next: bool,
    /// Keep the lines on one page (`w:keepLines`).
    pub keep_lines: bool,
    /// Start on a new page (`w:pageBreakBefore`).
    pub page_break_before: bool,
    /// Prevent a single line at the top or bottom of a page.
    pub widow_control: bool,
    /// The borders.
    pub borders: ParaBorders,
    /// The shading.
    pub shading: Option<Shading>,
    /// The outline level.
    pub outline_level: Option<OutlineLevel>,
}

/// The alignment of a paragraph (`w:jc`).
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Align {
    /// At the start of the line.
    #[default]
    Start,
    /// In the centre.
    Center,
    /// At the end of the line.
    End,
    /// Justified.
    Both,
    /// Justified with spaces between characters too.
    Distribute,
}

/// The direction of a paragraph.
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Direction {
    /// Left to right.
    #[default]
    Ltr,
    /// Right to left (`w:bidi`).
    Rtl,
}

/// The tab stops of a paragraph, sorted by position with one stop at each
/// position.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default)]
pub struct TabStops(Vec<TabStop>);

impl TabStops {
    /// Sorts the stops by position. Of two stops at one position, the last
    /// one stays, as in Word.
    pub fn from_source(mut stops: Vec<TabStop>) -> Self {
        stops.reverse();
        stops.sort_by_key(|stop| stop.pos);
        stops.dedup_by_key(|stop| stop.pos);
        Self(stops)
    }

    /// The stops.
    pub fn get(&self) -> &[TabStop] {
        &self.0
    }
}

/// A tab stop. `pos` is measured from the text margin (ECMA-376 17.3.1.37).
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct TabStop {
    /// The position.
    pub pos: SignedLength,
    /// The alignment of the text at the stop.
    pub align: TabAlign,
    /// The characters that fill the space before the stop.
    pub leader: TabLeader,
}

impl TabStop {
    /// A stop with no leader.
    pub fn new(pos: SignedLength, align: TabAlign) -> Self {
        Self {
            pos,
            align,
            leader: TabLeader::None,
        }
    }
}

/// The alignment of a tab stop.
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum TabAlign {
    /// The text starts at the stop.
    #[default]
    Start,
    /// The text is centred on the stop.
    Center,
    /// The text ends at the stop.
    End,
    /// The decimal point is at the stop.
    Decimal,
    /// A vertical bar at the stop.
    Bar,
    /// A stop that removes an inherited stop.
    Clear,
}

/// The leader of a tab.
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum TabLeader {
    /// No leader.
    #[default]
    None,
    /// Dots.
    Dot,
    /// Hyphens.
    Hyphen,
    /// An underline.
    Underscore,
    /// A heavy line.
    Heavy,
    /// Middle dots.
    MiddleDot,
}

/// The borders of a paragraph.
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct ParaBorders {
    /// The top border.
    pub top: Option<Border>,
    /// The bottom border.
    pub bottom: Option<Border>,
    /// The border at the start of the line.
    pub start: Option<Border>,
    /// The border at the end of the line.
    pub end: Option<Border>,
    /// The border between two paragraphs with the same borders.
    pub between: Option<Border>,
}

/// A border line.
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Border {
    /// The line style.
    pub style: BorderStyle,
    /// The line width.
    pub width: Length,
    /// The space between the line and the text.
    pub space: Length,
    /// The colour.
    pub color: ColorRef,
}

/// The style of a border line.
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum BorderStyle {
    /// One line.
    #[default]
    Single,
    /// Two lines.
    Double,
    /// Dots.
    Dotted,
    /// Dashes.
    Dashed,
    /// One thick line.
    Thick,
    /// Three lines.
    Triple,
    /// A wave.
    Wave,
    /// Dots and dashes.
    DotDash,
    /// An inset line.
    Inset,
    /// An outset line.
    Outset,
}

impl BorderStyle {
    /// The nearest basic style. A renderer that draws only the basic styles
    /// matches this projection in full.
    pub fn basic(self) -> BasicBorder {
        match self {
            Self::Double | Self::Triple => BasicBorder::Double,
            Self::Dotted => BasicBorder::Dotted,
            Self::Dashed | Self::DotDash => BasicBorder::Dashed,
            _ => BasicBorder::Solid,
        }
    }
}

/// The basic border styles. This enum does not grow.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BasicBorder {
    /// A solid line.
    Solid,
    /// Two lines.
    Double,
    /// Dots.
    Dotted,
    /// Dashes.
    Dashed,
}

/// A shading.
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Shading {
    /// The fill colour.
    pub fill: ColorRef,
}

/// A run of a paragraph.
#[non_exhaustive]
#[derive(Debug, Clone, PartialEq)]
pub struct Run {
    /// The content.
    pub kind: RunKind,
    /// The resolved run format.
    pub format: RunFormatId,
    /// The tracked change of the run.
    pub revision: Option<RevisionId>,
}

impl Run {
    /// A run with no tracked change.
    pub fn new(kind: RunKind, format: RunFormatId) -> Self {
        Self {
            kind,
            format,
            revision: None,
        }
    }
}

/// The content of a run.
#[non_exhaustive]
#[derive(Debug, Clone, PartialEq)]
pub enum RunKind {
    /// Text.
    Text {
        /// The text.
        text: Text,
    },
    /// A tab.
    Tab,
    /// A tab at a position relative to a margin or an indent (`w:ptab`).
    PositionalTab {
        /// The alignment at the position.
        align: PtabAlign,
        /// The base of the position.
        relative_to: PtabBase,
        /// The leader.
        leader: TabLeader,
    },
    /// A break.
    Break {
        /// The kind of break.
        kind: BreakKind,
    },
    /// The start of a field. The result runs follow [`RunKind::FieldSeparate`].
    FieldBegin {
        /// The field instruction.
        instruction: Text,
        /// The kind of field.
        kind: FieldKind,
    },
    /// The end of a field instruction and the start of its result.
    FieldSeparate,
    /// The end of a field.
    FieldEnd,
    /// The start of a hyperlink.
    HyperlinkStart {
        /// The target.
        target: LinkTarget,
    },
    /// The end of a hyperlink.
    HyperlinkEnd,
    /// The start of a bookmark.
    BookmarkStart {
        /// The name.
        name: Text,
    },
    /// The end of a bookmark.
    BookmarkEnd {
        /// The name.
        name: Text,
    },
    /// The reference mark of a footnote or an endnote.
    NoteRef {
        /// The note.
        note: NoteId,
    },
    /// An inline drawing, or the anchor point of a floating drawing.
    Drawing {
        /// The drawing.
        drawing: DrawingId,
    },
    /// An equation (OMML).
    Math {
        /// A display equation (`m:oMathPara`).
        display: bool,
        /// The OMML source.
        omml: Text,
    },
    /// The start of a comment range.
    CommentStart {
        /// The comment.
        comment: CommentId,
    },
    /// The end of a comment range.
    CommentEnd {
        /// The comment.
        comment: CommentId,
    },
    /// A point comment, or the reference mark at the end of a range.
    CommentRef {
        /// The comment.
        comment: CommentId,
    },
}

/// The alignment of a positional tab.
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum PtabAlign {
    /// The text starts at the position.
    #[default]
    Left,
    /// The text is centred on the position.
    Center,
    /// The text ends at the position.
    Right,
}

/// The base of a positional tab.
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum PtabBase {
    /// The margin.
    #[default]
    Margin,
    /// The indent.
    Indent,
}

/// The kind of a break.
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum BreakKind {
    /// A line break.
    #[default]
    Line,
    /// A page break.
    Page,
    /// A column break.
    Column,
    /// A line break that clears the floats on both sides.
    TextWrapping,
}

/// The kind of a field.
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum FieldKind {
    /// The page number.
    Page,
    /// The number of pages.
    NumPages,
    /// The number of pages of the section.
    SectionPages,
    /// A table of contents.
    Toc,
    /// A cross-reference.
    Ref,
    /// A hyperlink.
    Hyperlink,
    /// Another field.
    #[default]
    Other,
}

/// The target of a hyperlink.
#[non_exhaustive]
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum LinkTarget {
    /// A URL.
    External {
        /// The URL.
        url: Text,
    },
    /// A bookmark of the document.
    Bookmark {
        /// The bookmark name.
        name: Text,
    },
}

/// A resolved run format. No value is inherited.
#[non_exhaustive]
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RunFormat {
    /// The character style (`w:rStyle`).
    pub style: Option<StyleId>,
    /// The fonts.
    pub fonts: FontSet,
    /// The font size.
    pub size: PositiveLength,
    /// The font size of complex script text.
    pub size_cs: PositiveLength,
    /// The colour.
    pub color: ColorRef,
    /// The highlight colour.
    pub highlight: Option<Color>,
    /// Bold.
    pub bold: bool,
    /// Italic.
    pub italic: bool,
    /// All capitals.
    pub caps: bool,
    /// Small capitals.
    pub small_caps: bool,
    /// Strikethrough.
    pub strike: Strike,
    /// Underline.
    pub underline: Option<Underline>,
    /// Superscript or subscript.
    pub baseline: Baseline,
    /// The vertical offset (`w:position`).
    pub position: SignedLength,
    /// The added space between characters (`w:spacing`).
    pub spacing: SignedLength,
    /// The smallest font size that gets kerning.
    pub kerning: Option<Length>,
    /// Hidden text (`w:vanish`).
    pub hidden: bool,
    /// Right-to-left text (`w:rtl`).
    pub rtl: bool,
    /// The languages.
    pub lang: LangSet,
}

impl Default for RunFormat {
    /// The Word built-in run format: 10 pt, no style, the default fonts.
    fn default() -> Self {
        let size = PositiveLength::new(Length::half_points(20)).unwrap_or(PositiveLength::MIN);
        Self {
            style: None,
            fonts: FontSet::default(),
            size,
            size_cs: size,
            color: ColorRef::Auto,
            highlight: None,
            bold: false,
            italic: false,
            caps: false,
            small_caps: false,
            strike: Strike::None,
            underline: None,
            baseline: Baseline::Normal,
            position: SignedLength::ZERO,
            spacing: SignedLength::ZERO,
            kerning: None,
            hidden: false,
            rtl: false,
            lang: LangSet::default(),
        }
    }
}

/// The fonts of a run. `None` is the default face of the layout crate.
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct FontSet {
    /// The font of ASCII text.
    pub ascii: Option<FontId>,
    /// The font of other Latin text.
    pub h_ansi: Option<FontId>,
    /// The font of East Asian text.
    pub east_asia: Option<FontId>,
    /// The font of complex script text.
    pub cs: Option<FontId>,
}

/// A font face.
#[non_exhaustive]
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default)]
pub struct FontFace {
    /// The family name.
    pub name: Text,
    /// The alternative name (`w:altName`).
    pub alt_name: Option<Text>,
}

impl FontFace {
    /// A face with a family name.
    pub fn new(name: Text) -> Self {
        Self {
            name,
            alt_name: None,
        }
    }
}

/// Strikethrough.
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Strike {
    /// No line.
    #[default]
    None,
    /// One line.
    Single,
    /// Two lines.
    Double,
}

/// An underline.
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Underline {
    /// The line style.
    pub style: UnderlineStyle,
    /// The colour.
    pub color: ColorRef,
}

/// The style of an underline.
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum UnderlineStyle {
    /// One line.
    #[default]
    Single,
    /// Under the words only.
    Words,
    /// Two lines.
    Double,
    /// A thick line.
    Thick,
    /// Dots.
    Dotted,
    /// Dashes.
    Dash,
    /// A wave.
    Wave,
}

/// Superscript or subscript.
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Baseline {
    /// On the line.
    #[default]
    Normal,
    /// Superscript.
    Super,
    /// Subscript.
    Sub,
}

/// The languages of a run.
#[non_exhaustive]
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default)]
pub struct LangSet {
    /// The language of Latin text.
    pub latin: Option<Text>,
    /// The language of East Asian text.
    pub east_asia: Option<Text>,
    /// The language of complex script text.
    pub bidi: Option<Text>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tab_stops_are_sorted_and_the_last_stop_at_a_position_stays() {
        let stops = TabStops::from_source(vec![
            TabStop::new(SignedLength::twips(200), TabAlign::Start),
            TabStop::new(SignedLength::twips(100), TabAlign::Start),
            TabStop::new(SignedLength::twips(200), TabAlign::Decimal),
        ]);
        let got: Vec<_> = stops.get().iter().map(|s| (s.pos, s.align)).collect();
        assert_eq!(
            got,
            [
                (SignedLength::twips(100), TabAlign::Start),
                (SignedLength::twips(200), TabAlign::Decimal),
            ]
        );
    }

    #[test]
    fn each_border_style_has_a_basic_style() {
        assert_eq!(BorderStyle::Triple.basic(), BasicBorder::Double);
        assert_eq!(BorderStyle::Wave.basic(), BasicBorder::Solid);
        assert_eq!(BorderStyle::DotDash.basic(), BasicBorder::Dashed);
    }
}

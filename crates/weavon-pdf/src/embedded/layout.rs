//! The page layout of the embedded engine.
//!
//! The layout walks the AST one time. It wraps text at the line break
//! opportunities of UAX #14 with the shaped widths of the embedded fonts,
//! orders each line with the bidirectional algorithm, and writes PDF
//! drawing operators for each page. Each run style is interned once in a
//! style table, and the text pieces hold a compact [`StyleId`]. Each
//! page has a background layer and a foreground layer: fills such as code
//! boxes and callouts go to the background, and text goes to the
//! foreground, so text is always on top.
//!
//! Each piece of foreground content goes into a marked-content sequence of
//! a structure element (see the `tags` module). The background layer is
//! artifact content.

use std::borrow::Cow;
use std::collections::{BTreeSet, HashMap};
use std::fmt::Write as _;
use std::ops::Range;
use std::slice;

use weavon_ast::callout::{Callout, CalloutKind};
use weavon_ast::diff::{DELETION_CLASS, INSERTION_CLASS};
use weavon_ast::{
    Alignment, Attr, Block, ColWidth, Inline, ListAttributes, ListNumberDelim, ListNumberStyle,
    MathType, QuoteType, Row, Table, Target,
};
use weavon_core::shared::{stringify, stringify_blocks};
use weavon_core::{Context, Diagnostic, Error, Result};
use weavon_font::{Direction, line_break_opportunities, reorder_bidi};
use weavon_math::layout::DisplayList;
use weavon_vector::{Paint, PdfTextEmitter, TextAnchor, TextItem, emit_pdf_with_gstates};

use super::DocInfo;
use super::css;
use super::font::{Font, Fonts, Rgb};
use super::image::{Form, Image, ImageStore, fit, requested_size};
use super::inline_html::{self, Event, Tag};
use super::latex_boundary::{self, Macros, Tex};
use super::math::{self, FaceMetrics, tex_to_text};
use super::page_import;
use super::pdf::Num;
use super::presets::PdfFallbackMode;
use super::tags::{Mark, StructTree, Tagger};

pub(super) const TEXT: Rgb = [0.1, 0.1, 0.12];
pub(super) const HEADING: Rgb = [0.06, 0.08, 0.12];
const MUTED: Rgb = [0.42, 0.45, 0.5];
const LINK: Rgb = [0.08, 0.34, 0.68];
const INSERTED: Rgb = [0.0, 0.47, 0.2];
const DELETED: Rgb = [0.74, 0.07, 0.2];
const QUOTE_BAR: Rgb = [0.75, 0.78, 0.82];
const CODE_FILL: Rgb = [0.95, 0.96, 0.97];
const CODE_BORDER: Rgb = [0.84, 0.86, 0.89];
const CODE_TEXT: Rgb = [0.14, 0.16, 0.2];
const PILL: Rgb = [0.92, 0.93, 0.95];
const MARK: Rgb = [1.0, 0.95, 0.55];
const TABLE_HEAD: Rgb = [0.92, 0.94, 0.97];
const GRID: Rgb = [0.8, 0.82, 0.85];
const RULE: Rgb = [0.78, 0.8, 0.83];

/// Heading sizes for an 11 pt body. Other body sizes scale them.
pub(super) const HEADING_SIZES: [f64; 6] = [22.0, 17.0, 14.0, 12.5, 11.5, 11.0];

/// The most raw HTML tag names in the warning.
const MAX_SHOWN_TAGS: usize = 8;

/// The narrowest content width that an indent leaves.
const MIN_WIDTH: f64 = 72.0;

/// The page geometry and the text settings of one layout.
pub(super) struct Settings {
    pub(super) width: f64,
    pub(super) height: f64,
    pub(super) margin: f64,
    pub(super) font_size: f64,
    pub(super) line_height: f64,
    pub(super) page_numbers: bool,
    pub(super) max_pages: usize,
    /// The body columns: 1 or 2.
    pub(super) columns: usize,
    pub(super) column_gap: f64,
    /// The left and right header texts.
    pub(super) header: [Option<String>; 2],
    /// The left and right footer texts.
    pub(super) footer: [Option<String>; 2],
    pub(super) headings: [HeadingStyle; 6],
    /// The body text color.
    pub(super) color: Rgb,
    /// The deepest heading level that starts a new page, or 0.
    pub(super) heading_break: usize,
    pub(super) fallback: PdfFallbackMode,
    /// The `\newcommand` macros for math.
    pub(super) macros: Macros,
    /// The LaTeX header includes, for fragments.
    pub(super) preamble: String,
    /// PDF/A is active, so the images must fit the sRGB output intent.
    pub(super) pdfa: bool,
}

/// The style of one heading level.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct HeadingStyle {
    pub(super) size: f64,
    /// The line height as a multiple of the size.
    pub(super) line_height: f64,
    /// The space before and after, in points.
    pub(super) before: f64,
    pub(super) after: f64,
    pub(super) color: Rgb,
    pub(super) mono: bool,
}

/// The pages and the navigation data of a finished layout.
pub(super) struct Rendered {
    pub(super) width: f64,
    pub(super) height: f64,
    /// One content stream for each page.
    pub(super) pages: Vec<String>,
    pub(super) annots: Vec<Annot>,
    pub(super) outlines: Vec<Outline>,
    /// The images, in the order of their XObject names `/Im1`, `/Im2`, ...
    pub(super) images: Vec<Image>,
    pub(super) tree: StructTree,
    /// The fonts with their used glyphs.
    pub(super) fonts: Fonts,
}

/// A link area on a page.
pub(super) struct Annot {
    pub(super) page: usize,
    pub(super) rect: [f64; 4],
    pub(super) action: Action,
    /// The text of the link, for the `/Contents` entry.
    pub(super) contents: String,
    /// The `/Link` structure element of the annotation.
    pub(super) elem: Option<usize>,
}

/// The target of a link area.
pub(super) enum Action {
    Uri(String),
    Dest { page: usize, y: f64 },
}

/// One heading in the outline.
pub(super) struct Outline {
    pub(super) level: usize,
    pub(super) title: String,
    pub(super) page: usize,
    pub(super) y: f64,
}

/// The style of a run of text. The layout interns each style once.
#[derive(Clone, Debug, PartialEq)]
struct RunStyle {
    size: f64,
    bold: bool,
    italic: bool,
    mono: bool,
    caps: bool,
    color: Rgb,
    underline: bool,
    strike: bool,
    /// A fill behind the text, for code and marked text.
    bg: Option<Rgb>,
    /// The size factor of superscript and subscript text.
    scale: f64,
    /// The baseline shift, as a fraction of `size`.
    rise: f64,
    link: Option<usize>,
}

impl RunStyle {
    fn font(&self) -> Font {
        Font::pick(self.bold, self.italic, self.mono)
    }

    fn font_size(&self) -> f64 {
        self.size * self.scale * if self.caps { 0.85 } else { 1.0 }
    }

    /// The bits of each field, for the intern table.
    fn key(&self) -> [u64; 11] {
        let flags = u64::from(self.bold)
            | u64::from(self.italic) << 1
            | u64::from(self.mono) << 2
            | u64::from(self.caps) << 3
            | u64::from(self.underline) << 4
            | u64::from(self.strike) << 5;
        let bg = self.bg.map_or([u64::MAX; 3], |c| c.map(f64::to_bits));
        [
            self.size.to_bits(),
            flags,
            self.color[0].to_bits(),
            self.color[1].to_bits(),
            self.color[2].to_bits(),
            bg[0],
            bg[1],
            bg[2],
            self.scale.to_bits(),
            self.rise.to_bits(),
            self.link.map_or(u64::MAX, |link| link as u64),
        ]
    }
}

/// The index of an interned [`RunStyle`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct StyleId(u16);

/// The fonts and the interned run styles of one layout.
struct Typeset {
    fonts: Fonts,
    styles: Vec<RunStyle>,
    index: HashMap<[u64; 11], StyleId>,
}

impl Typeset {
    fn intern(&mut self, style: &RunStyle) -> Result<StyleId> {
        let key = style.key();
        if let Some(&id) = self.index.get(&key) {
            return Ok(id);
        }
        let id = u16::try_from(self.styles.len())
            .map(StyleId)
            .map_err(|_| Error::Pdf("The document has too many different text styles.".into()))?;
        self.styles.push(style.clone());
        self.index.insert(key, id);
        Ok(id)
    }

    fn style(&self, id: StyleId) -> &RunStyle {
        &self.styles[usize::from(id.0)]
    }

    fn measure(&mut self, text: &str, id: StyleId) -> f64 {
        let style = &self.styles[usize::from(id.0)];
        let (font, size) = (style.font(), style.font_size());
        self.fonts.measure(text, font) * size
    }
}

enum Piece {
    Text(String, StyleId),
    Space(StyleId),
    /// A line break opportunity without a space.
    Soft,
    Break,
    Anchor(String),
    Image(ImagePiece),
    Math(MathPiece),
}

/// An image in a text flow, at the size that its attributes ask for.
struct ImagePiece {
    index: usize,
    width: f64,
    height: f64,
    alt: String,
    style: StyleId,
    /// The font size of the text around the image.
    size: f64,
}

impl ImagePiece {
    /// The tallest image that stays in a text line. A taller image in a
    /// paragraph goes on its own line.
    fn inline_cap(&self) -> f64 {
        self.size * 1.15
    }
}

/// A laid-out formula in a text flow, in points.
#[derive(Clone, Copy)]
struct MathPiece {
    index: usize,
    width: f64,
    ascent: f64,
    descent: f64,
    display: bool,
    style: StyleId,
}

/// A formula of the document.
struct Formula {
    list: DisplayList,
    tex: String,
    display: bool,
}

/// An image in a line: its index, its height and its alt text.
struct SegImage {
    index: usize,
    height: f64,
    alt: String,
}

/// A box in a line instead of text.
enum SegBox {
    Image(SegImage),
    Math(MathPiece),
}

struct Seg {
    text: String,
    style: StyleId,
    width: f64,
    boxed: Option<SegBox>,
}

impl Seg {
    fn text(text: String, style: StyleId, ts: &mut Typeset) -> Self {
        Seg {
            width: ts.measure(&text, style),
            text,
            style,
            boxed: None,
        }
    }
}

#[derive(Default)]
struct Line {
    segs: Vec<Seg>,
    width: f64,
    anchors: Vec<String>,
}

impl Line {
    fn push(&mut self, seg: Seg) {
        self.width += seg.width;
        if let Some(last) = self.segs.last_mut()
            && last.style == seg.style
            && last.boxed.is_none()
            && seg.boxed.is_none()
        {
            last.text.push_str(&seg.text);
            last.width += seg.width;
            return;
        }
        self.segs.push(seg);
    }

    /// Returns the display formula of a line that holds only one.
    fn display(&self) -> bool {
        matches!(&self.segs[..], [Seg { boxed: Some(SegBox::Math(piece)), .. }] if piece.display)
    }

    /// Returns the height of the formulas above and below the normal line
    /// box: (above, below).
    fn math_extra(&self, base: f64) -> (f64, f64) {
        let mut extra = (0.0f64, 0.0f64);
        for seg in &self.segs {
            if let Some(SegBox::Math(piece)) = &seg.boxed {
                extra.0 = extra.0.max(piece.ascent - 0.9 * base);
                extra.1 = extra.1.max(piece.descent - 0.3 * base);
            }
        }
        extra
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Align {
    Left,
    Center,
    Right,
}

impl Align {
    fn from_alignment(alignment: &Alignment) -> Self {
        match alignment {
            Alignment::AlignRight => Align::Right,
            Alignment::AlignCenter => Align::Center,
            Alignment::AlignLeft | Alignment::AlignDefault => Align::Left,
        }
    }
}

enum LinkTarget {
    Uri(String),
    Anchor(String),
    Note(usize),
}

#[derive(Clone, Copy)]
enum Mod {
    Inserted,
    Deleted,
    Caption,
}

#[derive(Clone, Copy)]
enum FrameKind {
    Quote,
    Callout { accent: Rgb, fill: Rgb },
    Code,
}

impl FrameKind {
    fn padding(self) -> f64 {
        match self {
            FrameKind::Quote => 2.0,
            FrameKind::Callout { .. } => 8.0,
            FrameKind::Code => 6.0,
        }
    }
}

#[derive(Clone, Copy)]
struct Frame {
    kind: FrameKind,
    x: f64,
    w: f64,
    top: f64,
    z: usize,
}

struct Marker {
    text: String,
    style: StyleId,
    right: f64,
    /// The `/Lbl` structure element of the marker.
    elem: usize,
}

#[derive(Default)]
struct PageBuf {
    /// Background drawing, with a layer number and the column offset.
    /// Deeper frames draw later.
    bg: Vec<(usize, f64, String)>,
    /// The bytes of each background entry before the last one.
    bg_done: usize,
    fg: String,
}

impl PageBuf {
    fn len(&self) -> usize {
        self.fg.len() + self.bg_done + self.bg.last().map_or(0, |(_, _, ops)| ops.len())
    }
}

/// A table cell before wrapping: column, column span, alignment and text.
type CellFlow = (usize, usize, Align, Vec<Piece>);

/// A table cell with its wrapped lines.
struct CellLayout {
    col: usize,
    span: usize,
    align: Align,
    lines: Vec<Line>,
    /// The `/TH` or `/TD` structure element of the cell.
    elem: usize,
}

struct RowLayout {
    header: bool,
    cells: Vec<CellLayout>,
}

/// A link: its target and its text.
struct LinkInfo {
    target: LinkTarget,
    text: String,
}

/// Lays out a document and returns its pages.
pub(super) fn render(
    doc: &weavon_ast::Pandoc,
    info: &DocInfo,
    settings: &Settings,
    fonts: Fonts,
    context: &mut Context,
) -> Result<Rendered> {
    let max_depth = context.limits.max_nesting_depth.clamp(8, 96);
    let output_limit = usize::try_from(context.limits.max_output_size).unwrap_or(usize::MAX);
    let mut layout = Layout {
        s: settings,
        ctx: context,
        pages: vec![PageBuf::default()],
        y: settings.height - settings.margin,
        pending_gap: 0.0,
        frames: Vec::new(),
        mods: Vec::new(),
        marker: None,
        list_depth: 0,
        anchors: HashMap::new(),
        note_anchors: Vec::new(),
        outlines: Vec::new(),
        links: Vec::new(),
        link_areas: Vec::new(),
        link_elems: HashMap::new(),
        notes: Vec::new(),
        max_depth,
        content_bytes: 0,
        output_limit,
        page_top: settings.height - settings.margin,
        images: ImageStore::new(settings.pdfa),
        tags: Tagger::default(),
        ts: Typeset {
            fonts,
            styles: Vec::new(),
            index: HashMap::new(),
        },
        formulas: Vec::new(),
        col: 0,
        col_dx: 0.0,
        col_top: settings.height - settings.margin,
        columns_on: false,
        html_ignored: BTreeSet::new(),
    };
    layout.title_block(info)?;
    if settings.columns > 1 {
        layout.flush_gap();
        layout.columns_on = true;
        layout.col_top = layout.y;
        layout.page_top = layout.y;
    }
    let (x, w) = layout.content_box();
    layout.blocks(&doc.blocks, x, w, 0)?;
    layout.endnotes()?;
    layout.report();
    layout.finish()
}

struct Layout<'d, 'c> {
    s: &'c Settings,
    ctx: &'c mut Context,
    pages: Vec<PageBuf>,
    y: f64,
    pending_gap: f64,
    frames: Vec<Frame>,
    mods: Vec<Mod>,
    marker: Option<Marker>,
    list_depth: usize,
    anchors: HashMap<String, (usize, f64)>,
    note_anchors: Vec<Option<(usize, f64)>>,
    outlines: Vec<Outline>,
    links: Vec<LinkInfo>,
    /// Each link area: page, rectangle, link and structure element.
    link_areas: Vec<(usize, [f64; 4], usize, Option<usize>)>,
    /// The `/Link` structure element of each link, by link index.
    link_elems: HashMap<usize, usize>,
    notes: Vec<&'d [Block]>,
    max_depth: usize,
    content_bytes: usize,
    output_limit: usize,
    /// The first line position of the current page, inside the open frames.
    page_top: f64,
    images: ImageStore,
    tags: Tagger,
    ts: Typeset,
    formulas: Vec<Formula>,
    /// The current column and its horizontal offset.
    col: usize,
    col_dx: f64,
    /// The top of the columns on the current page.
    col_top: f64,
    columns_on: bool,
    /// The raw HTML tags that the PDF does not show.
    html_ignored: BTreeSet<String>,
}

/// Writes the text of an SVG image with the embedded fonts.
struct SvgText<'a>(&'a mut Fonts);

impl PdfTextEmitter for SvgText<'_> {
    fn emit_text(&mut self, item: &TextItem, out: &mut String) -> bool {
        let size = item.font_size;
        if !(size.is_finite() && size > 0.0) {
            return false;
        }
        let family = item.font_family.to_ascii_lowercase();
        let mono = ["mono", "courier", "consol"]
            .iter()
            .any(|word| family.contains(word));
        let font = Font::pick(item.bold, item.italic, mono);
        let width = self.0.measure(&item.text, font) * size;
        let x = match item.anchor {
            TextAnchor::Start => 0.0,
            TextAnchor::Middle => -width / 2.0,
            TextAnchor::End => -width,
        };
        let paint = item
            .fill
            .as_ref()
            .map(|fill| &fill.paint)
            .or_else(|| item.stroke.as_ref().map(|stroke| &stroke.paint));
        let Some(Paint::Solid(color)) = paint else {
            return paint.is_none();
        };
        let rgb = [color.r, color.g, color.b].map(|c| f64::from(c) / 255.0);
        let dir = if item.text.chars().any(is_rtl) {
            Direction::Rtl
        } else {
            Direction::Ltr
        };
        self.0
            .show(out, &item.text, font, size, rgb, (x, 0.0), dir, 1.0);
        true
    }
}

/// Returns `true` for a character of a right-to-left script.
fn is_rtl(c: char) -> bool {
    matches!(u32::from(c), 0x0590..=0x08FF | 0xFB1D..=0xFDFF | 0xFE70..=0xFEFF | 0x10800..=0x10FFF | 0x1E800..=0x1EFFF)
}

/// Returns the segments of a line in visual order: the segment index, the
/// byte range of its text and the direction. A line without right-to-left
/// text keeps its order.
fn visual_order(line: &Line) -> Vec<(usize, Range<usize>, Direction)> {
    let rtl = line.segs.iter().any(|seg| seg.text.chars().any(is_rtl));
    if !rtl {
        return line
            .segs
            .iter()
            .enumerate()
            .map(|(index, seg)| (index, 0..seg.text.len(), Direction::Ltr))
            .collect();
    }
    let mut text = String::new();
    let mut spans = Vec::with_capacity(line.segs.len());
    for seg in &line.segs {
        let start = text.len();
        if seg.boxed.is_some() {
            text.push('\u{FFFC}');
        } else {
            text.push_str(&seg.text);
        }
        spans.push(start..text.len());
    }
    let mut out = Vec::new();
    for run in reorder_bidi(&text, None) {
        let mut parts = Vec::new();
        for (index, (seg, span)) in line.segs.iter().zip(&spans).enumerate() {
            let from = span.start.max(run.range.start);
            let to = span.end.min(run.range.end);
            if from >= to {
                continue;
            }
            let range = if seg.boxed.is_some() {
                0..0
            } else {
                from - span.start..to - span.start
            };
            parts.push((index, range, run.direction));
        }
        if run.direction == Direction::Rtl {
            parts.reverse();
        }
        out.extend(parts);
    }
    out
}

impl<'d> Layout<'d, '_> {
    // Geometry.

    fn top(&self) -> f64 {
        self.s.height - self.s.margin
    }

    fn bottom(&self) -> f64 {
        self.s.margin
    }

    fn content_box(&self) -> (f64, f64) {
        let full = self.s.width - 2.0 * self.s.margin;
        if self.columns_on {
            let count = self.s.columns as f64;
            (
                self.s.margin,
                (full - self.s.column_gap * (count - 1.0)) / count,
            )
        } else {
            (self.s.margin, full)
        }
    }

    fn body_lh(&self) -> f64 {
        self.s.font_size * self.s.line_height
    }

    fn para_gap(&self) -> f64 {
        self.s.font_size * 0.6
    }

    fn page_index(&self) -> usize {
        self.pages.len() - 1
    }

    fn page(&mut self) -> &mut PageBuf {
        let index = self.pages.len() - 1;
        &mut self.pages[index]
    }

    /// Returns the foreground of the current page, with the marked-content
    /// sequence of `mark` open.
    fn fg(&mut self, mark: Mark) -> &mut String {
        let index = self.pages.len() - 1;
        let page = &mut self.pages[index];
        self.tags.mark(&mut page.fg, index, mark);
        &mut page.fg
    }

    /// Opens a structure element, runs `body` and closes the element.
    fn tagged(
        &mut self,
        tag: &'static str,
        body: impl FnOnce(&mut Self) -> Result<()>,
    ) -> Result<()> {
        self.tags.begin(tag);
        let result = body(self);
        self.tags.end();
        result
    }

    fn at_top(&self) -> bool {
        self.y >= self.page_top - 0.01
    }

    fn bg(&mut self, z: usize) -> &mut String {
        let dx = self.col_dx;
        let page = self.page();
        if let Some((_, _, ops)) = page.bg.last() {
            page.bg_done += ops.len();
        }
        page.bg.push((z, dx, String::new()));
        let last = page.bg.len() - 1;
        &mut page.bg[last].2
    }

    /// Writes a text object into the foreground of the current page.
    #[expect(
        clippy::too_many_arguments,
        reason = "one text object needs each value"
    )]
    fn show_text(
        &mut self,
        mark: Mark,
        text: &str,
        font: Font,
        size: f64,
        color: Rgb,
        at: (f64, f64),
        dir: Direction,
    ) {
        let index = self.pages.len() - 1;
        let page = &mut self.pages[index];
        self.tags.mark(&mut page.fg, index, mark);
        self.ts
            .fonts
            .show(&mut page.fg, text, font, size, color, at, dir, 1.0);
    }

    /// Interns a style and adds the words of a text.
    fn words(&mut self, out: &mut Vec<Piece>, text: &str, style: &RunStyle) -> Result<()> {
        let id = self.ts.intern(style)?;
        push_words(out, text, id, style.caps);
        Ok(())
    }

    // Vertical flow.

    fn gap(&mut self, gap: f64) {
        self.pending_gap = self.pending_gap.max(gap);
    }

    fn flush_gap(&mut self) {
        if !self.at_top() {
            self.y -= self.pending_gap;
        }
        self.pending_gap = 0.0;
    }

    fn ensure(&mut self, height: f64) -> Result<()> {
        if self.y - height < self.bottom() - 0.01 && !self.at_top() {
            self.new_page()?;
        }
        Ok(())
    }

    fn new_page(&mut self) -> Result<()> {
        self.ctx.check_deadline()?;
        if self.columns_on && self.col + 1 < self.s.columns {
            return self.next_column();
        }
        if self.pages.len() >= self.s.max_pages {
            return Err(Error::Pdf(
                format!(
                    "The document needs more than {} pages. Increase the page limit or shorten the document.",
                    self.s.max_pages
                )
                .into(),
            ));
        }
        let bottom = self.y;
        for frame in self.frames.clone() {
            self.draw_frame(frame, frame.top, bottom);
        }
        let index = self.page_index();
        self.tags.set_offset(&mut self.pages[index].fg, 0.0);
        self.track_size(index)?;
        self.pages.push(PageBuf::default());
        self.y = self.top();
        self.col = 0;
        self.col_dx = 0.0;
        self.col_top = self.y;
        self.reopen_frames();
        Ok(())
    }

    /// Moves the flow to the top of the next column of the page. The new
    /// column draws with a translation, so the layout keeps the
    /// coordinates of the first column.
    fn next_column(&mut self) -> Result<()> {
        let bottom = self.y;
        for frame in self.frames.clone() {
            self.draw_frame(frame, frame.top, bottom);
        }
        let index = self.page_index();
        self.col += 1;
        let (_, w) = self.content_box();
        self.col_dx = self.col as f64 * (w + self.s.column_gap);
        self.tags.set_offset(&mut self.pages[index].fg, self.col_dx);
        self.y = self.col_top;
        self.reopen_frames();
        Ok(())
    }

    fn reopen_frames(&mut self) {
        let top = self.y;
        for frame in &mut self.frames {
            frame.top = top;
        }
        if let Some(frame) = self.frames.last() {
            self.y -= frame.kind.padding();
        }
        self.page_top = self.y;
    }

    fn track_size(&mut self, page: usize) -> Result<()> {
        self.content_bytes += self.pages[page].len();
        if self.content_bytes > self.output_limit {
            return Err(Error::Pdf(
                format!("The PDF output exceeds {} bytes.", self.output_limit).into(),
            ));
        }
        Ok(())
    }

    /// Stops the layout when the finished pages and the current page
    /// together pass the output limit.
    fn check_size(&mut self) -> Result<()> {
        let current = self.page().len();
        if self.content_bytes.saturating_add(current) > self.output_limit {
            return Err(Error::Pdf(
                format!("The PDF output exceeds {} bytes.", self.output_limit).into(),
            ));
        }
        Ok(())
    }

    fn begin_frame(&mut self, kind: FrameKind, x: f64, w: f64, min_height: f64) -> Result<()> {
        self.flush_gap();
        self.ensure(min_height)?;
        let at_top = self.at_top();
        self.frames.push(Frame {
            kind,
            x,
            w,
            top: self.y,
            z: self.frames.len() + 1,
        });
        self.y -= kind.padding();
        // A frame that opens at the top of a page keeps the page top inside
        // the frame, so the first block does not break the page again.
        if at_top {
            self.page_top = self.y;
        }
        Ok(())
    }

    fn end_frame(&mut self) {
        self.pending_gap = 0.0;
        if let Some(frame) = self.frames.pop() {
            self.y -= frame.kind.padding();
            self.draw_frame(frame, frame.top, self.y);
        }
        let gap = self.para_gap();
        self.gap(gap);
    }

    fn draw_frame(&mut self, frame: Frame, top: f64, bottom: f64) {
        let height = top - bottom;
        if height < 0.5 {
            return;
        }
        let out = self.bg(frame.z);
        match frame.kind {
            FrameKind::Quote => fill(out, QUOTE_BAR, frame.x, bottom, 2.5, height),
            FrameKind::Callout { accent, fill: tint } => {
                fill(out, tint, frame.x, bottom, frame.w, height);
                fill(out, accent, frame.x, bottom, 3.0, height);
            }
            FrameKind::Code => {
                fill(out, CODE_FILL, frame.x, bottom, frame.w, height);
                stroke_rect(out, CODE_BORDER, frame.x, bottom, frame.w, height);
            }
        }
    }

    // Styles and inline flattening.

    fn style(&self, size: f64) -> RunStyle {
        let mut style = RunStyle {
            size,
            bold: false,
            italic: false,
            mono: false,
            caps: false,
            color: self.s.color,
            underline: false,
            strike: false,
            bg: None,
            scale: 1.0,
            rise: 0.0,
            link: None,
        };
        for change in &self.mods {
            match change {
                Mod::Inserted => {
                    style.color = INSERTED;
                    style.underline = true;
                }
                Mod::Deleted => {
                    style.color = DELETED;
                    style.strike = true;
                }
                Mod::Caption => {
                    style.color = MUTED;
                    style.italic = true;
                }
            }
        }
        style
    }

    fn inlines(
        &mut self,
        inlines: &'d [Inline],
        style: &RunStyle,
        depth: usize,
        out: &mut Vec<Piece>,
    ) -> Result<()> {
        if depth > self.max_depth {
            return self.words(out, &stringify(inlines), style);
        }
        let mut current = style.clone();
        // The styles before each open HTML tag of this list.
        let mut open: Vec<(String, RunStyle)> = Vec::new();
        for inline in inlines {
            if let Inline::RawInline(b) = inline
                && inline_html::is_html(&b.0.0)
            {
                for event in inline_html::events(&b.1) {
                    match event {
                        Event::Open(name, tag) => {
                            let mut next = current.clone();
                            apply_tag(&tag, &mut next);
                            open.push((name, std::mem::replace(&mut current, next)));
                        }
                        Event::Close(name) => {
                            if let Some(position) = open.iter().rposition(|(tag, _)| *tag == name) {
                                current = open[position].1.clone();
                                open.truncate(position);
                            }
                        }
                        Event::Break => out.push(Piece::Break),
                        Event::Text(text) => self.words(out, &text, &current)?,
                        Event::Ignored(name) => {
                            self.html_ignored.insert(name);
                        }
                    }
                }
                continue;
            }
            self.inline(inline, &current, depth, out)?;
        }
        Ok(())
    }

    fn inline(
        &mut self,
        inline: &'d Inline,
        style: &RunStyle,
        depth: usize,
        out: &mut Vec<Piece>,
    ) -> Result<()> {
        let mut inner = style.clone();
        match inline {
            Inline::Str(text) => self.words(out, text, style)?,
            Inline::Space | Inline::SoftBreak => out.push(Piece::Space(self.ts.intern(style)?)),
            Inline::LineBreak => out.push(Piece::Break),
            Inline::Emph(children) => {
                inner.italic = !inner.italic;
                self.inlines(children, &inner, depth + 1, out)?;
            }
            Inline::Strong(children) => {
                inner.bold = true;
                self.inlines(children, &inner, depth + 1, out)?;
            }
            Inline::Underline(children) => {
                inner.underline = true;
                self.inlines(children, &inner, depth + 1, out)?;
            }
            Inline::Strikeout(children) => {
                inner.strike = true;
                self.inlines(children, &inner, depth + 1, out)?;
            }
            Inline::Superscript(children) => {
                inner.rise += 0.33 * inner.scale;
                inner.scale *= 0.7;
                self.inlines(children, &inner, depth + 1, out)?;
            }
            Inline::Subscript(children) => {
                inner.rise -= 0.15 * inner.scale;
                inner.scale *= 0.7;
                self.inlines(children, &inner, depth + 1, out)?;
            }
            Inline::SmallCaps(children) => {
                inner.caps = true;
                self.inlines(children, &inner, depth + 1, out)?;
            }
            Inline::Quoted(kind, children) => {
                let (open, close) = match kind {
                    QuoteType::SingleQuote => ("\u{2018}", "\u{2019}"),
                    QuoteType::DoubleQuote => ("\u{201C}", "\u{201D}"),
                };
                self.words(out, open, style)?;
                self.inlines(children, style, depth + 1, out)?;
                self.words(out, close, style)?;
            }
            Inline::Cite(b) => {
                let (_, children) = &**b;
                self.inlines(children, style, depth + 1, out)?
            }
            Inline::Code(b) => {
                let (_, text) = &**b;
                inner.mono = true;
                inner.bg = Some(PILL);
                inner.scale *= 0.92;
                self.words(out, text, &inner)?;
            }
            Inline::Math(kind, text) => {
                let display = *kind == MathType::DisplayMath;
                if display {
                    out.push(Piece::Break);
                }
                match self.formula(text, display, &inner)? {
                    Some(piece) => out.push(Piece::Math(piece)),
                    None => {
                        inner.italic = true;
                        self.words(out, &tex_to_text(text), &inner)?;
                    }
                }
                if display {
                    out.push(Piece::Break);
                }
            }
            Inline::RawInline(b) => {
                let (format, text) = &**b;
                if inline_html::is_html(&format.0) {
                    for name in inline_html::tag_names(text) {
                        self.html_ignored.insert(name);
                    }
                } else if latex_boundary::is_latex(&format.0) {
                    self.raw_latex_inline(text, style, out)?;
                }
            }
            Inline::Link(b) => {
                let (_, children, target) = &**b;
                if let Some(target) = link_target(&target.url) {
                    inner.link = Some(self.links.len());
                    inner.color = LINK;
                    let text = stringify(children);
                    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
                    self.links.push(LinkInfo { target, text });
                }
                self.inlines(children, &inner, depth + 1, out)?;
            }
            Inline::Image(b) => {
                let (attr, alt, target) = &**b;
                let alt = image_alt(alt, &target.title);
                if let Some(piece) = self.image_piece(attr, &alt, &target.url, style)? {
                    out.push(Piece::Image(piece));
                } else {
                    inner.color = MUTED;
                    inner.italic = true;
                    let label = if alt.is_empty() {
                        "[image]".to_owned()
                    } else {
                        format!("[{alt}]")
                    };
                    self.words(out, &label, &inner)?;
                }
            }
            Inline::Note(blocks) => {
                self.notes.push(blocks);
                let number = self.notes.len();
                inner.link = Some(self.links.len());
                self.links.push(LinkInfo {
                    target: LinkTarget::Note(number - 1),
                    text: format!("Note {number}"),
                });
                inner.color = LINK;
                inner.rise += 0.33 * inner.scale;
                inner.scale *= 0.7;
                inner.underline = false;
                inner.strike = false;
                out.push(Piece::Text(number.to_string(), self.ts.intern(&inner)?));
            }
            Inline::Span(b) => {
                let (attr, children) = &**b;
                if !attr.id.is_empty() {
                    out.push(Piece::Anchor(attr.id.to_string()));
                }
                apply_classes(attr, &mut inner);
                self.inlines(children, &inner, depth + 1, out)?;
            }
        }
        Ok(())
    }

    /// Loads an image and returns it at the size that its attributes ask
    /// for. Returns `None` when the PDF must show the alt text.
    fn image_piece(
        &mut self,
        attr: &Attr,
        alt: &str,
        url: &str,
        style: &RunStyle,
    ) -> Result<Option<ImagePiece>> {
        let Some(index) = self.images.load(self.ctx, url)? else {
            return Ok(None);
        };
        let (_, content_w) = self.content_box();
        let content_h = self.top() - self.bottom();
        let natural = self.images.get(index).natural;
        let (width, height) = requested_size(attr, natural, (content_w, content_h));
        Ok(Some(ImagePiece {
            index,
            width,
            height,
            alt: alt.to_owned(),
            style: self.ts.intern(style)?,
            size: style.font_size(),
        }))
    }

    /// Lays out a formula with the embedded fonts. Returns `None` and
    /// gives the warning `W_PDF_MATH_FALLBACK` when the formula does not
    /// lay out, so the caller writes its text form.
    fn formula(&mut self, tex: &str, display: bool, style: &RunStyle) -> Result<Option<MathPiece>> {
        let expanded = self.s.macros.expand(tex);
        let depth = self.ctx.limits.max_nesting_depth.clamp(8, 256);
        match weavon_math::layout_tex(&expanded, display, depth, &FaceMetrics(&self.ts.fonts)) {
            Ok(list) if list.width.is_finite() && list.width > 0.0 => {
                let size = style.font_size();
                let piece = MathPiece {
                    index: self.formulas.len(),
                    width: list.width * size,
                    ascent: list.ascent * size,
                    descent: list.descent * size,
                    display,
                    style: self.ts.intern(style)?,
                };
                self.formulas.push(Formula {
                    list,
                    tex: tex.to_owned(),
                    display,
                });
                Ok(Some(piece))
            }
            Ok(_) => Ok(None),
            Err(error) => {
                self.ctx.emit_diagnostic(
                    Diagnostic::warning(
                        "W_PDF_MATH_FALLBACK",
                        format!(
                            "The embedded PDF engine cannot typeset the formula {}: {}. The PDF shows its text form.",
                            short(tex),
                            error.detail(&expanded)
                        ),
                    )
                    .with_help("Check the TeX syntax of the formula."),
                );
                Ok(None)
            }
        }
    }

    /// Adds the pieces of a raw LaTeX inline. Commands that the engine
    /// does not support give the warning `W_PDF_UNSUPPORTED_RAW_LATEX`.
    fn raw_latex_inline(
        &mut self,
        text: &str,
        style: &RunStyle,
        out: &mut Vec<Piece>,
    ) -> Result<()> {
        let mut unknown = Vec::new();
        for item in latex_boundary::parse(text, self.s.font_size) {
            match item {
                Tex::Run(run) => {
                    let mut inner = style.clone();
                    inner.bold |= run.bold;
                    inner.italic ^= run.italic;
                    inner.mono |= run.mono;
                    self.words(out, &run.text, &inner)?;
                }
                Tex::Break => out.push(Piece::Break),
                Tex::Package { name, .. } if latex_boundary::is_supported_package(&name) => {}
                Tex::Package { .. } => unknown.push("usepackage".to_owned()),
                Tex::Unknown(name) => unknown.push(name),
                Tex::Env { name, .. } => unknown.push(format!("begin{{{name}}}")),
                Tex::PageBreak | Tex::VSpace(_) | Tex::Define { .. } => {}
            }
        }
        self.unsupported_latex(unknown);
        Ok(())
    }

    /// Gives the warning `W_PDF_UNSUPPORTED_RAW_LATEX` for commands.
    fn unsupported_latex(&mut self, names: Vec<String>) {
        let mut shown: Vec<String> = Vec::new();
        let mut more = false;
        for name in names {
            if shown.contains(&name) {
                continue;
            }
            if shown.len() < 5 {
                shown.push(name);
            } else {
                more = true;
            }
        }
        if shown.is_empty() {
            return;
        }
        let shown: Vec<String> = shown.iter().map(|name| format!("\\{name}")).collect();
        let more = if more { ", ..." } else { "" };
        self.ctx.emit_diagnostic(
            Diagnostic::warning(
                "W_PDF_UNSUPPORTED_RAW_LATEX",
                format!(
                    "The embedded PDF engine does not support this raw LaTeX and skips it: {}{more}.",
                    shown.join(", ")
                ),
            )
            .with_help(
                "Use --pdf-fallback=fragment to compile it with an external LaTeX engine, --pdf-fallback=document or --pdf-engine=lualatex to typeset the whole document with one.",
            ),
        );
    }

    /// Flattens the blocks of a table cell or a term into one text flow.
    fn flow(&mut self, blocks: &'d [Block], style: &RunStyle, depth: usize) -> Result<Vec<Piece>> {
        let mut out = Vec::new();
        for (index, block) in blocks.iter().enumerate() {
            if index > 0 {
                out.push(Piece::Break);
            }
            match block {
                Block::Plain(inlines) | Block::Para(inlines) => {
                    self.inlines(inlines, style, depth + 1, &mut out)?;
                }
                Block::LineBlock(lines) => {
                    for (number, line) in lines.iter().enumerate() {
                        if number > 0 {
                            out.push(Piece::Break);
                        }
                        self.inlines(line, style, depth + 1, &mut out)?;
                    }
                }
                other => self.words(&mut out, &stringify_blocks(slice::from_ref(other)), style)?,
            }
        }
        Ok(out)
    }

    // Lines.

    /// Draws one line with its top at `top`. The line does not move the
    /// flow position.
    #[expect(clippy::too_many_arguments, reason = "one line box needs each value")]
    fn draw_line(
        &mut self,
        line: &Line,
        x: f64,
        w: f64,
        top: f64,
        lh: f64,
        base: f64,
        align: Align,
    ) -> f64 {
        let baseline = top - (lh - base) / 2.0 - 0.78 * base;
        let align = if line.display() { Align::Center } else { align };
        let mut cursor = x + match align {
            Align::Left => 0.0,
            Align::Center => ((w - line.width) / 2.0).max(0.0),
            Align::Right => (w - line.width).max(0.0),
        };
        let page = self.page_index();
        let pill_z = self.frames.len() + 1;
        let mut areas: Vec<(usize, f64, f64)> = Vec::new();
        for (index, range, dir) in visual_order(line) {
            let seg = &line.segs[index];
            let style = self.ts.style(seg.style).clone();
            let size = style.font_size();
            let y = baseline + style.rise * style.size;
            let part = &seg.text[range.clone()];
            let width = if range.len() == seg.text.len() {
                seg.width
            } else {
                self.ts.measure(part, seg.style)
            };
            if let Some(fill_color) = style.bg
                && seg.boxed.is_none()
            {
                let out = self.bg(pill_z);
                fill(
                    out,
                    fill_color,
                    cursor - 1.5,
                    baseline - 0.28 * size,
                    width + 3.0,
                    size * 1.12,
                );
            }
            let link_elem = style.link.and_then(|link| self.link_elem(link));
            let mark = link_elem.map_or(Mark::Content, Mark::Elem);
            match &seg.boxed {
                Some(SegBox::Image(image)) => {
                    let bottom = (baseline - 0.2 * size).max(top - lh);
                    let bottom = if bottom + image.height > top {
                        top - image.height
                    } else {
                        bottom
                    };
                    let parent = link_elem.unwrap_or_else(|| self.tags.top());
                    let rect = [cursor, bottom, cursor + width, bottom + image.height];
                    self.draw_image(image.index, rect, &image.alt, parent);
                }
                Some(SegBox::Math(piece)) => {
                    let parent = link_elem.unwrap_or_else(|| self.tags.top());
                    self.draw_formula(piece, (cursor, baseline), style.color, parent);
                }
                None => {
                    self.show_text(
                        mark,
                        part,
                        style.font(),
                        size,
                        style.color,
                        (cursor, y),
                        dir,
                    );
                    let thickness = (size * 0.06).max(0.5);
                    if style.underline {
                        let fg = self.fg(mark);
                        line_to(
                            fg,
                            style.color,
                            thickness,
                            cursor,
                            y - size * 0.12,
                            cursor + width,
                        );
                    }
                    if style.strike {
                        let fg = self.fg(mark);
                        line_to(
                            fg,
                            style.color,
                            thickness,
                            cursor,
                            y + size * 0.28,
                            cursor + width,
                        );
                    }
                }
            }
            if let Some(link) = style.link {
                match areas.last_mut() {
                    Some((last, _, end)) if *last == link && (*end - cursor).abs() < 0.01 => {
                        *end = cursor + width;
                    }
                    _ => areas.push((link, cursor, cursor + width)),
                }
            }
            cursor += width;
        }
        let dx = self.col_dx;
        for (link, start, end) in areas {
            let rect = [
                start + dx,
                baseline - 0.25 * base,
                end + dx,
                baseline + 0.85 * base,
            ];
            let elem = self.link_elem(link);
            self.link_areas.push((page, rect, link, elem));
        }
        for anchor in &line.anchors {
            self.anchors.entry(anchor.clone()).or_insert((page, top));
        }
        baseline
    }

    /// Draws formula `piece` with its origin at `(x, baseline)` as a
    /// `/Formula` element with the TeX source as alt text, as a child of
    /// `parent`. Inside artifact content, the formula makes no element.
    fn draw_formula(
        &mut self,
        piece: &MathPiece,
        (x, baseline): (f64, f64),
        color: Rgb,
        parent: usize,
    ) {
        let Some(formula) = self.formulas.get(piece.index) else {
            return;
        };
        let size = if formula.list.width > 0.0 {
            piece.width / formula.list.width
        } else {
            0.0
        };
        let mark = if self.tags.is_artifact() {
            Mark::Artifact
        } else {
            let elem = self.tags.create("Formula", parent);
            self.tags.set_alt(elem, &formula.tex);
            let dx = self.col_dx;
            self.tags.set_attributes(
                elem,
                format!(
                    "/O /Layout /Placement /{} /BBox [{} {} {} {}]",
                    if formula.display { "Block" } else { "Inline" },
                    Num(x + dx),
                    Num(baseline - piece.descent),
                    Num(x + dx + piece.width),
                    Num(baseline + piece.ascent)
                ),
            );
            Mark::Elem(elem)
        };
        let index = self.pages.len() - 1;
        let page = &mut self.pages[index];
        self.tags.mark(&mut page.fg, index, mark);
        math::draw(
            &formula.list,
            &mut self.ts.fonts,
            &mut page.fg,
            (x, baseline),
            size,
            color,
        );
    }

    /// Returns the `/Link` structure element of a link, and makes it on
    /// first use. Artifact content has no structure element.
    fn link_elem(&mut self, link: usize) -> Option<usize> {
        if self.tags.is_artifact() {
            return None;
        }
        if let Some(&elem) = self.link_elems.get(&link) {
            return Some(elem);
        }
        let elem = self.tags.create("Link", self.tags.top());
        self.link_elems.insert(link, elem);
        Some(elem)
    }

    /// Draws image `index` in the rectangle `[x1, y1, x2, y2]` as a
    /// `/Figure` element with alt text, as a child of `parent`. An image
    /// without alt text is decoration, so it is artifact content. Inside
    /// artifact content, such as a repeated table header, the image makes
    /// no element.
    fn draw_image(&mut self, index: usize, rect: [f64; 4], alt: &str, parent: usize) {
        let [x1, y1, x2, y2] = rect;
        let mark = if alt.is_empty() || self.tags.is_artifact() {
            Mark::Artifact
        } else {
            let figure = self.tags.create("Figure", parent);
            self.tags.set_alt(figure, alt);
            let dx = self.col_dx;
            self.tags.set_attributes(
                figure,
                format!(
                    "/O /Layout /Placement /Block /BBox [{} {} {} {}]",
                    Num(x1 + dx),
                    Num(y1),
                    Num(x2 + dx),
                    Num(y2)
                ),
            );
            Mark::Elem(figure)
        };
        let fg = self.fg(mark);
        let _ = writeln!(
            fg,
            "q {} 0 0 {} {} {} cm /Im{} Do Q",
            Num(x2 - x1),
            Num(y2 - y1),
            Num(x1),
            Num(y1),
            index + 1
        );
    }

    /// Places an image on its own line, centered, at most `w` wide. The
    /// image goes to a new page when it does not fit on the current page.
    /// An image taller than an empty page scales down to fit.
    fn block_image(&mut self, piece: &ImagePiece, x: f64, w: f64) -> Result<()> {
        self.flush_gap();
        if self.marker.is_some() {
            self.place_marker()?;
        }
        let frame_pad = self.frames.last().map_or(0.0, |frame| frame.kind.padding());
        let page_room = (self.top() - self.bottom() - 2.0 * frame_pad).max(1.0);
        let (mut iw, mut ih) = fit((piece.width, piece.height), w, page_room);
        self.ensure(ih)?;
        let room = self.y - self.bottom();
        if ih > room {
            (iw, ih) = fit((iw, ih), w, room.max(1.0));
        }
        let left = x + ((w - iw) / 2.0).max(0.0);
        let bottom = self.y - ih;
        let link = self.ts.style(piece.style).link;
        let link_elem = link.and_then(|link| self.link_elem(link));
        let parent = link_elem.unwrap_or_else(|| self.tags.top());
        self.draw_image(
            piece.index,
            [left, bottom, left + iw, self.y],
            &piece.alt,
            parent,
        );
        if let Some(link) = link {
            let page = self.page_index();
            let dx = self.col_dx;
            self.link_areas.push((
                page,
                [left + dx, bottom, left + iw + dx, self.y],
                link,
                link_elem,
            ));
        }
        self.y = bottom;
        self.gap(self.s.font_size * 0.3);
        self.check_size()
    }

    /// Places one line in the flow, with a page break first when needed.
    fn emit_line(
        &mut self,
        line: &Line,
        x: f64,
        w: f64,
        lh: f64,
        base: f64,
        align: Align,
    ) -> Result<()> {
        let (above, below) = line.math_extra(base);
        let (above, below) = (above.max(0.0), below.max(0.0));
        self.ensure(lh + above + below)?;
        let top = self.y - above;
        let baseline = self.draw_line(line, x, w, top, lh, base, align);
        if let Some(marker) = self.marker.take() {
            self.draw_marker(&marker, baseline);
        }
        self.y -= lh + above + below;
        self.check_size()
    }

    fn draw_marker(&mut self, marker: &Marker, baseline: f64) {
        let width = self.ts.measure(&marker.text, marker.style);
        let style = self.ts.style(marker.style).clone();
        self.show_text(
            Mark::Elem(marker.elem),
            &marker.text,
            style.font(),
            style.font_size(),
            style.color,
            (marker.right - width, baseline),
            Direction::Ltr,
        );
    }

    /// Draws a list marker that no text line took, at the current position.
    fn place_marker(&mut self) -> Result<()> {
        let Some(marker) = self.marker.take() else {
            return Ok(());
        };
        self.flush_gap();
        let lh = self.body_lh();
        self.ensure(lh)?;
        let base = self.s.font_size;
        let baseline = self.y - (lh - base) / 2.0 - 0.78 * base;
        self.draw_marker(&marker, baseline);
        Ok(())
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "one paragraph box needs each value"
    )]
    fn paragraph(
        &mut self,
        pieces: &[Piece],
        x: f64,
        w: f64,
        base: f64,
        lh: f64,
        align: Align,
        gap: f64,
    ) -> Result<()> {
        self.flush_gap();
        // An image that is too tall for a text line goes on its own line,
        // between the text before it and the text after it.
        let mut start = 0;
        for (index, piece) in pieces.iter().enumerate() {
            if let Piece::Image(image) = piece
                && image.height > image.inline_cap()
            {
                self.text_lines(&pieces[start..index], x, w, base, lh, align)?;
                self.block_image(image, x, w)?;
                start = index + 1;
            }
        }
        self.text_lines(&pieces[start..], x, w, base, lh, align)?;
        self.gap(gap);
        Ok(())
    }

    fn text_lines(
        &mut self,
        pieces: &[Piece],
        x: f64,
        w: f64,
        base: f64,
        lh: f64,
        align: Align,
    ) -> Result<()> {
        let lines = wrap(pieces, w, &mut self.ts);
        if lines.len() >= 2 {
            self.ensure(2.0 * lh)?;
        }
        for line in &lines {
            self.emit_line(line, x, w, lh, base, align)?;
        }
        Ok(())
    }

    fn anchor_here(&mut self, id: &str) {
        if !id.is_empty() {
            let place = (self.page_index(), self.y);
            self.anchors.entry(id.to_owned()).or_insert(place);
        }
    }

    // Blocks.

    fn title_block(&mut self, info: &DocInfo) -> Result<()> {
        let size = self.s.font_size;
        let (x, w) = self.content_box();
        let mut any = false;
        let mut part = |layout: &mut Self, text: &str, scale: f64, bold: bool, color: Rgb| {
            let mut style = layout.style(size * scale);
            style.bold = bold;
            style.color = color;
            let mut pieces = Vec::new();
            layout.words(&mut pieces, text, &style)?;
            any = true;
            layout.tagged("P", |layout| {
                layout.paragraph(
                    &pieces,
                    x,
                    w,
                    size * scale,
                    size * scale * 1.25,
                    Align::Center,
                    size * 0.35,
                )
            })
        };
        if let Some(title) = &info.title {
            part(self, title, 2.0, true, HEADING)?;
        }
        if let Some(subtitle) = &info.subtitle {
            part(self, subtitle, 1.3, false, MUTED)?;
        }
        if !info.authors.is_empty() {
            part(self, &info.authors.join(", "), 1.1, false, TEXT)?;
        }
        if let Some(date) = &info.date {
            part(self, date, 1.0, false, MUTED)?;
        }
        if any {
            self.gap(size * 1.8);
        }
        Ok(())
    }

    fn blocks(&mut self, blocks: &'d [Block], x: f64, w: f64, depth: usize) -> Result<()> {
        for block in blocks {
            self.block(block, x, w, depth)?;
        }
        Ok(())
    }

    fn block(&mut self, block: &'d Block, x: f64, w: f64, depth: usize) -> Result<()> {
        self.ctx.check_deadline()?;
        let size = self.s.font_size;
        let lh = self.body_lh();
        if depth > self.max_depth {
            let style = self.style(size);
            let mut pieces = Vec::new();
            self.words(
                &mut pieces,
                &stringify_blocks(slice::from_ref(block)),
                &style,
            )?;
            let gap = self.para_gap();
            return self.tagged("P", |layout| {
                layout.paragraph(&pieces, x, w, size, lh, Align::Left, gap)
            });
        }
        if self.marker.is_some() && !matches!(block, Block::Para(_) | Block::Plain(_)) {
            self.place_marker()?;
        }
        match block {
            Block::Plain(inlines) | Block::Para(inlines) => {
                let gap = if matches!(block, Block::Plain(_)) {
                    size * 0.25
                } else {
                    self.para_gap()
                };
                if let Some((attr, alt, target)) = single_image(inlines)
                    && self.figure_image(attr, alt, target, x, w, depth)?
                {
                    self.gap(gap);
                    return Ok(());
                }
                let style = self.style(size);
                self.tagged("P", |layout| {
                    let mut pieces = Vec::new();
                    layout.inlines(inlines, &style, 0, &mut pieces)?;
                    layout.paragraph(&pieces, x, w, size, lh, Align::Left, gap)
                })?;
            }
            Block::LineBlock(_) => {
                let style = self.style(size);
                self.tagged("P", |layout| {
                    let pieces = layout.flow(slice::from_ref(block), &style, depth)?;
                    let gap = layout.para_gap();
                    layout.paragraph(&pieces, x, w, size, lh, Align::Left, gap)
                })?;
            }
            Block::CodeBlock(b) => {
                let (_, text) = &**b;
                self.tagged("Code", |layout| layout.code_block(text, x, w))?;
            }
            Block::RawBlock(b) => {
                let (format, text) = &**b;
                self.raw_block(&format.0, text, x, w)?
            }
            Block::BlockQuote(children) => {
                self.tagged("BlockQuote", |layout| {
                    layout.begin_frame(FrameKind::Quote, x, w, 2.0 * lh)?;
                    let (cx, cw) = indent(x, w, 14.0);
                    layout.blocks(children, cx, cw, depth + 1)?;
                    layout.end_frame();
                    Ok(())
                })?;
            }
            Block::OrderedList(b) => {
                let (attributes, items) = &**b;
                let markers = ordered_markers(attributes, items.len());
                self.list(items, markers, x, w, depth)?;
            }
            Block::BulletList(items) => {
                let bullet = if self.list_depth.is_multiple_of(2) {
                    "\u{2022}"
                } else {
                    "\u{2013}"
                };
                let markers = vec![bullet.to_owned(); items.len()];
                self.list(items, markers, x, w, depth)?;
            }
            Block::DefinitionList(items) => {
                self.tags.begin("L");
                for (term, definitions) in items {
                    self.tags.begin("LI");
                    let mut style = self.style(size);
                    style.bold = true;
                    self.tagged("Lbl", |layout| {
                        let mut pieces = Vec::new();
                        layout.inlines(term, &style, 0, &mut pieces)?;
                        layout.paragraph(&pieces, x, w, size, lh, Align::Left, size * 0.2)
                    })?;
                    let (cx, cw) = indent(x, w, 18.0);
                    self.tagged("LBody", |layout| {
                        for definition in definitions {
                            layout.blocks(definition, cx, cw, depth + 1)?;
                        }
                        Ok(())
                    })?;
                    self.tags.end();
                    let gap = self.para_gap();
                    self.gap(gap);
                }
                self.tags.end();
            }
            Block::Header(b) => {
                let (level, attr, inlines) = &**b;
                self.heading(*level, attr, inlines, x, w)?
            }
            Block::HorizontalRule => {
                self.flush_gap();
                self.ensure(size)?;
                self.y -= size * 0.5;
                let y = self.y;
                line_to(self.fg(Mark::Artifact), RULE, 0.6, x, y, x + w);
                self.y -= size * 0.5;
                let gap = self.para_gap();
                self.gap(gap);
            }
            Block::Table(table) => {
                self.tagged("Table", |layout| layout.table(table, x, w, depth))?
            }
            Block::Figure(b) => {
                let (attr, caption, children) = &**b;
                self.flush_gap();
                self.anchor_here(&attr.id);
                self.tagged("Div", |layout| {
                    layout.blocks(children, x, w, depth + 1)?;
                    if !caption.long.is_empty() {
                        layout.caption(&caption.long, x, w, depth)?;
                    }
                    Ok(())
                })?;
            }
            Block::Div(b) => {
                let (attr, children) = &**b;
                self.div(attr, children, x, w, depth)?
            }
        }
        Ok(())
    }

    /// Draws caption blocks as a `/Caption` element.
    fn caption(&mut self, blocks: &'d [Block], x: f64, w: f64, depth: usize) -> Result<()> {
        self.mods.push(Mod::Caption);
        let result = self.tagged("Caption", |layout| layout.blocks(blocks, x, w, depth + 1));
        self.mods.pop();
        result
    }

    /// Draws a paragraph that holds only an image as a figure. A title that
    /// starts with `fig:` makes the alt text a caption. Returns `false` when
    /// the image does not load, so the paragraph shows the alt text.
    fn figure_image(
        &mut self,
        attr: &Attr,
        alt: &'d [Inline],
        target: &Target,
        x: f64,
        w: f64,
        depth: usize,
    ) -> Result<bool> {
        let alt_text = image_alt(alt, &target.title);
        let style = self.style(self.s.font_size);
        let Some(piece) = self.image_piece(attr, &alt_text, &target.url, &style)? else {
            return Ok(false);
        };
        self.flush_gap();
        self.anchor_here(&attr.id);
        self.block_image(&piece, x, w)?;
        if target.title.starts_with("fig:") && !alt.is_empty() {
            self.flush_gap();
            self.mods.push(Mod::Caption);
            let result = self.tagged("Caption", |layout| {
                let style = layout.style(layout.s.font_size);
                let mut pieces = Vec::new();
                layout.inlines(alt, &style, depth + 1, &mut pieces)?;
                let (size, lh) = (layout.s.font_size, layout.body_lh());
                let gap = layout.para_gap();
                layout.paragraph(&pieces, x, w, size, lh, Align::Center, gap)
            });
            self.mods.pop();
            result?;
        }
        Ok(true)
    }

    fn heading(
        &mut self,
        level: i64,
        attr: &Attr,
        inlines: &'d [Inline],
        x: f64,
        w: f64,
    ) -> Result<()> {
        let index = usize::try_from(level.clamp(1, 6)).unwrap_or(1) - 1;
        let heading = self.s.headings[index].clone();
        let size = heading.size;
        let lh = size * heading.line_height;
        if index < self.s.heading_break && !self.at_top() {
            self.new_page()?;
            self.pending_gap = 0.0;
        }
        self.gap(heading.before);
        self.flush_gap();
        let mut style = self.style(size);
        style.bold = true;
        style.color = heading.color;
        style.mono = heading.mono;
        let mut pieces = Vec::new();
        self.inlines(inlines, &style, 0, &mut pieces)?;
        let lines = wrap(&pieces, w, &mut self.ts);
        // Keep the heading with at least two lines of the next block.
        let keep = lines.len() as f64 * lh + 2.5 * self.body_lh();
        self.ensure(keep)?;
        let page = self.page_index();
        let top = self.y;
        let title = stringify(inlines);
        let title = title.split_whitespace().collect::<Vec<_>>().join(" ");
        if !title.is_empty() {
            self.outlines.push(Outline {
                level: index + 1,
                title,
                page,
                y: top,
            });
        }
        self.anchor_here(&attr.id);
        const TAGS: [&str; 6] = ["H1", "H2", "H3", "H4", "H5", "H6"];
        self.tagged(TAGS[index], |layout| {
            for line in &lines {
                layout.emit_line(line, x, w, lh, size, Align::Left)?;
            }
            Ok(())
        })?;
        self.gap(heading.after);
        Ok(())
    }

    fn code_block(&mut self, text: &str, x: f64, w: f64) -> Result<()> {
        let size = self.s.font_size * 0.86;
        let lh = size * 1.38;
        let pad = FrameKind::Code.padding();
        self.begin_frame(FrameKind::Code, x, w, 2.0 * pad + lh)?;
        let inner_x = x + pad + 2.0;
        let inner_w = w - 2.0 * (pad + 2.0);
        let mut style = self.style(size);
        style.mono = true;
        if self.mods.is_empty() {
            style.color = CODE_TEXT;
        }
        let char_width = self.ts.fonts.measure(" ", Font::Mono) * size;
        let per_line = ((inner_w / char_width.max(0.01)).floor() as usize).max(1);
        let id = self.ts.intern(&style)?;
        for raw in text.split('\n') {
            let chars: Vec<char> = raw
                .trim_end_matches('\r')
                .replace('\t', "    ")
                .chars()
                .filter(|c| !c.is_control())
                .collect();
            if chars.is_empty() {
                self.emit_line(&Line::default(), inner_x, inner_w, lh, size, Align::Left)?;
                continue;
            }
            for chunk in chars.chunks(per_line) {
                let mut line = Line::default();
                line.push(Seg::text(chunk.iter().collect(), id, &mut self.ts));
                self.emit_line(&line, inner_x, inner_w, lh, size, Align::Left)?;
            }
        }
        self.end_frame();
        Ok(())
    }

    fn raw_block(&mut self, format: &str, text: &str, x: f64, w: f64) -> Result<()> {
        if inline_html::is_html(format) {
            let trimmed = text.trim_start();
            if !trimmed.starts_with("<!--") && !trimmed.to_ascii_lowercase().starts_with("<style") {
                let names = inline_html::tag_names(text);
                if names.is_empty() {
                    self.html_ignored.insert("html".into());
                }
                self.html_ignored.extend(names);
            }
            return Ok(());
        }
        if !latex_boundary::is_latex(format) {
            return Ok(());
        }
        let items = latex_boundary::parse(text, self.s.font_size);
        let unsupported = items.iter().any(|item| match item {
            Tex::Env { .. } | Tex::Unknown(_) => true,
            Tex::Package { name, .. } => !latex_boundary::is_supported_package(name),
            _ => false,
        });
        if unsupported && self.s.fallback == PdfFallbackMode::Fragment {
            match self.fragment(text, x, w)? {
                None => return Ok(()),
                Some(reason) => self.ctx.emit_diagnostic(
                    Diagnostic::warning(
                        "W_PDF_FRAGMENT_FAILED",
                        format!(
                            "The raw LaTeX fragment did not compile, so the PDF skips it: {reason}."
                        ),
                    )
                    .with_help(
                        "Install lualatex, xelatex or pdflatex, or fix the LaTeX of the fragment.",
                    ),
                ),
            }
        }
        let mut unknown = Vec::new();
        let mut pieces = Vec::new();
        let base = self.style(self.s.font_size);
        for item in items {
            match item {
                Tex::Run(run) => {
                    let mut style = base.clone();
                    style.bold = run.bold;
                    style.italic = run.italic;
                    style.mono = run.mono;
                    self.words(&mut pieces, &run.text, &style)?;
                }
                Tex::Break => pieces.push(Piece::Break),
                Tex::PageBreak | Tex::VSpace(_) => {
                    self.raw_text(&mut pieces, x, w)?;
                    match item {
                        Tex::PageBreak => {
                            if !self.at_top() {
                                self.new_page()?;
                            }
                            self.pending_gap = 0.0;
                        }
                        Tex::VSpace(points) => {
                            self.flush_gap();
                            if !self.at_top() {
                                self.y -= points.min(self.y - self.bottom()).max(0.0);
                            }
                        }
                        _ => {}
                    }
                }
                Tex::Package { name, .. } => {
                    if !latex_boundary::is_supported_package(&name) {
                        self.ctx.emit_diagnostic(
                            Diagnostic::warning(
                                "W_PDF_LATEX_PACKAGE_UNSUPPORTED",
                                format!("The embedded PDF engine does not support the LaTeX package {name} and skips it."),
                            )
                            .with_help("Use --pdf-fallback=fragment or an external engine, for example --pdf-engine=lualatex."),
                        );
                    }
                }
                Tex::Define { .. } => {}
                Tex::Env { name, .. } => unknown.push(format!("begin{{{name}}}")),
                Tex::Unknown(name) => unknown.push(name),
            }
        }
        self.raw_text(&mut pieces, x, w)?;
        self.unsupported_latex(unknown);
        Ok(())
    }

    /// Draws the text of raw LaTeX as a paragraph.
    fn raw_text(&mut self, pieces: &mut Vec<Piece>, x: f64, w: f64) -> Result<()> {
        if !pieces.iter().any(|piece| matches!(piece, Piece::Text(..))) {
            pieces.clear();
            return Ok(());
        }
        let pieces = std::mem::take(pieces);
        let (size, lh, gap) = (self.s.font_size, self.body_lh(), self.para_gap());
        self.tagged("P", |layout| {
            layout.paragraph(&pieces, x, w, size, lh, Align::Left, gap)
        })
    }

    /// Compiles raw LaTeX as a standalone fragment and places its first
    /// page as a vector figure. Returns the reason when it fails.
    fn fragment(&mut self, source: &str, x: f64, w: f64) -> Result<Option<String>> {
        self.ctx.check_deadline()?;
        let preamble = self.s.preamble.clone();
        let pdf = match latex_boundary::compile_fragment(self.ctx, &preamble, source) {
            Ok(pdf) => pdf,
            Err(reason) => return Ok(Some(reason)),
        };
        let limit = usize::try_from(self.ctx.limits.max_resource_size).unwrap_or(usize::MAX);
        let page = match page_import::import_first_page(&pdf, 20_000, limit) {
            Ok(page) => page,
            Err(reason) => return Ok(Some(format!("the fragment PDF does not import: {reason}"))),
        };
        let [x1, y1, x2, y2] = page.bbox;
        let natural = (x2 - x1, y2 - y1);
        let Some(index) = self.images.add_form(Form::Page(page), natural) else {
            return Ok(Some("the document has too many images".into()));
        };
        let style = self.style(self.s.font_size);
        let alt: String = source.trim().chars().take(1000).collect();
        let piece = ImagePiece {
            index,
            width: natural.0,
            height: natural.1,
            alt,
            style: self.ts.intern(&style)?,
            size: style.font_size(),
        };
        self.tagged("Div", |layout| layout.block_image(&piece, x, w))?;
        let gap = self.para_gap();
        self.gap(gap);
        Ok(None)
    }

    fn list(
        &mut self,
        items: &'d [Vec<Block>],
        markers: Vec<String>,
        x: f64,
        w: f64,
        depth: usize,
    ) -> Result<()> {
        let style = self.style(self.s.font_size);
        let id = self.ts.intern(&style)?;
        let widest = markers
            .iter()
            .map(|marker| self.ts.measure(marker, id))
            .fold(0.0, f64::max);
        let (cx, cw) = indent(x, w, (widest + 8.0).max(18.0));
        let tight = items
            .iter()
            .all(|item| !matches!(item.first(), Some(Block::Para(_))));
        let item_gap = if tight {
            self.s.font_size * 0.25
        } else {
            self.para_gap()
        };
        self.list_depth += 1;
        self.tags.begin("L");
        for (item, marker) in items.iter().zip(markers) {
            let list_item = self.tags.begin("LI");
            self.marker = Some(Marker {
                text: marker,
                style: id,
                right: cx - 6.0,
                elem: self.tags.create("Lbl", list_item),
            });
            self.tagged("LBody", |layout| layout.blocks(item, cx, cw, depth + 1))?;
            if self.marker.is_some() {
                self.place_marker()?;
                self.y -= self.body_lh();
            }
            self.tags.end();
            self.gap(item_gap);
        }
        self.tags.end();
        self.list_depth -= 1;
        let gap = self.para_gap();
        self.gap(gap);
        Ok(())
    }

    fn div(
        &mut self,
        attr: &Attr,
        children: &'d [Block],
        x: f64,
        w: f64,
        depth: usize,
    ) -> Result<()> {
        if let Some(callout) = Callout::from_block(&Block::div(attr.clone(), Vec::new())) {
            return self.callout(&callout, children, x, w, depth);
        }
        self.flush_gap();
        self.anchor_here(&attr.id);
        let change = if attr.classes.iter().any(|class| class == INSERTION_CLASS) {
            Some(Mod::Inserted)
        } else if attr.classes.iter().any(|class| class == DELETION_CLASS) {
            Some(Mod::Deleted)
        } else {
            None
        };
        if let Some(change) = change {
            self.mods.push(change);
        }
        let result = self.blocks(children, x, w, depth + 1);
        if change.is_some() {
            self.mods.pop();
        }
        result
    }

    fn callout(
        &mut self,
        callout: &Callout,
        children: &'d [Block],
        x: f64,
        w: f64,
        depth: usize,
    ) -> Result<()> {
        self.tagged("Div", |layout| {
            layout.callout_body(callout, children, x, w, depth)
        })
    }

    fn callout_body(
        &mut self,
        callout: &Callout,
        children: &'d [Block],
        x: f64,
        w: f64,
        depth: usize,
    ) -> Result<()> {
        let (accent, tint) = callout_colors(&callout.kind);
        let size = self.s.font_size;
        let lh = self.body_lh();
        let pad = FrameKind::Callout { accent, fill: tint }.padding();
        self.begin_frame(
            FrameKind::Callout { accent, fill: tint },
            x,
            w,
            2.0 * pad + 2.0 * lh,
        )?;
        self.anchor_here(&callout.id);
        let (cx, cw) = if w - 20.0 >= MIN_WIDTH {
            (x + 12.0, w - 20.0)
        } else {
            (x, w)
        };
        let title = callout
            .title
            .clone()
            .unwrap_or_else(|| callout.kind.title().into());
        let mut style = self.style(size);
        style.bold = true;
        style.color = accent;
        let mut pieces = Vec::new();
        self.words(&mut pieces, &title, &style)?;
        self.tagged("P", |layout| {
            layout.paragraph(&pieces, cx, cw, size, lh, Align::Left, size * 0.3)
        })?;
        self.blocks(children, cx, cw, depth + 1)?;
        self.end_frame();
        Ok(())
    }

    fn table(&mut self, table: &'d Table, x: f64, w: f64, depth: usize) -> Result<()> {
        self.flush_gap();
        self.anchor_here(&table.attr.id);
        if !table.caption.long.is_empty() {
            self.caption(&table.caption.long, x, w, depth)?;
            self.flush_gap();
        }
        let size = self.s.font_size * 0.9;
        let lh = size * 1.35;
        let pad = 4.0;

        let mut rows: Vec<(&'d Row, bool)> = Vec::new();
        rows.extend(table.head.rows.iter().map(|row| (row, true)));
        for body in &table.bodies {
            rows.extend(body.head.iter().map(|row| (row, true)));
            rows.extend(body.body.iter().map(|row| (row, false)));
        }
        rows.extend(table.foot.rows.iter().map(|row| (row, false)));
        let row_width = |row: &Row| -> usize {
            row.cells
                .iter()
                .map(|cell| usize::try_from(cell.col_span.max(1)).unwrap_or(1))
                .sum()
        };
        let columns = rows
            .iter()
            .map(|(row, _)| row_width(row))
            .chain([table.col_specs.len()])
            .max()
            .unwrap_or(0)
            .min(64);
        if columns == 0 {
            return Ok(());
        }

        // Flatten each cell and measure the columns.
        let mut flows: Vec<Vec<CellFlow>> = Vec::new();
        let mut natural = vec![0.0f64; columns];
        let mut minimum = vec![0.0f64; columns];
        for (row, header) in &rows {
            self.ctx.check_deadline()?;
            let mut style = self.style(size);
            style.bold = *header;
            let mut col = 0;
            let mut cells = Vec::new();
            for cell in &row.cells {
                if col >= columns {
                    break;
                }
                let span = usize::try_from(cell.col_span.max(1))
                    .unwrap_or(1)
                    .min(columns - col);
                let align = match cell.align {
                    Alignment::AlignDefault => table
                        .col_specs
                        .get(col)
                        .map_or(Align::Left, |spec| Align::from_alignment(&spec.align)),
                    ref other => Align::from_alignment(other),
                };
                let pieces = self.flow(&cell.content, &style, depth)?;
                if span == 1 {
                    let lines = wrap(&pieces, f64::INFINITY, &mut self.ts);
                    let wide = lines.iter().map(|line| line.width).fold(0.0, f64::max);
                    natural[col] = natural[col].max(wide);
                    minimum[col] = minimum[col].max(widest_word(&pieces, &mut self.ts));
                }
                cells.push((col, span, align, pieces));
                col += span;
            }
            flows.push(cells);
        }
        let widths = column_widths(table, &natural, &minimum, w, 2.0 * pad);
        let mut lefts = Vec::with_capacity(columns);
        let mut left = x;
        for width in &widths {
            lefts.push(left);
            left += width;
        }

        let mut layouts: Vec<RowLayout> = Vec::with_capacity(flows.len());
        for (cells, (_, header)) in flows.into_iter().zip(&rows) {
            let row_elem = self.tags.create("TR", self.tags.top());
            let mut cell_layouts = Vec::with_capacity(cells.len());
            for (col, span, align, pieces) in cells {
                let width: f64 = widths[col..col + span].iter().sum();
                let elem = self
                    .tags
                    .create(if *header { "TH" } else { "TD" }, row_elem);
                let mut attributes = String::from("/O /Table");
                if *header {
                    attributes.push_str(" /Scope /Column");
                }
                if span > 1 {
                    let _ = write!(attributes, " /ColSpan {span}");
                }
                if *header || span > 1 {
                    self.tags.set_attributes(elem, attributes);
                }
                cell_layouts.push(CellLayout {
                    col,
                    span,
                    align,
                    lines: wrap(&pieces, (width - 2.0 * pad).max(1.0), &mut self.ts),
                    elem,
                });
            }
            layouts.push(RowLayout {
                header: *header,
                cells: cell_layouts,
            });
        }
        let head_count = table.head.rows.len().min(layouts.len());
        // Repeat the header rows only when a body line still fits below them
        // on a fresh page. Otherwise body rows draw below the bottom margin.
        let head_height: f64 = layouts[..head_count]
            .iter()
            .map(|row| {
                let lines = row.cells.iter().map(|cell| cell.lines.len()).max();
                lines.unwrap_or(0).max(1) as f64 * lh + 2.0 * pad
            })
            .sum();
        let frame_pad = self.frames.last().map_or(0.0, |frame| frame.kind.padding());
        let page_room = self.top() - self.bottom() - frame_pad;
        let repeat_count = if page_room - head_height >= lh + 2.0 * pad {
            head_count
        } else {
            0
        };
        let geometry = TableGeometry {
            lefts: &lefts,
            widths: &widths,
            size,
            lh,
            pad,
        };
        for (index, row) in layouts.iter().enumerate() {
            self.ctx.check_deadline()?;
            let repeat = if index >= head_count {
                &layouts[..repeat_count]
            } else {
                &[]
            };
            self.table_row(row, &geometry, repeat)?;
        }
        let gap = self.para_gap();
        self.gap(gap);
        Ok(())
    }

    /// Draws one table row. A row that does not fit goes to the next page,
    /// and a row taller than a page splits between pages. After each page
    /// break, the header rows in `repeat` draw again.
    fn table_row(
        &mut self,
        row: &RowLayout,
        geometry: &TableGeometry<'_>,
        repeat: &[RowLayout],
    ) -> Result<()> {
        let lh = geometry.lh;
        let pad = geometry.pad;
        let total = row
            .cells
            .iter()
            .map(|cell| cell.lines.len())
            .max()
            .unwrap_or(0)
            .max(1);
        let page_lines = ((self.top() - self.bottom() - 2.0 * pad) / lh).floor();
        let mut start = 0;
        // After a page break, the row draws at least one line, so the loop
        // always ends.
        let mut fresh = false;
        loop {
            let fit = ((self.y - self.bottom() - 2.0 * pad) / lh).floor();
            let remaining = total - start;
            if remaining as f64 <= fit {
                return self.table_segment(row, geometry, start, total);
            }
            let whole_row_fits_on_new_page = start == 0 && remaining as f64 <= page_lines;
            if !fresh && !self.at_top() && (fit < 1.0 || whole_row_fits_on_new_page) {
                self.table_break(geometry, repeat)?;
                fresh = true;
                continue;
            }
            let count = (fit.max(1.0) as usize).min(remaining);
            self.table_segment(row, geometry, start, start + count)?;
            start += count;
            if start >= total {
                return Ok(());
            }
            self.table_break(geometry, repeat)?;
            fresh = true;
        }
    }

    /// Starts a new page and draws the header rows again. The repeated
    /// rows are artifact content, as the first copy is the document content.
    fn table_break(&mut self, geometry: &TableGeometry<'_>, repeat: &[RowLayout]) -> Result<()> {
        self.new_page()?;
        self.tags.begin_artifact();
        let result = repeat
            .iter()
            .try_for_each(|header| self.table_row(header, geometry, &[]));
        self.tags.end_artifact();
        result
    }

    fn table_segment(
        &mut self,
        row: &RowLayout,
        geometry: &TableGeometry<'_>,
        from: usize,
        to: usize,
    ) -> Result<()> {
        let TableGeometry {
            lefts,
            widths,
            size,
            lh,
            pad,
        } = *geometry;
        let height = (to - from) as f64 * lh + 2.0 * pad;
        let top = self.y;
        let total_width: f64 = widths.iter().sum();
        if row.header {
            let z = self.frames.len() + 1;
            let out = self.bg(z);
            fill(out, TABLE_HEAD, lefts[0], top - height, total_width, height);
        }
        let mut grid = String::new();
        for cell in &row.cells {
            let cell_x = lefts[cell.col];
            let cell_w: f64 = widths[cell.col..cell.col + cell.span].iter().sum();
            let end = to.min(cell.lines.len());
            self.tags.push(cell.elem);
            for (offset, line) in cell.lines[from.min(end)..end].iter().enumerate() {
                let line_top = top - pad - offset as f64 * lh;
                self.draw_line(
                    line,
                    cell_x + pad,
                    cell_w - 2.0 * pad,
                    line_top,
                    lh,
                    size,
                    cell.align,
                );
            }
            self.tags.end();
            stroke_rect(&mut grid, GRID, cell_x, top - height, cell_w, height);
        }
        self.fg(Mark::Artifact).push_str(&grid);
        self.y -= height;
        self.check_size()
    }

    fn endnotes(&mut self) -> Result<()> {
        if self.notes.is_empty() {
            return Ok(());
        }
        let size = self.s.font_size;
        let lh = self.body_lh();
        let (x, w) = self.content_box();
        self.gap(size * 1.2);
        self.flush_gap();
        self.ensure(3.0 * lh)?;
        let y = self.y;
        line_to(self.fg(Mark::Artifact), RULE, 0.6, x, y, x + w * 0.3);
        self.y -= size * 0.6;
        let mut style = self.style(size);
        style.bold = true;
        let mut pieces = Vec::new();
        self.words(&mut pieces, "Notes", &style)?;
        self.tagged("P", |layout| {
            layout.paragraph(&pieces, x, w, size, lh, Align::Left, size * 0.4)
        })?;
        let (cx, cw) = indent(x, w, 22.0);
        let mut index = 0;
        while index < self.notes.len() {
            let blocks = self.notes[index];
            self.flush_gap();
            self.ensure(lh)?;
            if self.note_anchors.len() <= index {
                self.note_anchors.resize(index + 1, None);
            }
            self.note_anchors[index] = Some((self.page_index(), self.y));
            let note = self.tags.begin("Note");
            let style = self.style(size);
            self.marker = Some(Marker {
                text: format!("{}.", index + 1),
                style: self.ts.intern(&style)?,
                right: cx - 6.0,
                elem: self.tags.create("Lbl", note),
            });
            self.blocks(blocks, cx, cw, 1)?;
            if self.marker.is_some() {
                self.place_marker()?;
                self.y -= lh;
            }
            self.tags.end();
            self.gap(size * 0.3);
            index += 1;
        }
        Ok(())
    }

    /// Gives the warnings of the fonts and of the raw HTML.
    fn report(&mut self) {
        self.ts.fonts.report(self.ctx);
        if !self.html_ignored.is_empty() {
            let shown: Vec<String> = self
                .html_ignored
                .iter()
                .take(MAX_SHOWN_TAGS)
                .map(|name| format!("<{name}>"))
                .collect();
            let more = if self.html_ignored.len() > MAX_SHOWN_TAGS {
                ", ..."
            } else {
                ""
            };
            self.ctx.emit_diagnostic(
                Diagnostic::warning(
                    "W_PDF_RAW_HTML_IGNORED",
                    format!(
                        "The embedded PDF engine does not show this raw HTML: {}{more}.",
                        shown.join(", ")
                    ),
                )
                .with_help("Use Markdown, or the supported inline tags such as <sup>, <sub>, <mark> and <span style>."),
            );
        }
    }

    /// Writes the page number, the header and the footer of a page.
    fn decorations(&mut self, index: usize, count: usize) -> String {
        let mut out = String::new();
        let size = (self.s.font_size * 0.8).max(6.0);
        let footer_y = (self.s.margin * 0.5 - size * 0.3).max(4.0);
        let header_y = self.s.height - (self.s.margin * 0.5).max(size + 4.0);
        let page = (index + 1).to_string();
        let mut header: Vec<(String, Align)> = Vec::new();
        let mut footer: Vec<(String, Align)> = Vec::new();
        if self.s.page_numbers {
            footer.push((page.clone(), Align::Center));
        }
        for (texts, items) in [(&self.s.header, &mut header), (&self.s.footer, &mut footer)] {
            for (text, align) in texts.iter().zip([Align::Left, Align::Right]) {
                if let Some(text) = text {
                    let text = text
                        .replace("{page}", &page)
                        .replace("{pages}", &count.to_string());
                    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
                    if !text.is_empty() {
                        items.push((text, align));
                    }
                }
            }
        }
        for (items, kind, y) in [(header, "Header", header_y), (footer, "Footer", footer_y)] {
            if items.is_empty() {
                continue;
            }
            let _ = writeln!(out, "/Artifact <</Type /Pagination /Subtype /{kind}>> BDC");
            for (text, align) in items {
                let width = self.ts.fonts.measure(&text, Font::Regular) * size;
                let x = match align {
                    Align::Left => self.s.margin,
                    Align::Center => (self.s.width - width) / 2.0,
                    Align::Right => self.s.width - self.s.margin - width,
                };
                let dir = if text.chars().any(is_rtl) {
                    Direction::Rtl
                } else {
                    Direction::Ltr
                };
                self.ts.fonts.show(
                    &mut out,
                    &text,
                    Font::Regular,
                    size,
                    MUTED,
                    (x, y),
                    dir,
                    1.0,
                );
            }
            out.push_str("EMC\n");
        }
        out
    }

    fn finish(mut self) -> Result<Rendered> {
        let last = self.page_index();
        self.tags.set_offset(&mut self.pages[last].fg, 0.0);
        self.track_size(last)?;
        let count = self.pages.len();
        let mut pages = Vec::with_capacity(count);
        for (index, mut page) in std::mem::take(&mut self.pages).into_iter().enumerate() {
            page.bg.sort_by_key(|(z, _, _)| *z);
            let mut content = String::with_capacity(page.len() + 160);
            if page.bg.iter().any(|(_, _, ops)| !ops.is_empty()) {
                content.push_str("/Artifact BMC\n");
                for (_, dx, ops) in &page.bg {
                    if ops.is_empty() {
                        continue;
                    }
                    if *dx != 0.0 {
                        let _ = writeln!(content, "q 1 0 0 1 {} 0 cm", Num(*dx));
                        content.push_str(ops);
                        content.push_str("Q\n");
                    } else {
                        content.push_str(ops);
                    }
                }
                content.push_str("EMC\n");
            }
            content.push_str(&page.fg);
            content.push_str(&self.decorations(index, count));
            pages.push(content);
        }
        let mut images = std::mem::take(&mut self.images).into_images();
        for image in &mut images {
            if let Some(Form::Svg(scene)) = &image.form {
                let mut ops = String::new();
                let gstates =
                    emit_pdf_with_gstates(scene, &mut ops, Some(&mut SvgText(&mut self.ts.fonts)));
                let (width, height) = (scene.width, scene.height);
                image.form = Some(Form::Vector {
                    ops,
                    width,
                    height,
                    gstates,
                });
            }
        }
        let mut annots = Vec::new();
        for (page, rect, link, elem) in self.link_areas {
            let dest = |(page, y): (usize, f64)| Action::Dest { page, y };
            let action = match &self.links[link].target {
                LinkTarget::Uri(uri) => Some(Action::Uri(uri.clone())),
                LinkTarget::Anchor(id) => self.anchors.get(id).copied().map(dest),
                LinkTarget::Note(index) => {
                    self.note_anchors.get(*index).copied().flatten().map(dest)
                }
            };
            let Some(action) = action else {
                // The target is not in the document, so the PDF has no
                // annotation. A `/Link` element needs one, so the element
                // becomes a `/Span`.
                if let Some(elem) = elem {
                    self.tags.retag(elem, "Span");
                }
                continue;
            };
            if let Some(elem) = elem {
                self.tags.add_annot(elem, annots.len());
            }
            annots.push(Annot {
                page,
                rect,
                action,
                contents: self.links[link].text.clone(),
                elem,
            });
        }
        Ok(Rendered {
            width: self.s.width,
            height: self.s.height,
            pages,
            annots,
            outlines: self.outlines,
            images,
            tree: self.tags.finish(count),
            fonts: self.ts.fonts,
        })
    }
}

#[derive(Clone, Copy)]
struct TableGeometry<'a> {
    lefts: &'a [f64],
    widths: &'a [f64],
    size: f64,
    lh: f64,
    pad: f64,
}

/// Returns the alt text of an image, or its title when the alt text is
/// empty.
fn image_alt(alt: &[Inline], title: &str) -> String {
    let text = stringify(alt);
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if !text.is_empty() {
        return text;
    }
    let title = title.strip_prefix("fig:").unwrap_or(title);
    title.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Returns the image of a paragraph that holds one image and nothing else
/// but spaces.
fn single_image(inlines: &[Inline]) -> Option<(&Attr, &[Inline], &Target)> {
    let mut found = None;
    for inline in inlines {
        match inline {
            Inline::Space | Inline::SoftBreak => {}
            Inline::Image(b) if found.is_none() => {
                let (attr, alt, target) = &**b;
                found = Some((attr, alt.as_slice(), target));
            }
            _ => return None,
        }
    }
    found
}

/// Splits text into word and space pieces. A word with a line break
/// opportunity of UAX #14 inside, such as after a hyphen or between two CJK
/// characters, gets a [`Piece::Soft`] there.
fn push_words(out: &mut Vec<Piece>, text: &str, id: StyleId, caps: bool) {
    let mut first = true;
    for word in text.split([' ', '\t', '\n', '\r']) {
        if !first {
            out.push(Piece::Space(id));
        }
        first = false;
        if word.is_empty() {
            continue;
        }
        let word: Cow<'_, str> = if caps {
            Cow::Owned(word.to_uppercase())
        } else {
            Cow::Borrowed(word)
        };
        let mut start = 0;
        if !word.is_ascii() || word.contains(['-', '/']) {
            for opportunity in line_break_opportunities(&word) {
                if opportunity.offset > start && opportunity.offset < word.len() {
                    out.push(Piece::Text(word[start..opportunity.offset].to_owned(), id));
                    out.push(Piece::Soft);
                    start = opportunity.offset;
                }
            }
        }
        out.push(Piece::Text(word[start..].to_owned(), id));
    }
}

/// Returns a short form of a formula for a message.
fn short(tex: &str) -> String {
    let tex = tex.split_whitespace().collect::<Vec<_>>().join(" ");
    if tex.chars().count() > 60 {
        let start: String = tex.chars().take(57).collect();
        format!("`{start}...`")
    } else {
        format!("`{tex}`")
    }
}

/// Applies the style change of a supported HTML tag.
fn apply_tag(tag: &Tag, style: &mut RunStyle) {
    match tag {
        Tag::Sup => {
            style.rise += 0.33 * style.scale;
            style.scale *= 0.7;
        }
        Tag::Sub => {
            style.rise -= 0.15 * style.scale;
            style.scale *= 0.7;
        }
        Tag::Underline => style.underline = true,
        Tag::Bold => style.bold = true,
        Tag::Italic => style.italic = !style.italic,
        Tag::Strike => style.strike = true,
        Tag::Span(attr) => apply_classes(attr, style),
    }
}

fn apply_classes(attr: &Attr, style: &mut RunStyle) {
    for class in &attr.classes {
        match class.as_str() {
            INSERTION_CLASS => {
                style.color = INSERTED;
                style.underline = true;
            }
            DELETION_CLASS => {
                style.color = DELETED;
                style.strike = true;
            }
            "smallcaps" => style.caps = true,
            "underline" | "ul" => style.underline = true,
            "mark" => style.bg = Some(MARK),
            "small" => style.scale *= 0.85,
            "kbd" => {
                style.mono = true;
                style.bg = Some(PILL);
                style.scale *= 0.92;
            }
            _ => {}
        }
    }
    if let Some((_, value)) = attr.attributes.iter().find(|(key, _)| key == "style") {
        let css = css::inline_style(value);
        if let Some(color) = css.color {
            style.color = color;
        }
        if css.background.is_some() {
            style.bg = css.background;
        }
        if let Some(bold) = css.bold {
            style.bold = bold;
        }
        if let Some(italic) = css.italic {
            style.italic = italic;
        }
        if let Some(mono) = css.mono {
            style.mono = mono;
        }
        style.underline |= css.underline;
        style.strike |= css.strike;
    }
}

/// Returns the target of a link, or `None` for a link that the PDF must not
/// open, such as `javascript:`.
fn link_target(url: &str) -> Option<LinkTarget> {
    let url = url.trim();
    if let Some(id) = url.strip_prefix('#') {
        return (!id.is_empty()).then(|| LinkTarget::Anchor(id.to_owned()));
    }
    let scheme: String = url
        .chars()
        .filter(|c| !c.is_whitespace() && !c.is_control())
        .take(8)
        .collect::<String>()
        .to_ascii_lowercase();
    ["http://", "https://", "mailto:"]
        .iter()
        .any(|prefix| scheme.starts_with(prefix))
        .then(|| LinkTarget::Uri(url.to_owned()))
}

/// Wraps pieces greedily into lines of at most `width` points.
fn wrap(pieces: &[Piece], width: f64, ts: &mut Typeset) -> Vec<Line> {
    let mut lines = Vec::new();
    let mut line = Line::default();
    let mut word: Vec<Seg> = Vec::new();
    let mut space: Option<Seg> = None;
    for piece in pieces {
        match piece {
            Piece::Text(text, style) => word.push(Seg::text(text.clone(), *style, ts)),
            Piece::Image(image) => {
                let (w, h) = fit((image.width, image.height), width, image.inline_cap());
                word.push(Seg {
                    text: String::new(),
                    style: image.style,
                    width: w,
                    boxed: Some(SegBox::Image(SegImage {
                        index: image.index,
                        height: h,
                        alt: image.alt.clone(),
                    })),
                });
            }
            Piece::Math(math) => word.push(Seg {
                text: String::new(),
                style: math.style,
                width: math.width,
                boxed: Some(SegBox::Math(*math)),
            }),
            Piece::Space(style) => {
                place_word(&mut word, &mut space, &mut line, &mut lines, width, ts);
                if !line.segs.is_empty() && space.is_none() {
                    space = Some(Seg::text(" ".to_owned(), *style, ts));
                }
            }
            Piece::Soft => place_word(&mut word, &mut space, &mut line, &mut lines, width, ts),
            Piece::Break => {
                place_word(&mut word, &mut space, &mut line, &mut lines, width, ts);
                lines.push(std::mem::take(&mut line));
                space = None;
            }
            Piece::Anchor(id) => line.anchors.push(id.clone()),
        }
    }
    place_word(&mut word, &mut space, &mut line, &mut lines, width, ts);
    if !line.segs.is_empty() || !line.anchors.is_empty() {
        lines.push(line);
    }
    lines
}

fn place_word(
    word: &mut Vec<Seg>,
    space: &mut Option<Seg>,
    line: &mut Line,
    lines: &mut Vec<Line>,
    width: f64,
    ts: &mut Typeset,
) {
    if word.is_empty() {
        return;
    }
    let word_width: f64 = word.iter().map(|seg| seg.width).sum();
    let space_width = space.as_ref().map_or(0.0, |seg| seg.width);
    if !line.segs.is_empty() && line.width + space_width + word_width > width + 0.01 {
        lines.push(std::mem::take(line));
        *space = None;
    }
    if let Some(seg) = space.take()
        && !line.segs.is_empty()
    {
        line.push(seg);
    }
    if line.segs.is_empty() && word_width > width + 0.01 {
        // A word wider than the line breaks between characters.
        for seg in word.drain(..) {
            if seg.boxed.is_some() {
                if !line.segs.is_empty() && line.width + seg.width > width + 0.01 {
                    lines.push(std::mem::take(line));
                }
                line.push(seg);
                continue;
            }
            for c in seg.text.chars() {
                let text = c.to_string();
                let char_width = ts.measure(&text, seg.style);
                if !line.segs.is_empty() && line.width + char_width > width + 0.01 {
                    lines.push(std::mem::take(line));
                }
                line.push(Seg {
                    text,
                    style: seg.style,
                    width: char_width,
                    boxed: None,
                });
            }
        }
        return;
    }
    for seg in word.drain(..) {
        line.push(seg);
    }
}

fn widest_word(pieces: &[Piece], ts: &mut Typeset) -> f64 {
    let mut widest = 0.0f64;
    let mut current = 0.0;
    for piece in pieces {
        match piece {
            Piece::Text(text, style) => current += ts.measure(text, *style),
            Piece::Image(image) => {
                current += image
                    .width
                    .min(image.inline_cap() * image.width / image.height.max(0.01))
            }
            Piece::Math(math) => current += math.width,
            Piece::Space(_) | Piece::Break | Piece::Soft => {
                widest = widest.max(current);
                current = 0.0;
            }
            Piece::Anchor(_) => {}
        }
    }
    widest.max(current)
}

/// Gives each column a width. Relative widths from the table come first.
/// Else each column gets its longest word and shares the rest of the width
/// in proportion to its natural width. When a width is not a finite,
/// non-negative number, all columns get the same width.
fn column_widths(
    table: &Table,
    natural: &[f64],
    minimum: &[f64],
    available: f64,
    padding: f64,
) -> Vec<f64> {
    let widths = shared_widths(table, natural, minimum, available, padding);
    if widths
        .iter()
        .all(|width| width.is_finite() && *width >= 0.0)
    {
        widths
    } else {
        vec![available / natural.len().max(1) as f64; natural.len()]
    }
}

fn shared_widths(
    table: &Table,
    natural: &[f64],
    minimum: &[f64],
    available: f64,
    padding: f64,
) -> Vec<f64> {
    let columns = natural.len();
    // Relative widths apply only when each column has a valid one, so a
    // missing or invalid spec never moves a width to another column.
    let relative: Option<Vec<f64>> = (table.col_specs.len() == columns)
        .then(|| {
            table
                .col_specs
                .iter()
                .map(|spec| match spec.width {
                    ColWidth::ColWidth(fraction) if fraction.is_finite() && fraction > 0.0 => {
                        Some(fraction)
                    }
                    _ => None,
                })
                .collect()
        })
        .flatten();
    if let Some(relative) = relative {
        let total: f64 = relative.iter().sum();
        let scale = if total > 1.0 {
            available / total
        } else {
            available
        };
        return relative.iter().map(|fraction| fraction * scale).collect();
    }
    let natural: Vec<f64> = natural.iter().map(|width| width + padding).collect();
    let minimum: Vec<f64> = minimum
        .iter()
        .zip(&natural)
        .map(|(width, limit)| (width + padding).min(*limit))
        .collect();
    let natural_total: f64 = natural.iter().sum();
    let minimum_total: f64 = minimum.iter().sum();
    if natural_total <= available {
        let extra = available - natural_total;
        return natural
            .iter()
            .map(|width| width + extra * width / natural_total)
            .collect();
    }
    if minimum_total <= available {
        let extra = available - minimum_total;
        let spread: f64 = natural.iter().zip(&minimum).map(|(n, m)| n - m).sum();
        return natural
            .iter()
            .zip(&minimum)
            .map(|(n, m)| {
                if spread > 0.0 {
                    m + extra * (n - m) / spread
                } else {
                    m + extra / columns as f64
                }
            })
            .collect();
    }
    minimum
        .iter()
        .map(|width| available * width / minimum_total)
        .collect()
}

fn indent(x: f64, w: f64, by: f64) -> (f64, f64) {
    if w - by < MIN_WIDTH {
        (x, w)
    } else {
        (x + by, w - by)
    }
}

fn ordered_markers(attributes: &ListAttributes, count: usize) -> Vec<String> {
    (0..count)
        .map(|index| {
            let number = attributes.start.saturating_add(index as i64);
            let label = match attributes.style {
                ListNumberStyle::LowerAlpha => alpha(number).to_lowercase(),
                ListNumberStyle::UpperAlpha => alpha(number),
                ListNumberStyle::LowerRoman => roman(number).to_lowercase(),
                ListNumberStyle::UpperRoman => roman(number),
                ListNumberStyle::DefaultStyle
                | ListNumberStyle::Example
                | ListNumberStyle::Decimal => number.to_string(),
            };
            match attributes.delim {
                ListNumberDelim::OneParen => format!("{label})"),
                ListNumberDelim::TwoParens => format!("({label})"),
                ListNumberDelim::Period | ListNumberDelim::DefaultDelim => format!("{label}."),
            }
        })
        .collect()
}

fn alpha(number: i64) -> String {
    if number < 1 {
        return number.to_string();
    }
    let mut number = number;
    let mut letters = Vec::new();
    while number > 0 {
        number -= 1;
        letters.push(b'A' + (number % 26) as u8);
        number /= 26;
    }
    letters.reverse();
    String::from_utf8(letters).unwrap_or_default()
}

fn roman(number: i64) -> String {
    if !(1..4000).contains(&number) {
        return number.to_string();
    }
    const TABLE: [(i64, &str); 13] = [
        (1000, "M"),
        (900, "CM"),
        (500, "D"),
        (400, "CD"),
        (100, "C"),
        (90, "XC"),
        (50, "L"),
        (40, "XL"),
        (10, "X"),
        (9, "IX"),
        (5, "V"),
        (4, "IV"),
        (1, "I"),
    ];
    let mut number = number;
    let mut out = String::new();
    for (value, letters) in TABLE {
        while number >= value {
            out.push_str(letters);
            number -= value;
        }
    }
    out
}

fn callout_colors(kind: &CalloutKind) -> (Rgb, Rgb) {
    const BLUE: (Rgb, Rgb) = ([0.16, 0.45, 0.85], [0.93, 0.96, 1.0]);
    const GREEN: (Rgb, Rgb) = ([0.15, 0.58, 0.33], [0.93, 0.98, 0.94]);
    const AMBER: (Rgb, Rgb) = ([0.86, 0.58, 0.08], [1.0, 0.97, 0.9]);
    const RED: (Rgb, Rgb) = ([0.8, 0.2, 0.2], [1.0, 0.94, 0.94]);
    const PURPLE: (Rgb, Rgb) = ([0.5, 0.3, 0.8], [0.96, 0.94, 1.0]);
    const GRAY: (Rgb, Rgb) = ([0.5, 0.53, 0.58], [0.96, 0.96, 0.97]);
    match kind {
        CalloutKind::Note | CalloutKind::Info | CalloutKind::Todo | CalloutKind::Custom(_) => BLUE,
        CalloutKind::Tip | CalloutKind::Success => GREEN,
        CalloutKind::Warning | CalloutKind::Question => AMBER,
        CalloutKind::Danger | CalloutKind::Caution | CalloutKind::Failure | CalloutKind::Bug => RED,
        CalloutKind::Abstract | CalloutKind::Example | CalloutKind::Important => PURPLE,
        CalloutKind::Quote => GRAY,
    }
}

fn fill(out: &mut String, [r, g, b]: Rgb, x: f64, y: f64, w: f64, h: f64) {
    let _ = writeln!(
        out,
        "{} {} {} rg {} {} {} {} re f",
        Num(r),
        Num(g),
        Num(b),
        Num(x),
        Num(y),
        Num(w),
        Num(h)
    );
}

fn stroke_rect(out: &mut String, [r, g, b]: Rgb, x: f64, y: f64, w: f64, h: f64) {
    let _ = writeln!(
        out,
        "{} {} {} RG 0.5 w {} {} {} {} re S",
        Num(r),
        Num(g),
        Num(b),
        Num(x),
        Num(y),
        Num(w),
        Num(h)
    );
}

fn line_to(out: &mut String, [r, g, b]: Rgb, width: f64, x1: f64, y: f64, x2: f64) {
    let _ = writeln!(
        out,
        "{} {} {} RG {} w {} {} m {} {} l S",
        Num(r),
        Num(g),
        Num(b),
        Num(width),
        Num(x1),
        Num(y),
        Num(x2),
        Num(y)
    );
}

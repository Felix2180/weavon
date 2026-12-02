//! The page layout of the embedded engine.
//!
//! The layout walks the AST one time. It wraps text with the glyph widths of
//! the standard fonts and writes PDF drawing operators for each page. Each
//! page has a background layer and a foreground layer: fills such as code
//! boxes and callouts go to the background, and text goes to the
//! foreground, so text is always on top.
//!
//! Each piece of foreground content goes into a marked-content sequence of
//! a structure element (see the `tags` module). The background layer is
//! artifact content.

use std::collections::HashMap;
use std::fmt::Write as _;
use std::slice;

use weavon_ast::callout::{Callout, CalloutKind};
use weavon_ast::diff::{DELETION_CLASS, INSERTION_CLASS};
use weavon_ast::{
    Alignment, Attr, Block, ColWidth, Inline, ListAttributes, ListNumberDelim, ListNumberStyle,
    MathType, QuoteType, Row, Table, Target,
};
use weavon_core::shared::{stringify, stringify_blocks};
use weavon_core::{Context, Diagnostic, Error, Result};

use super::DocInfo;
use super::font::{Font, encode};
use super::image::{Image, ImageStore, fit, requested_size};
use super::math::tex_to_text;
use super::pdf::{Num, push_literal};
use super::tags::{Mark, StructTree, Tagger};

type Rgb = [f64; 3];

const TEXT: Rgb = [0.1, 0.1, 0.12];
const HEADING: Rgb = [0.06, 0.08, 0.12];
const MUTED: Rgb = [0.42, 0.45, 0.5];
const LINK: Rgb = [0.08, 0.34, 0.68];
const INSERTED: Rgb = [0.0, 0.47, 0.2];
const DELETED: Rgb = [0.74, 0.07, 0.2];
const QUOTE_BAR: Rgb = [0.75, 0.78, 0.82];
const CODE_FILL: Rgb = [0.95, 0.96, 0.97];
const CODE_BORDER: Rgb = [0.84, 0.86, 0.89];
const CODE_TEXT: Rgb = [0.14, 0.16, 0.2];
const PILL: Rgb = [0.92, 0.93, 0.95];
const TABLE_HEAD: Rgb = [0.92, 0.94, 0.97];
const GRID: Rgb = [0.8, 0.82, 0.85];
const RULE: Rgb = [0.78, 0.8, 0.83];

/// Heading sizes for an 11 pt body. Other body sizes scale them.
const HEADING_SIZES: [f64; 6] = [22.0, 17.0, 14.0, 12.5, 11.5, 11.0];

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

#[derive(Clone, Debug, PartialEq)]
struct Style {
    size: f64,
    bold: bool,
    italic: bool,
    mono: bool,
    caps: bool,
    color: Rgb,
    underline: bool,
    strike: bool,
    pill: bool,
    /// The size factor of superscript and subscript text.
    scale: f64,
    /// The baseline shift, as a fraction of `size`.
    rise: f64,
    link: Option<usize>,
}

impl Style {
    fn font(&self) -> Font {
        Font::pick(self.bold, self.italic, self.mono)
    }

    fn font_size(&self) -> f64 {
        self.size * self.scale * if self.caps { 0.85 } else { 1.0 }
    }

    fn measure(&self, bytes: &[u8]) -> f64 {
        self.font().width(bytes, self.font_size())
    }
}

enum Piece {
    Text(Vec<u8>, Style),
    Space(Style),
    Break,
    Anchor(String),
    Image(ImagePiece),
}

/// An image in a text flow, at the size that its attributes ask for.
struct ImagePiece {
    index: usize,
    width: f64,
    height: f64,
    alt: String,
    style: Style,
}

impl ImagePiece {
    /// The tallest image that stays in a text line. A taller image in a
    /// paragraph goes on its own line.
    fn inline_cap(&self) -> f64 {
        self.style.font_size() * 1.15
    }
}

/// An image in a line: its index, its height and its alt text.
struct SegImage {
    index: usize,
    height: f64,
    alt: String,
}

struct Seg {
    bytes: Vec<u8>,
    style: Style,
    width: f64,
    image: Option<SegImage>,
}

impl Seg {
    fn text(bytes: Vec<u8>, style: Style) -> Self {
        Seg {
            width: style.measure(&bytes),
            bytes,
            style,
            image: None,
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
            && last.image.is_none()
            && seg.image.is_none()
        {
            last.bytes.extend(seg.bytes);
            last.width += seg.width;
            return;
        }
        self.segs.push(seg);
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
    bytes: Vec<u8>,
    style: Style,
    right: f64,
    /// The `/Lbl` structure element of the marker.
    elem: usize,
}

#[derive(Default)]
struct PageBuf {
    /// Background drawing, with a layer number. Deeper frames draw later.
    bg: Vec<(usize, String)>,
    /// The bytes of each background entry before the last one.
    bg_done: usize,
    fg: String,
}

impl PageBuf {
    fn len(&self) -> usize {
        self.fg.len() + self.bg_done + self.bg.last().map_or(0, |(_, ops)| ops.len())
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
        images: ImageStore::default(),
        tags: Tagger::default(),
    };
    layout.title_block(info)?;
    let (x, w) = layout.content_box();
    layout.blocks(&doc.blocks, x, w, 0)?;
    layout.endnotes()?;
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
        (self.s.margin, self.s.width - 2.0 * self.s.margin)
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
        let page = self.page();
        if let Some((_, ops)) = page.bg.last() {
            page.bg_done += ops.len();
        }
        page.bg.push((z, String::new()));
        let last = page.bg.len() - 1;
        &mut page.bg[last].1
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
        self.tags.close(&mut self.pages[index].fg);
        self.track_size(index)?;
        self.pages.push(PageBuf::default());
        self.y = self.top();
        let top = self.y;
        for frame in &mut self.frames {
            frame.top = top;
        }
        if let Some(frame) = self.frames.last() {
            self.y -= frame.kind.padding();
        }
        self.page_top = self.y;
        Ok(())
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

    fn style(&self, size: f64) -> Style {
        let mut style = Style {
            size,
            bold: false,
            italic: false,
            mono: false,
            caps: false,
            color: TEXT,
            underline: false,
            strike: false,
            pill: false,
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
        style: &Style,
        depth: usize,
        out: &mut Vec<Piece>,
    ) -> Result<()> {
        if depth > self.max_depth {
            push_words(out, &stringify(inlines), style);
            return Ok(());
        }
        for inline in inlines {
            self.inline(inline, style, depth, out)?;
        }
        Ok(())
    }

    fn inline(
        &mut self,
        inline: &'d Inline,
        style: &Style,
        depth: usize,
        out: &mut Vec<Piece>,
    ) -> Result<()> {
        let mut inner = style.clone();
        match inline {
            Inline::Str(text) => push_words(out, text, style),
            Inline::Space | Inline::SoftBreak => out.push(Piece::Space(style.clone())),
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
                push_words(out, open, style);
                self.inlines(children, style, depth + 1, out)?;
                push_words(out, close, style);
            }
            Inline::Cite(b) => {
                let (_, children) = &**b;
                self.inlines(children, style, depth + 1, out)?
            }
            Inline::Code(b) => {
                let (_, text) = &**b;
                inner.mono = true;
                inner.pill = true;
                inner.scale *= 0.92;
                push_words(out, text, &inner);
            }
            Inline::Math(kind, text) => {
                inner.italic = true;
                let display = *kind == MathType::DisplayMath;
                if display {
                    out.push(Piece::Break);
                }
                push_words(out, &tex_to_text(text), &inner);
                if display {
                    out.push(Piece::Break);
                }
            }
            Inline::RawInline(..) => {}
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
                    push_words(out, &label, &inner);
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
                out.push(Piece::Text(number.to_string().into_bytes(), inner));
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
        style: &Style,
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
            style: style.clone(),
        }))
    }

    /// Flattens the blocks of a table cell or a term into one text flow.
    fn flow(&mut self, blocks: &'d [Block], style: &Style, depth: usize) -> Result<Vec<Piece>> {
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
                other => push_words(&mut out, &stringify_blocks(slice::from_ref(other)), style),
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
        let mut cursor = x + match align {
            Align::Left => 0.0,
            Align::Center => ((w - line.width) / 2.0).max(0.0),
            Align::Right => (w - line.width).max(0.0),
        };
        let page = self.page_index();
        let pill_z = self.frames.len() + 1;
        let mut areas: Vec<(usize, f64, f64)> = Vec::new();
        for seg in &line.segs {
            let style = &seg.style;
            let size = style.font_size();
            let y = baseline + style.rise * style.size;
            if style.pill {
                let out = self.bg(pill_z);
                fill(
                    out,
                    PILL,
                    cursor - 1.5,
                    baseline - 0.28 * size,
                    seg.width + 3.0,
                    size * 1.12,
                );
            }
            let link_elem = style.link.and_then(|link| self.link_elem(link));
            let mark = link_elem.map_or(Mark::Content, Mark::Elem);
            if let Some(image) = &seg.image {
                let bottom = (baseline - 0.2 * size).max(top - lh);
                let bottom = if bottom + image.height > top {
                    top - image.height
                } else {
                    bottom
                };
                let parent = link_elem.unwrap_or_else(|| self.tags.top());
                let rect = [cursor, bottom, cursor + seg.width, bottom + image.height];
                self.draw_image(image.index, rect, &image.alt, parent);
                if let Some(link) = style.link {
                    areas.push((link, cursor, cursor + seg.width));
                }
                cursor += seg.width;
                continue;
            }
            let fg = self.fg(mark);
            let [r, g, b] = style.color;
            let _ = write!(
                fg,
                "BT /{} {} Tf {} {} {} rg {} {} Td ",
                style.font().resource(),
                Num(size),
                Num(r),
                Num(g),
                Num(b),
                Num(cursor),
                Num(y)
            );
            push_literal(fg, &seg.bytes);
            fg.push_str(" Tj ET\n");
            let thickness = (size * 0.06).max(0.5);
            if style.underline {
                line_to(
                    fg,
                    style.color,
                    thickness,
                    cursor,
                    y - size * 0.12,
                    cursor + seg.width,
                );
            }
            if style.strike {
                line_to(
                    fg,
                    style.color,
                    thickness,
                    cursor,
                    y + size * 0.28,
                    cursor + seg.width,
                );
            }
            if let Some(link) = style.link {
                match areas.last_mut() {
                    Some((last, _, end)) if *last == link => *end = cursor + seg.width,
                    _ => areas.push((link, cursor, cursor + seg.width)),
                }
            }
            cursor += seg.width;
        }
        for (link, start, end) in areas {
            let rect = [start, baseline - 0.25 * base, end, baseline + 0.85 * base];
            let elem = self.link_elem(link);
            self.link_areas.push((page, rect, link, elem));
        }
        for anchor in &line.anchors {
            self.anchors.entry(anchor.clone()).or_insert((page, top));
        }
        baseline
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
            self.tags.set_attributes(
                figure,
                format!(
                    "/O /Layout /Placement /Block /BBox [{} {} {} {}]",
                    Num(x1),
                    Num(y1),
                    Num(x2),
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
        let link_elem = piece.style.link.and_then(|link| self.link_elem(link));
        let parent = link_elem.unwrap_or_else(|| self.tags.top());
        self.draw_image(
            piece.index,
            [left, bottom, left + iw, self.y],
            &piece.alt,
            parent,
        );
        if let Some(link) = piece.style.link {
            let page = self.page_index();
            self.link_areas
                .push((page, [left, bottom, left + iw, self.y], link, link_elem));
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
        self.ensure(lh)?;
        let top = self.y;
        let baseline = self.draw_line(line, x, w, top, lh, base, align);
        if let Some(marker) = self.marker.take() {
            self.draw_marker(&marker, baseline);
        }
        self.y -= lh;
        self.check_size()
    }

    fn draw_marker(&mut self, marker: &Marker, baseline: f64) {
        let width = marker.style.measure(&marker.bytes);
        let fg = self.fg(Mark::Elem(marker.elem));
        let [r, g, b] = marker.style.color;
        let _ = write!(
            fg,
            "BT /{} {} Tf {} {} {} rg {} {} Td ",
            marker.style.font().resource(),
            Num(marker.style.font_size()),
            Num(r),
            Num(g),
            Num(b),
            Num(marker.right - width),
            Num(baseline)
        );
        push_literal(fg, &marker.bytes);
        fg.push_str(" Tj ET\n");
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
        let lines = wrap(pieces, w);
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
            push_words(&mut pieces, text, &style);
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
            push_words(
                &mut pieces,
                &stringify_blocks(slice::from_ref(block)),
                &style,
            );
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
                self.raw_block(&format.0, text)?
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
        let size = HEADING_SIZES[index] * self.s.font_size / 11.0;
        let lh = size * 1.25;
        self.gap(size * 0.9);
        self.flush_gap();
        let mut style = self.style(size);
        style.bold = true;
        style.color = HEADING;
        let mut pieces = Vec::new();
        self.inlines(inlines, &style, 0, &mut pieces)?;
        let lines = wrap(&pieces, w);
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
        self.gap(size * 0.45);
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
        let char_width = Font::Mono.width(b" ", size);
        let per_line = ((inner_w / char_width).floor() as usize).max(1);
        for raw in text.split('\n') {
            let bytes = encode(&raw.trim_end_matches('\r').replace('\t', "    "));
            if bytes.is_empty() {
                self.emit_line(&Line::default(), inner_x, inner_w, lh, size, Align::Left)?;
                continue;
            }
            for chunk in bytes.chunks(per_line) {
                let mut line = Line::default();
                line.push(Seg::text(chunk.to_vec(), style.clone()));
                self.emit_line(&line, inner_x, inner_w, lh, size, Align::Left)?;
            }
        }
        self.end_frame();
        Ok(())
    }

    fn raw_block(&mut self, format: &str, text: &str) -> Result<()> {
        let format = format.to_ascii_lowercase();
        if format != "latex" && format != "tex" {
            return Ok(());
        }
        let mut page_break = false;
        // Only the first few names go into the warning, so the scan keeps at
        // most that many. A full list makes the scan quadratic.
        let mut shown: Vec<&str> = Vec::new();
        let mut more = false;
        let mut steps = 0usize;
        let mut rest = text;
        while let Some(start) = rest.find('\\') {
            steps += 1;
            if steps.is_multiple_of(4096) {
                self.ctx.check_deadline()?;
            }
            rest = &rest[start + 1..];
            let end = rest
                .find(|c: char| !c.is_ascii_alphabetic())
                .unwrap_or(rest.len());
            let name = &rest[..end];
            rest = &rest[end..];
            match name {
                "" => rest = rest.get(1..).unwrap_or(""),
                "newpage" | "clearpage" | "pagebreak" | "cleardoublepage" => page_break = true,
                "noindent" | "vspace" | "vfill" | "bigskip" | "medskip" | "smallskip" | "hfill"
                | "par" | "centering" | "nopagebreak" => {}
                _ if shown.contains(&name) => {}
                _ if shown.len() < 5 => shown.push(name),
                _ => more = true,
            }
        }
        if !shown.is_empty() {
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
                    "Use an external engine, for example --pdf-engine=pdflatex, to typeset raw LaTeX.",
                ),
            );
        }
        if page_break && !self.at_top() {
            self.new_page()?;
            self.pending_gap = 0.0;
        }
        Ok(())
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
        let widest = markers
            .iter()
            .map(|marker| style.measure(&encode(marker)))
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
                bytes: encode(&marker),
                style: style.clone(),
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
        push_words(&mut pieces, &title, &style);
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
                    let lines = wrap(&pieces, f64::INFINITY);
                    let wide = lines.iter().map(|line| line.width).fold(0.0, f64::max);
                    natural[col] = natural[col].max(wide);
                    minimum[col] = minimum[col].max(widest_word(&pieces));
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
                    lines: wrap(&pieces, (width - 2.0 * pad).max(1.0)),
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
        push_words(&mut pieces, "Notes", &style);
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
            self.marker = Some(Marker {
                bytes: format!("{}.", index + 1).into_bytes(),
                style: self.style(size),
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

    fn finish(mut self) -> Result<Rendered> {
        let last = self.page_index();
        self.tags.close(&mut self.pages[last].fg);
        self.track_size(last)?;
        let count = self.pages.len();
        let mut pages = Vec::with_capacity(count);
        for (index, mut page) in std::mem::take(&mut self.pages).into_iter().enumerate() {
            page.bg.sort_by_key(|(z, _)| *z);
            let mut content = String::with_capacity(page.len() + 160);
            if page.bg.iter().any(|(_, ops)| !ops.is_empty()) {
                content.push_str("/Artifact BMC\n");
                for (_, ops) in &page.bg {
                    content.push_str(ops);
                }
                content.push_str("EMC\n");
            }
            content.push_str(&page.fg);
            if self.s.page_numbers {
                content.push_str("/Artifact <</Type /Pagination /Subtype /Footer>> BDC\n");
                let label = (index + 1).to_string().into_bytes();
                let size = (self.s.font_size * 0.8).max(6.0);
                let width = Font::Regular.width(&label, size);
                let x = (self.s.width - width) / 2.0;
                let y = (self.s.margin * 0.5 - size * 0.3).max(4.0);
                let [r, g, b] = MUTED;
                let _ = write!(
                    content,
                    "BT /F1 {} Tf {} {} {} rg {} {} Td ",
                    Num(size),
                    Num(r),
                    Num(g),
                    Num(b),
                    Num(x),
                    Num(y)
                );
                push_literal(&mut content, &label);
                content.push_str(" Tj ET\nEMC\n");
            }
            pages.push(content);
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
            images: self.images.into_images(),
            tree: self.tags.finish(count),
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

/// Splits text into word and space pieces.
fn push_words(out: &mut Vec<Piece>, text: &str, style: &Style) {
    let mut first = true;
    for word in text.split([' ', '\t', '\n', '\r']) {
        if !first {
            out.push(Piece::Space(style.clone()));
        }
        first = false;
        if word.is_empty() {
            continue;
        }
        let bytes = if style.caps {
            encode(&word.to_uppercase())
        } else {
            encode(word)
        };
        if !bytes.is_empty() {
            out.push(Piece::Text(bytes, style.clone()));
        }
    }
}

fn apply_classes(attr: &Attr, style: &mut Style) {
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
            "underline" | "ul" | "mark" => style.underline = true,
            _ => {}
        }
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
fn wrap(pieces: &[Piece], width: f64) -> Vec<Line> {
    let mut lines = Vec::new();
    let mut line = Line::default();
    let mut word: Vec<Seg> = Vec::new();
    let mut space: Option<Seg> = None;
    for piece in pieces {
        match piece {
            Piece::Text(bytes, style) => word.push(Seg::text(bytes.clone(), style.clone())),
            Piece::Image(image) => {
                let (w, h) = fit((image.width, image.height), width, image.inline_cap());
                word.push(Seg {
                    bytes: Vec::new(),
                    style: image.style.clone(),
                    width: w,
                    image: Some(SegImage {
                        index: image.index,
                        height: h,
                        alt: image.alt.clone(),
                    }),
                });
            }
            Piece::Space(style) => {
                place_word(&mut word, &mut space, &mut line, &mut lines, width);
                if !line.segs.is_empty() && space.is_none() {
                    space = Some(Seg::text(b" ".to_vec(), style.clone()));
                }
            }
            Piece::Break => {
                place_word(&mut word, &mut space, &mut line, &mut lines, width);
                lines.push(std::mem::take(&mut line));
                space = None;
            }
            Piece::Anchor(id) => line.anchors.push(id.clone()),
        }
    }
    place_word(&mut word, &mut space, &mut line, &mut lines, width);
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
            if seg.image.is_some() {
                if !line.segs.is_empty() && line.width + seg.width > width + 0.01 {
                    lines.push(std::mem::take(line));
                }
                line.push(seg);
                continue;
            }
            for &byte in &seg.bytes {
                let byte_width = seg.style.measure(&[byte]);
                if !line.segs.is_empty() && line.width + byte_width > width + 0.01 {
                    lines.push(std::mem::take(line));
                }
                line.push(Seg {
                    bytes: vec![byte],
                    style: seg.style.clone(),
                    width: byte_width,
                    image: None,
                });
            }
        }
        return;
    }
    for seg in word.drain(..) {
        line.push(seg);
    }
}

fn widest_word(pieces: &[Piece]) -> f64 {
    let mut widest = 0.0f64;
    let mut current = 0.0;
    for piece in pieces {
        match piece {
            Piece::Text(bytes, style) => current += style.measure(bytes),
            Piece::Image(image) => {
                current += image
                    .width
                    .min(image.inline_cap() * image.width / image.height.max(0.01))
            }
            Piece::Space(_) | Piece::Break => {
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

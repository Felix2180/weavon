//! The content stream interpreter.
//!
//! The interpreter runs the text operators, the graphics state operators,
//! the marked-content operators and `Do`. It gives the text runs of a page
//! in page space: one run for each shown string, with the baseline
//! position, the font size and the style. A run in a `/Artifact`
//! sequence has `is_artifact`. A run in a sequence with `/MCID` has that
//! marked-content identifier.

use std::collections::HashMap;
use std::rc::Rc;

use crate::PdfResult as Result;

use super::budget::{Budget, MAX_PAGE_TOKENS};
use super::cmap::Font;
use super::document::{Document, Page};
use super::parser::{Dict, Object, Parser, Token, is_delimiter, is_white};

/// The largest depth of the graphics state stack.
const MAX_STATE_DEPTH: usize = 64;
/// The largest depth of nested form XObjects.
const MAX_FORM_DEPTH: usize = 8;
/// The largest number of operands of one operator.
const MAX_OPERANDS: usize = 128;
/// The largest depth of the marked-content stack.
const MAX_MARKED_DEPTH: usize = 256;
/// The largest number of vector rules kept per page.
const MAX_PAGE_RULES: usize = 4096;
/// The largest number of image or vector graphic bounding boxes kept per page.
const MAX_PAGE_GRAPHICS: usize = 512;
/// The largest number of segments or rectangles kept in one open path.
const MAX_PATH_ITEMS: usize = 1024;

/// A 2D affine matrix `[a b c d e f]`.
type Matrix = [f64; 6];

const IDENTITY: Matrix = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];

/// Transforms a 2D point `(x, y)` through affine matrix `m`.
fn transform(m: &Matrix, x: f64, y: f64) -> (f64, f64) {
    (m[0] * x + m[2] * y + m[4], m[1] * x + m[3] * y + m[5])
}

/// Extends an optional bounding box `[x0, y0, x1, y1]` with point `(x, y)`.
fn extend_bbox(bbox: &mut Option<[f64; 4]>, x: f64, y: f64) {
    if !x.is_finite() || !y.is_finite() {
        return;
    }
    match bbox {
        Some([x0, y0, x1, y1]) => {
            *x0 = x0.min(x);
            *y0 = y0.min(y);
            *x1 = x1.max(x);
            *y1 = y1.max(y);
        }
        None => *bbox = Some([x, y, x, y]),
    }
}

/// Returns `first × second`: the transform of `first`, then `second`.
fn multiply(first: &Matrix, second: &Matrix) -> Matrix {
    [
        first[0] * second[0] + first[1] * second[2],
        first[0] * second[1] + first[1] * second[3],
        first[2] * second[0] + first[3] * second[2],
        first[2] * second[1] + first[3] * second[3],
        first[4] * second[0] + first[5] * second[2] + second[4],
        first[4] * second[1] + first[5] * second[3] + second[5],
    ]
}

/// One shown string on a page.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct TextRun {
    pub(crate) text: String,
    /// The start of the baseline in page space.
    pub(crate) x: f64,
    pub(crate) y: f64,
    /// The end of the baseline in page space.
    pub(crate) end_x: f64,
    /// The font size in page space.
    pub(crate) font_size: f64,
    pub(crate) bold: bool,
    pub(crate) italic: bool,
    pub(crate) monospace: bool,
    /// The innermost marked-content identifier.
    pub(crate) mcid: Option<i64>,
    /// `true` inside a `/Artifact` sequence.
    pub(crate) is_artifact: bool,
    /// `true` once RTL visual-to-logical normalization has ordered this run
    /// within its baseline segment, preventing double reversal in layout.
    pub(crate) rtl_ordered: bool,
}

/// A horizontal or vertical vector rule in page space.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct PageRule {
    /// Left coordinate (`x0 <= x1`).
    pub(crate) x0: f64,
    /// Bottom coordinate (`y0 <= y1`).
    pub(crate) y0: f64,
    /// Right coordinate.
    pub(crate) x1: f64,
    /// Top coordinate.
    pub(crate) y1: f64,
    /// `true` for a horizontal rule, `false` for a vertical rule.
    pub(crate) horizontal: bool,
}

/// A non-artifact image or vector graphic bounding box in page space.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct PageGraphic {
    /// Bounding box `[x0, y0, x1, y1]` in page space (y increases upward).
    pub(crate) bbox: [f64; 4],
    /// `true` when drawn by an image XObject or inline image.
    pub(crate) is_image: bool,
}

/// The content of one page.
#[derive(Debug, Default)]
pub(crate) struct PageContent {
    pub(crate) runs: Vec<TextRun>,
    /// Horizontal and vertical vector rules in page space.
    pub(crate) rules: Vec<PageRule>,
    /// Image and vector graphic bounding boxes in page space.
    pub(crate) graphics: Vec<PageGraphic>,
    /// The number of images that are not artifacts.
    pub(crate) image_count: usize,
    /// The number of images inside `/Artifact` marked-content sequences.
    pub(crate) artifact_image_count: usize,
    /// `true` when the page has more content than a limit of the page or
    /// of the document.
    pub(crate) truncated: bool,
    /// The number of content streams that did not decode.
    pub(crate) skipped_streams: usize,
}

#[derive(Clone)]
struct GraphicsState {
    ctm: Matrix,
    font: Option<Rc<Font>>,
    font_size: f64,
    char_spacing: f64,
    word_spacing: f64,
    horizontal_scale: f64,
    leading: f64,
    rise: f64,
}

impl Default for GraphicsState {
    fn default() -> Self {
        GraphicsState {
            ctm: IDENTITY,
            font: None,
            font_size: 0.0,
            char_spacing: 0.0,
            word_spacing: 0.0,
            horizontal_scale: 1.0,
            leading: 0.0,
            rise: 0.0,
        }
    }
}

struct Marked {
    artifact: bool,
    mcid: Option<i64>,
    actual_text: Option<String>,
    actual_emitted: bool,
    actual_bbox: Option<[f64; 4]>,
}

/// The fonts and the decoded form XObjects of a document, by object
/// number. Each loads once, also when many pages use it, so a shared form
/// uses the decode budget once.
#[derive(Default)]
pub(crate) struct ResourceCache {
    fonts: Vec<(u32, Rc<Font>)>,
    forms: Vec<(u32, Rc<Vec<u8>>)>,
}

#[derive(Default)]
struct PathState {
    cur: Option<(f64, f64)>,
    start: Option<(f64, f64)>,
    segments: Vec<(f64, f64, f64, f64)>,
    /// Transformed rectangle corners in perimeter order `[p0, p1, p2, p3]`.
    rects: Vec<[(f64, f64); 4]>,
    bbox: Option<[f64; 4]>,
    has_curve: bool,
}

impl PathState {
    fn clear(&mut self) {
        self.cur = None;
        self.start = None;
        self.segments.clear();
        self.rects.clear();
        self.bbox = None;
        self.has_curve = false;
    }
}

struct Interpreter<'d, 'a> {
    document: &'d mut Document<'a>,
    cache: &'d mut ResourceCache,
    budget: &'d mut Budget,
    out: PageContent,
    /// Per-run byte ranges whose text came from `/ActualText` rather than raw `/ToUnicode`.
    run_actual_ranges: Vec<Vec<std::ops::Range<usize>>>,
    state: GraphicsState,
    stack: Vec<GraphicsState>,
    /// The `q` operators above the stack limit, so `Q` stays balanced.
    overflow: usize,
    text_matrix: Matrix,
    line_matrix: Matrix,
    path: PathState,
    marked: Vec<Marked>,
    marked_overflow: usize,
    forms: Vec<u32>,
    /// The content tokens of the page, the operands and the forms included.
    tokens: usize,
    /// `true` after a limit stops the page.
    stopped: bool,
}

/// Runs the content streams of a page. The work takes from `budget`, so
/// the work of all pages has a fixed limit.
pub(crate) fn interpret(
    document: &mut Document<'_>,
    cache: &mut ResourceCache,
    budget: &mut Budget,
    page: &Page,
) -> Result<PageContent> {
    let empty = HashMap::new();
    interpret_with_dir(document, cache, budget, page, false, 0, &empty)
}

/// Runs the content streams of a page, using explicit structure-tree
/// `/WritingMode` per `(page, mcid)` when present and falling back to
/// `doc_is_rtl` (from catalog `/Lang`) and alignment heuristics.
pub(crate) fn interpret_with_dir(
    document: &mut Document<'_>,
    cache: &mut ResourceCache,
    budget: &mut Budget,
    page: &Page,
    doc_is_rtl: bool,
    page_index: usize,
    mcid_dirs: &HashMap<(usize, i64), bool>,
) -> Result<PageContent> {
    let mut interpreter = Interpreter {
        document,
        cache,
        budget,
        out: PageContent::default(),
        run_actual_ranges: Vec::new(),
        state: GraphicsState::default(),
        stack: Vec::new(),
        overflow: 0,
        text_matrix: IDENTITY,
        line_matrix: IDENTITY,
        path: PathState::default(),
        marked: Vec::new(),
        marked_overflow: 0,
        forms: Vec::new(),
        tokens: 0,
        stopped: false,
    };
    let contents = interpreter.document.lookup(&page.dict, "Contents")?;
    let streams = match contents {
        Object::Array(items) => items,
        other => Rc::from([other]),
    };
    // The streams of a page join into one stream: an operator can start in
    // one stream and end in the next.
    let mut data = Vec::new();
    for item in streams.iter().take(10_000) {
        if let Object::Stream(stream) = interpreter.document.resolve(item)? {
            match interpreter.document.decode_stream(&stream)? {
                Ok(bytes) => {
                    data.extend_from_slice(&bytes);
                    data.push(b'\n');
                }
                Err(_) => interpreter.out.skipped_streams += 1,
            }
        }
    }
    interpreter.run(&data, &page.resources, 0)?;
    normalize_rtl_runs(
        &mut interpreter.out.runs,
        &interpreter.run_actual_ranges,
        page.media_box,
        doc_is_rtl,
        page_index,
        mcid_dirs,
    );
    Ok(interpreter.out)
}

impl Interpreter<'_, '_> {
    /// Stops the page: a limit of the page or of the document is reached.
    fn stop(&mut self) {
        self.out.truncated = true;
        self.stopped = true;
    }

    /// Returns the tokens that the page can still use.
    fn tokens_left(&self) -> usize {
        MAX_PAGE_TOKENS
            .saturating_sub(self.tokens)
            .min(self.budget.tokens_left())
    }

    /// Runs content data. Each token counts, the operands and the tokens
    /// inside arrays included, and the data counts as lexed bytes again
    /// at each run of a form.
    fn run(&mut self, data: &[u8], resources: &Rc<Dict>, depth: usize) -> Result<()> {
        if self.stopped {
            return Ok(());
        }
        if !self.budget.take_lexed(data.len()) {
            self.stop();
            return Ok(());
        }
        let max_depth = self.document.max_depth();
        let mut parser = Parser::new(data, 0, max_depth);
        let mut operands: Vec<Object> = Vec::new();
        let mut counted = 0usize;
        let mut steps = 0usize;
        let mut limited = false;
        loop {
            let used = parser.lexer.tokens - counted;
            counted = parser.lexer.tokens;
            self.tokens += used;
            self.budget.take_tokens(used);
            if self.stopped {
                break;
            }
            steps += 1;
            if steps.is_multiple_of(4096) {
                self.document.check_deadline()?;
            }
            parser.lexer.max_tokens = counted.saturating_add(self.tokens_left());
            let token = match parser.lexer.next() {
                Ok(Some(token)) => token,
                Ok(None) => break,
                Err(_) => {
                    limited = parser.lexer.at_token_limit();
                    break;
                }
            };
            let Token::Keyword(operator) = token else {
                match parser.object_from(token, 0) {
                    Ok(object) if operands.len() < MAX_OPERANDS => operands.push(object),
                    Ok(_) => {}
                    Err(_) => {
                        limited = parser.lexer.at_token_limit();
                        break;
                    }
                }
                continue;
            };
            if operator == b"BI" {
                self.inline_image(&mut parser);
            } else {
                self.operator(operator, &operands, resources, depth)?;
            }
            operands.clear();
        }
        let used = parser.lexer.tokens - counted;
        self.tokens += used;
        self.budget.take_tokens(used);
        // A token limit stops the page. Another lexer error ends this data
        // only.
        if limited {
            if self.budget.tokens_left() == 0 {
                self.budget.exhausted = true;
            }
            self.stop();
        }
        Ok(())
    }

    fn operator(
        &mut self,
        operator: &[u8],
        operands: &[Object],
        resources: &Rc<Dict>,
        depth: usize,
    ) -> Result<()> {
        let number = |index: usize| operands.get(index).and_then(Object::as_f64);
        match operator {
            b"q" => {
                if self.stack.len() < MAX_STATE_DEPTH {
                    self.stack.push(self.state.clone());
                } else {
                    self.overflow += 1;
                }
            }
            b"Q" => {
                if self.overflow > 0 {
                    self.overflow -= 1;
                } else if let Some(state) = self.stack.pop() {
                    self.state = state;
                }
            }
            b"cm" => {
                if let Some(matrix) = matrix_of(operands) {
                    self.state.ctm = multiply(&matrix, &self.state.ctm);
                }
            }
            b"BT" => {
                self.text_matrix = IDENTITY;
                self.line_matrix = IDENTITY;
            }
            b"Tf" => {
                if let (Some(name), Some(size)) =
                    (operands.first().and_then(Object::as_name), number(1))
                {
                    self.state.font = Some(self.font(resources, name)?);
                    self.state.font_size = size;
                }
            }
            b"Tc" => self.state.char_spacing = number(0).unwrap_or(0.0),
            b"Tw" => self.state.word_spacing = number(0).unwrap_or(0.0),
            b"Tz" => self.state.horizontal_scale = number(0).unwrap_or(100.0) / 100.0,
            b"TL" => self.state.leading = number(0).unwrap_or(0.0),
            b"Ts" => self.state.rise = number(0).unwrap_or(0.0),
            b"Td" => self.move_line(number(0).unwrap_or(0.0), number(1).unwrap_or(0.0)),
            b"TD" => {
                let (tx, ty) = (number(0).unwrap_or(0.0), number(1).unwrap_or(0.0));
                self.state.leading = -ty;
                self.move_line(tx, ty);
            }
            b"Tm" => {
                if let Some(matrix) = matrix_of(operands) {
                    self.text_matrix = matrix;
                    self.line_matrix = matrix;
                }
            }
            b"T*" => self.next_line(),
            b"Tj" => {
                if let Some(bytes) = operands.first().and_then(Object::as_bytes) {
                    self.show(bytes);
                }
            }
            b"'" => {
                self.next_line();
                if let Some(bytes) = operands.first().and_then(Object::as_bytes) {
                    self.show(bytes);
                }
            }
            b"\"" => {
                self.state.word_spacing = number(0).unwrap_or(0.0);
                self.state.char_spacing = number(1).unwrap_or(0.0);
                self.next_line();
                if let Some(bytes) = operands.get(2).and_then(Object::as_bytes) {
                    self.show(bytes);
                }
            }
            b"TJ" => {
                for item in operands
                    .first()
                    .and_then(Object::as_array)
                    .unwrap_or_default()
                {
                    if self.stopped {
                        break;
                    }
                    match item {
                        Object::Str(bytes) => self.show(bytes),
                        other => {
                            if let Some(adjust) = other.as_f64() {
                                let tx = -adjust / 1000.0
                                    * self.state.font_size
                                    * self.state.horizontal_scale;
                                self.advance(tx);
                            }
                        }
                    }
                }
            }
            b"BMC" => self.begin_marked(operands.first().and_then(Object::as_name), None),
            b"BDC" => {
                let (mcid, actual_text) = match operands.get(1) {
                    Some(Object::Dict(dict)) => (
                        dict.get("MCID").and_then(Object::as_i64),
                        dict.get("ActualText")
                            .and_then(Object::as_bytes)
                            .map(super::text::text_string),
                    ),
                    Some(Object::Name(name)) => {
                        let properties = self.document.lookup_dict(resources, "Properties")?;
                        match properties.get(name) {
                            Some(value) => {
                                let resolved = self.document.resolve(value)?;
                                let dict = resolved.as_dict();
                                (
                                    dict.and_then(|d| d.get("MCID")).and_then(Object::as_i64),
                                    dict.and_then(|d| d.get("ActualText"))
                                        .and_then(Object::as_bytes)
                                        .map(super::text::text_string),
                                )
                            }
                            None => (None, None),
                        }
                    }
                    _ => (None, None),
                };
                self.begin_marked_with_actual(
                    operands.first().and_then(Object::as_name),
                    mcid,
                    actual_text,
                );
            }
            b"EMC" => {
                if self.marked_overflow > 0 {
                    self.marked_overflow -= 1;
                } else if let Some(frame) = self.marked.pop() {
                    self.finish_marked(frame);
                }
            }
            b"Do" => {
                if let Some(name) = operands.first().and_then(Object::as_name) {
                    self.draw_xobject(name, resources, depth)?;
                }
            }
            b"m" => {
                if let (Some(x), Some(y)) = (number(0), number(1)) {
                    let pt = transform(&self.state.ctm, x, y);
                    self.path.cur = Some(pt);
                    self.path.start = Some(pt);
                    extend_bbox(&mut self.path.bbox, pt.0, pt.1);
                }
            }
            b"l" => {
                if let (Some(x), Some(y)) = (number(0), number(1)) {
                    let pt = transform(&self.state.ctm, x, y);
                    if let Some(cur) = self.path.cur
                        && self.path.segments.len() < MAX_PATH_ITEMS
                    {
                        self.path.segments.push((cur.0, cur.1, pt.0, pt.1));
                    }
                    self.path.cur = Some(pt);
                    extend_bbox(&mut self.path.bbox, pt.0, pt.1);
                }
            }
            b"c" => {
                if let (Some(x1), Some(y1), Some(x2), Some(y2), Some(x3), Some(y3)) = (
                    number(0),
                    number(1),
                    number(2),
                    number(3),
                    number(4),
                    number(5),
                ) {
                    let p1 = transform(&self.state.ctm, x1, y1);
                    let p2 = transform(&self.state.ctm, x2, y2);
                    let p3 = transform(&self.state.ctm, x3, y3);
                    extend_bbox(&mut self.path.bbox, p1.0, p1.1);
                    extend_bbox(&mut self.path.bbox, p2.0, p2.1);
                    extend_bbox(&mut self.path.bbox, p3.0, p3.1);
                    self.path.cur = Some(p3);
                    self.path.has_curve = true;
                }
            }
            b"v" | b"y" => {
                if let (Some(x1), Some(y1), Some(x2), Some(y2)) =
                    (number(0), number(1), number(2), number(3))
                {
                    let p1 = transform(&self.state.ctm, x1, y1);
                    let p2 = transform(&self.state.ctm, x2, y2);
                    extend_bbox(&mut self.path.bbox, p1.0, p1.1);
                    extend_bbox(&mut self.path.bbox, p2.0, p2.1);
                    self.path.cur = Some(p2);
                    self.path.has_curve = true;
                }
            }
            b"h" => {
                if let (Some(cur), Some(start)) = (self.path.cur, self.path.start) {
                    if self.path.segments.len() < MAX_PATH_ITEMS {
                        self.path.segments.push((cur.0, cur.1, start.0, start.1));
                    }
                    self.path.cur = Some(start);
                }
            }
            b"re" => {
                if let (Some(x), Some(y), Some(w), Some(h)) =
                    (number(0), number(1), number(2), number(3))
                {
                    let corners = [
                        transform(&self.state.ctm, x, y),
                        transform(&self.state.ctm, x + w, y),
                        transform(&self.state.ctm, x + w, y + h),
                        transform(&self.state.ctm, x, y + h),
                    ];
                    let all_finite = corners
                        .iter()
                        .all(|&(cx, cy)| cx.is_finite() && cy.is_finite());
                    for (cx, cy) in corners {
                        extend_bbox(&mut self.path.bbox, cx, cy);
                    }
                    if all_finite && self.path.rects.len() < MAX_PATH_ITEMS {
                        self.path.rects.push(corners);
                    }
                    self.path.cur = Some(corners[0]);
                    self.path.start = Some(corners[0]);
                }
            }
            b"S" => self.paint_path(false, true),
            b"s" => self.paint_path(true, true),
            b"f" | b"F" | b"f*" => self.paint_path(false, false),
            b"B" | b"B*" => self.paint_path(false, true),
            b"b" | b"b*" => self.paint_path(true, true),
            b"n" => self.path.clear(),
            _ => {}
        }
        Ok(())
    }

    fn begin_marked(&mut self, tag: Option<&str>, mcid: Option<i64>) {
        self.begin_marked_with_actual(tag, mcid, None);
    }

    fn begin_marked_with_actual(
        &mut self,
        tag: Option<&str>,
        mcid: Option<i64>,
        actual_text: Option<String>,
    ) {
        if self.marked.len() >= MAX_MARKED_DEPTH {
            self.marked_overflow += 1;
            return;
        }
        self.marked.push(Marked {
            artifact: tag == Some("Artifact"),
            mcid,
            actual_text,
            actual_emitted: false,
            actual_bbox: None,
        });
    }

    fn record_actual_path_bbox(&mut self, bbox: [f64; 4]) {
        for frame in self.marked.iter_mut().rev() {
            if frame.actual_text.is_some() {
                if !frame.actual_emitted {
                    extend_bbox(&mut frame.actual_bbox, bbox[0], bbox[1]);
                    extend_bbox(&mut frame.actual_bbox, bbox[2], bbox[3]);
                }
                break;
            }
        }
    }

    fn finish_marked(&mut self, frame: Marked) {
        if self.stopped || frame.actual_emitted {
            return;
        }
        let (Some(replacement), Some([x0, y0, x1, y1])) = (frame.actual_text, frame.actual_bbox)
        else {
            return;
        };
        let left = self
            .budget
            .text_left(self.document.source_bytes())
            .saturating_sub(1);
        let mut text = String::new();
        let mut full_budget = false;
        for c in replacement
            .chars()
            .filter(|c| !c.is_control() || *c == '\t')
        {
            if text.len() + c.len_utf8() > left {
                full_budget = true;
                break;
            }
            text.push(c);
        }
        if full_budget {
            self.budget.exhausted = true;
            self.stop();
        }
        if text.is_empty() {
            return;
        }
        let ctm_scale = self.state.ctm[2].hypot(self.state.ctm[3]);
        let font_size = if self.state.font_size > 0.0 && ctm_scale > 0.0 {
            (self.state.font_size * ctm_scale).abs()
        } else {
            (y1 - y0).max(1.0)
        };
        let run = TextRun {
            text,
            x: x0.min(x1),
            y: y0.min(y1),
            end_x: x0.max(x1),
            font_size,
            bold: false,
            italic: false,
            monospace: false,
            mcid: frame.mcid.or_else(|| self.mcid()),
            is_artifact: frame.artifact || self.is_artifact(),
            rtl_ordered: false,
        };
        self.push_run(run, true);
    }

    fn take_active_actual_text(&mut self) -> Option<Option<String>> {
        for frame in self.marked.iter_mut().rev() {
            if frame.actual_text.is_some() {
                return if frame.actual_emitted {
                    Some(None)
                } else {
                    frame.actual_emitted = true;
                    Some(frame.actual_text.clone())
                };
            }
        }
        None
    }

    fn is_artifact(&self) -> bool {
        self.marked.iter().any(|marked| marked.artifact)
    }

    fn mcid(&self) -> Option<i64> {
        self.marked.iter().rev().find_map(|marked| marked.mcid)
    }

    fn font(&mut self, resources: &Dict, name: &str) -> Result<Rc<Font>> {
        let fonts = self.document.lookup_dict(resources, "Font")?;
        let Some(entry) = fonts.get(name) else {
            return Ok(Rc::new(Font::fallback()));
        };
        let id = entry.ref_id();
        if let Some(id) = id
            && let Ok(i) = self.cache.fonts.binary_search_by_key(&id, |&(k, _)| k)
        {
            return Ok(Rc::clone(&self.cache.fonts[i].1));
        }
        let font = match self.document.resolve(entry)?.as_dict() {
            Some(dict) => Rc::new(Font::load(self.document, dict)?),
            None => Rc::new(Font::fallback()),
        };
        if let Some(id) = id
            && let Err(i) = self.cache.fonts.binary_search_by_key(&id, |&(k, _)| k)
        {
            self.cache.fonts.insert(i, (id, Rc::clone(&font)));
        }
        Ok(font)
    }

    fn move_line(&mut self, tx: f64, ty: f64) {
        self.line_matrix = multiply(&[1.0, 0.0, 0.0, 1.0, tx, ty], &self.line_matrix);
        self.text_matrix = self.line_matrix;
    }

    fn next_line(&mut self) {
        self.move_line(0.0, -self.state.leading);
    }

    /// Moves the text position by `tx` in text space.
    fn advance(&mut self, tx: f64) {
        let matrix = &mut self.text_matrix;
        matrix[4] += tx * matrix[0];
        matrix[5] += tx * matrix[1];
    }

    /// Returns the current baseline point in page space.
    fn point(&self) -> (f64, f64) {
        let full = multiply(&self.text_matrix, &self.state.ctm);
        let rise = self.state.rise;
        (full[2] * rise + full[4], full[3] * rise + full[5])
    }

    /// Shows a string. The text grows only to the text budget that is
    /// left, so a long CMap destination that repeats in one string cannot
    /// build a large string before the budget check.
    fn show(&mut self, bytes: &[u8]) {
        if self.stopped {
            return;
        }
        // One byte stays for the run itself, as in `push_run`.
        let left = self
            .budget
            .text_left(self.document.source_bytes())
            .saturating_sub(1);
        let font = match &self.state.font {
            Some(font) => Rc::clone(font),
            None => Rc::new(Font::fallback()),
        };
        let full = multiply(&self.text_matrix, &self.state.ctm);
        let font_size = (self.state.font_size * full[2].hypot(full[3])).abs();
        let (x, y) = self.point();
        let mut text = String::new();
        let size = self.state.font_size;
        let (char_spacing, word_spacing, scale) = (
            self.state.char_spacing,
            self.state.word_spacing,
            self.state.horizontal_scale,
        );
        let mut advance = 0.0;
        let mut full_budget = false;
        font.glyphs(bytes, |glyph| {
            for c in glyph.text.chars().filter(|c| !c.is_control() || *c == '\t') {
                if text.len() + c.len_utf8() > left {
                    full_budget = true;
                    return false;
                }
                text.push(c);
            }
            let spacing = if glyph.is_space { word_spacing } else { 0.0 };
            advance += (glyph.width * size + char_spacing + spacing) * scale;
            true
        });
        self.advance(advance);
        let (end_x, _) = self.point();
        if full_budget {
            // The text budget is for the whole document.
            self.budget.exhausted = true;
            self.stop();
        }
        let from_actual_text = if let Some(actual) = self.take_active_actual_text() {
            text.clear();
            if let Some(replacement) = actual {
                for c in replacement
                    .chars()
                    .filter(|c| !c.is_control() || *c == '\t')
                {
                    if text.len() + c.len_utf8() > left {
                        self.budget.exhausted = true;
                        self.stop();
                        break;
                    }
                    text.push(c);
                }
            }
            true
        } else {
            false
        };
        if text.is_empty() {
            return;
        }
        let run = TextRun {
            text,
            x: x.min(end_x),
            y,
            end_x: x.max(end_x),
            font_size,
            bold: font.bold,
            italic: font.italic,
            monospace: font.monospace,
            mcid: self.mcid(),
            is_artifact: self.is_artifact(),
            rtl_ordered: false,
        };
        self.push_run(run, from_actual_text);
    }

    /// Adds a run. A run that continues the last run on the same line,
    /// with the same style and marks, joins it. A small gap becomes a
    /// space, so the number of runs stays small. The text and each new run
    /// take from the budget of the document.
    fn push_run(&mut self, run: TextRun, from_actual_text: bool) {
        let source = self.document.source_bytes();
        if !self.budget.take_text(run.text.len() + 1, source) {
            self.stop();
            return;
        }
        if let Some(last) = self.out.runs.last_mut() {
            let size = last.font_size.max(run.font_size).max(0.1);
            let gap = run.x - last.end_x;
            let last_has_rtl = last.text.chars().any(is_strong_rtl);
            let run_has_rtl = run.text.chars().any(is_strong_rtl);
            let last_has_ltr = last.text.chars().any(is_strong_ltr);
            let run_has_ltr = run.text.chars().any(is_strong_ltr);
            let split_trailing_digit = last_has_ltr
                && last.text.ends_with(char::is_whitespace)
                && !run_has_ltr
                && !run_has_rtl
                && !run.text.ends_with(char::is_whitespace)
                && run.text.chars().any(is_digit_char);
            if last.mcid == run.mcid
                && last.is_artifact == run.is_artifact
                && last_has_rtl == run_has_rtl
                && !split_trailing_digit
                && (last.bold, last.italic, last.monospace) == (run.bold, run.italic, run.monospace)
                && (last.font_size - run.font_size).abs() < 0.05 * size
                && (last.y - run.y).abs() < 0.05 * size
                && gap > -0.1 * size
                && gap < 0.9 * size
            {
                if gap > 0.18 * size
                    && !last.text.ends_with(char::is_whitespace)
                    && !run.text.starts_with(char::is_whitespace)
                {
                    last.text.push(' ');
                }
                let start = last.text.len();
                last.text.push_str(&run.text);
                let end = last.text.len();
                if from_actual_text && let Some(ranges) = self.run_actual_ranges.last_mut() {
                    ranges.push(start..end);
                }
                last.end_x = run.end_x;
                return;
            }
        }
        if !self.budget.take_run() {
            self.stop();
            return;
        }
        let mut actual_ranges = Vec::new();
        if from_actual_text {
            actual_ranges.push(0..run.text.len());
        }
        self.out.runs.push(run);
        self.run_actual_ranges.push(actual_ranges);
    }

    fn push_rule(&mut self, x0: f64, y0: f64, x1: f64, y1: f64, horizontal: bool) {
        if self.out.rules.len() >= MAX_PAGE_RULES {
            return;
        }
        if !x0.is_finite() || !y0.is_finite() || !x1.is_finite() || !y1.is_finite() {
            return;
        }
        self.out.rules.push(PageRule {
            x0: x0.min(x1),
            y0: y0.min(y1),
            x1: x0.max(x1),
            y1: y0.max(y1),
            horizontal,
        });
    }

    fn push_graphic(&mut self, bbox: [f64; 4], is_image: bool) {
        if self.out.graphics.len() >= MAX_PAGE_GRAPHICS {
            return;
        }
        if !bbox.iter().all(|v| v.is_finite()) {
            return;
        }
        let w = bbox[2] - bbox[0];
        let h = bbox[3] - bbox[1];
        if (is_image && w >= 4.0 && h >= 4.0) || (!is_image && w >= 20.0 && h >= 16.0) {
            self.out.graphics.push(PageGraphic { bbox, is_image });
        }
    }

    fn paint_path(&mut self, close: bool, stroke: bool) {
        if let Some(path_bbox) = self.path.bbox {
            self.record_actual_path_bbox(path_bbox);
        }
        if !self.is_artifact() {
            if close
                && let (Some(cur), Some(start)) = (self.path.cur, self.path.start)
                && self.path.segments.len() < MAX_PATH_ITEMS
                && self.path.segments.last().is_none_or(|&(x0, y0, x1, y1)| {
                    !((x0 - start.0).abs() <= 1e-6
                        && (y0 - start.1).abs() <= 1e-6
                        && (x1 - cur.0).abs() <= 1e-6
                        && (y1 - cur.1).abs() <= 1e-6)
                })
            {
                self.path.segments.push((cur.0, cur.1, start.0, start.1));
            }
            let segments = std::mem::take(&mut self.path.segments);
            let rects = std::mem::take(&mut self.path.rects);
            let bbox = self.path.bbox;
            let has_curve = self.path.has_curve;

            const EDGE_EPS: f64 = 1.5;
            let mut had_non_axis_segment = false;
            for &(x0, y0, x1, y1) in &segments {
                let dx = (x1 - x0).abs();
                let dy = (y1 - y0).abs();
                if dx > EDGE_EPS && dy > EDGE_EPS {
                    had_non_axis_segment = true;
                } else if stroke {
                    if dy <= EDGE_EPS && dx >= 10.0 {
                        let ym = (y0 + y1) * 0.5;
                        self.push_rule(x0, ym, x1, ym, true);
                    } else if dx <= EDGE_EPS && dy >= 8.0 {
                        let xm = (x0 + x1) * 0.5;
                        self.push_rule(xm, y0, xm, y1, false);
                    }
                }
            }
            // Filled thin axis-aligned bar drawn with a closed multi-segment polygon
            // (never an open 2-point `m`+`l` segment painted with fill-only `f`/`F`/`f*`).
            if !stroke
                && segments.len() >= 3
                && !had_non_axis_segment
                && !has_curve
                && let Some([x0, y0, x1, y1]) = bbox
            {
                let w = x1 - x0;
                let h = y1 - y0;
                if h <= 4.0 && w >= 10.0 {
                    let ym = (y0 + y1) * 0.5;
                    self.push_rule(x0, ym, x1, ym, true);
                } else if w <= 4.0 && h >= 8.0 {
                    let xm = (x0 + x1) * 0.5;
                    self.push_rule(xm, y0, xm, y1, false);
                }
            }
            let mut emitted_rect_graphic = false;
            for [p0, p1, p2, p3] in rects {
                let edges = [(p0, p1), (p1, p2), (p2, p3), (p3, p0)];
                let x0 = p0.0.min(p1.0).min(p2.0).min(p3.0);
                let y0 = p0.1.min(p1.1).min(p2.1).min(p3.1);
                let x1 = p0.0.max(p1.0).max(p2.0).max(p3.0);
                let y1 = p0.1.max(p1.1).max(p2.1).max(p3.1);
                let w = x1 - x0;
                let h = y1 - y0;
                let all_axis_aligned = edges
                    .iter()
                    .all(|&(a, b)| (b.0 - a.0).abs() <= EDGE_EPS || (b.1 - a.1).abs() <= EDGE_EPS);
                if all_axis_aligned && h <= 4.0 && w >= 10.0 {
                    let ym = (y0 + y1) * 0.5;
                    self.push_rule(x0, ym, x1, ym, true);
                } else if all_axis_aligned && w <= 4.0 && h >= 8.0 {
                    let xm = (x0 + x1) * 0.5;
                    self.push_rule(xm, y0, xm, y1, false);
                } else {
                    if stroke {
                        for (a, b) in edges {
                            let dx = (b.0 - a.0).abs();
                            let dy = (b.1 - a.1).abs();
                            if dy <= EDGE_EPS && dx >= 10.0 {
                                let ym = (a.1 + b.1) * 0.5;
                                self.push_rule(a.0, ym, b.0, ym, true);
                            } else if dx <= EDGE_EPS && dy >= 8.0 {
                                let xm = (a.0 + b.0) * 0.5;
                                self.push_rule(xm, a.1, xm, b.1, false);
                            }
                        }
                    }
                    if w >= 20.0 && h >= 16.0 {
                        self.push_graphic([x0, y0, x1, y1], false);
                        emitted_rect_graphic = true;
                    }
                }
            }
            if (has_curve || had_non_axis_segment)
                && !emitted_rect_graphic
                && let Some(path_bbox) = bbox
            {
                self.push_graphic(path_bbox, false);
            }
        }
        self.path.clear();
    }

    fn image(&mut self) {
        if !self.is_artifact() {
            self.out.image_count += 1;
            let corners = [
                transform(&self.state.ctm, 0.0, 0.0),
                transform(&self.state.ctm, 1.0, 0.0),
                transform(&self.state.ctm, 0.0, 1.0),
                transform(&self.state.ctm, 1.0, 1.0),
            ];
            let mut x0 = f64::INFINITY;
            let mut y0 = f64::INFINITY;
            let mut x1 = f64::NEG_INFINITY;
            let mut y1 = f64::NEG_INFINITY;
            for (cx, cy) in corners {
                x0 = x0.min(cx);
                y0 = y0.min(cy);
                x1 = x1.max(cx);
                y1 = y1.max(cy);
            }
            self.push_graphic([x0, y0, x1, y1], true);
        } else {
            self.out.artifact_image_count += 1;
        }
    }

    fn draw_xobject(&mut self, name: &str, resources: &Rc<Dict>, depth: usize) -> Result<()> {
        let xobjects = self.document.lookup_dict(resources, "XObject")?;
        let Some(entry) = xobjects.get(name) else {
            return Ok(());
        };
        let id = entry.ref_id();
        let Object::Stream(stream) = self.document.resolve(entry)? else {
            return Ok(());
        };
        match stream.dict.get("Subtype").and_then(Object::as_name) {
            Some("Image") => self.image(),
            Some("Form") => {
                // A form that draws itself, directly or through other
                // forms, stops here.
                if depth >= MAX_FORM_DEPTH || id.is_some_and(|id| self.forms.contains(&id)) {
                    return Ok(());
                }
                // Each run of a form takes from the budget, also when the
                // form data is in the cache.
                if !self.budget.take_form_run() {
                    self.stop();
                    return Ok(());
                }
                let cached = id.and_then(|id| {
                    self.cache
                        .forms
                        .binary_search_by_key(&id, |&(k, _)| k)
                        .ok()
                        .map(|i| Rc::clone(&self.cache.forms[i].1))
                });
                let data = match cached {
                    Some(data) => data,
                    None => match self.document.decode_stream(&stream)? {
                        Ok(data) => {
                            let data = Rc::new(data);
                            if let Some(id) = id
                                && let Err(i) =
                                    self.cache.forms.binary_search_by_key(&id, |&(k, _)| k)
                            {
                                self.cache.forms.insert(i, (id, Rc::clone(&data)));
                            }
                            data
                        }
                        Err(_) => {
                            self.out.skipped_streams += 1;
                            return Ok(());
                        }
                    },
                };
                let form_resources = match self.document.lookup(&stream.dict, "Resources")? {
                    Object::Dict(dict) => dict,
                    _ => Rc::clone(resources),
                };
                let saved_state = self.state.clone();
                let saved_stack = self.stack.len();
                let saved_marked = self.marked.len();
                let saved_text = (self.text_matrix, self.line_matrix);
                let saved_path = std::mem::take(&mut self.path);
                if let Some(matrix) = self
                    .document
                    .lookup(&stream.dict, "Matrix")?
                    .as_array()
                    .and_then(matrix_of)
                {
                    self.state.ctm = multiply(&matrix, &self.state.ctm);
                }
                if let Some(id) = id {
                    self.forms.push(id);
                }
                let result = self.run(&data, &form_resources, depth + 1);
                if id.is_some() {
                    self.forms.pop();
                }
                self.state = saved_state;
                self.stack.truncate(saved_stack);
                self.marked.truncate(saved_marked);
                (self.text_matrix, self.line_matrix) = saved_text;
                self.path = saved_path;
                result?;
            }
            _ => {}
        }
        Ok(())
    }

    /// Skips an inline image: the key and value pairs, `ID`, the data
    /// and `EI`.
    fn inline_image(&mut self, parser: &mut Parser<'_>) {
        loop {
            match parser.lexer.next() {
                Ok(Some(Token::Keyword(b"ID"))) => break,
                Ok(Some(_)) => {}
                Ok(None) | Err(_) => return,
            }
        }
        let data = parser.lexer.data;
        let mut position = parser.lexer.pos + 1;
        while position + 2 <= data.len() {
            if data.get(position - 1).is_some_and(|&b| is_white(b))
                && data.get(position..).is_some_and(|s| s.starts_with(b"EI"))
                && data
                    .get(position + 2)
                    .is_none_or(|&b| is_white(b) || is_delimiter(b))
            {
                parser.lexer.pos = position + 2;
                self.image();
                return;
            }
            position += 1;
        }
        parser.lexer.pos = data.len();
        self.image();
    }
}

fn matrix_of(operands: &[Object]) -> Option<Matrix> {
    if operands.len() < 6 {
        return None;
    }
    let mut matrix = [0.0; 6];
    for (slot, operand) in matrix.iter_mut().zip(&operands[operands.len() - 6..]) {
        *slot = operand.as_f64()?;
    }
    Some(matrix)
}

fn is_combining_mark(c: char) -> bool {
    matches!(
        c,
        '\u{0300}'..='\u{036F}'
            | '\u{0591}'..='\u{05BD}'
            | '\u{05BF}'
            | '\u{05C1}'..='\u{05C2}'
            | '\u{05C4}'..='\u{05C5}'
            | '\u{05C7}'
            | '\u{0610}'..='\u{061A}'
            | '\u{064B}'..='\u{065F}'
            | '\u{0670}'
            | '\u{06D6}'..='\u{06DC}'
            | '\u{06DF}'..='\u{06E4}'
            | '\u{06E7}'..='\u{06E8}'
            | '\u{06EA}'..='\u{06ED}'
    )
}

/// Returns `true` when a BCP 47 language tag names a right-to-left language.
pub(crate) fn is_rtl_lang(lang: &str) -> bool {
    let primary = lang
        .trim()
        .split(['-', '_'])
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    matches!(
        primary.as_str(),
        "ar" | "he"
            | "iw"
            | "fa"
            | "ur"
            | "yi"
            | "ji"
            | "ps"
            | "sd"
            | "ug"
            | "dv"
            | "syr"
            | "ckb"
            | "azb"
            | "pnb"
    )
}

pub(crate) fn is_strong_rtl(c: char) -> bool {
    if is_combining_mark(c)
        || matches!(
            c,
            '\u{0660}'..='\u{0669}' | '\u{066B}' | '\u{066C}' | '\u{06F0}'..='\u{06F9}'
        )
    {
        return false;
    }
    matches!(
        c,
        '\u{0590}'..='\u{05FF}'
            | '\u{0600}'..='\u{06FF}'
            | '\u{0700}'..='\u{074F}'
            | '\u{0750}'..='\u{077F}'
            | '\u{0780}'..='\u{07BF}'
            | '\u{07C0}'..='\u{07FF}'
            | '\u{0800}'..='\u{085F}'
            | '\u{08A0}'..='\u{08FF}'
            | '\u{FB1D}'..='\u{FDFF}'
            | '\u{FE70}'..='\u{FEFF}'
    )
}

pub(crate) fn is_digit_char(c: char) -> bool {
    c.is_ascii_digit() || matches!(c, '\u{0660}'..='\u{0669}' | '\u{06F0}'..='\u{06F9}')
}

pub(crate) fn is_strong_ltr(c: char) -> bool {
    c.is_alphabetic() && !is_strong_rtl(c) && !is_combining_mark(c)
}

fn mirror_bidi_char(c: char) -> char {
    match c {
        '(' => ')',
        ')' => '(',
        '[' => ']',
        ']' => '[',
        '{' => '}',
        '}' => '{',
        '<' => '>',
        '>' => '<',
        '«' => '»',
        '»' => '«',
        _ => c,
    }
}

fn is_number_separator(clusters: &[(String, bool)]) -> bool {
    clusters.len() == 1
        && matches!(
            clusters[0].0.as_str(),
            "." | "," | ":" | "/" | "\u{066B}" | "\u{066C}"
        )
}

fn slice_actual_ranges(
    ranges: &[std::ops::Range<usize>],
    start: usize,
    end: usize,
) -> Vec<std::ops::Range<usize>> {
    ranges
        .iter()
        .filter_map(|r| {
            let s = r.start.max(start);
            let e = r.end.min(end);
            (s < e).then(|| s - start..e - start)
        })
        .collect()
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum BidiClass {
    Rtl,
    Ltr,
    Digit,
    Neutral,
}

/// Converts visual left-to-right RTL text extracted from a PDF content stream
/// back into logical Unicode order while keeping combining marks attached to
/// their base characters and preserving embedded LTR words and numbers.
#[cfg(test)]
fn visual_rtl_to_logical(text: &str) -> String {
    visual_rtl_to_logical_with_base(text, &[], false)
}

fn visual_rtl_to_logical_with_actual(
    text: &str,
    actual_ranges: &[std::ops::Range<usize>],
) -> String {
    visual_rtl_to_logical_with_base(text, actual_ranges, false)
}

fn visual_rtl_to_logical_with_base(
    text: &str,
    actual_ranges: &[std::ops::Range<usize>],
    rtl_base: bool,
) -> String {
    if !text.chars().any(is_strong_rtl) {
        return text.to_owned();
    }
    let mut chars: Vec<(char, bool)> = Vec::new();
    let mut range_idx = 0usize;
    for (byte_idx, c) in text.char_indices() {
        while range_idx < actual_ranges.len() && actual_ranges[range_idx].end <= byte_idx {
            range_idx += 1;
        }
        let from_actual = actual_ranges
            .get(range_idx)
            .is_some_and(|r| r.start <= byte_idx && byte_idx < r.end);
        chars.push((c, from_actual));
    }
    let mut clusters: Vec<(String, bool, BidiClass)> = Vec::with_capacity(chars.len());
    let mut idx = 0usize;
    while idx < chars.len() {
        let (c, from_actual) = chars[idx];
        if is_combining_mark(c) {
            // In visual RTL streams, combining marks precede their RTL base in
            // reversed order. Attach the mark run to the following RTL base and
            // restore logical mark order after the base.
            let mark_start = idx;
            while idx < chars.len() && is_combining_mark(chars[idx].0) {
                idx += 1;
            }
            if idx < chars.len() && is_strong_rtl(chars[idx].0) {
                let (base, base_actual) = chars[idx];
                idx += 1;
                let mut cluster = String::new();
                cluster.push(base);
                if let Some(marks) = chars.get(mark_start..idx - 1) {
                    for &(m, _) in marks.iter().rev() {
                        cluster.push(m);
                    }
                }
                clusters.push((cluster, base_actual, BidiClass::Rtl));
            } else if let Some((prev, _, _)) = clusters.last_mut() {
                if let Some(marks) = chars.get(mark_start..idx) {
                    for &(m, _) in marks {
                        prev.push(m);
                    }
                }
            } else {
                let s: String = chars
                    .get(mark_start..idx)
                    .unwrap_or(&[])
                    .iter()
                    .map(|&(m, _)| m)
                    .collect();
                clusters.push((s, from_actual, BidiClass::Neutral));
            }
            continue;
        }
        idx += 1;
        if is_strong_rtl(c) {
            clusters.push((c.to_string(), from_actual, BidiClass::Rtl));
        } else if is_strong_ltr(c) {
            let mut cluster = c.to_string();
            if idx < chars.len() && is_combining_mark(chars[idx].0) {
                let mut peek = idx;
                while peek < chars.len() && is_combining_mark(chars[peek].0) {
                    peek += 1;
                }
                if !(peek < chars.len() && is_strong_rtl(chars[peek].0)) {
                    if let Some(marks) = chars.get(idx..peek) {
                        for &(m, _) in marks {
                            cluster.push(m);
                        }
                    }
                    idx = peek;
                }
            }
            clusters.push((cluster, from_actual, BidiClass::Ltr));
        } else if is_digit_char(c) {
            clusters.push((c.to_string(), from_actual, BidiClass::Digit));
        } else {
            clusters.push((c.to_string(), from_actual, BidiClass::Neutral));
        }
    }

    // Group adjacent clusters of the same BidiClass into tokens.
    let mut raw_tokens: Vec<(BidiClass, Vec<(String, bool)>)> = Vec::new();
    for (cluster, from_actual, class) in clusters {
        if let Some((last_class, list)) = raw_tokens.last_mut()
            && *last_class == class
        {
            list.push((cluster, from_actual));
            continue;
        }
        raw_tokens.push((class, vec![(cluster, from_actual)]));
    }

    // Merge common numeric separators between digit runs (UAX #9 W4/W6) so
    // decimals, grouped numbers, and times such as `45.6` stay forward.
    let mut tokens: Vec<(BidiClass, Vec<(String, bool)>)> = Vec::with_capacity(raw_tokens.len());
    let mut ti = 0usize;
    while ti < raw_tokens.len() {
        let mut cur = std::mem::take(&mut raw_tokens[ti].1);
        let class = raw_tokens[ti].0;
        if class == BidiClass::Digit {
            while ti + 2 < raw_tokens.len()
                && raw_tokens[ti + 1].0 == BidiClass::Neutral
                && is_number_separator(&raw_tokens[ti + 1].1)
                && raw_tokens[ti + 2].0 == BidiClass::Digit
            {
                cur.extend(std::mem::take(&mut raw_tokens[ti + 1].1));
                cur.extend(std::mem::take(&mut raw_tokens[ti + 2].1));
                ti += 2;
            }
        }
        tokens.push((class, cur));
        ti += 1;
    }

    let has_ltr = tokens.iter().any(|(c, _)| *c == BidiClass::Ltr);
    let mut out = String::with_capacity(text.len());
    if rtl_base || !has_ltr {
        let leading_ws = text.bytes().take_while(|b| b.is_ascii_whitespace()).count();
        let trailing_ws = text
            .get(leading_ws..)
            .unwrap_or("")
            .bytes()
            .rev()
            .take_while(|b| b.is_ascii_whitespace())
            .count();
        let core_end = text.len().saturating_sub(trailing_ws);
        if leading_ws > 0 || trailing_ws > 0 {
            out.push_str(text.get(..leading_ws).unwrap_or(""));
            if leading_ws < core_end {
                let core = text.get(leading_ws..core_end).unwrap_or("");
                if actual_ranges.is_empty() {
                    out.push_str(&visual_rtl_to_logical_with_base(core, &[], rtl_base));
                } else {
                    let shifted = slice_actual_ranges(actual_ranges, leading_ws, core_end);
                    out.push_str(&visual_rtl_to_logical_with_base(core, &shifted, rtl_base));
                }
            }
            out.push_str(text.get(core_end..).unwrap_or(""));
            return out;
        }
        if !has_ltr {
            emit_reversed_rtl_span(&tokens, &mut out);
            return out;
        }
        // Mixed RTL + LTR in an RTL-base visual line: group contiguous LTR
        // tokens (including numbers/neutrals strictly between two LTR tokens),
        // then reverse the groups so RTL comes first while LTR sub-sequences
        // stay forward.
        let mut groups: Vec<(bool, std::ops::Range<usize>)> = Vec::new();
        let mut idx = 0usize;
        while idx < tokens.len() {
            if tokens[idx].0 == BidiClass::Ltr {
                let mut end = idx + 1;
                let mut scan = idx + 1;
                while let Some((cls, _)) = tokens.get(scan) {
                    if *cls == BidiClass::Rtl {
                        break;
                    }
                    // UAX #9 W7: digits directly attached to an LTR token
                    // (e.g. `X1`, `v2.0` without intervening whitespace) stay
                    // forward inside the same LTR group, whereas a space-separated
                    // number between LTR and RTL (e.g. `English 42 עברית`) stays
                    // its own RTL-level group.
                    if *cls == BidiClass::Ltr || (*cls == BidiClass::Digit && scan == end) {
                        end = scan + 1;
                    }
                    scan += 1;
                }
                groups.push((true, idx..end));
                idx = end;
            } else {
                groups.push((false, idx..idx + 1));
                idx += 1;
            }
        }
        for (is_ltr_group, range) in groups.into_iter().rev() {
            if is_ltr_group {
                for (_, list) in tokens.get(range).unwrap_or_default() {
                    for (cluster, _) in list {
                        out.push_str(cluster);
                    }
                }
            } else {
                emit_reversed_rtl_span(tokens.get(range).unwrap_or_default(), &mut out);
            }
        }
        return out;
    }
    let mut i = 0usize;
    while i < tokens.len() {
        if tokens.get(i).is_some_and(|t| t.0 == BidiClass::Rtl) {
            // Extend through neutral/digit tokens as long as another Rtl token follows
            // without any intervening Ltr token.
            let mut end = i + 1;
            let mut scan = i + 1;
            while let Some(tok) = tokens.get(scan) {
                if tok.0 == BidiClass::Ltr {
                    break;
                }
                if tok.0 == BidiClass::Rtl {
                    end = scan + 1;
                }
                scan += 1;
            }
            emit_reversed_rtl_span(tokens.get(i..end).unwrap_or_default(), &mut out);
            i = end;
        } else {
            if let Some(tok) = tokens.get(i) {
                for (cluster, _) in &tok.1 {
                    out.push_str(cluster);
                }
            }
            i += 1;
        }
    }
    out
}

fn emit_reversed_rtl_span(tokens: &[(BidiClass, Vec<(String, bool)>)], out: &mut String) {
    for (class, list) in tokens.iter().rev() {
        match class {
            BidiClass::Rtl => {
                for (cluster, _) in list.iter().rev() {
                    out.push_str(cluster);
                }
            }
            BidiClass::Neutral => {
                for (cluster, from_actual) in list.iter().rev() {
                    if *from_actual {
                        out.push_str(cluster);
                    } else {
                        for c in cluster.chars() {
                            out.push(mirror_bidi_char(c));
                        }
                    }
                }
            }
            BidiClass::Digit | BidiClass::Ltr => {
                for (cluster, _) in list {
                    out.push_str(cluster);
                }
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum StrongDir {
    Ltr,
    Rtl,
}

/// Decides whether a visual left-to-right horizontal segment containing strong
/// RTL text has an RTL paragraph base direction (as opposed to an LTR line
/// with an embedded RTL phrase such as `"Hello עברית world"`).
pub(crate) fn segment_is_rtl_base(runs: &[&TextRun], page_box: [f64; 4], doc_is_rtl: bool) -> bool {
    let mut first_strong: Option<StrongDir> = None;
    let mut last_strong: Option<StrongDir> = None;
    let mut rtl_chars = 0usize;
    let mut ltr_chars = 0usize;
    let mut seen_ltr = false;
    let mut seen_digit_after_ltr = false;
    let mut has_middle_num = false;

    for run in runs {
        for c in run.text.chars() {
            if is_strong_rtl(c) {
                rtl_chars += 1;
                if first_strong.is_none() {
                    first_strong = Some(StrongDir::Rtl);
                }
                last_strong = Some(StrongDir::Rtl);
                if seen_digit_after_ltr {
                    has_middle_num = true;
                }
            } else if is_strong_ltr(c) {
                ltr_chars += 1;
                if first_strong.is_none() {
                    first_strong = Some(StrongDir::Ltr);
                }
                last_strong = Some(StrongDir::Ltr);
                seen_ltr = true;
            } else if is_digit_char(c) && seen_ltr && !has_middle_num {
                seen_digit_after_ltr = true;
            }
        }
    }
    if rtl_chars == 0 {
        return false;
    }
    match (first_strong, last_strong) {
        (Some(StrongDir::Rtl), Some(StrongDir::Rtl)) => true,
        (Some(StrongDir::Ltr), Some(StrongDir::Ltr)) => false,
        _ => {
            let size = runs
                .iter()
                .map(|r| r.font_size)
                .fold(0.0f64, f64::max)
                .max(1.0);
            let page_w = (page_box[2] - page_box[0]).max(0.0);
            if page_w > 0.0 {
                let seg_x0 = runs.first().map_or(0.0, |r| r.x);
                let seg_x1 = runs.last().map_or(0.0, |r| r.end_x.max(r.x));
                let seg_w = (seg_x1 - seg_x0).max(0.0);
                let left_gap = (seg_x0 - page_box[0]).max(0.0);
                let right_gap = (page_box[2] - seg_x1).max(0.0);
                if seg_w < page_w * 0.78 {
                    if right_gap + 2.0 * size < left_gap {
                        return true;
                    }
                    if left_gap + 2.0 * size < right_gap {
                        return false;
                    }
                }
            }
            if doc_is_rtl {
                return true;
            }
            if first_strong == Some(StrongDir::Ltr)
                && last_strong == Some(StrongDir::Rtl)
                && has_middle_num
            {
                return true;
            }
            rtl_chars >= ltr_chars
        }
    }
}

/// Partitions a visual left-to-right slice of runs on an RTL-base line into
/// logical reordering groups: contiguous strong-LTR runs (including neutral or
/// numeric runs strictly between two strong-LTR runs) form one forward group,
/// while every other run is a singleton group.
pub(crate) fn rtl_visual_groups(runs: &[&TextRun]) -> Vec<std::ops::Range<usize>> {
    let mut groups = Vec::with_capacity(runs.len());
    let mut idx = 0usize;
    while idx < runs.len() {
        let is_ltr_only =
            |r: &TextRun| r.text.chars().any(is_strong_ltr) && !r.text.chars().any(is_strong_rtl);
        if is_ltr_only(runs[idx]) {
            let mut end = idx + 1;
            let mut scan = idx + 1;
            while let Some(curr) = runs.get(scan) {
                if curr.text.chars().any(is_strong_rtl) {
                    break;
                }
                if curr.text.chars().any(is_strong_ltr) {
                    end = scan + 1;
                }
                scan += 1;
            }
            groups.push(idx..end);
            idx = end;
        } else {
            groups.push(idx..idx + 1);
            idx += 1;
        }
    }
    groups
}

/// Swaps outer leading/trailing ASCII whitespace around `core` when reversing
/// an RTL-level run between visual and logical order.
fn rebuild_with_swapped_ws(raw: &str, core: &str) -> String {
    let lead = raw.starts_with(char::is_whitespace);
    let trail = raw.ends_with(char::is_whitespace);
    let mut rebuilt = String::with_capacity(raw.len());
    if trail && !core.is_empty() {
        rebuilt.push(' ');
    }
    rebuilt.push_str(core);
    if lead && !core.is_empty() {
        rebuilt.push(' ');
    }
    if core.is_empty() && (lead || trail) {
        rebuilt.push(' ');
    }
    rebuilt
}

/// Reorders visual-order RTL text runs extracted from PDF content streams back
/// into logical Unicode order (both within each run and across adjacent runs
/// on the same baseline with the same marked-content context).
fn normalize_rtl_runs(
    runs: &mut [TextRun],
    actual_ranges: &[Vec<std::ops::Range<usize>>],
    page_box: [f64; 4],
    doc_is_rtl: bool,
    page_index: usize,
    mcid_dirs: &HashMap<(usize, i64), bool>,
) {
    if !runs.iter().any(|run| run.text.chars().any(is_strong_rtl)) {
        return;
    }
    let mut line_start = 0usize;
    while line_start < runs.len() {
        let mut line_end = line_start + 1;
        while line_end < runs.len() {
            let prev = &runs[line_end - 1];
            let curr = &runs[line_end];
            let size = prev.font_size.max(curr.font_size).max(0.1);
            if prev.mcid == curr.mcid
                && prev.is_artifact == curr.is_artifact
                && (prev.y - curr.y).abs() <= 0.4 * size
            {
                line_end += 1;
            } else {
                break;
            }
        }
        // Split each baseline into contiguous horizontal segments so wide
        // column/table gaps are never reordered across cells.
        let mut seg_start = line_start;
        while seg_start < line_end {
            let mut seg_end = seg_start + 1;
            while seg_end < line_end {
                let prev = &runs[seg_end - 1];
                let curr = &runs[seg_end];
                let size = prev.font_size.max(curr.font_size).max(0.1);
                if curr.x + 0.5 < prev.x || curr.x - prev.end_x >= 2.5 * size {
                    break;
                }
                seg_end += 1;
            }
            let has_rtl = runs[seg_start..seg_end]
                .iter()
                .any(|r| r.text.chars().any(is_strong_rtl));
            if !has_rtl {
                seg_start = seg_end;
                continue;
            }
            let rtl_base = runs[seg_start]
                .mcid
                .and_then(|mcid| mcid_dirs.get(&(page_index, mcid)).copied())
                .unwrap_or_else(|| {
                    let refs: Vec<&TextRun> = runs[seg_start..seg_end].iter().collect();
                    segment_is_rtl_base(&refs, page_box, doc_is_rtl)
                });
            let seg = &mut runs[seg_start..seg_end];
            let seg_actual = actual_ranges.get(seg_start..seg_end);
            if rtl_base {
                if seg.len() == 1 {
                    let ranges = seg_actual
                        .and_then(|sa| sa.first())
                        .map(Vec::as_slice)
                        .unwrap_or(&[]);
                    seg[0].text = visual_rtl_to_logical_with_base(&seg[0].text, ranges, true);
                    seg[0].rtl_ordered = true;
                } else {
                    let groups = {
                        let refs: Vec<&TextRun> = seg.iter().collect();
                        rtl_visual_groups(&refs)
                    };
                    let start_x = seg.first().map_or(0.0, |r| r.x);
                    let widths: Vec<f64> = seg.iter().map(|r| (r.end_x - r.x).max(0.0)).collect();
                    let gaps: Vec<f64> = seg
                        .windows(2)
                        .filter_map(|pair| match pair {
                            [a, b] => Some((b.x - a.end_x).max(0.0)),
                            _ => None,
                        })
                        .collect();

                    for group in &groups {
                        if group.len() == 1 {
                            let i = group.start;
                            let run = &mut seg[i];
                            let ranges = seg_actual
                                .and_then(|sa| sa.get(i))
                                .map(Vec::as_slice)
                                .unwrap_or(&[]);
                            let trimmed_start = run.text.trim_start();
                            let trim_left = run.text.len() - trimmed_start.len();
                            let trimmed = trimmed_start.trim_end();
                            let trim_right = trim_left + trimmed.len();
                            let core = if trimmed.chars().any(is_strong_rtl) {
                                if ranges.is_empty() {
                                    visual_rtl_to_logical_with_base(trimmed, &[], true)
                                } else {
                                    let shifted =
                                        slice_actual_ranges(ranges, trim_left, trim_right);
                                    visual_rtl_to_logical_with_base(trimmed, &shifted, true)
                                }
                            } else {
                                trimmed.to_owned()
                            };
                            run.text = rebuild_with_swapped_ws(&run.text, &core);
                        } else {
                            // Keep multi-run LTR phrase order intact; swap only outer
                            // leading/trailing spaces of the whole group.
                            let first_lead = seg[group.start].text.starts_with(char::is_whitespace);
                            let last_trail = seg[group.end - 1].text.ends_with(char::is_whitespace);
                            if first_lead != last_trail {
                                if first_lead {
                                    let trimmed = seg[group.start].text.trim_start().to_owned();
                                    seg[group.start].text = trimmed;
                                } else {
                                    seg[group.start].text.insert(0, ' ');
                                }
                                if last_trail {
                                    let trimmed = seg[group.end - 1].text.trim_end().to_owned();
                                    seg[group.end - 1].text = trimmed;
                                } else {
                                    seg[group.end - 1].text.push(' ');
                                }
                            }
                        }
                    }

                    // Build logical index order by reversing the groups while keeping
                    // each group's internal order intact.
                    let mut order: Vec<usize> = Vec::with_capacity(seg.len());
                    for group in groups.into_iter().rev() {
                        order.extend(group);
                    }
                    let orig_runs: Vec<TextRun> = seg.to_vec();
                    let mut cursor = start_x;
                    for (pos, &orig_idx) in order.iter().enumerate() {
                        let mut r = orig_runs[orig_idx].clone();
                        let w = widths[orig_idx];
                        r.x = cursor;
                        r.end_x = cursor + w;
                        r.rtl_ordered = true;
                        cursor = r.end_x;
                        if let Some(&next_orig) = order.get(pos + 1) {
                            let lo = orig_idx.min(next_orig);
                            if let Some(&g) = gaps.get(lo) {
                                cursor += g;
                            }
                        }
                        seg[pos] = r;
                    }
                }
            } else {
                // LTR-base line with embedded RTL span(s): reverse contiguous
                // RTL embedding spans (including preceding level-2 digit runs
                // whose separating space sits on the leading edge of the RTL
                // run, and digit/neutral runs bridged between RTL runs) and
                // convert individual RTL runs in place.
                let mut idx = 0usize;
                let mut prev_end = 0usize;
                while idx < seg.len() {
                    if !seg
                        .get(idx)
                        .is_some_and(|r| r.text.chars().any(is_strong_rtl))
                    {
                        idx += 1;
                        continue;
                    }
                    let mut start = idx;
                    if !seg[idx].text.chars().any(is_strong_ltr) {
                        let mut back = idx;
                        while back > prev_end && seg[back].text.starts_with(char::is_whitespace) {
                            let prev = &seg[back - 1];
                            let prev_has_ltr = prev.text.chars().any(is_strong_ltr);
                            let prev_has_rtl = prev.text.chars().any(is_strong_rtl);
                            if prev_has_ltr
                                || prev_has_rtl
                                || prev.text.ends_with(char::is_whitespace)
                                || !prev.text.chars().any(is_digit_char)
                            {
                                break;
                            }
                            start = back - 1;
                            back -= 1;
                            // Continue across an immediately preceding neutral
                            // separator run (e.g. `, `) if another level-2
                            // digit run sits before it.
                            if back > prev_end + 1
                                && seg[back - 1].text.starts_with(char::is_whitespace)
                                && !seg[back - 1].text.chars().any(is_strong_ltr)
                                && !seg[back - 1].text.chars().any(is_strong_rtl)
                                && !seg[back - 1].text.chars().any(is_digit_char)
                                && !seg[back - 1].text.ends_with(char::is_whitespace)
                            {
                                back -= 1;
                            }
                        }
                    }
                    let mut end = idx + 1;
                    let mut scan = idx + 1;
                    while let Some(curr) = seg.get(scan) {
                        let run_has_rtl = curr.text.chars().any(is_strong_rtl);
                        let run_has_ltr = curr.text.chars().any(is_strong_ltr);
                        if run_has_rtl && !run_has_ltr {
                            end = scan + 1;
                            scan += 1;
                        } else if !run_has_ltr {
                            scan += 1;
                        } else {
                            break;
                        }
                    }
                    if end - start >= 2
                        && !seg
                            .get(idx)
                            .is_some_and(|r| r.text.chars().any(is_strong_ltr))
                    {
                        if let Some(slice) = seg.get_mut(start..end) {
                            let start_x = slice.first().map_or(0.0, |r| r.x);
                            let widths: Vec<f64> =
                                slice.iter().map(|r| (r.end_x - r.x).max(0.0)).collect();
                            let gaps: Vec<f64> = slice
                                .windows(2)
                                .filter_map(|pair| match pair {
                                    [a, b] => Some((b.x - a.end_x).max(0.0)),
                                    _ => None,
                                })
                                .collect();
                            for (offset, run) in slice.iter_mut().enumerate() {
                                let ranges = seg_actual
                                    .and_then(|la| la.get(start + offset))
                                    .map(Vec::as_slice)
                                    .unwrap_or(&[]);
                                let trimmed_start = run.text.trim_start();
                                let trim_left = run.text.len() - trimmed_start.len();
                                let trimmed = trimmed_start.trim_end();
                                let trim_right = trim_left + trimmed.len();
                                let core = if ranges.is_empty() {
                                    visual_rtl_to_logical_with_actual(trimmed, &[])
                                } else {
                                    let shifted =
                                        slice_actual_ranges(ranges, trim_left, trim_right);
                                    visual_rtl_to_logical_with_actual(trimmed, &shifted)
                                };
                                run.text = rebuild_with_swapped_ws(&run.text, &core);
                            }
                            slice.reverse();
                            let mut cursor = start_x;
                            for (k, run) in slice.iter_mut().enumerate() {
                                let w = widths
                                    .len()
                                    .checked_sub(1 + k)
                                    .and_then(|j| widths.get(j).copied())
                                    .unwrap_or(0.0);
                                run.x = cursor;
                                run.end_x = cursor + w;
                                cursor = run.end_x;
                                if let Some(g) = gaps
                                    .len()
                                    .checked_sub(1 + k)
                                    .and_then(|j| gaps.get(j).copied())
                                {
                                    cursor += g;
                                }
                            }
                        }
                    } else if let Some(slice) = seg.get_mut(idx..end) {
                        for (offset, run) in slice.iter_mut().enumerate() {
                            let ranges = seg_actual
                                .and_then(|la| la.get(idx + offset))
                                .map(Vec::as_slice)
                                .unwrap_or(&[]);
                            run.text = visual_rtl_to_logical_with_actual(&run.text, ranges);
                        }
                    }
                    prev_end = end;
                    idx = end;
                }
                for run in seg.iter_mut() {
                    run.rtl_ordered = true;
                }
            }
            seg_start = seg_end;
        }
        line_start = line_end;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn single_page_content(stream_body: &str) -> PageContent {
        let mut objects = vec![
            b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
            b"<< /Type /Pages /Kids [3 0 R] /Count 1 /MediaBox [0 0 612 792] >>".to_vec(),
            b"<< /Type /Page /Parent 2 0 R /Contents 4 0 R >>".to_vec(),
        ];
        let mut s = format!("<< /Length {} >>\nstream\n", stream_body.len()).into_bytes();
        s.extend_from_slice(stream_body.as_bytes());
        s.extend_from_slice(b"\nendstream");
        objects.push(s);

        let mut pdf = b"%PDF-1.4\n".to_vec();
        let mut offsets = Vec::new();
        for (i, body) in objects.iter().enumerate() {
            offsets.push(pdf.len());
            pdf.extend(format!("{} 0 obj\n", i + 1).bytes());
            pdf.extend_from_slice(body);
            pdf.extend_from_slice(b"\nendobj\n");
        }
        let start = pdf.len();
        pdf.extend(format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).bytes());
        for off in offsets {
            pdf.extend(format!("{off:010} 00000 n \n").bytes());
        }
        pdf.extend(
            format!(
                "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{start}\n%%EOF\n",
                objects.len() + 1
            )
            .bytes(),
        );
        let ctx = weavon_core::Context::pure();
        let mut budget = Budget::new(&ctx);
        let mut doc = Document::open(&pdf, &ctx).expect("open pdf");
        let pages = doc.pages().expect("pages");
        let mut cache = ResourceCache::default();
        interpret(&mut doc, &mut cache, &mut budget, &pages[0]).expect("interpret")
    }

    #[test]
    fn multiplies_matrices_in_pdf_order() {
        let scale = [2.0, 0.0, 0.0, 2.0, 0.0, 0.0];
        let shift = [1.0, 0.0, 0.0, 1.0, 10.0, 20.0];
        assert_eq!(multiply(&scale, &shift), [2.0, 0.0, 0.0, 2.0, 10.0, 20.0]);
        assert_eq!(multiply(&shift, &scale), [2.0, 0.0, 0.0, 2.0, 20.0, 40.0]);
    }

    #[test]
    fn rotated_and_sheared_rects_emit_only_axis_aligned_rules() {
        // 45-degree rotated stroked rectangle: zero axis-aligned edges -> zero rules.
        let rotated =
            single_page_content("q 0.7071 0.7071 -0.7071 0.7071 200 400 cm 0 0 80 40 re S Q\n");
        assert!(
            rotated.rules.is_empty(),
            "rotated re must emit no rules: {:?}",
            rotated.rules
        );

        // Sheared thin filled bar: diagonal long edges -> zero rules.
        let sheared_bar = single_page_content("q 1 0.5 0 1 100 400 cm 0 0 100 2 re f Q\n");
        assert!(
            sheared_bar.rules.is_empty(),
            "sheared thin bar must emit no rules: {:?}",
            sheared_bar.rules
        );

        // Sheared stroked parallelogram: vertical edges stay vertical, top/bottom are sheared.
        let sheared_box = single_page_content("q 1 0.5 0 1 100 200 cm 0 0 60 40 re S Q\n");
        assert_eq!(
            sheared_box.rules.len(),
            2,
            "only the 2 vertical edges should emit rules: {:?}",
            sheared_box.rules
        );
        assert!(sheared_box.rules.iter().all(|r| !r.horizontal));

        // 90-degree rotated thin filled bar is axis-aligned -> 1 vertical rule.
        let rot90_bar = single_page_content("q 0 1 -1 0 300 400 cm 0 0 80 2 re f Q\n");
        assert_eq!(rot90_bar.rules.len(), 1, "{:?}", rot90_bar.rules);
        assert!(!rot90_bar.rules[0].horizontal);
    }

    #[test]
    fn open_two_point_segments_require_stroke_for_rules() {
        // Fill-only open 2-point segments paint nothing in PDF and must emit zero rules.
        let fill_only = single_page_content(
            "72 500 m 300 500 l f\n\
             72 480 m 300 480 l F\n\
             72 460 m 300 460 l f*\n",
        );
        assert!(
            fill_only.rules.is_empty(),
            "fill-only 2-point segments must emit no rules: {:?}",
            fill_only.rules
        );

        // All stroke painting operators emit horizontal rules for 2-point segments.
        let stroked = single_page_content(
            "72 440 m 300 440 l S\n\
             72 420 m 300 420 l s\n\
             72 400 m 300 400 l B\n\
             72 380 m 300 380 l B*\n\
             72 360 m 300 360 l b\n\
             72 340 m 300 340 l b*\n",
        );
        assert_eq!(stroked.rules.len(), 6, "{:?}", stroked.rules);
        assert!(stroked.rules.iter().all(|r| r.horizontal));
    }

    #[test]
    fn reverses_visual_rtl_runs_back_to_logical_unicode_order() {
        // Pure Hebrew word in visual LTR order -> logical order.
        assert_eq!(visual_rtl_to_logical("תירבע"), "עברית");
        // Multi-word Arabic sentence in visual LTR order -> logical order.
        assert_eq!(visual_rtl_to_logical("ملاعلاب ابحرم"), "مرحبا بالعالم");
        // Mixed LTR + RTL keeps LTR words forward and reverses RTL segment.
        assert_eq!(
            visual_rtl_to_logical("Hello תירבע world"),
            "Hello עברית world"
        );
        assert_eq!(
            visual_rtl_to_logical("Hello ملاعلاب ابحرم world"),
            "Hello مرحبا بالعالم world"
        );
        // Embedded digits inside an RTL sentence remain forward.
        assert_eq!(
            visual_rtl_to_logical("ملاعلاب 123 ابحرم"),
            "مرحبا 123 بالعالم"
        );
        // Leading visual punctuation on a pure-RTL run moves to logical end.
        assert_eq!(visual_rtl_to_logical(".ملاعلاب ابحرم"), "مرحبا بالعالم.");
        // Decimal numbers and grouped numbers inside RTL stay forward.
        assert_eq!(
            visual_rtl_to_logical("ملاعلاب 45.6 ابحرم"),
            "مرحبا 45.6 بالعالم"
        );
        assert_eq!(
            visual_rtl_to_logical("ملاعلاب 1,234.56 ابحرم"),
            "مرحبا 1,234.56 بالعالم"
        );
        // External PDFs with raw visual-glyph `/ToUnicode` brackets mirror back to logical order.
        assert_eq!(visual_rtl_to_logical("(نيسوق نيب صن)"), "(نص بين قوسين)");
        assert_eq!(visual_rtl_to_logical("[عبرم]"), "[مربع]");
        // Runs whose brackets came from `/ActualText` (such as Weavon's embedded PDF output)
        // already carry logical brackets and must not be double-mirrored.
        let actual_parens = ")نيسوق نيب صن(";
        assert_eq!(
            visual_rtl_to_logical_with_actual(
                actual_parens,
                &[0..1, actual_parens.len() - 1..actual_parens.len()]
            ),
            "(نص بين قوسين)"
        );
        // Arabic decimal (U+066B) and thousands (U+066C) separators stay numeric, not strong RTL.
        assert_eq!(visual_rtl_to_logical("١٢\u{066B}٣"), "١٢\u{066B}٣");
        assert_eq!(
            visual_rtl_to_logical("ملاعلاب ١٢\u{066B}٣ ابحرم"),
            "مرحبا ١٢\u{066B}٣ بالعالم"
        );
        assert_eq!(
            visual_rtl_to_logical("ملاعلاب ١\u{066C}٢٣٤\u{066B}٥٦ ابحرم"),
            "مرحبا ١\u{066C}٢٣٤\u{066B}٥٦ بالعالم"
        );
        // Arabic harakat and Hebrew niqqud attach to the following RTL base in visual order.
        let visual_ar_harakat: String = "الأَلِفُ مَعَ".chars().rev().collect();
        assert_eq!(visual_rtl_to_logical(&visual_ar_harakat), "الأَلِفُ مَعَ");
        let visual_he_niqqud: String = "שָׁלוֹם".chars().rev().collect();
        assert_eq!(visual_rtl_to_logical(&visual_he_niqqud), "שָׁלוֹם");
        // Multi-run RTL line reorders runs from visual left-to-right to logical order.
        let mut runs = vec![
            TextRun {
                text: "ملاعلاب".into(),
                x: 72.0,
                y: 700.0,
                end_x: 112.0,
                font_size: 11.0,
                bold: false,
                italic: false,
                monospace: false,
                mcid: Some(0),
                is_artifact: false,
                rtl_ordered: false,
            },
            TextRun {
                text: "ابحرم".into(),
                x: 118.0,
                y: 700.0,
                end_x: 150.0,
                font_size: 11.0,
                bold: true,
                italic: false,
                monospace: false,
                mcid: Some(0),
                is_artifact: false,
                rtl_ordered: false,
            },
        ];
        normalize_rtl_runs(
            &mut runs,
            &[],
            [0.0, 0.0, 612.0, 792.0],
            false,
            0,
            &HashMap::new(),
        );
        assert_eq!(runs[0].text, "مرحبا");
        assert!(runs[0].bold);
        assert_eq!(runs[1].text, "بالعالم");
        assert!(!runs[1].bold);
        assert!((runs[0].x - 72.0).abs() < 0.01);
        assert!((runs[1].end_x - 150.0).abs() < 0.01);
    }

    #[test]
    fn combining_mark_run_after_ltr_scans_linearly() {
        let marks: String = std::iter::repeat_n('\u{0301}', 10_000).collect();
        let input = format!("a{marks} תירבע");
        let expected = format!("a{marks} עברית");
        assert_eq!(visual_rtl_to_logical(&input), expected);

        // Marks immediately preceding an RTL base still attach to the RTL base.
        let rtl_marks: String = std::iter::repeat_n('\u{05B8}', 4).collect();
        let mixed = format!("a{rtl_marks}תירבע");
        let out = visual_rtl_to_logical(&mixed);
        assert!(out.starts_with('a'), "{out:?}");
        assert!(out.contains("ת\u{05B8}\u{05B8}\u{05B8}\u{05B8}"), "{out:?}");
    }

    #[test]
    fn normalize_rtl_runs_distinguishes_raw_tounicode_from_actual_text_brackets() {
        let mut raw_runs = vec![TextRun {
            text: "(نيسوق نيب صن)".into(),
            x: 72.0,
            y: 700.0,
            end_x: 150.0,
            font_size: 11.0,
            bold: false,
            italic: false,
            monospace: false,
            mcid: Some(0),
            is_artifact: false,
            rtl_ordered: false,
        }];
        normalize_rtl_runs(
            &mut raw_runs,
            &[Vec::new()],
            [0.0, 0.0, 612.0, 792.0],
            false,
            0,
            &HashMap::new(),
        );
        assert_eq!(raw_runs[0].text, "(نص بين قوسين)");

        let actual_text = ")نيسوق نيب صن(";
        let actual_ranges = vec![vec![0..1, actual_text.len() - 1..actual_text.len()]];
        let mut actual_runs = vec![TextRun {
            text: actual_text.into(),
            x: 72.0,
            y: 700.0,
            end_x: 150.0,
            font_size: 11.0,
            bold: false,
            italic: false,
            monospace: false,
            mcid: Some(0),
            is_artifact: false,
            rtl_ordered: false,
        }];
        normalize_rtl_runs(
            &mut actual_runs,
            &actual_ranges,
            [0.0, 0.0, 612.0, 792.0],
            false,
            0,
            &HashMap::new(),
        );
        assert_eq!(actual_runs[0].text, "(نص بين قوسين)");
    }

    #[test]
    fn normalize_rtl_runs_ltr_base_hebrew_number_and_english_order() {
        let mk = |text: &str, x: f64, end_x: f64| TextRun {
            text: text.into(),
            x,
            y: 660.0,
            end_x,
            font_size: 11.0,
            bold: false,
            italic: false,
            monospace: false,
            mcid: Some(1),
            is_artifact: false,
            rtl_ordered: false,
        };
        let mut mcid_dirs = HashMap::new();
        mcid_dirs.insert((0, 1), false);

        // Logical `עברית 42 English` under LTR base renders visually as
        // `["42", " תירבע", " English"]`.
        let mut heb_num_eng = vec![
            mk("42", 72.0, 84.24),
            mk(" תירבע", 84.24, 116.61),
            mk(" English", 116.61, 155.0),
        ];
        normalize_rtl_runs(
            &mut heb_num_eng,
            &[Vec::new(), Vec::new(), Vec::new()],
            [0.0, 0.0, 612.0, 792.0],
            true,
            0,
            &mcid_dirs,
        );
        let text: String = heb_num_eng.iter().map(|r| r.text.as_str()).collect();
        assert_eq!(text, "עברית 42 English");

        // Logical `42 עברית English` under LTR base keeps the space on `"42 "`.
        let mut num_heb_eng = vec![
            mk("42 ", 72.0, 87.29),
            mk("תירבע", 87.29, 116.61),
            mk(" English", 116.61, 155.0),
        ];
        normalize_rtl_runs(
            &mut num_heb_eng,
            &[Vec::new(), Vec::new(), Vec::new()],
            [0.0, 0.0, 612.0, 792.0],
            true,
            0,
            &mcid_dirs,
        );
        let text: String = num_heb_eng.iter().map(|r| r.text.as_str()).collect();
        assert_eq!(text, "42 עברית English");

        // Logical `English עברית 42` under LTR base.
        let mut eng_heb_num = vec![
            mk("English ", 72.0, 111.13),
            mk("42", 111.13, 123.37),
            mk(" תירבע", 123.37, 155.0),
        ];
        normalize_rtl_runs(
            &mut eng_heb_num,
            &[Vec::new(), Vec::new(), Vec::new()],
            [0.0, 0.0, 612.0, 792.0],
            true,
            0,
            &mcid_dirs,
        );
        let text: String = eng_heb_num.iter().map(|r| r.text.as_str()).collect();
        assert_eq!(text, "English עברית 42");

        // Logical `עברית 42 שלום` embedded in an LTR line.
        let mut heb_num_heb = vec![
            mk("םולש ", 72.0, 100.0),
            mk("42", 100.0, 112.0),
            mk(" תירבע", 112.0, 144.0),
        ];
        normalize_rtl_runs(
            &mut heb_num_heb,
            &[Vec::new(), Vec::new(), Vec::new()],
            [0.0, 0.0, 612.0, 792.0],
            false,
            0,
            &mcid_dirs,
        );
        let text: String = heb_num_heb.iter().map(|r| r.text.as_str()).collect();
        assert_eq!(text, "עברית 42 שלום");
    }
}

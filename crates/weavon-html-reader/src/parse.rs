//! The tree rules above the tokens. Each rule was found with Pandoc 3.13 as
//! a black box.
//!
//! The parser is a recursive descent over the token list. An element whose
//! content does not fit (for example a `b` element with a `</div>` inside)
//! fails, and the caller reads its tag as unknown markup and its content
//! again, as Pandoc does. Three things keep that linear: a failure is
//! remembered for its token, a failed inline element is not tried a second
//! way, and a step budget stops input that needs more work than that.

use std::collections::hash_map::Entry;

use weavon_archive::{mathml::mathml_str_to_tex, xml::XmlLimits};
use weavon_ast::{
    Attr, Block, Caption, Format, Inline, ListAttributes, ListNumberDelim, ListNumberStyle,
    MathType, MetaValue, QuoteType, Target, Text,
};
use weavon_core::shared::stringify;
use weavon_core::{Extension, Extensions, Limits, LogMessage, SourcePos};

mod blocks;
mod containers;
mod inlines;
mod uri;

pub(crate) use containers::fix_plains;
#[cfg(test)]
pub(crate) use inlines::CODIFY_VISITS;
#[cfg(test)]
pub(crate) use uri::URI_CHARS;
use uri::{BaseUri, resolve_against, uri_parts};

use crate::iframe::Outcome;
use crate::table::CellBudget;
use crate::text::{
    Inlines, TextMode, attribute, clean_attributes, clean_attributes_iter, escape_uri, is_blank,
    quoted_text_inlines, read_integer, style_property, text_inlines, to_attr, to_attr_excluding,
};
use weavon_tagsoup::{
    AttrRange, BorrowedAttr, BorrowedToken, BorrowedTokenKind, BorrowedTokens, escape_into,
    render_close, render_comment, render_open_borrowed,
};

/// Why a rule stops.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Stop {
    /// The rule does not match here. The caller can try another rule.
    Fail,
    /// The input is nested deeper than the limit.
    TooDeep,
    /// The input needs more backtracking than the step budget permits.
    Budget,
    /// The tables need more generated cells than `Limits::max_table_cells`.
    TooLarge,
    /// Pandoc stops with an error at the token with this index.
    Fatal(usize),
}

pub(crate) type Parse<T> = Result<T, Stop>;

/// One item of a definition list: the term and the definitions.
type DefinitionItem = (Vec<Inline>, Vec<Vec<Block>>);

/// The format name of a placeholder for a note reference. Input cannot make
/// a raw inline with this format.
pub(crate) const NOTE_REF_FORMAT: &str = "\u{0}weavon-noteref";

/// The steps that the parser can use for each token before it stops.
const STEPS_PER_TOKEN: u64 = 64;

const FAILED_IN_PARA: u8 = 1;
const FAILED_IN_PLAIN: u8 = 2;
const FAILED_BLOCK: u8 = 4;
const FAILED_DEFINITION_PART: u8 = 8;

/// The tags of HTML that are block-level for Pandoc. The close tag of one of
/// them ends an open `p` element. The list is sorted. Found with the oracle
/// from a list of candidates.
#[rustfmt::skip]
const HTML_BLOCK_TAGS: &[&str] = &[
    "!DOCTYPE", "?xml", "address", "article", "aside", "blockquote", "body", "canvas", "caption",
    "center", "col", "colgroup", "dd", "details", "dir", "div", "dl", "dt", "fieldset",
    "figcaption", "figure", "footer", "form", "frameset", "h1", "h2", "h3", "h4", "h5", "h6",
    "head", "header", "hgroup", "hr", "html", "isindex", "li", "main", "menu", "meta", "nav",
    "noframes", "ol", "output", "p", "pre", "script", "section", "style", "summary", "table",
    "tbody", "td", "textarea", "tfoot", "th", "thead", "tr", "ul",
];

/// The other tags that are block-level for Pandoc: tags of DocBook, of EPUB,
/// and `title`. Their close tag inside a `p` element makes the element fail.
/// The list is sorted.
#[rustfmt::skip]
const OTHER_BLOCK_TAGS: &[&str] = &[
    "bibliolist", "calloutlist", "case", "caution", "classsynopsis", "cmdsynopsis", "default",
    "epigraph", "equation", "example", "formalpara", "funcsynopsis", "glosslist", "important",
    "informalequation", "informalexample", "informalfigure", "informaltable", "itemizedlist",
    "literallayout", "mediaobject", "msgset", "note", "orderedlist", "para", "procedure",
    "programlisting", "programlistingco", "qandaset", "screen", "screenco", "screenshot",
    "segmentedlist", "sidebar", "simpara", "simplelist", "switch", "synopsis", "task", "tip",
    "title", "variablelist", "warning",
];

/// The tags that are block-level or inline. The list is sorted.
#[rustfmt::skip]
const EITHER_TAGS: &[&str] = &[
    "applet", "area", "audio", "button", "del", "embed", "iframe", "ins", "map", "noscript",
    "object", "progress", "source", "svg", "track", "video",
];

/// The open tags that end an open `p` element. The list is sorted.
const CLOSES_P: &[&str] = &[
    "address",
    "article",
    "aside",
    "blockquote",
    "dir",
    "div",
    "dl",
    "fieldset",
    "footer",
    "form",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "header",
    "hr",
    "main",
    "menu",
    "nav",
    "ol",
    "p",
    "pre",
    "section",
    "table",
    "ul",
];

/// A rule that reads one block element of the parser `P`.
type BlockRule<P> = fn(&mut P, &mut Vec<Block>) -> Parse<()>;

fn in_list(list: &[&str], name: &str) -> bool {
    list.binary_search(&name).is_ok()
}

fn is_block_name(name: &str) -> bool {
    in_list(HTML_BLOCK_TAGS, name) || in_list(OTHER_BLOCK_TAGS, name)
}

/// A processing instruction and a declaration are block-level or inline too.
fn is_either_name(name: &str) -> bool {
    in_list(EITHER_TAGS, name) || name.starts_with(['?', '!'])
}

fn is_heading(name: &str) -> bool {
    matches!(name, "h1" | "h2" | "h3" | "h4" | "h5" | "h6")
}

/// Returns true when the open tag `opening` ends an open element `open`.
fn closes(opening: &str, open: &str) -> bool {
    match (opening, open) {
        (_, "body" | "html") => false,
        ("body", "head") | ("a", "a") | ("li", "li") => true,
        ("th" | "td", "th" | "td") => true,
        ("tr", "th" | "td" | "tr" | "colgroup") => true,
        ("dd" | "dt", "dd" | "dt") => true,
        ("rt", "rb") => true,
        ("optgroup", "optgroup" | "option") | ("option", "option") => true,
        (_, "p") if in_list(CLOSES_P, opening) => true,
        (_, "meta") => true,
        ("form", "form") | ("label", "label") | ("map", "map") | ("object", "object") => true,
        (_, "option" | "style" | "script" | "textarea" | "title") => true,
        (_, "select") if opening != "option" => true,
        ("thead", "colgroup") => true,
        ("tfoot", "tbody" | "thead" | "colgroup") => true,
        ("tbody", "tbody" | "tfoot" | "thead" | "colgroup") => true,
        _ if (is_heading(opening)
            || matches!(opening, "dl" | "ol" | "ul" | "table" | "div" | "main" | "p"))
            && (is_heading(open) || open == "p") =>
        {
            true
        }
        _ => is_block_name(opening) && !is_block_name(open) && !is_either_name(open),
    }
}

/// Returns, for each token, the index of the next `dt` or `dd` open tag or
/// `dl` close tag at or after it, or the length of the list.
fn next_definition_parts(toks: &[BorrowedToken<'_>]) -> Vec<usize> {
    let mut next = vec![toks.len(); toks.len()];
    let mut part = toks.len();
    for (index, token) in toks.iter().enumerate().rev() {
        let is_part = match &token.kind {
            BorrowedTokenKind::Open(name, _) => matches!(name.as_ref(), "dt" | "dd"),
            BorrowedTokenKind::Close(name) => name == "dl",
            _ => false,
        };
        if is_part {
            part = index;
        }
        next[index] = part;
    }
    next
}

/// The state that a failed rule restores.
#[derive(Clone, Copy)]
struct Snapshot {
    pos: usize,
    spans: Option<weavon_core::spans::RecorderMark>,
    cell_budget: CellBudget,
    logs: usize,
    notes: usize,
    headings: usize,
}

/// An internal block marker. Input cannot make a raw block with this format.
const IFRAME_FORMAT: &str = "\u{0}weavon-iframe";

type ReadIframe<'a> = dyn FnMut(&str, usize) -> Outcome + 'a;

/// The parser of one token list.
pub(crate) struct Parser<'a> {
    input: &'a str,
    line_index: std::cell::OnceCell<weavon_tagsoup::LineIndex>,
    toks: &'a [BorrowedToken<'a>],
    attrs: &'a [BorrowedAttr<'a>],
    xml_limits: XmlLimits,
    pos: usize,
    extensions: Extensions,
    source: Text,
    depth: usize,
    max_depth: usize,
    pub(crate) steps: u64,
    max_steps: u64,
    failed: Vec<u8>,
    in_plain: bool,
    mode: TextMode,
    /// The innermost `q` element: a double quotation, or a single one inside it.
    quote_context: Option<QuoteType>,
    in_list_item: bool,
    /// The cells that the tables of the document made without input text
    /// for them. A failed rule gives them back.
    pub(crate) cell_budget: CellBudget,
    /// The number of open code elements.
    code_depth: usize,
    /// True when the last element ended at the end of the input.
    ended_at_eof: bool,
    /// The last token at which an inline rule failed.
    furthest_failure: usize,
    close_tables: Vec<(&'static str, Vec<u32>)>,
    /// For each token, the index of the next `dt` or `dd` open tag or `dl`
    /// close tag at or after it. Empty until the first definition list.
    next_definition_part: Vec<usize>,
    /// The token after each heading, in parse order, for a duplicate identifier message.
    pub(crate) heading_ends: Vec<usize>,
    /// The messages, each with the index of the token that it is about.
    pub(crate) logs: Vec<(usize, LogMessage)>,
    /// The notes of the document: the identifier, the content, and the
    /// indexes in `heading_ends` of the headings that the content holds.
    pub(crate) notes: Vec<(Text, Vec<Block>, std::ops::Range<usize>)>,
    /// The note references that the parse made, with the ones of failed
    /// attempts. With none, no inline of the result is a note reference.
    pub(crate) note_refs: usize,
    /// The metadata of the `head` element, in source order.
    pub(crate) meta: Vec<(Text, MetaValue)>,
    meta_index: std::collections::HashMap<Text, usize>,
    /// The `href` of the `base` element.
    pub(crate) base: Option<BaseUri>,
    pub(crate) read_iframe: Option<&'a mut ReadIframe<'a>>,
    iframes: std::collections::HashMap<usize, Outcome>,
    /// The source spans, for `Context::track_source_spans`.
    pub(crate) spans: Option<weavon_core::SpanRecorder>,
}

impl<'a> Parser<'a> {
    /// Returns the input span of the tokens from `start` up to the current
    /// token.
    fn token_span(&self, start: usize) -> Option<weavon_core::SourceSpan> {
        let first = self.toks.get(start)?;
        let last = self.toks.get(self.pos.checked_sub(1)?)?;
        (self.pos > start).then(|| weavon_core::SourceSpan::new(first.bytes.0, last.bytes.1))
    }

    /// Records the span of the one node that a rule from token `start`
    /// added, when it added one.
    pub(crate) fn record_span(&mut self, kind: Option<weavon_core::NodeKind>, start: usize) {
        if let Some(kind) = kind
            && let Some(span) = self.token_span(start)
            && let Some(recorder) = self.spans.as_mut()
        {
            recorder.record(kind, span);
        }
    }

    pub(crate) fn new(
        input: &'a str,
        borrowed: &'a BorrowedTokens<'a>,
        extensions: Extensions,
        source: Text,
        limits: &Limits,
    ) -> Self {
        let toks = borrowed.tokens.as_slice();
        let attrs = borrowed.attrs.as_slice();
        let tokens = u64::try_from(toks.len()).unwrap_or(u64::MAX);
        Parser {
            input,
            line_index: std::cell::OnceCell::new(),
            toks,
            attrs,
            xml_limits: XmlLimits::from_limits(limits),
            pos: 0,
            extensions,
            source,
            depth: 0,
            max_depth: limits.max_nesting_depth,
            steps: 0,
            max_steps: tokens.saturating_add(16).saturating_mul(STEPS_PER_TOKEN),
            failed: vec![0; toks.len()],
            in_plain: false,
            mode: TextMode::Normal,
            quote_context: None,
            in_list_item: false,
            code_depth: 0,
            cell_budget: CellBudget {
                used: 0,
                max: limits.max_table_cells,
            },
            ended_at_eof: false,
            furthest_failure: 0,
            close_tables: Vec::new(),
            next_definition_part: Vec::new(),
            heading_ends: Vec::new(),
            logs: Vec::new(),
            notes: Vec::new(),
            note_refs: 0,
            meta: Vec::new(),
            meta_index: std::collections::HashMap::new(),
            base: None,
            read_iframe: None,
            iframes: std::collections::HashMap::new(),
            spans: None,
        }
    }

    fn has(&self, extension: Extension) -> bool {
        self.extensions.contains(extension)
    }

    #[inline]
    pub(crate) fn peek(&self) -> Option<&'a BorrowedTokenKind<'a>> {
        self.toks.get(self.pos).map(|token| &token.kind)
    }

    #[inline]
    pub(crate) fn attrs(&self, range: AttrRange) -> &'a [BorrowedAttr<'a>] {
        self.attrs.get(range.as_range()).unwrap_or_default()
    }

    fn at_end(&self) -> bool {
        self.pos >= self.toks.len()
    }

    pub(crate) fn step(&mut self) -> Parse<()> {
        self.steps += 1;
        if self.steps > self.max_steps {
            return Err(Stop::Budget);
        }
        Ok(())
    }

    pub(crate) fn nested<T>(&mut self, rule: impl FnOnce(&mut Self) -> Parse<T>) -> Parse<T> {
        if self.depth >= self.max_depth {
            return Err(Stop::TooDeep);
        }
        self.depth += 1;
        let result = rule(self);
        self.depth -= 1;
        result
    }

    fn snapshot(&self) -> Snapshot {
        Snapshot {
            pos: self.pos,
            spans: self.spans.as_ref().map(weavon_core::SpanRecorder::mark),
            cell_budget: self.cell_budget,
            logs: self.logs.len(),
            notes: self.notes.len(),
            headings: self.heading_ends.len(),
        }
    }

    fn restore(&mut self, snapshot: Snapshot) {
        self.pos = snapshot.pos;
        if let (Some(recorder), Some(mark)) = (self.spans.as_mut(), snapshot.spans) {
            recorder.truncate(mark);
        }
        self.cell_budget = snapshot.cell_budget;
        self.logs.truncate(snapshot.logs);
        self.notes.truncate(snapshot.notes);
        self.heading_ends.truncate(snapshot.headings);
    }

    fn position(&self, index: usize) -> SourcePos {
        let (line, column) = self.toks.get(index).map_or((1, 1), |token| {
            let idx = self
                .line_index
                .get_or_init(|| weavon_tagsoup::LineIndex::new(self.input));
            idx.position(self.input, token.start_byte())
        });
        SourcePos::new(self.source.clone(), line, column)
    }

    /// Renders the token at `index` as HTML text.
    fn render(&self, index: usize, out: &mut String) {
        match self.toks.get(index).map(|token| &token.kind) {
            Some(BorrowedTokenKind::Open(name, attributes)) => {
                render_open_borrowed(name, self.attrs(*attributes), out);
            }
            Some(BorrowedTokenKind::Close(name)) => render_close(name, out),
            Some(BorrowedTokenKind::Comment(text)) => render_comment(text, out),
            Some(BorrowedTokenKind::Text(text)) => out.push_str(text),
            None => {}
        }
    }

    /// Returns the index of the next close tag `name` after the current token.
    ///
    /// The first call for a name makes a table for all positions, so that
    /// many unclosed elements do not scan the input many times.
    fn next_close(&mut self, name: &'static str) -> Option<usize> {
        let table = match self.close_tables.iter().position(|(key, _)| *key == name) {
            Some(index) => index,
            None => {
                let mut table = vec![u32::MAX; self.toks.len() + 1];
                let mut next = u32::MAX;
                for (index, token) in self.toks.iter().enumerate().rev() {
                    if matches!(&token.kind, BorrowedTokenKind::Close(close) if close == name) {
                        next = u32::try_from(index).unwrap_or(u32::MAX);
                    }
                    if let Some(slot) = table.get_mut(index) {
                        *slot = next;
                    }
                }
                self.close_tables.push((name, table));
                self.close_tables.len() - 1
            }
        };
        let next = *self.close_tables.get(table)?.1.get(self.pos + 1)?;
        (next != u32::MAX).then_some(next as usize)
    }

    /// Returns the index after the close tag of the element at the current
    /// token, or the index after the open tag when the element has no close tag.
    fn raw_element_end(&mut self, name: &'static str) -> usize {
        self.next_close(name)
            .map_or(self.pos + 1, |close| close + 1)
    }

    /// Returns the index after the close tag of the element at the current
    /// token, or the end of the input.
    fn element_end(&mut self, name: &'static str) -> usize {
        self.next_close(name)
            .map_or(self.toks.len(), |close| close + 1)
    }

    /// Consumes the tokens up to `end` as markup that Pandoc does not read.
    /// The result is the raw text with `raw_html`, or nothing and a message.
    fn skip_raw(&mut self, end: usize) -> Option<Text> {
        self.skip_raw_escaped(end, false)
    }

    /// `skip_raw`. With `escape`, the text outside `script` and `style` is
    /// escaped again, as Pandoc renders the content of a `textarea`.
    fn skip_raw_escaped(&mut self, end: usize, escape: bool) -> Option<Text> {
        let start = self.pos;
        let mut raw = String::new();
        let mut raw_text: Option<&str> = None;
        for index in start..end {
            match self.toks.get(index).map(|token| &token.kind) {
                Some(BorrowedTokenKind::Text(text)) if escape && raw_text.is_none() => {
                    escape_into(text, &mut raw);
                    continue;
                }
                Some(BorrowedTokenKind::Open(name, _))
                    if raw_text.is_none() && matches!(name.as_ref(), "script" | "style") =>
                {
                    raw_text = Some(name.as_ref());
                }
                Some(BorrowedTokenKind::Close(name)) if raw_text == Some(name.as_ref()) => {
                    raw_text = None;
                }
                _ => {}
            }
            self.render(index, &mut raw);
        }
        self.pos = end;
        if self.has(Extension::RawHtml) {
            Some(Text::new(&raw))
        } else {
            // Pandoc gives the position of the last token of the skipped part.
            let position = self.position(end.saturating_sub(1).max(start));
            self.logs
                .push((start, LogMessage::SkippedContent(Text::new(&raw), position)));
            None
        }
    }

    /// Returns true when the element `tag` ends at the current token. The
    /// close tag of the element is consumed.
    pub(crate) fn ends(&mut self, tag: &str) -> bool {
        self.ended_at_eof = self.at_end();
        match self.peek() {
            None => true,
            Some(BorrowedTokenKind::Close(name))
                if name == tag
                    || matches!(name.as_ref(), "td" | "th") && matches!(tag, "td" | "th") =>
            {
                self.pos += 1;
                true
            }
            Some(BorrowedTokenKind::Open(name, _)) => closes(name, tag),
            // The close tag of a table cell ends each open block element.
            Some(BorrowedTokenKind::Close(name))
                if matches!(name.as_ref(), "td" | "th") && is_block_name(tag) =>
            {
                true
            }
            Some(BorrowedTokenKind::Close(name)) => match tag {
                "li" => matches!(name.as_ref(), "ul" | "ol"),
                "dd" | "dt" => name == "dl",
                "td" | "th" => {
                    matches!(name.as_ref(), "tr" | "tbody" | "thead" | "tfoot" | "table")
                }
                "tr" => matches!(name.as_ref(), "tbody" | "thead" | "tfoot" | "table"),
                "thead" | "tbody" | "tfoot" | "caption" | "colgroup" => name == "table",
                "p" => in_list(HTML_BLOCK_TAGS, name),
                _ => false,
            },
            Some(_) => false,
        }
    }

    fn try_rule(&mut self, flag: u8, rule: impl FnOnce(&mut Self) -> Parse<()>) -> Parse<()> {
        let start = self.pos;
        if self
            .failed
            .get(start)
            .is_some_and(|flags| flags & flag != 0)
        {
            return Err(Stop::Fail);
        }
        let snapshot = self.snapshot();
        let result = rule(self);
        if result == Err(Stop::Fail) {
            self.restore(snapshot);
            if let Some(flags) = self.failed.get_mut(start) {
                *flags |= flag;
            }
        }
        result
    }
}

/// The parts of the parser that the table rules use.
impl<'a> Parser<'a> {
    pub(crate) fn previous_is_close(&self, tag: &str) -> bool {
        matches!(
            self.pos.checked_sub(1).and_then(|index| self.toks.get(index)),
            Some(BorrowedToken { kind: BorrowedTokenKind::Close(name), .. }) if name == tag
        )
    }

    pub(crate) fn advance(&mut self) {
        self.pos += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tag_lists_are_sorted_for_the_binary_search() {
        for list in [HTML_BLOCK_TAGS, OTHER_BLOCK_TAGS, EITHER_TAGS, CLOSES_P] {
            assert!(list.windows(2).all(|pair| pair[0] < pair[1]), "{list:?}");
        }
    }

    #[test]
    fn a_block_tag_ends_an_inline_element() {
        assert!(closes("script", "b"));
        assert!(closes("div", "span"));
        assert!(!closes("video", "b"));
        assert!(!closes("div", "del"));
        assert!(closes("p", "p") && closes("ul", "p") && !closes("script", "p"));
        assert!(closes("li", "li") && closes("dd", "dt") && closes("tr", "td"));
        assert!(!closes("div", "body") && !closes("p", "div"));
    }
}

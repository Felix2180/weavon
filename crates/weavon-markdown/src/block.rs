//! The block phase and the driver of the reader.

mod code;
mod containers;
mod headings;
mod html;
mod html_containers;
mod lines;
pub(crate) use lines::ends_with_escape;
pub(crate) use lines::expand_tabs;
mod lists;
mod references;

use code::{fence_open, tex_block_at};
use containers::{closes_fence, container_content, div_fence};
use headings::is_setext_underline;
use html::{
    BLOCK_TAGS, CloserScan, HtmlCloser, HtmlOpener, MATH_ENVIRONMENTS, MID_LINE_INLINE_TAGS,
    NON_INTERRUPTING_TAGS, VOID_TAGS, html_comment_or_pi_len, html_tag_name, is_block_tag,
    render_start_tag, tag_extent, tag_parts,
};
pub(crate) use html::{html_attr, html_tag_len, starts_comment_or_pi};
use html_containers::RestHandoff;
pub(crate) use lines::Ln;
use lines::{FenceMemo, FenceSearch, Tokens, blank, indent, trim_end_unescaped};
pub(crate) use references::{escape_uri, normalize_key};
use references::{mmd_label, rebase_target, source_directory};

use std::borrow::Cow;
use std::cell::{Cell, RefCell};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::ops::Range;
use std::rc::Rc;

use weavon_ast::{
    Attr, Block, Caption, Format, Inline, ListAttributes, ListNumberDelim, ListNumberStyle, Meta,
    MetaValue, Pandoc, Target, Text,
};
use weavon_core::{Error, Extension, Extensions, LogMessage, ReaderOptions, Result, SourcePos};

use crate::inline::decode_entities;
use crate::tokens::{TokenIndex, TokenRules, View};
use weavon_core::shared::{IdentifierSet, auto_identifier, parse_roman_numeral};

/// The format name of a placeholder inline that holds raw Markdown text.
pub(crate) const PLACEHOLDER: &str = "\u{0}markdown";

/// The parser state of both phases.
pub(crate) struct Parser {
    pub exts: Extensions,
    pub abbreviations: BTreeSet<Text>,
    /// The last characters of `abbreviations`.
    pub(crate) abbreviation_ends: crate::inline::AbbreviationEnds,
    pub(crate) columns: usize,
    tab_stop: usize,
    indented_code_classes: Vec<Text>,
    /// The resolution of YAML metadata scalars (`--preserve-yaml-types`).
    pub(crate) yaml_resolve: weavon_yaml::ResolveOptions,
    pub source: Text,
    source_lines: Vec<(u32, Text)>,
    pub(crate) source_line: u32,
    inline_directory: Text,
    pub max_depth: usize,
    pub depth: usize,
    log: Vec<LogMessage>,
    pub refs: HashMap<Text, (Target, Attr)>,
    pub header_refs: HashMap<Text, Target>,
    /// The largest number of characters of a key of `refs` or `header_refs`.
    pub longest_key: usize,
    pub notes: HashMap<Text, (Vec<Block>, u64)>,
    pub expansion_left: u64,
    pub deadline: Option<std::time::Instant>,
    read_error: Option<Error>,
    deadline_steps: usize,
    note_pos: Vec<(Text, SourcePos)>,
    /// The keys of the note references in the order of use. A parse that
    /// Pandoc discards truncates it.
    pub used_notes: Vec<Text>,
    end_blank: bool,
    /// For the opening fence of a div (`Ln::src_id` and `Ln::text_start`),
    /// the number of lines to its closing fence, or `None` when it has no
    /// closer.
    /// The second number is the number of lines from the opening fence to
    /// the end of the slice that the scan read.
    div_close: HashMap<(usize, usize), (Option<usize>, usize)>,
    /// For an HTML element (`Ln::src_id` and the position of its opening
    /// tag in that text, tag name): the line distance to its closing tag,
    /// the `Ln::src_id` of that line and the byte position of the tag in
    /// its shared text, or `None` when it has no closer.
    /// The second number is the number of lines from the opening tag to the
    /// end of the slice that the scan read.
    html_close: HashMap<HtmlOpener, (Option<HtmlCloser>, usize)>,
    /// The texts that the keys of `html_close` and `no_raw_end` name.
    kept_sources: Vec<Rc<str>>,
    /// The token indexes of the slices that `blocks` parses now, innermost
    /// last.
    token_scopes: Vec<Tokens>,
    /// For a line (`Ln::src_id`, `Ln::text_start`) and a comment (`true`) or
    /// a processing instruction: the last line of a slice (the same names)
    /// such that no line from this one to it ends the token.
    no_raw_end: HashMap<(usize, usize, bool), (usize, usize)>,
    /// For a line (`Ln::src_id`, `Ln::text_start`) and an end marker such
    /// as `\end{code}`: the last line of a slice (the same names) such that
    /// no line from this one to it holds the marker.
    no_marker_below: HashMap<(usize, usize, Text), (usize, usize)>,
    rest: RestHandoff,
    idset: IdentifierSet,
    pub examples: HashMap<Text, (i64, u32)>,
    example_count: i64,
    pub note_number: i64,
    pub in_note: bool,
    /// The bytes that splits of paragraphs at block tags can still read again.
    split_budget: usize,
    /// The characters that the note count of the labels of failed images
    /// can still read again.
    pub label_budget: usize,
    /// The inline parse runs only for a note count or a syntax check: it
    /// defines no macro and copies no note.
    pub counting: bool,
    /// The resolve step is in the cells of a table that is not a grid table.
    inline_cells: bool,
    /// The reader option `strip_comments`: the resolve step removes each raw
    /// HTML element that is one comment.
    strip_comments: bool,
    /// Some raw element has the format `KEPT_HTML`.
    kept_html: bool,
    /// The macro definitions of the raw TeX read so far (`latex_macros`).
    macros: weavon_latex_reader::Macros,
    /// The blocks being read are in an HTML element with Markdown content
    /// that `markdown_attribute` gave: an element without the attribute
    /// has Markdown content too.
    markdown_inside: bool,
    in_fenced_div: bool,
    /// The number of emphasis openers that found no closer.
    pub emphasis_failures: usize,
    /// The number of bracket texts that ended at a block tag.
    pub block_tag_cuts: usize,
    /// The number of brackets and quotes in the contents of a native span
    /// whose closer follows the contents: such a closer takes the closing tag.
    pub crossing_closers: usize,
    in_list: bool,
    /// The number of spaces that each block of the next block loop can start
    /// with: the indentation of the content of a raw HTML element.
    gobble: usize,
    pub(crate) end_line: u32,
    pub(crate) meta: Meta,
}

/// The characters that Pandoc trims as white space in Markdown. Other
/// Unicode spaces, such as U+00A0, are text.
pub(crate) const SPACE: [char; 4] = [' ', '\t', '\n', '\r'];

#[derive(Clone, Copy, PartialEq, Eq)]
enum ParagraphBoundary {
    Continue,
    Plain,
    Paragraph,
}
pub(crate) fn is_hrule(s: &str) -> bool {
    let t = s.trim_matches(SPACE);
    crate::step(1);
    let Some(first) = t.chars().next() else {
        return false;
    };
    if !matches!(first, '*' | '-' | '_') || !t.ends_with(first) {
        return false;
    }
    let mut count = 0;
    for c in t.chars() {
        if c == first {
            count += 1;
        } else if c != ' ' {
            return false;
        }
    }
    count >= 3
}

impl Parser {
    pub(crate) fn new(options: &ReaderOptions, source: &str, max_depth: usize) -> Self {
        let abbreviations = options.abbreviations.clone();
        Parser {
            exts: options.extensions,
            abbreviation_ends: crate::inline::AbbreviationEnds::new(&abbreviations),
            abbreviations,
            columns: usize::try_from(options.columns).unwrap_or(72),
            tab_stop: usize::try_from(options.tab_stop).unwrap_or(4).clamp(1, 256),
            indented_code_classes: options.indented_code_classes.clone(),
            yaml_resolve: weavon_yaml::ResolveOptions {
                preserve_scalar_lexemes: options.preserve_yaml_types,
            },
            source: source.to_string(),
            source_lines: Vec::new(),
            source_line: 1,
            inline_directory: Text::new(),
            max_depth,
            depth: 0,
            log: Vec::new(),
            refs: HashMap::new(),
            header_refs: HashMap::new(),
            longest_key: 0,
            notes: HashMap::new(),
            expansion_left: u64::MAX,
            deadline: None,
            read_error: None,
            deadline_steps: 0,
            note_pos: Vec::new(),
            used_notes: Vec::new(),
            end_blank: false,
            div_close: HashMap::new(),
            html_close: HashMap::new(),
            kept_sources: Vec::new(),
            token_scopes: Vec::new(),
            no_raw_end: HashMap::new(),
            no_marker_below: HashMap::new(),
            rest: RestHandoff::Off,
            idset: IdentifierSet::new(),
            examples: HashMap::new(),
            example_count: 0,
            note_number: 0,
            in_note: false,
            inline_cells: false,
            strip_comments: options.strip_comments,
            kept_html: false,
            markdown_inside: false,
            in_fenced_div: false,
            macros: weavon_latex_reader::Macros::default(),
            split_budget: source.len().saturating_mul(4).saturating_add(4096),
            label_budget: 0,
            counting: false,
            emphasis_failures: 0,
            crossing_closers: 0,
            block_tag_cuts: 0,
            in_list: false,
            gobble: 0,
            end_line: 1,
            meta: Meta::default(),
        }
    }

    /// Records the first line and directory of each named input.
    pub(crate) fn set_sources(&mut self, sources: &weavon_core::Sources) {
        let mut line = 1u32;
        for source in &sources.0 {
            self.source_lines
                .push((line, source_directory(&source.name).into()));
            let newlines = u32::try_from(source.text.bytes().filter(|byte| *byte == b'\n').count())
                .unwrap_or(u32::MAX);
            let implicit_newline =
                u32::from(!source.text.is_empty() && !source.text.ends_with('\n'));
            line = line
                .saturating_add(newlines)
                .saturating_add(1 + implicit_newline);
        }
    }

    fn source_directory(&self) -> &str {
        let index = self
            .source_lines
            .partition_point(|(line, _)| *line <= self.source_line);
        index
            .checked_sub(1)
            .and_then(|index| self.source_lines.get(index))
            .map_or_else(
                || source_directory(&self.source),
                |(_, directory)| directory,
            )
    }

    /// Makes a placeholder inline for raw Markdown text.
    pub(crate) fn placeholder(&self, text: &str) -> Inline {
        let directory = if self.ext(Extension::RebaseRelativePaths) {
            self.source_directory()
        } else {
            ""
        };
        // The name is `PLACEHOLDER`, the line and the directory. The digits
        // are written by hand, because this runs for each paragraph.
        let mut name = String::with_capacity(PLACEHOLDER.len() + 11 + directory.len());
        name.push_str(PLACEHOLDER);
        let mut digits = [0u8; 10];
        let mut start = digits.len();
        let mut line = self.source_line;
        loop {
            start -= 1;
            digits[start] = b'0' + (line % 10) as u8;
            line /= 10;
            if line == 0 {
                break;
            }
        }
        name.extend(digits[start..].iter().map(|d| char::from(*d)));
        name.push(':');
        name.push_str(directory);
        Inline::RawInline(Format::new(name), text.into())
    }

    pub(crate) fn rebase_inline_target(&self, target: Text) -> Text {
        rebase_target(target, &self.inline_directory)
    }

    pub(crate) fn ext(&self, extension: Extension) -> bool {
        self.exts.contains(extension)
    }

    pub(crate) fn warn(&mut self, message: LogMessage) {
        self.log.push(message);
    }

    pub(crate) fn take_log(&mut self) -> Vec<LogMessage> {
        std::mem::take(&mut self.log)
    }

    fn pos(&self, line: u32) -> SourcePos {
        SourcePos::new(self.source.clone(), line, 1)
    }

    pub(crate) fn charge_expansion(&mut self, bytes: u64) -> bool {
        if let Some(left) = self.expansion_left.checked_sub(bytes) {
            self.expansion_left = left;
            return true;
        }
        self.read_error = Some(Error::App(
            "Markdown references exceed the expansion limit.".into(),
        ));
        false
    }

    pub(crate) fn can_read(&mut self) -> bool {
        if self.deadline.is_some() && self.read_error.is_none() {
            if self.deadline_steps.is_multiple_of(256) {
                self.read_error = weavon_core::Context::check_deadline_at(self.deadline).err();
            }
            self.deadline_steps = self.deadline_steps.wrapping_add(1);
        }
        self.read_error.is_none()
    }

    /// Parses a whole document.
    pub(crate) fn parse_document(&mut self, text: &str) -> Result<Pandoc> {
        self.label_budget = text.len().saturating_add(4096);
        let tab_stop = self.tab_stop;
        let mut lines: Vec<Ln> = Vec::new();
        let body = text.strip_suffix('\n').unwrap_or(text);
        if !text.is_empty() {
            for (i, line) in body.split('\n').enumerate() {
                self.can_read();
                if let Some(error) = self.read_error.take() {
                    return Err(error);
                }
                let n = u32::try_from(i + 1).unwrap_or(u32::MAX);
                lines.push(Ln::expanded(line, tab_stop, n));
            }
        }
        let count = u32::try_from(lines.len()).unwrap_or(u32::MAX);
        // Pandoc reports the end of the input 3 lines after the last
        // non-empty line, or 2 lines after the last line when that is later
        // (oracle probes with an unclosed div and blank lines at the end: a
        // line of spaces counts as non-empty).
        let content = lines
            .iter()
            .rposition(|l| !l.t().is_empty())
            .map_or(0, |k| k + 1);
        self.end_line = u32::try_from(content)
            .unwrap_or(u32::MAX)
            .saturating_add(3)
            .max(count.saturating_add(2));
        lines.push(Ln::new("", count.saturating_add(1)));
        lines.push(Ln::new("", count.saturating_add(2)));
        let mut start = 0;
        if self.ext(Extension::PandocTitleBlock) {
            start = self.title_block(&lines);
        }
        if start == 0 && self.ext(Extension::MmdTitleBlock) {
            start = self.mmd_title_block(&lines);
        }
        let rest = lines.get(start..).unwrap_or(&[]);
        let blocks = self.blocks(rest)?;
        if let Some(error) = self.read_error.take() {
            return Err(error);
        }
        // The metadata text is read after all references are known, but
        // before the text of the body: its headings, notes and citations
        // count first.
        let mut meta = std::mem::take(&mut self.meta);
        for value in meta.0.values_mut() {
            self.assign_meta_header_ids(value);
        }
        let mut blocks = blocks;
        self.assign_header_ids(&mut blocks);
        for (key, value) in std::mem::take(&mut meta.0) {
            let value = self.resolve_meta(value);
            meta.insert(key, value);
        }
        let blocks = self.resolve_document(blocks);
        if let Some(error) = self.read_error.take() {
            return Err(error);
        }
        let mut doc = Pandoc { meta, blocks };
        if self.kept_html {
            let html = || Format::new("html");
            weavon_ast::walk::walk_inlines_mut(&mut doc, |x| {
                if let Inline::RawInline(format, _) = x
                    && format.as_str() == crate::inline::KEPT_HTML
                {
                    *format = html();
                }
            });
            weavon_ast::walk::walk_blocks_mut(&mut doc, |x| {
                if let Block::RawBlock(format, _) = x
                    && format.as_str() == crate::inline::KEPT_HTML
                {
                    *format = html();
                }
            });
        }
        if self.ext(Extension::XBlockRefs) {
            crate::native::anchor_block_refs(&mut doc);
        }
        if self.ext(Extension::Smart) {
            let mark = format!("{}.", crate::inline::ESCAPED_PERIOD);
            weavon_ast::walk::walk_inlines_mut(&mut doc, |x| {
                // The character test is fast and rejects almost each string.
                if let Inline::Str(s) = x
                    && s.contains(crate::inline::ESCAPED_PERIOD)
                    && s.contains(&mark)
                {
                    *s = s.replace(&mark, ".");
                }
            });
        }
        Ok(doc)
    }

    /// Parses lines into blocks.
    pub(crate) fn blocks(&mut self, lines: &[Ln]) -> Result<Vec<Block>> {
        self.blocks_open(lines, false)
    }

    /// Parses lines into blocks. With `end_blank`, the end of the lines
    /// counts as a blank line, so a last paragraph is a `Para`.
    fn blocks_open(&mut self, lines: &[Ln], end_blank: bool) -> Result<Vec<Block>> {
        let saved = std::mem::replace(&mut self.end_blank, end_blank);
        let result = self.blocks_limited(lines);
        self.end_blank = saved;
        result
    }

    fn blocks_limited(&mut self, lines: &[Ln]) -> Result<Vec<Block>> {
        // Only this loop gobbles: a container inside it starts at zero again.
        let gobble = std::mem::take(&mut self.gobble);
        if self.depth >= self.max_depth {
            let text: Vec<&str> = lines.iter().map(|l| l.t()).collect();
            let text = text.join("\n");
            if blank(&text) {
                return Ok(Vec::new());
            }
            return Ok(vec![Block::Para(vec![Inline::Str(
                text.trim_matches(SPACE).to_string(),
            )])]);
        }
        self.depth += 1;
        let result = self.blocks_inner(lines, gobble);
        self.depth -= 1;
        result
    }

    /// Parses lines into blocks. Each block can start after up to `gobble` spaces.
    fn blocks_inner(&mut self, lines: &[Ln], gobble: usize) -> Result<Vec<Block>> {
        let mut fences = self.fence_memo(lines);
        self.token_scopes.push(fences.tokens.clone());
        let line = self.source_line;
        let result = self.blocks_in_scope(lines, gobble, &mut fences);
        self.source_line = line;
        self.token_scopes.pop();
        result
    }

    fn blocks_in_scope(
        &mut self,
        lines: &[Ln],
        gobble: usize,
        fences: &mut FenceMemo,
    ) -> Result<Vec<Block>> {
        let mut out = Vec::new();
        let mut i = 0;
        while i < lines.len() && self.can_read() {
            crate::step(1);
            let Some(line) = lines.get(i) else { break };
            if line.is_blank() {
                i += 1;
                continue;
            }
            line.gobble(gobble);
            let prev_blank = i == 0 || lines.get(i - 1).is_some_and(|l| l.is_blank());
            fences.tokens.read_through(lines, i);
            let used = self.block_at(lines, i, prev_blank, fences, &mut out)?;
            i += used.max(1);
        }
        Ok(out)
    }

    fn block_at(
        &mut self,
        lines: &[Ln],
        i: usize,
        prev_blank: bool,
        fences: &mut FenceMemo,
        out: &mut Vec<Block>,
    ) -> Result<usize> {
        let armed = std::mem::replace(&mut self.rest, RestHandoff::Off) == RestHandoff::Armed;
        let rest = lines.get(i..).unwrap_or(&[]);
        let Some(line) = rest.first() else {
            return Ok(1);
        };
        if line.n != 0 {
            self.source_line = line.n;
        }
        let s = line.t();
        if let Some(n) = self.fenced_code(rest, i, fences, out) {
            return Ok(n);
        }
        if prev_blank
            && self.ext(Extension::YamlMetadataBlock)
            && let Some(n) = self.yaml_block(rest)?
        {
            return Ok(n);
        }
        if let Some(n) = self.literate_code(rest, out) {
            return Ok(n);
        }
        if let Some(n) = self.list(rest, true, out)? {
            return Ok(n);
        }
        if armed {
            self.rest = RestHandoff::Html;
        }
        let html = self.html_block(rest, out);
        if self.rest == RestHandoff::Html {
            self.rest = RestHandoff::Off;
        }
        if let Some(n) = html? {
            return Ok(n);
        }
        if let Some(n) = self.fenced_div(rest, out)? {
            return Ok(n);
        }
        if let Some((_, content)) = self.atx(s)
            && self.ext(Extension::RawHtml)
            && self.ext(Extension::MarkdownInHtmlBlocks)
            && is_block_tag(&content)
            && let Some(offset) = s.find('<')
            && let Some(n) = self.paragraph_before_tag(rest, s, offset, out)?
        {
            return Ok(n);
        }
        if let Some(n) = self.header(lines, i, fences, out) {
            return Ok(n);
        }
        if let Some(n) = self.table(rest, out) {
            return Ok(n);
        }
        if let Some(n) = self.line_block(rest, out) {
            return Ok(n);
        }
        if indent(s) >= 4 {
            return Ok(self.indented_code(rest, out));
        }
        if let Some(n) = self.raw_tex_block(rest, out)? {
            return Ok(n);
        }
        if let Some(n) = self.block_quote(rest, out)? {
            return Ok(n);
        }
        if is_hrule(s) {
            out.push(Block::HorizontalRule);
            return Ok(1);
        }
        if let Some(n) = self.list(rest, false, out)? {
            return Ok(n);
        }
        if let Some(n) = self.definition_list(rest, out)? {
            return Ok(n);
        }
        if let Some(n) = self.note_definition(rest)? {
            return Ok(n);
        }
        if let Some(n) = self.reference(rest) {
            return Ok(n);
        }
        if let Some(n) = self.abbreviation(rest) {
            return Ok(n);
        }
        self.paragraph(lines, i, fences, out)
    }

    fn interrupts(&self, s: &str) -> ParagraphBoundary {
        if !self.ext(Extension::BlankBeforeBlockquote)
            && s.trim_start_matches(SPACE).starts_with('>')
        {
            return ParagraphBoundary::Paragraph;
        }
        if self.in_fenced_div
            && div_fence(s)
                .is_some_and(|(_, rest)| rest.trim_end_matches(':').trim_matches(SPACE).is_empty())
        {
            return ParagraphBoundary::Paragraph;
        }
        if !self.in_list
            && !self.ext(Extension::BlankBeforeHeader)
            && s.starts_with("#.")
            && self.marker(s, None).is_some()
        {
            return ParagraphBoundary::Plain;
        }
        if !self.ext(Extension::BlankBeforeHeader) && self.atx(s).is_some() {
            return ParagraphBoundary::Paragraph;
        }
        if self.html_interrupts(s) {
            return ParagraphBoundary::Plain;
        }
        // A list marker ends a paragraph of an item. The list makes it a
        // `Para` when the list is loose.
        if self.in_list && self.list_marker_line(s, false) {
            return ParagraphBoundary::Plain;
        }
        // In a list item, a definition marker ends the paragraph, also with
        // `definition_lists` off. With no term before it, the marker line is
        // then a paragraph of its own.
        if self.in_list && self.def_marker(s).is_some() {
            return ParagraphBoundary::Plain;
        }
        // The marker forms of `fancy_lists` end the paragraph also when
        // that extension is off.
        if self.ext(Extension::ListsWithoutPrecedingBlankline) && self.list_marker_line(s, true) {
            return ParagraphBoundary::Paragraph;
        }
        ParagraphBoundary::Continue
    }

    /// Tells whether the line `s` starts a block that needs a line break at
    /// the end of the line: a list item, an ATX heading, a line block or a
    /// horizontal rule.
    pub(crate) fn needs_line_end(&self, s: &str) -> bool {
        let item = self.list_marker_line(s, false);
        let line_block = self.ext(Extension::LineBlocks) && (s == "|" || s.starts_with("| "));
        item || self.atx(s).is_some() || line_block || is_hrule(s)
    }

    /// Tells whether a line without a quote marker ends a block quote. A
    /// heading, a list marker or a definition marker that can end a
    /// paragraph does; a block tag does not.
    fn ends_lazy_quote(&self, s: &str) -> bool {
        (!self.ext(Extension::BlankBeforeHeader) && self.atx(s).is_some())
            || (self.ext(Extension::ListsWithoutPrecedingBlankline)
                && self.list_marker_line(s, true))
    }

    fn list_marker_line(&self, s: &str, definitions: bool) -> bool {
        indent(s) <= 3
            && !is_hrule(s)
            && (self.marker(s, None).is_some()
                || self.foreign_marker(s)
                || (definitions && self.def_marker(s).is_some()))
    }

    /// Tells whether a block tag ends a paragraph. Its indentation does not
    /// matter. With neither `markdown_in_html_blocks` nor
    /// `markdown_attribute`, a tag is text of the paragraph.
    fn html_interrupts(&self, s: &str) -> bool {
        self.ext(Extension::RawHtml)
            && (self.ext(Extension::MarkdownInHtmlBlocks) || self.ext(Extension::MarkdownAttribute))
            && is_block_tag(s.trim_start_matches(SPACE))
    }

    /// Parses a paragraph at line `at` of `all`, the slice of `fences`.
    fn paragraph(
        &mut self,
        all: &[Ln],
        at: usize,
        fences: &mut FenceMemo,
        out: &mut Vec<Block>,
    ) -> Result<usize> {
        let lines = all.get(at..).unwrap_or(&[]);
        let mut j = 1;
        let mut boundary = ParagraphBoundary::Continue;
        // The paragraph text ends at the first line with a block tag after
        // text, so that the text after the tag is not read again.
        let has_tag = |p: &Self, line: &Ln| p.inline_block_tag(line.t()).is_some();
        let mut tagged = lines.first().is_some_and(|l| has_tag(self, l));
        // The first line of the text that has no open comment yet.
        let mut scan_from = 0;
        let rules = self.token_rules(false);
        let mut covered = fences.tokens.reach(all, at, rules) - at;
        while let Some(line) = lines.get(j).filter(|_| !tagged) {
            crate::step(1);
            let inside = j <= covered;
            if line.is_blank() && !inside {
                // A comment or a processing instruction that is open at the
                // blank line continues the paragraph to the line of its end.
                if let Some(m) = self.open_raw_end(lines, scan_from..j, at, fences) {
                    scan_from = m;
                    tagged = lines.get(m).is_some_and(|l| has_tag(self, l));
                    j = m + 1;
                    continue;
                }
                // So does a TeX environment that is open there.
                if let Some(m) = self.open_tex_end(lines, scan_from..j, at, fences) {
                    scan_from = m;
                    j = m + 1;
                    continue;
                }
                boundary = ParagraphBoundary::Paragraph;
                break;
            }
            // Only a backtick fence with no space before it ends a paragraph.
            // A tilde fence or an indented fence is text of the paragraph,
            // and so is a fence line that closes a code span of the text.
            if !inside
                && line.t().starts_with('`')
                && self
                    .fenced_code(
                        lines.get(j..).unwrap_or(&[]),
                        at + j,
                        fences,
                        &mut Vec::new(),
                    )
                    .is_some()
            {
                boundary = ParagraphBoundary::Paragraph;
                break;
            }
            if !inside {
                boundary = self.interrupts(line.t());
                if boundary != ParagraphBoundary::Continue {
                    break;
                }
            }
            tagged = !inside && has_tag(self, line);
            if !inside {
                covered = fences.tokens.reach(all, at + j, rules) - at;
            }
            j += 1;
        }
        let text: Vec<&str> = lines
            .get(..j)
            .unwrap_or(&[])
            .iter()
            .map(|l| l.t())
            .collect();
        let text = text.join("\n");
        if let Some(k) = self.inline_block_tag(&text)
            && let Some(n) = self.paragraph_before_tag(lines, &text, k, out)?
        {
            return Ok(n);
        }
        let inlines = vec![self.placeholder(text.trim_start_matches(SPACE))];
        if boundary == ParagraphBoundary::Paragraph
            || (boundary == ParagraphBoundary::Continue && self.end_blank)
        {
            out.push(Block::Para(inlines));
        } else {
            out.push(Block::Plain(inlines));
        }
        // The block tag that ended the paragraph starts an HTML block, also
        // when it is indented by 4 spaces or more.
        if let Some(rest) = lines.get(j..)
            && rest.first().is_some_and(|l| self.html_interrupts(l.t()))
            && let Some(n) = self.html_block_at(rest, out)?
        {
            return Ok(j + n);
        }
        Ok(j)
    }

    /// Parses `{#id .class key=value}` attributes. The text must be the whole attribute block.
    pub(crate) fn parse_attr(&self, text: &str) -> Option<Attr> {
        let (attr, used) = self.attr_prefix(text)?;
        (used == text.len()).then_some(attr)
    }

    /// Parses an attribute block at the start of `text`. Returns it and its
    /// byte length.
    fn attr_prefix(&self, text: &str) -> Option<(Attr, usize)> {
        let all = self.ext(Extension::AllSymbolsEscapable);
        let angles = self.ext(Extension::AngleBracketsEscapable);
        crate::inline::parse_attributes(text, |b| {
            if all {
                b.is_ascii_punctuation()
            } else {
                b"\\`*_{}[]()>#+-.!".contains(&b) || (angles && b == b'<')
            }
        })
    }

    /// Parses the text of a heading as Pandoc does in its first pass, which
    /// makes the identifier: no reference link and no note is known yet, so
    /// `[text][ref]` and `[^n]` stay text. The parse changes no state.
    fn first_pass_inlines(&mut self, text: &str) -> Vec<Inline> {
        let refs = std::mem::take(&mut self.refs);
        let header_refs = std::mem::take(&mut self.header_refs);
        let notes = std::mem::take(&mut self.notes);
        let inlines = self.without_effects(|p| p.parse_inlines(text));
        self.refs = refs;
        self.header_refs = header_refs;
        self.notes = notes;
        inlines
    }

    /// Runs `f` and then restores the note number, the used notes, the
    /// messages and the failure counts, so that a parse made only for an
    /// identifier leaves no trace.
    pub(crate) fn without_effects<R>(&mut self, f: impl FnOnce(&mut Self) -> R) -> R {
        let note_number = self.note_number;
        let used_notes = self.used_notes.len();
        let log = self.log.len();
        let counts = (
            self.emphasis_failures,
            self.block_tag_cuts,
            self.crossing_closers,
        );
        let out = f(self);
        self.note_number = note_number;
        self.used_notes.truncate(used_notes);
        self.log.truncate(log);
        (
            self.emphasis_failures,
            self.block_tag_cuts,
            self.crossing_closers,
        ) = counts;
        out
    }

    /// Returns the format of an explicit raw element (`{=html}`): a raw HTML
    /// comment that `--strip-comments` keeps takes `KEPT_HTML`.
    pub(crate) fn raw_format(&mut self, format: &str, text: &str) -> Format {
        if self.strip_comments && format == "html" && crate::inline::is_one_comment(text) {
            self.kept_html = true;
            Format::new(crate::inline::KEPT_HTML)
        } else {
            Format::new(format)
        }
    }

    /// Runs `f` as `without_effects` does, with `counting` set.
    pub(crate) fn count_only<R>(&mut self, f: impl FnOnce(&mut Self) -> R) -> R {
        let saved = std::mem::replace(&mut self.counting, true);
        let out = self.without_effects(f);
        self.counting = saved;
        out
    }
}

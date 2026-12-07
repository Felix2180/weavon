//! The document linter (`weavon lint`, ADR 34 item 9).
//!
//! The linter checks the document tree, so it works for each input format.
//! The rules are:
//!
//! | Code   | Check                                                  |
//! |--------|--------------------------------------------------------|
//! | `W001` | A heading level is skipped, for example H1 then H3.    |
//! | `W002` | An image has no alternative text.                      |
//! | `W003` | A link has no text.                                    |
//! | `W004` | Two elements have the same identifier.                 |
//! | `W005` | A `#fragment` link has no target.                      |
//! | `W006` | A relative link or image points to a missing file.     |
//! | `W007` | A table has no header row.                             |
//! | `W008` | A cross-reference (`@fig:x`) has no target.            |
//! | `W009` | A citation key is not in the bibliography.             |
//! | `W010` | YAML front matter has a number such as `3.10` that YAML reads as `3.1`. |
//!
//! [`weavon_core::render_sarif`] writes the result as SARIF 2.1.0.

use std::collections::{BTreeSet, HashSet};

use weavon_ast::SortCold as _;
use weavon_ast::source::{NodeKind, NodeRef, SourceSpan, for_each_node};
use weavon_ast::{Attr, Block, Caption, Inline, MathType, Pandoc};
use weavon_core::diagnostics::SARIF_SCHEMA;
use weavon_core::{
    ByteSpan, Context, Diagnostic, FileId, PathKind, ProgressEvent, SourceMap, SpanTable, Stage,
};

use crate::util::{crossref_target, has_scheme, join_path, percent_decode, stringify};

/// Metadata for each built-in lint rule: `(code, short_description, help)`.
pub const KNOWN_RULES: &[(&str, &str, &str)] = &[
    (
        "W001",
        "Heading level skipped",
        "Heading levels should increment by one without skipping levels (for example H1 followed by H3).",
    ),
    (
        "W002",
        "Image missing alternative text",
        "Provide descriptive alternative text for images so screen readers and fallback renderers convey their meaning.",
    ),
    (
        "W003",
        "Empty or non-descriptive link text",
        "Use concise, descriptive link text instead of empty text or generic phrases like 'click here' or 'read more'.",
    ),
    (
        "W004",
        "Duplicate element identifier",
        "Assign a unique identifier to each heading or element so internal links and anchors resolve unambiguously.",
    ),
    (
        "W005",
        "Broken internal fragment link",
        "Ensure every '#fragment' link targets an existing heading or element identifier in the document.",
    ),
    (
        "W006",
        "Missing local link or image target",
        "Verify that relative local file paths exist relative to the document directory.",
    ),
    (
        "W007",
        "Table missing header row",
        "Include a header row in tables so readers and assistive technology can identify columns.",
    ),
    (
        "W008",
        "Unresolved cross-reference",
        "Ensure every cross-reference (for example '@fig:label') matches an element with the corresponding '{#label}' identifier.",
    ),
    (
        "W009",
        "Citation key not in bibliography",
        "Add the missing citation key to the bibliography or correct the key spelling.",
    ),
    (
        "W010",
        "Unquoted YAML decimal with trailing zero",
        "Quote YAML scalars such as '3.10' so YAML parsers keep the trailing zero instead of parsing a float.",
    ),
];

/// Returns `true` when `code` is a known built-in lint rule (`W001`..=`W010`).
pub fn is_known_rule(code: &str) -> bool {
    KNOWN_RULES.iter().any(|(id, _, _)| *id == code)
}

/// Returns `(short_description, help)` for a lint or parse diagnostic code.
pub fn rule_metadata(code: &str) -> Option<(&'static str, &'static str)> {
    if let Some((_, short, help)) = KNOWN_RULES.iter().find(|(id, _, _)| *id == code) {
        return Some((*short, *help));
    }
    match code {
        "E_PARSE" => Some((
            "Document parse error",
            "Fix the syntax error in the document source or YAML front matter.",
        )),
        _ => None,
    }
}

/// Extracts a 1-based `(line, column)` location from a parser error message
/// such as `(line 3, column 12)` or `line 4, column 2` or `line 4:`.
///
/// Uses the last `line N` occurrence so a filename containing `line 9.bib`
/// earlier in the message does not hijack the reported line number.
pub fn parse_error_line_col(message: &str) -> Option<(u32, u32)> {
    let bytes = message.as_bytes();
    let mut pos = 0;
    let mut found = None;
    while let Some(rel) = message[pos..].to_ascii_lowercase().find("line ") {
        let start = pos + rel + 5;
        let rest = &message[start..];
        let digits_len = rest.bytes().take_while(u8::is_ascii_digit).count();
        if digits_len > 0
            && let Ok(line) = rest[..digits_len].parse::<u32>()
            && line > 0
        {
            let after_line = &rest[digits_len..];
            let trimmed =
                after_line.trim_start_matches(|c: char| c == ',' || c.is_ascii_whitespace());
            let lower = trimmed.to_ascii_lowercase();
            let col = if let Some(col_rest) = lower
                .strip_prefix("column ")
                .or_else(|| lower.strip_prefix("col "))
            {
                let offset = trimmed.len() - col_rest.len();
                let col_str = &trimmed[offset..];
                let col_digits = col_str.bytes().take_while(u8::is_ascii_digit).count();
                col_str[..col_digits].parse::<u32>().ok().filter(|&c| c > 0)
            } else {
                None
            };
            found = Some((line, col.unwrap_or(1)));
        }
        pos = start.min(bytes.len());
    }
    found
}

/// Renders lint diagnostics as SARIF 2.1.0 with populated `shortDescription`
/// and `help` metadata on every rule descriptor.
pub fn render_lint_sarif(
    diagnostics: &[Diagnostic],
    sources: &SourceMap,
    tool_version: &str,
) -> String {
    let mut codes: Vec<&str> = diagnostics.iter().map(|d| d.code.as_str()).collect();
    codes.sort_cold();
    codes.dedup();

    let mut out = String::from(r#"{"$schema":"#);
    push_json_str(&mut out, SARIF_SCHEMA);
    out.push_str(r#","version":"2.1.0","runs":[{"tool":{"driver":{"name":"weavon","version":"#);
    push_json_str(&mut out, tool_version);
    out.push_str(r#","rules":["#);
    for (idx, code) in codes.iter().enumerate() {
        if idx > 0 {
            out.push(',');
        }
        out.push_str(r#"{"id":"#);
        push_json_str(&mut out, code);
        if let Some((short, help)) = rule_metadata(code) {
            out.push_str(r#","shortDescription":{"text":"#);
            push_json_str(&mut out, short);
            out.push_str(r#"},"help":{"text":"#);
            push_json_str(&mut out, help);
            out.push('}');
        }
        out.push('}');
    }
    out.push_str(r#"]}},"columnKind":"unicodeCodePoints","results":["#);
    for (idx, diag) in diagnostics.iter().enumerate() {
        if idx > 0 {
            out.push(',');
        }
        let rule_index = codes.binary_search(&diag.code.as_str()).unwrap_or_default();
        out.push_str(r#"{"ruleId":"#);
        push_json_str(&mut out, &diag.code);
        out.push_str(r#","ruleIndex":"#);
        crate::util::push_u64(&mut out, rule_index as u64);
        out.push_str(r#","level":"#);
        push_json_str(&mut out, diag.severity.sarif_level());
        out.push_str(r#","message":{"text":"#);
        push_json_str(&mut out, &diag.message);
        out.push_str(r#"},"locations":["#);
        if let Some(range) = diag.primary.and_then(|s| sources.lookup_range(s)) {
            push_sarif_location(&mut out, &range, None);
        }
        out.push(']');
        let related: Vec<_> = diag
            .secondary
            .iter()
            .filter_map(|labeled| {
                sources
                    .lookup_range(labeled.span)
                    .map(|range| (range, labeled.label.as_str()))
            })
            .collect();
        if !related.is_empty() {
            out.push_str(r#","relatedLocations":["#);
            for (r_idx, (range, label)) in related.iter().enumerate() {
                if r_idx > 0 {
                    out.push(',');
                }
                push_sarif_location(&mut out, range, Some(label));
            }
            out.push(']');
        }
        if diag.help.is_some() || diag.suggestion.is_some() {
            out.push_str(r#","properties":{"#);
            let mut first = true;
            if let Some(help) = &diag.help {
                out.push_str(r#""help":"#);
                push_json_str(&mut out, help);
                first = false;
            }
            if let Some(suggestion) = &diag.suggestion {
                if !first {
                    out.push(',');
                }
                out.push_str(r#""suggestion":"#);
                push_json_str(&mut out, suggestion);
            }
            out.push('}');
        }
        out.push('}');
    }
    out.push_str("]}]}\n");
    out
}

fn push_sarif_location(out: &mut String, range: &weavon_core::SourceRange, message: Option<&str>) {
    out.push_str(r#"{"physicalLocation":{"artifactLocation":{"uri":"#);
    push_json_str(out, &sarif_file_uri(&range.file_name));
    out.push_str(r#"},"region":{"startLine":"#);
    crate::util::push_u64(out, range.start.line as u64);
    out.push_str(r#","startColumn":"#);
    crate::util::push_u64(out, range.start.col as u64);
    out.push_str(r#","endLine":"#);
    crate::util::push_u64(out, range.end.line as u64);
    out.push_str(r#","endColumn":"#);
    crate::util::push_u64(out, range.end.col as u64);
    out.push_str("}}");
    if let Some(msg) = message {
        out.push_str(r#","message":{"text":"#);
        push_json_str(out, msg);
        out.push('}');
    }
    out.push('}');
}

fn sarif_file_uri(name: &str) -> String {
    if name.is_empty() || name == "<stdin>" {
        return "stdin".to_owned();
    }
    crate::util::file_uri_ref(name)
}

fn push_json_str(out: &mut String, text: &str) {
    crate::util::push_json_str(out, text);
}

/// The settings of [`lint_document`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LintOptions {
    /// The folder for relative file links (`W006`). `None` uses the working
    /// folder of the host.
    pub base_dir: Option<String>,
    /// Checks that relative file links point to files (`W006`).
    pub check_local_files: bool,
    /// The known citation keys (`W009`). `None` turns the rule off.
    pub known_citations: Option<BTreeSet<String>>,
    /// Additional element identifiers defined in sibling documents or book
    /// chapters, accepted by fragment links (`W005`) and cross-references
    /// (`W008`).
    pub known_targets: BTreeSet<String>,
    /// The rule codes to skip, for example `W007`.
    pub disabled_rules: BTreeSet<String>,
}

/// Collects all element identifiers defined in `doc`, including explicit and
/// auto-generated `Attr.id` values, `{#tbl:...}` table caption labels, and
/// `{#eq:...}` display equation labels.
pub fn collect_document_ids(doc: &Pandoc) -> BTreeSet<String> {
    let mut ids = BTreeSet::new();
    for_each_node(&doc.blocks, &mut |_, node| {
        match node {
            NodeRef::Block(block) => match block {
                Block::CodeBlock(b) if !b.0.id.is_empty() => {
                    ids.insert(b.0.id.to_string());
                }
                Block::Header(b) if !b.1.id.is_empty() => {
                    ids.insert(b.1.id.to_string());
                }
                Block::Table(table) => {
                    if !table.attr.id.is_empty() {
                        ids.insert(table.attr.id.to_string());
                    } else if let Some(cap_id) = caption_label(&table.caption, "tbl:") {
                        ids.insert(cap_id.to_owned());
                    }
                }
                Block::Figure(b) if !b.0.id.is_empty() => {
                    ids.insert(b.0.id.to_string());
                }
                Block::Div(b) if !b.0.id.is_empty() => {
                    ids.insert(b.0.id.to_string());
                }
                Block::Para(inlines) | Block::Plain(inlines) => {
                    ids.extend(equation_labels(inlines));
                }
                _ => {}
            },
            NodeRef::Inline(inline) => match inline {
                Inline::Span(b) if !b.0.id.is_empty() => {
                    ids.insert(b.0.id.to_string());
                }
                Inline::Link(b) if !b.0.id.is_empty() => {
                    ids.insert(b.0.id.to_string());
                }
                Inline::Image(b) if !b.0.id.is_empty() => {
                    ids.insert(b.0.id.to_string());
                }
                Inline::Code(b) if !b.0.id.is_empty() => {
                    ids.insert(b.0.id.to_string());
                }
                _ => {}
            },
            _ => {}
        }
        true
    });
    ids
}

/// Extracts a trailing `{#prefix...}` label from a table caption.
fn caption_label<'a>(caption: &'a Caption, prefix: &str) -> Option<&'a str> {
    let (Block::Plain(inlines) | Block::Para(inlines)) = caption.long.last()? else {
        return None;
    };
    let Inline::Str(last) = inlines.last()? else {
        return None;
    };
    last.strip_prefix("{#")
        .and_then(|rest| rest.strip_suffix('}'))
        .filter(|id| id.starts_with(prefix) && !id.contains(char::is_whitespace))
}

/// Extracts `{#eq:...}` labels trailing display equations in `inlines`.
fn equation_labels(inlines: &[Inline]) -> Vec<String> {
    let mut out = Vec::new();
    for (idx, inline) in inlines.iter().enumerate() {
        if !matches!(inline, Inline::Math(MathType::DisplayMath, _)) {
            continue;
        }
        let mut cursor = idx + 1;
        while matches!(inlines.get(cursor), Some(Inline::Space | Inline::SoftBreak)) {
            cursor += 1;
        }
        let mut text = String::new();
        while let Some(Inline::Str(part)) = inlines.get(cursor) {
            text.push_str(part);
            cursor += 1;
            if text.ends_with('}') {
                break;
            }
        }
        if let Some(id) = text.strip_prefix("{#").and_then(|s| s.strip_suffix('}'))
            && id.starts_with("eq:")
            && !id.contains(char::is_whitespace)
        {
            out.push(id.to_owned());
        }
    }
    out
}

/// Checks a document and returns the diagnostics in rule order and then
/// in document order.
///
/// `raw_source` is the source text of the document. Rule `W010` reads its
/// YAML front matter. When the source map of `context` is empty and
/// `raw_source` is given, the function adds the source to the map, so that
/// each span has a file.
///
/// The span of a finding is the exact source span of its node when the
/// reader recorded spans (see [`Context::set_track_source_spans`]). Else
/// the rules search the source for the text of the node.
pub fn lint_document(
    doc: &Pandoc,
    raw_source: Option<&str>,
    options: &LintOptions,
    context: &mut Context,
) -> Vec<Diagnostic> {
    context.report_progress(&ProgressEvent::new(Stage::Lint));
    if context.source_map().is_empty()
        && let Some(source) = raw_source
    {
        context.source_map_mut().add_file("input", source);
    }
    let source = match raw_source {
        Some(text) => Some(text.to_owned()),
        None => context
            .source_map()
            .file_content(FileId(0))
            .map(str::to_owned),
    };
    let file = if source.is_some() && !context.source_map().is_empty() {
        Some(FileId(0))
    } else {
        None
    };
    let file_name = file
        .and_then(|id| context.source_map().file_name(id))
        .map(str::to_owned);
    let facts = collect(
        &doc.blocks,
        context.span_table(),
        context.source_map(),
        file,
    );
    let mut lint = Linter {
        options,
        source: source.as_deref(),
        file,
        file_name: file_name.as_deref(),
        out: Vec::new(),
    };
    lint.headings(&facts);
    lint.images(&facts);
    lint.empty_links(&facts);
    lint.duplicate_ids(&facts);
    lint.fragments(&facts);
    if options.check_local_files {
        lint.local_files(&facts, context);
    }
    lint.tables(&facts);
    lint.crossrefs(&facts);
    lint.citations(&facts);
    lint.front_matter();
    lint.out
}

/// The parts of a document that the rules check, in document order. Each
/// part has the source span of its node, when the reader recorded it.
#[derive(Default)]
struct Facts {
    headings: Vec<(i64, String, Option<ByteSpan>)>,
    /// Identifiers with the kind of their element.
    ids: Vec<(String, &'static str, Option<ByteSpan>)>,
    /// Images: alternative text and URL.
    images: Vec<(String, String, Option<ByteSpan>)>,
    /// Links: text, whether the text has an image, and URL.
    links: Vec<(String, bool, String, Option<ByteSpan>)>,
    /// The number of each table without a header row, from 1.
    headless_tables: Vec<(usize, Option<ByteSpan>)>,
    tables: usize,
    citations: Vec<(String, Option<ByteSpan>)>,
}

/// Collects the facts of a document with the recorded node spans.
fn collect(
    blocks: &[Block],
    spans: &SpanTable,
    sources: &SourceMap,
    file: Option<FileId>,
) -> Facts {
    let mut facts = Facts::default();
    // A span is valid only for a node of the recorded kind: a later step
    // (a filter or a transclusion) can change the tree.
    let span_of = |path: &weavon_ast::source::NodePath, kind: NodeKind| {
        let entry = spans.entry(path).filter(|entry| entry.kind.matches(kind))?;
        to_byte_span(entry.span, sources, file)
    };
    for_each_node(blocks, &mut |path, node| {
        let span = || span_of(path, node.kind());
        let id = |facts: &mut Facts, attr: &Attr, kind: &'static str| {
            if !attr.id.is_empty() {
                facts.ids.push((attr.id.to_string(), kind, span()));
            }
        };
        match node {
            NodeRef::Block(block) => match block {
                Block::CodeBlock(b) => id(&mut facts, &b.0, "code block"),
                Block::Header(b) => {
                    let (level, attr, inlines) = &**b;
                    id(&mut facts, attr, "heading");
                    facts.headings.push((*level, stringify(inlines), span()));
                }
                Block::Table(table) => {
                    id(&mut facts, &table.attr, "table");
                    if table.attr.id.is_empty()
                        && let Some(cap_id) = caption_label(&table.caption, "tbl:")
                    {
                        facts.ids.push((cap_id.to_owned(), "table", span()));
                    }
                    facts.tables += 1;
                    if table.head.rows.is_empty() {
                        facts.headless_tables.push((facts.tables, span()));
                    }
                }
                Block::Figure(b) => id(&mut facts, &b.0, "figure"),
                Block::Div(b) => id(&mut facts, &b.0, "div"),
                Block::Para(inlines) | Block::Plain(inlines) => {
                    for eq_id in equation_labels(inlines) {
                        facts.ids.push((eq_id, "equation", span()));
                    }
                }
                _ => {}
            },
            NodeRef::Inline(inline) => match inline {
                Inline::Cite(b) => {
                    let span = span();
                    facts
                        .citations
                        .extend(b.0.iter().map(|citation| (citation.id.to_string(), span)));
                }
                Inline::Span(b) => id(&mut facts, &b.0, "span"),
                Inline::Link(b) => {
                    let (attr, children, target) = &**b;
                    id(&mut facts, attr, "link");
                    let has_image = children
                        .iter()
                        .any(|child| matches!(child, Inline::Image(..)));
                    facts.links.push((
                        stringify(children),
                        has_image,
                        target.url.to_string(),
                        span(),
                    ));
                }
                Inline::Image(b) => {
                    let (attr, alt, target) = &**b;
                    id(&mut facts, attr, "image");
                    facts
                        .images
                        .push((stringify(alt), target.url.to_string(), span()));
                    // The rules do not check the description of an image.
                    return false;
                }
                Inline::Code(b) => id(&mut facts, &b.0, "code"),
                _ => {}
            },
            _ => {}
        }
        true
    });
    facts
}

/// Maps a span of the reader input to a span of a file of the source map.
fn to_byte_span(span: SourceSpan, sources: &SourceMap, file: Option<FileId>) -> Option<ByteSpan> {
    sources
        .map_concat_range(span.start, span.end)
        .or_else(|| Some(ByteSpan::new(file?, span.start, span.end)))
}

struct Linter<'a> {
    options: &'a LintOptions,
    source: Option<&'a str>,
    file: Option<FileId>,
    file_name: Option<&'a str>,
    out: Vec<Diagnostic>,
}

impl Linter<'_> {
    fn is_html_context(&self, span: Option<ByteSpan>) -> bool {
        if let Some(name) = self.file_name {
            let lower = name.to_ascii_lowercase();
            if lower.ends_with(".html") || lower.ends_with(".htm") || lower.ends_with(".xhtml") {
                return true;
            }
        }
        if let Some(span) = span
            && Some(span.file) == self.file
            && let Some(slice) = self
                .source
                .and_then(|s| s.get(span.start as usize..span.end as usize))
            && slice.trim_start().starts_with('<')
        {
            return true;
        }
        self.source.is_some_and(|src| {
            let trimmed = src.trim_start();
            trimmed.starts_with("<!DOCTYPE")
                || trimmed.starts_with("<!doctype")
                || trimmed.starts_with("<html")
                || trimmed.starts_with("<HTML")
        })
    }

    fn enabled(&self, code: &str) -> bool {
        !self.options.disabled_rules.contains(code)
    }

    /// Returns the span of the first occurrence of `needle` in the source.
    fn find(&self, needle: &str) -> Option<ByteSpan> {
        if needle.is_empty() {
            return None;
        }
        let start = self.source?.find(needle)?;
        self.span(start, start + needle.len())
    }

    fn span(&self, start: usize, end: usize) -> Option<ByteSpan> {
        Some(ByteSpan::new(
            self.file?,
            u32::try_from(start).ok()?,
            u32::try_from(end).ok()?,
        ))
    }

    /// Returns the span of the first match of `needle` in the source text
    /// of `outer` that comes after a character of `open` and before a
    /// character of `close`, or at an end. A space in `open` or `close`
    /// stands for any white space.
    fn part(&self, outer: ByteSpan, needle: &str, open: &str, close: &str) -> Option<ByteSpan> {
        if needle.is_empty() || Some(outer.file) != self.file {
            return None;
        }
        let start = outer.start as usize;
        let text = self.source?.get(start..outer.end as usize)?;
        let delimiter =
            |set: &str, c: char| set.contains(c) || set.contains(' ') && c.is_whitespace();
        let (at, _) = text.match_indices(needle).find(|(at, _)| {
            let before = text.get(..*at).and_then(|s| s.chars().next_back());
            let after = text.get(at + needle.len()..).and_then(|s| s.chars().next());
            before.is_none_or(|c| delimiter(open, c)) && after.is_none_or(|c| delimiter(close, c))
        })?;
        self.span(start + at, start + at + needle.len())
    }

    /// Adds `replacement` as the suggestion of `diagnostic` when `target`,
    /// the text that it replaces, has a span. Else the help names the
    /// replacement, and no edit can change the wrong text.
    fn suggest(
        &self,
        diagnostic: Diagnostic,
        target: Option<ByteSpan>,
        replacement: String,
    ) -> Diagnostic {
        if target.is_some() {
            return diagnostic.with_suggestion(replacement);
        }
        let help = diagnostic.help.clone().unwrap_or_default();
        diagnostic.with_help(format!("{} (did you mean {}?)", help, replacement))
    }

    fn emit(&mut self, diagnostic: Diagnostic, span: Option<ByteSpan>) {
        self.out.push(match span {
            Some(span) => diagnostic.with_span(span),
            None => diagnostic,
        });
    }

    fn headings(&mut self, facts: &Facts) {
        if !self.enabled("W001") {
            return;
        }
        let mut previous: Option<i64> = None;
        for (level, text, exact) in &facts.headings {
            if let Some(before) = previous
                && *level > before + 1
            {
                let diagnostic = Diagnostic::warning(
                    "W001",
                    format!(
                        "heading level skips from H{} to H{}: \"{}\"",
                        before, level, text
                    ),
                )
                .with_help(format!(
                    "use H{} here, or add the missing heading levels",
                    before + 1
                ));
                let span = exact.or_else(|| self.find(text));
                self.emit(diagnostic, span);
            }
            previous = Some(*level);
        }
    }

    fn images(&mut self, facts: &Facts) {
        if !self.enabled("W002") {
            return;
        }
        for (alt, url, exact) in &facts.images {
            if alt.trim().is_empty() {
                let span = exact.or_else(|| self.find(url));
                let help = if self.is_html_context(span) {
                    "add an alt attribute: <img src=\"chart.png\" alt=\"A chart of sales\">"
                } else {
                    "describe the image in the brackets: ![A chart of sales](chart.png)"
                };
                let diagnostic = Diagnostic::warning(
                    "W002",
                    format!("the image {} has no alternative text", url),
                )
                .with_help(help);
                self.emit(diagnostic, span);
            }
        }
    }

    fn empty_links(&mut self, facts: &Facts) {
        if !self.enabled("W003") {
            return;
        }
        for (text, has_image, url, exact) in &facts.links {
            let trimmed = text.trim();
            if trimmed.is_empty() && !has_image {
                let span = exact.or_else(|| self.find(&format!("]({}", url)));
                let help = if self.is_html_context(span) {
                    "write link text inside the anchor: <a href=\"guide.md\">Read the guide</a>"
                } else {
                    "write the link text in the brackets: [Read the guide](guide.md)"
                };
                let diagnostic =
                    Diagnostic::warning("W003", format!("the link to {} has no text", url))
                        .with_help(help);
                self.emit(diagnostic, span);
            } else if !has_image && is_generic_link_text(trimmed) {
                let span = exact
                    .or_else(|| self.find(&format!("[{}]({}", trimmed, url)))
                    .or_else(|| self.find(trimmed));
                let diagnostic = Diagnostic::warning(
                    "W003",
                    format!(
                        "the link to {} uses generic non-descriptive text \"{}\"",
                        url, trimmed
                    ),
                )
                .with_help("replace generic link text with a description of the link destination");
                self.emit(diagnostic, span);
            }
        }
    }

    fn duplicate_ids(&mut self, facts: &Facts) {
        if !self.enabled("W004") {
            return;
        }
        let mut seen: Vec<(&str, &str)> = Vec::new();
        for (id, kind, exact) in &facts.ids {
            if *kind == "link" || *kind == "image" || *kind == "code" {
                continue;
            }
            match seen.binary_search_by(|(k, _)| (*k).cmp(id.as_str())) {
                Ok(i) => {
                    let first = seen[i].1;
                    let diagnostic = Diagnostic::warning(
                        "W004",
                        format!(
                            "the identifier \"{}\" of a {} is already used by a {}",
                            id, kind, first
                        ),
                    )
                    .with_help("give each element a unique identifier");
                    let span = exact.or_else(|| self.find(&format!("#{}", id)));
                    self.emit(diagnostic, span);
                }
                Err(i) => seen.insert(i, (id, kind)),
            }
        }
    }

    fn fragments(&mut self, facts: &Facts) {
        if !self.enabled("W005") {
            return;
        }
        let mut ids: HashSet<&str> = facts.ids.iter().map(|(id, _, _)| id.as_str()).collect();
        ids.extend(self.options.known_targets.iter().map(String::as_str));
        for (_, _, url, exact) in &facts.links {
            let Some(fragment) = url.strip_prefix('#') else {
                continue;
            };
            let target = percent_decode(fragment);
            if fragment.is_empty() || ids.contains(target.as_str()) {
                continue;
            }
            let mut diagnostic = Diagnostic::warning(
                "W005",
                format!(
                    "the link target #{} is not an identifier of the document",
                    fragment
                ),
            )
            .with_help("link to an existing heading or element identifier");
            // The finding has the span of the destination, so that the
            // suggestion replaces only the destination of the link. In
            // `[text](dest "title")` and `<a href="dest">`, the destination
            // is the first match after `(`, `<`, `{`, a quote or `=`. A match
            // in the text comes after `[` or a space, and the title is later.
            let link = exact.or_else(|| self.find(&format!("]({}", url)));
            let target_span = link.map(|span| {
                if Some(span.file) == self.file
                    && let Some(text) = self
                        .source
                        .and_then(|s| s.get(span.start as usize..span.end as usize))
                    && text.starts_with('[')
                    && let Some(sep) = text.rfind("](")
                    && let Some(narrowed) =
                        self.span(span.start as usize + sep + 1, span.end as usize)
                {
                    narrowed
                } else {
                    span
                }
            });
            let destination =
                target_span.and_then(|link| self.part(link, url, "(<{\"'=", " )>}\"'"));
            if let Some(near) = weavon_core::did_you_mean(&target, ids.iter().copied()) {
                diagnostic = self.suggest(diagnostic, destination, format!("#{}", near));
            }
            self.emit(diagnostic, destination.or(link));
        }
    }

    fn local_files(&mut self, facts: &Facts, context: &mut Context) {
        if !self.enabled("W006") {
            return;
        }
        let urls = facts
            .links
            .iter()
            .map(|(_, _, url, exact)| ("link", url, exact))
            .chain(
                facts
                    .images
                    .iter()
                    .map(|(_, url, exact)| ("image", url, exact)),
            );
        let base = self.options.base_dir.clone().unwrap_or_default();
        let mut checked = HashSet::new();
        for (kind, url, exact) in urls {
            // A site-root link such as `/img/logo.png` belongs to the site,
            // not to the file system.
            if url.is_empty() || url.starts_with(['#', '/']) || has_scheme(url) {
                continue;
            }
            let path = url.split(['?', '#']).next().unwrap_or(url);
            if path.is_empty() || !checked.insert(path.to_owned()) {
                continue;
            }
            let full = join_path(&base, &percent_decode(path));
            // A host without file access gives an error, so the rule skips the path.
            if let Ok(PathKind::Missing) = context.host().path_kind(&full, true) {
                let diagnostic = Diagnostic::warning(
                    "W006",
                    format!("the {} target {} is not a file ({})", kind, path, full),
                )
                .with_help("fix the path; a relative path starts at the folder of the document");
                let span = exact.or_else(|| self.find(path));
                self.emit(diagnostic, span);
            }
        }
    }

    fn tables(&mut self, facts: &Facts) {
        if !self.enabled("W007") {
            return;
        }
        for (number, exact) in &facts.headless_tables {
            self.emit(
                Diagnostic::warning("W007", format!("table {} has no header row", number))
                    .with_help("add a header row, so that screen readers can name the columns"),
                *exact,
            );
        }
    }

    fn crossrefs(&mut self, facts: &Facts) {
        if !self.enabled("W008") {
            return;
        }
        let mut ids: HashSet<&str> = facts.ids.iter().map(|(id, _, _)| id.as_str()).collect();
        ids.extend(self.options.known_targets.iter().map(String::as_str));
        let mut reported = HashSet::new();
        for (id, exact) in &facts.citations {
            let Some((_, target)) = crossref_target(id) else {
                continue;
            };
            if ids.contains(target.as_str()) || !reported.insert(target.clone()) {
                continue;
            }
            let diagnostic =
                Diagnostic::warning("W008", format!("the cross-reference @{} has no target", id))
                    .with_help(crate::util::cat3(
                        "add the label {#",
                        &target,
                        "} to the element",
                    ));
            let span = exact.or_else(|| self.find(&format!("@{}", id)));
            self.emit(diagnostic, span);
        }
    }

    fn citations(&mut self, facts: &Facts) {
        if !self.enabled("W009") {
            return;
        }
        let Some(known) = &self.options.known_citations else {
            return;
        };
        let mut reported = HashSet::new();
        for (id, exact) in &facts.citations {
            if crossref_target(id).is_some() || known.contains(id) || !reported.insert(id.clone()) {
                continue;
            }
            let mut diagnostic = Diagnostic::warning(
                "W009",
                format!("the citation @{} is not in the bibliography", id),
            )
            .with_help("add the entry to the bibliography, or fix the key");
            // A citation can be one of several in brackets, so the finding
            // has the span of its key.
            let key = format!("@{}", id);
            let cite = exact.or_else(|| self.find(&key));
            let key_span = cite.and_then(|cite| self.part(cite, &key, " [;-", " ];,"));
            if let Some(near) = weavon_core::did_you_mean(id, known.iter().map(String::as_str)) {
                diagnostic = self.suggest(diagnostic, key_span, format!("@{}", near));
            }
            self.emit(diagnostic, key_span.or(cite));
        }
    }

    fn front_matter(&mut self) {
        if !self.enabled("W010") {
            return;
        }
        let Some(source) = self.source else {
            return;
        };
        for (start, end, value) in float_hazards(source) {
            let diagnostic = Diagnostic::warning(
                "W010",
                format!(
                    "YAML reads the value {} as a float, so its text can change to {}",
                    value,
                    trim_float(&value)
                ),
            )
            .with_help(format!(
                "put the value in quotes to keep the text: \"{}\"",
                value
            ))
            .with_suggestion(format!("\"{}\"", value));
            let span = self.span(start, end);
            self.emit(diagnostic, span);
        }
    }
}

fn is_generic_link_text(text: &str) -> bool {
    let normalized = text
        .trim()
        .trim_end_matches(['.', ',', '!', '?', ':', ';'])
        .trim()
        .to_ascii_lowercase();
    matches!(
        normalized.as_str(),
        "click here" | "here" | "read more" | "link"
    )
}

/// Returns the byte range and the text of each plain decimal scalar with a
/// trailing zero in the YAML front matter of `source`, for example `3.10`.
fn float_hazards(source: &str) -> Vec<(usize, usize, String)> {
    let mut out = Vec::new();
    let body = source.strip_prefix('\u{feff}').unwrap_or(source);
    let offset = source.len() - body.len();
    let mut lines = body.split_inclusive('\n').peekable();
    let Some(first) = lines.next() else {
        return out;
    };
    // A blank line after the first `---` makes it a horizontal rule.
    if first.trim_end() != "---" || lines.peek().is_none_or(|line| line.trim().is_empty()) {
        return out;
    }
    let mut position = offset + first.len();
    for line in lines {
        let text = line.trim_end_matches(['\n', '\r']);
        if text == "---" || text == "..." {
            break;
        }
        if let Some((start, value)) = scalar_value(text)
            && is_float_hazard(value)
        {
            let start = position + start;
            out.push((start, start + value.len(), value.to_owned()));
        }
        position += line.len();
    }
    out
}

/// Returns the offset and the text of the plain scalar of a `key: value` or
/// `- value` line, without a comment.
fn scalar_value(line: &str) -> Option<(usize, &str)> {
    let trimmed = line.trim_start();
    if trimmed.starts_with('#') {
        return None;
    }
    let value_start = if let Some(rest) = trimmed.strip_prefix("- ") {
        line.len() - rest.len()
    } else {
        let colon = line.find(": ")?;
        colon + 2
    };
    let value = line.get(value_start..)?;
    let value = match value.split_once(" #") {
        Some((before, _)) => before,
        None => value,
    };
    let lead = value.len() - value.trim_start().len();
    let value = value.trim();
    (!value.is_empty()).then_some((value_start + lead, value))
}

/// Returns `true` for `3.10`, `2.0` or `-1.20`: a decimal with a trailing
/// zero after the point.
fn is_float_hazard(value: &str) -> bool {
    let digits = value.strip_prefix(['+', '-']).unwrap_or(value);
    let Some((whole, fraction)) = digits.split_once('.') else {
        return false;
    };
    !whole.is_empty()
        && whole.bytes().all(|b| b.is_ascii_digit())
        && !fraction.is_empty()
        && fraction.bytes().all(|b| b.is_ascii_digit())
        && fraction.ends_with('0')
}

/// Returns the shortest text of the float: `3.10` gives `3.1`, and `2.0`
/// gives `2`.
fn trim_float(value: &str) -> &str {
    value.trim_end_matches('0').trim_end_matches('.')
}

#[cfg(test)]
mod tests;

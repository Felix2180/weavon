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

use std::collections::{BTreeMap, BTreeSet};

use weavon_ast::{Attr, Block, Inline, Pandoc};
use weavon_core::{ByteSpan, Context, Diagnostic, FileId, PathKind, ProgressEvent, Stage};

use crate::util::{crossref_target, has_scheme, join_path, percent_decode, stringify};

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
    /// The rule codes to skip, for example `W007`.
    pub disabled_rules: BTreeSet<String>,
}

/// Checks a document and returns the diagnostics in rule order and then
/// in document order.
///
/// `raw_source` is the source text of the document. Rule `W010` reads its
/// YAML front matter, and the other rules use it to find spans. When the
/// source map of `context` is empty and `raw_source` is given, the function
/// adds the source to the map, so that each span has a file.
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
    let mut facts = Facts::default();
    collect_blocks(&doc.blocks, &mut facts);
    let mut lint = Linter {
        options,
        source: source.as_deref(),
        file,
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

/// The parts of a document that the rules check, in document order.
#[derive(Default)]
struct Facts {
    headings: Vec<(i64, String)>,
    /// Identifiers with the kind of their element.
    ids: Vec<(String, &'static str)>,
    /// Images: alternative text and URL.
    images: Vec<(String, String)>,
    /// Links: text, whether the text has an image, and URL.
    links: Vec<(String, bool, String)>,
    /// The number of each table without a header row, from 1.
    headless_tables: Vec<usize>,
    tables: usize,
    citations: Vec<String>,
}

fn add_id(facts: &mut Facts, attr: &Attr, kind: &'static str) {
    if !attr.id.is_empty() {
        facts.ids.push((attr.id.to_string(), kind));
    }
}

fn collect_blocks(blocks: &[Block], facts: &mut Facts) {
    for block in blocks {
        match block {
            Block::Plain(inlines) | Block::Para(inlines) => collect_inlines(inlines, facts),
            Block::LineBlock(lines) => lines.iter().for_each(|line| collect_inlines(line, facts)),
            Block::CodeBlock(b) => {
                let (attr, _) = &**b;
                add_id(facts, attr, "code block")
            }
            Block::RawBlock(_) | Block::HorizontalRule => {}
            Block::BlockQuote(children) => collect_blocks(children, facts),
            Block::BulletList(items) => {
                items.iter().for_each(|item| collect_blocks(item, facts));
            }
            Block::OrderedList(b) => {
                let (_, items) = &**b;
                items.iter().for_each(|item| collect_blocks(item, facts));
            }
            Block::DefinitionList(items) => {
                for (term, defs) in items {
                    collect_inlines(term, facts);
                    defs.iter().for_each(|def| collect_blocks(def, facts));
                }
            }
            Block::Header(b) => {
                let (level, attr, inlines) = &**b;
                add_id(facts, attr, "heading");
                facts.headings.push((*level, stringify(inlines)));
                collect_inlines(inlines, facts);
            }
            Block::Table(table) => {
                add_id(facts, &table.attr, "table");
                facts.tables += 1;
                if table.head.rows.is_empty() {
                    facts.headless_tables.push(facts.tables);
                }
                collect_blocks(&table.caption.long, facts);
                let rows = table
                    .head
                    .rows
                    .iter()
                    .chain(
                        table
                            .bodies
                            .iter()
                            .flat_map(|body| body.head.iter().chain(body.body.iter())),
                    )
                    .chain(table.foot.rows.iter());
                for row in rows {
                    for cell in &row.cells {
                        collect_blocks(&cell.content, facts);
                    }
                }
            }
            Block::Figure(b) => {
                let (attr, caption, children) = &**b;
                add_id(facts, attr, "figure");
                collect_blocks(&caption.long, facts);
                collect_blocks(children, facts);
            }
            Block::Div(b) => {
                let (attr, children) = &**b;
                add_id(facts, attr, "div");
                collect_blocks(children, facts);
            }
        }
    }
}

fn collect_inlines(inlines: &[Inline], facts: &mut Facts) {
    for inline in inlines {
        match inline {
            Inline::Emph(children)
            | Inline::Underline(children)
            | Inline::Strong(children)
            | Inline::Strikeout(children)
            | Inline::Superscript(children)
            | Inline::Subscript(children)
            | Inline::SmallCaps(children)
            | Inline::Quoted(_, children) => collect_inlines(children, facts),
            Inline::Cite(b) => {
                let (citations, children) = &**b;
                facts
                    .citations
                    .extend(citations.iter().map(|citation| citation.id.to_string()));
                collect_inlines(children, facts);
            }
            Inline::Span(b) => {
                let (attr, children) = &**b;
                add_id(facts, attr, "span");
                collect_inlines(children, facts);
            }
            Inline::Link(b) => {
                let (attr, children, target) = &**b;
                add_id(facts, attr, "link");
                let has_image = children
                    .iter()
                    .any(|child| matches!(child, Inline::Image(..)));
                facts
                    .links
                    .push((stringify(children), has_image, target.url.to_string()));
                collect_inlines(children, facts);
            }
            Inline::Image(b) => {
                let (attr, alt, target) = &**b;
                add_id(facts, attr, "image");
                facts.images.push((stringify(alt), target.url.to_string()));
            }
            Inline::Code(b) => {
                let (attr, _) = &**b;
                add_id(facts, attr, "code")
            }
            Inline::Note(blocks) => collect_blocks(blocks, facts),
            Inline::Str(_)
            | Inline::Space
            | Inline::SoftBreak
            | Inline::LineBreak
            | Inline::Math(_, _)
            | Inline::RawInline(_) => {}
        }
    }
}

struct Linter<'a> {
    options: &'a LintOptions,
    source: Option<&'a str>,
    file: Option<FileId>,
    out: Vec<Diagnostic>,
}

impl Linter<'_> {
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
        for (level, text) in &facts.headings {
            if let Some(before) = previous
                && *level > before + 1
            {
                let diagnostic = Diagnostic::warning(
                    "W001",
                    format!("heading level skips from H{before} to H{level}: \"{text}\""),
                )
                .with_help(format!(
                    "use H{} here, or add the missing heading levels",
                    before + 1
                ));
                let span = self.find(text);
                self.emit(diagnostic, span);
            }
            previous = Some(*level);
        }
    }

    fn images(&mut self, facts: &Facts) {
        if !self.enabled("W002") {
            return;
        }
        for (alt, url) in &facts.images {
            if alt.trim().is_empty() {
                let diagnostic =
                    Diagnostic::warning("W002", format!("the image {url} has no alternative text"))
                        .with_help(
                            "describe the image in the brackets: ![A chart of sales](chart.png)",
                        );
                let span = self.find(url);
                self.emit(diagnostic, span);
            }
        }
    }

    fn empty_links(&mut self, facts: &Facts) {
        if !self.enabled("W003") {
            return;
        }
        for (text, has_image, url) in &facts.links {
            if text.trim().is_empty() && !has_image {
                let diagnostic =
                    Diagnostic::warning("W003", format!("the link to {url} has no text"))
                        .with_help(
                            "write the link text in the brackets: [Read the guide](guide.md)",
                        );
                let span = self.find(&format!("]({url}"));
                self.emit(diagnostic, span);
            }
        }
    }

    fn duplicate_ids(&mut self, facts: &Facts) {
        if !self.enabled("W004") {
            return;
        }
        let mut seen: BTreeMap<&str, &str> = BTreeMap::new();
        for (id, kind) in &facts.ids {
            if *kind == "link" || *kind == "image" || *kind == "code" {
                continue;
            }
            if let Some(first) = seen.get(id.as_str()) {
                let diagnostic = Diagnostic::warning(
                    "W004",
                    format!("the identifier \"{id}\" of a {kind} is already used by a {first}"),
                )
                .with_help("give each element a unique identifier");
                let span = self.find(&format!("#{id}"));
                self.emit(diagnostic, span);
            } else {
                seen.insert(id, kind);
            }
        }
    }

    fn fragments(&mut self, facts: &Facts) {
        if !self.enabled("W005") {
            return;
        }
        let ids: BTreeSet<&str> = facts.ids.iter().map(|(id, _)| id.as_str()).collect();
        for (_, _, url) in &facts.links {
            let Some(fragment) = url.strip_prefix('#') else {
                continue;
            };
            let target = percent_decode(fragment);
            if fragment.is_empty() || ids.contains(target.as_str()) {
                continue;
            }
            let mut diagnostic = Diagnostic::warning(
                "W005",
                format!("the link target #{fragment} is not an identifier of the document"),
            )
            .with_help("link to an existing heading or element identifier");
            if let Some(near) = weavon_core::did_you_mean(&target, ids.iter().copied()) {
                diagnostic = diagnostic.with_suggestion(format!("#{near}"));
            }
            let span = self.find(&format!("]({url}"));
            self.emit(diagnostic, span);
        }
    }

    fn local_files(&mut self, facts: &Facts, context: &mut Context) {
        if !self.enabled("W006") {
            return;
        }
        let urls = facts
            .links
            .iter()
            .map(|(_, _, url)| ("link", url))
            .chain(facts.images.iter().map(|(_, url)| ("image", url)));
        let base = self.options.base_dir.clone().unwrap_or_default();
        let mut checked = BTreeSet::new();
        for (kind, url) in urls {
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
                    format!("the {kind} target {path} is not a file ({full})"),
                )
                .with_help("fix the path; a relative path starts at the folder of the document");
                let span = self.find(path);
                self.emit(diagnostic, span);
            }
        }
    }

    fn tables(&mut self, facts: &Facts) {
        if !self.enabled("W007") {
            return;
        }
        for number in &facts.headless_tables {
            self.emit(
                Diagnostic::warning("W007", format!("table {number} has no header row"))
                    .with_help("add a header row, so that screen readers can name the columns"),
                None,
            );
        }
    }

    fn crossrefs(&mut self, facts: &Facts) {
        if !self.enabled("W008") {
            return;
        }
        let ids: BTreeSet<&str> = facts.ids.iter().map(|(id, _)| id.as_str()).collect();
        let mut reported = BTreeSet::new();
        for id in &facts.citations {
            let Some((_, target)) = crossref_target(id) else {
                continue;
            };
            if ids.contains(target.as_str()) || !reported.insert(target.clone()) {
                continue;
            }
            let diagnostic =
                Diagnostic::warning("W008", format!("the cross-reference @{id} has no target"))
                    .with_help(format!("add the label {{#{target}}} to the element"));
            let span = self.find(&format!("@{id}"));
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
        let mut reported = BTreeSet::new();
        for id in &facts.citations {
            if crossref_target(id).is_some() || known.contains(id) || !reported.insert(id.clone()) {
                continue;
            }
            let mut diagnostic = Diagnostic::warning(
                "W009",
                format!("the citation @{id} is not in the bibliography"),
            )
            .with_help("add the entry to the bibliography, or fix the key");
            if let Some(near) = weavon_core::did_you_mean(id, known.iter().map(String::as_str)) {
                diagnostic = diagnostic.with_suggestion(format!("@{near}"));
            }
            let span = self.find(&format!("@{id}"));
            self.emit(diagnostic, span);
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
                    "YAML reads the value {value} as a float, so its text can change to {}",
                    trim_float(&value)
                ),
            )
            .with_help(format!(
                "put the value in quotes to keep the text: \"{value}\""
            ))
            .with_suggestion(format!("\"{value}\""));
            let span = self.span(start, end);
            self.emit(diagnostic, span);
        }
    }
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
    let value = &line[value_start..];
    let value = match value.find(" #") {
        Some(comment) => &value[..comment],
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

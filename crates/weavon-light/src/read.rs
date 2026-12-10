mod lists;
mod tables;

use crate::CrateResult as Result;
use weavon_ast::{Alignment, Attr, Block, Format as RawFormat, Inline, Meta, MetaValue, Pandoc};
use weavon_core::shared::{IdentifierSet, auto_identifier, default_abbreviations};
use weavon_core::{Extension, Limits, ReaderOptions};

use crate::inline::{Parser, T2tMacros, attributes, muse_literal_open, t2t_macro};
use crate::{Format, check_depth, expansion_budget};
use lists::{definition, list_marker};
use tables::table_start;

pub(crate) fn read(
    format: Format,
    input: &str,
    names: &[(usize, &str)],
    options: &ReaderOptions,
    limits: &Limits,
    t2t_macros: Option<&T2tMacros>,
) -> Result<Pandoc> {
    let mut state = State {
        inline: Parser {
            format,
            options,
            limit: limits.max_nesting_depth,
            notes: Default::default(),
            links: Default::default(),
            active: Default::default(),
            budget: expansion_budget(input.len(), limits.max_input_size),
            decode_entities: true,
            t2t_macros,
            anchor_depth: None,
        },
        ids: IdentifierSet::new(),
        open_lists: 0,
        padding: limits.max_table_cells,
        meta: Meta::default(),
    };
    let mut lines: Vec<_> = input.lines().collect();
    let start = state
        .metadata(&lines)
        .map_err(|error| error.into_error(input, names, &lines))?;
    lines.drain(..start);
    if format == Format::T2t {
        strip_t2t_comments(&mut lines);
    }
    let amuse = options.extensions.contains(Extension::Amuse);
    let mut current = 0;
    let mut content = Vec::new();
    while let Some(&line) = lines.get(current) {
        if let Some((id, body)) = note_definition(format, line) {
            let mut end = current + 1;
            while let Some(next) = lines.get(end)
                && note_definition(format, next).is_none()
                && (format == Format::Muse && !amuse || !next.trim().is_empty())
            {
                end += 1;
            }
            let start = body.as_ptr() as usize - input.as_ptr() as usize;
            let last = lines.get(end - 1).copied().unwrap_or("");
            let finish = last.as_ptr() as usize - input.as_ptr() as usize + last.len();
            if let Some(body) = input.get(start..finish) {
                state.inline.notes.insert(id, body.trim_end());
            }
            current = end;
        } else {
            if format == Format::Textile
                && let Some((id, url)) = reference(line)
            {
                state.inline.links.insert(id, url);
            } else {
                content.push(line);
            }
            current += 1;
        }
    }
    let blocks = state.blocks(&content, 0)?;
    Ok(Pandoc {
        meta: state.meta,
        blocks,
    })
}

/// A failure of the metadata lines. A syntax error gets its file name and
/// line number from the caller, which knows the sources.
enum MetadataError {
    Other(crate::BoxError),
    Syntax {
        line: usize,
        column: usize,
        unexpected: String,
    },
}

impl From<crate::BoxError> for MetadataError {
    fn from(error: crate::BoxError) -> Self {
        Self::Other(error)
    }
}

impl MetadataError {
    /// Writes a syntax error as Pandoc does: the source name, the line and
    /// column in that source, the unexpected character, and the line with a
    /// caret under the column. `column` counts the characters before the
    /// error.
    fn into_error(self, input: &str, names: &[(usize, &str)], lines: &[&str]) -> crate::BoxError {
        let (line, column, unexpected) = match self {
            Self::Other(error) => return error,
            Self::Syntax {
                line,
                column,
                unexpected,
            } => (line, column + 1, unexpected),
        };
        let text = lines.get(line).copied().unwrap_or("");
        let offset = text.as_ptr() as usize - input.as_ptr() as usize;
        let source = names.partition_point(|&(start, _)| start <= offset);
        let (source_start, name) = source.checked_sub(1).map_or((0, ""), |i| names[i]);
        let row = 1 + weavon_core::shared::str_to(input, offset)
            .bytes()
            .skip(source_start)
            .filter(|&byte| byte == b'\n')
            .count();
        let name = if name.is_empty() {
            String::new()
        } else {
            format!("{} ", weavon_ast::json::show_string(name))
        };
        let message = format!(
            "Error at {name}(line {row}, column {column}):\nunexpected {unexpected}\n{text}\n{:>column$}",
            "^"
        );
        crate::BoxError(Box::new(weavon_core::Error::Parse(
            weavon_core::shared::text_owned(message),
        )))
    }
}

struct State<'a> {
    inline: Parser<'a>,
    ids: IdentifierSet,
    padding: usize,
    meta: Meta,
    /// The count of open lists. A Muse line in a list is not in the first
    /// column.
    open_lists: usize,
}

impl State<'_> {
    /// Parses text whose line starts are the first column of a source line,
    /// so that a Muse line there can start with an anchor.
    fn muse_text(&mut self, text: &str, depth: usize) -> Result<Vec<Inline>> {
        let outer = self.inline.anchor_depth;
        if self.open_lists == 0 {
            self.inline.anchor_depth = Some(depth);
        }
        let xs = self.inline.parse(text, depth);
        self.inline.anchor_depth = outer;
        xs
    }

    fn metadata(&mut self, lines: &[&str]) -> std::result::Result<usize, MetadataError> {
        let mut start = 0;
        if self.inline.format == Format::T2t && self.inline.options.standalone {
            if lines.first().is_some_and(|line| line.is_empty()) {
                start = 1;
            } else {
                for (name, line) in ["title", "author", "date"].into_iter().zip(lines.iter()) {
                    let inlines = self.inline.parse(line, 0)?;
                    if !inlines.is_empty() {
                        let value = MetaValue::MetaInlines(inlines);
                        self.meta.insert(
                            name,
                            if name == "author" {
                                MetaValue::MetaList(vec![value])
                            } else {
                                value
                            },
                        );
                    }
                    start += 1;
                }
            }
            while let Some(line) = lines.get(start) {
                if let Some((name, value)) = line
                    .strip_prefix("%!")
                    .and_then(|text| text.split_once(':'))
                {
                    self.meta.insert(
                        name.trim(),
                        MetaValue::MetaString(weavon_core::shared::text_from(value.trim())),
                    );
                } else if !line.trim().is_empty() && !t2t_comment(line) {
                    break;
                }
                start += 1;
            }
        } else if self.inline.format == Format::Muse {
            start = self.muse_directives(lines)?;
        }
        Ok(start)
    }

    /// Reads the directives at the start of a Muse document, as <!-- fact:pandoc_version -->Pandoc 3.14<!-- /fact -->
    /// does: `#`, a name of letters and `-` (it can be empty), a space or a
    /// tab, and a value that runs to a blank line or to the next `#` line.
    /// Blank lines can come between directives, but not before the first.
    fn muse_directives(&mut self, lines: &[&str]) -> std::result::Result<usize, MetadataError> {
        let mut start = 0;
        while let Some(line) = lines.get(start).filter(|line| line.starts_with('#')) {
            let rest = weavon_core::shared::str_from(line, 1);
            let name_end = rest
                .find(|c: char| !(c.is_alphabetic() || c == '-'))
                .unwrap_or(rest.len());
            let (name, after) = rest.split_at(name_end);
            if !after.starts_with([' ', '\t']) {
                let unexpected = after.chars().next().unwrap_or('\n');
                return Err(MetadataError::Syntax {
                    line: start,
                    column: 1 + name.chars().count(),
                    unexpected: weavon_ast::json::show_char(unexpected),
                });
            }
            let first = after.trim_start_matches([' ', '\t']);
            let mut end = start + 1;
            while lines
                .get(end)
                .is_some_and(|next| !next.trim().is_empty() && !next.starts_with('#'))
            {
                end += 1;
            }
            let value = std::iter::once(first)
                .chain(lines[start + 1..end].iter().copied())
                .map(str::trim)
                .filter(|part| !part.is_empty())
                .collect::<Vec<_>>()
                .join("\n");
            if value.is_empty() {
                return Err(MetadataError::Syntax {
                    line: start,
                    column: line.chars().count(),
                    unexpected: "()".to_owned(),
                });
            }
            let inlines = self.inline.parse(&value, 0)?;
            self.meta.insert(name, MetaValue::MetaInlines(inlines));
            start = end;
            while lines.get(start).is_some_and(|line| line.trim().is_empty()) {
                start += 1;
            }
        }
        Ok(start)
    }

    fn blocks(&mut self, lines: &[&str], depth: usize) -> Result<Vec<Block>> {
        check_depth(depth, self.inline.limit)?;
        let format = self.inline.format;
        let mut out = Vec::new();
        let mut regions = Vec::new();
        let mut last_pre_close = None;
        let last_example_close = (format == Format::Muse)
            .then(|| lines.iter().rposition(|line| line.contains("}}}")))
            .flatten();
        let mut i = 0;
        while let Some(&line) = lines.get(i) {
            let trim = line.trim();
            let depth = depth.saturating_add(regions.len());
            if trim.is_empty() {
                i += 1;
                continue;
            }
            if format == Format::T2t && t2t_comment(line) {
                i += 1;
                if trim == "%%%" {
                    while i < lines.len() && lines[i].trim_end() != "%%%" {
                        i += 1;
                    }
                    i = (i + 1).min(lines.len());
                }
                continue;
            }
            if format == Format::Muse && line.starts_with("; ") {
                i += 1;
                continue;
            }
            if format == Format::Muse {
                if let Some(close) = muse_region(trim) {
                    check_depth(depth + 1, self.inline.limit)?;
                    regions.push((close, std::mem::take(&mut out)));
                    i += 1;
                    continue;
                }
                if regions.last().is_some_and(|(close, _)| *close == trim)
                    && let Some((close, mut outer)) = regions.pop()
                {
                    close_muse_region(&mut outer, out, close);
                    out = outer;
                    i += 1;
                    continue;
                }
            }
            if format == Format::Muse
                && let Some(rest) = trim.strip_prefix("<comment>")
            {
                let (_, end) = collect_delimited(lines, i, rest, "</comment>");
                i = end.unwrap_or(lines.len());
                continue;
            }
            if horizontal_rule(format, trim) {
                out.push(Block::HorizontalRule);
                i += 1;
                continue;
            }
            if let Some((level, mut attr, title)) = heading(format, line) {
                let extensions = self.inline.options.extensions;
                i += 1;
                let xs = if format == Format::Muse && extensions.contains(Extension::Amuse) {
                    let start = i;
                    while let Some(next) = lines.get(i)
                        && !trim_line(format, next).is_empty()
                        && heading(format, next).is_none()
                    {
                        i += 1;
                    }
                    // The leading space keeps the title out of the first column.
                    let mut text = format!(" {}", trim_line(format, title));
                    for line in lines.get(start..i).unwrap_or_default() {
                        text.push('\n');
                        text.push_str(muse_indent_mark(format, line));
                    }
                    self.muse_text(&text, depth)?
                } else {
                    self.inline.parse(trim_line(format, title), depth)?
                };
                if matches!(format, Format::Muse | Format::Textile) {
                    if attr.id.is_empty() && extensions.contains(Extension::AutoIdentifiers) {
                        attr.id = self.ids.unique(&auto_identifier(&xs, extensions));
                    } else if !attr.id.is_empty() {
                        self.ids.register(&attr.id);
                    }
                }
                out.push(Block::header(level, attr, xs));
                continue;
            }
            if format == Format::Textile {
                if let Some((name, attr, extended, body)) = textile_block(line) {
                    i += 1;
                    if name == "table" {
                        continue;
                    }
                    let start = i;
                    while i < lines.len()
                        && (extended || !lines[i].trim().is_empty())
                        && (!extended || textile_block(lines[i]).is_none())
                    {
                        i += 1;
                    }
                    if name == "###" {
                        continue;
                    }
                    let text = joined(body, lines.get(start..i).unwrap_or_default());
                    let text = text.trim_end_matches('\n');
                    let block = match name {
                        "bc" | "pre" => Block::code_block(
                            Attr::default(),
                            weavon_core::shared::text_owned(expand_tabs(
                                text,
                                self.inline.options.tab_stop,
                            )),
                        ),
                        "bq" => Block::BlockQuote(vec![Block::Para(
                            self.inline.parse(text, depth + 1)?,
                        )]),
                        _ => {
                            let para = Block::Para(self.inline.parse(text, depth)?);
                            if attr.is_empty() {
                                para
                            } else {
                                Block::div(attr, vec![para])
                            }
                        }
                    };
                    out.push(block);
                    continue;
                }
                if let Some(body) = line.strip_prefix("<pre>") {
                    let last = last_pre_close.get_or_insert_with(|| {
                        lines.iter().rposition(|line| line.contains("</pre>"))
                    });
                    if last.is_some_and(|last| last >= i) {
                        let (text, end) = collect_delimited(lines, i, body, "</pre>");
                        out.push(Block::code_block(
                            Attr::default(),
                            expand_tabs(text.trim_matches('\n'), self.inline.options.tab_stop)
                                .into(),
                        ));
                        i = end.unwrap_or(lines.len());
                    } else {
                        out.push(Block::raw_block(
                            RawFormat::new("html"),
                            weavon_core::shared::text_from("<pre>"),
                        ));
                        i += 1;
                        if !body.trim().is_empty() {
                            let start = i;
                            i = paragraph_end(format, lines, i);
                            let text = joined(body.trim(), lines.get(start..i).unwrap_or_default());
                            split_textile_html(self.inline.parse(&text, depth)?, &mut out);
                        }
                    }
                    continue;
                }
                if let Some(body) = line.strip_prefix("<notextile>") {
                    let (text, end) = collect_delimited(lines, i, body, "</notextile>");
                    out.push(Block::Para(vec![Inline::Str(
                        weavon_core::shared::text_owned(text),
                    )]));
                    i = end.unwrap_or(lines.len());
                    continue;
                }
                if block_html(trim)
                    && let Some(end) = line.find('>')
                {
                    out.push(Block::raw_block(
                        RawFormat::new("html"),
                        weavon_core::shared::text_from(&line[..=end]),
                    ));
                    if !weavon_core::shared::str_from(line, end + 1)
                        .trim()
                        .is_empty()
                    {
                        split_textile_html(
                            self.inline
                                .parse(weavon_core::shared::str_from(line, end + 1), depth)?,
                            &mut out,
                        );
                    }
                    i += 1;
                    continue;
                }
            }
            if format == Format::Muse
                && let Some(region) = MuseRegion::from_open_tag(trim)
            {
                let close = region.close_tag();
                let (text, end) = collect_delimited(lines, i, "", close);
                let text = text.trim_matches('\n');
                let block = match region {
                    MuseRegion::Example => Block::code_block(
                        Attr::default(),
                        weavon_core::shared::text_owned(strip_shared_margin(text)),
                    ),
                    MuseRegion::Verse => {
                        let mut verse = Vec::new();
                        for line in text.lines() {
                            let text = verse_line(line);
                            verse.push(self.muse_text(&text, depth + 1)?);
                        }
                        Block::LineBlock(verse)
                    }
                };
                out.push(block);
                i = end.unwrap_or(lines.len());
                continue;
            }
            if format == Format::Muse
                && let Some(first) = trim.strip_prefix("{{{")
                && last_example_close
                    .is_some_and(|last| last > i || last == i && first.contains("}}}"))
            {
                let (text, end) = collect_delimited(lines, i, first, "}}}");
                if let Some(end) = end {
                    out.push(Block::code_block(
                        Attr::default(),
                        weavon_core::shared::text_owned(strip_shared_margin(
                            text.trim_matches('\n'),
                        )),
                    ));
                    i = end;
                    if let Some((_, tail)) = lines[end - 1].split_once("}}}")
                        && !tail.trim().is_empty()
                    {
                        i = paragraph_end(format, lines, i);
                        let text = joined(tail.trim(), lines.get(end..i).unwrap_or_default());
                        out.push(Block::Para(self.inline.parse(&text, depth)?));
                    }
                    continue;
                }
            }
            if format == Format::Muse
                && let Some((raw_format, "")) = muse_literal_open(trim)
            {
                let (text, end) = collect_delimited(lines, i, "", "</literal>");
                out.push(Block::raw_block(
                    RawFormat::new(raw_format),
                    weavon_core::shared::text_from(text.trim_matches('\n')),
                ));
                i = end.unwrap_or(lines.len());
                continue;
            }
            if format == Format::Muse && line.starts_with("> ") {
                let mut verse = Vec::new();
                while let Some(text) = lines.get(i).and_then(|line| line.strip_prefix("> ")) {
                    let text = verse_line(text);
                    verse.push(self.inline.parse(&text, depth)?);
                    i += 1;
                }
                out.push(Block::LineBlock(verse));
                continue;
            }
            if format == Format::T2t
                && let Some((fence, raw)) = [("```", false), ("\"\"\"", true), ("'''", true)]
                    .into_iter()
                    .find(|(fence, _)| {
                        line.strip_prefix(fence)
                            .is_some_and(|rest| rest.is_empty() || rest.starts_with(' '))
                    })
            {
                let start = i;
                i += 1;
                let text = if weavon_core::shared::str_from(line, 3).trim().is_empty() {
                    while i < lines.len() && lines[i].trim_end() != fence {
                        i += 1;
                    }
                    let mut text = lines.get(start + 1..i).unwrap_or_default().join("\n");
                    if !text.is_empty() {
                        text.push('\n');
                    }
                    i = (i + 1).min(lines.len());
                    text
                } else {
                    weavon_data::concat2(weavon_core::shared::str_from(line, 4).trim_end(), "\n")
                };
                out.push(if raw {
                    Block::Para(vec![Inline::Str(weavon_core::shared::text_owned(text))])
                } else {
                    Block::code_block(Attr::default(), weavon_core::shared::text_owned(text))
                });
                continue;
            }
            if format == Format::T2t && line.starts_with('\t') {
                let (end, block) = self.t2t_quote(lines, i, depth)?;
                out.push(block);
                i = end;
                continue;
            }
            if format == Format::Haddock {
                if let Some(expr) = trim.strip_prefix(">>> ") {
                    let mut xs = vec![
                        classed_code(&["prompt"], ">>>"),
                        Inline::Space,
                        classed_code(&["haskell", "expr"], expr),
                    ];
                    i += 1;
                    while let Some(result) = lines
                        .get(i)
                        .filter(|s| !s.trim().is_empty() && !s.trim_start().starts_with(">>> "))
                    {
                        xs.push(Inline::LineBreak);
                        xs.push(classed_code(&["result"], result.trim()));
                        i += 1;
                    }
                    out.push(Block::Para(xs));
                    continue;
                }
                if trim.starts_with('>') {
                    let mut code = Vec::new();
                    while let Some(rest) =
                        lines.get(i).and_then(|s| s.trim_start().strip_prefix('>'))
                    {
                        code.push(rest.strip_prefix(' ').unwrap_or(rest));
                        i += 1;
                    }
                    out.push(Block::code_block(
                        Attr::default(),
                        weavon_core::shared::text_owned(code.join("\n")),
                    ));
                    continue;
                }
                if let Some(property) = trim.strip_prefix("prop>") {
                    out.push(Block::code_block(
                        Attr::new(
                            "",
                            vec![
                                weavon_core::shared::text_from("property"),
                                weavon_core::shared::text_from("haskell"),
                            ],
                            vec![],
                        ),
                        weavon_core::shared::text_from(property.trim_start()),
                    ));
                    i += 1;
                    continue;
                }
                if trim == "@"
                    && let (text, Some(end)) = collect_delimited(lines, i, "", "\n@")
                {
                    let text = text.strip_prefix('\n').unwrap_or(&text);
                    let mut xs = Vec::new();
                    let mut has_markup = false;
                    for line in text.lines() {
                        let contents = self.haddock_code(line, depth)?;
                        has_markup |=
                            !matches!(contents.as_slice(), [Inline::Code(b)] if b.0.is_empty());
                        let module = matches!(contents.first(), Some(Inline::Code(b)) if b.0.has_class("module"));
                        if !xs.is_empty() && !module {
                            xs.push(Inline::LineBreak);
                        }
                        xs.extend(contents);
                    }
                    out.push(if has_markup {
                        Block::Para(xs)
                    } else {
                        Block::code_block(
                            Attr::default(),
                            weavon_core::shared::text_owned(weavon_data::concat2(text, "\n")),
                        )
                    });
                    i = end;
                    continue;
                }
            }
            if table_start(format, line)
                && let Some((end, block)) = self.table(lines, i, depth)?
            {
                out.push(block);
                i = end;
                continue;
            }
            if definition(format, line).is_some() {
                self.open_lists += 1;
                let (end, block) = self.definitions(lines, i, depth)?;
                self.open_lists -= 1;
                out.push(block);
                i = end;
                continue;
            }
            if list_marker(format, line).is_some() {
                self.open_lists += 1;
                let (end, blocks) = self.lists(lines, i, depth)?;
                self.open_lists -= 1;
                out.extend(blocks);
                i = end;
                continue;
            }
            let quoted = format == Format::Muse
                && (2..6).contains(&(line.len() - line.trim_start_matches(' ').len()));
            let start = i;
            i = paragraph_end(format, lines, i + 1);
            let text = lines
                .get(start..i)
                .unwrap_or_default()
                .iter()
                .filter(|line| format != Format::T2t || !t2t_comment(line))
                .map(|line| muse_indent_mark(format, line))
                .collect::<Vec<_>>()
                .join("\n");
            let xs = self.muse_text(&text, depth)?;
            if format == Format::Textile {
                split_textile_html(xs, &mut out);
            } else {
                let para = if format == Format::T2t
                    && lines
                        .get(i)
                        .and_then(|line| list_marker(format, line))
                        .is_some()
                    || format == Format::Haddock
                        && matches!(xs.as_slice(), [Inline::Span(b)]
                            if b.0.has_class("anchor") && b.1.is_empty())
                {
                    Block::Plain(xs)
                } else {
                    Block::Para(xs)
                };
                if quoted {
                    out.push(Block::BlockQuote(vec![para]));
                } else {
                    out.push(para);
                }
            }
        }
        while let Some((close, mut outer)) = regions.pop() {
            close_muse_region(&mut outer, out, close);
            out = outer;
        }
        Ok(out)
    }
}

fn strip_shared_margin(text: &str) -> String {
    let margin = text
        .lines()
        .filter(|line| !line.trim().is_empty())
        .map(|line| line.len() - line.trim_start_matches(' ').len())
        .min()
        .unwrap_or(0);
    text.lines()
        .map(|line| line.get(margin..).unwrap_or(""))
        .collect::<Vec<_>>()
        .join("\n")
}

fn close_quote(frames: &mut Vec<Vec<Block>>) {
    if let Some(frame) = frames.pop()
        && let Some(parent) = frames.last_mut()
    {
        parent.push(Block::BlockQuote(frame));
    }
}

fn joined(first: &str, other: &[&str]) -> String {
    if other.is_empty() {
        first.into()
    } else if first.is_empty() {
        other.join("\n")
    } else {
        weavon_data::concat3(first, "\n", &(other.join("\n")))
    }
}

enum MuseRegion {
    Example,
    Verse,
}

impl MuseRegion {
    fn from_open_tag(tag: &str) -> Option<Self> {
        match tag {
            "<example>" => Some(Self::Example),
            "<verse>" => Some(Self::Verse),
            _ => None,
        }
    }

    fn close_tag(&self) -> &'static str {
        match self {
            Self::Example => "</example>",
            Self::Verse => "</verse>",
        }
    }
}

fn textile_alignment_rank(align: Alignment) -> u8 {
    match align {
        Alignment::AlignLeft => 0,
        Alignment::AlignRight => 1,
        Alignment::AlignCenter => 2,
        Alignment::AlignDefault => 3,
    }
}

fn collect_delimited(
    lines: &[&str],
    start: usize,
    first: &str,
    close: &str,
) -> (String, Option<usize>) {
    let mut out = String::new();
    for (offset, line) in std::iter::once(first)
        .chain(lines.get(start + 1..).unwrap_or_default().iter().copied())
        .enumerate()
    {
        if close == "\n@" && offset > 0 && line.trim() == "@" {
            return (out, Some(start + offset + 1));
        }
        if let Some((body, _)) = line.split_once(close) {
            if offset > 0 {
                out.push('\n');
            }
            out.push_str(body);
            return (out, Some(start + offset + 1));
        }
        if offset > 0 {
            out.push('\n');
        }
        out.push_str(line);
    }
    (out, None)
}

fn expand_tabs(text: &str, tab_stop: i64) -> String {
    let tab_stop = usize::try_from(tab_stop).unwrap_or(4).clamp(1, 32);
    let mut out = String::new();
    let mut column = 0;
    for c in text.chars() {
        if c == '\t' {
            let spaces = tab_stop - column % tab_stop;
            out.extend(std::iter::repeat_n(' ', spaces));
            column += spaces;
        } else {
            out.push(c);
            column = if c == '\n' { 0 } else { column + 1 };
        }
    }
    out
}

fn t2t_comment(line: &str) -> bool {
    line.starts_with('%') && t2t_macro(line).is_none()
}

fn strip_t2t_comments(lines: &mut Vec<&str>) {
    let mut comment = false;
    let mut fence = None;
    lines.retain_mut(|line| {
        let trimmed = line.trim_end();
        if let Some(current) = fence {
            if trimmed == current {
                fence = None;
            }
            return true;
        }
        if trimmed == "%%%" {
            comment = !comment;
            *line = "%";
            return comment;
        }
        if comment {
            return false;
        }
        if ["```", "\"\"\"", "'''"].contains(&trimmed) {
            fence = Some(trimmed);
        }
        true
    });
}

fn note_definition(format: Format, line: &str) -> Option<(&str, &str)> {
    let (id, body) = match format {
        Format::Textile => {
            let (id, body) = line.strip_prefix("fn")?.split_once('.')?;
            (id.trim_end_matches('^'), body)
        }
        Format::Muse => {
            let (open, close) = if line.starts_with('[') {
                ('[', ']')
            } else {
                ('{', '}')
            };
            let (id, body) = line.strip_prefix(open)?.split_once(close)?;
            let text = body.trim_start_matches([' ', '\t']);
            return (!id.is_empty() && id.bytes().all(|c| c.is_ascii_digit()) && text != body)
                .then(|| {
                    (
                        weavon_core::shared::str_to(line, id.len() + 2),
                        weavon_core::shared::str_from(body, body.len() - text.len() - 1),
                    )
                });
        }
        _ => return None,
    };
    (!id.is_empty()
        && id.bytes().all(|c| c.is_ascii_digit())
        && body.starts_with(char::is_whitespace))
    .then_some((id, body.trim_start()))
}

fn reference(line: &str) -> Option<(&str, &str)> {
    let (id, url) = line.strip_prefix('[')?.split_once(']')?;
    let url = url.trim_end();
    if !id.is_empty()
        && id.chars().all(|c| c.is_alphanumeric() || "-_".contains(c))
        && !url.contains(char::is_whitespace)
        && url.starts_with(|c: char| c.is_alphanumeric() || "/#".contains(c))
    {
        Some((id, url))
    } else {
        None
    }
}

fn heading(format: Format, line: &str) -> Option<(i64, Attr, &str)> {
    match format {
        Format::Textile => {
            let rest = line.strip_prefix('h')?;
            let level = rest.bytes().next()?.checked_sub(b'0')?;
            if !(1..=6).contains(&level) {
                return None;
            }
            let (attr, rest) = attributes(weavon_core::shared::str_from(rest, 1));
            let text = rest.strip_prefix('.')?;
            text.starts_with(char::is_whitespace)
                .then_some((i64::from(level), attr, text))
        }
        Format::T2t => {
            let line = line.trim();
            let marker = line.chars().next()?;
            if !matches!(marker, '=' | '+') {
                return None;
            }
            let count = line.bytes().take_while(|&c| c == marker as u8).count();
            if count > 5 {
                return None;
            }
            let (text, anchor) =
                if let Some((text, id)) = line.strip_suffix(']').and_then(|s| s.rsplit_once('[')) {
                    if id.chars().all(|c| c.is_alphanumeric() || "_-".contains(c)) {
                        (text, id)
                    } else {
                        return None;
                    }
                } else {
                    (line, "")
                };
            let body = text
                .get(count..)?
                .strip_suffix(weavon_core::shared::str_to(line, count))?
                .trim();
            if body.is_empty() || body.starts_with(marker) || body.ends_with(marker) {
                return None;
            }
            Some((count as i64, Attr::new(anchor, vec![], vec![]), body))
        }
        Format::Muse | Format::Haddock => {
            let marker = if format == Format::Muse { b'*' } else { b'=' };
            let count = line.bytes().take_while(|&c| c == marker).count();
            let title = weavon_core::shared::str_from(line, count);
            let spaced = trim_line_start(format, title).len() < title.len();
            ((1..=6).contains(&count) && spaced).then_some((count as i64, Attr::default(), title))
        }
        _ => None,
    }
}

fn horizontal_rule(format: Format, line: &str) -> bool {
    match format {
        Format::Textile | Format::Muse => {
            line.len() >= if format == Format::Textile { 3 } else { 4 }
                && line.bytes().all(|c| c == b'-')
        }
        Format::T2t => line.len() >= 20 && line.bytes().all(|c| matches!(c, b'-' | b'_' | b'=')),
        Format::Haddock => line.len() >= 3 && line.bytes().all(|c| c == b'_'),
        _ => false,
    }
}

fn textile_block(line: &str) -> Option<(&str, Attr, bool, &str)> {
    for name in ["p", "bc", "pre", "bq", "###", "table"] {
        if let Some(rest) = line.strip_prefix(name) {
            let (attr, tail) = attributes(rest);
            if matches!(name, "bc" | "pre") && !attr.is_empty() {
                continue;
            }
            if let Some(body) = tail.strip_prefix('.') {
                let (extended, body) = body.strip_prefix('.').map_or((false, body), |s| (true, s));
                if extended && !matches!(name, "bc" | "pre" | "p") {
                    continue;
                }
                if body.is_empty() || body.starts_with(char::is_whitespace) {
                    return Some((name, attr, extended, body.trim_start()));
                }
            }
        }
    }
    None
}

/// Trims a line. Muse white space is a space, a tab or a carriage return.
fn trim_line(format: Format, line: &str) -> &str {
    if format == Format::Muse {
        line.trim_matches([' ', '\t', '\r'])
    } else {
        line.trim()
    }
}

/// Trims the start of a line in the same way as `trim_line`.
fn trim_line_start(format: Format, line: &str) -> &str {
    if format == Format::Muse {
        line.trim_start_matches([' ', '\t', '\r'])
    } else {
        line.trim_start()
    }
}

/// Trims a paragraph line. A Muse line with leading white space keeps one
/// space, so an anchor can start only in the first column of a source line.
fn muse_indent_mark(format: Format, line: &str) -> &str {
    let text = trim_line(format, line);
    let indent = line.len() - trim_line_start(format, line).len();
    if format == Format::Muse && indent > 0 && !text.is_empty() {
        weavon_core::shared::str_from(line, indent - 1).trim_end_matches([' ', '\t', '\r'])
    } else {
        text
    }
}

fn block_html(line: &str) -> bool {
    line.strip_prefix('<')
        .map(|s| s.trim_start_matches('/'))
        .is_some_and(|s| {
            let name = s.split([' ', '>', '\t']).next().unwrap_or("");
            matches!(
                name,
                "div"
                    | "p"
                    | "section"
                    | "table"
                    | "ul"
                    | "ol"
                    | "blockquote"
                    | "hr"
                    | "script"
                    | "style"
            )
        })
}

fn split_textile_html(xs: Vec<Inline>, out: &mut Vec<Block>) {
    let mut para = Vec::new();
    for x in xs {
        if let Inline::RawInline(b) = &x
            && block_html(&b.1)
        {
            let (tag, raw) = &**b;
            while matches!(para.last(), Some(Inline::Space | Inline::LineBreak)) {
                para.pop();
            }
            if !para.is_empty() {
                out.push(Block::Para(std::mem::take(&mut para)));
            }
            out.push(Block::raw_block(tag.clone(), raw.clone()));
        } else if !para.is_empty() || !matches!(x, Inline::Space | Inline::LineBreak) {
            para.push(x);
        }
    }
    if !para.is_empty() {
        out.push(Block::Para(para));
    }
}

fn paragraph_end(format: Format, lines: &[&str], mut i: usize) -> usize {
    while let Some(line) = lines.get(i) {
        if line.trim().is_empty() || paragraph_ends(format, line) {
            break;
        }
        i += 1;
    }
    i
}

fn paragraph_ends(format: Format, line: &str) -> bool {
    match format {
        Format::Textile => {
            list_marker(format, line).is_some()
                || definition(format, line).is_some()
                || line.starts_with("<pre>")
                || block_html(line.trim())
        }
        Format::T2t => {
            horizontal_rule(format, line.trim())
                || line.starts_with('\t')
                || line.starts_with("```")
                || line.starts_with("\"\"\"")
                || heading(format, line).is_some()
                || table_start(format, line)
                || list_marker(format, line).is_some()
        }
        Format::Muse => {
            heading(format, line).is_some()
                || table_start(format, line)
                || list_marker(format, line).is_some()
                || line.starts_with("<example>")
                || line.trim_start().starts_with("{{{")
                || muse_literal_open(line.trim()).is_some_and(|(_, rest)| rest.is_empty())
                || muse_region(line.trim()).is_some()
                || matches!(line.trim(), "</quote>" | "</center>" | "</right>")
                || line.starts_with("> ")
        }
        _ => false,
    }
}

fn classed_code(classes: &[&str], text: &str) -> Inline {
    Inline::code(
        Attr::new(
            "",
            classes
                .iter()
                .map(|s| weavon_core::shared::text_from(s))
                .collect(),
            vec![],
        ),
        weavon_core::shared::text_from(text),
    )
}

pub(crate) fn is_abbreviation(word: &str, options: &ReaderOptions) -> bool {
    options.abbreviations.contains(word) || default_abbreviations().contains(&word)
}

fn verse_line(line: &str) -> String {
    let body = line.trim_start_matches(' ');
    weavon_data::concat2(&("\u{a0}".repeat(line.len() - body.len())), body)
}

fn close_muse_region(outer: &mut Vec<Block>, inner: Vec<Block>, close: &str) {
    if close == "</quote>" {
        outer.push(Block::BlockQuote(inner));
    } else {
        outer.extend(inner);
    }
}

fn muse_region(line: &str) -> Option<&'static str> {
    match line {
        "<quote>" => Some("</quote>"),
        "<center>" => Some("</center>"),
        "<right>" => Some("</right>"),
        _ => None,
    }
}

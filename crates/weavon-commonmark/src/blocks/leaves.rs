use weavon_ast::{Attr, Text};

use super::{Align, CodeBlockData, Kind, Parser, Start, TableData};
use crate::attrs;
use crate::inlines::LinkDef;
use crate::scan::{
    is_space_or_tab, normalize_label, scan_closing_tag, scan_link_destination, scan_link_label,
    scan_link_title, scan_open_tag, skip_spnl, unescape, unescape_destination,
};
use crate::sourcepos::{Anchor, BlockPos, CellPos, Point};

impl Parser<'_> {
    pub(super) fn start_atx_heading(&mut self) -> Start {
        if self.indented {
            return Start::None;
        }
        let Some(level) = atx_level(self.rest()) else {
            return Start::None;
        };
        self.advance_next_nonspace();
        self.advance_offset(level, false);
        self.close_unmatched_blocks();
        let raw = self.line.get(self.offset..).unwrap_or("");
        let stripped = strip_closing_hashes(raw);
        let mut attr = Attr::default();
        let content = if self.config.attributes {
            let (rest, pairs) = trailing_attributes(stripped);
            if let Some(pairs) = pairs {
                let inner = strip_closing_hashes(rest);
                if !inner.trim().is_empty() {
                    attr = attrs::merge(pairs, Attr::default());
                }
                Text::new(inner)
            } else {
                Text::new(stripped)
            }
        } else {
            Text::new(stripped)
        };
        let index = self.add_child(Kind::Heading {
            level: level as i64,
            setext: false,
        });
        self.anchor_content(index, self.offset);
        if let Some(node) = self.nodes.get_mut(index) {
            node.content = content;
            node.set_attr(attr);
        }
        self.close_unmatched_blocks();
        self.add_empty_paragraph();
        Start::Consumed
    }

    /// No-op in Pandoc 3.14: EOF terminates blocks directly without adding a
    /// trailing empty paragraph.
    pub(super) fn add_empty_paragraph(&mut self) {}

    pub(super) fn start_fenced_code(&mut self) -> Start {
        if self.indented {
            return Start::None;
        }
        let rest = self.rest();
        let fence_char = match rest.as_bytes().first() {
            Some(&c @ (b'`' | b'~')) => c,
            _ => return Start::None,
        };
        let fence_len = rest.bytes().take_while(|&b| b == fence_char).count();
        if fence_len < 3 {
            return Start::None;
        }
        let info = rest.get(fence_len..).unwrap_or("");
        if fence_char == b'`' && info.contains('`') {
            return Start::None;
        }
        let info = Text::new(info.trim_matches([' ', '\t']));
        self.close_unmatched_blocks();
        let fence_offset = self.indent;
        self.add_child(Kind::CodeBlock(Box::new(CodeBlockData {
            fenced: true,
            fence_char,
            fence_len,
            fence_offset,
            info,
        })));
        Start::Consumed
    }

    pub(super) fn start_html_block(&mut self, container: usize) -> Start {
        if self.indented || self.byte(self.next_nonspace) != b'<' {
            return Start::None;
        }
        let rest = self.rest().to_owned();
        let Some(kind) = html_block_start(&rest) else {
            return Start::None;
        };
        if kind == 7 && matches!(self.kind(container), Kind::Paragraph) {
            return Start::None;
        }
        self.close_unmatched_blocks();
        self.add_child(Kind::HtmlBlock(kind));
        Start::Leaf
    }

    pub(super) fn start_setext_heading(&mut self, container: usize) -> Start {
        if self.indented || !matches!(self.kind(container), Kind::Paragraph) {
            return Start::None;
        }
        let rest = self.rest();
        let level = match rest.as_bytes().first() {
            Some(b'=') => 1,
            Some(b'-') => 2,
            _ => return Start::None,
        };
        let marker = if level == 1 { b'=' } else { b'-' };
        let run = rest.bytes().take_while(|&b| b == marker).count();
        if !rest
            .get(run..)
            .is_some_and(|r| r.bytes().all(is_space_or_tab))
        {
            return Start::None;
        }
        self.close_unmatched_blocks();
        let content = self
            .nodes
            .get(container)
            .map(|n| n.content.clone())
            .unwrap_or_default();
        let original_len = content.len();
        let content = self.extract_refs(container, &content);
        if let Some(node) = self.nodes.get_mut(container) {
            node.content_origin += original_len - content.len();
        }
        if content.trim().is_empty() {
            if let Some(node) = self.nodes.get_mut(container) {
                node.content = Text::from(content);
            }
            return Start::None;
        }
        let mut content = content;
        let mut attr = Attr::default();
        if self.config.attributes {
            let trimmed = content.trim_end().to_owned();
            let (rest, pairs) = trailing_attributes(&trimmed);
            if let Some(pairs) = pairs {
                attr = attrs::merge(pairs, Attr::default());
                content = rest.to_owned();
            }
        }
        let marker = self
            .config
            .sourcepos
            .then(|| self.point(self.next_nonspace));
        self.record_line(container, self.next_nonspace);
        if let Some(node) = self.nodes.get_mut(container) {
            if let Some(marker) = marker {
                node.source
                    .get_or_insert_with(|| Box::new(BlockPos::default()))
                    .marker = Some(marker);
            }
            node.kind = Kind::Heading {
                level,
                setext: true,
            };
            node.content = Text::from(content);
            node.set_attr(attr);
        }
        self.offset = self.line.len();
        Start::Leaf
    }

    pub(super) fn start_thematic_break(&mut self) -> Start {
        if self.indented {
            return Start::None;
        }
        let last_other = *self.last_other.get_or_insert_with(|| {
            self.line
                .bytes()
                .rposition(|b| !matches!(b, b' ' | b'\t' | b'*' | b'-' | b'_'))
        });
        let other_after = last_other.is_some_and(|i| i >= self.next_nonspace);
        if other_after || !is_thematic_break(self.rest()) {
            return Start::None;
        }
        self.close_unmatched_blocks();
        self.add_child(Kind::ThematicBreak);
        self.offset = self.line.len();
        Start::Leaf
    }

    pub(super) fn start_table(&mut self, container: usize) -> Start {
        if self.indented || !matches!(self.kind(container), Kind::Paragraph) {
            return Start::None;
        }
        let Some(aligns) = parse_dividers(self.rest()) else {
            return Start::None;
        };
        let Some(node) = self.nodes.get(container) else {
            return Start::None;
        };
        let header_line = node.content.trim_end_matches('\n');
        if header_line.contains('\n') {
            return Start::None;
        }
        let Some(mut header) = parse_cells(header_line, self.config.sourcepos) else {
            return Start::None;
        };
        if header.len() != aligns.len() {
            return Start::None;
        }
        let positions = if self.config.sourcepos {
            let origin = node
                .source
                .as_deref()
                .and_then(|s| s.anchors.first())
                .map_or(Point::default(), |a| a.point);
            vec![cell_positions(header_line, &mut header, origin)]
        } else {
            Vec::new()
        };
        self.close_unmatched_blocks();
        let table = self.tables.len();
        let marker = self
            .config
            .sourcepos
            .then(|| self.point(self.next_nonspace));
        self.record_line(container, self.next_nonspace);
        self.tables.push(TableData {
            aligns,
            header: header.into_iter().map(|cell| cell.text).collect(),
            rows: Vec::new(),
            positions,
            cells: 0,
        });
        if let Some(node) = self.nodes.get_mut(container) {
            node.kind = Kind::Table(table);
            if let Some(marker) = marker {
                node.source
                    .get_or_insert_with(|| Box::new(BlockPos::default()))
                    .marker = Some(marker);
            }
            node.content.clear();
        }
        Start::Consumed
    }

    /// The cells of this line as a table row. The parser removes at most 3 spaces
    /// before a row, so a fourth space is an empty cell before the first `|`
    /// (`pCells` in `Commonmark/Extensions/PipeTable.hs`).
    pub(super) fn table_row(&self) -> Option<Vec<ParsedCell>> {
        let line = self.rest();
        let lead = self.indent >= 4 && line.starts_with('|');
        let mut cells = match parse_cells(line, self.config.sourcepos) {
            Some(cells) => cells,
            None if lead && line.trim_matches([' ', '\t']) == "|" => Vec::new(),
            None => return None,
        };
        if lead {
            cells.insert(0, ParsedCell::default());
        }
        Some(cells)
    }

    pub(super) fn add_table_row(&mut self, container: usize) {
        let mut cells = self
            .pending_table_row
            .take()
            .or_else(|| self.table_row())
            .unwrap_or_default();
        let positions = self
            .config
            .sourcepos
            .then(|| cell_positions(self.rest(), &mut cells, self.point(self.next_nonspace)));
        if let Kind::Table(table) = *self.kind(container)
            && let Some(data) = self.tables.get_mut(table)
        {
            cells.truncate(data.aligns.len());
            data.cells += cells.len();
            let mut row: Vec<_> = cells.into_iter().map(|cell| cell.text).collect();
            row.resize_with(data.aligns.len(), Text::default);
            data.rows.push(row);
            if let Some(positions) = positions {
                data.positions.push(positions);
            }
        }
    }

    pub(super) fn start_indented_code(&mut self) -> Start {
        if !self.indented || matches!(self.kind(self.tip), Kind::Paragraph) || self.blank {
            return Start::None;
        }
        self.advance_offset(4, true);
        self.close_unmatched_blocks();
        self.add_child(Kind::CodeBlock(Box::new(CodeBlockData {
            fenced: false,
            fence_char: 0,
            fence_len: 0,
            fence_offset: 0,
            info: Text::default(),
        })));
        Start::Leaf
    }
}

pub(super) fn accepts_lines(kind: &Kind) -> bool {
    matches!(
        kind,
        Kind::Paragraph | Kind::CodeBlock { .. } | Kind::HtmlBlock(_) | Kind::Table(_)
    )
}

pub(super) fn maybe_special(b: u8) -> bool {
    matches!(
        b,
        b'#' | b'`'
            | b'~'
            | b'*'
            | b'+'
            | b'_'
            | b'='
            | b'<'
            | b'>'
            | b'-'
            | b':'
            | b'|'
            | b'['
            | b'('
            | b'{'
    ) || b.is_ascii_alphanumeric()
        // A letter beyond ASCII can start a fancy list item.
        || b >= 0x80
}

fn atx_level(rest: &str) -> Option<usize> {
    let level = rest.bytes().take_while(|&b| b == b'#').count();
    if !(1..=6).contains(&level) {
        return None;
    }
    match rest.as_bytes().get(level) {
        None | Some(b' ' | b'\t') => Some(level),
        _ => None,
    }
}

fn strip_closing_hashes(content: &str) -> &str {
    let trimmed = content.trim_end_matches([' ', '\t']);
    let without = trimmed.trim_end_matches('#');
    if without.len() == trimmed.len() {
        return trimmed;
    }
    if without.is_empty() {
        return "";
    }
    if without.ends_with([' ', '\t']) {
        return without.trim_end_matches([' ', '\t']);
    }
    trimmed
}

/// Splits `{...}` attributes from the end of a heading.
fn trailing_attributes(content: &str) -> (&str, Option<attrs::Pairs>) {
    let trimmed = content.trim_end_matches([' ', '\t']);
    if !trimmed.ends_with('}') {
        return (content, None);
    }
    let mut search = trimmed.len();
    while let Some(open) = trimmed.get(..search).and_then(|t| t.rfind('{')) {
        // Attributes directly after a word belong to the word, not to the heading.
        let separated = open == 0
            || trimmed
                .get(..open)
                .is_some_and(|t| t.ends_with([' ', '\t']));
        if separated
            && let Some((end, pairs)) = attrs::parse_attributes(trimmed, open)
            && end == trimmed.len()
        {
            return (trimmed.get(..open).unwrap_or(""), Some(pairs));
        }
        search = open;
    }
    (content, None)
}

fn is_thematic_break(rest: &str) -> bool {
    let mut marker = None;
    let mut count = 0;
    for b in rest.bytes() {
        match b {
            b' ' | b'\t' => {}
            b'*' | b'-' | b'_' => {
                if marker.is_some_and(|m| m != b) {
                    return false;
                }
                marker = Some(b);
                count += 1;
            }
            _ => return false,
        }
    }
    count >= 3
}

const BLOCK_TAGS: &[&str] = &[
    "address",
    "article",
    "aside",
    "base",
    "basefont",
    "blockquote",
    "body",
    "caption",
    "center",
    "col",
    "colgroup",
    "dd",
    "details",
    "dialog",
    "dir",
    "div",
    "dl",
    "dt",
    "fieldset",
    "figcaption",
    "figure",
    "footer",
    "form",
    "frame",
    "frameset",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "head",
    "header",
    "hr",
    "html",
    "iframe",
    "legend",
    "li",
    "link",
    "main",
    "menu",
    "menuitem",
    "nav",
    "noframes",
    "ol",
    "optgroup",
    "option",
    "p",
    "param",
    "search",
    "section",
    "summary",
    "table",
    "tbody",
    "td",
    "tfoot",
    "th",
    "thead",
    "title",
    "tr",
    "track",
    "ul",
];

fn html_block_start(rest: &str) -> Option<u8> {
    let lower: String = rest
        .chars()
        .take(16)
        .collect::<String>()
        .to_ascii_lowercase();
    let bytes = lower.as_bytes();
    for tag in ["script", "pre", "textarea", "style"] {
        if let Some(after) = lower.strip_prefix('<').and_then(|r| r.strip_prefix(tag))
            && matches!(after.as_bytes().first(), None | Some(b' ' | b'\t' | b'>'))
        {
            return Some(1);
        }
    }
    if lower.starts_with("<!--") {
        return Some(2);
    }
    if lower.starts_with("<?") {
        return Some(3);
    }
    if lower.starts_with("<!") && bytes.get(2).is_some_and(u8::is_ascii_alphabetic) {
        return Some(4);
    }
    if rest.starts_with("<![CDATA[") {
        return Some(5);
    }
    let name_start = if lower.starts_with("</") { 2 } else { 1 };
    let name_len = bytes.get(name_start..).map_or(0, |r| {
        r.iter().take_while(|b| b.is_ascii_alphanumeric()).count()
    });
    let name = lower.get(name_start..name_start + name_len).unwrap_or("");
    if BLOCK_TAGS.contains(&name) {
        let after = bytes.get(name_start + name_len..).unwrap_or(&[]);
        if matches!(after.first(), None | Some(b' ' | b'\t' | b'>')) || after.starts_with(b"/>") {
            return Some(6);
        }
    }
    let b = rest.as_bytes();
    let end = scan_open_tag(b, 0).or_else(|| scan_closing_tag(b, 0))?;
    if b.get(end..)
        .is_some_and(|r| r.iter().all(|&c| is_space_or_tab(c)))
    {
        return Some(7);
    }
    None
}

pub(super) fn html_block_ends(kind: u8, line: &str) -> bool {
    let lower = line.to_ascii_lowercase();
    match kind {
        1 => ["</script>", "</pre>", "</textarea>", "</style>"]
            .iter()
            .any(|t| lower.contains(t)),
        2 => line.contains("-->"),
        3 => line.contains("?>"),
        4 => line.contains('>'),
        5 => line.contains("]]>"),
        _ => false,
    }
}

/// Parses a link reference definition at the start of `s`.
pub(super) fn parse_reference(text: &str, attributes: bool) -> Option<(usize, String, LinkDef)> {
    let s = text.as_bytes();
    let label_end = scan_link_label(s, 0)?;
    if s.get(label_end) != Some(&b':') {
        return None;
    }
    let raw_label = String::from_utf8_lossy(s.get(1..label_end - 1)?).into_owned();
    let p = skip_spnl(s, label_end + 1);
    let (dest_end, dest) = scan_link_destination(s, p)?;
    if dest_end == p && s.get(p) != Some(&b'<') {
        return None;
    }
    let before_title = dest_end;
    let q = skip_spnl(s, before_title);
    let at_line_end = |pos: usize| -> Option<usize> {
        let mut p = pos;
        while s.get(p).is_some_and(|&b| is_space_or_tab(b)) {
            p += 1;
        }
        match s.get(p) {
            None => Some(p),
            Some(b'\n') => Some(p + 1),
            _ => None,
        }
    };
    let with_attrs = |pos: usize| -> Option<(usize, attrs::Pairs)> {
        if let Some(e) = at_line_end(pos) {
            return Some((e, Vec::new()));
        }
        if !attributes {
            return None;
        }
        let mut p = pos;
        while s.get(p).is_some_and(|&b| is_space_or_tab(b)) {
            p += 1;
        }
        let (attr_end, pairs) = attrs::parse_attributes(text, p)?;
        at_line_end(attr_end).map(|e| (e, pairs))
    };
    let mut title = String::new();
    let mut found = None;
    if q != before_title
        && let Some((title_end, raw)) = scan_link_title(s, q)
        && let Some(e) = with_attrs(title_end)
    {
        title = unescape(raw);
        found = Some(e);
    }
    let (end, pairs) = match found {
        Some(e) => e,
        None => with_attrs(before_title)?,
    };
    let label = normalize_label(&raw_label);
    if label.is_empty() {
        return None;
    }
    Some((
        end,
        label,
        LinkDef {
            url: unescape_destination(dest),
            title,
            attr: attrs::merge(pairs, Attr::default()),
        },
    ))
}

fn parse_dividers(line: &str) -> Option<Vec<Align>> {
    let trimmed = line.trim_matches([' ', '\t']);
    let has_lead = trimmed.starts_with('|');
    let inner = trimmed.strip_prefix('|').unwrap_or(trimmed);
    let has_trail = inner.ends_with('|') && !inner.is_empty();
    let inner = if has_trail {
        inner.get(..inner.len() - 1).unwrap_or("")
    } else {
        inner
    };
    let mut aligns = Vec::new();
    for part in inner.split('|') {
        let p = part.trim_matches([' ', '\t']);
        let left = p.starts_with(':');
        let right = p.ends_with(':') && p.len() > 1;
        let dashes = p.trim_start_matches(':').trim_end_matches(':');
        if dashes.is_empty() || !dashes.bytes().all(|b| b == b'-') {
            return None;
        }
        if p.len() > dashes.len() + usize::from(left) + usize::from(right) {
            return None;
        }
        aligns.push(match (left, right) {
            (true, true) => Align::Center,
            (true, false) => Align::Left,
            (false, true) => Align::Right,
            (false, false) => Align::Default,
        });
    }
    if !has_lead && !has_trail && aligns.len() < 2 {
        return None;
    }
    Some(aligns)
}

#[derive(Default)]
pub(super) struct ParsedCell {
    text: Text,
    offset: usize,
    escapes: Vec<usize>,
}

fn cell_positions(line: &str, cells: &mut [ParsedCell], mut point: Point) -> Vec<CellPos> {
    let mut previous = 0;
    cells
        .iter_mut()
        .map(|cell| {
            for ch in line.get(previous..cell.offset).unwrap_or("").chars() {
                point.col += if ch == '\t' {
                    4 - (point.col - 1) % 4
                } else {
                    1
                };
            }
            previous = cell.offset;
            CellPos {
                anchor: Anchor { offset: 0, point },
                escapes: std::mem::take(&mut cell.escapes),
            }
        })
        .collect()
}

/// Splits a table row into cells. A `\|` stays in the cell as `|`.
fn parse_cells(line: &str, sourcepos: bool) -> Option<Vec<ParsedCell>> {
    let trimmed = line.trim_matches([' ', '\t']);
    if trimmed == "|" {
        return None;
    }
    let leading = line.len() - line.trim_start_matches([' ', '\t']).len();
    let bytes = trimmed.as_bytes();
    let mut cells = Vec::new();
    let mut current = String::new();
    let mut escapes = Vec::new();
    let mut pipes = 0;
    let mut i = 0;
    let mut start = 0;
    if bytes.first() == Some(&b'|') {
        pipes += 1;
        i = 1;
        start = 1;
    }
    let mut seg_start = start;
    let mut ended_with_pipe = false;
    while i < bytes.len() {
        ended_with_pipe = false;
        match bytes.get(i) {
            Some(b'\\') if bytes.get(i + 1) == Some(&b'|') => {
                current.push_str(trimmed.get(seg_start..i).unwrap_or(""));
                if sourcepos {
                    escapes.push(current.len());
                }
                current.push('|');
                i += 2;
                seg_start = i;
            }
            Some(b'|') => {
                if current.is_empty() {
                    let seg = trimmed.get(seg_start..i).unwrap_or("");
                    cells.push(make_cell(
                        seg,
                        leading + start,
                        std::mem::take(&mut escapes),
                    ));
                } else {
                    current.push_str(trimmed.get(seg_start..i).unwrap_or(""));
                    cells.push(make_cell(
                        &current,
                        leading + start,
                        std::mem::take(&mut escapes),
                    ));
                    current.clear();
                }
                start = i + 1;
                pipes += 1;
                i += 1;
                seg_start = i;
                ended_with_pipe = true;
            }
            _ => i += 1,
        }
    }
    if !ended_with_pipe {
        let tail = trimmed.get(seg_start..).unwrap_or("");
        if current.is_empty() {
            cells.push(make_cell(tail, leading + start, escapes));
        } else {
            current.push_str(tail);
            cells.push(make_cell(&current, leading + start, escapes));
        }
    }
    if pipes == 0 {
        return None;
    }
    Some(cells)
}

fn make_cell(text: &str, offset: usize, mut escapes: Vec<usize>) -> ParsedCell {
    let body = text.trim_start_matches([' ', '\t']);
    let leading = text.len() - body.len();
    for at in &mut escapes {
        *at -= leading;
    }
    ParsedCell {
        escapes,
        text: Text::new(body.trim_end_matches([' ', '\t'])),
        offset: offset + leading,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table_rows() {
        let texts =
            |cells: Vec<ParsedCell>| cells.into_iter().map(|cell| cell.text).collect::<Vec<_>>();
        assert_eq!(
            parse_cells("| a | b \\| c |", false).map(texts),
            Some(vec![Text::from("a"), Text::from("b | c")])
        );
        assert_eq!(
            parse_cells("a|b", false).map(texts),
            Some(vec![Text::from("a"), Text::from("b")])
        );
        assert!(parse_cells("ab", false).is_none());
        assert_eq!(
            parse_dividers("|:-|-:|:-:|-|"),
            Some(vec![
                Align::Left,
                Align::Right,
                Align::Center,
                Align::Default
            ])
        );
        assert_eq!(parse_dividers("--"), None);
        assert_eq!(parse_dividers("-|x"), None);
    }

    #[test]
    fn small_scanners() {
        assert_eq!(strip_closing_hashes("a ##"), "a");
        assert_eq!(strip_closing_hashes("a#"), "a#");
        assert_eq!(strip_closing_hashes("##"), "");
        assert!(is_thematic_break(" - - -"));
        assert!(!is_thematic_break("-*-"));
        assert_eq!(html_block_start("<div>"), Some(6));
        assert_eq!(html_block_start("<a href=\"x\">"), Some(7));
        assert_eq!(html_block_start("<a href=\"x\"> b"), None);
        assert!(html_block_ends(2, "x -->"));
    }
}

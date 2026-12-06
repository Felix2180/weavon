use super::{Kind, ListData, ListKind, Node, NumStyle, Parser, Start};
use crate::scan::{is_space_or_tab, normalize_label};

impl Parser<'_> {
    pub(super) fn start_footnote(&mut self, _container: usize) -> Start {
        if self.indented || !self.depth_ok() {
            return Start::None;
        }
        let rest = self.rest().as_bytes();
        if rest.get(..2) != Some(b"[^") {
            return Start::None;
        }
        let Some(end) = crate::scan::scan_note_label(rest, 0) else {
            return Start::None;
        };
        if rest.get(end) != Some(&b':') {
            return Start::None;
        }
        let label = String::from_utf8_lossy(rest.get(2..end - 1).unwrap_or(&[])).into_owned();
        if label.trim().is_empty() {
            return Start::None;
        }
        self.close_unmatched_blocks();
        self.advance_next_nonspace();
        self.advance_offset(end + 1, false);
        self.add_child(Kind::FootnoteDef(normalize_label(&label)));
        Start::Container
    }

    pub(super) fn start_list_item(&mut self, container: usize) -> Start {
        let in_list = matches!(self.kind(container), Kind::List(_));
        if (self.indented && !in_list) || self.indent >= 4 || !self.depth_ok() {
            return Start::None;
        }
        let rest_bytes = self.rest().as_bytes();
        let rest = &rest_bytes[..rest_bytes.len().min(16)];
        let in_paragraph = matches!(self.kind(container), Kind::Paragraph);
        // A task list is not a parent list for the marker rules, as in the oracle.
        let parent = match self.kind(container) {
            Kind::List(data) if data.task.is_none() => Some(data.kind),
            _ => None,
        };
        let (kind, start, marker_len) = match rest.first() {
            Some(&c @ (b'*' | b'+' | b'-')) => (ListKind::Bullet(c), 1, 1),
            _ => match ordered_marker(rest, self.config.fancy_lists, parent) {
                Some((style, delim, number, len)) => {
                    if in_paragraph && (number != 1 || style != NumStyle::Decimal) {
                        return Start::None;
                    }
                    (ListKind::Ordered(style, delim), number, len)
                }
                None => return Start::None,
            },
        };
        match rest.get(marker_len) {
            None | Some(b' ' | b'\t') => {}
            _ => return Start::None,
        }
        if in_paragraph
            && self
                .rest()
                .as_bytes()
                .get(marker_len..)
                .is_none_or(|r| r.iter().all(|&b| is_space_or_tab(b)))
        {
            return Start::None;
        }
        let marker_offset = self.indent;
        self.advance_next_nonspace();
        self.advance_offset(marker_len, true);
        let spaces_start_col = self.column;
        let spaces_start_offset = self.offset;
        loop {
            self.advance_offset(1, true);
            if !(self.column - spaces_start_col < 5 && is_space_or_tab(self.byte(self.offset))) {
                break;
            }
        }
        let blank_item = self.offset >= self.line.len();
        let spaces_after = self.column - spaces_start_col;
        let padding = if !(1..5).contains(&spaces_after) || blank_item {
            self.column = spaces_start_col;
            self.offset = spaces_start_offset;
            if is_space_or_tab(self.byte(self.offset)) {
                self.advance_offset(1, true);
            }
            marker_len + 1
        } else {
            marker_len + spaces_after
        };
        let mut task = None;
        let mut task_text = None;
        if self.config.task_lists && !blank_item && matches!(kind, ListKind::Bullet(_)) {
            let tail = self.line.get(self.offset..).unwrap_or("").as_bytes();
            // The marker is `[x]`, `[X]` or `[` with only spaces and `]`; the scan stops at the first other byte.
            let close = if tail.first() == Some(&b'[') {
                let spaces = tail.iter().skip(1).take_while(|&&b| b == b' ').count();
                match tail.get(1 + spaces) {
                    Some(b']') => 1 + spaces,
                    Some(b'x' | b'X') if spaces == 0 && tail.get(2) == Some(&b']') => 2,
                    _ => 0,
                }
            } else {
                0
            };
            let inner = tail.get(1..close).unwrap_or(&[]);
            let checked = matches!(inner, [b'x' | b'X']);
            if tail.first() == Some(&b'[')
                && close > 1
                && (checked || inner.iter().all(|&b| b == b' '))
                && tail.get(close + 1).is_none_or(|&b| is_space_or_tab(b))
            {
                let rest =
                    String::from_utf8_lossy(tail.get(close + 1..).unwrap_or(&[])).into_owned();
                // An item with no text after its box cannot interrupt a paragraph; the
                // ordinary item rule then reads the box as text.
                if rest.bytes().all(is_space_or_tab) {
                    if !in_paragraph {
                        task = Some(checked);
                        self.offset = self.line.len();
                        self.skip_blank_line = true;
                    }
                } else {
                    task = Some(checked);
                    let text = rest.trim_start_matches([' ', '\t']);
                    let start = self.offset + close + 1;
                    task_text = Some((start, start + rest.len() - text.len(), text.to_owned()));
                }
            }
        }
        let data = ListData {
            kind,
            start,
            tight: true,
            marker_offset: u32::try_from(marker_offset).unwrap_or(u32::MAX),
            padding: u32::try_from(padding).unwrap_or(u32::MAX),
            task,
        };
        self.close_unmatched_blocks();
        let matches = match self.kind(self.tip) {
            Kind::List(existing) => {
                continues_list(existing.kind, data.kind, data.start)
                    && existing.task.is_some() == data.task.is_some()
            }
            _ => false,
        };
        if !matches {
            self.add_child(Kind::List(data));
        }
        self.add_child(Kind::Item(data));
        if let Some((start, text_start, text)) = task_text {
            let marker = self.next_nonspace;
            self.next_nonspace = start;
            let index = self.add_child(Kind::Paragraph);
            self.next_nonspace = marker;
            self.anchor_content(index, text_start);
            if let Some(node) = self.nodes.get_mut(index) {
                node.content = weavon_ast::Text::from(text);
                node.content.push('\n');
            }
            return Start::Consumed;
        }
        Start::Container
    }

    pub(super) fn start_definition(&mut self, container: usize) -> Start {
        if self.indented || !self.depth_ok() {
            return Start::None;
        }
        let marker = self.byte(self.next_nonspace);
        if marker != b':' && marker != b'~' {
            return Start::None;
        }
        let after = self.byte(self.next_nonspace + 1);
        if !(after == b' ' || after == b'\t' || self.next_nonspace + 1 >= self.line.len()) {
            return Start::None;
        }
        let term = match self.kind(container) {
            Kind::DefItem { .. } => None,
            Kind::Paragraph => Some((container, true)),
            _ => match self.last_block(container) {
                Some(last) if matches!(self.kind(last), Kind::Paragraph) => Some((last, false)),
                _ => return Start::None,
            },
        };
        let init_col = self.column;
        self.close_unmatched_blocks();
        if let Some((para, tight)) = term {
            self.make_def_item(para, tight);
        }
        self.advance_next_nonspace();
        self.advance_offset(1, true);
        let spaces_col = self.column;
        let spaces_offset = self.offset;
        let mut count = 0;
        while count < 4 && is_space_or_tab(self.byte(self.offset)) {
            self.advance_offset(1, true);
            count += 1;
        }
        if is_space_or_tab(self.byte(self.offset)) || self.offset >= self.line.len() {
            self.column = spaces_col;
            self.offset = spaces_offset;
            if is_space_or_tab(self.byte(self.offset)) {
                self.advance_offset(1, true);
            } else {
                self.column += 1;
            }
        }
        let indent = self.column - init_col;
        self.add_child(Kind::Definition { indent });
        Start::Container
    }

    /// Turns a paragraph into a definition list item and puts it into a definition list.
    fn make_def_item(&mut self, para: usize, tight: bool) {
        let parent = self.parent(para);
        let (position, prev_child) = self
            .nodes
            .get(parent)
            .map(|n| {
                let pos = n.children.iter().rposition(|&c| c == para);
                let prev = pos
                    .and_then(|p| p.checked_sub(1))
                    .and_then(|p| n.children.get(p).copied());
                (pos, prev)
            })
            .unwrap_or((None, None));
        let previous = prev_child.filter(|&p| matches!(self.kind(p), Kind::DefList));
        let list = match previous {
            Some(list) => {
                if let Some(node) = self.nodes.get_mut(parent)
                    && let Some(p) = position
                {
                    node.children.remove(p);
                }
                list
            }
            None => {
                let list = self.nodes.len();
                let depth = self.nodes.get(para).map_or(1, |n| n.depth);
                self.nodes
                    .push(Node::new(Kind::DefList, parent, self.line_number, depth));
                if let Some(node) = self.nodes.get_mut(parent)
                    && let Some(p) = position
                    && let Some(slot) = node.children.get_mut(p)
                {
                    *slot = list;
                }
                list
            }
        };
        let term_source = self
            .config
            .positions
            .then(|| self.nodes[para].source.clone())
            .flatten();
        if let Some(node) = self.nodes.get_mut(list) {
            if node.children.is_empty()
                && let Some(source) = term_source
            {
                node.source = Some(source);
            }
            node.open = true;
            node.children.push(para);
        }
        if let Some(node) = self.nodes.get_mut(para) {
            node.kind = Kind::DefItem { tight };
            node.parent = list;
            node.open = true;
            node.depth += 1;
        }
        self.tip = para;
    }

    /// The blank line rule of the finalizers of `listItemSpec` in `Commonmark/Blocks.hs`
    /// and `taskListItemBlockSpec` in `Commonmark/Extensions/TaskList.hs`. An ordinary item
    /// counts the blank lines of its ordinary child lists only; a task item counts those of
    /// each child list.
    pub(super) fn finalize_item_blanks(&mut self, item: usize) {
        let Some(node) = self.nodes.get(item) else {
            return;
        };
        let task_item = matches!(node.kind, Kind::Item(ListData { task: Some(_), .. }));
        let mut has_child_blanks = false;
        for &child in &node.children {
            if let Some(list) = self.nodes.get(child)
                && let Kind::List(data) = list.kind
                && (task_item || data.task.is_none())
                && !list.blanks_slice().is_empty()
            {
                has_child_blanks = true;
                break;
            }
        }
        if node.blanks_slice().is_empty() && !has_child_blanks {
            if let Some(node) = self.nodes.get_mut(item) {
                node.blank_end = false;
                node.blank_inside = false;
            }
            return;
        }
        let mut all = node.blanks_slice().to_vec();
        if has_child_blanks {
            for &child in &node.children {
                if let Some(list) = self.nodes.get(child)
                    && let Kind::List(data) = list.kind
                    && (task_item || data.task.is_none())
                {
                    all.extend_from_slice(list.blanks_slice());
                }
            }
        }
        all.sort_unstable_by(|a, b| b.cmp(a));
        let at_end = all
            .first()
            .is_some_and(|&last| last + 1 >= self.current_line());
        // `removeConsecutive` joins only the run of lines at the end of the item.
        let mut groups = all.len();
        for pair in all.windows(2) {
            match pair {
                [later, earlier] if *later == *earlier + 1 => groups -= 1,
                _ => break,
            }
        }
        if let Some(node) = self.nodes.get_mut(item) {
            node.blank_end = at_end;
            node.blank_inside = groups > 1 || (groups == 1 && !at_end);
        }
    }

    /// The finalizer of `listSpec` in `Commonmark/Blocks.hs`. Returns true for a tight list.
    pub(super) fn finalize_list_blanks(&mut self, list: usize) -> bool {
        let Some(node) = self.nodes.get(list) else {
            return true;
        };
        let mut last_end = false;
        let mut loose = false;
        let mut prev_end = false;
        for &item in &node.children {
            if let Some(n) = self.nodes.get(item) {
                if prev_end || n.blank_inside {
                    loose = true;
                }
                prev_end = n.blank_end;
                last_end = n.blank_end;
            }
        }
        let line = self.current_line().saturating_sub(1);
        if last_end
            && let Some(node) = self.nodes.get_mut(list)
            && node.blanks_slice().last() != Some(&line)
        {
            node.push_blank(line);
        }
        !loose
    }
}

/// Parses an ordered list marker. Returns the style, the delimiter, the start number and the length.
fn ordered_marker(
    rest: &[u8],
    fancy: bool,
    parent: Option<ListKind>,
) -> Option<(NumStyle, u8, i64, usize)> {
    if !fancy {
        let digits = rest.iter().take_while(|b| b.is_ascii_digit()).count();
        if digits == 0 || digits > 9 {
            return None;
        }
        let delim = match rest.get(digits) {
            Some(&d @ (b'.' | b')')) => d,
            _ => return None,
        };
        let number = parse_number(rest.get(..digits)?)?;
        return Some((NumStyle::Decimal, delim, number, digits + 1));
    }
    if let Some(ListKind::Ordered(style, delim)) = parent
        && let Some(found) = fancy_marker(rest, Some((style, delim)), true)
    {
        return Some(found);
    }
    fancy_marker(rest, None, parent.is_none())
}

fn parse_number(digits: &[u8]) -> Option<i64> {
    std::str::from_utf8(digits).ok()?.parse().ok()
}

fn fancy_marker(
    rest: &[u8],
    series: Option<(NumStyle, u8)>,
    roman_one: bool,
) -> Option<(NumStyle, u8, i64, usize)> {
    let paren = rest.first() == Some(&b'(');
    if series.is_some_and(|(_, d)| (d == b'(') != paren) {
        return None;
    }
    let start = usize::from(paren);
    let tail = rest.get(start..)?;
    let (word, end) = if let Some(first) = tail.first()
        && *first < 0x80
    {
        let mut w = 0;
        while w < tail.len() && tail[w].is_ascii_alphanumeric() {
            w += 1;
        }
        if tail.get(w).is_some_and(|&b| b >= 0x80) {
            let text = utf8_prefix(tail);
            let word_len: usize = text
                .chars()
                .take_while(|&c| crate::inlines::is_word_char(c))
                .map(char::len_utf8)
                .sum();
            (text.get(..word_len)?, start + word_len)
        } else {
            // Fast delimiter reject before parsing numbers/Roman numerals.
            let delim_ok = matches!(
                (paren, tail.get(w)),
                (true, Some(b')')) | (false, Some(b'.' | b')'))
            );
            if !delim_ok || w == 0 {
                return None;
            }
            (std::str::from_utf8(&tail[..w]).ok()?, start + w)
        }
    } else {
        let text = utf8_prefix(tail);
        let word_len: usize = text
            .chars()
            .take_while(|&c| crate::inlines::is_word_char(c))
            .map(char::len_utf8)
            .sum();
        let end = start + word_len;
        let delim_ok = matches!(
            (paren, rest.get(end)),
            (true, Some(b')')) | (false, Some(b'.' | b')'))
        );
        if !delim_ok || word_len == 0 {
            return None;
        }
        (text.get(..word_len)?, end)
    };
    let delim = match (paren, rest.get(end)) {
        (true, Some(b')')) => b'(',
        (false, Some(&d @ (b'.' | b')'))) => d,
        _ => return None,
    };
    if series.is_some_and(|(_, d)| d != delim) {
        return None;
    }
    let (style, number) = match series {
        Some((style, _)) => (style, number_in_style(word, style)?),
        None => {
            let candidates: &[NumStyle] = &[
                NumStyle::Decimal,
                NumStyle::LowerAlpha,
                NumStyle::UpperAlpha,
                NumStyle::LowerRoman,
                NumStyle::UpperRoman,
            ];
            if roman_one && word == "i" {
                (NumStyle::LowerRoman, 1)
            } else if roman_one && word == "I" {
                (NumStyle::UpperRoman, 1)
            } else {
                candidates
                    .iter()
                    .find_map(|&style| number_in_style(word, style).map(|n| (style, n)))?
            }
        }
    };
    if delim == b'.' && matches!(style, NumStyle::UpperAlpha | NumStyle::UpperRoman) {
        let after = rest.get(end + 1..).unwrap_or(&[]);
        let spaces = after.iter().take_while(|&&b| b == b' ').count();
        if !(after.is_empty() || spaces > 1 || after.first() == Some(&b'\t')) {
            return None;
        }
    }
    Some((style, delim, number, end + 1))
}

fn number_in_style(word: &str, style: NumStyle) -> Option<i64> {
    match style {
        NumStyle::Decimal => {
            (!word.is_empty() && word.len() < 10 && word.bytes().all(|b| b.is_ascii_digit()))
                .then(|| parse_number(word.as_bytes()))
                .flatten()
        }
        NumStyle::LowerAlpha => letter_number(word, crate::marks::is_lower, 'a'),
        NumStyle::UpperAlpha => letter_number(word, crate::marks::is_upper, 'A'),
        NumStyle::LowerRoman => roman(word.as_bytes(), false),
        NumStyle::UpperRoman => roman(word.as_bytes(), true),
    }
}

/// The number of a marker of one letter of the class, `1 + ord c - ord first`, as
/// `pLowerAlpha` and `pUpperAlpha` of `Commonmark/Extensions/FancyList.hs` give it.
fn letter_number(word: &str, class: fn(char) -> bool, first: char) -> Option<i64> {
    let mut chars = word.chars();
    let letter = chars.next().filter(|&c| class(c))?;
    chars
        .next()
        .is_none()
        .then(|| 1 + i64::from(u32::from(letter)) - i64::from(u32::from(first)))
}

/// The longest prefix of the bytes that is UTF-8 text.
fn utf8_prefix(bytes: &[u8]) -> &str {
    match std::str::from_utf8(bytes) {
        Ok(text) => text,
        Err(error) => bytes
            .get(..error.valid_up_to())
            .and_then(|valid| std::str::from_utf8(valid).ok())
            .unwrap_or(""),
    }
}

/// Reads a Roman numeral in the way of the `commonmark-extensions` parser.
fn roman(word: &[u8], upper: bool) -> Option<i64> {
    if word.is_empty() || word.len() >= 10 {
        return None;
    }
    let lower: Vec<u8> = word.to_ascii_lowercase();
    if word.iter().any(|b| b.is_ascii_uppercase() != upper) {
        return None;
    }
    let s = lower.as_slice();
    let mut p = 0;
    let mut total = 0;
    let count = |p: &mut usize, c: u8| {
        let mut n = 0;
        while s.get(*p) == Some(&c) {
            *p += 1;
            n += 1;
        }
        n
    };
    let pair = |p: &mut usize, a: u8, b: u8| {
        if s.get(*p) == Some(&a) && s.get(*p + 1) == Some(&b) {
            *p += 2;
            true
        } else {
            false
        }
    };
    let one = |p: &mut usize, a: u8| {
        if s.get(*p) == Some(&a) {
            *p += 1;
            true
        } else {
            false
        }
    };
    total += 1000 * count(&mut p, b'm');
    if pair(&mut p, b'c', b'm') {
        total += 900;
    }
    if one(&mut p, b'd') {
        total += 500;
    }
    if pair(&mut p, b'c', b'd') {
        total += 400;
    }
    total += 100 * count(&mut p, b'c');
    if pair(&mut p, b'x', b'c') {
        total += 90;
    }
    if one(&mut p, b'l') {
        total += 50;
    }
    if pair(&mut p, b'x', b'l') {
        total += 40;
    }
    total += 10 * count(&mut p, b'x');
    if pair(&mut p, b'i', b'x') {
        total += 9;
    }
    if one(&mut p, b'v') {
        total += 5;
    }
    if pair(&mut p, b'i', b'v') {
        total += 4;
    }
    total += count(&mut p, b'i');
    (p == s.len() && total > 0).then_some(total)
}

/// Returns `true` when an item continues an open list, with the rule of the
/// `commonmark` library: the same delimiter, and the same number style, or a
/// letter style and a Roman style of the same case when the number of the new
/// item is the value of one Roman letter (1, 5, 10, 50, 100, 500, 1000).
fn continues_list(open: ListKind, new: ListKind, start: i64) -> bool {
    match (open, new) {
        (ListKind::Ordered(a, d1), ListKind::Ordered(b, d2)) => {
            use NumStyle::*;
            let mixed = matches!(
                (a, b),
                (LowerAlpha, LowerRoman)
                    | (LowerRoman, LowerAlpha)
                    | (UpperAlpha, UpperRoman)
                    | (UpperRoman, UpperAlpha)
            );
            d1 == d2 && (a == b || (mixed && matches!(start, 1 | 5 | 10 | 50 | 100 | 500 | 1000)))
        }
        _ => open == new,
    }
}

/// Returns the title of an alert type, for example `Note` for `NOTE`.
pub(crate) fn alert_title(name: &str) -> Option<&'static str> {
    match name.to_uppercase().as_str() {
        "NOTE" => Some("Note"),
        "TIP" => Some("Tip"),
        "IMPORTANT" => Some("Important"),
        "WARNING" => Some("Warning"),
        "CAUTION" => Some("Caution"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn list_markers() {
        assert_eq!(roman(b"xiv", false), Some(14));
        assert_eq!(roman(b"MCMXC", true), Some(1990));
        assert_eq!(roman(b"iiv", false), None);
        assert_eq!(
            ordered_marker(b"(c) x", true, None),
            Some((NumStyle::LowerAlpha, b'(', 3, 3))
        );
        assert_eq!(
            ordered_marker(b"i. x", true, None),
            Some((NumStyle::LowerRoman, b'.', 1, 2))
        );
        assert_eq!(ordered_marker(b"B. x", true, None), None);
        assert_eq!(
            ordered_marker(b"B.  x", true, None),
            Some((NumStyle::UpperAlpha, b'.', 2, 2))
        );
        assert_eq!(ordered_marker(b"a. x", false, None), None);
        assert_eq!(
            ordered_marker(b"12) x", false, None),
            Some((NumStyle::Decimal, b')', 12, 3))
        );
    }
}

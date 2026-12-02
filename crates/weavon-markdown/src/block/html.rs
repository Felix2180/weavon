use super::*;

/// Block-level HTML tag names. A black-box test of each HTML element name
/// with the oracle (`<name>x</name>` gives a raw block) gave this list.
pub(super) const BLOCK_TAGS: &[&str] = &[
    "address",
    "applet",
    "area",
    "article",
    "aside",
    "audio",
    "blockquote",
    "body",
    "button",
    "canvas",
    "caption",
    "center",
    "col",
    "colgroup",
    "dd",
    "del",
    "details",
    "dir",
    "div",
    "dl",
    "dt",
    "embed",
    "fieldset",
    "figcaption",
    "figure",
    "footer",
    "form",
    "frameset",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "head",
    "header",
    "hgroup",
    "hr",
    "html",
    "iframe",
    "ins",
    "isindex",
    "li",
    "main",
    "map",
    "menu",
    "meta",
    "nav",
    "noframes",
    "noscript",
    "object",
    "ol",
    "output",
    "p",
    "pre",
    "progress",
    "script",
    "section",
    "source",
    "style",
    "summary",
    "svg",
    "table",
    "tbody",
    "td",
    "textarea",
    "tfoot",
    "th",
    "thead",
    "title",
    "tr",
    "track",
    "ul",
    "video",
];

/// The LaTeX environments that a paragraph reads as raw TeX inlines, not as
/// a raw block.
pub(super) const MATH_ENVIRONMENTS: &[&str] = &[
    "align",
    "alignat",
    "displaymath",
    "eqnarray",
    "equation",
    "flalign",
    "gather",
    "math",
    "multline",
];

/// Block tags that do not end a paragraph after text on the same line.
pub(super) const MID_LINE_INLINE_TAGS: &[&str] = &[
    "embed", "iframe", "map", "noscript", "object", "source", "style", "track", "video",
];

/// The block tags of elements that have no content and no closing tag.
pub(super) const VOID_TAGS: &[&str] = &["area", "col", "embed", "hr", "meta", "source", "track"];

/// Block tags that start a raw block but do not end a paragraph.
pub(super) const NON_INTERRUPTING_TAGS: &[&str] =
    &["applet", "area", "audio", "button", "del", "ins", "svg"];

/// Returns the name and the closing flag of an HTML tag at the start of `s`.
pub(super) fn html_tag_name(s: &str) -> Option<(Text, bool)> {
    let t = s.strip_prefix('<')?;
    let (closing, t) = match t.strip_prefix('/') {
        Some(rest) => (true, rest),
        None => (false, t),
    };
    let name: Text = t
        .chars()
        .take_while(|c| c.is_alphanumeric() || *c == '-' || *c == ':' || *c == '_')
        .collect();
    if name.is_empty() || !name.starts_with(char::is_alphabetic) || name.ends_with(':') {
        return None;
    }
    let after = t.get(name.len()..)?.chars().next();
    match after {
        None | Some(' ' | '>' | '/' | '\n') => Some((name.to_ascii_lowercase(), closing)),
        _ => None,
    }
}

/// Tells whether `s` starts a comment (`<!--` not followed by `>` or `->`)
/// or a processing instruction (`<?` and an ASCII letter).
pub(crate) fn starts_comment_or_pi(s: &str) -> bool {
    match s.strip_prefix("<!--") {
        Some(rest) => !rest.starts_with('>') && !rest.starts_with("->"),
        None => s
            .strip_prefix("<?")
            .is_some_and(|rest| rest.starts_with(|c: char| c.is_ascii_alphabetic())),
    }
}

/// Returns the byte length of a comment, which ends at `-->`, or of a
/// processing instruction, which ends at the first `>`.
pub(super) fn html_comment_or_pi_len(s: &str) -> Option<usize> {
    if !starts_comment_or_pi(s) {
        return None;
    }
    if s.starts_with("<!--") {
        s.get(4..)?.find("-->").map(|i| i + 7)
    } else {
        s.find('>').map(|i| i + 1)
    }
}

/// Returns 0 when `text` has a comment with no end outside code spans, and
/// 1 for a processing instruction with no end.
fn open_comment_or_pi(text: &str) -> Option<usize> {
    let bytes = text.as_bytes();
    let mut no_closer: HashSet<usize> = HashSet::new();
    let mut i = 0;
    while let Some(&b) = bytes.get(i) {
        crate::step(1);
        match b {
            b'\\' => i += 2,
            b'`' => {
                let n = bytes.get(i..)?.iter().take_while(|c| **c == b'`').count();
                i += n;
                if no_closer.contains(&n) {
                    continue;
                }
                match backtick_run(bytes, i, n) {
                    Some(end) => i = end,
                    None => {
                        no_closer.insert(n);
                    }
                }
            }
            b'<' => {
                let rest = text.get(i..)?;
                if !starts_comment_or_pi(rest) {
                    i += 1;
                    continue;
                }
                match html_comment_or_pi_len(rest) {
                    Some(len) => i += len,
                    None => return Some(usize::from(rest.starts_with("<?"))),
                }
            }
            _ => i += 1,
        }
    }
    None
}

/// Returns the end of the next run of exactly `n` backticks at or after `from`.
fn backtick_run(bytes: &[u8], from: usize, n: usize) -> Option<usize> {
    let mut i = from;
    while let Some(&b) = bytes.get(i) {
        if b != b'`' {
            i += 1;
            continue;
        }
        let m = bytes.get(i..)?.iter().take_while(|c| **c == b'`').count();
        crate::step(1);
        i += m;
        if m == n {
            return Some(i);
        }
    }
    None
}

/// Tells whether `s` starts with a complete tag that ends a paragraph.
pub(super) fn is_block_tag(s: &str) -> bool {
    html_tag_name(s).is_some_and(|(name, _)| {
        BLOCK_TAGS.contains(&name.as_str()) && !NON_INTERRUPTING_TAGS.contains(&name.as_str())
    }) && html_tag_len(s).is_some()
}

/// Tells whether `s` starts with a block tag that ends a paragraph after
/// text on the same line.
fn is_mid_line_block_tag(s: &str) -> bool {
    is_block_tag(s)
        && html_tag_name(s).is_some_and(|(name, closing)| {
            !MID_LINE_INLINE_TAGS.contains(&name.as_str()) && !(closing && name == "script")
        })
}

/// Maps the position of each `[` in `bytes` that has a matching `]` to the
/// position of that `]`. A `[` or `]` after a backslash does not count.
fn matching_brackets(bytes: &[u8]) -> HashMap<usize, usize> {
    let mut open = Vec::new();
    let mut pairs = HashMap::new();
    let mut i = 0;
    while let Some(&b) = bytes.get(i) {
        match b {
            b'\\' => i += 1,
            b'[' => open.push(i),
            b']' => {
                if let Some(start) = open.pop() {
                    pairs.insert(start, i);
                }
            }
            _ => {}
        }
        i += 1;
    }
    pairs
}

/// Returns the byte length of a complete HTML tag at the start of `s`.
pub(crate) fn html_tag_len(s: &str) -> Option<usize> {
    if let Some(len) = html_comment_or_pi_len(s) {
        return Some(len);
    }
    html_tag_name(s)?;
    let mut rest = s.trim_start_matches('<').trim_start_matches('/');
    rest = rest.trim_start_matches(|c: char| c.is_alphanumeric() || matches!(c, '-' | ':' | '_'));
    loop {
        rest = rest.trim_start_matches(char::is_whitespace);
        if rest.starts_with("/>") || rest.starts_with('>') {
            return Some(s.len() - rest.len() + if rest.starts_with('/') { 2 } else { 1 });
        }
        if !rest.starts_with(|c: char| c.is_alphabetic() || c == '_') {
            return None;
        }
        rest = rest.trim_start_matches(|c: char| {
            c.is_alphanumeric() || matches!(c, '-' | ':' | '_' | '.')
        });
        let after = rest.trim_start_matches(char::is_whitespace);
        if let Some(value) = after.strip_prefix('=') {
            rest = value.trim_start_matches(char::is_whitespace);
            if let Some(quote @ ('"' | '\'')) = rest.chars().next() {
                rest = rest.get(1..)?;
                rest = rest.get(rest.find(quote)? + 1..)?;
            } else {
                let tail = rest
                    .trim_start_matches(|c: char| !c.is_whitespace() && !matches!(c, '<' | '>'));
                if tail.len() == rest.len() {
                    return None;
                }
                rest = tail;
            }
        }
    }
}

/// Returns the length of the tag at the start of `s`, as `html_tag_len`
/// does. The error tells whether a quoted value has no end: that value then
/// holds the rest of the text.
pub(super) fn tag_extent(s: &str) -> std::result::Result<usize, bool> {
    let mut quote: Option<char> = None;
    for (i, c) in s.char_indices().skip(1) {
        crate::step(1);
        match quote {
            Some(q) if c == q => quote = None,
            Some(_) => {}
            None if c == '"' || c == '\'' => quote = Some(c),
            None if c == '>' => return Ok(i + 1),
            None if c == '<' => return Err(false),
            None => {}
        }
    }
    Err(quote.is_some())
}

/// An opening tag of an HTML element: the `Ln::src_id` of its line, the
/// position of the tag in that text, and the tag name.
pub(super) type HtmlOpener = (usize, usize, Text);

/// The closing tag of an HTML element: the line distance from the opening
/// tag, the `Ln::src_id` of its line, and its position in that text.
pub(super) type HtmlCloser = (usize, usize, usize);

/// The closing tag search of an HTML element whose content is Markdown.
/// Pandoc finds the closer with the parser of the content, so a tag in a
/// token that holds literal text does not count: a fenced code block, a
/// code span, a math span, an escape, a comment, a quoted attribute, or
/// an indented code block.
#[derive(Clone, Copy)]
pub(super) struct CloserScan<'a> {
    pub(super) name: &'a str,
    pub(super) rules: TokenRules,
    /// The index of the first content line when the tag line has no
    /// content after the tag: an indented line there starts a code block.
    pub(super) first_line: Option<usize>,
    /// The spaces that each content line loses before its blocks start.
    content_indent: usize,
    /// The element is a native div: its content starts with no spaces lost.
    native_div: bool,
    /// Without `markdown_in_html_blocks`, a tag of a native div counts only
    /// at the start of a line: a closing tag there ends a paragraph, and an
    /// opening tag starts a nested div only where a block can start.
    line_start_tags: bool,
    /// Without `raw_html`, a tag of a native div counts only at the first
    /// column of a line: elsewhere it is text.
    column_one_tags: bool,
}

impl<'a> CloserScan<'a> {
    pub(crate) fn new(
        parser: &Parser,
        name: &'a str,
        first_line: Option<usize>,
        content_indent: usize,
    ) -> Self {
        CloserScan {
            name,
            rules: parser.token_rules(true),
            first_line,
            content_indent,
            native_div: name == "div" && parser.ext(Extension::NativeDivs),
            line_start_tags: name == "div"
                && parser.ext(Extension::NativeDivs)
                && !parser.ext(Extension::MarkdownInHtmlBlocks),
            column_one_tags: name == "div"
                && parser.ext(Extension::NativeDivs)
                && !parser.ext(Extension::RawHtml),
        }
    }

    /// Returns the closer of the element that opens in `lines[0]`, as the
    /// line index and the byte position in its text. `found` gets the
    /// position of each opening tag and its closer, or `None` when it has
    /// no closer, unless an indented line follows a nested tag. `tokens` is
    /// the token index of `lines`.
    pub(super) fn run(
        self,
        lines: &[Ln],
        tokens: &mut Tokens,
        mut found: impl FnMut((usize, usize), Option<(usize, usize)>),
    ) -> Option<(usize, usize)> {
        let mut stack: Vec<(usize, usize)> = Vec::new();
        let mut fence: Option<(char, usize)> = None;
        let fences_rc = Rc::clone(tokens.ensure_fences());
        let index_rc = Rc::clone(tokens.ensure_index());
        let mut no_fence_closer = fences_rc.borrow_mut();
        let mut index = index_rc.borrow_mut();
        let off = tokens.offset;
        let view = View { lines, at: off };
        let local = |(line, byte): (usize, usize)| (line - off, byte);
        let mut literal_until = None;
        let mut code_may_start = false;
        // The last line with four spaces or more. The indentation inside a
        // container differs, so an element that opens before such a line
        // has an answer only for this scan.
        let mut last_indented = 0;
        // A block can start at the line: the line before it is blank or
        // holds only a tag of the element.
        let mut block_start = true;
        for (j, line) in lines.iter().enumerate() {
            let t = line.t();
            // The loop over the bytes below counts its own steps.
            crate::step(1);
            let mut i = 0;
            let starts_block = std::mem::replace(&mut block_start, line.is_blank());
            if j > 0 && line.indent() >= 4 {
                last_indented = j;
            }
            let code_line = (code_may_start || self.first_line == Some(j))
                && !line.is_blank()
                && line.indent() >= 4 + self.content_indent;
            code_may_start = j > 0 && (line.is_blank() || code_line);
            let mut bare_open = false;
            if code_line && fence.is_none() && literal_until.is_none() {
                continue;
            }
            if let Some((end_line, end_byte)) = literal_until {
                if j < end_line {
                    continue;
                }
                literal_until = None;
                i = end_byte;
            } else if let Some((c, n)) = fence {
                if closes_fence(t, c, n) {
                    fence = None;
                    block_start = true;
                }
                continue;
            } else if j > 0
                && let Some((c, n, _, _)) = fence_open(container_content(t))
            {
                let end = off + lines.len();
                let closer_below = |count: bool| {
                    lines.get(j + 1..).is_some_and(|rest| {
                        rest.iter().any(|l| {
                            if count {
                                crate::step(1);
                            }
                            closes_fence(l.t(), c, n)
                        })
                    })
                };
                let known = no_fence_closer.covers(FenceSearch::Closer, c, off + j, n, end);
                #[cfg(test)]
                if known {
                    crate::check_cache(&false, || closer_below(false));
                }
                if !known {
                    if closer_below(true) {
                        fence = Some((c, n));
                        continue;
                    }
                    no_fence_closer.record(FenceSearch::Closer, c, off + j, n, end);
                }
            }
            let bytes = t.as_bytes();
            // Only tags of the element precede position `i` on the line.
            let mut lead = i == 0;
            while let Some(&b) = bytes.get(i) {
                crate::step(1);
                let at_lead = std::mem::replace(&mut lead, stack.is_empty() && b == b' ');
                if let Some(end) = index.end(view, (off + j, i), self.rules).map(local) {
                    if end.0 > j {
                        literal_until = Some(end);
                        break;
                    }
                    i = end.1;
                    continue;
                }
                match b {
                    b'\\' => i += 2,
                    b'<' => {
                        let rest = t.get(i..).unwrap_or("");
                        let tag = self.tag_at(rest).filter(|tag| {
                            (!self.column_one_tags || i == 0)
                                && (!self.line_start_tags
                                    || at_lead
                                        && (matches!(tag, Tag::Close)
                                            || j == 0
                                            || starts_block
                                            || i > 0))
                        });
                        lead = tag.is_some();
                        match tag {
                            Some(Tag::Close) => {
                                if let Some(open) = stack.pop() {
                                    if open.0 == 0 || last_indented <= open.0 {
                                        found(open, Some((j, i)));
                                    }
                                    if stack.is_empty() {
                                        return Some((j, i));
                                    }
                                }
                                i += self.name.len() + 2;
                                block_start = t.get(i..).is_some_and(|r| {
                                    r.trim_start_matches(|c| c != '>')
                                        .get(1..)
                                        .is_some_and(blank)
                                });
                            }
                            Some(Tag::Open) => {
                                let end = index.tag_end(view, (off + j, i)).map(local);
                                bare_open = self.native_div
                                    && end.is_some_and(|(line, byte)| {
                                        line == j && t.get(byte..).is_some_and(blank)
                                    });
                                stack.push((j, i));
                                if let Some(end) = end {
                                    if end.0 > j {
                                        literal_until = Some(end);
                                        break;
                                    }
                                    i = end.1;
                                    block_start = t.get(i..).is_some_and(blank);
                                } else {
                                    i += self.name.len() + 1;
                                }
                            }
                            None => {
                                if let Some(end) = index.tag_end(view, (off + j, i)).map(local) {
                                    if end.0 > j {
                                        literal_until = Some(end);
                                        break;
                                    }
                                    i = end.1;
                                } else {
                                    i += 1;
                                }
                            }
                        }
                    }
                    _ => i += 1,
                }
            }
            if stack.is_empty() {
                return None;
            }
            code_may_start |= bare_open;
        }
        for open in stack {
            if open.0 == 0 || last_indented <= open.0 {
                found(open, None);
            }
        }
        None
    }

    /// Tells whether `s` starts with an opening or a closing tag of the
    /// element.
    fn tag_at(self, s: &str) -> Option<Tag> {
        let (closing, rest) = match s.strip_prefix("</") {
            Some(rest) => (true, rest),
            None => (false, s.strip_prefix('<')?),
        };
        let name = rest.get(..self.name.len())?;
        if !name.eq_ignore_ascii_case(self.name) {
            return None;
        }
        let next = rest.get(self.name.len()..).and_then(|r| r.chars().next());
        if closing {
            // The name of a closing tag ends at its end, as in `</div >`.
            return matches!(next, None | Some(' ' | '>' | '\t' | '\n')).then_some(Tag::Close);
        }
        matches!(next, None | Some(' ' | '>' | '/' | '\t')).then_some(Tag::Open)
    }
}

/// A tag of the element that a `CloserScan` searches.
#[derive(Clone, Copy)]
enum Tag {
    Open,
    Close,
}

impl Parser {
    /// Returns the index of the line that ends a comment or a processing
    /// instruction that the paragraph lines `range` leave open. `at` is the
    /// index of `lines` in the slice of `fences`.
    pub(super) fn open_raw_end(
        &self,
        lines: &[Ln],
        range: Range<usize>,
        at: usize,
        fences: &mut FenceMemo,
    ) -> Option<usize> {
        if !self.ext(Extension::RawHtml) {
            return None;
        }
        let end = range.end;
        let slice = lines.get(range)?;
        if !slice
            .iter()
            .any(|l| l.t().contains("<!--") || l.t().contains("<?"))
        {
            return None;
        }
        let text: Vec<&str> = slice.iter().map(|l| l.t()).collect();
        let kind = open_comment_or_pi(&text.join("\n"))?;
        let slot = fences.raw_ends.get_mut(kind)?;
        let from = at + end + 1;
        if let Some((start, found)) = *slot
            && from >= start
            && found.is_none_or(|m| m >= from)
        {
            return found.map(|m| m - at);
        }
        let closer = if kind == 0 { "-->" } else { ">" };
        let found = lines
            .get(end + 1..)?
            .iter()
            .position(|l| {
                crate::step(1);
                l.t().contains(closer)
            })
            .map(|k| at + end + 1 + k);
        *slot = Some((from, found));
        found.map(|m| m - at)
    }

    /// Tells whether `s` starts with a block tag that ends the inline text
    /// of a bracket: the inline parse of Pandoc stops at it.
    pub(crate) fn ends_inline_text(&self, s: &str) -> bool {
        self.ext(Extension::RawHtml)
            && (self.ext(Extension::MarkdownInHtmlBlocks) || self.ext(Extension::MarkdownAttribute))
            && is_mid_line_block_tag(s)
    }

    /// Returns the byte offset in the paragraph text `text` of the first
    /// block tag after the start that is not in a code span. The inline
    /// parse of Pandoc stops there, so the paragraph ends before the tag.
    pub(super) fn inline_block_tag(&self, text: &str) -> Option<usize> {
        let html = self.ext(Extension::RawHtml)
            && (self.ext(Extension::MarkdownInHtmlBlocks)
                || self.ext(Extension::MarkdownAttribute));
        let tex = self.ext(Extension::RawTex) && text.contains('\\');
        if self.split_budget == 0 || !(html || tex) {
            return None;
        }
        // The answer is a `<` of a block tag or a `\\` of a TeX block after
        // the start, so a text with neither needs no scan.
        let tag_after_start = || {
            text.match_indices('<')
                .any(|(i, _)| i > 0 && is_mid_line_block_tag(&text[i..]))
        };
        if !tex && !(html && tag_after_start()) {
            return None;
        }
        // The last position of each environment end of the text.
        let mut environment_ends = None;
        let bytes = text.as_bytes();
        let brackets = matching_brackets(bytes);
        let lines: Vec<Ln> = text.split('\n').map(|t| Ln::new(t, 0)).collect();
        let mut offsets = Vec::with_capacity(lines.len());
        let mut offset = 0;
        for line in &lines {
            offsets.push(offset);
            offset += line.t().len() + 1;
        }
        let view = View {
            lines: &lines,
            at: 0,
        };
        let mut tokens = TokenIndex::default();
        let mut i = 0;
        let mut j = 0;
        while let Some(&b) = bytes.get(i) {
            crate::step(1);
            while offsets.get(j + 1).is_some_and(|start| *start <= i) {
                j += 1;
            }
            let here = (j, i - offsets[j]);
            let absolute = |(line, byte): (usize, usize)| offsets[line] + byte;
            if let Some(end) = tokens.end(view, here, self.token_rules(true)) {
                i = absolute(end);
                continue;
            }
            match b {
                b'\\' => {
                    if tex && i > 0 && tex_block_at(text, i, &mut environment_ends) {
                        return Some(i);
                    }
                    i += 2;
                }
                // A bracket that a link destination follows is read at
                // its closing bracket.
                b'[' => i = brackets.get(&i).copied().unwrap_or(i + 1),
                b'<' => {
                    let rest = text.get(i..)?;
                    if html && i > 0 && is_mid_line_block_tag(rest) {
                        return Some(i);
                    }
                    i = tokens.tag_end(view, here).map_or(i + 1, absolute);
                }
                _ => i += 1,
            }
        }
        None
    }

    /// Finds the closing tag of the element `name` that opens at the start of
    /// `lines[0]`: the line index and the byte position in its text. One
    /// pass finds the closer of each element in it that opens at the start
    /// of a line, so a nested element does not search again.
    pub(super) fn html_closer(
        &mut self,
        scan: CloserScan<'_>,
        lines: &[Ln],
    ) -> Option<(usize, usize)> {
        let first = lines.first()?;
        let name = scan.name;
        let key = |line: &Ln| (line.src_id(), line.text_start(), Text::new(name));
        let cached = self
            .html_close
            .get(&key(first))
            .and_then(|(found, rest)| match found {
                // No closer up to the end of the slice that the scan read.
                None => (lines.len() <= *rest).then_some(None),
                // The position is in the shared text of the closing line: a line
                // can lose leading spaces after the pass that found its tag.
                Some((distance, src, position)) => {
                    let line = lines.get(*distance).filter(|l| l.src_id() == *src)?;
                    Some(Some((*distance, position.checked_sub(line.off.get())?)))
                }
            });
        let found = match cached {
            Some(found) => found,
            None => {
                let mut results = Vec::new();
                let mut tokens = self.tokens_for(lines);
                let found = scan.run(lines, &mut tokens, |open, close| {
                    results.push((open, close))
                });
                for ((open, open_pos), close) in results {
                    let Some(opener) = lines.get(open) else {
                        continue;
                    };
                    let value = close.and_then(|(j, pos)| {
                        let line = lines.get(j)?;
                        Some((j - open, line.src_id(), line.off.get() + pos))
                    });
                    self.kept_sources.push(Rc::clone(&opener.src));
                    if let Some((j, _)) = close
                        && let Some(line) = lines.get(j)
                    {
                        self.kept_sources.push(Rc::clone(&line.src));
                    }
                    let k = (
                        opener.src_id(),
                        opener.off.get() + open_pos,
                        Text::new(name),
                    );
                    self.html_close.insert(k, (value, lines.len() - open));
                }
                found
            }
        };
        #[cfg(test)]
        crate::check_cache(&found, || {
            scan.run(lines, &mut Tokens::default(), |_, _| {})
        });
        found
    }

    /// Finds the end of a comment (`-->`) or a processing instruction (`>`)
    /// that starts in `lines[0]` and does not end there: the line and the
    /// byte position after the end. A search that finds no end marks each
    /// line that it read, so a later token there does not search again.
    pub(super) fn raw_end_below(&mut self, lines: &[Ln], comment: bool) -> Option<(usize, usize)> {
        let last = lines.last()?;
        let end_key = (last.src_id(), last.text_start());
        let key = |line: &Ln| (line.src_id(), line.text_start(), comment);
        let token_end = |t: &str| {
            if comment {
                t.find("-->").map(|i| i + 3)
            } else {
                t.find('>').map(|i| i + 1)
            }
        };
        let mut found = None;
        for (k, line) in lines.iter().enumerate().skip(1) {
            crate::step(1);
            if self.no_raw_end.get(&key(line)) == Some(&end_key) {
                break;
            }
            crate::step(line.t().len());
            if let Some(end) = token_end(line.t()) {
                found = Some((k, end));
                break;
            }
        }
        #[cfg(test)]
        crate::check_cache(&found, || {
            lines
                .iter()
                .enumerate()
                .skip(1)
                .find_map(|(k, line)| token_end(line.t()).map(|end| (k, end)))
        });
        if found.is_none() {
            for line in lines.iter().skip(1) {
                if self.no_raw_end.insert(key(line), end_key) == Some(end_key) {
                    break;
                }
                self.kept_sources.push(Rc::clone(&line.src));
            }
            self.kept_sources.push(Rc::clone(&last.src));
        }
        found
    }
}

/// Splits an HTML start tag into its name and its attributes, with the
/// character references of each value decoded. A name with no value has an
/// empty value.
pub(super) fn tag_parts(tag: &str) -> (&str, Vec<(&str, Text)>) {
    let inner = tag
        .trim_start_matches('<')
        .trim_end_matches('>')
        .trim_end_matches('/');
    let name_len = inner.find(char::is_whitespace).unwrap_or(inner.len());
    let name = inner.get(..name_len).unwrap_or("");
    let mut rest = inner
        .get(name_len..)
        .unwrap_or("")
        .trim_start_matches(SPACE);
    let mut attributes = Vec::new();
    while !rest.is_empty() {
        let name_len = rest
            .find(|c: char| c == '=' || c.is_whitespace())
            .unwrap_or(rest.len());
        let key = rest.get(..name_len).unwrap_or("");
        rest = rest.get(name_len..).unwrap_or("").trim_start_matches(SPACE);
        let mut value = "";
        if let Some(r) = rest.strip_prefix('=') {
            let r = r.trim_start_matches(SPACE);
            if let Some(q) = r.chars().next().filter(|c| *c == '"' || *c == '\'') {
                let body = r.get(1..).unwrap_or("");
                let end = body.find(q).unwrap_or(body.len());
                value = body.get(..end).unwrap_or("");
                rest = body.get(end + 1..).unwrap_or("").trim_start_matches(SPACE);
            } else {
                let end = r.find(char::is_whitespace).unwrap_or(r.len());
                value = r.get(..end).unwrap_or("");
                rest = r.get(end..).unwrap_or("").trim_start_matches(SPACE);
            }
        }
        if key.is_empty() {
            break;
        }
        attributes.push((key, crate::inline::decode_entities(value)));
    }
    (name, attributes)
}

/// Parses the attributes of an HTML start tag into an `Attr`. Names do not
/// depend on case; the first `id` and the first `class` count.
pub(crate) fn html_attr(tag: &str) -> Attr {
    let mut attr = Attr::default();
    let (mut id, mut class) = (None, None);
    for (key, value) in tag_parts(tag).1 {
        let key: Text = key.chars().flat_map(char::to_lowercase).collect();
        match key.as_str() {
            "id" => {
                id.get_or_insert(value);
            }
            "class" => {
                class.get_or_insert(value);
            }
            _ => attr.attributes.push((key, value)),
        }
    }
    attr.id = id.unwrap_or_default();
    attr.classes = class
        .unwrap_or_default()
        .split_whitespace()
        .map(Text::new)
        .collect();
    attr
}

/// Writes an HTML start tag again from its parts, as Pandoc does for the
/// tag of an element with Markdown content: each value in double quotes
/// with `&<>"'` escaped, and a name with an empty value alone.
pub(super) fn render_start_tag(tag: &str) -> Text {
    let (name, attributes) = tag_parts(tag);
    let mut out = Text::default();
    out.push('<');
    out.push_str(name);
    for (key, value) in attributes.into_iter().filter(|(k, _)| *k != "markdown") {
        out.push(' ');
        out.push_str(key);
        if value.is_empty() {
            continue;
        }
        out.push_str("=\"");
        for c in value.chars() {
            match c {
                '&' => out.push_str("&amp;"),
                '<' => out.push_str("&lt;"),
                '>' => out.push_str("&gt;"),
                '"' => out.push_str("&quot;"),
                '\'' => out.push_str("&#39;"),
                c => out.push(c),
            }
        }
        out.push('"');
    }
    out.push('>');
    out
}

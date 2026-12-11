use super::*;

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
pub(crate) fn is_block_tag(s: &str) -> bool {
    is_block_tag_name(s) && html_tag_len(s).is_some()
}

/// Tells whether `s` starts with a block tag that ends a paragraph after
/// text on the same line.
pub(crate) fn is_mid_line_block_tag(s: &str) -> bool {
    is_mid_line_block_tag_name(s) && html_tag_len(s).is_some()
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
        rest = rest.trim_start_matches(|c: char| c.is_whitespace() || c == '/');
        if rest.starts_with('>') {
            return Some(s.len() - rest.len() + 1);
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

/// An opening tag of an HTML element: the `Ln::src_id` of its line, the
/// position of the tag in that text, and the tag name.
pub(super) type HtmlOpener = (usize, usize, Text);

/// The closing tag of an HTML element: the line distance from the opening
/// tag, the `Ln::src_id` of its line, and its position in that text.
pub(super) type HtmlCloser = (usize, usize, usize);

/// The closing tag search of an HTML element whose content is Markdown.
/// Pandoc finds the closer with the parser of the content, so a tag in a
/// token that holds literal text does not count: a fenced code block, a
/// code span, a math span, an escape, a comment, a CDATA section, a quoted
/// attribute, or an indented code block. An HTML block element in the
/// content holds its lines up to its own closing tag, so a tag of the
/// element in it does not count either: a raw element holds text, and an
/// element with Markdown content holds blocks (oracle: `<div>`,
/// `<section>`, `</div>`, `</section>`, `</div>` gives one div with a raw
/// `<section>` block). A list item or a block quote holds its own lines in
/// the same way (see `Container`).
#[derive(Clone, Copy)]
pub(super) struct CloserScan<'a> {
    pub(super) name: &'a str,
    pub(super) rules: TokenRules,
    /// The index of the first content line when the tag line has no
    /// content after the tag: an indented line there starts a code block.
    pub(super) first_line: Option<usize>,
    /// The spaces that each content line loses before its blocks start.
    content_indent: usize,
    /// With `markdown_attribute`, an element without the attribute in the
    /// content has Markdown content.
    markdown_inside: bool,
    exts: Extensions,
    /// The number of nested elements that the parse can still read: the
    /// open elements of the scan stop there.
    depth_left: usize,
}

/// How a multi-line literal span ends when `CloserScan` resumes on its final
/// line.
#[derive(Clone, Copy)]
enum LiteralEnd {
    /// An inline span (code span, math, inline tag, CDATA) that does not end a
    /// block.
    Inline,
    /// A block tag or raw element; `raw` tells whether a blank rest of line
    /// enables an indented code block on the next line, and `eats_space` tells
    /// whether trailing spaces still allow a following raw comment block
    /// (true for non-verbatim raw tags/elements such as `<hr>` or `<section/>`).
    Tag { raw: bool, eats_space: bool },
    /// A raw HTML comment block: trailing spaces keep comment-run block start.
    Comment,
}

/// An element that is open at a point of a `CloserScan`.
struct Frame {
    /// The line index and the byte position of its opening tag.
    open: Pos,
    name: Text,
    /// The spaces that each content line loses before its blocks start.
    indent: usize,
    /// With `markdown_attribute`, an element without the attribute in the
    /// content has Markdown content.
    markdown_inside: bool,
    /// The end of the list item or the block quote that the element opens
    /// in: the element ends there. `usize::MAX` outside of one.
    until: usize,
    /// The element opens in a block quote, whose lines the scan reads with
    /// their markers: the parse reads other text there.
    quoted: bool,
}

/// What an opening tag of a block element starts in Markdown content.
#[derive(Clone, Copy)]
enum Nested {
    /// An element with Markdown content: a closing tag of the element at
    /// the level of its content ends it.
    Element {
        native_div: bool,
        markdown_inside: bool,
    },
    /// A raw element: its block holds the text up to its closing tag.
    Raw,
    /// A block of the tag alone. `raw` tells that the raw block reader of
    /// Pandoc reads it: an indented line after it starts a code block
    /// (oracle: with `markdown_attribute`, `<hr>` and an indented line give
    /// a code block; without it, they do not).
    Tag { raw: bool },
}

/// A list item or a block quote that starts in the content. Pandoc reads
/// its lines apart, so an element that opens in it ends at its end, and a
/// closing tag of an element around it does not count in it. A closing tag
/// of that element at the start of a line ends the container (oracle:
/// `<div>`, `- <section>`, `</div>` closes the div at line 3; `<div>`,
/// `- a </div>`, `b` leaves it open).
#[derive(Clone, Copy)]
enum Container {
    Quote,
    /// A list item, with the column of its content.
    Item(usize),
}

impl Container {
    /// Returns the container that starts on the line `t`, whose blocks start
    /// after `base` spaces.
    fn at(parser: &Parser, t: &str, base: usize) -> Option<Self> {
        let s = dedent(t, base);
        if indent(s) > 3 || blank(s) {
            return None;
        }
        if s.trim_start_matches(SPACE).starts_with('>') {
            return Some(Container::Quote);
        }
        if is_hrule(s) {
            return None;
        }
        parser.marker(s, None).map(|m| Container::Item(m.content))
    }

    /// Returns the index of the first line after the container that starts
    /// at `lines[from]` inside the element `enclosing`.
    fn end(self, parser: &Parser, lines: &[Ln], from: usize, enclosing: &str) -> usize {
        let mut end = from + 1;
        let mut after_blank = false;
        while let Some(line) = lines.get(end) {
            crate::step(1);
            let t = line.t();
            if matches!(tag_of(enclosing, t), Some(Tag::Close)) {
                break;
            }
            match self {
                Container::Quote if line.is_blank() => break,
                Container::Quote => {}
                Container::Item(_) if line.is_blank() => after_blank = true,
                Container::Item(content) if line.indent() >= content => after_blank = false,
                Container::Item(_)
                    if after_blank
                        || (line.indent() <= 3
                            && !is_hrule(t)
                            && parser.marker(t, None).is_some()) =>
                {
                    break;
                }
                Container::Item(_) => {}
            }
            end += 1;
        }
        end
    }
}

/// A token that continues on a later line: its end, whether a block ends
/// there, and whether that block is a raw block.
type Literal = (Pos, LiteralEnd);

impl Frame {
    /// Tells whether the scan gives the answer of the element to `found`.
    /// The indentation inside a container differs, so an element that opens
    /// before the last indented line has an answer only for this scan.
    fn reported(&self, last_indented: usize) -> bool {
        !self.quoted && (self.open.0 == 0 || last_indented <= self.open.0)
    }
}

/// The state of a `CloserScan::run` that lives across the bytes and the
/// lines of the scan.
#[derive(Default)]
struct RunState {
    stack: Vec<Frame>,
    fence: Option<(char, usize)>,
    literal_until: Option<Literal>,
    code_may_start: bool,
    /// The last line with four spaces or more.
    last_indented: usize,
    /// A block can start at the line: the line before it is blank or
    /// holds only a tag of the element.
    block_start: bool,
    /// The end of the list item or the block quote of the line.
    container: Option<usize>,
    /// The container is a block quote. The parse reads its lines without
    /// the markers, so the answers of the scan there do not go into the
    /// memos of the parse (oracle: with `markdown_attribute`, `<div>`,
    /// `> <section>`, `> <p`, `> title="</section>">` holds the closer in
    /// the value).
    quoted: bool,
    quote_ends: RawEnds,
    /// The last search for the end of a CDATA section: its start, the
    /// element around it, and its answer.
    cdata: Option<(Pos, Text, std::result::Result<Pos, usize>)>,
    /// Earliest position from which no `>` appears before the stored line
    /// bound, so repeated unclosed `</name` tags never rescan.
    no_close_gt: Option<(Pos, usize)>,
    /// The byte of the line that the scan reads.
    i: usize,
    /// Only tags of the element precede position `i` on the line.
    lead: bool,
    /// Only spaces precede position `i` since the start of the line
    /// or since the end of a block: `Some` tells whether a block that
    /// a paragraph does not end can start there.
    block_lead: Option<bool>,
    comment_run: bool,
    tag_ended: bool,
    /// A raw block ends the line: an indented line can follow as code.
    code_after: bool,
    bare_open: bool,
    /// The blocks of a list item or a block quote start after its markers.
    container_lead: Option<usize>,
}

/// The line that a `CloserScan::run` reads.
#[derive(Clone, Copy)]
struct ScanLine<'l> {
    lines: &'l [Ln],
    /// The line of the token index that is the first of `lines`.
    off: usize,
    j: usize,
    t: &'l str,
    starts_block: bool,
    /// The spaces that each content line of the innermost open element loses.
    indent: usize,
    /// The end of the list item or the block quote of the line.
    scope: usize,
}

/// What holds before the byte at `RunState::i` of a line.
#[derive(Clone, Copy)]
struct ByteAt {
    b: u8,
    at_lead: bool,
    at_block_lead: Option<bool>,
    /// Only spaces follow a raw comment block on this line.
    after_comment: bool,
    prev_after_tag: bool,
}

/// What `CloserScan::run` does after it reads a byte.
enum Step {
    /// Read the byte at `RunState::i`.
    Next,
    /// Stop reading the line.
    Break,
    /// The closer of the element is at this position.
    Found(Pos),
}

#[cfg(test)]
thread_local! {
    /// The largest number of open elements of a scan since the last reset.
    pub(crate) static MOST_FRAMES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

impl<'a> CloserScan<'a> {
    /// `markdown_inside` applies to the content of the element.
    pub(crate) fn new(
        parser: &Parser,
        name: &'a str,
        first_line: Option<usize>,
        content_indent: usize,
        markdown_inside: bool,
    ) -> Self {
        CloserScan {
            name,
            rules: parser.token_rules(true),
            first_line,
            content_indent,
            markdown_inside,
            exts: parser.exts,
            depth_left: parser.max_depth.saturating_sub(parser.depth).max(1),
        }
    }

    fn ext(self, extension: Extension) -> bool {
        self.exts.contains(extension)
    }

    /// With `markdown_in_html_blocks` or `markdown_attribute`, a block tag
    /// that can be inline interrupts text.
    fn interrupting(self) -> bool {
        self.ext(Extension::MarkdownInHtmlBlocks) || self.ext(Extension::MarkdownAttribute)
    }

    /// Without `markdown_in_html_blocks`, a tag of a native div counts only
    /// at the start of a line: a closing tag there ends a paragraph, and an
    /// opening tag starts a nested div only where a block can start.
    fn line_start_tags(self, name: &str) -> bool {
        name == "div"
            && self.ext(Extension::NativeDivs)
            && !self.ext(Extension::MarkdownInHtmlBlocks)
    }

    /// Without `raw_html`, a tag of a native div counts only at the first
    /// column of a line: elsewhere it is text.
    fn column_one_tags(self, name: &str) -> bool {
        name == "div" && self.ext(Extension::NativeDivs) && !self.ext(Extension::RawHtml)
    }

    /// Tells what the opening tag `tag` of the element `name` starts in the
    /// content of an element, as `Parser::html_element_block` reads it.
    fn nested(self, name: &str, tag: &str, markdown_inside: bool) -> Option<Nested> {
        if !BLOCK_TAGS.contains(&name) {
            return None;
        }
        if name == "div" && self.ext(Extension::NativeDivs) {
            return Some(Nested::Element {
                native_div: true,
                markdown_inside,
            });
        }
        if !self.ext(Extension::RawHtml) {
            return None;
        }
        let verbatim = is_verbatim(name);
        let by_attribute = self.ext(Extension::MarkdownAttribute);
        let in_markdown = if by_attribute {
            markdown_attribute(tag).unwrap_or(markdown_inside)
        } else {
            self.ext(Extension::MarkdownInHtmlBlocks)
        };
        Some(if verbatim || !in_markdown {
            // A self-closing tag holds nothing (oracle: `<section/>`, `x`,
            // `</section>` gives three blocks), but a raw `<hr>` reads up to
            // a `</hr>`.
            if tag.ends_with("/>")
                || !verbatim
                    && (NON_INTERRUPTING_TAGS.contains(&name)
                        || MID_LINE_INLINE_TAGS.contains(&name))
            {
                Nested::Tag { raw: true }
            } else {
                Nested::Raw
            }
        } else if VOID_TAGS.contains(&name) || tag.ends_with("/>") {
            Nested::Tag { raw: false }
        } else {
            Nested::Element {
                native_div: false,
                markdown_inside: by_attribute || markdown_inside,
            }
        })
    }

    /// Returns the closer of the element that opens in `lines[0]`, as the
    /// line index and the byte position in its text. `found` gets the
    /// position of each opening tag of the element, its closer or `None`,
    /// and the number of lines from the tag for which a `None` holds. It
    /// gets nothing for an element before an indented line. `tokens` is the
    /// token index of `lines`, and `raw_ends` the memo of raw elements.
    pub(super) fn run(
        self,
        parser: &Parser,
        lines: &[Ln],
        tokens: &mut Tokens,
        raw_ends: &mut RawEnds,
        mut found: impl FnMut(Pos, Option<Pos>, usize),
    ) -> Option<Pos> {
        let fences_rc = Rc::clone(tokens.ensure_fences());
        let index_rc = Rc::clone(tokens.ensure_index());
        let mut no_fence_closer = fences_rc.borrow_mut();
        let mut index = index_rc.borrow_mut();
        let off = tokens.offset;
        let mut st = RunState {
            block_start: true,
            ..RunState::default()
        };
        for (j, line) in lines.iter().enumerate() {
            let t = line.t();
            // The loop over the bytes below counts its own steps.
            crate::step(1);
            st.i = 0;
            let starts_block = std::mem::replace(&mut st.block_start, line.is_blank());
            // The elements of a container end with it.
            let container_ended = st.container.is_some_and(|end| end <= j);
            if container_ended {
                st.container = None;
                self.close_ended_frames(&mut st, j, &mut found);
            }
            if j > 0 && line.indent() >= 4 {
                st.last_indented = j;
            }
            let indent = st.stack.last().map_or(self.content_indent, |f| f.indent);
            let code_line = (st.code_may_start || self.first_line == Some(j))
                && !line.is_blank()
                && line.indent() >= 4 + indent;
            st.code_may_start = j > 0 && (line.is_blank() || code_line);
            st.bare_open = false;
            st.code_after = false;
            if code_line && st.fence.is_none() && st.literal_until.is_none() {
                continue;
            }
            st.block_lead = Some(starts_block || j == 0);
            st.comment_run = false;
            st.tag_ended = false;
            if let Some(((end_line, end_byte), end_kind)) = st.literal_until {
                if j < end_line {
                    continue;
                }
                st.literal_line(t, end_byte, end_kind);
            } else if let Some((c, n)) = st.fence {
                if closes_fence(t, c, n) {
                    st.fence = None;
                    st.block_start = true;
                }
                continue;
            } else if j > 0
                && let Some((c, n, _, _)) = fence_open(container_content(t))
                && fence_closer_below(lines, off, j, (c, n), &mut no_fence_closer)
            {
                st.fence = Some((c, n));
                continue;
            }
            st.container_lead = None;
            if st.container.is_none()
                && st.i == 0
                && j > 0
                && (starts_block || container_ended)
                && let Some(kind) = Container::at(parser, t, indent)
            {
                let enclosing = st.stack.last().map_or(self.name, |f| f.name.as_str());
                st.container = Some(kind.end(parser, lines, j, enclosing));
                st.quoted = matches!(kind, Container::Quote);
                st.container_lead = Some(t.len() - container_content(t).len());
            }
            let scan_line = ScanLine {
                lines,
                off,
                j,
                t,
                starts_block,
                indent,
                scope: st.container.unwrap_or(usize::MAX),
            };
            let bytes = t.as_bytes();
            st.lead = st.i == 0;
            while let Some(&b) = bytes.get(st.i) {
                crate::step(1);
                if st.container_lead == Some(st.i) {
                    st.block_lead = Some(true);
                }
                let at_lead = std::mem::replace(&mut st.lead, st.stack.is_empty() && b == b' ');
                let at_block_lead = st.block_lead;
                let prev_after_tag = std::mem::take(&mut st.tag_ended);
                let mut after_comment = st.comment_run;
                if b != b' ' {
                    st.block_lead = None;
                    after_comment = std::mem::take(&mut st.comment_run);
                }
                let at = ByteAt {
                    b,
                    at_lead,
                    at_block_lead,
                    after_comment,
                    prev_after_tag,
                };
                match self.byte_at(&mut st, &scan_line, at, &mut index, raw_ends, &mut found) {
                    Step::Next => {}
                    Step::Break => break,
                    Step::Found(closer) => return Some(closer),
                }
            }
            if st.stack.is_empty() {
                return None;
            }
            st.code_may_start |= st.bare_open || st.code_after;
        }
        for frame in st.stack {
            if frame.name == self.name && frame.reported(st.last_indented) {
                found(frame.open, None, lines.len() - frame.open.0);
            }
        }
        None
    }

    /// Ends the open elements of a list item or a block quote that ends
    /// before the line `j`.
    #[inline(always)]
    fn close_ended_frames(
        self,
        st: &mut RunState,
        j: usize,
        found: &mut impl FnMut(Pos, Option<Pos>, usize),
    ) {
        while let Some(frame) = st.stack.pop_if(|f| f.until <= j) {
            let open = frame.open;
            if frame.name == self.name && frame.reported(st.last_indented) {
                found(open, None, frame.until - open.0);
            }
        }
    }

    /// Reads the byte `at.b` at `st.i` of the line.
    #[inline(always)]
    fn byte_at(
        self,
        st: &mut RunState,
        line: &ScanLine<'_>,
        at: ByteAt,
        index: &mut TokenIndex,
        raw_ends: &mut RawEnds,
        found: &mut impl FnMut(Pos, Option<Pos>, usize),
    ) -> Step {
        if let Some(step) = self.literal_token_at(st, line, at, index) {
            return step;
        }
        if at.b == b'\\' {
            return self.backslash_at(st, line, at, raw_ends);
        }
        if at.b != b'<' {
            st.i += 1;
            return Step::Next;
        }
        let (j, i, t) = (line.j, st.i, line.t);
        let rest = t.get(i..).unwrap_or("");
        if rest.starts_with("<![CDATA[") {
            return self.cdata_at(st, line);
        }
        let own = self.tag_at(rest).filter(|tag| {
            (!self.column_one_tags(self.name) || i == 0)
                && (!self.line_start_tags(self.name)
                    || at.at_lead
                        && (matches!(tag, Tag::Close) || j == 0 || line.starts_block || i > 0))
        });
        st.lead = own.is_some();
        let top_is_own = st.stack.last().is_none_or(|f| f.name == self.name);
        // In a container, only the tags of its own elements count.
        let top_in_scope = st.stack.last().is_none_or(|f| f.until == line.scope);
        if matches!(own, Some(Tag::Close))
            && top_is_own
            && top_in_scope
            && let Some(step) = self.own_close_tag_at(st, line, found)
        {
            return step;
        }
        // A closing tag of a nested element ends it.
        if !top_is_own
            && top_in_scope
            && let Some(step) = st.nested_close_tag_at(line, rest)
        {
            return step;
        }
        // A tag ends in its list item or block quote: the parse reads
        // the lines of the container apart (oracle: `<div>`,
        // `- <section x="`, `</div>` closes the div at line 3).
        let tag_end = index
            .tag_end(line.view(), (line.off + j, i))
            .map(|end| line.local(end))
            .filter(|end| end.0 < line.scope);
        // A block tag that can also be inline (such as `</script>`,
        // `<video>`, or `<del>`) starts a raw block only where no
        // leading space precedes it; other block tags also interrupt
        // text, including when the tag spans multiple lines.
        let block_tag_place = if is_mid_line_block_tag_name(rest) {
            at.at_block_lead == Some(true) || self.interrupting()
        } else {
            at.block_place(st, line)
        };
        // An opening tag of a block element that starts a block here.
        let nested = match html_tag_name(rest) {
            Some((name, false)) if name == self.name => {
                matches!(own, Some(Tag::Open)).then_some(name)
            }
            Some((name, false)) => {
                (block_tag_place && (!self.column_one_tags(&name) || i == 0)).then_some(name)
            }
            _ => None,
        };
        let Some(name) = nested else {
            return self.other_tag_at(st, line, rest, block_tag_place, tag_end);
        };
        // Only a complete tag that the block parser accepts starts a
        // block (oracle: `<section` or `<section !>` on a line is
        // text).
        let Some(body) = tag_end else {
            st.i += 1;
            return Step::Next;
        };
        self.nested_open_tag(st, line, &name, rest, body, raw_ends)
    }

    /// Skips a token at `st.i` that holds literal text, such as a code span
    /// or a comment.
    #[inline(always)]
    fn literal_token_at(
        self,
        st: &mut RunState,
        line: &ScanLine<'_>,
        at: ByteAt,
        index: &mut TokenIndex,
    ) -> Option<Step> {
        let (j, i, t) = (line.j, st.i, line.t);
        let end = line.local(index.end(line.view(), (line.off + j, i), self.rules)?);
        // A comment where a block starts is a raw block: an
        // indented line after it is code (oracle: `<div>`,
        // `<!--x-->`, `    </div>`, `</div>` closes at line 4).
        let raw_comment =
            at.block_place(st, line) && t.get(i..).is_some_and(|r| r.starts_with("<!--"));
        if end.0 > j {
            st.literal_until = Some((
                end,
                if raw_comment {
                    LiteralEnd::Comment
                } else {
                    LiteralEnd::Inline
                },
            ));
            return Some(Step::Break);
        }
        st.i = end.1;
        if raw_comment {
            st.block_start = t.get(st.i..).is_some_and(blank);
            st.code_after = st.block_start;
            st.block_lead = Some(true);
            st.comment_run = true;
        }
        Some(Step::Next)
    }

    /// Reads a backslash at `st.i`: the start of a raw TeX block, or an
    /// escape.
    #[inline(always)]
    fn backslash_at(
        self,
        st: &mut RunState,
        line: &ScanLine<'_>,
        at: ByteAt,
        raw_ends: &mut RawEnds,
    ) -> Step {
        let (j, i, t) = (line.j, st.i, line.t);
        if self.ext(Extension::RawTex)
            && let Some(end) = raw_tex_block_end(
                line.lines,
                (j, i),
                line.scope,
                at.at_block_lead == Some(true),
                st.raw_ends(raw_ends),
            )
        {
            if end.0 > j {
                st.literal_until = Some((
                    end,
                    LiteralEnd::Tag {
                        raw: false,
                        eats_space: true,
                    },
                ));
                return Step::Break;
            }
            st.i = end.1;
            st.block_start = t.get(end.1..).is_some_and(blank);
            st.block_lead = Some(true);
            st.comment_run = true;
            return Step::Next;
        }
        st.i += 2;
        Step::Next
    }

    /// Skips a CDATA section at `st.i`.
    #[inline(always)]
    fn cdata_at(self, st: &mut RunState, line: &ScanLine<'_>) -> Step {
        let (j, i) = (line.j, st.i);
        let from = (j, i + 9);
        let enclosing = st.stack.last().map_or(self.name, |f| f.name.as_str());
        let end = match &st.cdata {
            Some((start, name, cached))
                if *start <= from
                    && name.as_str() == enclosing
                    && match cached {
                        Ok(e) => *e >= from,
                        Err(limit) => from.0 < *limit,
                    } =>
            {
                *cached
            }
            _ => {
                let res = cdata_end(line.lines, from, enclosing);
                st.cdata = Some((from, Text::new(enclosing), res));
                res
            }
        };
        match end {
            Ok(end) if end.0 > j => {
                st.literal_until = Some((end, LiteralEnd::Inline));
                return Step::Break;
            }
            Ok(end) => st.i = end.1,
            Err(_) => st.i += 1,
        }
        Step::Next
    }

    /// Reads a closing tag of the element at `st.i`, inside an element of
    /// its own: the tag ends the innermost one.
    #[inline(always)]
    fn own_close_tag_at(
        self,
        st: &mut RunState,
        line: &ScanLine<'_>,
        found: &mut impl FnMut(Pos, Option<Pos>, usize),
    ) -> Option<Step> {
        let (j, i) = (line.j, st.i);
        let end = closing_tag_end_cached(
            line.lines,
            (j, i),
            self.name.len(),
            line.scope,
            &mut st.no_close_gt,
        )?;
        if let Some(open) = st.stack.pop() {
            if open.reported(st.last_indented) {
                found(open.open, Some((j, i)), line.lines.len() - open.open.0);
            }
            if st.stack.is_empty() {
                return Some(Step::Found((j, i)));
            }
        }
        Some(st.block_tag_end(line, end, true, false))
    }

    /// Reads a tag at `st.i` that opens no element in the content.
    #[inline(always)]
    fn other_tag_at(
        self,
        st: &mut RunState,
        line: &ScanLine<'_>,
        rest: &str,
        block_tag_place: bool,
        tag_end: Option<Pos>,
    ) -> Step {
        let (j, t) = (line.j, line.t);
        // An unmatched closing block tag (such as an orphan
        // `</section>`, `</pre>`, or `</p>`) is a raw block tag:
        // an indented line or comment (even after spaces) after it
        // starts a block (oracle: `<div>`, `</section> <!--x-->`,
        // `    </div>`, `</div>` puts `</div>` in a code block).
        let orphan_block_close = self.ext(Extension::RawHtml)
            && block_tag_place
            && html_tag_name(rest)
                .is_some_and(|(n, closing)| closing && BLOCK_TAGS.contains(&n.as_str()));
        match tag_end {
            Some(end) if orphan_block_close && end.0 > j => {
                st.literal_until = Some((
                    end,
                    LiteralEnd::Tag {
                        raw: true,
                        eats_space: true,
                    },
                ));
                return Step::Break;
            }
            Some(end) if orphan_block_close => {
                st.code_after = t.get(end.1..).is_some_and(blank);
                st.after_tag(t, end);
                st.comment_run = true;
            }
            Some(end) if end.0 > j => {
                st.literal_until = Some((end, LiteralEnd::Inline));
                return Step::Break;
            }
            Some(end) => st.i = end.1,
            None => st.i += 1,
        }
        Step::Next
    }

    /// Reads the opening tag of the block element `name` at `st.i`, which
    /// ends at `body`.
    #[inline(always)]
    fn nested_open_tag(
        self,
        st: &mut RunState,
        line: &ScanLine<'_>,
        name: &Text,
        rest: &str,
        body: Pos,
        raw_ends: &mut RawEnds,
    ) -> Step {
        let (j, i, t) = (line.j, st.i, line.t);
        let tag_text = if body.0 > j {
            let mut text = rest.to_owned();
            for l in line.lines.get(j + 1..=body.0).unwrap_or(&[]) {
                text.push('\n');
                text.push_str(l.t());
            }
            let cut = text.len() - line.lines.get(body.0).map_or(0, |l| l.t().len()) + body.1;
            text.truncate(cut);
            crate::step(text.len());
            std::borrow::Cow::Owned(text)
        } else {
            std::borrow::Cow::Borrowed(t.get(i..body.1).unwrap_or(""))
        };
        if html_tag_len(&tag_text) != Some(tag_text.len()) {
            st.i += 1;
            return Step::Next;
        }
        let (kind, raw_end) = self.nested_kind(st, line, name, &tag_text, body, raw_ends);
        // A tag of a block precedes the rest of the line.
        st.lead = kind.is_some();
        match kind {
            Some(Nested::Element {
                native_div,
                markdown_inside,
            }) => self.open_element(st, line, name, body, native_div, markdown_inside),
            Some(Nested::Raw) => match raw_end {
                Some(end) => st.block_tag_end(line, end, true, !is_verbatim(name)),
                None => {
                    st.i += 1;
                    Step::Next
                }
            },
            Some(Nested::Tag { raw }) => st.block_tag_end(line, body, raw, !is_verbatim(name)),
            None => {
                if body.0 > j {
                    st.literal_until = Some((body, LiteralEnd::Inline));
                    return Step::Break;
                }
                st.i = body.1;
                Step::Next
            }
        }
    }

    /// Tells what the opening tag `tag_text` of the element `name` at `st.i`
    /// starts, and the end of a raw element.
    #[inline(always)]
    fn nested_kind(
        self,
        st: &mut RunState,
        line: &ScanLine<'_>,
        name: &str,
        tag_text: &str,
        body: Pos,
        raw_ends: &mut RawEnds,
    ) -> (Option<Nested>, Option<Pos>) {
        let inside = st
            .stack
            .last()
            .map_or(self.markdown_inside, |f| f.markdown_inside);
        let kind = if st.stack.is_empty() {
            // The tag of the element itself.
            Some(Nested::Element {
                native_div: false,
                markdown_inside: self.markdown_inside,
            })
        } else {
            self.nested(name, tag_text, inside)
        };
        // The end of a raw element. Without a closer, the raw block
        // is the tag alone, but with `markdown_in_html_blocks` alone
        // the content of `<pre>` and the like is Markdown up to the
        // end (oracle: `<div>`, `<pre>`, `</div>` gives an unclosed
        // div with a raw `</div>`). The search reads only the lines
        // of the container.
        let mut raw_end = None;
        let kind = match kind {
            Some(Nested::Raw) => {
                let bound = line.scope.min(line.lines.len());
                let open = (line.j, st.i);
                let ends = st.raw_ends(raw_ends);
                raw_end = ends.end(line.lines.get(..bound).unwrap_or(&[]), open, body, name);
                if raw_end.is_some() {
                    kind
                } else if is_verbatim(name)
                    && self.ext(Extension::MarkdownInHtmlBlocks)
                    && !self.ext(Extension::MarkdownAttribute)
                {
                    Some(Nested::Element {
                        native_div: false,
                        markdown_inside: inside,
                    })
                } else {
                    Some(Nested::Tag { raw: true })
                }
            }
            _ => kind,
        };
        // The parse reads no element past its depth limit.
        let kind = match kind {
            Some(Nested::Element { .. })
                if !st.stack.is_empty() && st.stack.len() >= self.depth_left =>
            {
                Some(Nested::Tag { raw: false })
            }
            kind => kind,
        };
        (kind, raw_end)
    }

    /// Opens the element `name` with Markdown content at `st.i`, whose tag
    /// ends at `body`.
    #[inline(always)]
    fn open_element(
        self,
        st: &mut RunState,
        line: &ScanLine<'_>,
        name: &Text,
        body: Pos,
        native_div: bool,
        markdown_inside: bool,
    ) -> Step {
        let (j, i, t) = (line.j, st.i, line.t);
        let is_div = name == "div" && self.ext(Extension::NativeDivs);
        st.bare_open = is_div && body.0 == j && t.get(body.1..).is_some_and(blank);
        let indent = if st.stack.is_empty() {
            self.content_indent
        } else if native_div {
            0
        } else {
            line.lines
                .get(body.0)
                .and_then(|l| l.t().get(body.1..))
                .filter(|rest| blank(rest))
                .and_then(|_| line.lines.get(body.0 + 1))
                .filter(|l| !l.is_blank())
                .map_or(0, Ln::indent)
        };
        let frame = Frame {
            open: (j, i),
            name: name.clone(),
            indent,
            markdown_inside,
            until: line.scope,
            quoted: st.in_quote(),
        };
        st.stack.push(frame);
        #[cfg(test)]
        MOST_FRAMES.with(|m| m.set(m.get().max(st.stack.len())));
        if body.0 > j {
            // As on one line, the content of an element that
            // is not a native div starts after the spaces
            // that follow its tag (oracle: `<section`, `>
            // </script>`, `    </section>` makes a code
            // block).
            st.literal_until = Some((
                body,
                LiteralEnd::Tag {
                    raw: false,
                    eats_space: !is_div,
                },
            ));
            return Step::Break;
        }
        let tail = t.get(body.1..).unwrap_or("");
        if is_div && !blank(tail) && super::indent(tail) >= 4 {
            // The content of a native div starts with the
            // spaces after its tag, so four of them start a
            // code block (oracle: `<div>    x`, `    </div>`
            // holds the closer in the code).
            st.code_after = true;
            return Step::Break;
        }
        st.after_tag(t, body);
        // The content of another element starts after the
        // spaces that follow its tag (oracle: `<section>
        // </script>`, `    </section>` makes a code block).
        st.comment_run = !is_div;
        Step::Next
    }

    /// Tells whether `s` starts with an opening or a closing tag of the
    /// element.
    fn tag_at(self, s: &str) -> Option<Tag> {
        tag_of(self.name, s)
    }
}

/// Returns the line and byte position right after the `>` that ends the
/// closing tag of a name of `len` bytes starting at `from`, within
/// `lines[..limit]`. Returns `None` if no `>` follows.
impl ScanLine<'_> {
    fn view(&self) -> View<'_> {
        View {
            lines: self.lines,
            at: self.off,
        }
    }

    /// Turns a position of the token index into a position in `lines`.
    fn local(&self, (line, byte): Pos) -> Pos {
        (line - self.off, byte)
    }
}

impl ByteAt {
    /// Tells whether a block that a paragraph does not end can start at the
    /// byte.
    fn block_place(self, st: &RunState, line: &ScanLine<'_>) -> bool {
        self.at_block_lead == Some(true)
            && (st.i <= line.indent
                || st.container_lead == Some(st.i)
                || self.after_comment
                || self.prev_after_tag)
    }
}

impl RunState {
    /// The line is in a block quote, whose lines the parse reads without
    /// the markers.
    fn in_quote(&self) -> bool {
        self.quoted && self.container.is_some()
    }

    /// The memo of raw elements for the line: a block quote has its own.
    fn raw_ends<'r>(&'r mut self, raw_ends: &'r mut RawEnds) -> &'r mut RawEnds {
        if self.in_quote() {
            &mut self.quote_ends
        } else {
            raw_ends
        }
    }

    /// Starts the line `t` at `end_byte`, the end of a token that began on
    /// an earlier line.
    #[inline(always)]
    fn literal_line(&mut self, t: &str, end_byte: usize, end_kind: LiteralEnd) {
        self.literal_until = None;
        self.i = end_byte;
        match end_kind {
            LiteralEnd::Inline => {
                self.block_lead = None;
            }
            LiteralEnd::Tag { raw, eats_space } => {
                let tail = t.get(end_byte..).unwrap_or("");
                if !eats_space && !blank(tail) && super::indent(tail) >= 4 {
                    self.code_after = true;
                    self.i = t.len();
                } else {
                    self.block_lead = Some(true);
                    self.comment_run = eats_space;
                    self.tag_ended = !eats_space;
                    if blank(tail) {
                        self.block_start = true;
                        self.code_after = raw;
                    }
                }
            }
            LiteralEnd::Comment => {
                self.block_lead = Some(true);
                self.comment_run = true;
                if t.get(end_byte..).is_some_and(blank) {
                    self.block_start = true;
                    self.code_after = true;
                }
            }
        }
    }

    /// The end of the tag on this line, the end of a block after it.
    #[inline(always)]
    fn after_tag(&mut self, t: &str, end: Pos) {
        self.i = end.1;
        self.block_start = t.get(end.1..).is_some_and(blank);
        self.block_lead = Some(true);
        self.tag_ended = true;
    }

    /// Goes on after a block tag that ends at `end`. The line stops when the
    /// tag continues on a later line, or when indented text follows a tag
    /// whose block does not eat the spaces.
    #[inline(always)]
    fn block_tag_end(
        &mut self,
        line: &ScanLine<'_>,
        end: Pos,
        raw: bool,
        eats_space: bool,
    ) -> Step {
        if end.0 > line.j {
            self.literal_until = Some((end, LiteralEnd::Tag { raw, eats_space }));
            return Step::Break;
        }
        let tail = line.t.get(end.1..).unwrap_or("");
        if !eats_space && !blank(tail) && super::indent(tail) >= 4 {
            self.code_after = true;
            return Step::Break;
        }
        self.code_after = raw && blank(tail);
        self.after_tag(line.t, end);
        if eats_space {
            self.comment_run = true;
        }
        Step::Next
    }

    /// Reads a closing tag at `i` of the innermost open element, which is
    /// not one of the element of the scan: the tag ends it.
    #[inline(always)]
    fn nested_close_tag_at(&mut self, line: &ScanLine<'_>, rest: &str) -> Option<Step> {
        let top = self.stack.last()?;
        if !matches!(tag_of(top.name.as_str(), rest), Some(Tag::Close)) {
            return None;
        }
        let end = closing_tag_end_cached(
            line.lines,
            (line.j, self.i),
            top.name.len(),
            line.scope,
            &mut self.no_close_gt,
        )?;
        self.stack.pop();
        Some(self.block_tag_end(line, end, true, false))
    }
}

/// Tells whether the fence `(c, n)` that opens on the line `j` has a
/// closer below it. `no_fence_closer` is the memo of the searches with no
/// closer.
#[inline(always)]
fn fence_closer_below(
    lines: &[Ln],
    off: usize,
    j: usize,
    (c, n): (char, usize),
    no_fence_closer: &mut weavon_markdown_core::block::lines::FenceFailures,
) -> bool {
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
            return true;
        }
        no_fence_closer.record(FenceSearch::Closer, c, off + j, n, end);
    }
    false
}

pub(super) fn closing_tag_end_in(lines: &[Ln], from: Pos, len: usize, limit: usize) -> Option<Pos> {
    let start = from.1 + len + 2;
    let bound = limit.min(lines.len());
    for (k, line) in lines.iter().enumerate().take(bound).skip(from.0) {
        let t = line.t();
        let off = if k == from.0 { start } else { 0 };
        let tail = t.get(off..).unwrap_or("");
        if let Some(gt) = tail.find('>') {
            crate::step(gt + 1);
            return Some((k, off + gt + 1));
        }
        crate::step(tail.len().max(1));
    }
    None
}

fn closing_tag_end_cached(
    lines: &[Ln],
    from: Pos,
    len: usize,
    limit: usize,
    no_gt: &mut Option<(Pos, usize)>,
) -> Option<Pos> {
    let start = (from.0, from.1 + len + 2);
    let bound = limit.min(lines.len());
    if let Some((miss_pos, miss_bound)) = *no_gt
        && start >= miss_pos
        && bound <= miss_bound
    {
        return None;
    }
    let found = closing_tag_end_in(lines, from, len, bound);
    if found.is_none() {
        *no_gt = Some((start, bound));
    }
    found
}

/// Returns the end position of a raw TeX block (a non-math `\begin{...}`
/// environment or a block-class command) starting at `from` within
/// `lines[..scope]`.
fn raw_tex_block_end(
    lines: &[Ln],
    from: Pos,
    scope: usize,
    at_block_lead: bool,
    raw_ends: &mut RawEnds,
) -> Option<Pos> {
    use weavon_latex_reader::CommandClass;
    let t = lines.get(from.0)?.t();
    let rest = t.get(from.1..)?;
    if let Some(after_begin) = rest.strip_prefix("\\begin{") {
        let name: Text = after_begin.chars().take_while(|c| *c != '}').collect();
        if name.is_empty()
            || !after_begin
                .get(name.len()..)
                .is_some_and(|r| r.starts_with('}'))
            || MATH_ENVIRONMENTS.contains(&name.trim_end_matches('*'))
        {
            return None;
        }
        return raw_ends.tex_env_end(lines, scope, from, &name);
    }
    let name_len = rest
        .get(1..)?
        .find(|c: char| !c.is_alphabetic())
        .unwrap_or(rest.len().saturating_sub(1));
    if name_len == 0 {
        return None;
    }
    let name = rest.get(1..1 + name_len)?;
    let class = weavon_latex_reader::command_class(name);
    if class == CommandClass::Inline || (!at_block_lead && class != CommandClass::Block) {
        return None;
    }
    let bound = scope.min(lines.len());
    let after = lines.get(from.0 + 1..bound).unwrap_or(&[]);
    let (rel_line, col, _) = super::cold_blocks::raw_tex_commands(rest, after, raw_ends)?;
    let end_byte = if rel_line == 0 { from.1 + col } else { col };
    Some((from.0 + rel_line, end_byte))
}

/// Returns the end of a CDATA section whose text starts at `from`: the
/// position after the first `]]>`, or `None` without one. A closing tag of
/// the element `enclosing` at the start of a line ends the paragraph of a
/// complete section, so the section ends before that line (oracle:
/// `<div>`, `<![CDATA[ x`, `</div>`, `]]>` closes the div at line 3). A
/// blank line ends the paragraph, so a section does not continue past it.
fn cdata_end(lines: &[Ln], from: Pos, enclosing: &str) -> std::result::Result<Pos, usize> {
    let mut at = from;
    let mut cut = None;
    loop {
        let Some(line) = lines.get(at.0) else {
            return Err(lines.len());
        };
        if at.0 > from.0 && line.is_blank() {
            return Err(at.0);
        }
        let t = line.t();
        if at.0 > from.0 && cut.is_none() && matches!(tag_of(enclosing, t), Some(Tag::Close)) {
            cut = Some(at);
        }
        let t = t.get(at.1..).unwrap_or("");
        crate::step(t.len().max(1));
        if let Some(k) = t.find("]]>") {
            return Ok(cut.unwrap_or((at.0, at.1 + k + 3)));
        }
        at = (at.0 + 1, 0);
    }
}

/// Tells whether `s` starts with an opening or a closing tag of the element
/// `name`.
fn tag_of(name: &str, s: &str) -> Option<Tag> {
    let (closing, rest) = match s.strip_prefix("</") {
        Some(rest) => (true, rest),
        None => (false, s.strip_prefix('<')?),
    };
    let found = rest.get(..name.len())?;
    if !found.eq_ignore_ascii_case(name) {
        return None;
    }
    let next = rest.get(name.len()..).and_then(|r| r.chars().next());
    if closing {
        // The name of a closing tag ends at its end, as in `</div >`.
        return matches!(next, None | Some(' ' | '>' | '\t' | '\n')).then_some(Tag::Close);
    }
    matches!(next, None | Some(' ' | '>' | '/' | '\t')).then_some(Tag::Open)
}

/// Returns whether the value of the attribute `markdown` of the start tag
/// `tag` makes the content Markdown, or `None` without the attribute.
pub(super) fn markdown_attribute(tag: &str) -> Option<bool> {
    tag_parts(tag)
        .1
        .into_iter()
        .find(|(k, _)| k.eq_ignore_ascii_case("markdown"))
        .map(|(_, value)| value != "0")
}

/// A tag of the element that a `CloserScan` searches.
#[derive(Clone, Copy)]
enum Tag {
    Open,
    Close,
}

impl ColdRef<'_> {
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
        // The last position of each environment end of the text, and its
        // environments.
        let mut environment_ends = None;
        let mut environments = None;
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
                    if tex
                        && i > 0
                        && super::cold_blocks::tex_block_at(
                            text,
                            i,
                            &mut environment_ends,
                            &mut environments,
                        )
                    {
                        return Some(i);
                    }
                    // An inline TeX argument can contain a block tag.
                    // The Beamer overlay <article> is one such argument.
                    if tex
                        && html
                        && let Some(raw) = crate::raw_tex::inline_command(text.get(i..)?)
                    {
                        i += raw.len;
                        continue;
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
}

impl Cold<'_> {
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
            .any(|l| l.has_lt() && (l.t().contains("<!--") || l.t().contains("<?")))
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
            .cold_state()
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
                let mut raw_ends = std::mem::take(&mut self.cold_state_mut().raw_ends);
                let found = scan.run(
                    self,
                    lines,
                    &mut tokens,
                    &mut raw_ends,
                    |open, close, rest| results.push((open, close, rest)),
                );
                let cs = self.cold_state_mut();
                cs.raw_ends = raw_ends;
                for ((open, open_pos), close, rest) in results {
                    let Some(opener) = lines.get(open) else {
                        continue;
                    };
                    let value = close.and_then(|(j, pos)| {
                        let line = lines.get(j)?;
                        Some((j - open, line.src_id(), line.off.get() + pos))
                    });
                    cs.kept_sources.push(Rc::clone(&opener.src));
                    if let Some((j, _)) = close
                        && let Some(line) = lines.get(j)
                    {
                        cs.kept_sources.push(Rc::clone(&line.src));
                    }
                    let k = (
                        opener.src_id(),
                        opener.off.get() + open_pos,
                        Text::new(name),
                    );
                    cs.html_close.insert(k, (value, rest));
                }
                found
            }
        };
        #[cfg(test)]
        crate::check_cache(&found, || {
            scan.run(
                self,
                lines,
                &mut Tokens::default(),
                &mut RawEnds::default(),
                |_, _, _| {},
            )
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
            if self.cold_state().no_raw_end.get(&key(line)) == Some(&end_key) {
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
            let cs = self.cold_state_mut();
            for line in lines.iter().skip(1) {
                if cs.no_raw_end.insert(key(line), end_key) == Some(end_key) {
                    break;
                }
                cs.kept_sources.push(Rc::clone(&line.src));
            }
            cs.kept_sources.push(Rc::clone(&last.src));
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

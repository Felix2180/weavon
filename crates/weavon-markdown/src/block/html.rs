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
pub(crate) const MATH_ENVIRONMENTS: &[&str] = &[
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
    "embed", "iframe", "map", "noscript", "object", "progress", "source", "style", "track", "video",
];

/// The block tags of elements that have no content and no closing tag.
pub(super) const VOID_TAGS: &[&str] = &["area", "col", "embed", "hr", "meta", "source", "track"];

/// Block tags that start a raw block but do not end a paragraph.
pub(super) const NON_INTERRUPTING_TAGS: &[&str] =
    &["applet", "area", "audio", "button", "del", "ins", "svg"];

/// Returns the name and the closing flag of an HTML tag at the start of `s`.
#[inline]
pub(super) fn html_tag_name(s: &str) -> Option<(Text, bool)> {
    if !s.starts_with('<') {
        return None;
    }
    html_tag_name_inner(s)
}

fn html_tag_name_inner(s: &str) -> Option<(Text, bool)> {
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

/// Tells whether `s` starts with the name of a block tag that ends a paragraph
/// (even if the tag continues onto later lines).
pub(crate) fn is_block_tag_name(s: &str) -> bool {
    html_tag_name(s).is_some_and(|(name, _)| {
        BLOCK_TAGS.contains(&name.as_str()) && !NON_INTERRUPTING_TAGS.contains(&name.as_str())
    })
}

/// Tells whether `s` starts with a complete tag that ends a paragraph.
pub(crate) fn is_block_tag(s: &str) -> bool {
    is_block_tag_name(s) && html_tag_len(s).is_some()
}

/// Tells whether `s` starts with the name of a block tag that ends a
/// paragraph after text on the same line (even if the tag continues onto
/// later lines).
pub(super) fn is_mid_line_block_tag_name(s: &str) -> bool {
    is_block_tag_name(s)
        && html_tag_name(s).is_some_and(|(name, closing)| {
            !MID_LINE_INLINE_TAGS.contains(&name.as_str()) && !(closing && name == "script")
        })
}

/// Tells whether `s` starts with a block tag that ends a paragraph after
/// text on the same line.
pub(super) fn is_mid_line_block_tag(s: &str) -> bool {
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
        let mut stack: Vec<Frame> = Vec::new();
        let mut fence: Option<(char, usize)> = None;
        let fences_rc = Rc::clone(tokens.ensure_fences());
        let index_rc = Rc::clone(tokens.ensure_index());
        let mut no_fence_closer = fences_rc.borrow_mut();
        let mut index = index_rc.borrow_mut();
        let off = tokens.offset;
        let view = View { lines, at: off };
        let local = |(line, byte): Pos| (line - off, byte);
        let mut literal_until: Option<Literal> = None;
        let mut code_may_start = false;
        // The last line with four spaces or more. The indentation inside a
        // container differs, so an element that opens before such a line
        // has an answer only for this scan.
        let mut last_indented = 0;
        // A block can start at the line: the line before it is blank or
        // holds only a tag of the element.
        let mut block_start = true;
        let interrupting =
            self.ext(Extension::MarkdownInHtmlBlocks) || self.ext(Extension::MarkdownAttribute);
        // The end of the list item or the block quote of the line.
        let mut container: Option<usize> = None;
        // The container is a block quote. The parse reads its lines without
        // the markers, so the answers of the scan there do not go into the
        // memos of the parse (oracle: with `markdown_attribute`, `<div>`,
        // `> <section>`, `> <p`, `> title="</section>">` holds the closer in
        // the value).
        let mut quoted = false;
        let mut quote_ends = RawEnds::default();
        // The last search for the end of a CDATA section: its start, the
        // element around it, and its answer.
        let mut cdata: Option<(Pos, Text, std::result::Result<Pos, usize>)> = None;
        // Earliest position from which no `>` appears before the stored line
        // bound, so repeated unclosed `</name` tags never rescan.
        let mut no_close_gt: Option<(Pos, usize)> = None;
        for (j, line) in lines.iter().enumerate() {
            let t = line.t();
            // The loop over the bytes below counts its own steps.
            crate::step(1);
            let mut i = 0;
            let starts_block = std::mem::replace(&mut block_start, line.is_blank());
            // The elements of a container end with it.
            let container_ended = container.is_some_and(|end| end <= j);
            if container_ended {
                container = None;
                while let Some(frame) = stack.pop_if(|f| f.until <= j) {
                    let open = frame.open;
                    if frame.name == self.name
                        && !frame.quoted
                        && (open.0 == 0 || last_indented <= open.0)
                    {
                        found(open, None, frame.until - open.0);
                    }
                }
            }
            if j > 0 && line.indent() >= 4 {
                last_indented = j;
            }
            let indent = stack.last().map_or(self.content_indent, |f| f.indent);
            let code_line = (code_may_start || self.first_line == Some(j))
                && !line.is_blank()
                && line.indent() >= 4 + indent;
            code_may_start = j > 0 && (line.is_blank() || code_line);
            let mut bare_open = false;
            // A raw block ends the line: an indented line can follow as code.
            let mut code_after = false;
            if code_line && fence.is_none() && literal_until.is_none() {
                continue;
            }
            // Only spaces precede position `i` since the start of the line
            // or since the end of a block: `Some` tells whether a block that
            // a paragraph does not end can start there.
            let mut block_lead = Some(starts_block || j == 0);
            let mut comment_run = false;
            let mut tag_ended = false;
            if let Some(((end_line, end_byte), end_kind)) = literal_until {
                if j < end_line {
                    continue;
                }
                literal_until = None;
                i = end_byte;
                match end_kind {
                    LiteralEnd::Inline => {
                        block_lead = None;
                    }
                    LiteralEnd::Tag { raw, eats_space } => {
                        let tail = t.get(end_byte..).unwrap_or("");
                        if !eats_space && !blank(tail) && super::indent(tail) >= 4 {
                            code_after = true;
                            i = t.len();
                        } else {
                            block_lead = Some(true);
                            comment_run = eats_space;
                            tag_ended = !eats_space;
                            if blank(tail) {
                                block_start = true;
                                code_after = raw;
                            }
                        }
                    }
                    LiteralEnd::Comment => {
                        block_lead = Some(true);
                        comment_run = true;
                        if t.get(end_byte..).is_some_and(blank) {
                            block_start = true;
                            code_after = true;
                        }
                    }
                }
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
            // The blocks of a list item or a block quote start after its
            // markers.
            let mut container_lead = None;
            if container.is_none()
                && i == 0
                && j > 0
                && (starts_block || container_ended)
                && let Some(kind) = Container::at(parser, t, indent)
            {
                let enclosing = stack.last().map_or(self.name, |f| f.name.as_str());
                container = Some(kind.end(parser, lines, j, enclosing));
                quoted = matches!(kind, Container::Quote);
                container_lead = Some(t.len() - container_content(t).len());
            }
            let scope = container.unwrap_or(usize::MAX);
            let bytes = t.as_bytes();
            // Only tags of the element precede position `i` on the line.
            let mut lead = i == 0;
            while let Some(&b) = bytes.get(i) {
                crate::step(1);
                if container_lead == Some(i) {
                    block_lead = Some(true);
                }
                let at_lead = std::mem::replace(&mut lead, stack.is_empty() && b == b' ');
                let at_block_lead = block_lead;
                let prev_after_tag = std::mem::take(&mut tag_ended);
                // Only spaces follow a raw comment block on this line.
                let mut after_comment = comment_run;
                if b != b' ' {
                    block_lead = None;
                    after_comment = std::mem::take(&mut comment_run);
                }
                if let Some(end) = index.end(view, (off + j, i), self.rules).map(local) {
                    // A comment where a block starts is a raw block: an
                    // indented line after it is code (oracle: `<div>`,
                    // `<!--x-->`, `    </div>`, `</div>` closes at line 4).
                    let raw_comment = at_block_lead == Some(true)
                        && (i <= indent
                            || container_lead == Some(i)
                            || after_comment
                            || prev_after_tag)
                        && t.get(i..).is_some_and(|r| r.starts_with("<!--"));
                    if end.0 > j {
                        literal_until = Some((
                            end,
                            if raw_comment {
                                LiteralEnd::Comment
                            } else {
                                LiteralEnd::Inline
                            },
                        ));
                        break;
                    }
                    i = end.1;
                    if raw_comment {
                        block_start = t.get(i..).is_some_and(blank);
                        code_after = block_start;
                        block_lead = Some(true);
                        comment_run = true;
                    }
                    continue;
                }
                if b == b'\\' {
                    if self.ext(Extension::RawTex)
                        && let Some(end) = raw_tex_block_end(
                            lines,
                            (j, i),
                            scope,
                            at_block_lead == Some(true),
                            if quoted && container.is_some() {
                                &mut quote_ends
                            } else {
                                &mut *raw_ends
                            },
                        )
                    {
                        if end.0 > j {
                            literal_until = Some((
                                end,
                                LiteralEnd::Tag {
                                    raw: false,
                                    eats_space: true,
                                },
                            ));
                            break;
                        }
                        i = end.1;
                        block_start = t.get(end.1..).is_some_and(blank);
                        block_lead = Some(true);
                        comment_run = true;
                        continue;
                    }
                    i += 2;
                    continue;
                }
                if b != b'<' {
                    i += 1;
                    continue;
                }
                let rest = t.get(i..).unwrap_or("");
                if rest.starts_with("<![CDATA[") {
                    let from = (j, i + 9);
                    let enclosing = stack.last().map_or(self.name, |f| f.name.as_str());
                    let end = match &cdata {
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
                            let res = cdata_end(lines, from, enclosing);
                            cdata = Some((from, Text::new(enclosing), res));
                            res
                        }
                    };
                    match end {
                        Ok(end) if end.0 > j => {
                            literal_until = Some((end, LiteralEnd::Inline));
                            break;
                        }
                        Ok(end) => i = end.1,
                        Err(_) => i += 1,
                    }
                    continue;
                }
                let own = self.tag_at(rest).filter(|tag| {
                    (!self.column_one_tags(self.name) || i == 0)
                        && (!self.line_start_tags(self.name)
                            || at_lead
                                && (matches!(tag, Tag::Close) || j == 0 || starts_block || i > 0))
                });
                lead = own.is_some();
                let top_is_own = stack.last().is_none_or(|f| f.name == self.name);
                // In a container, only the tags of its own elements count.
                let top_in_scope = stack.last().is_none_or(|f| f.until == scope);
                // The end of the tag on this line, the end of a block after it.
                let mut after_tag = |i: &mut usize, end: Pos| {
                    *i = end.1;
                    block_start = t.get(end.1..).is_some_and(blank);
                    block_lead = Some(true);
                    tag_ended = true;
                };
                if matches!(own, Some(Tag::Close)) && top_is_own && top_in_scope {
                    let close_end = closing_tag_end_cached(
                        lines,
                        (j, i),
                        self.name.len(),
                        scope,
                        &mut no_close_gt,
                    );
                    if let Some(end) = close_end {
                        if let Some(open) = stack.pop() {
                            if !open.quoted && (open.open.0 == 0 || last_indented <= open.open.0) {
                                found(open.open, Some((j, i)), lines.len() - open.open.0);
                            }
                            if stack.is_empty() {
                                return Some((j, i));
                            }
                        }
                        if end.0 > j {
                            literal_until = Some((
                                end,
                                LiteralEnd::Tag {
                                    raw: true,
                                    eats_space: false,
                                },
                            ));
                            break;
                        }
                        let tail = t.get(end.1..).unwrap_or("");
                        if !blank(tail) && super::indent(tail) >= 4 {
                            code_after = true;
                            break;
                        }
                        code_after = blank(tail);
                        after_tag(&mut i, end);
                        continue;
                    }
                }
                // A closing tag of a nested element ends it.
                if !top_is_own
                    && top_in_scope
                    && let Some(top) = stack.last()
                    && matches!(tag_of(top.name.as_str(), rest), Some(Tag::Close))
                    && let Some(end) = closing_tag_end_cached(
                        lines,
                        (j, i),
                        top.name.len(),
                        scope,
                        &mut no_close_gt,
                    )
                {
                    stack.pop();
                    if end.0 > j {
                        literal_until = Some((
                            end,
                            LiteralEnd::Tag {
                                raw: true,
                                eats_space: false,
                            },
                        ));
                        break;
                    }
                    let tail = t.get(end.1..).unwrap_or("");
                    if !blank(tail) && super::indent(tail) >= 4 {
                        code_after = true;
                        break;
                    }
                    code_after = blank(tail);
                    after_tag(&mut i, end);
                    continue;
                }
                // A tag ends in its list item or block quote: the parse reads
                // the lines of the container apart (oracle: `<div>`,
                // `- <section x="`, `</div>` closes the div at line 3).
                let tag_end = index
                    .tag_end(view, (off + j, i))
                    .map(local)
                    .filter(|end| end.0 < scope);
                // A block tag that can also be inline (such as `</script>`,
                // `<video>`, or `<del>`) starts a raw block only where no
                // leading space precedes it; other block tags also interrupt
                // text, including when the tag spans multiple lines.
                let block_tag_place = if is_mid_line_block_tag_name(rest) {
                    at_block_lead == Some(true) || interrupting
                } else {
                    at_block_lead == Some(true)
                        && (i <= indent
                            || container_lead == Some(i)
                            || after_comment
                            || prev_after_tag)
                };
                // An opening tag of a block element that starts a block here.
                let nested = match html_tag_name(rest) {
                    Some((name, false)) if name == self.name => {
                        matches!(own, Some(Tag::Open)).then_some(name)
                    }
                    Some((name, false)) => (block_tag_place
                        && (!self.column_one_tags(&name) || i == 0))
                        .then_some(name),
                    _ => None,
                };
                let Some(name) = nested else {
                    // An unmatched closing block tag (such as an orphan
                    // `</section>`, `</pre>`, or `</p>`) is a raw block tag:
                    // an indented line or comment (even after spaces) after it
                    // starts a block (oracle: `<div>`, `</section> <!--x-->`,
                    // `    </div>`, `</div>` puts `</div>` in a code block).
                    let orphan_block_close = self.ext(Extension::RawHtml)
                        && block_tag_place
                        && html_tag_name(rest).is_some_and(|(n, closing)| {
                            closing && BLOCK_TAGS.contains(&n.as_str())
                        });
                    match tag_end {
                        Some(end) if orphan_block_close && end.0 > j => {
                            literal_until = Some((
                                end,
                                LiteralEnd::Tag {
                                    raw: true,
                                    eats_space: true,
                                },
                            ));
                            break;
                        }
                        Some(end) if orphan_block_close => {
                            code_after = t.get(end.1..).is_some_and(blank);
                            after_tag(&mut i, end);
                            comment_run = true;
                        }
                        Some(end) if end.0 > j => {
                            literal_until = Some((end, LiteralEnd::Inline));
                            break;
                        }
                        Some(end) => i = end.1,
                        None => i += 1,
                    }
                    continue;
                };
                // Only a complete tag that the block parser accepts starts a
                // block (oracle: `<section` or `<section !>` on a line is
                // text).
                let Some(body) = tag_end else {
                    i += 1;
                    continue;
                };
                let tag_text = if body.0 > j {
                    let mut text = rest.to_owned();
                    for l in lines.get(j + 1..=body.0).unwrap_or(&[]) {
                        text.push('\n');
                        text.push_str(l.t());
                    }
                    let cut = text.len() - lines.get(body.0).map_or(0, |l| l.t().len()) + body.1;
                    text.truncate(cut);
                    crate::step(text.len());
                    std::borrow::Cow::Owned(text)
                } else {
                    std::borrow::Cow::Borrowed(t.get(i..body.1).unwrap_or(""))
                };
                if html_tag_len(&tag_text) != Some(tag_text.len()) {
                    i += 1;
                    continue;
                }
                let inside = stack
                    .last()
                    .map_or(self.markdown_inside, |f| f.markdown_inside);
                let kind = if stack.is_empty() {
                    // The tag of the element itself.
                    Some(Nested::Element {
                        native_div: false,
                        markdown_inside: self.markdown_inside,
                    })
                } else {
                    self.nested(&name, &tag_text, inside)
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
                        let bound = scope.min(lines.len());
                        let ends = if quoted && container.is_some() {
                            &mut quote_ends
                        } else {
                            &mut *raw_ends
                        };
                        raw_end = ends.end(lines.get(..bound).unwrap_or(&[]), (j, i), body, &name);
                        if raw_end.is_some() {
                            kind
                        } else if is_verbatim(&name)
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
                        if !stack.is_empty() && stack.len() >= self.depth_left =>
                    {
                        Some(Nested::Tag { raw: false })
                    }
                    kind => kind,
                };
                // A tag of a block precedes the rest of the line.
                lead = kind.is_some();
                match kind {
                    Some(Nested::Element {
                        native_div,
                        markdown_inside,
                    }) => {
                        let is_div = name == "div" && self.ext(Extension::NativeDivs);
                        bare_open = is_div && body.0 == j && t.get(body.1..).is_some_and(blank);
                        let indent = if stack.is_empty() {
                            self.content_indent
                        } else if native_div {
                            0
                        } else {
                            lines
                                .get(body.0)
                                .and_then(|l| l.t().get(body.1..))
                                .filter(|rest| blank(rest))
                                .and_then(|_| lines.get(body.0 + 1))
                                .filter(|l| !l.is_blank())
                                .map_or(0, Ln::indent)
                        };
                        stack.push(Frame {
                            open: (j, i),
                            name: name.clone(),
                            indent,
                            markdown_inside,
                            until: scope,
                            quoted: quoted && container.is_some(),
                        });
                        #[cfg(test)]
                        MOST_FRAMES.with(|m| m.set(m.get().max(stack.len())));
                        if body.0 > j {
                            // As on one line, the content of an element that
                            // is not a native div starts after the spaces
                            // that follow its tag (oracle: `<section`, `>
                            // </script>`, `    </section>` makes a code
                            // block).
                            literal_until = Some((
                                body,
                                LiteralEnd::Tag {
                                    raw: false,
                                    eats_space: !is_div,
                                },
                            ));
                            break;
                        }
                        let tail = t.get(body.1..).unwrap_or("");
                        if is_div && !blank(tail) && super::indent(tail) >= 4 {
                            // The content of a native div starts with the
                            // spaces after its tag, so four of them start a
                            // code block (oracle: `<div>    x`, `    </div>`
                            // holds the closer in the code).
                            code_after = true;
                            break;
                        }
                        after_tag(&mut i, body);
                        // The content of another element starts after the
                        // spaces that follow its tag (oracle: `<section>
                        // </script>`, `    </section>` makes a code block).
                        comment_run = !is_div;
                    }
                    Some(Nested::Raw) => match raw_end {
                        Some(end) if end.0 > j => {
                            literal_until = Some((
                                end,
                                LiteralEnd::Tag {
                                    raw: true,
                                    eats_space: !is_verbatim(&name),
                                },
                            ));
                            break;
                        }
                        Some(end) => {
                            let eats_space = !is_verbatim(&name);
                            let tail = t.get(end.1..).unwrap_or("");
                            if !eats_space && !blank(tail) && super::indent(tail) >= 4 {
                                code_after = true;
                                break;
                            }
                            code_after = blank(tail);
                            after_tag(&mut i, end);
                            if eats_space {
                                comment_run = true;
                            }
                        }
                        None => i += 1,
                    },
                    Some(Nested::Tag { raw }) => {
                        let eats_space = !is_verbatim(&name);
                        if body.0 > j {
                            literal_until = Some((body, LiteralEnd::Tag { raw, eats_space }));
                            break;
                        }
                        let tail = t.get(body.1..).unwrap_or("");
                        if !eats_space && !blank(tail) && super::indent(tail) >= 4 {
                            code_after = true;
                            break;
                        }
                        code_after = raw && blank(tail);
                        after_tag(&mut i, body);
                        if eats_space {
                            comment_run = true;
                        }
                    }
                    None => {
                        if body.0 > j {
                            literal_until = Some((body, LiteralEnd::Inline));
                            break;
                        }
                        i = body.1;
                    }
                }
            }
            if stack.is_empty() {
                return None;
            }
            code_may_start |= bare_open || code_after;
        }
        for frame in stack {
            let open = frame.open;
            if frame.name == self.name && !frame.quoted && (open.0 == 0 || last_indented <= open.0)
            {
                found(open, None, lines.len() - open.0);
            }
        }
        None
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
    let (rel_line, col, _) = super::code::raw_tex_commands(rest, after, raw_ends)?;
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
                        && tex_block_at(text, i, &mut environment_ends, &mut environments)
                    {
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
                let mut raw_ends = std::mem::take(&mut self.raw_ends);
                let found = scan.run(
                    self,
                    lines,
                    &mut tokens,
                    &mut raw_ends,
                    |open, close, rest| results.push((open, close, rest)),
                );
                self.raw_ends = raw_ends;
                for ((open, open_pos), close, rest) in results {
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
                    self.html_close.insert(k, (value, rest));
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

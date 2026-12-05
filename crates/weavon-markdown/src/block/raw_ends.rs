//! The closing tags of raw HTML elements, found in place in the lines.
//!
//! The closer scan of an element with Markdown content and the block parser
//! both ask for the end of a raw element. One search from an opening tag
//! also finds the end of each opening tag of the same element that it
//! passes, and a memo keeps these answers. A later question about one of
//! these tags reads no text again, so the work for all the raw elements of
//! a text stays linear in its size.

use super::*;
use std::collections::BTreeMap;

/// A position in a slice of lines: the line index and the byte position in
/// the text of that line.
pub(super) type Pos = (usize, usize);

/// The end of a raw element that a search found.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum RawEnd {
    /// The end of the closing tag: the line distance from the opening tag,
    /// the `Ln::src_id` of that line, and the byte position in its shared
    /// text.
    At(usize, usize, usize),
    /// No closing tag in the given number of lines from the line of the
    /// opening tag.
    Missing(usize),
}

/// The answers of the raw element searches, keyed by the `Ln::src_id` of
/// the line of the opening tag, the position of the tag in that shared
/// text, and the element name.
#[derive(Default)]
pub(crate) struct RawEnds {
    ends: HashMap<(usize, usize, Text), RawEnd>,
    /// The texts that the keys name, so that no later text reuses a name.
    kept: Vec<Rc<str>>,
    /// The TeX environment markers of the slices of lines that the searches
    /// read, by the address of the first line. The slices do not overlap
    /// in memory.
    tex_indexes: BTreeMap<usize, Rc<TexIndex>>,
}

/// A `\begin{name}` or an `\end{name}` in a line.
#[derive(Clone, Debug)]
struct TexMark {
    /// The index of the line in the indexed slice.
    line: usize,
    /// The position of the backslash in the shared text of the line.
    at: usize,
    /// The marker is a `\begin`.
    begin: bool,
    name: Text,
}

/// Where a TeX marker is for one search.
enum Place {
    /// After the last line of the search.
    Past,
    /// In a TeX comment, or before the text of its line.
    Hidden,
    /// At this line and byte position of the lines of the search.
    At(Pos),
}

/// The TeX environment markers of a slice of lines, in order, and the
/// positions of the `%` signs that start a TeX comment. A search in a part
/// of the slice uses the index of the slice too, so the searches from the
/// lines that the block parser reads one after the other build one index.
struct TexIndex {
    /// The address of the first line of the slice and its number of lines.
    base: usize,
    len: usize,
    /// For each line: its shared text, the address of its end and the start
    /// of the text that the index read. The index keeps the texts alive, so
    /// no other line gets the same name.
    names: Vec<(Rc<str>, usize, usize)>,
    marks: Vec<TexMark>,
    /// The indices in `marks` of the markers of each name.
    by_name: HashMap<Text, Vec<usize>>,
    /// The lines of the `\end` markers of each name, in order.
    end_lines: HashMap<Text, Vec<usize>>,
    /// For each line with a comment sign: the positions of these signs in
    /// the shared text of the line, in order.
    comments: HashMap<usize, Vec<usize>>,
    /// For each line, and after the last one: the `group_delta` of the
    /// lines before it, in sum.
    group_sums: Vec<i64>,
    /// The same for the bytes of the lines, each with a line break.
    byte_sums: Vec<usize>,
    /// For each line, and after the last one: the first blank line at or
    /// after it, or the number of lines.
    next_blank: Vec<usize>,
    /// The values `group_sums[k + 1]` for each line `k`.
    group_mins: MinTree,
}

/// The lowest values of the ranges of a list of numbers, to find the first
/// number at or below a bound in a range in logarithmic time.
struct MinTree {
    size: usize,
    mins: Vec<i64>,
}

impl MinTree {
    fn new(values: &[i64]) -> Self {
        let size = values.len().next_power_of_two();
        let mut mins = vec![i64::MAX; 2 * size];
        for (k, &v) in values.iter().enumerate() {
            if let Some(slot) = mins.get_mut(size + k) {
                *slot = v;
            }
        }
        for k in (1..size).rev() {
            mins[k] = mins[2 * k].min(mins[2 * k + 1]);
        }
        MinTree { size, mins }
    }

    /// Returns the first index in `from..to` whose number is at most
    /// `bound`.
    fn first_at_most(&self, from: usize, to: usize, bound: i64) -> Option<usize> {
        self.search(1, 0, self.size, from, to, bound)
    }

    fn search(
        &self,
        node: usize,
        lo: usize,
        hi: usize,
        from: usize,
        to: usize,
        bound: i64,
    ) -> Option<usize> {
        crate::step(1);
        if hi <= from || to <= lo || self.mins.get(node).is_none_or(|&m| m > bound) {
            return None;
        }
        if hi - lo == 1 {
            return Some(lo);
        }
        let mid = lo + (hi - lo) / 2;
        self.search(2 * node, lo, mid, from, to, bound)
            .or_else(|| self.search(2 * node + 1, mid, hi, from, to, bound))
    }
}

/// Returns the openers minus the closers of TeX groups, `{` and `[`, in
/// `t` up to its TeX comment. A backslash escapes the next character.
pub(super) fn group_delta(t: &str) -> i64 {
    let bytes = t.as_bytes();
    crate::step(bytes.len());
    let mut delta = 0;
    let mut k = 0;
    while let Some(&b) = bytes.get(k) {
        match b {
            b'\\' => k += 1,
            b'%' => break,
            b'{' | b'[' => delta += 1,
            b'}' | b']' => delta -= 1,
            _ => {}
        }
        k += 1;
    }
    delta
}

/// Returns the address of the end of the text of `line`.
fn end_address(line: &Ln) -> usize {
    let t = line.t();
    t.as_ptr() as usize + t.len()
}

impl TexIndex {
    fn build(lines: &[Ln]) -> Self {
        let mut marks = Vec::new();
        let mut by_name: HashMap<Text, Vec<usize>> = HashMap::new();
        let mut end_lines: HashMap<Text, Vec<usize>> = HashMap::new();
        let mut comments: HashMap<usize, Vec<usize>> = HashMap::new();
        let mut names = Vec::with_capacity(lines.len());
        let mut group_sums = vec![0];
        let mut byte_sums = vec![0];
        for (j, line) in lines.iter().enumerate() {
            let t = line.t();
            crate::step(t.len().max(1));
            let off = line.off.get();
            group_sums.push(group_sums.last().copied().unwrap_or(0) + group_delta(t));
            byte_sums.push(byte_sums.last().copied().unwrap_or(0) + t.len() + 1);
            names.push((Rc::clone(&line.src), end_address(line), off));
            for item in tex_items(t, 0) {
                match item {
                    TexItem::Comment(k) => comments.entry(j).or_default().push(off + k),
                    TexItem::Mark { at, begin, name } => {
                        let name = Text::new(name);
                        by_name.entry(name.clone()).or_default().push(marks.len());
                        if !begin {
                            end_lines.entry(name.clone()).or_default().push(j);
                        }
                        marks.push(TexMark {
                            line: j,
                            at: off + at,
                            begin,
                            name,
                        });
                    }
                }
            }
        }
        let mut next_blank = vec![lines.len(); lines.len() + 1];
        for (j, line) in lines.iter().enumerate().rev() {
            next_blank[j] = if line.is_blank() {
                j
            } else {
                next_blank[j + 1]
            };
        }
        let group_mins = MinTree::new(group_sums.get(1..).unwrap_or(&[]));
        TexIndex {
            group_sums,
            byte_sums,
            next_blank,
            group_mins,
            base: lines.as_ptr() as usize,
            len: lines.len(),
            names,
            marks,
            by_name,
            end_lines,
            comments,
        }
    }

    /// Returns the index in the slice of the first line of `lines`, when
    /// `lines` is a part of the slice and the index read all of their text.
    fn shift_of(&self, lines: &[Ln]) -> Option<usize> {
        let size = std::mem::size_of::<Ln>();
        let gap = (lines.as_ptr() as usize).checked_sub(self.base)?;
        if size == 0 || gap % size != 0 {
            return None;
        }
        let shift = gap / size;
        let last = lines.len().checked_sub(1)?;
        if shift + last >= self.len {
            return None;
        }
        let same = |k: usize| {
            let line = lines.get(k)?;
            let (src, end, off) = self.names.get(shift + k)?;
            (Rc::as_ptr(src).cast::<u8>() as usize == line.src_id()
                && *end == end_address(line)
                && line.off.get() >= *off)
                .then_some(())
        };
        same(0)?;
        same(last)?;
        Some(shift)
    }

    /// Returns the position of the first comment sign of line `line` at or
    /// after the position `from` of its shared text, or `usize::MAX`.
    fn comment_after(&self, line: usize, from: usize) -> usize {
        self.comments.get(&line).map_or(usize::MAX, |signs| {
            let k = signs.partition_point(|&p| p < from);
            signs.get(k).copied().unwrap_or(usize::MAX)
        })
    }

    /// Returns the index of the first marker at or after the position `at`
    /// of the shared text of line `line` of the slice.
    fn first_mark(&self, line: usize, at: usize) -> usize {
        self.marks.partition_point(|m| (m.line, m.at) < (line, at))
    }

    /// Tells where the marker `m` is for a search in `scoped`, whose first
    /// line is line `shift` of the slice, from the opening marker on line
    /// `open_line` of `scoped`. Only a comment sign in the text of the line
    /// now counts, and on the line of the opening marker only a sign after
    /// it, as the text before it is not TeX.
    fn place(
        &self,
        m: &TexMark,
        scoped: &[Ln],
        shift: usize,
        open_line: usize,
        open_comment: usize,
    ) -> Place {
        let Some(line) = m.line.checked_sub(shift).and_then(|l| scoped.get(l)) else {
            return Place::Past;
        };
        let l = m.line - shift;
        let Some(byte) = m.at.checked_sub(line.off.get()) else {
            return Place::Hidden;
        };
        let comment = if l == open_line {
            open_comment
        } else {
            self.comment_after(m.line, line.off.get())
        };
        if m.at >= comment {
            Place::Hidden
        } else {
            Place::At((l, byte))
        }
    }
}

/// The environments whose content Pandoc reads as blocks: a TeX environment
/// in it must end in it, and an `\end` of another environment makes the
/// environment text (oracle: `\begin{center}`, `\begin{quote}`,
/// `\end{center}` is a paragraph). The content of another environment is
/// raw TeX up to its own end (oracle: `\begin{center}`, `\begin{foo}`,
/// `\end{quote}`, `\end{foo}`, `\end{center}` is one raw block).
const CHECKED_ENVIRONMENTS: &[&str] = &[
    "abstract",
    "alltt",
    "center",
    "document",
    "figure",
    "figure*",
    "letter",
    "minipage",
    "obeylines",
    "otherlanguage",
    "proof",
    "quotation",
    "quote",
    "sloppypar",
    "table",
    "verse",
];

/// Tells whether the content of the environment `name`, which starts with
/// `after`, must hold only whole environments. A marker right after the
/// opening marker turns the check off (oracle: `\begin{center}\begin{quote}`,
/// `\end{center}` is one raw block, but not with a space after
/// `\begin{center}`).
pub(crate) fn checks_nesting(name: &str, after: &str) -> bool {
    CHECKED_ENVIRONMENTS.binary_search(&name).is_ok()
        && !(after.starts_with("\\begin{") || after.starts_with("\\end{"))
}

/// The TeX environments of a text that is not in lines, such as the text
/// of a paragraph.
pub(crate) struct TexText {
    lines: Vec<Ln>,
    /// The position of each line in the text.
    starts: Vec<usize>,
    ends: RawEnds,
}

impl TexText {
    pub(crate) fn new(text: &str) -> Self {
        let mut starts = Vec::new();
        let mut at = 0;
        let lines = text
            .split('\n')
            .map(|t| {
                starts.push(at);
                at += t.len() + 1;
                Ln::new(t, 0)
            })
            .collect();
        TexText {
            lines,
            starts,
            ends: RawEnds::default(),
        }
    }

    /// Returns the end of the environment `name` whose `\begin` is at byte
    /// `at` of the text: the byte after its `\end{name}`.
    pub(crate) fn env_end(&mut self, at: usize, name: &str) -> Option<usize> {
        let line = self.starts.partition_point(|&s| s <= at).checked_sub(1)?;
        let open = (line, at - self.starts.get(line)?);
        let end = self
            .ends
            .tex_env_end(&self.lines, self.lines.len(), open, name)?;
        Some(self.starts.get(end.0)? + end.1)
    }
}

/// An environment marker or a comment sign in a line of TeX.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum TexItem<'t> {
    /// A `\begin{name}` (`begin`) or an `\end{name}` at byte `at`.
    Mark {
        at: usize,
        begin: bool,
        name: &'t str,
    },
    /// A `%` that starts a comment: no odd run of backslashes escapes it.
    Comment(usize),
}

/// Returns the environment markers and the comment signs of `t` from byte
/// `from`, in order. The text after a comment sign is a part of the
/// comment, but its markers are in the list too, so that a reader that
/// starts after a sign in Markdown text still finds them. A backslash
/// escapes the next character, so `\%` is no comment, but `\\%` is.
pub(super) fn tex_items(t: &str, from: usize) -> impl Iterator<Item = TexItem<'_>> {
    let bytes = t.as_bytes();
    let mut i = from;
    std::iter::from_fn(move || {
        while let Some(&b) = bytes.get(i) {
            match b {
                b'%' => {
                    i += 1;
                    return Some(TexItem::Comment(i - 1));
                }
                b'\\' => {
                    let rest = t.get(i..).unwrap_or("");
                    for (prefix, begin) in [("\\begin{", true), ("\\end{", false)] {
                        let Some(after) = rest.strip_prefix(prefix) else {
                            continue;
                        };
                        let Some(close) = after.find('}') else {
                            continue;
                        };
                        let name = after.get(..close).unwrap_or("");
                        if name.is_empty() || name.contains(['{', '\\']) {
                            continue;
                        }
                        let at = i;
                        i += prefix.len() + close + 1;
                        return Some(TexItem::Mark { at, begin, name });
                    }
                    // A backslash escapes the next byte. The byte after it
                    // is ASCII or the start of a character that holds no
                    // `%` and no backslash.
                    i += 2;
                }
                _ => i += 1,
            }
        }
        None
    })
}

/// Tells whether the element `name` holds verbatim text: its first closing
/// tag ends it, and no other tag nests in it.
pub(super) fn is_verbatim(name: &str) -> bool {
    matches!(name, "pre" | "script" | "style" | "textarea")
}

/// Returns the text of `lines` at `p`, or `None` after the last line.
fn rest_at(lines: &[Ln], p: Pos) -> Option<&str> {
    lines.get(p.0).map(|l| l.t().get(p.1..).unwrap_or(""))
}

/// Returns the position after `p` and the character there. A line break
/// between two lines counts as one character.
fn next_char(lines: &[Ln], p: Pos) -> Option<(char, Pos)> {
    let t = lines.get(p.0)?.t();
    match t.get(p.1..).and_then(|r| r.chars().next()) {
        Some(c) => Some((c, (p.0, p.1 + c.len_utf8()))),
        None if p.0 + 1 < lines.len() => Some(('\n', (p.0 + 1, 0))),
        None => None,
    }
}

/// Advances past whitespace characters (including newlines between lines).
fn skip_ws(lines: &[Ln], mut p: Pos) -> Pos {
    while let Some((c, next)) = next_char(lines, p) {
        if !c.is_whitespace() {
            break;
        }
        crate::step(1);
        p = next;
    }
    p
}

/// Returns the end of the tag that starts at `p` (at its `<`), using the same
/// attribute grammar as `html_tag_len` across lines. The error tells whether a
/// quoted attribute value has no end (so it holds the rest of the lines) and
/// gives the position where the search stopped.
pub(super) fn tag_end_in(lines: &[Ln], p: Pos) -> std::result::Result<Pos, (bool, Pos)> {
    let Some(rest) = rest_at(lines, p) else {
        return Err((false, p));
    };
    if html_tag_name(rest).is_none() {
        return Err((false, p));
    }
    let after_lt = rest.strip_prefix('<').unwrap_or("");
    let (closing, body) = match after_lt.strip_prefix('/') {
        Some(b) => (true, b),
        None => (false, after_lt),
    };
    let name_end = body
        .char_indices()
        .take_while(|(_, c)| c.is_alphanumeric() || matches!(c, '-' | ':' | '_'))
        .last()
        .map_or(0, |(i, c)| i + c.len_utf8());
    let mut at = (p.0, p.1 + 1 + usize::from(closing) + name_end);
    loop {
        at = skip_ws(lines, at);
        let Some((c, next)) = next_char(lines, at) else {
            return Err((false, at));
        };
        crate::step(1);
        if c == '>' {
            return Ok(next);
        }
        if c == '/'
            && let Some(('>', after)) = next_char(lines, next)
        {
            crate::step(1);
            return Ok(after);
        }
        if !(c.is_alphabetic() || c == '_') {
            return Err((false, at));
        }
        at = next;
        while let Some((ch, n)) = next_char(lines, at) {
            if !(ch.is_alphanumeric() || matches!(ch, '-' | ':' | '_' | '.')) {
                break;
            }
            crate::step(1);
            at = n;
        }
        let after = skip_ws(lines, at);
        if let Some(('=', after_eq)) = next_char(lines, after) {
            crate::step(1);
            let val_pos = skip_ws(lines, after_eq);
            let Some((vc, vnext)) = next_char(lines, val_pos) else {
                return Err((false, val_pos));
            };
            if vc == '"' || vc == '\'' {
                let mut qpos = vnext;
                loop {
                    let Some((qc, qnext)) = next_char(lines, qpos) else {
                        return Err((true, qpos));
                    };
                    crate::step(1);
                    if qc == vc {
                        at = qnext;
                        break;
                    }
                    qpos = qnext;
                }
            } else if !vc.is_whitespace() && !matches!(vc, '<' | '>') {
                at = vnext;
                while let Some((uc, unext)) = next_char(lines, at) {
                    if uc.is_whitespace() || matches!(uc, '<' | '>') {
                        break;
                    }
                    crate::step(1);
                    at = unext;
                }
            } else {
                return Err((false, val_pos));
            }
        } else {
            at = after;
        }
    }
}

/// Returns the position after the first `>` at or after `p`, or the end of
/// the last line.
fn after_gt(lines: &[Ln], mut p: Pos) -> Pos {
    while let Some(t) = rest_at(lines, p) {
        crate::step(1);
        if let Some(k) = t.find('>') {
            return (p.0, p.1 + k + 1);
        }
        if p.0 + 1 == lines.len() {
            return (p.0, p.1 + t.len());
        }
        p = (p.0 + 1, 0);
    }
    p
}

/// Returns the position after the first `marker` at or after `p`.
fn marker_end(lines: &[Ln], mut p: Pos, marker: &str) -> Option<Pos> {
    loop {
        let t = rest_at(lines, p)?;
        crate::step(t.len().max(1));
        if let Some(k) = t.find(marker) {
            return Some((p.0, p.1 + k + marker.len()));
        }
        p = (p.0 + 1, 0);
    }
}

/// Tells whether `s` starts with a tag of the element `name`, and whether
/// it is a closing tag.
fn element_tag(s: &str, name: &str) -> Option<bool> {
    html_tag_name(s)
        .filter(|(found, _)| found.as_str() == name)
        .map(|(_, closing)| closing)
}

impl RawEnds {
    /// Returns the end of the raw element `name` whose opening tag starts
    /// at `open` in `lines` and ends at `body`: the position after its
    /// closing tag. The search reads only `lines`, so a slice that ends
    /// early gives no end past it.
    pub(super) fn end(&mut self, lines: &[Ln], open: Pos, body: Pos, name: &str) -> Option<Pos> {
        let line = lines.get(open.0)?;
        let key = (line.src_id(), line.off.get() + open.1, Text::new(name));
        let known = match self.ends.get(&key) {
            Some(RawEnd::At(distance, src, position)) => {
                let index = open.0 + distance;
                match lines.get(index) {
                    None => Some(None),
                    Some(l) if l.src_id() == *src => position
                        .checked_sub(l.off.get())
                        .map(|byte| Some((index, byte))),
                    Some(_) => None,
                }
            }
            Some(RawEnd::Missing(n)) => (lines.len() - open.0 <= *n).then_some(None),
            None => None,
        };
        #[cfg(test)]
        if let Some(known) = known {
            crate::check_cache(&known, || {
                RawEnds::default().search(lines, open, body, name)
            });
        }
        if let Some(known) = known {
            return known;
        }
        self.search(lines, open, body, name)
    }

    /// Searches the end of the raw element, as `end` does, and keeps the
    /// answer for each opening tag of the element that the search passes.
    fn search(&mut self, lines: &[Ln], open: Pos, body: Pos, name: &str) -> Option<Pos> {
        let verbatim = is_verbatim(name);
        // The opening tags of the element that are open, innermost last.
        let mut stack = vec![open];
        let mut at = body;
        let found = loop {
            let Some(t) = rest_at(lines, at) else {
                break None;
            };
            crate::step(1);
            let Some(k) = t.find('<') else {
                if at.0 + 1 == lines.len() {
                    break None;
                }
                crate::step(t.len());
                at = (at.0 + 1, 0);
                continue;
            };
            crate::step(k);
            at.1 += k;
            let rest = t.get(k..).unwrap_or("");
            match element_tag(rest, name) {
                Some(true) if verbatim => break Some(after_gt(lines, at)),
                Some(true) => {
                    let end = after_gt(lines, at);
                    let Some(top) = stack.pop() else {
                        break None;
                    };
                    if stack.is_empty() {
                        break Some(end);
                    }
                    self.keep(lines, top, Some(end));
                    at = end;
                }
                Some(false) if !verbatim => match tag_end_in(lines, at) {
                    Ok(end) => {
                        // A self-closing tag holds nothing.
                        let tag_text_ends_open = lines
                            .get(end.0)
                            .and_then(|l| l.t().get(..end.1))
                            .is_none_or(|t| !t.ends_with("/>"));
                        if tag_text_ends_open {
                            stack.push(at);
                        }
                        at = end;
                    }
                    Err((true, _)) => break None,
                    Err((false, _)) => at.1 += 1,
                },
                // An opening tag in verbatim text has no closer when the
                // element has none.
                Some(false) => {
                    stack.push(at);
                    at.1 += 1;
                }
                // A comment or a CDATA section holds text, except in a
                // script (oracle: `<pre>`, `<![CDATA[ </pre> ]]>`, `</pre>`
                // gives one raw block; `<script>` ends at its first closer).
                _ if name == "script" => at.1 += 1,
                _ if rest.starts_with("<!--") || rest.starts_with("<![CDATA[") => {
                    let (skip, marker) = if rest.starts_with("<!--") {
                        (4, "-->")
                    } else {
                        (9, "]]>")
                    };
                    match marker_end(lines, (at.0, at.1 + skip), marker) {
                        Some(end) => at = end,
                        // A comment or a section with no end holds the rest
                        // of the lines.
                        None => break None,
                    }
                }
                _ if verbatim => at.1 += 1,
                _ if html_tag_name(rest).is_some() => match tag_end_in(lines, at) {
                    Ok(end) => at = end,
                    Err((true, _)) => break None,
                    Err((false, _)) => at.1 += 1,
                },
                _ => at.1 += 1,
            }
        };
        if found.is_none() {
            for p in stack.drain(1..) {
                self.keep(lines, p, None);
            }
        }
        self.keep(lines, open, found);
        found
    }

    /// Returns the end of the raw TeX environment `\begin{name}...\end{name}`
    /// whose opening marker starts at `open` in `lines[..bound]`: the
    /// position after its matching `\end{name}`. Memoized in `self.ends`
    /// under the key `"\<name>"`, or `"\<name>\"` for an environment whose
    /// content `checks_nesting` checks.
    pub(crate) fn tex_env_end(
        &mut self,
        lines: &[Ln],
        bound: usize,
        open: Pos,
        name: &str,
    ) -> Option<Pos> {
        let scoped = lines.get(..bound.min(lines.len())).unwrap_or(&[]);
        let line = scoped.get(open.0)?;
        let after = line
            .t()
            .get(open.1 + "\\begin{}".len() + name.len()..)
            .unwrap_or("");
        let checked = checks_nesting(name, after);
        let mut tag = Text::new("\\");
        tag.push_str(name);
        if checked {
            tag.push('\\');
        }
        let key = (line.src_id(), line.off.get() + open.1, tag.clone());
        let known = match self.ends.get(&key) {
            Some(RawEnd::At(distance, src, position)) => {
                let index = open.0 + distance;
                match scoped.get(index) {
                    None => Some(None),
                    Some(l) if l.src_id() == *src => position
                        .checked_sub(l.off.get())
                        .map(|byte| Some((index, byte))),
                    Some(_) => None,
                }
            }
            Some(RawEnd::Missing(n)) => (scoped.len() - open.0 <= *n).then_some(None),
            None => None,
        };
        #[cfg(test)]
        if let Some(known) = known {
            crate::check_cache(&known, || {
                let mut plain = RawEnds::default();
                if checked {
                    plain.search_checked(lines, bound, open, name, &tag)
                } else {
                    plain.search_tex_env(lines, bound, open, name, &tag)
                }
            });
        }
        if let Some(known) = known {
            return known;
        }
        if checked {
            self.search_checked(lines, bound, open, name, &tag)
        } else {
            self.search_tex_env(lines, bound, open, name, &tag)
        }
    }

    /// Searches the end of the environment, as `tex_env_end` does, with the
    /// marker index of `lines`, and keeps the answer for each `\begin{name}`
    /// that the search passes. The search reads only the markers of `name`,
    /// so the searches for many different names stay linear in total.
    fn search_tex_env(
        &mut self,
        lines: &[Ln],
        bound: usize,
        open: Pos,
        name: &str,
        tag: &Text,
    ) -> Option<Pos> {
        let scoped = lines.get(..bound.min(lines.len())).unwrap_or(&[]);
        let (index, shift) = self.tex_index(lines)?;
        let open_line = scoped.get(open.0)?;
        let body = open_line.off.get() + open.1 + "\\begin{}".len() + name.len();
        // A comment on the line of the opening marker starts after it.
        let open_comment = index.comment_after(open.0 + shift, body);
        let end_len = "\\end{}".len() + name.len();
        let list = index.by_name.get(name).map_or(&[][..], Vec::as_slice);
        let first = list.partition_point(|&k| {
            index
                .marks
                .get(k)
                .is_some_and(|m| (m.line, m.at) < (open.0 + shift, body))
        });
        let mut stack = vec![open];
        let mut found = None;
        for m in list
            .get(first..)
            .unwrap_or(&[])
            .iter()
            .filter_map(|&k| index.marks.get(k))
        {
            crate::step(1);
            let at = match index.place(m, scoped, shift, open.0, open_comment) {
                Place::Past => break,
                Place::Hidden => continue,
                Place::At(at) => at,
            };
            if m.begin {
                stack.push(at);
            } else if let Some(top) = stack.pop() {
                let close_end = (at.0, at.1 + end_len);
                if stack.is_empty() {
                    found = Some(close_end);
                    break;
                }
                self.keep_named(scoped, top, Some(close_end), tag.clone());
            }
        }
        if found.is_none() {
            for p in stack.drain(1..) {
                self.keep_named(scoped, p, None, tag.clone());
            }
        }
        self.keep_named(scoped, open, found, tag.clone());
        found
    }

    /// Searches the end of an environment whose content `checks_nesting`
    /// checks, as `tex_env_end` does. The environments in it whose content
    /// is checked too go on one stack, and the end of another environment
    /// in it is its own end. The search keeps the answer for each opening
    /// marker on the stack, so a later search does not read its markers
    /// again.
    fn search_checked(
        &mut self,
        lines: &[Ln],
        bound: usize,
        open: Pos,
        name: &str,
        tag: &Text,
    ) -> Option<Pos> {
        let scoped = lines.get(..bound.min(lines.len())).unwrap_or(&[]);
        let (index, shift) = self.tex_index(lines)?;
        let open_line = scoped.get(open.0)?;
        let body = open_line.off.get() + open.1 + "\\begin{}".len() + name.len();
        let open_comment = index.comment_after(open.0 + shift, body);
        // The open environments, innermost last, with their memo keys.
        let mut stack: Vec<(Pos, Text, Text)> = vec![(open, Text::new(name), tag.clone())];
        let mut k = index.first_mark(open.0 + shift, body);
        // How the search ends: `Ok` with the end, or `Err` with whether no
        // longer slice of lines can give an end.
        let result = loop {
            crate::step(1);
            let Some(m) = index.marks.get(k) else {
                break Err(false);
            };
            let at = match index.place(m, scoped, shift, open.0, open_comment) {
                Place::Past => break Err(false),
                Place::Hidden => {
                    k += 1;
                    continue;
                }
                Place::At(at) => at,
            };
            if m.begin {
                let after = scoped
                    .get(at.0)
                    .and_then(|l| l.t().get(at.1 + "\\begin{}".len() + m.name.len()..))
                    .unwrap_or("");
                if checks_nesting(&m.name, after) {
                    let mut inner = Text::new("\\");
                    inner.push_str(&m.name);
                    inner.push('\\');
                    stack.push((at, m.name.clone(), inner));
                    k += 1;
                    continue;
                }
                // The content of another environment is raw TeX up to its
                // own end.
                let name = m.name.clone();
                let Some(end) = self.tex_env_end(lines, bound, at, &name) else {
                    break Err(false);
                };
                let Some(end_line) = scoped.get(end.0) else {
                    break Err(false);
                };
                k = index.first_mark(end.0 + shift, end_line.off.get() + end.1);
                continue;
            }
            let Some((top, _, top_tag)) = stack.pop_if(|(_, n, _)| *n == m.name) else {
                // The end of another environment makes the content text.
                break Err(true);
            };
            let close_end = (at.0, at.1 + "\\end{}".len() + m.name.len());
            if stack.is_empty() {
                break Ok(close_end);
            }
            self.keep_named(scoped, top, Some(close_end), top_tag);
            k += 1;
        };
        let found = result.ok();
        if let Err(always) = result {
            for (p, _, frame_tag) in stack.drain(1..) {
                self.keep_missing(scoped, p, always, frame_tag);
            }
            self.keep_missing(scoped, open, always, tag.clone());
        } else {
            self.keep_named(scoped, open, found, tag.clone());
        }
        found
    }

    /// Tells whether a TeX group that is open `depth` levels deep before
    /// line `from` of `lines` closes on a line from there, before a blank
    /// line, a line that starts `max_bytes` bytes or more after the start of
    /// line `from`, and the end of `lines`.
    pub(super) fn group_closes(
        &mut self,
        lines: &[Ln],
        from: usize,
        depth: i64,
        max_bytes: usize,
    ) -> bool {
        let Some((index, shift)) = self.tex_index(lines) else {
            return false;
        };
        let at = shift + from;
        let (Some(&start_sum), Some(&start_bytes), Some(&blank)) = (
            index.group_sums.get(at),
            index.byte_sums.get(at),
            index.next_blank.get(at),
        ) else {
            return false;
        };
        let limit = start_bytes.saturating_add(max_bytes);
        let end = (shift + lines.len())
            .min(blank)
            .min(index.byte_sums.partition_point(|&b| b < limit));
        index
            .group_mins
            .first_at_most(at, end, start_sum - depth)
            .is_some()
    }

    /// Returns the first line at or after line `from` of `lines` with an
    /// `\end{name}`, in a TeX comment or not.
    pub(super) fn first_tex_end(&mut self, lines: &[Ln], from: usize, name: &str) -> Option<usize> {
        let (index, shift) = self.tex_index(lines)?;
        let ends = index.end_lines.get(name)?;
        let line = *ends.get(ends.partition_point(|&j| j < from + shift))?;
        crate::step(1);
        Some(line - shift).filter(|&j| j < lines.len())
    }

    /// Returns the marker index that holds `lines` and the index of their
    /// first line in its slice. A new index replaces the indexes of the
    /// lines that were in the same memory before.
    fn tex_index(&mut self, lines: &[Ln]) -> Option<(Rc<TexIndex>, usize)> {
        if lines.is_empty() {
            return None;
        }
        let start = lines.as_ptr() as usize;
        if let Some((_, index)) = self.tex_indexes.range(..=start).next_back()
            && let Some(shift) = index.shift_of(lines)
        {
            return Some((Rc::clone(index), shift));
        }
        let size = std::mem::size_of::<Ln>().max(1);
        let end = start + lines.len() * size;
        let mut stale: Vec<usize> = self
            .tex_indexes
            .range(start..end)
            .map(|(&b, _)| b)
            .collect();
        if let Some((&b, index)) = self.tex_indexes.range(..start).next_back()
            && b + index.len * size > start
        {
            stale.push(b);
        }
        for b in stale {
            self.tex_indexes.remove(&b);
        }
        let index = Rc::new(TexIndex::build(lines));
        self.tex_indexes.insert(start, Rc::clone(&index));
        Some((index, 0))
    }

    /// Keeps the end `end` of the raw element whose opening tag is at `p`.
    fn keep(&mut self, lines: &[Ln], p: Pos, end: Option<Pos>) {
        let name = rest_at(lines, p)
            .and_then(html_tag_name)
            .map(|(name, _)| name)
            .unwrap_or_default();
        self.keep_named(lines, p, end, name);
    }

    fn keep_named(&mut self, lines: &[Ln], p: Pos, end: Option<Pos>, name: Text) {
        let value = match end.and_then(|(j, byte)| Some((j, byte, lines.get(j)?))) {
            Some((j, byte, l)) => RawEnd::At(j - p.0, l.src_id(), l.off.get() + byte),
            None => RawEnd::Missing(lines.len().saturating_sub(p.0)),
        };
        self.insert_end(lines, p, value, name);
    }

    /// Keeps that the raw element at `p` has no end in `lines`, or in any
    /// longer slice of lines when `always` is set.
    fn keep_missing(&mut self, lines: &[Ln], p: Pos, always: bool, name: Text) {
        let n = if always {
            usize::MAX
        } else {
            lines.len().saturating_sub(p.0)
        };
        self.insert_end(lines, p, RawEnd::Missing(n), name);
    }

    fn insert_end(&mut self, lines: &[Ln], p: Pos, value: RawEnd, name: Text) {
        let Some(line) = lines.get(p.0) else {
            return;
        };
        if self.kept.last().is_none_or(|s| !Rc::ptr_eq(s, &line.src)) {
            self.kept.push(Rc::clone(&line.src));
        }
        if let RawEnd::At(distance, ..) = value
            && let Some(l) = lines.get(p.0 + distance)
            && !Rc::ptr_eq(&l.src, &line.src)
        {
            self.kept.push(Rc::clone(&l.src));
        }
        self.ends
            .insert((line.src_id(), line.off.get() + p.1, name), value);
    }
}

use super::*;

/// One input line after tab expansion, with its 1-based line number.
///
/// A line of a nested container shares the text of the outer line, so that
/// removing a marker or an indentation does not copy the text.
#[derive(Debug, Clone)]
pub(crate) struct Ln {
    pub(super) src: Rc<str>,
    /// The start of the line in `src`. `gobble` moves it in place, so that a
    /// block inside a raw HTML element starts with no copy of its lines.
    pub(super) off: Cell<usize>,
    /// The number of leading spaces. Each level of a nested container asks
    /// for it, so the line keeps it and does not count the spaces again.
    spaces: Cell<usize>,
    /// The line has only spaces and tabs.
    blank: bool,
    /// The input text of the line when it has a tab: code blocks keep the
    /// tabs (`--preserve-tabs`).
    pub(super) raw: Option<Rc<str>>,
    pub n: u32,
}

/// The table parser reads the lines of a container in place.
impl AsRef<str> for Ln {
    fn as_ref(&self) -> &str {
        self.t()
    }
}

impl Ln {
    pub(crate) fn new(t: impl AsRef<str>, n: u32) -> Self {
        let t = t.as_ref();
        crate::step(t.len());
        Ln {
            spaces: Cell::new(indent(t)),
            blank: blank(t),
            src: Rc::from(t),
            off: Cell::new(0),
            raw: None,
            n,
        }
    }

    /// Makes a line from an input line, with its tabs expanded.
    pub(super) fn expanded(line: &str, tab_stop: usize, n: u32) -> Self {
        if !line.contains('\t') {
            return Ln::new(line, n);
        }
        let mut ln = Ln::new(expand_tabs(line, tab_stop), n);
        ln.raw = Some(Rc::from(line));
        ln
    }

    /// Returns the text of the line without up to `cols` columns of
    /// indentation, with the tabs of the input. A tab that the indentation
    /// covers only in part becomes spaces. An indented code line (`indented`)
    /// loses a whole leading tab (oracle probes with `--preserve-tabs`).
    pub(super) fn code_text(&self, cols: usize, tab_stop: usize, indented: bool) -> Cow<'_, str> {
        let t = self.t();
        let Some(raw) = self.raw.as_deref() else {
            return Cow::Borrowed(dedent(t, cols));
        };
        crate::step(raw.len());
        // Find the input position of the start of `t`. A start inside a
        // tab keeps the expanded text.
        let target = self.off.get();
        let (mut at, mut expanded, mut col) = (0, 0, 0);
        for c in raw.chars() {
            if expanded >= target {
                break;
            }
            // A tab becomes spaces: one byte for each column.
            let (width, bytes) = match c {
                '\t' => (tab_stop - col % tab_stop, tab_stop - col % tab_stop),
                _ => (1, c.len_utf8()),
            };
            expanded += bytes;
            col += width;
            at += c.len_utf8();
        }
        if expanded != target {
            return Cow::Borrowed(dedent(t, cols));
        }
        let rest = raw.get(at..).unwrap_or("");
        if indented && let Some(code) = rest.strip_prefix('\t') {
            return Cow::Borrowed(code);
        }
        let (mut left, mut i) = (cols, 0);
        while left > 0 {
            match rest.as_bytes().get(i) {
                Some(b' ') => {
                    left -= 1;
                    col += 1;
                    i += 1;
                }
                Some(b'\t') => {
                    let width = tab_stop - col % tab_stop;
                    if width > left {
                        let after = rest.get(i + 1..).unwrap_or("");
                        return Cow::Owned(format!("{}{after}", " ".repeat(width - left)));
                    }
                    left -= width;
                    col += width;
                    i += 1;
                }
                _ => break,
            }
        }
        Cow::Borrowed(rest.get(i..).unwrap_or(""))
    }

    /// Returns the number of leading spaces.
    pub(super) fn indent(&self) -> usize {
        self.spaces.get()
    }

    /// Moves the start of this line `k` bytes forward, for each reader of it,
    /// and returns the old start for `restore`.
    pub(super) fn skip_to(&self, k: usize) -> (usize, usize) {
        let saved = (self.off.get(), self.spaces.get());
        self.off.set(saved.0 + k);
        self.spaces.set(indent(self.t()));
        saved
    }

    /// Gives this line the start that `skip_to` returned.
    pub(super) fn restore(&self, (off, spaces): (usize, usize)) {
        self.off.set(off);
        self.spaces.set(spaces);
    }

    /// Removes up to `n` leading spaces from this line, for each reader of it.
    pub(super) fn gobble(&self, n: usize) {
        let k = self.spaces.get().min(n);
        self.off.set(self.off.get() + k);
        self.spaces.set(self.spaces.get() - k);
    }

    /// Returns the position of the first character after the leading spaces
    /// in the shared text. `gobble`, `dedent` and `tail` keep it, so it names
    /// the line in a cache.
    pub(super) fn text_start(&self) -> usize {
        self.off.get() + self.spaces.get()
    }

    /// Names the shared text of the line. With `text_start` it names a
    /// position of the input, also for a line that a parse made from the
    /// rest of a line. A cache keeps the text alive, so no later text can
    /// reuse the name.
    pub(super) fn src_id(&self) -> usize {
        Rc::as_ptr(&self.src).cast::<u8>() as usize
    }

    /// Returns true when the line has only spaces and tabs.
    pub(crate) fn is_blank(&self) -> bool {
        self.blank
    }

    /// Makes a line without up to `n` leading spaces. It shares the text.
    pub(super) fn dedent(&self, n: usize) -> Ln {
        let k = self.indent().min(n);
        crate::step(1);
        Ln {
            src: Rc::clone(&self.src),
            off: Cell::new(self.off.get() + k),
            spaces: Cell::new(self.indent() - k),
            blank: self.blank,
            raw: self.raw.clone(),
            n: self.n,
        }
    }

    /// Returns the text of the line.
    pub(crate) fn t(&self) -> &str {
        self.src.get(self.off.get()..).unwrap_or("")
    }

    /// Makes a line from `rest`, which shares the text when it is the end of this line.
    pub(super) fn tail(&self, rest: &str, n: u32) -> Ln {
        let t = self.t();
        let base = t.as_ptr() as usize;
        let start = rest.as_ptr() as usize;
        if start >= base && start + rest.len() == base + t.len() {
            crate::step(1);
            let removed = start - base;
            // Only spaces went away: the counts of this line give the new ones.
            let (spaces, blank) = if removed <= self.indent() {
                (self.indent() - removed, self.blank)
            } else {
                (indent(rest), blank(rest))
            };
            Ln {
                src: Rc::clone(&self.src),
                off: Cell::new(self.off.get() + removed),
                spaces: Cell::new(spaces),
                blank,
                raw: self.raw.clone(),
                n,
            }
        } else {
            Ln::new(rest, n)
        }
    }
}

/// Tells whether `s` ends with a backslash that is not escaped.
pub(crate) fn ends_with_escape(s: &str) -> bool {
    (s.len() - s.trim_end_matches('\\').len()) % 2 == 1
}

/// Removes the characters of `strip` at the end of `s`, but keeps the
/// first removed character when a backslash escapes it: an escaped space
/// is a nonbreaking space and an escaped `#` is text, not a closing hash.
pub(super) fn trim_end_unescaped<'a>(s: &'a str, strip: &[char]) -> &'a str {
    let trimmed = s.trim_end_matches(strip);
    if trimmed.len() < s.len() && ends_with_escape(trimmed) {
        s.get(..trimmed.len() + 1).unwrap_or(trimmed)
    } else {
        trimmed
    }
}

pub(super) fn blank(s: &str) -> bool {
    let rest = s.trim_start_matches([' ', '\t']);
    crate::step(s.len() - rest.len());
    rest.trim_end_matches([' ', '\t']).is_empty()
}

pub(super) fn indent(s: &str) -> usize {
    let spaces = s.len() - s.trim_start_matches(' ').len();
    crate::step(spaces);
    spaces
}

/// Removes up to `n` leading spaces.
pub(super) fn dedent(s: &str, n: usize) -> &str {
    let k = indent(s).min(n);
    s.get(k..).unwrap_or("")
}

pub(crate) fn expand_tabs(line: &str, tab_stop: usize) -> Text {
    if !line.contains('\t') {
        return line.to_string();
    }
    let mut out = Text::new();
    let mut col = 0usize;
    for c in line.chars() {
        if c == '\t' {
            let n = tab_stop - col % tab_stop;
            out.extend(std::iter::repeat_n(' ', n));
            col += n;
        } else {
            out.push(c);
            col += 1;
        }
    }
    out
}

/// The failed searches for a closing fence in one slice of lines. When a
/// search from line `at` for `n` or more fence characters finds no closer,
/// a later search for `n` or more of the same character finds none either.
#[derive(Default)]
pub(super) struct FenceMemo {
    /// For a comment and a processing instruction: the line where the last
    /// search for the line of its end started, and the line that it found.
    pub(super) raw_ends: [Option<(usize, Option<usize>)>; 2],
    /// The same for the end of a TeX environment, by name.
    pub(super) tex_ends: HashMap<Text, (usize, Option<usize>)>,
    pub(super) tokens: Tokens,
}

/// The token index of a slice of lines. The blocks of a container are a
/// part of the slice of the container, so they share its index: a token
/// with no end makes one search to the end of the lines, not one at each
/// level of nesting.
#[derive(Clone, Default)]
pub(super) struct Tokens {
    pub(super) index: Rc<RefCell<TokenIndex>>,
    /// The line of the index that is the first line of the slice.
    pub(super) offset: usize,
    /// The address of the slice, which names it while it is parsed.
    base: usize,
    pub(super) len: usize,
    pub(super) fences: Rc<RefCell<FenceFailures>>,
}

/// Which closing line a fence search looks for: the closer of a fenced
/// code block, or the closer that an HTML closer scan skips to.
#[derive(Clone, Copy)]
pub(super) enum FenceSearch {
    Block,
    Closer,
}

/// The last failed search for a closing fence of each search kind and
/// fence character, in lines of the token index: the opener line, the run
/// length and the end of the lines that the search read. The parts of a
/// slice share it, so that nested containers that each hold the same
/// unclosed fence make one search, not one at each level.
#[derive(Default)]
pub(super) struct FenceFailures([Option<(usize, usize, usize)>; 4]);

impl FenceFailures {
    fn slot(search: FenceSearch, c: char) -> usize {
        2 * usize::from(matches!(search, FenceSearch::Closer)) + usize::from(c == '~')
    }

    /// Tells whether an earlier search proves that no line after `from`
    /// and before `end` closes a fence of `n` characters `c`.
    pub(super) fn covers(
        &self,
        search: FenceSearch,
        c: char,
        from: usize,
        n: usize,
        end: usize,
    ) -> bool {
        self.0
            .get(Self::slot(search, c))
            .copied()
            .flatten()
            .is_some_and(|(line, len, read_to)| from >= line && n >= len && end <= read_to)
    }

    pub(super) fn record(
        &mut self,
        search: FenceSearch,
        c: char,
        from: usize,
        n: usize,
        end: usize,
    ) {
        if let Some(slot) = self.0.get_mut(Self::slot(search, c))
            && slot.is_none_or(|(_, len, read_to)| n <= len && end >= read_to)
        {
            *slot = Some((from, n, end));
        }
    }
}

impl Tokens {
    /// Returns the last line of `all`, the slice of this index, that the
    /// complete tokens from line `j` on reach.
    pub(super) fn reach(&self, all: &[Ln], j: usize, rules: TokenRules) -> usize {
        let view = View {
            lines: all,
            at: self.offset,
        };
        let reached = self.index.borrow_mut().reach(view, self.offset + j, rules);
        reached - self.offset
    }

    /// Reads the lines of `all`, the slice of this index, up to line `j`, so
    /// that a part of the slice from line `j + 1` on can share the index.
    pub(super) fn read_through(&self, all: &[Ln], j: usize) {
        let view = View {
            lines: all,
            at: self.offset,
        };
        self.index.borrow_mut().read_through(view, self.offset + j);
    }

    /// Returns the tokens of `lines` when they are a part of this slice and
    /// the index read the lines before them, so that it can go on with
    /// their lines.
    fn part(&self, lines: &[Ln]) -> Option<Tokens> {
        let size = std::mem::size_of::<Ln>();
        let distance = (lines.as_ptr() as usize).checked_sub(self.base)?;
        let k = distance / size;
        let inside = distance % size == 0 && k + lines.len() <= self.len;
        let offset = self.offset + k;
        (inside && self.index.borrow().frontier() >= offset).then(|| Tokens {
            index: Rc::clone(&self.index),
            offset,
            base: lines.as_ptr() as usize,
            len: lines.len(),
            fences: Rc::clone(&self.fences),
        })
    }
}

impl Parser {
    /// Returns the token index for `lines`: a part of the index of the
    /// slice that `blocks` parses now when it can, or a new one.
    pub(super) fn tokens_for(&self, lines: &[Ln]) -> Tokens {
        self.token_scopes
            .last()
            .and_then(|scope| scope.part(lines))
            .unwrap_or_else(|| Tokens {
                base: lines.as_ptr() as usize,
                len: lines.len(),
                ..Tokens::default()
            })
    }

    /// Reads the token index of the slice that `blocks` parses now up to
    /// line `j` of `lines`, a part of that slice.
    pub(super) fn cover_tokens(&self, lines: &[Ln], j: usize) {
        if let Some(part) = self.token_scopes.last().and_then(|scope| scope.part(lines)) {
            part.read_through(lines, j);
        }
    }

    /// Makes the failed-search memory of `lines`.
    pub(super) fn fence_memo(&self, lines: &[Ln]) -> FenceMemo {
        FenceMemo {
            tokens: self.tokens_for(lines),
            ..FenceMemo::default()
        }
    }
}

//! Cold inline parsers moved out of `weavon-markdown-core` (`"s"`) into
//! `weavon-markdown` (`"z"`): superscript/subscript, strikeout, mark, smart
//! quotes/dashes, standalone `@cite`, bare URIs, raw TeX, backslash math,
//! HTML entities, emoji, attribute blocks, HTML comment stripping, and
//! abbreviation joining.

use super::*;
use weavon_ast::{
    Attr, Block, Citation, CitationMode, Format, Inline, MathType, QuoteType, Target, Text,
};
use weavon_core::Extension;
use weavon_core::options::Abbreviations;
use weavon_latex_reader::{CommandClass, RawKind};

use crate::block::{SPACE, escape_uri};

impl<'a, 's> ColdInl<'_, 'a, 's> {
    #[inline(always)]
    fn widened<R>(&mut self, f: impl FnOnce(&mut ColdInl<'_, 'a, 's>) -> R) -> R {
        self.0.widened(|inl| f(&mut ColdInl(inl)))
    }

    pub fn caret(&mut self, out: &mut Vec<Inline>) -> bool {
        if self.s.byte(self.i + 1) == Some(b'[') && self.ext(Extension::InlineNotes) {
            let open = self.i + 1;
            let Some(close) = self.matching_bracket(open) else {
                return false;
            };
            let after = self.s.byte(close + 1);
            if after == Some(b'(') && self.paren_close(close + 1).is_some()
                || after == Some(b'{')
                    && self.ext(Extension::BracketedSpans)
                    && self.attrs_at(close + 1).is_some()
            {
                return self.long_script('^', Inline::Superscript, out);
            }
            let start = self.i + 2;
            self.i = close + 1;
            self.p.note_number += 1;
            let saved_in_note = std::mem::replace(&mut self.p.in_note, true);
            let inner = self.sub_window(start..close, false, Window::Content);
            self.p.in_note = saved_in_note;
            if !self.p.counting {
                out.push(Inline::Note(vec![Block::Para(inner)]));
            }
            return true;
        }
        if self.ext(Extension::Superscript) && self.long_script('^', Inline::Superscript, out) {
            return true;
        }
        self.short_script(Inline::Superscript, out)
    }

    fn delimited(
        &mut self,
        n: usize,
        stop: Stop,
        make: fn(Vec<Inline>) -> Inline,
        out: &mut Vec<Inline>,
    ) -> bool {
        let start = self.i;
        let closer = match stop {
            Stop::Strikeout => Find::DoubleTilde,
            _ => Find::DoubleEquals,
        };
        if self.failed_before(start, Construct::Opener(stop))
            || self.find(closer, start + n).is_none()
        {
            return false;
        }
        self.i += n;
        if is_space(self.cur()) {
            self.i = start;
            return false;
        }
        let contents = self.seq_closing(stop);
        if let Some(mut contents) = contents
            && !contents.is_empty()
            && !matches!(contents.last(), Some(Inline::Space))
        {
            self.i += n;
            if stop == Stop::Strikeout {
                contents = trim_inlines(contents);
            }
            out.push(make(merge(contents)));
            return true;
        }
        self.i = start;
        self.remember_failure(start, Construct::Opener(stop));
        false
    }

    pub fn tilde(&mut self, out: &mut Vec<Inline>) -> bool {
        if self.starts_with("~~")
            && self.ext(Extension::Strikeout)
            && self.peek(2) != Some('~')
            && self.delimited(2, Stop::Strikeout, Inline::Strikeout, out)
        {
            return true;
        }
        if self.ext(Extension::Subscript) && self.long_script('~', Inline::Subscript, out) {
            return true;
        }
        self.short_script(Inline::Subscript, out)
    }

    fn script_end(&mut self, mut from: usize, delimiter: char) -> Option<usize> {
        loop {
            let end = self.find(Find::Unescaped(delimiter), from)?;
            let boundary = self
                .find(Find::ScriptSpace, from)
                .map_or(end, |space| space.min(end));
            if self.ext(Extension::BracketedSpans) {
                let mut next = from;
                while let Some(open) = self
                    .find(Find::Unescaped('['), next)
                    .filter(|&at| at < boundary)
                {
                    next = open + 1;
                    if open > 0 && self.s.byte(open - 1) == Some(b'!') && !self.escaped(open - 1) {
                        continue;
                    }
                    if let Some(close) = self.matching_bracket(open)
                        && close + 1 < boundary
                        && let Some((_, after)) = self.attrs_at(close + 1)
                        && boundary < after
                    {
                        from = after;
                        break;
                    }
                }
                if from > boundary {
                    continue;
                }
            }
            return (boundary == end).then_some(end);
        }
    }

    fn long_script(
        &mut self,
        delimiter: char,
        make: fn(Vec<Inline>) -> Inline,
        out: &mut Vec<Inline>,
    ) -> bool {
        if delimiter == '^' && !self.ext(Extension::Superscript) {
            return false;
        }
        let delim_byte = delimiter as u8;
        let mut start = self.i + 1;
        let Some(mut end) = self.script_end(start, delimiter) else {
            return false;
        };
        // Pandoc permits an extra pair of tildes on either side of a subscript.
        if delimiter == '~'
            && end == start
            && self.s.byte(start + 1) == Some(delim_byte)
            && self.s.byte(start + 2).is_some_and(|b| b != delim_byte)
            && let Some(close) = self.script_end(start + 2, delimiter)
        {
            start += 2;
            end = close;
        }
        // Pandoc reads the escapes and the character references of the
        // contents first and parses the result again (oracle: `^\*a*^`
        // gives an emphasis, and `^\._b_^` keeps the underscores after
        // the full stop).
        let contents = match self.script_text(start, end) {
            Some(text) => {
                let window = Slice::full(&text);
                self.script_contents(window, Index::default())
            }
            None => {
                let window = self.window(start..end);
                let ix = self.shared_index();
                self.script_contents(window, ix)
            }
        };
        self.i = end + 1;
        let pair = if delimiter == '~' { "~~" } else { "^^" };
        if (delimiter == '~' || start == end)
            && self.s.starts_with_at(self.i, pair)
            && !(start == end
                && self
                    .s
                    .char_at(self.i + 2)
                    .is_some_and(|c| c != delimiter && !c.is_whitespace()))
        {
            self.i += 2;
        }
        out.push(make(contents));
        true
    }

    /// Parses the contents of a long script.
    fn script_contents(&mut self, window: Slice<'_>, ix: Index) -> Vec<Inline> {
        let in_link = self.in_link;
        let depth = self.depth;
        let cur_window = self.window;
        let scripts = self.scripts + 1;
        let mut inner = Inl::new(&mut *self.p, window, ix, in_link, depth);
        inner.window = cur_window;
        inner.scripts = scripts;
        let contents = merge(inner.seq());
        inner.recycle_buffers();
        contents
    }

    /// Returns the contents `start..end` of a long script with each escape
    /// and each character reference read, or `None` when they have none.
    /// An escaped space stays: it is a non-breaking space in the result.
    fn script_text(&self, start: usize, end: usize) -> Option<Text> {
        let raw = self.slice(start, end);
        if !raw.contains(['\\', '&']) {
            return None;
        }
        let mut out = Text::with_capacity(raw.len());
        let mut rest = raw;
        while let Some(c) = rest.chars().next() {
            let next = rest.get(c.len_utf8()..).and_then(|r| r.chars().next());
            if c == '\\'
                && let Some(e) = next
                && e != ' '
                && self.escapable(e)
            {
                out.push(e);
                rest = rest.get(1 + e.len_utf8()..).unwrap_or("");
            } else if c == '&'
                && let Some((text, len)) = entity_at(rest)
            {
                out.push_str(&text);
                rest = rest.get(len..).unwrap_or("");
            } else {
                out.push(c);
                rest = rest.get(c.len_utf8()..).unwrap_or("");
            }
        }
        Some(out)
    }

    fn short_script(&mut self, make: fn(Vec<Inline>) -> Inline, out: &mut Vec<Inline>) -> bool {
        if !self.ext(Extension::ShortSubsuperscripts) {
            return false;
        }
        let start = self.i + 1;
        let mut k = start;
        while let Some(c) = self.s.char_at(k) {
            if !c.is_alphanumeric() {
                break;
            }
            k += c.len_utf8();
        }
        if k == start {
            return false;
        }
        let text = self.text(start, k);
        self.i = k;
        self.word_end = (k, false);
        out.push(make(vec![Inline::Str(text)]));
        true
    }

    pub fn mark(&mut self, out: &mut Vec<Inline>) -> bool {
        self.delimited(
            2,
            Stop::Mark,
            |xs| Inline::span(Attr::new("", vec!["mark".into()], vec![]), xs),
            out,
        )
    }

    pub fn double_quoted(&mut self, out: &mut Vec<Inline>) -> bool {
        if is_space(self.peek(1)) {
            return false;
        }
        let start = self.i;
        if self.failed_before(start, Construct::Opener(Stop::DoubleQuote))
            || self.find(Find::Char('"'), start + 1).is_none()
        {
            let crosses = self
                .widened(|inl| inl.find_in_buffer(Find::Char('"'), start + 1))
                .is_some();
            self.note_crossing(crosses);
            self.i = start + 1;
            out.push(Inline::Str("\u{201c}".into()));
            return true;
        }
        if self.quotes & 2 != 0 {
            return false;
        }
        self.i += 1;
        self.quotes |= 2;
        let contents = self.seq_closing(Stop::DoubleQuote);
        self.quotes &= !2;
        if let Some(contents) = contents {
            // An empty quote is not a quote: the opener is a literal mark,
            // and the next `"` is read again.
            if contents.is_empty() {
                self.i = start + 1;
                out.push(Inline::Str("\u{201c}".into()));
                return true;
            }
            self.i += 1;
            out.push(Inline::Quoted(
                QuoteType::DoubleQuote,
                trim_inlines(merge(contents)),
            ));
            return true;
        }
        self.remember_failure(start, Construct::Opener(Stop::DoubleQuote));
        self.i = start + 1;
        out.push(Inline::Str("\u{201c}".into()));
        true
    }

    /// Tells whether a closing single quote follows `start` in the window,
    /// and notes a closer after the window.
    fn single_closer(&mut self, start: usize) -> bool {
        if self.find(Find::QuoteCloser, start + 1).is_some() {
            return true;
        }
        let crosses = self
            .widened(|inl| inl.find_in_buffer(Find::QuoteCloser, start + 1))
            .is_some();
        self.note_crossing(crosses);
        false
    }

    /// Counts a bracket or a quote in the contents of a native span, outside
    /// other delimiters, whose closer follows the contents.
    pub fn single_quote(&mut self, out: &mut Vec<Inline>) {
        let start = self.i;
        if !is_alnum(self.prev())
            && !is_space(self.peek(1))
            && self.word_end != (start, true)
            && !self.peek(1).is_some_and(|c| ");-?".contains(c))
            && !self.failed_before(start, Construct::Opener(Stop::SingleQuote))
            && self.quotes & 1 == 0
            && self.single_closer(start)
        {
            self.i += 1;
            // A single quote cannot open inside a single quote.
            self.quotes |= 1;
            let contents = self.seq_closing(Stop::SingleQuote);
            self.quotes &= !1;
            if let Some(contents) = contents
                && !contents.is_empty()
            {
                self.i += 1;
                out.push(Inline::Quoted(
                    QuoteType::SingleQuote,
                    trim_inlines(merge(contents)),
                ));
                return;
            }
            self.remember_failure(start, Construct::Opener(Stop::SingleQuote));
            self.i = start;
        }
        self.i = start + 1;
        out.push(Inline::Str("\u{2019}".into()));
    }

    pub fn dash(&mut self, out: &mut Vec<Inline>) -> bool {
        if self.ext(Extension::OldDashes) {
            if self.starts_with("--") {
                self.i += 2;
                out.push(Inline::Str("\u{2014}".into()));
                return true;
            }
            if self.peek(1).is_some_and(|c| c.is_ascii_digit()) {
                self.i += 1;
                out.push(Inline::Str("\u{2013}".into()));
                return true;
            }
            return false;
        }
        if self.starts_with("---") {
            self.i += 3;
            out.push(Inline::Str("\u{2014}".into()));
            return true;
        }
        if self.starts_with("--") {
            self.i += 2;
            out.push(Inline::Str("\u{2013}".into()));
            return true;
        }
        false
    }

    pub fn at_sign(&mut self, out: &mut Vec<Inline>) -> bool {
        if is_alnum(self.prev()) || self.prev() == Some('.') {
            return false;
        }
        // The key ends at the first character that cannot be in a key.
        let end = if self.s.byte(self.i + 1) == Some(b'{') {
            let from = self.i + 1;
            self.find(Find::Char('}'), from)
                .map_or(self.s.len(), |k| k + 1)
        } else {
            let mut k = self.i + 1;
            if self.s.byte(k) == Some(b'*') {
                k += 1;
            }
            while let Some(c) = self.s.char_at(k) {
                if !(c.is_alphanumeric() || c == '_' || ":.#$%&-+?<>~/".contains(c)) {
                    break;
                }
                k += c.len_utf8();
            }
            k
        };
        let raw_slice = self.slice(self.i, end);
        let Some((key, len)) = cite_key(raw_slice) else {
            return false;
        };
        if self.ext(Extension::ExampleLists)
            && let Some((number, defined_on)) = self.p.examples.get(&key).copied()
        {
            if defined_on > self.p.source_line && self.ext(Extension::Citations) {
                self.cite_note_num();
            }
            self.i += len;
            let mut num = Text::default();
            let _ = std::fmt::Write::write_fmt(&mut num, format_args!("{number}"));
            out.push(Inline::Str(num));
            return true;
        }
        if !self.ext(Extension::Citations) {
            return false;
        }
        let suppress = false;
        let start = self.i;
        self.i += len;
        let note_num = self.cite_note_num();
        let mut more: Vec<Citation> = Vec::new();
        let mut suffix = Vec::new();
        let mut k = self.i;
        while self.s.byte(k) == Some(b' ') {
            k += 1;
        }
        if self.s.byte(k) == Some(b'[')
            && let Some(end) = self.matching_bracket(k)
        {
            let inner = self.slice(k + 1, end);
            let parts = split_citations(inner);
            let Some((first, rest)) = parts.split_first() else {
                return false;
            };
            let (suffix_text, remaining) = if find_cite_key(first).is_some() {
                (None, parts.as_slice())
            } else {
                (Some(*first), rest)
            };
            let after = self.s.byte(end + 1);
            if !matches!(after, Some(b'(' | b'{')) && !remaining.is_empty() {
                let saved = self.p.note_number;
                if !self.p.in_note {
                    self.p.note_number = note_num - 1;
                }
                if let Some(cites) = self.citations(remaining) {
                    more = cites;
                    if let Some(text) = suffix_text {
                        suffix = self.suffix(text);
                    }
                    self.i = end + 1;
                }
                self.p.note_number = saved;
            } else if parts.len() == 1
                && suffix_text.is_some()
                && !inner.starts_with('^')
                && !matches!(after, Some(b'(' | b'[' | b'{'))
            {
                suffix = self.suffix(inner);
                self.i = end + 1;
            }
        }
        // Oracle: the text of `@{key}` leaves out the braces.
        let raw = format!("@{key}{}", self.slice(start + len, self.i));
        let cite = Citation {
            id: key,
            prefix: Vec::new(),
            suffix,
            mode: if suppress {
                CitationMode::SuppressAuthor
            } else {
                CitationMode::AuthorInText
            },
            note_num,
            hash: 0,
        };
        let mut all = Vec::with_capacity(1 + more.len());
        all.push(cite);
        all.extend(more);
        out.push(Inline::cite(all, raw_content(&raw)));
        true
    }

    pub fn suppress_cite(&mut self, out: &mut Vec<Inline>) -> bool {
        let start = self.i;
        self.i += 1;
        let mark = out.len();
        if !self.at_sign(out) {
            self.i = start;
            return false;
        }
        // The citation text leaves out the `-`.
        if let Some(Inline::Cite(b)) = out.get_mut(mark)
            && let Some(first) = b.0.first_mut()
        {
            first.mode = CitationMode::SuppressAuthor;
        }
        true
    }

    pub fn bare_uri(&mut self, out: &mut Vec<Inline>) -> bool {
        if !self.ext(Extension::AutolinkBareUris) || is_alnum(self.prev()) {
            return false;
        }
        // A URI starts with a scheme and an e-mail address with a user name.
        // Both start with a letter or a digit, so other characters fail at once.
        if !is_alnum(self.cur()) {
            return false;
        }
        let cur_i = self.i;
        let space = self.find(Find::Space, cur_i).unwrap_or(self.s.len());
        let has_at = self.find(Find::Char('@'), cur_i).is_some_and(|k| k < space);
        let mut scheme_end = self.i;
        while scheme_end < space
            && scheme_end - self.i < 12
            && self
                .s
                .byte(scheme_end)
                .is_some_and(|b| b.is_ascii_alphabetic())
        {
            scheme_end += 1;
        }
        let has_scheme = self.s.byte(scheme_end) == Some(b':');
        if !has_at && !has_scheme {
            return false;
        }
        let mut end = self.i;
        while let Some(c) = self.s.char_at(end) {
            if c.is_whitespace() || c == '<' || c == '>' {
                break;
            }
            end += c.len_utf8();
        }
        let rest = self.slice(self.i, end);
        if let Some(len) = bare_email_len(rest) {
            let Some(email_slice) = rest.get(..len) else {
                return false;
            };
            let email = Text::new(email_slice);
            self.i += len;
            let attr = Attr::new("", vec!["email".into()], vec![]);
            let mut mailto = Text::with_capacity(7 + email.len());
            mailto.push_str("mailto:");
            mailto.push_str(&email);
            let target = Target::new(mailto, "");
            out.push(Inline::link(attr, vec![Inline::Str(email)], target));
            return true;
        }
        let Some(scheme_len) = rest.find(':') else {
            return false;
        };
        let Some(scheme) = rest.get(..scheme_len) else {
            return false;
        };
        if !matches!(
            scheme.to_ascii_lowercase().as_str(),
            "http" | "https" | "ftp" | "mailto" | "file" | "data" | "irc" | "tel"
        ) {
            return false;
        }
        let mut end = rest
            .find(|c: char| c.is_whitespace() || c == '<' || c == '>')
            .unwrap_or(rest.len());
        let Some(url_part) = rest.get(..end) else {
            return false;
        };
        let mut trimmed = url_part.trim_end_matches(['.', ',', ';', ':', '!', '?', '"', '\'']);
        // Trimming removes no `(`, so one count of each serves each step.
        let opens = trimmed.matches('(').count();
        let mut closes = trimmed.matches(')').count();
        while trimmed.ends_with(')') && closes > opens {
            closes -= 1;
            trimmed = trimmed.get(..trimmed.len() - 1).unwrap_or("");
            trimmed = trimmed.trim_end_matches(['.', ',', ';', ':', '!', '?', '"', '\'']);
        }
        end = trimmed.len();
        if end <= scheme_len + 1 {
            return false;
        }
        let Some(url_slice) = rest.get(..end) else {
            return false;
        };
        let url = Text::new(url_slice);
        self.i += end;
        let attr = Attr::new("", vec!["uri".into()], vec![]);
        let escaped = escape_uri(&url);
        out.push(Inline::link(
            attr,
            vec![Inline::Str(url)],
            Target::new(escaped, ""),
        ));
        true
    }

    pub fn attrs_at(&mut self, from: usize) -> Option<(Attr, usize)> {
        if self.s.byte(from) != Some(b'{') {
            return None;
        }
        let ident =
            |c: char| c.is_alphanumeric() || matches!(c, '-' | '_' | ':' | '.') || !c.is_ascii();
        let mut attr = Attr::default();
        let mut k = from + 1;
        loop {
            while let Some(ch) = self.s.char_at(k) {
                if !ch.is_whitespace() {
                    break;
                }
                k += ch.len_utf8();
            }
            let c = self.s.char_at(k)?;
            match c {
                '}' => return Some((attr, k + 1)),
                '=' if k == from + 1 => return None,
                '#' | '.' => {
                    let start = k + 1;
                    k = start;
                    while let Some(ch) = self.s.char_at(k) {
                        if !ident(ch) {
                            break;
                        }
                        k += ch.len_utf8();
                    }
                    if k == start {
                        return None;
                    }
                    let name = self.text(start, k);
                    if c == '#' {
                        attr.id = name;
                    } else {
                        attr.classes.push(name);
                    }
                }
                '-' if self
                    .s
                    .char_at(k + 1)
                    .is_some_and(|ch| ch.is_whitespace() || ch == '}') =>
                {
                    attr.classes.push("unnumbered".into());
                    k += 1;
                }
                _ => {
                    let start = k;
                    while let Some(ch) = self.s.char_at(k) {
                        if !(ident(ch) || ch == ':') {
                            break;
                        }
                        k += ch.len_utf8();
                    }
                    if k == start || self.s.byte(k) != Some(b'=') {
                        return None;
                    }
                    let key = self.text(start, k);
                    k += 1;
                    let value = match self.s.byte(k) {
                        Some(qb @ (b'"' | b'\'')) => {
                            let q = char::from(qb);
                            // A backslash escapes only a character of the
                            // escape set of the flavor; a quoted value then
                            // decodes character references.
                            let kind = if self.escapable(q) {
                                Find::Unescaped(q)
                            } else {
                                Find::Char(q)
                            };
                            let end = self.find(kind, k + 1)?;
                            let mut v = Text::default();
                            let mut visible = false;
                            let mut j = k + 1;
                            while j < end {
                                let ch = self.s.char_at(j)?;
                                let next_j = j + ch.len_utf8();
                                if ch == '\n' {
                                    // A line break is a space, but not
                                    // before the first visible character.
                                    if !visible {
                                        return None;
                                    }
                                    v.push(' ');
                                    j = next_j;
                                    continue;
                                }
                                visible |= !SPACE.contains(&ch);
                                if ch == '\\'
                                    && next_j < end
                                    && let Some(n) = self.s.char_at(next_j)
                                    && self.escapable(n)
                                {
                                    v.push(n);
                                    j = next_j + n.len_utf8();
                                } else {
                                    v.push(ch);
                                    j = next_j;
                                }
                            }
                            k = end + 1;
                            decode_entities(&v)
                        }
                        _ => {
                            let mut v = Text::default();
                            while let Some(ch) = self.s.char_at(k) {
                                if ch.is_whitespace() || ch == '}' {
                                    break;
                                }
                                let next_k = k + ch.len_utf8();
                                if ch == '\\'
                                    && let Some(n) = self.s.char_at(next_k)
                                    && n.is_ascii_punctuation()
                                    && self.escapable(n)
                                {
                                    v.push(n);
                                    k = next_k + n.len_utf8();
                                } else {
                                    v.push(ch);
                                    k = next_k;
                                }
                            }
                            v
                        }
                    };
                    match key.as_str() {
                        "id" => attr.id = value,
                        "class" => attr.classes.extend(value.split_whitespace().map(Text::new)),
                        _ => attr.attributes.push((key, value)),
                    }
                }
            }
        }
    }

    pub(crate) fn raw_tex(&mut self, out: &mut Vec<Inline>) -> bool {
        let start = self.i;
        let (text, raw) = if self.starts_with("\\begin{") {
            let Some(close) = self.find(Find::Char('}'), start + 7) else {
                return false;
            };
            let env = self.slice(start + 7, close);
            let after = self.s.all.get(close + 1..).unwrap_or("");
            let pos = if (self.p.cold.checks_nesting)(env, after) {
                self.checked_env_end(env, start)
            } else {
                self.env_end(env, start, close)
            };
            let Some(pos) = pos else {
                return false;
            };
            let text = self.slice(start, pos + env.len() + 6);
            let Some(mut raw) = weavon_latex_reader::raw_tex_inline(text) else {
                return false;
            };
            // The markers before `pos` are in TeX comments, so the
            // environment ends at `pos`.
            if matches!(raw.kind, RawKind::Environment { .. }) {
                raw.len = text.len();
                raw.text = Text::new(text);
            }
            (text, raw)
        } else {
            if self.starts_with("\\end")
                && !self.s.char_at(start + 4).is_some_and(char::is_alphabetic)
            {
                return false;
            }
            // A short text first: most commands end in it. A command that
            // fails there or reaches its end reads the long text, when a
            // closing brace can follow.
            let short_end = self.s.ceil_char_boundary(start + 64);
            let short = self.slice(start, short_end);
            let long_helps = short_end < self.s.hi && self.find(Find::Char('}'), start).is_some();
            match weavon_latex_reader::raw_tex_inline(short) {
                Some(raw) if raw.len < short.len() || !long_helps => (short, raw),
                None if !long_helps => return false,
                _ => {
                    let long_end = self.s.ceil_char_boundary(start + RAW_TEX_WINDOW);
                    let text = self.slice(start, long_end);
                    let Some(raw) = weavon_latex_reader::raw_tex_inline(text) else {
                        return false;
                    };
                    (text, raw)
                }
            }
        };
        if matches!(
            raw.kind,
            RawKind::Environment { math: false } | RawKind::Command(CommandClass::Block)
        ) && self.window != Window::Text
        {
            // The inline text of a link, a span or a note ends at raw TeX
            // that is a block, as at a block tag.
            self.s.hi = self.i;
            self.p.block_tag_cuts += 1;
            return true;
        }
        let content = if raw.kind == RawKind::Definition {
            (self.p.cold.define_macros)(self.p, &raw.text);
            raw.text
        } else {
            let mut expanded = (self.p.cold.expand_raw_inline)(self.p, &raw.text);
            if expanded != raw.text {
                let trimmed = raw.text.trim_end_matches([' ', '\t']);
                if !expanded.ends_with(char::is_whitespace) {
                    expanded.push_str(&raw.text[trimmed.len()..]);
                }
            }
            expanded
        };
        if raw.len > text.len() || !text.is_char_boundary(raw.len) {
            return false;
        }
        self.i = start + raw.len;
        self.word_end = (self.i, false);
        out.push(Inline::raw_inline(Format::new("tex"), content));
        true
    }

    pub(crate) fn backslash_math(&mut self, slashes: usize, out: &mut Vec<Inline>) -> bool {
        let Some(open) = self.s.byte(self.i + slashes) else {
            return false;
        };
        let (close, kind) = if open == b'(' {
            (')', MathType::InlineMath)
        } else {
            (']', MathType::DisplayMath)
        };
        let mut closer = Text::with_capacity(slashes + 1);
        for _ in 0..slashes {
            closer.push('\\');
        }
        closer.push(close);
        let start = self.i + slashes + 1;
        let Some(pos) = self.find_pattern(&closer, start) else {
            return false;
        };
        let body = self.slice(start, pos);
        self.i = pos + closer.len();
        let body = (self.p.cold.expand_math)(self.p, body.trim_matches(SPACE));
        out.push(Inline::Math(kind, body));
        true
    }

    /// Returns the first `\end{env}` after `from`. One pass collects the
    /// positions of each `\end{...}` by environment name.
    /// Returns the position of the first `\end{env}` at or after `from`
    /// that no TeX comment of raw TeX starting at `start` holds.
    fn env_end(&mut self, env: &str, start: usize, from: usize) -> Option<usize> {
        if self.ix.tables.borrow().env_ends.is_none() {
            let ends = self.widened(|this| this.env_ends());
            self.ix.tables.borrow_mut().env_ends = Some(ends);
        }
        let end = env.len() + 6;
        let tables = self.ix.tables.borrow();
        let list = tables.env_ends.as_ref()?.get(env)?;
        let mut index = list.partition_point(|e| e.at < from);
        // A sign after the start of the raw TeX starts a comment that holds
        // this marker and each later marker on the line.
        if let Some(first) = list.get(index)
            && first.comment.is_some_and(|sign| sign >= start)
        {
            index = first.next_plain;
        }
        list.get(index)
            .map(|e| e.at)
            .filter(|p| p + end <= self.s.hi)
    }

    /// Returns the position of the `\end{env}` that ends the environment
    /// whose `\begin` is at `start`, when its content holds only whole
    /// environments, as `checks_nesting` asks.
    fn checked_env_end(&mut self, env: &str, start: usize) -> Option<usize> {
        let all = self.s.all;
        let end = (self.p.cold.tex_text_env_end)(
            &mut self.ix.tables.borrow_mut().environments,
            all,
            start,
            env,
        )?;
        (end <= self.s.hi).then(|| end - env.len() - 6)
    }

    fn env_ends(&mut self) -> FastHashMap<Text, Vec<EnvEnd>> {
        // The comment signs of the text, each with the end of its line.
        let bytes = self.s.bytes();
        crate::step(bytes.len());
        let mut signs: Vec<(usize, usize)> = Vec::new();
        let mut line_signs = 0;
        let mut k = 0;
        while let Some(&b) = bytes.get(k) {
            match b {
                // A backslash escapes the next byte, but not a line end.
                b'\\' if bytes.get(k + 1) != Some(&b'\n') => k += 1,
                b'%' => signs.push((k, usize::MAX)),
                b'\n' => {
                    for sign in signs.get_mut(line_signs..).unwrap_or(&mut []) {
                        sign.1 = k;
                    }
                    line_signs = signs.len();
                }
                _ => {}
            }
            k += 1;
        }
        let mut ends: FastHashMap<Text, Vec<EnvEnd>> = FastHashMap::default();
        let mut k = 0;
        while let Some(pos) = self.find_pattern("\\end{", k) {
            let name_start = pos + 5;
            let close = self.find(Find::Char('}'), name_start);
            // A name that holds the next `\end{` names no environment,
            // so names do not overlap.
            let next = self.find_pattern("\\end{", name_start);
            if let Some(close) = close
                && next.is_none_or(|next| next > close)
            {
                let last = signs.partition_point(|s| s.0 < pos);
                let comment = last
                    .checked_sub(1)
                    .and_then(|i| signs.get(i))
                    .filter(|s| s.1 > pos)
                    .map(|s| s.0);
                ends.entry(self.text(name_start, close))
                    .or_default()
                    .push(EnvEnd {
                        at: pos,
                        comment,
                        next_plain: 0,
                    });
            }
            k = pos + 1;
        }
        for list in ends.values_mut() {
            let mut next = list.len();
            for (i, e) in list.iter_mut().enumerate().rev() {
                e.next_plain = next;
                if e.comment.is_none() {
                    next = i;
                }
            }
        }
        ends
    }

    pub fn entity(&mut self, out: &mut Vec<Inline>) -> bool {
        let limit = self.s.ceil_char_boundary(self.i + 40);
        let window = self.slice(self.i, limit);
        let Some((text, byte_len)) = entity_at(window) else {
            return false;
        };
        self.i += byte_len;
        out.push(Inline::Str(text));
        true
    }

    pub fn emoji(&mut self, out: &mut Vec<Inline>) -> bool {
        let mut k = self.i + 1;
        while self
            .s
            .byte(k)
            .is_some_and(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'+' | b'-'))
        {
            k += 1;
        }
        if self.s.byte(k) != Some(b':') || k == self.i + 1 {
            return false;
        }
        let name_str = self.slice(self.i + 1, k);
        let Some(symbol) = weavon_core::shared::emoji_from_alias(name_str) else {
            return false;
        };
        let name = Text::new(name_str);
        self.i = k + 1;
        let attr = Attr::new("", vec!["emoji".into()], vec![("data-emoji".into(), name)]);
        out.push(Inline::span(attr, vec![Inline::Str(symbol.into())]));
        true
    }
}

pub fn parse_attributes(s: &str, escapable: impl Fn(u8) -> bool) -> Option<(Attr, usize)> {
    let body = s.strip_prefix('{')?;
    let mut attr = Attr::default();
    let mut k = 0;
    let bytes = body.as_bytes();
    loop {
        while bytes.get(k).is_some_and(|b| b.is_ascii_whitespace()) {
            k += 1;
        }
        match bytes.get(k)? {
            b'}' => return Some((attr, k + 2)),
            b'#' => {
                let start = k + 1;
                k = start;
                while bytes.get(k).is_some_and(|b| is_ident_byte(*b)) {
                    k += 1;
                }
                if k == start {
                    return None;
                }
                attr.id = Text::new(body.get(start..k)?);
            }
            b'.' => {
                let start = k + 1;
                k = start;
                while bytes.get(k).is_some_and(|b| is_ident_byte(*b)) {
                    k += 1;
                }
                if k == start {
                    return None;
                }
                attr.classes.push(Text::new(body.get(start..k)?));
            }
            b'-' if bytes
                .get(k + 1)
                .is_some_and(|b| b.is_ascii_whitespace() || *b == b'}') =>
            {
                attr.classes.push("unnumbered".into());
                k += 1;
            }
            _ => {
                let start = k;
                while bytes
                    .get(k)
                    .is_some_and(|b| is_ident_byte(*b) || *b == b':')
                {
                    k += 1;
                }
                if k == start || bytes.get(k) != Some(&b'=') {
                    return None;
                }
                let key = Text::new(body.get(start..k)?);
                k += 1;

                let value = match bytes.get(k) {
                    Some(&q) if q == b'"' || q == b'\'' => {
                        let vstart = k + 1;
                        k = vstart;
                        let mut v = Text::default();
                        loop {
                            match bytes.get(k)? {
                                b'\\' if bytes.get(k + 1).is_some_and(|b| escapable(*b)) => {
                                    let ch = body.get(k + 1..)?.chars().next()?;
                                    v.push(ch);
                                    k += 1 + ch.len_utf8();
                                }
                                b if *b == q => break,
                                _ => {
                                    let ch = body.get(k..)?.chars().next()?;
                                    v.push(ch);
                                    k += ch.len_utf8();
                                }
                            }
                        }
                        k += 1;
                        // A quoted value decodes character references; an
                        // unquoted value keeps them as text.
                        decode_entities(&v)
                    }
                    _ => {
                        let mut v = Text::default();
                        while let Some(&b) = bytes.get(k) {
                            if b.is_ascii_whitespace() || b == b'}' {
                                break;
                            }
                            let escaped =
                                b == b'\\' && bytes.get(k + 1).is_some_and(|b| escapable(*b));
                            if escaped {
                                k += 1;
                            }
                            let ch = body.get(k..)?.chars().next()?;
                            v.push(ch);
                            k += ch.len_utf8();
                        }
                        v
                    }
                };
                match key.as_str() {
                    "id" => attr.id = value,
                    "class" => attr.classes.extend(value.split_whitespace().map(Text::new)),
                    _ => attr.attributes.push((key, value)),
                }
            }
        }
    }
}

fn is_ident_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'-' || b == b'_' || b == b':' || b == b'.' || b >= 0x80
}

pub fn strip_comments(xs: Vec<Inline>) -> Vec<Inline> {
    let strip = |c: Vec<Inline>| strip_comments(c);
    let strip_text = |c: Vec<Inline>| {
        let had = c.iter().any(
            |x| matches!(x, Inline::RawInline(b) if b.0.as_str() == "html" && is_one_comment(&b.1)),
        );
        let c = strip_comments(c);
        if had { normalize(c) } else { c }
    };
    let mut out: Vec<Inline> = Vec::with_capacity(xs.len());
    let mut removed = false;
    for x in xs {
        crate::step(1);
        out.push(match x {
            Inline::RawInline(b) if b.0.as_str() == "html" && is_one_comment(&b.1) => {
                removed = true;
                continue;
            }
            Inline::Emph(c) => Inline::Emph(strip(c)),
            Inline::Underline(c) => Inline::Underline(strip(c)),
            Inline::Strong(c) => Inline::Strong(strip(c)),
            Inline::Strikeout(c) => Inline::Strikeout(strip(c)),
            Inline::Superscript(c) => Inline::Superscript(strip(c)),
            Inline::Subscript(c) => Inline::Subscript(strip(c)),
            Inline::SmallCaps(c) => Inline::SmallCaps(strip(c)),
            Inline::Quoted(kind, c) => Inline::Quoted(kind, strip(c)),
            // Oracle: link text loses the white space at its ends.
            Inline::Link(b) => {
                let (attr, c, target) = *b;
                Inline::link(attr, strip_text(c), target)
            }
            Inline::Image(b) => {
                let (attr, c, target) = *b;
                Inline::image(attr, strip_text(c), target)
            }
            Inline::Span(b) => {
                let (attr, c) = *b;
                Inline::span(attr, strip(c))
            }
            // Oracle probes: the paragraph of an inline note keeps the white
            // space at its ends (`x^[ <!-- c --> b]`). A referenced note was
            // stripped when it was read, so a second strip keeps it.
            Inline::Note(blocks) => Inline::Note(
                blocks
                    .into_iter()
                    .filter(|b| !is_comment_block(b))
                    .map(|b| match b {
                        Block::Para(c) => Block::Para(strip(c)),
                        Block::Plain(c) => Block::Plain(strip(c)),
                        other => other,
                    })
                    .collect(),
            ),
            Inline::Cite(b) => {
                let (citations, c) = *b;
                Inline::cite(
                    citations
                        .into_iter()
                        .map(|mut citation| {
                            citation.prefix = strip(std::mem::take(&mut citation.prefix));
                            citation.suffix = strip(std::mem::take(&mut citation.suffix));
                            citation
                        })
                        .collect(),
                    strip(c),
                )
            }
            other => other,
        });
    }
    if !removed {
        return out;
    }
    let mut joined: Vec<Inline> = Vec::with_capacity(out.len());
    let rank = |x: &Inline| match x {
        Inline::Space => 1,
        Inline::SoftBreak => 2,
        Inline::LineBreak => 3,
        _ => 0,
    };
    for x in out {
        match (joined.last_mut(), x) {
            (Some(Inline::Str(a)), Inline::Str(b)) => a.push_str(&b),
            (Some(Inline::Emph(a)), Inline::Emph(mut b))
            | (Some(Inline::Strong(a)), Inline::Strong(mut b))
            | (Some(Inline::Underline(a)), Inline::Underline(mut b))
            | (Some(Inline::Strikeout(a)), Inline::Strikeout(mut b))
            | (Some(Inline::Superscript(a)), Inline::Superscript(mut b))
            | (Some(Inline::Subscript(a)), Inline::Subscript(mut b)) => a.append(&mut b),
            (Some(last), x) if rank(last) > 0 && rank(&x) > 0 => {
                if rank(&x) > rank(last) {
                    *last = x;
                }
            }
            (_, x) => joined.push(x),
        }
    }
    joined
}

pub fn join_abbreviations(
    mut xs: Vec<Inline>,
    _abbreviations: &Abbreviations,
    ends: &AbbreviationEnds,
) -> Vec<Inline> {
    let only_dot = ends.only_dot;
    let len = xs.len();
    let mut read = 0usize;
    let mut first_join: Option<usize> = None;
    while read < len {
        match &mut xs[read] {
            Inline::Emph(inner)
            | Inline::Strong(inner)
            | Inline::Strikeout(inner)
            | Inline::Superscript(inner)
            | Inline::Subscript(inner)
            | Inline::Quoted(_, inner) => {
                *inner = join_abbreviations(std::mem::take(inner), _abbreviations, ends);
            }
            Inline::Str(s) => {
                let maybe = if only_dot {
                    s.as_bytes().last() == Some(&b'.')
                } else {
                    ends.may_end(s)
                };
                if maybe
                    && matches!(xs.get(read + 1), Some(Inline::Space))
                    && !matches!(xs.get(read + 2), Some(Inline::Cite(..) | Inline::Note(_)))
                {
                    let Some(Inline::Str(s)) = xs.get(read) else {
                        unreachable!()
                    };
                    if ends.contains(abbrev_tail(s)) {
                        first_join = Some(read);
                        break;
                    }
                }
            }
            _ => {}
        }
        read += 1;
    }
    let Some(start_join) = first_join else {
        return xs;
    };
    let mut write = start_join;
    read = start_join;
    while read < xs.len() {
        if read > start_join
            && let Some(
                Inline::Emph(inner)
                | Inline::Strong(inner)
                | Inline::Strikeout(inner)
                | Inline::Superscript(inner)
                | Inline::Subscript(inner)
                | Inline::Quoted(_, inner),
            ) = xs.get_mut(read)
        {
            *inner = join_abbreviations(std::mem::take(inner), _abbreviations, ends);
        }
        let joins = if read == start_join {
            true
        } else {
            match xs.get(read) {
                Some(Inline::Str(s))
                    if (if only_dot {
                        s.as_bytes().last() == Some(&b'.')
                    } else {
                        ends.may_end(s)
                    }) && matches!(xs.get(read + 1), Some(Inline::Space))
                        && !matches!(
                            xs.get(read + 2),
                            Some(Inline::Cite(..) | Inline::Note(_))
                        ) =>
                {
                    ends.contains(abbrev_tail(s))
                }
                _ => false,
            }
        };
        let at = read;
        read += 1;
        if joins {
            // The space goes, and the next word joins when it is a `Str`.
            read += 1;
            let next = match xs.get_mut(read) {
                Some(Inline::Str(next)) => {
                    read += 1;
                    std::mem::take(next)
                }
                _ => Text::default(),
            };
            if let Some(Inline::Str(s)) = xs.get_mut(at) {
                s.push('\u{a0}');
                s.push_str(&next);
            }
        }
        if write != at {
            xs.swap(write, at);
        }
        write += 1;
    }
    xs.truncate(write);
    xs
}

#[inline]
fn abbrev_tail(s: &str) -> &str {
    if s.is_ascii() {
        let bytes = s.as_bytes();
        let mut start = bytes.len();
        while start > 0 {
            let b = bytes[start - 1];
            if b.is_ascii_alphanumeric() || b == b'.' {
                start -= 1;
            } else {
                break;
            }
        }
        s.get(start..).unwrap_or(s)
    } else {
        s.rsplit(|c: char| !c.is_alphanumeric() && c != '.')
            .next()
            .unwrap_or(s)
    }
}

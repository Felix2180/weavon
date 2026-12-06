use super::*;

impl Inl<'_, '_> {
    pub(super) fn code_closer(&mut self, after: usize, n: usize) -> Option<usize> {
        if n == 0 {
            return None;
        }
        if !self.ix.tables.borrow().code_runs_ready {
            // Fast bounded scan for common short code spans before building the
            // full paragraph backtick-run index.
            let bytes = self.s.bytes();
            let hi = self.s.hi;
            let limit = (after + 1 + 128).min(hi);
            let mut k = after + 1;
            while k < limit {
                if bytes[k] == b'`' {
                    let start = k;
                    let mut end = start + 1;
                    while end < bytes.len() && bytes[end] == b'`' {
                        end += 1;
                    }
                    if end - start == n {
                        return Some(start);
                    }
                    k = end;
                } else {
                    k += 1;
                }
            }
            if limit == hi {
                return None;
            }
            self.widened(Self::fill_backtick_runs);
        }
        let tables = self.ix.tables.borrow();
        let starts: &[usize] = if n <= 4 {
            &tables.code_runs_small[n - 1]
        } else {
            tables.code_runs_large.get(&n)?.as_slice()
        };
        let index = starts.partition_point(|s| *s <= after);
        starts.get(index).copied().filter(|k| *k < self.s.hi)
    }

    fn fill_backtick_runs(&mut self) {
        let mut tables = self.ix.tables.borrow_mut();
        for runs in &mut tables.code_runs_small {
            runs.clear();
        }
        if tables.code_runs_large.len() > MAX_RETAINED_CODE_RUN_LENGTHS {
            tables.code_runs_large = FastHashMap::default();
        } else {
            for runs in tables.code_runs_large.values_mut() {
                crate::step(1);
                runs.clear();
            }
        }
        let bytes = self.s.bytes();
        let hi = self.s.hi;
        let mut k = 0;
        while k < hi {
            if let Some(rel) = bytes[k..hi].iter().position(|&b| b == b'`') {
                let start = k + rel;
                let mut end = start + 1;
                while end < hi && bytes[end] == b'`' {
                    end += 1;
                }
                let len = end - start;
                if len <= 4 {
                    tables.code_runs_small[len - 1].push(start);
                } else {
                    tables.code_runs_large.entry(len).or_default().push(start);
                }
                k = end;
            } else {
                break;
            }
        }
        tables.code_runs_ready = true;
    }

    /// Parses an emphasis opener. An emphasis writes its result into one
    /// buffer that nested emphasis shares, so that a failed attempt (a
    /// literal opener and its contents) is not copied again by each level
    /// around it. An emphasis loop reads the buffer directly.
    pub(super) fn enclosure(
        &mut self,
        c: char,
        destination: InlineDestination,
        out: &mut Vec<Inline>,
    ) {
        // An underscore right after a word is text. The rest of the run can
        // open an emphasis (oracle: `a__b_` gives `a_` and an emphasis).
        if c == '_' && self.ext(Extension::IntrawordUnderscores) && self.after_word() {
            let start = self.i;
            self.i += 1;
            out.push(Inline::Str(self.text(start, self.i)));
            return;
        }
        let start = self.i;
        let target = c as u8;
        let mut n = 0;
        while self.cur_byte() == Some(target) {
            n += 1;
            self.i += 1;
        }
        if matches!(self.cur_byte(), None | Some(b' ' | b'\t')) || n > 3 {
            out.push(Inline::Str(self.text(start, self.i)));
            return;
        }
        // Fast path for simple plain-ASCII `*...*` / `**...**` spans: avoids
        // `self.buf` push/drain/merge and `inline_into_buffer` dispatch.
        if c == '*'
            && (n == 1 || n == 2)
            && destination == InlineDestination::Result
            && !self.at_limit()
            && self.p.spans.is_none()
        {
            let bytes = self.s.bytes();
            let hi = self.s.hi;
            let inner_start = self.i;
            let limit = (inner_start + 64).min(hi);
            let mut k = inner_start;
            while k < limit && bytes[k] != b'*' {
                k += 1;
            }
            if k > inner_start
                && k + n <= hi
                && (n == 1 || bytes[k + 1] == b'*')
                && bytes.get(k + n) != Some(&b'*')
                && !matches!(bytes[inner_start], b' ' | b'\t' | b'\n')
                && !matches!(bytes[k - 1], b' ' | b'\t' | b'\n')
                && let Some(inner) = self.s.slice(inner_start..k)
                && let Some(parsed) = self.p.try_parse_plain_inlines(inner)
            {
                self.i = k + n;
                self.word_end = (self.i, true);
                out.push(if n == 1 {
                    Inline::Emph(parsed)
                } else {
                    Inline::Strong(parsed)
                });
                return;
            }
        }
        let construct = Construct::Emphasis(c, n);
        // An emphasis that failed here before runs to the end of the text
        // again, and an active sequence then fails and discards the result.
        if self.closing > 0 && self.failed_before(start, construct) {
            self.p.emphasis_failures += 1;
            self.i = self.s.len();
            return;
        }
        let mark = self.buf.len();
        let closed = match n {
            1 => self.one(c, None),
            2 => self.two(c, None),
            _ => self.three(c),
        };
        let failed = !closed && self.i >= self.s.len();
        if failed {
            self.p.emphasis_failures += 1;
            if self.scripts == 0 {
                self.remember_failure(start, construct);
            }
        }
        if destination == InlineDestination::Result {
            if self.buf.len() == mark + 1 {
                if let Some(item) = self.buf.pop() {
                    out.push(item);
                }
            } else {
                out.extend(self.buf.drain(mark..));
            }
        }
    }

    /// Tells whether a word of Pandoc ends at the current position: the
    /// text before it ends with a letter or a digit, or with a full stop
    /// that is not escaped. With `smart`, three full stops are an ellipsis
    /// and not a part of a word (oracle: `._b_` and `...._b_` keep the
    /// underscores, `..._b_` gives an ellipsis and an emphasis).
    fn after_word(&self) -> bool {
        if self.word_end.0 == self.i {
            return self.word_end.1;
        }
        let prev = self.prev();
        if prev != Some('.') {
            return is_alnum(prev);
        }
        let dots_start = (self.s.lo..self.i)
            .rev()
            .find(|&k| self.s.byte(k) != Some(b'.'))
            .map_or(self.s.lo, |k| k + 1);
        let backslashes = (self.s.lo..dots_start)
            .rev()
            .take_while(|&k| self.s.byte(k) == Some(b'\\'))
            .count();
        crate::step(self.i - dots_start + backslashes);
        // An escaped full stop is not a part of a word.
        let dots = self.i - dots_start - backslashes % 2;
        dots > 0 && !(self.ext(Extension::Smart) && dots.is_multiple_of(3))
    }

    /// Replaces the buffer from `mark` with `make` of the merged contents.
    fn close_emphasis(&mut self, mark: usize, make: fn(Vec<Inline>) -> Inline) {
        let contents = drain_merged(&mut self.buf, mark);
        self.buf.push(make(contents));
        self.word_end = (self.i, true);
    }

    fn one(&mut self, c: char, prefix: Option<Inline>) -> bool {
        let mark = self.buf.len();
        self.buf.extend(prefix);
        loop {
            if self.i >= self.s.len() {
                let mut t = Text::default();
                t.push(c);
                self.buf.insert(mark, Inline::Str(t));
                return false;
            }
            if self.ender_at(self.i, c, 1) {
                if self.peek(1) == Some(c) && !self.ender_at(self.i + 2, c, 1) {
                    self.i += 2;
                    self.two(c, None);
                    continue;
                }
                self.i += 1;
                self.close_emphasis(mark, Inline::Emph);
                return true;
            }
            if self.at_limit() {
                self.literal_to_ender(c, 1);
                continue;
            }
            self.inline_into_buffer();
        }
    }

    fn two(&mut self, c: char, prefix: Option<Inline>) -> bool {
        let mark = self.buf.len();
        self.buf.extend(prefix);
        loop {
            if self.ender_at(self.i, c, 2) {
                self.i += 2;
                self.close_emphasis(mark, Inline::Strong);
                return true;
            }
            if self.i >= self.s.len() {
                let mut t = Text::default();
                t.push(c);
                t.push(c);
                self.buf.insert(mark, Inline::Str(t));
                return false;
            }
            if self.at_limit() {
                self.literal_to_ender(c, 2);
                continue;
            }
            self.inline_into_buffer();
        }
    }

    fn three(&mut self, c: char) -> bool {
        let mark = self.buf.len();
        while self.i < self.s.len() && !self.ender_at(self.i, c, 1) {
            if self.at_limit() {
                self.literal_to_ender(c, 1);
                continue;
            }
            self.inline_into_buffer();
        }
        if self.ender_at(self.i, c, 3) {
            self.i += 3;
            self.close_emphasis(mark, |xs| Inline::Strong(vec![Inline::Emph(xs)]));
            return true;
        }
        if self.ender_at(self.i, c, 2) {
            self.i += 2;
            self.word_end = (self.i, true);
            let contents: Vec<Inline> = self.buf.drain(mark..).collect();
            return self.one(c, Some(Inline::Strong(contents)));
        }
        if self.ender_at(self.i, c, 1) {
            self.i += 1;
            self.word_end = (self.i, true);
            let contents: Vec<Inline> = self.buf.drain(mark..).collect();
            return self.two(c, Some(Inline::Emph(contents)));
        }
        let mut t = Text::default();
        t.push(c);
        t.push(c);
        t.push(c);
        self.buf.insert(mark, Inline::Str(t));
        false
    }

    pub(super) fn code(&mut self, out: &mut Vec<Inline>) {
        let start = self.i;
        let mut run = 0;
        while self.s.byte(start + run) == Some(b'`') {
            run += 1;
        }
        // An unmatched run gives one literal backtick, and the rest of the
        // run is tried again as a shorter opener.
        for skip in 0..run {
            let n = run - skip;
            let open = start + skip;
            let Some(k) = self.code_closer(open + n - 1, n) else {
                continue;
            };
            let raw = self.slice(open + n, k);
            // Trim leading/trailing ASCII space or newline (newlines become spaces).
            let trimmed = raw.trim_matches([' ', '\n']);
            let body = if trimmed.contains('\n') {
                Text::new(trimmed.replace('\n', " "))
            } else {
                Text::new(trimmed)
            };
            self.i = k + n;
            let attr = self.trailing_attr(Extension::InlineCodeAttributes);
            if skip > 0 {
                out.push(Inline::Str(self.text(start, start + skip)));
            }
            if let Some(format) = self.trailing_raw_attr() {
                out.push(Inline::raw_inline(self.p.raw_format(&format, &body), body));
            } else {
                out.push(Inline::code(attr.unwrap_or_default(), body));
            }
            return;
        }
        self.i = start + run;
        out.push(Inline::Str(self.text(start, start + run)));
    }

    fn trailing_raw_attr(&mut self) -> Option<Text> {
        if !self.ext(Extension::RawAttribute) || self.cur_byte() != Some(b'{') {
            return None;
        }
        let mut k = self.i + 1;
        while let Some(c) = self.s.char_at(k) {
            if !c.is_whitespace() {
                break;
            }
            k += c.len_utf8();
        }
        if self.s.byte(k) != Some(b'=') {
            return None;
        }
        let start = k + 1;
        k = start;
        while let Some(c) = self.s.char_at(k) {
            if !(c.is_alphanumeric() || c == '_' || c == '-') {
                break;
            }
            k += c.len_utf8();
        }
        let name_end = k;
        while let Some(c) = self.s.char_at(k) {
            if !c.is_whitespace() {
                break;
            }
            k += c.len_utf8();
        }
        if name_end == start || self.s.byte(k) != Some(b'}') {
            return None;
        }
        let name = self.text(start, name_end);
        self.i = k + 1;
        Some(name)
    }

    pub(super) fn caret(&mut self, out: &mut Vec<Inline>) -> bool {
        if self.s.byte(self.i + 1) == Some(b'[') && self.ext(Extension::InlineNotes) {
            let Some(close) = self.matching_bracket(self.i + 1) else {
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
        if let Some(mut contents) = contents {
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

    pub(super) fn tilde(&mut self, out: &mut Vec<Inline>) -> bool {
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
        let mut inner = Inl::new(&mut *self.p, window, ix, self.in_link, self.depth);
        inner.window = self.window;
        inner.scripts = self.scripts + 1;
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
            match (c, next) {
                ('\\', Some(e)) if e != ' ' && self.escapable(e) => {
                    out.push(e);
                    rest = rest.get(1 + e.len_utf8()..).unwrap_or("");
                }
                ('&', _) if let Some((text, len)) = entity_at(rest) => {
                    out.push_str(&text);
                    rest = rest.get(len..).unwrap_or("");
                }
                _ => {
                    out.push(c);
                    rest = rest.get(c.len_utf8()..).unwrap_or("");
                }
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

    pub(super) fn mark(&mut self, out: &mut Vec<Inline>) -> bool {
        self.delimited(
            2,
            Stop::Mark,
            |xs| Inline::span(Attr::new("", vec!["mark".into()], vec![]), xs),
            out,
        )
    }

    pub(super) fn double_quoted(&mut self, out: &mut Vec<Inline>) -> bool {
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
    pub(super) fn note_crossing(&mut self, crosses: bool) {
        if crosses && self.window == Window::Element && self.closing == 0 {
            self.p.crossing_closers += 1;
        }
    }

    pub(super) fn single_quote(&mut self, out: &mut Vec<Inline>) {
        let start = self.i;
        if !is_alnum(self.prev())
            && !is_space(self.peek(1))
            && !(matches!(self.prev(), Some('*' | '_')) && is_alnum(self.peek(1)))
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

    pub(super) fn dash(&mut self, out: &mut Vec<Inline>) -> bool {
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
}

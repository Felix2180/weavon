use super::*;

impl<'s> Inl<'_, 's> {
    /// Returns the exclusive end index from `from` up to the next `>` (included),
    /// but not past the next `<`. A tag or an automatic link fits in this window.
    fn tag_window_end(&mut self, from: usize) -> usize {
        let end = if self.s.get(from + 1..from + 4) == Some(&['!', '-', '-']) {
            self.find_pattern("-->", from + 4)
                .map_or(from + 4, |k| k + 3)
        } else if self.s.get(from + 1) == Some(&'?') {
            self.find(Find::Char('>'), from + 2)
                .map_or(from + 2, |k| k + 1)
        } else {
            let mut k = from + 1;
            loop {
                let gt = self.find(Find::Char('>'), k).unwrap_or(self.s.len());
                let lt = self.find(Find::Char('<'), k).unwrap_or(self.s.len());
                let dq = self.find(Find::Char('"'), k).unwrap_or(self.s.len());
                let sq = self.find(Find::Char('\''), k).unwrap_or(self.s.len());
                let quote = dq.min(sq);
                if quote < gt && quote < lt {
                    let mark = if quote == dq { '"' } else { '\'' };
                    match self.find(Find::Char(mark), quote + 1) {
                        Some(close) => k = close + 1,
                        None => break if gt < lt { gt + 1 } else { lt },
                    }
                    continue;
                }
                break if gt < lt { gt + 1 } else { lt };
            }
        };
        end.min(self.s.len())
    }

    /// Returns the start of the `</span>` tag that closes the `<span>` tag at `open`.
    /// One pass over the tags of the text matches each opening tag.
    fn span_close(&mut self, open: usize) -> Option<usize> {
        if self.ix.tables.borrow().spans.is_none() {
            let spans = self.widened(|inl| inl.span_tags(0, |_, _| false));
            self.ix.tables.borrow_mut().spans = Some(spans);
        }
        let close = self.ix.tables.borrow().spans.as_ref()?.get(&open).copied();
        #[cfg(test)]
        crate::check_cache(&close, || {
            let mut plain = None;
            self.widened(|inl| {
                inl.span_tags(open, |o, c| {
                    if o == open {
                        plain = Some(c);
                    }
                    o == open
                })
            });
            plain
        });
        close.filter(|c| *c < self.s.hi)
    }

    /// Matches the `<span>` tags from `from` on, with the token boundaries of
    /// the inline parse: a tag in an escape, a code span, a math span, a
    /// comment or an attribute value does not count. `done` gets each
    /// opening tag and the start of its closing tag; the scan stops when it
    /// returns true.
    fn span_tags(
        &mut self,
        from: usize,
        mut done: impl FnMut(usize, usize) -> bool,
    ) -> HashMap<usize, usize> {
        let mut matches = HashMap::new();
        let mut stack: Vec<usize> = Vec::new();
        let text = self.text(self.s.lo, self.s.hi);
        let lines: Vec<crate::block::Ln> = text
            .split('\n')
            .map(|t| crate::block::Ln::new(t, 0))
            .collect();
        let mut offsets = Vec::with_capacity(lines.len());
        let mut offset = 0;
        for line in &lines {
            offsets.push(offset);
            offset += line.t().len() + 1;
        }
        let mut char_bytes: Vec<usize> = text.char_indices().map(|(i, _)| i).collect();
        char_bytes.push(text.len());
        let view = crate::tokens::View {
            lines: &lines,
            at: 0,
        };
        let rules = crate::tokens::TokenRules::from_extensions(self.p.exts, true);
        let mut tokens = crate::tokens::TokenIndex::default();
        let mut k = from;
        let mut j = 0;
        while let Some(&c) = self.s.get(k) {
            crate::step(1);
            let byte = char_bytes[k - self.s.lo];
            while offsets.get(j + 1).is_some_and(|start| *start <= byte) {
                j += 1;
            }
            let here = (j, byte - offsets[j]);
            let to_char = |(line, at): (usize, usize)| {
                let absolute = offsets[line] + at;
                self.s.lo + char_bytes.partition_point(|b| *b < absolute)
            };
            if let Some(end) = tokens.end(view, here, rules) {
                k = to_char(end);
                continue;
            }
            match c {
                '\\' => k += 2,
                '<' => {
                    let Some(end) = tokens.tag_end(view, here) else {
                        k += 1;
                        continue;
                    };
                    let end_byte = offsets[end.0] + end.1;
                    let tag = text.get(byte..end_byte).unwrap_or("");
                    let lower = tag.to_ascii_lowercase();
                    if names_tag(&lower, "</span") {
                        if let Some(o) = stack.pop() {
                            matches.insert(o, k);
                            if done(o, k) {
                                break;
                            }
                        }
                    } else if names_tag(&lower, "<span") && !tag.ends_with("/>") {
                        stack.push(k);
                    }
                    k = to_char(end);
                }
                _ => k += 1,
            }
        }
        matches
    }

    fn fill_brackets(&mut self) {
        let mut matches = {
            let mut tables = self.ix.tables.borrow_mut();
            let mut buf = std::mem::take(&mut tables.brackets);
            buf.clear();
            buf.resize(self.s.len(), u32::MAX);
            buf
        };
        let mut stack = {
            let mut tables = self.ix.tables.borrow_mut();
            let mut s = std::mem::take(&mut tables.pair_stack);
            s.clear();
            s
        };
        let mut k = 0;
        while let Some(&c) = self.s.get(k) {
            match c {
                '\\' => {
                    k += 2;
                    continue;
                }
                '`' => {
                    let mut n = 0;
                    while self.s.get(k + n) == Some(&'`') {
                        n += 1;
                    }
                    k = (1..=n)
                        .rev()
                        .find_map(|size| self.code_closer(k + n - 1, size).map(|end| end + size))
                        .unwrap_or(k + n);
                    continue;
                }
                '<' => {
                    let end = self.tag_window_end(k);
                    let mut scratch = std::mem::take(&mut self.p.scratch);
                    self.text_into(k, end, &mut scratch);
                    let tag_chars = html_tag_len(&scratch)
                        .or_else(|| autolink_len(&scratch))
                        .map(|len| scratch.get(..len).map_or(1, |t| t.chars().count()));
                    self.p.scratch = scratch;
                    if let Some(advance) = tag_chars {
                        k += advance;
                        continue;
                    }
                }
                // A `]` in math is no bracket (oracle: `[link $(0,1]$](url)`
                // and `[a $$x $ y] z$$ b](u)`).
                '$' if self.ext(Extension::TexMathDollars) => {
                    if let Some(span) = self.math_span(k) {
                        k = span.end;
                        continue;
                    }
                }
                '[' => stack.push(k),
                ']' => {
                    if let Some(open) = stack.pop()
                        && let Some(slot) = matches.get_mut(open)
                    {
                        *slot = u32::try_from(k).unwrap_or(u32::MAX);
                    }
                }
                _ => {}
            }
            k += 1;
        }
        let mut tables = self.ix.tables.borrow_mut();
        tables.brackets = matches;
        tables.pair_stack = stack;
        tables.brackets_ready = true;
    }

    pub(super) fn trailing_attr(&mut self, extension: Extension) -> Option<Attr> {
        if !self.ext(extension) || self.cur() != Some('{') {
            return None;
        }
        let (attr, end) = self.attrs_at(self.i)?;
        self.i = end;
        Some(attr)
    }

    /// Parses an attribute block `{#id .class key=value}` that starts at
    /// `from`, and returns it with the position after the `}`. The parser
    /// reads the text in place; a quoted value ends at the next unescaped
    /// quote, which the cached search finds.
    pub(super) fn attrs_at(&mut self, from: usize) -> Option<(Attr, usize)> {
        if self.s.get(from) != Some(&'{') {
            return None;
        }
        let ident =
            |c: char| c.is_alphanumeric() || matches!(c, '-' | '_' | ':' | '.') || !c.is_ascii();
        let mut attr = Attr::default();
        let mut k = from + 1;
        loop {
            while self.s.get(k).is_some_and(|c| c.is_whitespace()) {
                k += 1;
            }
            let c = *self.s.get(k)?;
            match c {
                '}' => return Some((attr, k + 1)),
                '=' if k == from + 1 => return None,
                '#' | '.' => {
                    let start = k + 1;
                    k = start;
                    while self.s.get(k).is_some_and(|c| ident(*c)) {
                        k += 1;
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
                    .get(k + 1)
                    .is_some_and(|c| c.is_whitespace() || *c == '}') =>
                {
                    attr.classes.push("unnumbered".into());
                    k += 1;
                }
                _ => {
                    let start = k;
                    while self.s.get(k).is_some_and(|c| ident(*c) || *c == ':') {
                        k += 1;
                    }
                    if k == start || self.s.get(k) != Some(&'=') {
                        return None;
                    }
                    let key = self.text(start, k);
                    k += 1;
                    let value = match self.s.get(k).copied() {
                        Some(q @ ('"' | '\'')) => {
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
                                let ch = *self.s.get(j)?;
                                let next = self.s.get(j + 1).copied();
                                if ch == '\n' {
                                    // A line break is a space, but not
                                    // before the first visible character.
                                    if !visible {
                                        return None;
                                    }
                                    v.push(' ');
                                    j += 1;
                                    continue;
                                }
                                visible |= !SPACE.contains(&ch);
                                if ch == '\\'
                                    && j + 1 < end
                                    && next.is_some_and(|n| self.escapable(n))
                                {
                                    v.push(next?);
                                    j += 2;
                                } else {
                                    v.push(ch);
                                    j += 1;
                                }
                            }
                            k = end + 1;
                            decode_entities(&v)
                        }
                        _ => {
                            let mut v = Text::default();
                            while let Some(&ch) = self.s.get(k) {
                                if ch.is_whitespace() || ch == '}' {
                                    break;
                                }
                                let next = self.s.get(k + 1).copied();
                                if ch == '\\'
                                    && next.is_some_and(|n| {
                                        n.is_ascii_punctuation() && self.escapable(n)
                                    })
                                {
                                    v.push(next?);
                                    k += 2;
                                } else {
                                    v.push(ch);
                                    k += 1;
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

    /// Finds the `]` that matches the `[` at `open` and returns its index.
    pub(super) fn matching_bracket(&mut self, open: usize) -> Option<usize> {
        if !self.ix.tables.borrow().brackets_ready {
            self.widened(Self::fill_brackets);
        }
        let close = *self.ix.tables.borrow().brackets.get(open)?;
        self.inside(close)
    }

    pub(super) fn bracket(&mut self, image: bool, out: &mut Vec<Inline>) -> bool {
        let open = if image { self.i + 1 } else { self.i };
        let Some(close) = self.matching_bracket(open) else {
            let crosses = self
                .ix
                .tables
                .borrow()
                .brackets
                .get(open)
                .copied()
                .is_some_and(|k| k != u32::MAX);
            self.note_crossing(crosses);
            return false;
        };
        // Inside a link, a bracket can only be a note, a citation or a wiki
        // link. Without a copy of each label, nested brackets stay linear.
        if self.in_link
            && !image
            && self.s.get(close + 1) != Some(&'{')
            && !matches!(self.s.get(open + 1), Some('^' | '['))
            && self
                .find(Find::Char('@'), open + 1)
                .is_none_or(|at| at > close)
        {
            return false;
        }
        if !image && self.ext(Extension::Footnotes) && self.s.get(open + 1) == Some(&'^') {
            let mut scratch = std::mem::take(&mut self.p.scratch);
            self.text_into(open + 2, close, &mut scratch);
            if self.p.in_note {
                if let Some((k, _)) = self.p.notes.get_key_value(scratch.as_str()) {
                    self.p.used_notes.push(Rc::clone(k));
                }
                self.p.scratch = scratch;
                return false;
            }
            if let Some((k, (_, bytes))) = self.p.notes.get_key_value(scratch.as_str()) {
                let bytes = *bytes;
                let key_rc = Rc::clone(k);
                self.i = close + 1;
                self.p.used_notes.push(key_rc);
                if self.p.counting {
                    self.p.note_number += 1;
                    self.p.scratch = scratch;
                    return true;
                }
                if !self.p.charge_expansion(bytes) {
                    self.p.scratch = scratch;
                    return true;
                }
                let entry = self
                    .p
                    .notes
                    .get(scratch.as_str())
                    .map(|(body, _)| match body {
                        crate::block::NoteBody::Blocks(blocks) => Ok(blocks.clone()),
                        crate::block::NoteBody::PlainLine(src, start, end) => {
                            Err((Rc::clone(src), *start, *end))
                        }
                    });
                self.p.scratch = scratch;
                let Some(entry) = entry else {
                    return false;
                };
                match entry {
                    Ok(blocks) => {
                        let note = self.note(blocks);
                        out.push(note);
                    }
                    Err((src, start, end)) => {
                        self.p.note_number += 1;
                        let text = src.get(start..end).unwrap_or("");
                        let saved_depth = self.p.depth;
                        self.p.depth = self.depth;
                        let inlines = self.p.parse_inlines(text);
                        self.p.depth = saved_depth;
                        out.push(Inline::Note(vec![Block::Para(inlines)]));
                    }
                }
                return true;
            }
            // A reference to a note with no definition is text, and it
            // takes a note number.
            let valid_missing = !scratch.is_empty()
                && !scratch.contains(|c: char| c.is_whitespace() || matches!(c, '^' | '[' | ']'));
            if valid_missing {
                let mut text = Text::with_capacity(scratch.len() + 3);
                text.push_str("[^");
                text.push_str(&scratch);
                text.push(']');
                self.p.scratch = scratch;
                self.i = close + 1;
                self.p.note_number += 1;
                out.push(Inline::Str(text));
                return true;
            }
            self.p.scratch = scratch;
        }
        if image && self.ext(Extension::Footnotes) && self.s.get(open + 1) == Some(&'^') {
            return false;
        }
        let after = self.s.get(close + 1).copied();
        if after == Some('(') && self.inline_link(image, open, close, out) {
            return true;
        }
        if !image
            && after == Some('{')
            && self.ext(Extension::BracketedSpans)
            && let Some((attr, end)) = self.attrs_at(close + 1)
        {
            let inline = self.bracketed_span(attr, open + 1..close);
            self.i = end;
            out.push(inline);
            return true;
        }
        if image
            && after == Some('{')
            && self.ext(Extension::LinkAttributes)
            && let Some((_, end)) = self.attrs_at(close + 1)
        {
            self.count_label_notes(open);
            let mut local = vec![Inline::Str("!".into())];
            local.extend(self.bracket_text(open + 1..close));
            self.i = end;
            out.extend(merge(local));
            return true;
        }
        if (self.ext(Extension::WikilinksTitleAfterPipe)
            || self.ext(Extension::WikilinksTitleBeforePipe))
            && (!self.in_link || image)
            && close > open + 2
            && self.s.get(open + 1) == Some(&'[')
            && self.s.get(close - 1) == Some(&']')
        {
            let inner = self.text(open + 2, close - 1);
            let (url, title) = match inner.split_once('|') {
                Some((a, b)) if self.ext(Extension::WikilinksTitleAfterPipe) => {
                    (Text::new(a), Text::new(b))
                }
                Some((a, b)) => (Text::new(b), Text::new(a)),
                None => (inner.clone(), inner.clone()),
            };
            self.i = close + 1;
            let text = self.sub(title.trim_matches(SPACE), true);
            let attr = Attr::new("", vec!["wikilink".into()], vec![]);
            let target = Target::new(url.trim_matches(SPACE), "");
            out.push(if image {
                Inline::image(attr, text, target)
            } else {
                Inline::link(attr, text, target)
            });
            return true;
        }
        if self.reference_link(image, open, close, out) {
            return true;
        }
        if !image
            && (after != Some('[') || self.s.get(close + 2) == Some(&']'))
            && self.ext(Extension::Citations)
            && self
                .find(Find::Char('@'), open + 1)
                .is_some_and(|at| at < close)
        {
            let mut label_buf = std::mem::take(&mut self.p.scratch);
            self.text_into(open + 1, close, &mut label_buf);
            let cites = if label_buf.contains(';') {
                let parts = split_citations(&label_buf);
                self.citations(&parts)
            } else {
                self.citations(&[label_buf.as_str()])
            };
            if let Some(cites) = cites {
                self.text_into(self.i, close + 1, &mut label_buf);
                let fallback = raw_content(&label_buf);
                self.p.scratch = label_buf;
                self.i = close + 1;
                out.push(Inline::cite(cites, fallback));
                return true;
            }
            self.p.scratch = label_buf;
        }
        if image || self.in_link {
            return false;
        }
        // A bracket that is not a link keeps its brackets, and its content
        // is parsed on its own, so that a delimiter inside cannot close an
        // emphasis outside. The label of a reference link with no definition
        // is text in the same way, so that `[a][b](u)` has no link.
        let mut local = self.bracket_text(open + 1..close);
        let mut last = close;
        // An empty second label stays for the next parse when the empty
        // reference exists: `[a][]` is the text `[a]` and a link.
        let second = self
            .second_label(close)
            .filter(|&(start, end)| end > start + 1 || !self.p.refs.contains_key(""));
        if let Some((start, label_end)) = second {
            if start > close + 1
                && !self
                    .s
                    .get(close + 1..start)
                    .is_some_and(|sl| sl.contains(&'\n'))
            {
                local.push(Inline::Space);
            }
            local.extend(self.bracket_text(start + 1..label_end));
            last = label_end;
        }
        // With link attributes, a reference link with no definition keeps
        // its text and loses its attributes; a single bracket only when
        // bracketed spans are off.
        let end = if self.s.get(last + 1) == Some(&'{')
            && self.ext(Extension::LinkAttributes)
            && (second.is_some() || !self.ext(Extension::BracketedSpans))
        {
            self.attrs_at(last + 1).map(|(_, end)| end)
        } else {
            None
        };
        self.i = end.unwrap_or(last + 1);
        out.extend(merge(local));
        true
    }

    pub(super) fn window(&self, range: Range<usize>) -> Chars<'s> {
        Chars {
            all: self.s.all,
            lo: range.start,
            hi: range.end,
        }
    }

    pub(super) fn shared_index(&self) -> Index {
        Index {
            tables: Rc::clone(&self.ix.tables),
            memo: HashMap::new(),
        }
    }

    fn bracketed_span(&mut self, mut attr: Attr, range: Range<usize>) -> Inline {
        let limit = self.p.max_depth.saturating_sub(self.depth) + 1;
        let mut wrappers = Vec::new();
        attr.classes.retain(|class| {
            let wrap = match class.as_str() {
                "smallcaps" => Inline::SmallCaps as fn(Vec<Inline>) -> Inline,
                "underline" | "ul" => Inline::Underline,
                _ => return true,
            };
            if wrappers.len() == limit {
                return true;
            }
            wrappers.push(wrap);
            false
        });
        let keep_span = attr != Attr::default();
        let extra_depth = (wrappers.len() + usize::from(keep_span)).saturating_sub(1);
        self.depth += extra_depth;
        let inner = self.sub_window(range, false, Window::Content);
        self.depth -= extra_depth;
        let Some(first) = wrappers.first().copied() else {
            return make_span(attr, inner);
        };
        let inner = wrappers[1..]
            .iter()
            .rev()
            .fold(inner, |content, wrap| vec![wrap(content)]);
        let inline = first(inner);
        if keep_span {
            Inline::span(attr, vec![inline])
        } else {
            inline
        }
    }

    /// Parses the window `range` of this buffer as a separate text.
    pub(super) fn sub_window(
        &mut self,
        range: Range<usize>,
        in_link: bool,
        kind: Window,
    ) -> Vec<Inline> {
        crate::step(1);
        let window = self.window(range);
        let ix = self.shared_index();
        self.p
            .parse_window(window, ix, in_link || self.in_link, kind, self.depth)
    }

    pub(super) fn sub(&mut self, text: &str, in_link: bool) -> Vec<Inline> {
        self.p
            .parse_inlines_in(text, in_link || self.in_link, self.depth)
    }

    pub(super) fn angle(&mut self, out: &mut Vec<Inline>) -> bool {
        let win_end = self.tag_window_end(self.i);
        let mut rest = std::mem::take(&mut self.p.scratch);
        self.text_into(self.i, win_end, &mut rest);
        if let Some(len) = autolink_len(&rest) {
            let Some(raw) = rest.get(..len) else {
                self.p.scratch = rest;
                return false;
            };
            self.i += raw.chars().count();
            if self.in_link {
                let text = Text::new(raw);
                self.p.scratch = rest;
                out.push(Inline::Str(text));
                return true;
            }
            let Some(body) = raw.get(1..len - 1) else {
                self.p.scratch = rest;
                return false;
            };
            let inner = Text::new(decode_entities_cow(body).as_ref());
            self.p.scratch = rest;
            let (class, url) = if inner.contains(':') && !is_email(&inner) {
                ("uri", Text::new(escape_uri_cow(&inner).as_ref()))
            } else {
                let esc = escape_uri_cow(&inner);
                let mut u = Text::with_capacity(7 + esc.len());
                u.push_str("mailto:");
                u.push_str(&esc);
                ("email", u)
            };
            let mut attr = Attr::new("", vec![class.into()], vec![]);
            if let Some(extra) = self.trailing_attr(Extension::LinkAttributes) {
                attr = extra;
            }
            out.push(Inline::link(
                attr,
                vec![Inline::Str(inner)],
                Target::new(url, ""),
            ));
            return true;
        }
        if !self.ext(Extension::RawHtml) && !self.ext(Extension::NativeSpans) {
            self.p.scratch = rest;
            return false;
        }
        if self.window != Window::Text && self.p.ends_inline_text(&rest) {
            self.p.scratch = rest;
            self.s.hi = self.i;
            self.p.block_tag_cuts += 1;
            return true;
        }
        let Some(len) = html_tag_len(&rest) else {
            self.p.scratch = rest;
            return false;
        };
        let Some(tag_slice) = rest.get(..len) else {
            self.p.scratch = rest;
            return false;
        };
        let tag = Text::new(tag_slice);
        self.p.scratch = rest;
        if self.ext(Extension::NativeSpans)
            && names_tag(&tag.to_ascii_lowercase(), "<span")
            && !tag.ends_with("/>")
        {
            let tag_end = self.i + tag.chars().count();
            if let Some(close) = self.span_close(self.i) {
                let close_end = self
                    .find(Find::Char('>'), close)
                    .map_or(self.s.len(), |k| k + 1);
                let counts =
                    |p: &Parser| (p.emphasis_failures, p.block_tag_cuts, p.crossing_closers);
                let failures = counts(self.p);
                let content = self.sub_window(tag_end..close, false, Window::Element);
                // An emphasis with no closer, a bracket or a quote whose
                // closer follows would take the closing tag, and a block tag
                // ends the content before it, so the tags stay raw HTML.
                if counts(self.p) == failures {
                    let attr = html_attr(&tag);
                    self.i = close_end;
                    out.push(make_span(attr, content));
                    return true;
                }
            }
        }
        if !self.ext(Extension::RawHtml) {
            return false;
        }
        self.i += tag.chars().count();
        out.push(Inline::raw_inline(Format::new("html"), tag));
        true
    }
}

/// Tells whether the lowercase tag text `lower` starts with `start` (`<span`
/// or `</span`) and the tag name ends there.
fn names_tag(lower: &str, start: &str) -> bool {
    lower.strip_prefix(start).is_some_and(|rest| {
        rest.chars()
            .next()
            .is_none_or(|c| c.is_whitespace() || matches!(c, '/' | '>'))
    })
}

/// Makes a span, or `Underline` or `SmallCaps` for the classes that Pandoc maps to them.
fn make_span(attr: Attr, inner: Vec<Inline>) -> Inline {
    if attr.id.is_empty() && attr.attributes.is_empty() {
        match attr.classes.as_slice() {
            [c] if c == "underline" || c == "ul" => return Inline::Underline(inner),
            [c] if c == "smallcaps" => return Inline::SmallCaps(inner),
            _ => {}
        }
    }
    if attr.id.is_empty()
        && attr.classes.is_empty()
        && let [(k, v)] = attr.attributes.as_slice()
        && k == "style"
        && v.replace(' ', "").trim_end_matches(';') == "font-variant:small-caps"
    {
        return Inline::SmallCaps(inner);
    }
    Inline::span(attr, inner)
}

/// Parses an attribute block `{#id .class key=value}` at the start of `s`.
/// Returns the attributes and the byte length of the block.
pub(crate) fn parse_attributes(s: &str, escapable: impl Fn(u8) -> bool) -> Option<(Attr, usize)> {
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

use super::*;

impl Inl<'_> {
    fn is_special(&self, c: char) -> bool {
        matches!(
            c,
            ' ' | '\t'
                | '\n'
                | '\\'
                | '*'
                | '_'
                | '`'
                | '['
                | ']'
                | '!'
                | '^'
                | '~'
                | '<'
                | '$'
                | '&'
                | '@'
                | '"'
                | '\''
                | '-'
                | '.'
                | '='
                | ':'
        ) || (c == '{' && self.ext(Extension::XCriticmarkup))
    }

    pub(super) fn str_run(&mut self, out: &mut Vec<Inline>) {
        let start = self.i;
        // A bare URI can start at each letter or digit after another character.
        let uris = self.ext(Extension::AutolinkBareUris);
        self.i += 1;
        while let Some(c) = self.cur() {
            if self.is_special(c) || (uris && c.is_alphanumeric() && !is_alnum(self.prev())) {
                break;
            }
            self.i += 1;
        }
        out.push(Inline::Str(self.text(start, self.i)));
    }

    pub(super) fn whitespace(&mut self, out: &mut Vec<Inline>) {
        let start = self.i;
        while matches!(self.cur(), Some(' ' | '\t')) {
            self.i += 1;
        }
        if self.cur() == Some('\n') {
            if self.i - start >= 2 && self.text_at(self.i + 1) {
                self.i += 1;
                self.skip_spaces();
                return out.push(Inline::LineBreak);
            }
            return self.newline(out);
        }
        out.push(Inline::Space);
    }

    /// Tells whether text follows at `k`, so that a line break before `k`
    /// is not at the end. A window in brackets or in a native span ends
    /// before its closer, so text always follows it.
    fn text_at(&self, k: usize) -> bool {
        k < self.s.len() || self.window != Window::Text
    }

    fn skip_spaces(&mut self) {
        while matches!(self.cur(), Some(' ' | '\t')) {
            self.i += 1;
        }
    }

    pub(super) fn newline(&mut self, out: &mut Vec<Inline>) {
        let before = self.prev();
        self.i += 1;
        self.skip_spaces();
        // A soft break at the end of a bracket is dropped; a native span
        // ends before its closing tag, so it keeps the break.
        if self.i >= self.s.len() && self.window != Window::Element {
            return;
        }
        if self.ext(Extension::HardLineBreaks) {
            return out.push(Inline::LineBreak);
        }
        if self.ext(Extension::IgnoreLineBreaks) {
            return;
        }
        if self.ext(Extension::EastAsianLineBreaks)
            && before.is_some_and(is_east_asian)
            && self.cur().is_some_and(is_east_asian)
        {
            return out.push(Inline::RawInline(Format::new(NOTHING), Text::new()));
        }
        out.push(Inline::SoftBreak);
    }

    pub(super) fn escapable(&self, c: char) -> bool {
        if self.ext(Extension::AllSymbolsEscapable) {
            !c.is_alphanumeric() && !c.is_whitespace() || c == ' '
        } else {
            "\\`*_{}[]()>#+-.!".contains(c)
                || (self.ext(Extension::AngleBracketsEscapable) && (c == '<' || c == '>'))
        }
    }

    pub(super) fn escape(&mut self) -> Vec<Inline> {
        let next = self.peek(1);
        if self.ext(Extension::TexMathDoubleBackslash)
            && next == Some('\\')
            && matches!(self.peek(2), Some('(' | '['))
            && let Some(out) = self.backslash_math(2)
        {
            return out;
        }
        if self.ext(Extension::TexMathSingleBackslash)
            && matches!(next, Some('(' | '['))
            && let Some(out) = self.backslash_math(1)
        {
            return out;
        }
        match next {
            None if self.ext(Extension::EscapedLineBreaks) => {
                self.i += 1;
                vec![Inline::LineBreak]
            }
            Some('\n') if self.ext(Extension::EscapedLineBreaks) && self.text_at(self.i + 2) => {
                self.i += 2;
                self.skip_spaces();
                vec![Inline::LineBreak]
            }
            Some(' ') if self.ext(Extension::AllSymbolsEscapable) => {
                self.i += 2;
                vec![Inline::Str("\u{a0}".into())]
            }
            Some('.') if self.ext(Extension::Smart) => {
                self.i += 2;
                vec![Inline::Str(format!("{ESCAPED_PERIOD}."))]
            }
            Some(c) if self.escapable(c) => {
                self.i += 2;
                vec![Inline::Str(c.to_string())]
            }
            Some(c) if c.is_alphabetic() && self.ext(Extension::RawTex) => {
                if let Some(out) = self.raw_tex() {
                    return out;
                }
                self.i += 1;
                vec![Inline::Str("\\".into())]
            }
            _ => {
                self.i += 1;
                vec![Inline::Str("\\".into())]
            }
        }
    }

    /// Reads raw TeX with `weavon_latex_reader::raw_tex_inline`. An
    /// environment reaches its end; a command reads a bounded text.
    fn raw_tex(&mut self) -> Option<Vec<Inline>> {
        let start = self.i;
        let (text, raw) = if self.starts_with("\\begin{") {
            let close = self.find(Find::Char('}'), start + 7)?;
            let env = self.text(start + 7, close);
            let pos = self.env_end(&env, close)?;
            let text = self.text(start, pos + env.chars().count() + 6);
            let raw = weavon_latex_reader::raw_tex_inline(&text)?;
            (text, raw)
        } else {
            if self.starts_with("\\end")
                && !self.s.get(start + 4).is_some_and(|c| c.is_alphabetic())
            {
                return None;
            }
            // A short text first: most commands end in it. A command that
            // fails there or reaches its end reads the long text, when a
            // closing brace can follow.
            let short_end = (start + 64).min(self.s.hi);
            let short = self.text(start, short_end);
            let long_helps = short_end < self.s.hi && self.find(Find::Char('}'), start).is_some();
            match weavon_latex_reader::raw_tex_inline(&short) {
                Some(raw) if raw.len < short.len() || !long_helps => (short, raw),
                None if !long_helps => return None,
                _ => {
                    let text = self.text(start, (start + RAW_TEX_WINDOW).min(self.s.hi));
                    let raw = weavon_latex_reader::raw_tex_inline(&text)?;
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
            return Some(Vec::new());
        }
        let content = if raw.kind == RawKind::Definition {
            self.p.define_macros(&raw.text);
            raw.text
        } else {
            let mut expanded = self.p.expand_raw_inline(&raw.text);
            if expanded != raw.text {
                let trimmed = raw.text.trim_end_matches([' ', '\t']);
                if !expanded.ends_with(char::is_whitespace) {
                    expanded.push_str(&raw.text[trimmed.len()..]);
                }
            }
            expanded
        };
        self.i = start + text.get(..raw.len)?.chars().count();
        Some(vec![Inline::RawInline(Format::new("tex"), content)])
    }

    fn backslash_math(&mut self, slashes: usize) -> Option<Vec<Inline>> {
        let open = self.peek(slashes)?;
        let (close, kind) = if open == '(' {
            (')', MathType::InlineMath)
        } else {
            (']', MathType::DisplayMath)
        };
        let closer: Text = format!("{}{close}", "\\".repeat(slashes));
        let start = self.i + slashes + 1;
        let pos = self.find_pattern(&closer, start)?;
        let body = self.text(start, pos);
        self.i = pos + closer.chars().count();
        let body = self.p.expand_math(body.trim_matches(SPACE));
        Some(vec![Inline::Math(kind, body)])
    }

    /// Returns the first `\end{env}` after `from`. One pass collects the
    /// positions of each `\end{...}` by environment name.
    fn env_end(&mut self, env: &str, from: usize) -> Option<usize> {
        if self.ix.tables.borrow().env_ends.is_none() {
            let ends = self.widened(Self::env_ends);
            self.ix.tables.borrow_mut().env_ends = Some(ends);
        }
        let end = format!("\\end{{{env}}}").chars().count();
        let tables = self.ix.tables.borrow();
        let list = tables.env_ends.as_ref()?.get(env)?;
        let index = list.partition_point(|p| *p < from);
        list.get(index).copied().filter(|p| p + end <= self.s.hi)
    }

    fn env_ends(&mut self) -> HashMap<Text, Vec<usize>> {
        {
            let mut ends: HashMap<Text, Vec<usize>> = HashMap::new();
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
                    ends.entry(self.text(name_start, close))
                        .or_default()
                        .push(pos);
                }
                k = pos + 1;
            }
            ends
        }
    }

    pub(super) fn dollar_math(&mut self) -> Option<Vec<Inline>> {
        let span = self.math_span(self.i)?;
        self.i = span.end;
        let body = self.text(span.body.start, span.body.end);
        if span.display {
            let body = self.p.expand_math(body.trim_matches(SPACE));
            return Some(vec![Inline::Math(MathType::DisplayMath, body)]);
        }
        let body = if span.after_comment {
            body.trim_end_matches(SPACE)
        } else {
            &body
        };
        let body = self.p.expand_math(body);
        Some(vec![Inline::Math(MathType::InlineMath, body)])
    }

    /// Finds the math span that starts with the `$` at `at` in the window:
    /// A display span with content, or an inline span with no space after
    /// the opener, no space before the closer (outside a TeX comment), no
    /// digit after it and no blank line in it. The inline parse and the
    /// bracket index use this check, so that they agree. The finds and the
    /// comment ends are cached, so the scans of one text take linear time.
    pub(super) fn math_span(&mut self, at: usize) -> Option<MathSpan> {
        if self.s.get(at + 1) == Some(&'$') {
            let start = at + 2;
            let k = self.find(Find::DoubleDollar, start)?;
            if start == k {
                return None;
            }
            return Some(MathSpan {
                display: true,
                body: start..k,
                after_comment: false,
                end: k + 2,
            });
        }
        if self.s.get(at + 1).is_none_or(|c| c.is_whitespace()) {
            return None;
        }
        let start = at + 1;
        let MathEnd {
            dollar: k,
            after_comment,
        } = self.widened(|inl| inl.inline_math_end(start))?;
        if k >= self.s.hi {
            return None;
        }
        if self.find(Find::BlankLine, start).is_some_and(|b| b < k) {
            return None;
        }
        let before = k.checked_sub(1).and_then(|j| self.s.get(j)).copied();
        if k == start
            || (!after_comment
                && before.is_some_and(char::is_whitespace)
                && k.checked_sub(2).and_then(|j| self.s.get(j)) != Some(&'\\'))
            || self.s.get(k + 1).is_some_and(char::is_ascii_digit)
        {
            return None;
        }
        Some(MathSpan {
            display: false,
            body: start..k,
            after_comment,
            end: k + 1,
        })
    }

    fn inline_math_end(&mut self, mut from: usize) -> Option<MathEnd> {
        let tables = Rc::clone(&self.ix.tables);
        let mut comments = Vec::new();
        let end = loop {
            let Some(at) = self.find_in_buffer(Find::MathBoundary, from) else {
                break None;
            };
            if self.s.get(at) == Some(&'$') {
                break Some(MathEnd {
                    dollar: at,
                    after_comment: at == from && !comments.is_empty(),
                });
            }
            if self.s.get(at) == Some(&'{') {
                let Some(end) = self.math_group_end(at) else {
                    break None;
                };
                from = end + 1;
                continue;
            }
            if let Some(&end) = tables.borrow().math_comments.get(&at) {
                break end;
            }
            comments.push(at);
            let Some(newline) = self.find_in_buffer(Find::Char('\n'), at + 1) else {
                break None;
            };
            from = newline + 1;
        };
        tables
            .borrow_mut()
            .math_comments
            .extend(comments.into_iter().map(|at| (at, end)));
        end
    }

    /// Finds the matching brace without rescanning nested groups.
    fn math_group_end(&mut self, start: usize) -> Option<usize> {
        let tables = Rc::clone(&self.ix.tables);
        if let Some(result) = tables.borrow().math_braces.get(&start) {
            return *result;
        }
        let mut opens = vec![start];
        let mut from = start + 1;
        while let Some(at) = self.find_in_buffer(Find::MathBrace, from) {
            from = at + 1;
            match self.s.get(at) {
                Some('{') => opens.push(at),
                Some('}') => {
                    if let Some(open) = opens.pop() {
                        tables.borrow_mut().math_braces.insert(open, Some(at));
                    }
                    if opens.is_empty() {
                        return Some(at);
                    }
                }
                Some('%') => {
                    let Some(newline) = self.find_in_buffer(Find::Char('\n'), from) else {
                        break;
                    };
                    from = newline + 1;
                }
                _ => {}
            }
        }
        tables
            .borrow_mut()
            .math_braces
            .extend(opens.into_iter().map(|open| (open, None)));
        None
    }

    pub(super) fn entity(&mut self) -> Option<Vec<Inline>> {
        let rest = self.text(self.i, (self.i + 40).min(self.s.len()));
        let (text, len) = entity_at(&rest)?;
        self.i += len;
        Some(vec![Inline::Str(text)])
    }

    pub(super) fn emoji(&mut self) -> Option<Vec<Inline>> {
        let mut k = self.i + 1;
        while self
            .s
            .get(k)
            .is_some_and(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '+' || *c == '-')
        {
            k += 1;
        }
        if self.s.get(k) != Some(&':') || k == self.i + 1 {
            return None;
        }
        let name = self.text(self.i + 1, k);
        let symbol = weavon_core::shared::emoji_from_alias(&name)?;
        self.i = k + 1;
        let attr = Attr::new("", vec!["emoji".into()], vec![("data-emoji".into(), name)]);
        Some(vec![Inline::Span(attr, vec![Inline::Str(symbol.into())])])
    }
}

/// Splits raw citation text into `Str` and `Space` inlines.
pub(super) fn raw_content(raw: &str) -> Vec<Inline> {
    let mut out = Vec::new();
    let mut word = Text::new();
    let mut gap: Option<Inline> = None;
    for c in raw.chars() {
        if c == ' ' || c == '\n' {
            if !word.is_empty() {
                if let Some(g) = gap.take() {
                    out.push(g);
                }
                out.push(Inline::Str(std::mem::take(&mut word)));
                gap = Some(Inline::Space);
            }
            if c == '\n' && gap.is_some() {
                gap = Some(Inline::SoftBreak);
            }
        } else {
            word.push(c);
        }
    }
    if !word.is_empty() {
        if let Some(g) = gap.take() {
            out.push(g);
        }
        out.push(Inline::Str(word));
    }
    out
}

pub(super) fn trim_inlines(mut xs: Vec<Inline>) -> Vec<Inline> {
    while matches!(xs.first(), Some(Inline::Space | Inline::SoftBreak)) {
        xs.remove(0);
    }
    while matches!(xs.last(), Some(Inline::Space | Inline::SoftBreak)) {
        xs.pop();
    }
    xs
}

fn is_east_asian(c: char) -> bool {
    matches!(c as u32, 0x1100..=0x11FF | 0x2E80..=0x9FFF | 0xAC00..=0xD7AF | 0xF900..=0xFAFF | 0xFF00..=0xFFEF | 0x20000..=0x2FFFF)
}

/// Decodes the HTML character reference at the start of `s` and returns its text and char length.
pub(super) fn entity_at(s: &str) -> Option<(Text, usize)> {
    let rest = s.strip_prefix('&')?;
    let semi = rest.find(';')?;
    let name = rest.get(..semi)?;
    let text = if let Some(num) = name.strip_prefix('#') {
        let (digits, hex) = match num.strip_prefix(['x', 'X']) {
            Some(hex) => (hex, true),
            None => (num, false),
        };
        weavon_core::shared::numeric_entity(digits, hex)?.to_string()
    } else {
        if name.is_empty() || !name.chars().all(|c| c.is_ascii_alphanumeric()) {
            return None;
        }
        weavon_core::shared::named_entity(&format!("{name};"))?.to_string()
    };
    Some((text, name.chars().count() + 2))
}

/// Decodes the HTML character references in a string.
pub(crate) fn decode_entities(s: &str) -> Text {
    let mut out = Text::new();
    let mut rest = s;
    while let Some(pos) = rest.find('&') {
        out.push_str(rest.get(..pos).unwrap_or(""));
        let tail = rest.get(pos..).unwrap_or("");
        if let Some((text, len)) = entity_at(tail) {
            out.push_str(&text);
            let bytes: usize = tail.chars().take(len).map(char::len_utf8).sum();
            rest = tail.get(bytes..).unwrap_or("");
        } else {
            out.push('&');
            rest = tail.get(1..).unwrap_or("");
        }
    }
    out.push_str(rest);
    out
}

/// Removes the backslash before each escaped ASCII punctuation character.
pub(crate) fn unescape(s: &str) -> Text {
    let mut out = Text::new();
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\\'
            && let Some(&next) = chars.peek()
            && next.is_ascii_punctuation()
        {
            out.push(next);
            chars.next();
            continue;
        }
        out.push(c);
    }
    out
}

/// Merges adjacent `Str` inlines and white space, and removes white space at the ends.
pub(crate) fn normalize(xs: Vec<Inline>) -> Vec<Inline> {
    let mut out = join_white_space(xs);
    let lead = out
        .iter()
        .take_while(|x| matches!(x, Inline::Space | Inline::SoftBreak))
        .count();
    out.drain(..lead);
    while matches!(out.last(), Some(Inline::Space | Inline::SoftBreak)) {
        out.pop();
    }
    out
}

/// Merges adjacent `Str` inlines and runs of white space, as `normalize`
/// does, without trimming the ends. The merge works in place.
pub(super) fn join_white_space(mut xs: Vec<Inline>) -> Vec<Inline> {
    // `dedup_by` gives each element with the last element that it keeps.
    xs.dedup_by(|x, last| match (last, x) {
        (Inline::Str(a), Inline::Str(b)) => {
            a.push_str(b);
            true
        }
        (last @ Inline::Space, x @ (Inline::SoftBreak | Inline::LineBreak)) => {
            std::mem::swap(last, x);
            true
        }
        (Inline::Space, Inline::Space)
        | (Inline::SoftBreak | Inline::LineBreak, Inline::Space)
        | (Inline::SoftBreak, Inline::SoftBreak) => true,
        (_, Inline::Str(b)) => b.is_empty(),
        _ => false,
    });
    // Only the first element can be an empty `Str`, because `dedup_by`
    // keeps the first element. A `Str` after it merges into it.
    if matches!(xs.first(), Some(Inline::Str(a)) if a.is_empty()) {
        xs.remove(0);
    }
    // The document keeps the list, so it gives back the capacity that the
    // parse and the merge left empty. A shrink in place of a small list can
    // keep its block of memory, so a small list is a copy.
    if xs.capacity() > xs.len() {
        if xs.len() > 512 {
            xs.shrink_to_fit();
        } else {
            let mut exact = Vec::with_capacity(xs.len());
            exact.extend(xs);
            return exact;
        }
    }
    xs
}

/// Tells whether the text of a raw HTML element is one comment. Only such
/// an element goes away with `--strip-comments` (oracle: the comment in
/// `<pre><!-- c --></pre>` stays).
pub(crate) fn is_one_comment(text: &str) -> bool {
    text.trim_matches(SPACE)
        .strip_prefix("<!--")
        .and_then(|rest| rest.find("-->").map(|end| end + 3 == rest.len()))
        .unwrap_or(false)
}

/// Tells whether a block is a raw HTML element that is one comment.
pub(crate) fn is_comment_block(block: &Block) -> bool {
    matches!(block, Block::RawBlock(format, text)
        if format.as_str() == "html" && is_one_comment(text))
}

/// Removes each raw HTML element that is one comment from `xs` and from the
/// inline lists in it (`--strip-comments`). The white space around a removed
/// comment joins: a line break takes a soft break and a space, and a soft
/// break takes a space (oracle: `a <!-- c --> b`, `baz<!-- bim -->boop`).
/// The blocks of a note are stripped when the note is read.
pub(crate) fn strip_comments(xs: Vec<Inline>) -> Vec<Inline> {
    let strip = |c: Vec<Inline>| strip_comments(c);
    let strip_text = |c: Vec<Inline>| {
        let had = c.iter().any(|x| {
            matches!(x, Inline::RawInline(format, text)
                if format.as_str() == "html" && is_one_comment(text))
        });
        let c = strip_comments(c);
        if had { normalize(c) } else { c }
    };
    let mut out: Vec<Inline> = Vec::with_capacity(xs.len());
    let mut removed = false;
    for x in xs {
        crate::step(1);
        out.push(match x {
            Inline::RawInline(format, text)
                if format.as_str() == "html" && is_one_comment(&text) =>
            {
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
            Inline::Link(attr, c, target) => Inline::Link(attr, strip_text(c), target),
            Inline::Image(attr, c, target) => Inline::Image(attr, strip_text(c), target),
            Inline::Span(attr, c) => Inline::Span(attr, strip(c)),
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
            Inline::Cite(citations, c) => Inline::Cite(
                citations
                    .into_iter()
                    .map(|mut citation| {
                        citation.prefix = strip(std::mem::take(&mut citation.prefix));
                        citation.suffix = strip(std::mem::take(&mut citation.suffix));
                        citation
                    })
                    .collect(),
                strip(c),
            ),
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

/// Merges adjacent `Str` inlines and white space, without trimming the ends.
pub(crate) fn merge(xs: Vec<Inline>) -> Vec<Inline> {
    let mut out: Vec<Inline> = Vec::with_capacity(xs.len());
    for x in xs {
        match (out.last_mut(), x) {
            (Some(Inline::Str(a)), Inline::Str(b)) => a.push_str(&b),
            (Some(Inline::Space), Inline::Space) => {}
            (_, Inline::Str(b)) if b.is_empty() => {}
            (_, x) => out.push(x),
        }
    }
    out
}

/// The last characters of the abbreviations, so that most words need no
/// look-up in the set.
#[derive(Default)]
pub(crate) struct AbbreviationEnds {
    ends: Vec<char>,
    /// The empty text is an abbreviation.
    empty: bool,
}

impl AbbreviationEnds {
    pub(crate) fn new(abbreviations: &std::collections::BTreeSet<Text>) -> Self {
        let mut ends: Vec<char> = abbreviations
            .iter()
            .filter_map(|a| a.chars().next_back())
            .collect();
        ends.sort_unstable();
        ends.dedup();
        AbbreviationEnds {
            ends,
            empty: abbreviations.contains(""),
        }
    }

    /// Tells whether the last word of `s`, as `join_abbreviations` takes it,
    /// can be an abbreviation. The word is empty when `s` ends with another
    /// character than a letter, a digit or a period.
    fn may_end(&self, s: &str) -> bool {
        match s.chars().next_back() {
            Some(c) if c.is_alphanumeric() || c == '.' => self.ends.contains(&c),
            _ => self.empty,
        }
    }
}

/// Joins an abbreviation and the next word with a non-breaking space, also
/// inside the elements that a window parses with its own text. The join
/// works in place.
pub(crate) fn join_abbreviations(
    mut xs: Vec<Inline>,
    abbreviations: &std::collections::BTreeSet<Text>,
    ends: &AbbreviationEnds,
) -> Vec<Inline> {
    // `read` is the next element to read, `write` the next slot to fill.
    // The slots from `write` to `read` hold used elements. Until the first
    // join, the two are equal and no element moves.
    let (mut read, mut write) = (0, 0);
    while read < xs.len() {
        if let Some(
            Inline::Emph(inner)
            | Inline::Strong(inner)
            | Inline::Strikeout(inner)
            | Inline::Superscript(inner)
            | Inline::Subscript(inner)
            | Inline::Quoted(_, inner),
        ) = xs.get_mut(read)
        {
            *inner = join_abbreviations(std::mem::take(inner), abbreviations, ends);
        }
        let joins = matches!(xs.get(read), Some(Inline::Str(s))
        if matches!(xs.get(read + 1), Some(Inline::Space))
            && !matches!(xs.get(read + 2), Some(Inline::Cite(..) | Inline::Note(_)))
            && ends.may_end(s)
            && abbreviations.contains(
                s.rsplit(|c: char| !c.is_alphanumeric() && c != '.')
                    .next()
                    .unwrap_or(s),
            ));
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
                _ => Text::new(),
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

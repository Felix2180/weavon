use super::*;

/// Fast Pandoc heading identifier uniqueness set using `FxHasher` instead of
/// SipHash, with a single map (`id -> next_suffix`) and stack-formatted `-N`.
#[derive(Default)]
pub(super) struct FastIdentifierSet {
    used: crate::inline::FastHashMap<Text, usize>,
}

impl FastIdentifierSet {
    pub(super) fn reserve(&mut self, additional: usize) {
        self.used.reserve(additional);
    }

    pub(super) fn register(&mut self, id: &str) -> bool {
        if self.used.contains_key(id) {
            return false;
        }
        self.used.insert(Text::new(id), 1);
        true
    }

    pub(super) fn unique(&mut self, base: &str) -> Text {
        let base = if base.is_empty() { "section" } else { base };
        let Some(next_slot) = self.used.get_mut(base) else {
            let text = Text::new(base);
            self.used.insert(text.clone(), 1);
            return text;
        };
        let initial_next = *next_slot;
        *next_slot = initial_next + 1;
        let mut next = initial_next;
        let base_bytes = base.as_bytes();
        if base_bytes.len() <= 104 {
            let mut buf = [0u8; 128];
            buf[..base_bytes.len()].copy_from_slice(base_bytes);
            buf[base_bytes.len()] = b'-';
            let prefix_len = base_bytes.len() + 1;
            loop {
                let mut n = next;
                next += 1;
                let mut digits = [0u8; 20];
                let mut start = digits.len();
                loop {
                    start -= 1;
                    digits[start] = b'0' + (n % 10) as u8;
                    n /= 10;
                    if n == 0 {
                        break;
                    }
                }
                let dlen = digits.len() - start;
                buf[prefix_len..prefix_len + dlen].copy_from_slice(&digits[start..]);
                if let Ok(cand) = std::str::from_utf8(&buf[..prefix_len + dlen])
                    && !self.used.contains_key(cand)
                {
                    if next != initial_next + 1
                        && let Some(slot) = self.used.get_mut(base)
                    {
                        *slot = next;
                    }
                    let text = Text::new(cand);
                    self.used.insert(text.clone(), 1);
                    return text;
                }
            }
        }
        let mut candidate = String::with_capacity(base.len() + 12);
        candidate.push_str(base);
        candidate.push('-');
        let prefix_len = candidate.len();
        loop {
            candidate.truncate(prefix_len);
            let mut n = next;
            next += 1;
            let mut digits = [0u8; 20];
            let mut start = digits.len();
            loop {
                start -= 1;
                digits[start] = b'0' + (n % 10) as u8;
                n /= 10;
                if n == 0 {
                    break;
                }
            }
            if let Ok(s) = std::str::from_utf8(&digits[start..]) {
                candidate.push_str(s);
            }
            if !self.used.contains_key(candidate.as_str()) {
                if next != initial_next + 1
                    && let Some(slot) = self.used.get_mut(base)
                {
                    *slot = next;
                }
                let text = Text::new(&candidate);
                self.used.insert(text.clone(), 1);
                return text;
            }
        }
    }
}

/// Splits the author field of a title block. A `;` or a line break ends
/// an author, and the spaces and line breaks after a `;` belong to it, so
/// `a;` gives two authors, the second one empty.
fn title_block_authors(field: &str) -> impl Iterator<Item = &str> {
    let mut rest = Some(field.trim_matches(SPACE));
    std::iter::from_fn(move || {
        let s = rest?;
        match s.find([';', '\n']) {
            Some(k) => {
                let after = s.get(k + 1..).unwrap_or("");
                rest = Some(if s.get(k..k + 1) == Some(";") {
                    after.trim_start_matches(SPACE)
                } else {
                    after
                });
                Some(s.get(..k).unwrap_or("").trim_matches(SPACE))
            }
            None => {
                rest = None;
                Some(s.trim_matches(SPACE))
            }
        }
    })
}

/// Single-pass ASCII auto-identifier into `out`, matching
/// `weavon_core::shared::auto_identifier` byte-for-byte for pure-ASCII headings.
/// Returns `false` if any non-ASCII text, emoji span, or deep nesting requires
/// the full Unicode path.
fn ascii_auto_identifier_into(inlines: &[Inline], exts: Extensions, out: &mut Text) -> bool {
    struct AsciiId<'a> {
        out: &'a mut Text,
        buf: [u8; 128],
        len: usize,
        gfm: bool,
        check_emoji_span: bool,
        in_word: bool,
        pending_dash: bool,
        seen_letter: bool,
    }

    impl AsciiId<'_> {
        #[inline]
        fn flush(&mut self) {
            if self.len > 0 {
                if let Ok(s) = std::str::from_utf8(&self.buf[..self.len]) {
                    self.out.push_str(s);
                }
                self.len = 0;
            }
        }

        #[inline]
        fn push_byte(&mut self, b: u8) {
            if self.len == self.buf.len() {
                self.flush();
            }
            self.buf[self.len] = b;
            self.len += 1;
        }

        #[inline]
        fn push_space(&mut self) {
            if self.gfm {
                self.push_byte(b'-');
            } else if self.in_word {
                self.in_word = false;
                self.pending_dash = true;
            }
        }

        #[inline]
        fn start_word(&mut self) {
            if !self.in_word {
                if self.pending_dash && self.seen_letter {
                    self.push_byte(b'-');
                }
                self.pending_dash = false;
                self.in_word = true;
            }
        }

        #[inline]
        fn push_str(&mut self, s: &str) -> bool {
            let bytes = s.as_bytes();
            if self.gfm {
                for &b in bytes {
                    if b >= 0x80 {
                        return false;
                    }
                    match b {
                        b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' => self.push_byte(b),
                        b'A'..=b'Z' => self.push_byte(b | 0x20),
                        b' ' | b'\t'..=b'\r' => self.push_byte(b'-'),
                        _ => {}
                    }
                }
            } else {
                for &b in bytes {
                    if b >= 0x80 {
                        return false;
                    }
                    match b {
                        b'a'..=b'z' => {
                            self.start_word();
                            self.seen_letter = true;
                            self.push_byte(b);
                        }
                        b'A'..=b'Z' => {
                            self.start_word();
                            self.seen_letter = true;
                            self.push_byte(b | 0x20);
                        }
                        b'0'..=b'9' | b'_' | b'-' | b'.' => {
                            self.start_word();
                            if self.seen_letter {
                                self.push_byte(b);
                            }
                        }
                        b' ' | b'\t'..=b'\r' => self.push_space(),
                        _ => {}
                    }
                }
            }
            true
        }

        fn feed(&mut self, inlines: &[Inline], depth: usize) -> bool {
            if depth >= 16 {
                return false;
            }
            for inline in inlines {
                match inline {
                    Inline::Str(text) | Inline::Math(_, text) => {
                        if !self.push_str(text) {
                            return false;
                        }
                    }
                    Inline::Code(b) => {
                        if !self.push_str(&b.1) {
                            return false;
                        }
                    }
                    Inline::Space | Inline::SoftBreak | Inline::LineBreak => self.push_space(),
                    Inline::RawInline(b) if b.0.0 == "html" && b.1.starts_with("<br") => {
                        self.push_space();
                    }
                    Inline::RawInline(..) | Inline::Note(_) => {}
                    Inline::Span(b) => {
                        let (attr, content) = &**b;
                        if self.check_emoji_span
                            && attr.id.is_empty()
                            && attr.classes.len() == 1
                            && attr.classes[0] == "emoji"
                            && attr.attributes.len() == 1
                            && attr.attributes[0].0 == "data-emoji"
                        {
                            return false;
                        }
                        if !self.feed(content, depth + 1) {
                            return false;
                        }
                    }
                    Inline::Quoted(_, content)
                    | Inline::Emph(content)
                    | Inline::Underline(content)
                    | Inline::Strong(content)
                    | Inline::Strikeout(content)
                    | Inline::Superscript(content)
                    | Inline::Subscript(content)
                    | Inline::SmallCaps(content) => {
                        if !self.feed(content, depth + 1) {
                            return false;
                        }
                    }
                    Inline::Cite(b) => {
                        if !self.feed(&b.1, depth + 1) {
                            return false;
                        }
                    }
                    Inline::Link(b) | Inline::Image(b) => {
                        if !self.feed(&b.1, depth + 1) {
                            return false;
                        }
                    }
                }
            }
            true
        }
    }

    out.clear();
    let gfm = exts.contains(Extension::GfmAutoIdentifiers);
    let check_emoji_span = gfm || exts.contains(Extension::AsciiIdentifiers);
    let mut state = AsciiId {
        out,
        buf: [0u8; 128],
        len: 0,
        gfm,
        check_emoji_span,
        in_word: false,
        pending_dash: false,
        seen_letter: false,
    };
    if !state.feed(inlines, 0) {
        state.out.clear();
        return false;
    }
    if state.gfm || state.seen_letter {
        state.flush();
    } else {
        state.out.clear();
    }
    true
}

/// Removes the closing hashes of an ATX heading and the spaces before them.
fn strip_closing_hashes(text: &str) -> &str {
    trim_end_unescaped(trim_end_unescaped(text, &['#']), &SPACE)
}

/// Tells whether `s` is a line of `=` or of `-` with only spaces after it.
pub(super) fn is_setext_underline(s: &str) -> bool {
    let u = s.trim_end_matches(SPACE);
    !u.is_empty() && (u.chars().all(|c| c == '=') || u.chars().all(|c| c == '-'))
}

impl Parser {
    pub(super) fn title_block(&mut self, lines: &[Ln]) -> usize {
        let mut fields: Vec<Text> = Vec::new();
        let mut i = 0;
        while let Some(line) = lines.get(i) {
            let Some(rest) = line.t().strip_prefix('%') else {
                break;
            };
            let mut field = Text::new(rest.trim_matches(SPACE));
            i += 1;
            while let Some(next) = lines.get(i) {
                if next.t().starts_with(' ') && !next.is_blank() {
                    field.push('\n');
                    field.push_str(next.t().trim_matches(SPACE));
                    i += 1;
                } else {
                    break;
                }
            }
            fields.push(field);
        }
        if fields.is_empty() || fields.len() > 3 {
            return 0;
        }
        while lines.get(i).is_some_and(|l| l.is_blank()) {
            i += 1;
        }
        let mut it = fields.into_iter();
        if let Some(title) = it.next()
            && !title.is_empty()
        {
            let value = MetaValue::MetaInlines(vec![self.placeholder(&title)]);
            self.meta.insert("title", value);
        }
        if let Some(authors) = it.next() {
            let list = title_block_authors(&authors)
                .map(|a| MetaValue::MetaInlines(vec![self.placeholder(a)]))
                .collect();
            self.meta.insert("author", MetaValue::MetaList(list));
        }
        if let Some(date) = it.next()
            && !date.is_empty()
        {
            self.meta.insert(
                "date",
                MetaValue::MetaInlines(vec![self.placeholder(&date)]),
            );
        }
        i
    }

    pub(super) fn mmd_title_block(&mut self, lines: &[Ln]) -> usize {
        let mut i = 0;
        let mut fields: Vec<(Text, Text)> = Vec::new();
        while let Some(line) = lines.get(i) {
            if line.is_blank() {
                break;
            }
            if line.t().starts_with([' ', '\t']) {
                if let Some(last) = fields.last_mut() {
                    last.1.push('\n');
                    last.1.push_str(line.t().trim_matches(SPACE));
                    i += 1;
                    continue;
                }
                return 0;
            }
            let Some((key, value)) = line.t().split_once(':') else {
                return 0;
            };
            if key.is_empty()
                || !key
                    .chars()
                    .all(|c| c.is_alphanumeric() || c == ' ' || c == '_' || c == '-')
            {
                return 0;
            }
            let key: Text = key
                .chars()
                .filter(|c| !c.is_whitespace())
                .flat_map(char::to_lowercase)
                .collect();
            fields.push((key, Text::new(value.trim_matches(SPACE))));
            i += 1;
        }
        if fields.is_empty() {
            return 0;
        }
        for (key, value) in fields {
            self.meta
                .insert(key, MetaValue::MetaInlines(vec![self.placeholder(&value)]));
        }
        i
    }

    pub(super) fn atx<'a>(&self, s: &'a str) -> Option<(i64, &'a str)> {
        let t = trim_end_unescaped(s, &SPACE);
        let level = t.len() - t.trim_start_matches('#').len();
        if level == 0 || indent(s) > 0 {
            return None;
        }
        let rest = t.get(level..)?;
        if self.ext(Extension::SpaceInAtxHeader) && !rest.is_empty() && !rest.starts_with(' ') {
            return None;
        }
        Some((
            i64::try_from(level).unwrap_or(1),
            rest.trim_start_matches(SPACE),
        ))
    }

    pub(super) fn token_rules(&self, comment_over_blank: bool) -> TokenRules {
        TokenRules::from_extensions(self.exts, comment_over_blank)
    }

    pub(super) fn header(
        &mut self,
        all: &[Ln],
        at: usize,
        fences: &mut FenceMemo,
        out: &mut Vec<Block>,
    ) -> Option<usize> {
        let lines = all.get(at..)?;
        let first = lines.first()?;
        let (level, content, used, atx) = if let Some((level, content)) = self.atx(first.t()) {
            // A block tag in the text makes the line a paragraph.
            if (first.has_lt() || first.has_bslash()) && self.inline_block_tag(content).is_some() {
                return None;
            }
            // A code span that opens in the heading and closes on a later
            // line of the same block holds those lines too.
            let extra = if first.has_token_start() {
                fences.tokens.reach(all, at, self.token_rules(true)) - at
            } else {
                0
            };
            if extra == 0 {
                (level, Cow::Borrowed(content), 1, true)
            } else {
                let mut text = content.to_string();
                for line in lines.get(1..=extra).unwrap_or(&[]) {
                    text.push('\n');
                    text.push_str(line.t().trim_start_matches(SPACE));
                }
                let trimmed_len = text.trim_end_matches(SPACE).len();
                text.truncate(trimmed_len);
                (level, Cow::Owned(text), 1 + extra, true)
            }
        } else {
            if self.no_final_newline && at + 2 == all.len() {
                return None;
            }
            let next = lines.get(1)?;
            let level = match is_setext_underline(next.t()).then(|| next.t().chars().next()) {
                Some(Some('=')) => 1,
                Some(_) => 2,
                None => return None,
            };
            if first.indent() >= 4 {
                return None;
            }
            (
                level,
                Cow::Borrowed(trim_end_unescaped(
                    first.t().trim_start_matches(SPACE),
                    &SPACE,
                )),
                2,
                false,
            )
        };
        let (text, attr, label) = self.header_attr(&content, atx);
        let text = if atx {
            strip_closing_hashes(&text)
        } else {
            text.as_ref()
        };
        let mut j = used;
        while lines.get(j).is_some_and(|l| l.is_blank()) {
            j += 1;
        }
        let next_line = lines.get(j).map_or(self.end_line, |l| l.n);
        let src_base = first.src.as_ptr() as usize;
        let text_ptr = text.as_ptr() as usize;
        let raw_text =
            if text_ptr >= src_base && text_ptr + text.len() <= src_base + first.src.len() {
                let start = text_ptr - src_base;
                HeaderRaw::Shared(Rc::clone(&first.src), start, start + text.len())
            } else {
                HeaderRaw::Owned(Text::new(text))
            };
        if let Some(state) = self.spans.as_mut() {
            state.expect_slice(text);
        }
        let inlines = self.inline_or_placeholder(text);
        let pending_idx = self.pending_headers.len();
        self.pending_headers.push(PendingHeader {
            level,
            line: next_line,
            raw_text,
            label,
        });
        let encoded_level = -(i64::try_from(pending_idx).unwrap_or(0) + 1);
        out.push(Block::header(encoded_level, attr, inlines));
        Some(used)
    }

    /// Tells whether an inline construct at the end of `before` takes the
    /// attributes that follow it: a code span, a bracketed span, or a link
    /// or an image.
    fn inline_takes_attr(&self, before: &str) -> bool {
        (before.ends_with('`') && self.ext(Extension::InlineCodeAttributes))
            || (before.ends_with(']')
                && (self.ext(Extension::BracketedSpans) || self.ext(Extension::LinkAttributes)))
            || (before.ends_with(')')
                && before.contains("](")
                && self.ext(Extension::LinkAttributes))
    }

    /// Splits the attributes from the text of a heading. An attribute
    /// block must end the text before closing hashes; an identifier of
    /// `mmd_header_identifiers` must end it after them.
    fn header_attr<'a>(&self, content: &'a str, atx: bool) -> (Cow<'a, str>, Attr, Option<Text>) {
        if self.ext(Extension::HeaderAttributes)
            && content.ends_with('}')
            && let Some(open) = content.rfind('{')
            && !self.inline_takes_attr(content.get(..open).unwrap_or(""))
            && let Some(attr) = self.parse_attr(content.get(open..).unwrap_or(""))
        {
            let text = trim_end_unescaped(content.get(..open).unwrap_or(""), &SPACE);
            return (Cow::Borrowed(text), attr, None);
        }
        let mmd = if atx {
            strip_closing_hashes(content)
        } else {
            content
        };
        if self.ext(Extension::MmdHeaderIdentifiers)
            && let Some((before, label)) = mmd_label(mmd)
            && !self.label_joins_link(before)
        {
            // Oracle probes: `[Chapter 1]` gives the identifier `chapter1`,
            // and `[ΟΣ]` gives `οσ` (per-character `toLower`, not final sigma).
            // An empty identifier gives an automatic one.
            let id: Text = label
                .chars()
                .filter(|c| !c.is_whitespace())
                .flat_map(char::to_lowercase)
                .collect();
            let attr = Attr::new(id, vec![], vec![]);
            return (
                Cow::Borrowed(before.trim_end_matches(SPACE)),
                attr,
                Some(Text::new(label)),
            );
        }
        (Cow::Borrowed(content), Attr::default(), None)
    }

    /// Tells whether a heading label after `before` is the second part of a
    /// reference link or of an image (`[a][b]`, `[a] [b]`, `![b]`), which
    /// the inline parse reads first.
    fn label_joins_link(&self, before: &str) -> bool {
        before.ends_with(']')
            || before.strip_suffix('!').is_some_and(|text| {
                // An odd number of backslashes escapes the `!`.
                text.bytes().rev().take_while(|b| *b == b'\\').count() % 2 == 0
            })
            || (self.ext(Extension::SpacedReferenceLinks)
                && before.trim_end_matches(SPACE).ends_with(']'))
    }

    /// Gives a heading its identifier and restores its true level from `pending_headers`.
    pub(super) fn finish_header(&mut self, level: &mut i64, attr: &mut Attr, inlines: &[Inline]) {
        if *level >= 0 {
            return;
        }
        let Ok(idx) = usize::try_from(-(*level) - 1) else {
            return;
        };
        let Some(pending) = self.pending_headers.get(idx) else {
            return;
        };
        *level = pending.level;
        let line = pending.line;
        let has_bracket = pending.raw_text.as_str().contains('[');
        let mut scratch = std::mem::take(&mut self.scratch);
        if attr.id.is_empty() {
            if self.ext(Extension::AutoIdentifiers) {
                if has_bracket {
                    let raw = pending.raw_text.as_str().to_string();
                    let first = self.first_pass_inlines(&raw);
                    if ascii_auto_identifier_into(&first, self.exts, &mut scratch) {
                        attr.id = self.idset.unique(&scratch);
                    } else {
                        let base = auto_identifier(&first, self.exts);
                        attr.id = self.idset.unique(&base);
                    }
                } else if ascii_auto_identifier_into(inlines, self.exts, &mut scratch) {
                    attr.id = self.idset.unique(&scratch);
                } else {
                    let base = auto_identifier(inlines, self.exts);
                    attr.id = self.idset.unique(&base);
                }
            }
        } else if !self.idset.register(&attr.id) {
            let pos = self.pos(line);
            self.warn(LogMessage::DuplicateIdentifier(attr.id.clone(), pos));
        }
        if self.ext(Extension::ImplicitHeaderReferences)
            && let Some(pending) = self.pending_headers.get(idx)
        {
            normalize_key_into(pending.raw_text.as_str(), &mut scratch);
            if !scratch.is_empty() {
                let key_chars = if scratch.is_ascii() {
                    scratch.len()
                } else {
                    scratch.chars().count()
                };
                self.longest_key = self.longest_key.max(key_chars);
                if !self.header_refs.contains_key(scratch.as_str()) {
                    let mut url = Text::with_capacity(1 + attr.id.len());
                    url.push('#');
                    url.push_str(&attr.id);
                    self.header_refs
                        .insert(scratch.clone(), Target::new(url, ""));
                }
            }
            if let Some(label) = pending.label.as_deref() {
                normalize_key_into(label, &mut scratch);
                if !scratch.is_empty() {
                    let key_chars = if scratch.is_ascii() {
                        scratch.len()
                    } else {
                        scratch.chars().count()
                    };
                    self.longest_key = self.longest_key.max(key_chars);
                    if !self.header_refs.contains_key(scratch.as_str()) {
                        let mut url = Text::with_capacity(1 + attr.id.len());
                        url.push('#');
                        url.push_str(&attr.id);
                        self.header_refs
                            .insert(scratch.clone(), Target::new(url, ""));
                    }
                }
            }
        }
        self.scratch = scratch;
    }

    pub(super) fn assign_meta_header_ids(&mut self, value: &mut MetaValue) {
        match value {
            MetaValue::MetaBlocks(xs) => self.assign_header_ids(xs),
            MetaValue::MetaList(xs) => xs.iter_mut().for_each(|x| self.assign_meta_header_ids(x)),
            MetaValue::MetaMap(map) => map
                .values_mut()
                .for_each(|x| self.assign_meta_header_ids(x)),
            _ => {}
        }
    }

    pub(super) fn assign_header_ids(&mut self, blocks: &mut [Block]) {
        if self.pending_headers.is_empty() {
            return;
        }
        let pending = self.pending_headers.len();
        if self.idset.used.is_empty() && pending > 16 {
            self.idset.reserve(pending);
            if self.ext(Extension::ImplicitHeaderReferences) {
                self.header_refs.reserve(pending);
            }
        }
        self.assign_header_ids_inner(blocks);
    }

    fn assign_header_ids_inner(&mut self, blocks: &mut [Block]) {
        for block in blocks.iter_mut() {
            match block {
                // The identifiers come before the inline phase, so that a
                // link can name a later heading. The inlines are read again
                // in document order, which numbers their notes and citations.
                Block::Header(b) => {
                    let (level, attr, inlines) = &mut **b;
                    if *level < 0 {
                        let has_raw = inlines.iter().any(|x| matches!(x, Inline::RawInline(..)));
                        if has_raw {
                            let resolved =
                                self.without_effects(|p| p.resolve_inlines(inlines.clone()));
                            self.finish_header(level, attr, &resolved);
                        } else {
                            self.finish_header(level, attr, inlines);
                        }
                    }
                }
                Block::BlockQuote(xs) => self.assign_header_ids_inner(xs),
                Block::Div(b) => {
                    let (_, xs) = &mut **b;
                    self.assign_header_ids_inner(xs)
                }
                Block::BulletList(items) => {
                    for item in items {
                        self.assign_header_ids_inner(item);
                    }
                }
                Block::OrderedList(b) => {
                    let (_, items) = &mut **b;
                    for item in items {
                        self.assign_header_ids_inner(item);
                    }
                }
                Block::DefinitionList(items) => {
                    for (_, defs) in items {
                        for def in defs {
                            self.assign_header_ids_inner(def);
                        }
                    }
                }
                _ => {}
            }
        }
    }
}

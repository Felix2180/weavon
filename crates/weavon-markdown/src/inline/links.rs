use super::*;

impl Inl<'_, '_> {
    /// Returns the `)` that matches the `(` at `open`. One pass with a stack
    /// matches all parentheses of the text; escaped ones do not count.
    pub(super) fn paren_close(&mut self, open: usize) -> Option<usize> {
        if !self.ix.tables.borrow().parens_ready {
            // Fast bounded scan for common short parenthesized destinations
            // before allocating and filling the full `parens` table.
            if self.s.byte(open) == Some(b'(') && !self.escaped(open) {
                let bytes = self.s.bytes();
                let hi = self.s.hi;
                let limit = (open + 1 + 128).min(hi);
                let mut k = open + 1;
                let mut depth = 0usize;
                let mut clean = true;
                while k < limit {
                    match bytes[k] {
                        b'\\' => {
                            clean = false;
                            break;
                        }
                        b'(' => depth += 1,
                        b')' => {
                            if depth == 0 {
                                return Some(k);
                            }
                            depth -= 1;
                        }
                        _ => {}
                    }
                    k += 1;
                }
                if clean && limit == hi {
                    return None;
                }
            }
            self.widened(Self::fill_paren_matches);
        }
        let close = *self.ix.tables.borrow().parens.get(open)?;
        self.inside(close)
    }

    fn fill_paren_matches(&mut self) {
        let mut tables = self.ix.tables.borrow_mut();
        let Tables {
            parens, pair_stack, ..
        } = &mut *tables;
        parens.clear();
        parens.resize(self.s.len(), u32::MAX);
        pair_stack.clear();
        let bytes = self.s.bytes();
        let hi = self.s.hi;
        let mut k = 0;
        while k < hi {
            crate::step(1);
            match bytes[k] {
                b'\\' => {
                    k = self.s.next_pos(k + 1);
                    continue;
                }
                b'(' => pair_stack.push(k),
                b')' => {
                    if let Some(o) = pair_stack.pop()
                        && let Some(slot) = parens.get_mut(o)
                    {
                        *slot = u32::try_from(k).unwrap_or(u32::MAX);
                    }
                }
                _ => {}
            }
            k += 1;
        }
        tables.parens_ready = true;
    }

    /// Returns `true` when an odd number of backslashes comes before `k`.
    pub(super) fn escaped(&self, k: usize) -> bool {
        let mut n = 0;
        while k > n && self.s.byte(k - n - 1) == Some(b'\\') {
            n += 1;
        }
        n % 2 == 1
    }

    /// Parses the window `range` as the text of a bracket that is no link,
    /// with the brackets around it.
    pub(super) fn bracket_text(&mut self, range: Range<usize>) -> Vec<Inline> {
        let mut out = vec![Inline::Str("[".into())];
        let window = self.window(range);
        let ix = self.shared_index();
        let mut inner = Inl::new(&mut *self.p, window, ix, false, self.depth);
        inner.window = Window::Content;
        out.extend(inner.seq());
        inner.recycle_buffers();
        out.push(Inline::Str("]".into()));
        out
    }

    /// After `![` that makes no image, parses the label at `open` once
    /// more only for its note numbers: each citation group, inline note and
    /// note reference in it takes one, as in Pandoc (oracle: `Wow![@a]` and
    /// `![^[n]]` give a later citation the note number 2 and 3). The parse
    /// copies no note and defines no macro, and a budget of the reader keeps
    /// the time linear.
    pub(super) fn count_label_notes(&mut self, open: usize) {
        if !self.ext(Extension::Citations) {
            return;
        }
        let Some(close) = self.matching_bracket(open) else {
            return;
        };
        let has_at_or_caret = if close - open <= 128 {
            self.slice(open + 1, close)
                .as_bytes()
                .iter()
                .any(|&b| b == b'@' || b == b'^')
        } else {
            let before_close = |found: Option<usize>| found.is_some_and(|at| at < close);
            before_close(self.find(Find::Char('@'), open + 1))
                || before_close(self.find(Find::Char('^'), open + 1))
        };
        if !has_at_or_caret || close - open > self.p.label_budget {
            return;
        }
        self.p.label_budget -= close - open;
        let window = self.window(open + 1..close);
        let ix = self.shared_index();
        let depth = self.depth;
        let note_number = self.p.count_only(|p| {
            let mut inner = Inl::new(p, window, ix, false, depth);
            inner.window = Window::Content;
            let _ = inner.seq();
            let n = inner.p.note_number;
            inner.recycle_buffers();
            n
        });
        self.p.note_number = note_number;
    }

    pub(super) fn note(&mut self, blocks: Vec<Block>) -> Inline {
        self.p.note_number += 1;
        // Oracle probes: an inline note in the text of a referenced note
        // takes no number (`[^1] [@c]` with `[^1]: n ^[m]` gives 2).
        let number = self.p.note_number;
        let saved_depth = self.p.depth;
        self.p.depth = self.depth;
        let saved = std::mem::replace(&mut self.p.in_note, true);
        let blocks = self.p.resolve_blocks(blocks);
        self.p.in_note = saved;
        self.p.depth = saved_depth;
        self.p.note_number = number;
        Inline::Note(blocks)
    }

    fn make_link(
        &mut self,
        image: bool,
        label: Range<usize>,
        target: Target,
        attr: Attr,
    ) -> Inline {
        if image {
            let alt = self.sub_window(label, false, Window::Label);
            Inline::image(attr, alt, target)
        } else {
            let text = self.sub_window(label, true, Window::Label);
            Inline::link(attr, text, target)
        }
    }

    pub(super) fn inline_link(
        &mut self,
        image: bool,
        open: usize,
        close: usize,
        out: &mut Vec<Inline>,
    ) -> bool {
        if self.in_link && !image {
            return false;
        }
        if self.s.byte(close + 2) != Some(b'<') && self.paren_close(close + 1).is_none() {
            return false;
        }
        let mut k = close + 2;
        while let Some(c) = self.s.char_at(k) {
            if !c.is_whitespace() {
                break;
            }
            k += c.len_utf8();
        }
        let url_start = k;
        let mut url_scratch = std::mem::take(&mut self.p.scratch);
        url_scratch.clear();
        if self.s.byte(k) == Some(b'<') {
            let mut j = k + 1;
            let bytes = self.s.bytes();
            let hi = self.s.hi;
            while j < hi && !matches!(bytes[j], b'>' | b'\n') {
                j += 1;
            }
            if self.s.byte(j) != Some(b'>') {
                self.p.scratch = url_scratch;
                return false;
            }
            url_scratch.push_str(self.slice(url_start + 1, j));
            k = j + 1;
        } else {
            let mut depth = 0usize;
            let mut part_start = k;
            loop {
                match self.s.byte(k) {
                    None => {
                        self.p.scratch = url_scratch;
                        return false;
                    }
                    Some(b'\\') => {
                        if k + 1 >= self.s.hi {
                            self.p.scratch = url_scratch;
                            return false;
                        }
                        k = self.s.next_pos(k + 1);
                    }
                    Some(b'(') => {
                        depth += 1;
                        k += 1;
                    }
                    Some(b')') if depth == 0 => break,
                    Some(b')') => {
                        depth -= 1;
                        k += 1;
                    }
                    Some(b) if b < 0x80 => {
                        if b.is_ascii_whitespace() {
                            let mut m = k + 1;
                            while let Some(ch) = self.s.char_at(m) {
                                if !ch.is_whitespace() {
                                    break;
                                }
                                m += ch.len_utf8();
                            }
                            if matches!(self.s.byte(m), Some(b'"' | b'\'' | b')')) {
                                break;
                            }
                            let Some(slice) = self.s.slice(part_start..k) else {
                                self.p.scratch = url_scratch;
                                return false;
                            };
                            crate::step(slice.len());
                            url_scratch.push_str(slice);
                            url_scratch.push(' ');
                            part_start = m;
                            k = m;
                        } else {
                            k += 1;
                        }
                    }
                    Some(_) => {
                        let Some(ch) = self.s.char_at(k) else {
                            self.p.scratch = url_scratch;
                            return false;
                        };
                        if ch.is_whitespace() {
                            let mut m = k + ch.len_utf8();
                            while let Some(c2) = self.s.char_at(m) {
                                if !c2.is_whitespace() {
                                    break;
                                }
                                m += c2.len_utf8();
                            }
                            if matches!(self.s.byte(m), Some(b'"' | b'\'' | b')')) {
                                break;
                            }
                            let Some(slice) = self.s.slice(part_start..k) else {
                                self.p.scratch = url_scratch;
                                return false;
                            };
                            crate::step(slice.len());
                            url_scratch.push_str(slice);
                            url_scratch.push(' ');
                            part_start = m;
                            k = m;
                        } else {
                            k += ch.len_utf8();
                        }
                    }
                }
            }
            let Some(slice) = self.s.slice(part_start..k) else {
                self.p.scratch = url_scratch;
                return false;
            };
            crate::step(slice.len());
            url_scratch.push_str(slice);
        }
        while let Some(c) = self.s.char_at(k) {
            if !c.is_whitespace() {
                break;
            }
            k += c.len_utf8();
        }
        let mut title = Text::default();
        if matches!(self.s.byte(k), Some(b'"' | b'\'')) {
            let close_q = self.s.byte(k).unwrap_or(b'"');
            let mut j = k + 1;
            let mut found = None;
            let bytes = self.s.bytes();
            let hi = self.s.hi;
            while j < hi {
                let b = bytes[j];
                if b == b'\\' {
                    if j + 1 >= hi {
                        break;
                    }
                    j = self.s.next_pos(j + 1);
                    continue;
                }
                if b == close_q {
                    let mut m = j + 1;
                    while m < hi && matches!(bytes[m], b' ' | b'\n') {
                        m += 1;
                    }
                    if self.s.byte(m) == Some(b')') {
                        found = Some((j, m));
                        break;
                    }
                }
                j += 1;
            }
            let Some((end, paren)) = found else {
                self.p.scratch = url_scratch;
                return false;
            };
            let slice = self.slice(k + 1, end);
            if slice.chars().next().is_some_and(char::is_whitespace)
                || slice
                    .chars()
                    .next_back()
                    .is_some_and(|c| c != '\n' && c.is_whitespace())
            {
                self.p.scratch = url_scratch;
                return false;
            }
            let needs_slow_title = slice.contains(['\u{a0}', '\n', '\\', '&']);
            if !needs_slow_title {
                title = Text::new(slice);
            } else {
                let replaced: Cow<'_, str> = if slice.contains('\u{a0}') {
                    Cow::Owned(slice.replace('\u{a0}', " "))
                } else {
                    Cow::Borrowed(slice)
                };
                let Some(lines_title) = title_lines(&replaced) else {
                    self.p.scratch = url_scratch;
                    return false;
                };
                let unescaped = unescape_cow(&lines_title);
                title = Text::new(decode_entities_cow(&unescaped).as_ref());
            }
            k = paren;
        }
        if self.s.byte(k) != Some(b')') {
            self.p.scratch = url_scratch;
            return false;
        }
        self.i = k + 1;
        let url_clean: Cow<'_, str> = if url_scratch.contains(['\n', '\u{a0}']) {
            Cow::Owned(url_scratch.replace(['\n', '\u{a0}'], " "))
        } else {
            Cow::Borrowed(&url_scratch)
        };
        let unescaped = unescape_cow(&url_clean);
        let decoded = decode_entities_cow(&unescaped);
        let url = Text::new(escape_uri_cow(&decoded).as_ref());
        self.p.scratch = url_scratch;
        let attr = self
            .trailing_attr(Extension::LinkAttributes)
            .unwrap_or_default();
        let target = Target::new(self.p.rebase_inline_target(url), title);
        // In Pandoc, the text of an inline link does not advance the note
        // number and does not mark a note as used.
        let note_number = self.p.note_number;
        let used_notes = self.p.used_notes.len();
        let link = self.make_link(image, open + 1..close, target, attr);
        if !image {
            self.p.note_number = note_number;
            self.p.used_notes.truncate(used_notes);
        }
        out.push(link);
        true
    }

    pub(super) fn reference_link(
        &mut self,
        image: bool,
        open: usize,
        close: usize,
        out: &mut Vec<Inline>,
    ) -> bool {
        if self.in_link && !image {
            return false;
        }
        let mut key_range = open + 1..close;
        let mut explicit = false;
        let mut k = close + 1;
        if let Some((start, end)) = self.second_label(close) {
            if end > start + 1 {
                key_range = start + 1..end;
            }
            explicit = true;
            k = end + 1;
        }
        if !explicit && !self.ext(Extension::ShortcutReferenceLinks) {
            return false;
        }
        // Each level of nested brackets would copy its label otherwise.
        if !self.may_be_key(key_range.clone()) {
            return false;
        }
        let slice = self.slice(key_range.start, key_range.end);
        let bytes = slice.as_bytes();
        let already_normal =
            !bytes.is_empty() && bytes[0] > b' ' && bytes[bytes.len() - 1] > b' ' && {
                let mut ok = true;
                let mut prev_space = false;
                for &b in bytes {
                    if b >= 0x80 || b.is_ascii_uppercase() || (b < b' ') {
                        ok = false;
                        break;
                    }
                    if b == b' ' {
                        if prev_space {
                            ok = false;
                            break;
                        }
                        prev_space = true;
                    } else {
                        prev_space = false;
                    }
                }
                ok
            };
        let mut key_buf = if already_normal {
            None
        } else {
            let mut key = std::mem::take(&mut self.p.scratch);
            crate::block::normalize_key_into(slice, &mut key);
            Some(key)
        };
        let key_str = match &key_buf {
            Some(key) => key.as_str(),
            None => slice,
        };
        let found = if let Some((target, attr)) = self.p.refs.get(key_str) {
            Some((target.clone(), Some(attr.clone())))
        } else {
            self.p
                .lookup_header_ref(key_str)
                .map(|target| (target.clone(), None))
        };
        let Some((target, attr)) = found else {
            if let Some(key) = key_buf.take() {
                self.p.scratch = key;
            }
            return false;
        };
        let mut bytes = target.url.len().saturating_add(target.title.len()) as u64;
        if let Some(attr) = &attr {
            bytes = bytes.saturating_add(attr.id.len() as u64);
            for class in &attr.classes {
                bytes = bytes.saturating_add(class.len() as u64);
            }
            for (ak, av) in &attr.attributes {
                bytes = bytes
                    .saturating_add(ak.len() as u64)
                    .saturating_add(av.len() as u64);
            }
        }
        let mut attr = attr.unwrap_or_default();
        if let Some(key) = key_buf {
            self.p.scratch = key;
        }
        if !self.p.charge_expansion(bytes) {
            self.i = k;
            return true;
        }
        self.i = k;
        if let Some(mut local) = self.trailing_attr(Extension::LinkAttributes) {
            if !local.id.is_empty() {
                attr.id = local.id;
            }
            local.classes.append(&mut attr.classes);
            attr.classes = local.classes;
            attr.attributes
                .retain(|(key, _)| !local.attributes.iter().any(|(other, _)| key == other));
            attr.attributes.append(&mut local.attributes);
        }
        let link = self.make_link(image, open + 1..close, target, attr);
        out.push(link);
        true
    }

    /// Tells whether the text of `range` can name a known reference: a key
    /// has at least as many characters as the label has outside white space.
    fn may_be_key(&self, range: Range<usize>) -> bool {
        let longest = self.p.longest_key;
        let mut count = 0;
        for c in self.s.slice(range).unwrap_or("").chars() {
            crate::step(1);
            if !c.is_whitespace() {
                count += 1;
                if count > longest {
                    return false;
                }
            }
        }
        true
    }

    /// Returns the brackets of the label of a reference link after the
    /// text that ends at `close`: `[text][label]`, or with spaced reference
    /// links `[text] [label]` and one line break at most.
    pub(super) fn second_label(&mut self, close: usize) -> Option<(usize, usize)> {
        let mut k = close + 1;
        if self.ext(Extension::SpacedReferenceLinks) {
            let mut j = k;
            let mut newlines = 0;
            while matches!(self.s.byte(j), Some(b' ' | b'\n')) {
                if self.s.byte(j) == Some(b'\n') {
                    newlines += 1;
                }
                j += 1;
            }
            if newlines <= 1 && self.s.byte(j) == Some(b'[') && j > k {
                k = j;
            }
        }
        if self.s.byte(k) != Some(b'[') {
            return None;
        }
        Some((k, self.matching_bracket(k)?))
    }

    fn cite_note_num(&mut self) -> i64 {
        if !self.p.in_note {
            self.p.note_number += 1;
        }
        self.p.note_number
    }

    pub(super) fn citations(&mut self, parts: &[&str]) -> Option<Vec<Citation>> {
        // Fast path for a single citation part (the common case, e.g. `[@key]`).
        if let [part] = parts {
            let at = find_cite_key(part)?;
            let (raw_prefix, rest) = part.split_at(at.0);
            if opens_bracket(raw_prefix) {
                return None;
            }
            let saved_note_number = self.p.note_number;
            let note_num = self.cite_note_num();
            let failures = self.p.emphasis_failures;
            let (prefix_str, mode) = match raw_prefix.strip_suffix('-') {
                Some(stripped) => (stripped, CitationMode::SuppressAuthor),
                None => (raw_prefix, CitationMode::NormalCitation),
            };
            let suffix_text = rest.get(at.2..).unwrap_or("");
            let prefix_trimmed = prefix_str.trim_start_matches(SPACE);
            let prefix = if prefix_trimmed.is_empty() {
                Vec::new()
            } else {
                trim_inlines(self.sub(prefix_trimmed, false))
            };
            let suffix = self.suffix(suffix_text);
            for text in [prefix_str, suffix_text] {
                if text.contains(['*', '_']) {
                    let number = self.p.note_number;
                    let _ = self.sub(&format!("{text}]"), false);
                    self.p.note_number = number;
                }
            }
            if self.p.emphasis_failures != failures {
                self.p.note_number = saved_note_number;
                return None;
            }
            let final_note_num = if !self.p.in_note {
                self.p.note_number
            } else {
                note_num
            };
            return Some(vec![Citation {
                id: at.1,
                prefix,
                suffix,
                mode,
                note_num: final_note_num,
                hash: 0,
            }]);
        }
        let keys = parts
            .iter()
            .map(|part| find_cite_key(part))
            .collect::<Option<Vec<_>>>()?;
        // Oracle: in `[[@a]]` the key is in an inner bracket, so the
        // outer bracket is no citation.
        if parts
            .iter()
            .zip(&keys)
            .any(|(part, at)| opens_bracket(part.get(..at.0).unwrap_or("")))
        {
            return None;
        }
        let saved_note_number = self.p.note_number;
        let note_num = self.cite_note_num();
        let failures = self.p.emphasis_failures;
        let mut cites = Vec::with_capacity(parts.len());
        for (part, at) in parts.iter().zip(keys) {
            let (raw_prefix, rest) = part.split_at(at.0);
            let (prefix_str, mode) = match raw_prefix.strip_suffix('-') {
                Some(stripped) => (stripped, CitationMode::SuppressAuthor),
                None => (raw_prefix, CitationMode::NormalCitation),
            };
            let key = at.1;
            let suffix_text = rest.get(at.2..).unwrap_or("");
            let prefix_trimmed = prefix_str.trim_start_matches(SPACE);
            let prefix = if prefix_trimmed.is_empty() {
                Vec::new()
            } else {
                trim_inlines(self.sub(prefix_trimmed, false))
            };
            let suffix = self.suffix(suffix_text);
            // Pandoc parses the bracket content as one text, so an emphasis
            // opener that finds no closer takes the closing bracket.
            for text in [prefix_str, suffix_text] {
                if text.contains(['*', '_']) {
                    let number = self.p.note_number;
                    let _ = self.sub(&format!("{text}]"), false);
                    self.p.note_number = number;
                }
            }
            cites.push(Citation {
                id: key,
                prefix,
                suffix,
                mode,
                note_num,
                hash: 0,
            });
        }
        // An emphasis with no closer in a prefix or a suffix would take
        // the closing bracket, so the text is not a citation.
        if self.p.emphasis_failures != failures {
            self.p.note_number = saved_note_number;
            return None;
        }
        // Oracle: the group takes the note number after the citations in
        // its text (`[@a, also @b]` gives 2 to both).
        if !self.p.in_note {
            for cite in &mut cites {
                cite.note_num = self.p.note_number;
            }
        }
        Some(cites)
    }

    pub(super) fn suffix(&mut self, text: &str) -> Vec<Inline> {
        let t = text.trim_end_matches(SPACE);
        if t.is_empty() {
            return Vec::new();
        }
        let mut out = self.sub(t, false);
        if t.starts_with([' ', '\n']) && !matches!(out.first(), Some(Inline::Space)) {
            out.insert(0, Inline::Space);
        }
        out
    }

    pub(super) fn at_sign(&mut self, out: &mut Vec<Inline>) -> bool {
        if is_alnum(self.prev()) || self.prev() == Some('.') {
            return false;
        }
        // The key ends at the first character that cannot be in a key.
        let end = if self.s.byte(self.i + 1) == Some(b'{') {
            self.find(Find::Char('}'), self.i + 1)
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

    pub(super) fn suppress_cite(&mut self, out: &mut Vec<Inline>) -> bool {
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

    pub(super) fn bare_uri(&mut self, out: &mut Vec<Inline>) -> bool {
        if !self.ext(Extension::AutolinkBareUris) || is_alnum(self.prev()) {
            return false;
        }
        // A URI starts with a scheme and an e-mail address with a user name.
        // Both start with a letter or a digit, so other characters fail at once.
        if !is_alnum(self.cur()) {
            return false;
        }
        let space = self.find(Find::Space, self.i).unwrap_or(self.s.len());
        let has_at = self
            .find(Find::Char('@'), self.i)
            .is_some_and(|k| k < space);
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
}

/// Splits the text of a bracketed citation at each `;` that does not end an
/// HTML character reference.
pub(super) fn split_citations(label: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut start = 0;
    for (i, c) in label.char_indices() {
        if c != ';' {
            continue;
        }
        let before = label.get(start..i).unwrap_or("");
        let is_entity = before.rfind('&').is_some_and(|amp| {
            let name = before.get(amp + 1..).unwrap_or("");
            !name.is_empty()
                && name.len() <= 32
                && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '#')
                && entity_at(&format!("&{name};")).is_some()
        });
        if !is_entity {
            parts.push(before);
            start = i + 1;
        }
    }
    parts.push(label.get(start..).unwrap_or(""));
    parts
}

fn bare_email_len(s: &str) -> Option<usize> {
    let at = s.find('@')?;
    let user = s.get(..at)?;
    if user.is_empty()
        || !user
            .chars()
            .all(|c| c.is_alphanumeric() || "._%+-".contains(c))
    {
        return None;
    }
    let domain_part = s.get(at + 1..)?;
    let end = domain_part
        .find(|c: char| !(c.is_alphanumeric() || c == '.' || c == '-'))
        .unwrap_or(domain_part.len());
    let domain = domain_part.get(..end)?.trim_end_matches(['.', '-']);
    if !domain.contains('.') || domain.starts_with('.') {
        return None;
    }
    Some(at + 1 + domain.len())
}

pub(super) fn is_email(s: &str) -> bool {
    let Some((user, domain)) = s.split_once('@') else {
        return false;
    };
    !user.is_empty()
        && !domain.is_empty()
        && !user.contains(':')
        && user
            .chars()
            .all(|c| c.is_alphanumeric() || ".!#$%&'*+/=?^_`{|}~-".contains(c))
        && domain
            .chars()
            .all(|c| c.is_alphanumeric() || c == '.' || c == '-')
}

/// Makes the text of a link title: a line break and the spaces around it
/// are one space. A line break before the first visible character makes no
/// title.
fn title_lines(raw: &str) -> Option<String> {
    let mut parts = raw.split('\n');
    let first = parts.next().unwrap_or("");
    let mut out = first.to_string();
    for part in parts {
        if out.trim_matches(SPACE).is_empty() {
            return None;
        }
        out.truncate(out.trim_end_matches(SPACE).len());
        let part = part.trim_start_matches(SPACE);
        if !part.is_empty() {
            out.push(' ');
            out.push_str(part);
        }
    }
    Some(out)
}

/// Returns the byte length of an automatic link `<...>` at the start of `s`.
pub(super) fn autolink_len(s: &str) -> Option<usize> {
    let inner = s.strip_prefix('<')?;
    let end = inner.find(|c: char| c == '>' || c == '<' || c.is_whitespace())?;
    if !inner.get(end..)?.starts_with('>') {
        return None;
    }
    let body = inner.get(..end)?;
    let email = if body.contains('&') {
        is_email(&decode_entities(body))
    } else {
        is_email(body)
    };
    if email {
        return Some(end + 2);
    }
    let colon = body.find(':')?;
    let scheme = body.get(..colon)?;
    if scheme.len() < 2
        || !scheme.starts_with(|c: char| c.is_ascii_alphabetic())
        || !scheme
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "+.-".contains(c))
        || body.len() == colon + 1
        || (!matches!(
            scheme.to_ascii_lowercase().as_str(),
            "http" | "https" | "ftp" | "mailto" | "file" | "data" | "irc" | "tel" | "doi" | "urn"
        ) && html_tag_len(s).is_some())
    {
        return None;
    }
    Some(end + 2)
}

/// Returns the citation key at the start of `s` (which starts with `@`) and the byte length used.
pub(super) fn cite_key(s: &str) -> Option<(Text, usize)> {
    let rest = s.strip_prefix('@')?;
    if let Some(inner) = rest.strip_prefix('{') {
        let close = inner.find('}')?;
        let key = inner.get(..close)?;
        if key.is_empty() || key.contains(char::is_whitespace) {
            return None;
        }
        return Some((Text::new(key), close + 3));
    }
    let mut chars = rest.char_indices().peekable();
    let (_, first) = chars.next()?;
    // `*` starts a key too, for the `nocite: '@*'` of all references
    // (oracle: `@*x` is the key `*x`, `@**` the key `*` and a `*`).
    if !(first.is_alphanumeric() || first == '_' || first == '*') {
        return None;
    }
    let mut len = first.len_utf8();
    while let Some((offset, c)) = chars.next() {
        let inner_punct = ":.#$%&-+?<>~/".contains(c)
            && chars.peek().is_some_and(|&(_, next)| {
                next.is_alphanumeric() || next == '_' || (next == '/' && matches!(c, ':' | '/'))
            });
        if c.is_alphanumeric() || c == '_' || inner_punct {
            len = offset + c.len_utf8();
        } else {
            break;
        }
    }
    Some((rest.get(..len)?.into(), len + 1))
}

/// Tells whether `text` has a `[` that no later `]` closes, outside escapes.
fn opens_bracket(text: &str) -> bool {
    let mut depth = 0usize;
    let mut escaped = false;
    for c in text.chars() {
        match c {
            _ if escaped => escaped = false,
            '\\' => escaped = true,
            '[' => depth += 1,
            ']' => depth = depth.saturating_sub(1),
            _ => {}
        }
    }
    depth > 0
}

/// Finds the citation key in one part of a bracketed citation.
/// Returns the byte index of `@` (or of `-@`), the key and the byte length from that index to the end of the key.
fn find_cite_key(part: &str) -> Option<(usize, Text, usize)> {
    let mut prev: Option<char> = None;
    for (i, c) in part.char_indices() {
        if c == '@' && !is_alnum(prev) {
            let (key, len) = cite_key(part.get(i..)?)?;
            return Some((i, key, len));
        }
        prev = Some(c);
    }
    None
}

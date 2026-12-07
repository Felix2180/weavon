use super::*;
use crate::tables::GRID_MARK;

impl Parser {
    pub fn reference(&mut self, lines: &[Ln]) -> Option<usize> {
        let first = lines.first()?;
        if first.indent() > 3 {
            return None;
        }
        let s = first.t().trim_start_matches(SPACE);
        // A label can continue on the next line.
        let owned_joined: String;
        let (label, rest, mut used): (&str, &str, usize) = match bracket_label(s) {
            Some((label, rest)) => (label, rest, 1),
            None => {
                let next = lines
                    .get(1)
                    .filter(|l| s.starts_with('[') && !l.is_blank())?;
                owned_joined = format!("{s}\n{}", next.t());
                let (label, rest) = bracket_label(&owned_joined)?;
                if !label.contains('\n') {
                    return None;
                }
                (label, rest, 2)
            }
        };
        // A label that is a note key belongs to a note definition.
        if self.ext(Extension::Footnotes)
            && label
                .strip_prefix('^')
                .is_some_and(|key| !key.is_empty() && !key.contains(char::is_whitespace))
        {
            return None;
        }
        // Oracle probes: `[@x]: u`, `[see @x]: u` and `[\*@x]: u` are
        // citations.
        if self.ext(Extension::Citations) && self.is_citation_label(label) {
            return None;
        }
        let rest = rest.strip_prefix(':')?;
        let text: &str = if blank(rest) {
            // With no text on the next line, the destination is empty.
            if let Some(next) = lines.get(used).filter(|l| !l.is_blank()) {
                used += 1;
                next.t()
            } else {
                rest
            }
        } else {
            rest
        };
        let mut t = text.trim_matches(SPACE);
        if t.starts_with('[') || t.starts_with('\u{a0}') || t.ends_with('\u{a0}') {
            return None;
        }
        // MultiMarkdown `key=value` pairs after the destination and the
        // title, on this line and on the lines after it.
        let mut pairs = None;
        if self.ext(Extension::MmdLinkAttributes)
            && let Some(start) = mmd_pairs_start(t)
        {
            let (found, more) = mmd_pairs(t.get(start..)?, lines.get(used..).unwrap_or(&[]))?;
            pairs = Some(found);
            used += more;
            t = t.get(..start)?.trim_end_matches(SPACE);
        }
        let has_attributes = self.ext(Extension::LinkAttributes);
        let attr_only = has_attributes && t.starts_with('{') && self.parse_attr(t).is_some();
        let (url_str, after_raw): (&str, &str) =
            if attr_only || title_of_cow(t).is_some_and(|(_, rest)| blank(rest)) {
                ("", t)
            } else if let Some(inner) = t.strip_prefix('<')
                && let Some(close) = inner.find('>')
            {
                (inner.get(..close)?, inner.get(close + 1..)?)
            } else {
                // The destination can contain spaces. It ends where a title or
                // attributes start after white space.
                // A title ends at the end of the text, so only an opening mark
                // that pairs with the last character can start it.
                let trimmed_t = t.trim_end_matches(SPACE);
                let last_b = trimmed_t.as_bytes().last().copied().unwrap_or(0);
                let t_bytes = t.as_bytes();
                let mut end = t.len();
                for (i, &b) in t_bytes.iter().enumerate() {
                    if i == 0 || !matches!(b, b'"' | b'\'' | b'(' | b'{') {
                        continue;
                    }
                    let pairs_ok = last_b == b'}'
                        || match b {
                            b'"' => last_b == b'"',
                            b'\'' => last_b == b'\'',
                            b'(' => last_b == b')',
                            _ => false,
                        };
                    if !pairs_ok {
                        continue;
                    }
                    let prev_ws = if t_bytes[i - 1] < 0x80 {
                        t_bytes[i - 1] == b' ' || (0x09..=0x0D).contains(&t_bytes[i - 1])
                    } else {
                        t.get(..i).is_some_and(|b| b.ends_with(char::is_whitespace))
                    };
                    if !prev_ws {
                        continue;
                    }
                    let tail = t.get(i..).unwrap_or("");
                    if title_of_cow(tail).is_some_and(|(_, r)| {
                        let r = r.trim_matches(SPACE);
                        r.is_empty() || r.starts_with('{')
                    }) || (has_attributes
                        && b == b'{'
                        && self.parse_attr(tail.trim_matches(SPACE)).is_some())
                    {
                        end = i;
                        break;
                    }
                }
                let destination = t.get(..end)?.trim_end_matches(SPACE);
                // A closed title or attribute group in the middle of the
                // destination makes the line no definition.
                if self.has_inner_title(t, end) {
                    return None;
                }
                (destination, t.get(end..)?)
            };
        let mut after: &str = after_raw.trim_matches(SPACE);
        if after.is_empty()
            && let Some(next) = lines.get(used)
            && !next.is_blank()
        {
            let nt = next.t().trim_matches(SPACE);
            if nt.starts_with(['"', '\'', '(']) && title_of_cow(nt).is_some_and(|(_, r)| blank(r)) {
                after = nt;
                used += 1;
            }
        }
        let (title, mut after): (Cow<'_, str>, &str) = match title_of_cow(after) {
            Some((title, rest)) => (title, rest.trim_matches(SPACE)),
            None => (Cow::Borrowed(""), after),
        };
        if pairs.is_none()
            && after.is_empty()
            && self.ext(Extension::MmdLinkAttributes)
            && let Some(next) = lines.get(used).filter(|l| !l.is_blank())
            && mmd_key(next.t().trim_start_matches(SPACE)).is_some()
        {
            let (found, more) = mmd_pairs("", lines.get(used..).unwrap_or(&[]))?;
            pairs = Some(found);
            used += more;
        }
        // Oracle probes: an attribute block can be alone on the next line.
        // Text after it makes the lines no definition.
        if pairs.is_none()
            && after.is_empty()
            && self.ext(Extension::LinkAttributes)
            && let Some(next) = lines.get(used).filter(|l| !l.is_blank())
            && let nt = next.t().trim_matches(SPACE)
            && nt.starts_with('{')
            && let Some((_, len)) = self.attr_prefix(nt)
        {
            if len != nt.len() {
                return None;
            }
            after = nt;
            used += 1;
        }
        let attr = if let Some(pairs) = pairs {
            if !after.is_empty() {
                return None;
            }
            mmd_attr(pairs)
        } else if after.is_empty() {
            Attr::default()
        } else if self.ext(Extension::LinkAttributes) && after.starts_with('{') {
            self.parse_attr(after)?
        } else {
            return None;
        };
        let key = normalize_key(label);
        let url_fast = url_str.as_bytes().iter().all(|&b| {
            b > b' '
                && b < 0x7F
                && !matches!(
                    b,
                    b'\\'
                        | b'&'
                        | b'<'
                        | b'>'
                        | b'|'
                        | b'"'
                        | b'{'
                        | b'}'
                        | b'['
                        | b']'
                        | b'^'
                        | b'`'
                )
        });
        let url = if url_fast {
            Text::new(url_str)
        } else {
            let unescaped_url = crate::inline::unescape_cow(url_str);
            let decoded_url = crate::inline::decode_entities_cow(&unescaped_url);
            escape_uri(&decoded_url)
        };
        let url = if self.ext(Extension::RebaseRelativePaths) {
            rebase_target(url, self.source_directory())
        } else {
            url
        };
        let title = if title.as_bytes().contains(&b'&') {
            crate::inline::decode_entities_cow(&title)
        } else {
            title
        };
        let target = Target::new(url, title.as_ref());
        if self
            .refs
            .get(&key)
            .is_some_and(|old| old.0 != target || old.1 != attr)
        {
            let pos = self.pos(first.n);
            self.warn(LogMessage::DuplicateLinkReference(
                format!("[{label}]").into(),
                pos,
            ));
        }
        self.longest_key = self.longest_key.max(key.chars().count());
        self.refs.insert(key, (target, attr));
        Some(used)
    }

    /// Tells whether a title (`"t"`, `'t'`, `(t)`) or attributes (`{.c}`)
    /// start after white space in `text`, not after `end`, and more text
    /// follows them. Such a line is no reference definition.
    fn has_inner_title(&self, text: &str, end: usize) -> bool {
        let bytes = text.as_bytes();
        let before_end = &bytes[..end.min(bytes.len())];
        let has_in_prefix = before_end
            .iter()
            .any(|&b| matches!(b, b'"' | b'\'' | b'(' | b'{'));
        if !has_in_prefix {
            let Some(&open) = bytes.get(end) else {
                return false;
            };
            let close = match open {
                b'"' => b'"',
                b'\'' => b'\'',
                b'(' => b')',
                b'{' => b'}',
                _ => return false,
            };
            if end == 0 {
                return false;
            }
            let prev_ws = if bytes[end - 1] < 0x80 {
                bytes[end - 1] == b' ' || (0x09..=0x0D).contains(&bytes[end - 1])
            } else {
                text.get(..end)
                    .is_some_and(|b| b.ends_with(char::is_whitespace))
            };
            if !prev_ws {
                return false;
            }
            let Some(rel) = bytes[end + 1..].iter().position(|&b| b == close) else {
                return false;
            };
            let group_end = end + 1 + rel + 1;
            let after = text.get(group_end..).unwrap_or("");
            return after.starts_with(char::is_whitespace)
                && !after.trim_matches(SPACE).is_empty()
                && !after.trim_start_matches(SPACE).starts_with('{')
                && (open != b'{'
                    || self
                        .parse_attr(text.get(end..group_end).unwrap_or(""))
                        .is_some());
        }
        // For each closing character: the start of the last search and the
        // closer that it found. A later search finds the same closer while
        // it does not start past it.
        let mut searches: [Option<(usize, Option<usize>)>; 4] = [None; 4];
        let limit = end.saturating_add(1).min(bytes.len());
        for (i, &open) in bytes[..limit].iter().enumerate() {
            let (close, slot) = match open {
                b'"' => (b'"', 0),
                b'\'' => (b'\'', 1),
                b'(' => (b')', 2),
                b'{' => (b'}', 3),
                _ => continue,
            };
            if i == 0 {
                continue;
            }
            let prev_ws = if bytes[i - 1] < 0x80 {
                bytes[i - 1] == b' ' || (0x09..=0x0D).contains(&bytes[i - 1])
            } else {
                text.get(..i)
                    .is_some_and(|b| b.ends_with(char::is_whitespace))
            };
            if !prev_ws {
                continue;
            }
            let from = i + 1;
            let found = match searches[slot] {
                Some((start, found)) if from >= start && found.is_none_or(|k| k >= from) => found,
                _ => {
                    let found = bytes
                        .get(from..)
                        .and_then(|rest| rest.iter().position(|&b| b == close))
                        .map(|k| from + k);
                    searches[slot] = Some((from, found));
                    found
                }
            };
            let Some(k) = found else {
                continue;
            };
            let group_end = k + 1;
            let after = text.get(group_end..).unwrap_or("");
            if after.starts_with(char::is_whitespace)
                && !after.trim_matches(SPACE).is_empty()
                && !after.trim_start_matches(SPACE).starts_with('{')
                && (open != b'{'
                    || self
                        .parse_attr(text.get(i..group_end).unwrap_or(""))
                        .is_some())
            {
                return true;
            }
        }
        false
    }

    pub fn note_definition(&mut self, lines: &[Ln]) -> Result<Option<usize>> {
        if !self.ext(Extension::Footnotes) {
            return Ok(None);
        }
        let Some(first) = lines.first() else {
            return Ok(None);
        };
        if first.indent() > 3 {
            return Ok(None);
        }
        let s = first.t().trim_start_matches(SPACE);
        let Some((label, rest)) = bracket_label(s) else {
            return Ok(None);
        };
        let Some(key) = label.strip_prefix('^') else {
            return Ok(None);
        };
        let Some(rest) = rest.strip_prefix(':') else {
            return Ok(None);
        };
        if key.is_empty() || key.contains(char::is_whitespace) {
            return Ok(None);
        }
        // The first line keeps the spaces after the colon, less an indent
        // of four, so that a heading mark there is no heading.
        let first_text = rest.strip_prefix("    ").unwrap_or(rest);
        let mut inner = self.take_ln_buf();
        inner.push(first.tail(first_text, first.n));
        let mut j = 1;
        let mut prev_blank = false;
        while let Some(line) = lines.get(j) {
            crate::step(1);
            if line.is_blank() {
                inner.push(line.as_empty());
                prev_blank = true;
                j += 1;
                continue;
            }
            if line.indent() >= 4 {
                inner.push(line.dedent(4));
                prev_blank = false;
                j += 1;
                continue;
            }
            if prev_blank {
                break;
            }
            if bracket_label(line.t().trim_start_matches(SPACE))
                .is_some_and(|(l, r)| l.starts_with('^') && r.starts_with(':'))
            {
                break;
            }
            inner.push(line.clone());
            j += 1;
        }
        let bytes = inner.iter().fold(0u64, |sum, line| {
            sum.saturating_add(line.t().len() as u64 + 1)
        });
        let single_content_line = !inner.is_empty() && inner[1..].iter().all(|l| l.is_blank());
        let note_body = if single_content_line
            && !inner[0].is_blank()
            && inner[0].indent() < 4
            && !self.ext(Extension::LiterateHaskell)
            && {
                let t = inner[0].t();
                let trimmed = t.trim_start_matches(SPACE);
                let b0 = trimmed.as_bytes().first().copied().unwrap_or(0);
                b0.is_ascii_alphabetic()
                    && !t.contains('|')
                    && self.marker(t, None).is_none()
                    && self.can_parse_eagerly(trimmed)
            } {
            let trimmed = inner[0].t().trim_start_matches(SPACE);
            let src_base = inner[0].src.as_ptr() as usize;
            let t_ptr = trimmed.as_ptr() as usize;
            if t_ptr >= src_base && t_ptr + trimmed.len() <= src_base + inner[0].src.len() {
                let start = t_ptr - src_base;
                let end = start + trimmed.len();
                let src = Rc::clone(&inner[0].src);
                self.put_ln_buf(inner);
                NoteBody::PlainLine(src, start, end)
            } else {
                let saved = std::mem::replace(&mut self.in_list, false);
                let blocks = self.blocks_open(&inner, true);
                self.in_list = saved;
                self.put_ln_buf(inner);
                NoteBody::Blocks(blocks?)
            }
        } else {
            let saved = std::mem::replace(&mut self.in_list, false);
            let blocks = self.blocks_open(&inner, true);
            self.in_list = saved;
            self.put_ln_buf(inner);
            NoteBody::Blocks(blocks?)
        };
        let key: Rc<str> = Rc::from(key);
        if self.notes.contains_key(&key) {
            let pos = self.pos(first.n);
            self.warn(LogMessage::DuplicateNoteReference(
                Text::new(key.as_ref()),
                pos,
            ));
        }
        self.note_pos.push((Rc::clone(&key), self.pos(first.n)));
        self.notes.insert(key, (note_body, bytes));
        Ok(Some(j))
    }

    pub fn resolve_document(&mut self, blocks: &mut Vec<Block>, top_resolve: &[usize]) {
        if self.strip_comments || self.deadline.is_some() || self.cancel.is_some() {
            self.resolve_blocks_in_place(blocks);
        } else if self.depth < self.max_depth {
            self.depth += 1;
            for &idx in top_resolve {
                if !self.can_read() {
                    blocks.truncate(idx);
                    break;
                }
                if let Some(block) = blocks.get_mut(idx) {
                    self.resolve_block_in_place(block);
                }
            }
            self.depth -= 1;
        }
        if self.note_pos.is_empty() && self.log.is_empty() {
            return;
        }
        let mut unused: Vec<(Text, SourcePos)> = Vec::new();
        let mut used = crate::inline::FastHashSet::default();
        used.reserve(self.used_notes.len());
        for s in &self.used_notes {
            used.insert(s.as_ref());
        }
        let mut seen = crate::inline::FastHashSet::default();
        for (key, pos) in self.note_pos.iter().rev() {
            if !used.contains(key.as_ref()) && seen.insert(key.as_ref()) {
                unused.push((Text::new(key.as_ref()), pos.clone()));
            }
        }
        if unused.is_empty() && self.log.is_empty() {
            return;
        }
        unused.reverse();
        let mut messages: Vec<LogMessage> = unused
            .into_iter()
            .map(|(key, pos)| LogMessage::NoteDefinedButNotUsed(key, pos))
            .collect();
        let mut others: Vec<LogMessage> = Vec::new();
        for message in self.log.drain(..) {
            if let LogMessage::DuplicateNoteReference(..) = message {
                messages.push(message);
            } else {
                others.push(message);
            }
        }
        others.extend(messages);
        self.log = others;
    }

    pub fn resolve_blocks(&mut self, mut blocks: Vec<Block>) -> Vec<Block> {
        self.resolve_blocks_in_place(&mut blocks);
        blocks
    }

    pub fn resolve_blocks_in_place(&mut self, blocks: &mut Vec<Block>) {
        if self.depth >= self.max_depth {
            return;
        }
        self.depth += 1;
        let strip = self.strip_comments;
        if strip {
            let mut write = 0;
            for read in 0..blocks.len() {
                if !self.can_read() {
                    break;
                }
                if !crate::inline::is_comment_block(&blocks[read]) {
                    if write != read {
                        blocks.swap(write, read);
                    }
                    self.resolve_block_in_place(&mut blocks[write]);
                    write += 1;
                }
            }
            blocks.truncate(write);
        } else {
            let mut processed = 0;
            for block in blocks.iter_mut() {
                if !self.can_read() {
                    break;
                }
                self.resolve_block_in_place(block);
                processed += 1;
            }
            blocks.truncate(processed);
        }
        self.depth -= 1;
    }

    fn implicit_figure(&self, xs: &[Inline]) -> Option<Block> {
        let [Inline::Image(b)] = xs else {
            return None;
        };
        let (attr, alt, target) = &**b;
        if !self.ext(Extension::ImplicitFigures) || alt.is_empty() {
            return None;
        }
        // An Obsidian embed stays an inline image: its alias is no caption.
        if self.ext(Extension::XEmbeds) && attr.has_class("obsidian-embed") {
            return None;
        }
        let mut image_attr = attr.clone();
        let id = std::mem::take(&mut image_attr.id);
        // The first `alt` value is the image description and the first
        // `latex-placement` value moves to the figure. Each copy of the two
        // keys leaves the image.
        let first = |key: &str| {
            image_attr
                .attributes
                .iter()
                .find(|(k, _)| k == key)
                .map(|(_, v)| v.clone())
        };
        let description = first("alt").map_or_else(|| alt.clone(), |text| words(&text));
        let placement = first("latex-placement").map(|v| ("latex-placement".into(), v));
        image_attr
            .attributes
            .retain(|(k, _)| k != "alt" && k != "latex-placement");
        Some(Block::figure(
            Attr::new(id, vec![], placement.into_iter().collect()),
            Caption {
                short: None,
                long: vec![Block::Plain(alt.clone())],
            },
            vec![Block::Plain(vec![Inline::image(
                image_attr,
                description,
                target.clone(),
            )])],
        ))
    }

    fn resolve_block_in_place(&mut self, block: &mut Block) {
        match block {
            Block::RawBlock(b) if b.0.as_str() == "tex" => {
                let (_, raw) = &mut **b;
                if self.ext(Extension::LatexMacros) {
                    crate::step(raw.len());
                    *raw = (self.cold.expand_raw_block)(self, raw);
                }
            }
            // An image alone in a paragraph is a figure, also when the
            // paragraph is plain, as in a tight list item.
            Block::Para(xs) => {
                if !self.strip_comments && !matches!(xs.last(), Some(Inline::RawInline(..))) {
                    if xs.len() == 1
                        && let Some(fig) = self.implicit_figure(xs)
                    {
                        *block = fig;
                    }
                    return;
                }
                let resolved = self.resolve_inlines(std::mem::take(xs));
                if let Some(fig) = self.implicit_figure(&resolved) {
                    *block = fig;
                } else {
                    *xs = resolved;
                }
            }
            Block::Plain(xs) => {
                if !self.strip_comments && !matches!(xs.last(), Some(Inline::RawInline(..))) {
                    if !self.inline_cells
                        && xs.len() == 1
                        && let Some(fig) = self.implicit_figure(xs)
                    {
                        *block = fig;
                    }
                    return;
                }
                let resolved = self.resolve_inlines(std::mem::take(xs));
                if !self.inline_cells
                    && let Some(fig) = self.implicit_figure(&resolved)
                {
                    *block = fig;
                } else {
                    *xs = resolved;
                }
            }
            Block::Header(b) => {
                let (level, attr, xs) = &mut **b;
                if !self.strip_comments && !matches!(xs.last(), Some(Inline::RawInline(..))) {
                    if *level < 0 {
                        self.finish_header(level, attr, xs);
                    }
                    return;
                }
                let resolved = self.resolve_inlines(std::mem::take(xs));
                if *level < 0 {
                    self.finish_header(level, attr, &resolved);
                }
                *xs = resolved;
            }
            Block::LineBlock(lines) => {
                for line in lines.iter_mut() {
                    if !self.strip_comments && !matches!(line.last(), Some(Inline::RawInline(..))) {
                        continue;
                    }
                    *line = self.resolve_inlines(std::mem::take(line));
                }
            }
            Block::BlockQuote(xs) => {
                self.resolve_blocks_in_place(xs);
            }
            Block::Div(b) => {
                let (_, xs) = &mut **b;
                self.resolve_blocks_in_place(xs);
            }
            Block::BulletList(items) => {
                for item in items.iter_mut() {
                    self.resolve_blocks_in_place(item);
                }
            }
            Block::OrderedList(b) => {
                let (_, items) = &mut **b;
                for item in items.iter_mut() {
                    self.resolve_blocks_in_place(item);
                }
            }
            Block::DefinitionList(items) => {
                for (term, defs) in items.iter_mut() {
                    if self.strip_comments || matches!(term.last(), Some(Inline::RawInline(..))) {
                        *term = self.resolve_inlines(std::mem::take(term));
                    }
                    for def in defs.iter_mut() {
                        self.resolve_blocks_in_place(def);
                    }
                }
            }
            Block::Table(table) => {
                self.resolve_blocks_in_place(&mut table.caption.long);
                let attributes = &mut table.attr.attributes;
                let grid = attributes.iter().any(|(k, _)| k.as_str() == GRID_MARK);
                if grid {
                    attributes.retain(|(k, _)| k.as_str() != GRID_MARK);
                }
                let saved = std::mem::replace(&mut self.inline_cells, !grid);
                for row in table
                    .head
                    .rows
                    .iter_mut()
                    .chain(
                        table
                            .bodies
                            .iter_mut()
                            .flat_map(|b| b.head.iter_mut().chain(b.body.iter_mut())),
                    )
                    .chain(table.foot.rows.iter_mut())
                {
                    for cell in &mut row.cells {
                        self.resolve_blocks_in_place(&mut cell.content);
                    }
                }
                self.inline_cells = saved;
            }
            // A figure comes from a paragraph that is resolved already, for
            // example in a metadata value that is resolved a second time.
            _ => {}
        }
    }

    fn resolve_placeholder(&mut self, idx: usize) -> Vec<Inline> {
        let Some(pending) = self.pending_inlines.get(idx).cloned() else {
            return Vec::new();
        };
        let previous_line = self.source_line;
        self.source_line = pending.source_line;
        let previous_dir = match pending.directory {
            Some(dir) => Some(std::mem::replace(&mut self.inline_directory, dir)),
            None if !self.inline_directory.is_empty() => {
                Some(std::mem::take(&mut self.inline_directory))
            }
            None => None,
        };
        let prev_no_nl =
            std::mem::replace(&mut self.no_trailing_newline, pending.no_trailing_newline);
        let prev_sp_brk =
            std::mem::replace(&mut self.trailing_space_break, pending.trailing_space_break);
        let text = pending.text.as_str();
        let parsed = if pending.skip_plain {
            self.parse_inlines_skip_plain(text)
        } else {
            self.parse_inlines(text)
        };
        self.trailing_space_break = prev_sp_brk;
        self.no_trailing_newline = prev_no_nl;
        if let Some(prev) = previous_dir {
            self.inline_directory = prev;
        }
        self.source_line = previous_line;
        parsed
    }

    pub fn resolve_inlines(&mut self, inlines: Vec<Inline>) -> Vec<Inline> {
        // Fast path: single placeholder (the common case for almost every deferred block).
        if inlines.len() == 1
            && let Some(Inline::RawInline(b)) = inlines.first()
            && let Some(idx) = placeholder_index(&b.0, &b.1)
        {
            let parsed = self.resolve_placeholder(idx);
            if !self.strip_comments {
                return parsed;
            }
            let out = (self.cold.strip_comments)(parsed);
            return if self.inline_cells {
                out
            } else {
                crate::inline::normalize(out)
            };
        }
        // Fast path: already resolved inlines with no raw elements.
        if !self.strip_comments && !inlines.iter().any(|x| matches!(x, Inline::RawInline(..))) {
            return inlines;
        }
        let mut out = Vec::new();
        for inline in inlines {
            match inline {
                Inline::RawInline(b) if placeholder_index(&b.0, &b.1).is_some() => {
                    let Some(idx) = placeholder_index(&b.0, &b.1) else {
                        continue;
                    };
                    let parsed = self.resolve_placeholder(idx);
                    // The first text takes the list of its inlines, which
                    // has the exact size, as it is.
                    if out.is_empty() {
                        out = parsed;
                    } else {
                        out.extend(parsed);
                    }
                }
                // A raw TeX block of the metadata is a raw inline here. Its
                // macro definitions apply to the body (oracle: 4667).
                Inline::RawInline(b) if b.0.as_str() == "tex" => {
                    let (format, text) = *b;
                    (self.cold.define_macros)(self, &text);
                    out.push(Inline::raw_inline(format, text));
                }
                other => out.push(other),
            }
        }
        let out = crate::inline::normalize(out);
        if !self.strip_comments {
            return out;
        }
        // Oracle: a paragraph loses the white space at its ends after the
        // comments go away. A cell of a pipe table keeps it.
        let out = (self.cold.strip_comments)(out);
        if self.inline_cells {
            out
        } else {
            crate::inline::normalize(out)
        }
    }

    pub fn resolve_meta(&mut self, value: MetaValue) -> MetaValue {
        match value {
            MetaValue::MetaInlines(xs) => MetaValue::MetaInlines(self.resolve_inlines(xs)),
            MetaValue::MetaBlocks(xs) => MetaValue::MetaBlocks(self.resolve_blocks(xs)),
            MetaValue::MetaList(xs) => {
                MetaValue::MetaList(xs.into_iter().map(|x| self.resolve_meta(x)).collect())
            }
            MetaValue::MetaMap(map) => MetaValue::MetaMap(
                map.into_iter()
                    .map(|(k, v)| (k, self.resolve_meta(v)))
                    .collect(),
            ),
            other => other,
        }
    }
}

/// Splits `text` into words, with one space for each run of white space.
pub fn words(text: &str) -> Vec<Inline> {
    let mut out = Vec::new();
    for (k, word) in text.split(SPACE).enumerate() {
        if k > 0 && out.last() != Some(&Inline::Space) {
            out.push(Inline::Space);
        }
        if !word.is_empty() {
            out.push(Inline::Str(word.into()));
        }
    }
    out
}

pub fn source_directory(source: &str) -> &str {
    source.rsplit_once('/').map_or(
        "",
        |(directory, _)| {
            if directory.is_empty() { "/" } else { directory }
        },
    )
}

pub fn rebase_target(target: Text, directory: &str) -> Text {
    if directory.is_empty()
        || target.is_empty()
        || target.starts_with(['#', '/'])
        || target
            .split('/')
            .next()
            .is_some_and(|head| head.contains(':'))
    {
        return target;
    }
    let dir = directory.trim_end_matches('/');
    let mut out = Text::with_capacity(dir.len() + 1 + target.len());
    out.push_str(dir);
    out.push('/');
    out.push_str(&target);
    out
}
/// Returns the length of the MultiMarkdown attribute key at the start of
/// `s` when an `=` follows it: a letter, then letters, digits and `-_:.`.
fn mmd_key(s: &str) -> Option<usize> {
    if !s.starts_with(|c: char| c.is_alphabetic()) {
        return None;
    }
    let len = s
        .find(|c: char| !(c.is_alphanumeric() || matches!(c, '-' | '_' | ':' | '.')))
        .unwrap_or(s.len());
    s.get(len..)?.starts_with('=').then_some(len)
}

/// Returns the start of the first `key=value` word of a reference
/// definition line `t` that does not start the line. A title that ends
/// before white space or the end of the line is skipped.
fn mmd_pairs_start(t: &str) -> Option<usize> {
    let mut skip_to = 0;
    for (i, c) in t.char_indices() {
        if i == 0 || i < skip_to || !t.get(..i).is_some_and(|b| b.ends_with(SPACE)) {
            continue;
        }
        let rest = t.get(i..)?;
        if matches!(c, '"' | '\'' | '(')
            && let Some((_, after)) = title_of(rest)
            && (after.is_empty() || after.starts_with(SPACE))
        {
            skip_to = t.len() - after.len();
        } else if mmd_key(rest).is_some() {
            return Some(i);
        }
    }
    None
}

/// Parses MultiMarkdown `key=value` pairs from `first` and from the lines
/// of `next` that continue them. Pairs are separated by white space, and a
/// quoted value can span lines. Returns the pairs and the number of lines
/// of `next` that they use, or `None` when other text follows them.
fn mmd_pairs(first: &str, next: &[Ln]) -> Option<(Vec<(Text, Text)>, usize)> {
    let mut pairs = Vec::new();
    let mut line = first;
    let mut used = 0;
    let mut pos = 0;
    loop {
        crate::step(1);
        pos = line.len() - line.get(pos..)?.trim_start_matches(SPACE).len();
        if pos == line.len() {
            match next.get(used) {
                Some(l) if !l.is_blank() && mmd_key(l.t().trim_start_matches(SPACE)).is_some() => {
                    line = l.t();
                    pos = 0;
                    used += 1;
                    continue;
                }
                _ => return Some((pairs, used)),
            }
        }
        let rest = line.get(pos..)?;
        let key_len = mmd_key(rest)?;
        let key = rest.get(..key_len)?;
        pos += key_len + 1;
        let rest = line.get(pos..)?;
        let value = match rest.chars().next() {
            Some(quote @ ('"' | '\'')) => {
                let mut value = Text::default();
                let mut part = rest.get(1..)?;
                loop {
                    crate::step(part.len());
                    if let Some(end) = part.find(quote) {
                        value.push_str(part.get(..end)?);
                        pos = line.len() - part.len() + end + 1;
                        break;
                    }
                    value.push_str(part);
                    value.push(' ');
                    let l = next.get(used).filter(|l| !l.is_blank())?;
                    line = l.t();
                    part = line;
                    used += 1;
                }
                if !line.get(pos..)?.is_empty() && !line.get(pos..)?.starts_with(SPACE) {
                    return None;
                }
                value
            }
            _ => {
                let len = rest.find(SPACE).unwrap_or(rest.len());
                pos += len;
                Text::new(rest.get(..len)?)
            }
        };
        pairs.push((Text::new(key), value));
    }
}

/// Makes the attributes of MultiMarkdown pairs: `id` is the identifier and
/// each `class` value adds its words as classes.
fn mmd_attr(pairs: Vec<(Text, Text)>) -> Attr {
    let mut attr = Attr::default();
    for (key, value) in pairs {
        match key.as_str() {
            "id" => attr.id = value,
            "class" => attr
                .classes
                .extend(value.split(SPACE).filter(|w| !w.is_empty()).map(Text::from)),
            _ => attr.attributes.push((key, value)),
        }
    }
    attr
}

/// Returns the text before a MultiMarkdown heading label and the label: the
/// bracket group that ends `s`, with nested brackets and escapes (oracle
/// probes: `E [[b]]` gives `[b]`, `E [b\]]` gives `b\]`).
pub fn mmd_label(s: &str) -> Option<(&str, &str)> {
    let body = s.trim_end_matches(SPACE).strip_suffix(']')?;
    let mut opens = Vec::new();
    let mut escaped = false;
    for (i, b) in body.bytes().enumerate() {
        crate::step(1);
        if escaped {
            escaped = false;
            continue;
        }
        match b {
            b'\\' => escaped = true,
            b'[' => opens.push(i),
            b']' => {
                opens.pop();
            }
            _ => {}
        }
    }
    let open = *opens.last().filter(|_| !escaped)?;
    Some((body.get(..open)?, body.get(open + 1..)?))
}

/// Returns the label inside `[...]` at the start of `s` and the text after `]`.
fn bracket_label(s: &str) -> Option<(&str, &str)> {
    let inner = s.strip_prefix('[')?;
    let bytes = inner.as_bytes();
    let mut depth = 0usize;
    let mut i = 0usize;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' => {
                i += 1;
                if i < bytes.len() {
                    i += inner[i..].chars().next().map_or(1, char::len_utf8);
                }
            }
            b'[' => {
                depth += 1;
                i += 1;
            }
            b']' if depth == 0 => return Some((&inner[..i], &inner[i + 1..])),
            b']' => {
                depth -= 1;
                i += 1;
            }
            _ => i += 1,
        }
    }
    None
}

/// Parses a link title at the start of `s`, borrowing when no backslash escapes appear.
fn title_of_cow(s: &str) -> Option<(Cow<'_, str>, &str)> {
    let bytes = s.as_bytes();
    let close = match *bytes.first()? {
        b'"' => b'"',
        b'\'' => b'\'',
        b'(' => b')',
        _ => return None,
    };
    let inner = &s[1..];
    let ib = inner.as_bytes();
    let mut last = None;
    let mut i = 0usize;
    while i < ib.len() {
        let b = ib[i];
        if b == b'\\' {
            i += 1;
            if i < ib.len() {
                i += inner[i..].chars().next().map_or(1, char::len_utf8);
            }
            continue;
        }
        if b == close {
            let after = &inner[i + 1..];
            if blank(after) || after.trim_start_matches(SPACE).starts_with('{') {
                last = Some(i);
            }
        }
        i += 1;
    }
    let end = last?;
    let title = crate::inline::unescape_cow(&inner[..end]);
    Some((title, &inner[end + 1..]))
}

/// Parses a link title at the start of `s` and returns it with the text after it.
pub fn title_of(s: &str) -> Option<(Text, &str)> {
    let (title, rest) = title_of_cow(s)?;
    Some((Text::new(title.as_ref()), rest))
}

/// Normalizes a reference label into `out`: lowercase, with runs of white space as one space.
pub fn normalize_key_into(label: &str, out: &mut Text) {
    out.clear();
    if label.is_ascii() {
        let mut buf = [0u8; 128];
        let mut n = 0usize;
        let mut has_output = false;
        let mut need_space = false;
        for &b in label.as_bytes() {
            if b <= b' ' && matches!(b, b' ' | b'\t' | b'\n' | b'\r' | 0x0B | 0x0C) {
                if has_output {
                    need_space = true;
                }
            } else {
                if need_space {
                    if n == buf.len() {
                        if let Ok(s) = std::str::from_utf8(&buf[..n]) {
                            out.push_str(s);
                        }
                        n = 0;
                    }
                    buf[n] = b' ';
                    n += 1;
                    need_space = false;
                }
                if n == buf.len() {
                    if let Ok(s) = std::str::from_utf8(&buf[..n]) {
                        out.push_str(s);
                    }
                    n = 0;
                }
                buf[n] = b.to_ascii_lowercase();
                n += 1;
                has_output = true;
            }
        }
        if n > 0
            && let Ok(s) = std::str::from_utf8(&buf[..n])
        {
            out.push_str(s);
        }
        return;
    }
    let mut need_space = false;
    for c in label.chars() {
        if c.is_whitespace() {
            if !out.is_empty() {
                need_space = true;
            }
        } else {
            if need_space {
                out.push(' ');
                need_space = false;
            }
            if c.is_ascii() {
                out.push(c.to_ascii_lowercase());
            } else {
                for lc in c.to_lowercase() {
                    out.push(lc);
                }
            }
        }
    }
}

/// Normalizes a reference label: lowercase, with runs of white space as one space.
pub fn normalize_key(label: &str) -> Text {
    let mut out = Text::with_capacity(label.len());
    normalize_key_into(label, &mut out);
    out
}

/// Escapes the characters of a URL that Pandoc escapes, borrowing when unchanged.
pub fn escape_uri_cow(url: &str) -> Cow<'_, str> {
    let needs_escape = url.chars().any(|c| {
        c.is_whitespace() || matches!(c, '<' | '>' | '|' | '"' | '{' | '}' | '[' | ']' | '^' | '`')
    });
    if !needs_escape {
        return Cow::Borrowed(url);
    }
    Cow::Owned(escape_uri(url).into_string())
}

/// Escapes the characters of a URL that Pandoc escapes.
pub fn escape_uri(url: &str) -> Text {
    let needs_escape = url.chars().any(|c| {
        c.is_whitespace() || matches!(c, '<' | '>' | '|' | '"' | '{' | '}' | '[' | ']' | '^' | '`')
    });
    if !needs_escape {
        return Text::new(url);
    }
    let mut out = Text::with_capacity(url.len() + 8);
    for c in url.chars() {
        if c.is_whitespace()
            || matches!(c, '<' | '>' | '|' | '"' | '{' | '}' | '[' | ']' | '^' | '`')
        {
            let mut buf = [0u8; 4];
            for b in c.encode_utf8(&mut buf).bytes() {
                const HEX: &[u8; 16] = b"0123456789ABCDEF";
                out.push('%');
                out.push(char::from(HEX[usize::from(b >> 4)]));
                out.push(char::from(HEX[usize::from(b & 0x0f)]));
            }
        } else {
            out.push(c);
        }
    }
    out
}

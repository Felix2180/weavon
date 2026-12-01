use super::*;
use crate::tables::GRID_MARK;

impl Parser {
    pub(super) fn reference(&mut self, lines: &[Ln]) -> Option<usize> {
        let first = lines.first()?;
        if first.indent() > 3 {
            return None;
        }
        let s = first.t().trim_start_matches(SPACE);
        // A label can continue on the next line.
        let (label, rest, mut used) = match bracket_label(s) {
            Some((label, rest)) => (label.to_string(), rest.to_string(), 1),
            None => {
                let next = lines
                    .get(1)
                    .filter(|l| s.starts_with('[') && !l.is_blank())?;
                let joined = format!("{s}\n{}", next.t());
                let (label, rest) = bracket_label(&joined)?;
                if !label.contains('\n') {
                    return None;
                }
                (label.to_string(), rest.to_string(), 2)
            }
        };
        let label = label.as_str();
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
        let mut text = rest.to_string();
        if blank(&text) {
            // With no text on the next line, the destination is empty.
            if let Some(next) = lines.get(used).filter(|l| !l.is_blank()) {
                text = next.t().to_string();
                used += 1;
            }
        }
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
        let (url, after) = if attr_only || title_of(t).is_some_and(|(_, rest)| blank(rest)) {
            (Text::new(), t)
        } else if let Some(inner) = t.strip_prefix('<')
            && let Some(close) = inner.find('>')
        {
            (inner.get(..close)?.to_string(), inner.get(close + 1..)?)
        } else {
            // The destination can contain spaces. It ends where a title or
            // attributes start after white space.
            // A title ends at the end of the text, so only an opening mark
            // that pairs with the last character can start it.
            let last = t.trim_end_matches(SPACE).chars().last();
            let pairs = move |c: char| {
                last == Some('}')
                    || match c {
                        '"' => last == Some('"'),
                        '\'' => last == Some('\''),
                        '(' => last == Some(')'),
                        _ => false,
                    }
            };
            let starts: Vec<usize> = t
                .char_indices()
                .filter(|(i, c)| {
                    *i > 0
                        && matches!(c, '"' | '\'' | '(' | '{')
                        && pairs(*c)
                        && t.get(..*i)
                            .is_some_and(|b| b.ends_with(char::is_whitespace))
                })
                .map(|(i, _)| i)
                .collect();
            let end = starts
                .into_iter()
                .find(|i| {
                    let tail = t.get(*i..).unwrap_or("");
                    title_of(tail).is_some_and(|(_, r)| {
                        let r = r.trim_matches(SPACE);
                        r.is_empty() || r.starts_with('{')
                    }) || (has_attributes
                        && tail.starts_with('{')
                        && self.parse_attr(tail.trim_matches(SPACE)).is_some())
                })
                .unwrap_or(t.len());
            let destination = t.get(..end)?.trim_end_matches(SPACE);
            // A closed title or attribute group in the middle of the
            // destination makes the line no definition.
            if self.has_inner_title(t, end) {
                return None;
            }
            (destination.to_string(), t.get(end..)?)
        };
        let mut after = after.trim_matches(SPACE).to_string();
        if after.is_empty()
            && let Some(next) = lines.get(used)
            && !next.is_blank()
        {
            let nt = next.t().trim_matches(SPACE);
            if nt.starts_with(['"', '\'', '(']) && title_of(nt).is_some_and(|(_, r)| blank(r)) {
                after = nt.to_string();
                used += 1;
            }
        }
        let (title, mut after) = match title_of(&after) {
            Some((title, rest)) => (title, rest.trim_matches(SPACE).to_string()),
            None => (Text::new(), after),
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
            after = nt.to_string();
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
            self.parse_attr(&after)?
        } else {
            return None;
        };
        let key = normalize_key(label);
        let url = escape_uri(&decode_entities(&crate::inline::unescape(&url)));
        let url = if self.ext(Extension::RebaseRelativePaths) {
            rebase_target(url, self.source_directory())
        } else {
            url
        };
        let target = Target::new(url, decode_entities(&title));
        if self
            .refs
            .get(&key)
            .is_some_and(|old| old.0 != target || old.1 != attr)
        {
            let pos = self.pos(first.n);
            self.warn(LogMessage::DuplicateLinkReference(
                format!("[{label}]"),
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
        // For each closing character: the start of the last search and the
        // closer that it found. A later search finds the same closer while
        // it does not start past it.
        let mut searches: HashMap<char, (usize, Option<usize>)> = HashMap::new();
        text.char_indices()
            .take_while(|(i, _)| *i <= end)
            .any(|(i, open)| {
                let close = match open {
                    '"' => '"',
                    '\'' => '\'',
                    '(' => ')',
                    '{' => '}',
                    _ => return false,
                };
                if !text
                    .get(..i)
                    .is_some_and(|b| b.ends_with(char::is_whitespace))
                {
                    return false;
                }
                let from = i + 1;
                let found = match searches.get(&close) {
                    Some(&(start, found)) if from >= start && found.is_none_or(|k| k >= from) => {
                        found
                    }
                    _ => {
                        let found = text
                            .get(from..)
                            .and_then(|rest| rest.find(close))
                            .map(|k| from + k);
                        searches.insert(close, (from, found));
                        found
                    }
                };
                let Some(k) = found else {
                    return false;
                };
                let group_end = k + 1;
                let after = text.get(group_end..).unwrap_or("");
                after.starts_with(char::is_whitespace)
                    && !after.trim_matches(SPACE).is_empty()
                    && !after.trim_start_matches(SPACE).starts_with('{')
                    && (open != '{'
                        || self
                            .parse_attr(text.get(i..group_end).unwrap_or(""))
                            .is_some())
            })
    }

    pub(super) fn abbreviation(&mut self, lines: &[Ln]) -> Option<usize> {
        if !self.ext(Extension::Abbreviations) {
            return None;
        }
        let first = lines.first()?;
        let rest = first.t().strip_prefix("*[")?;
        let close = rest.find("]:")?;
        if close == 0 {
            return None;
        }
        Some(1)
    }

    pub(super) fn note_definition(&mut self, lines: &[Ln]) -> Result<Option<usize>> {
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
        let mut inner = vec![Ln::new(first_text, first.n)];
        let mut j = 1;
        let mut prev_blank = false;
        while let Some(line) = lines.get(j) {
            crate::step(1);
            if line.is_blank() {
                inner.push(Ln::new("", line.n));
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
        let saved = std::mem::replace(&mut self.in_list, false);
        let blocks = self.blocks_open(&inner, true);
        self.in_list = saved;
        let blocks = blocks?;
        let key = key.to_string();
        if self.notes.contains_key(&key) {
            let pos = self.pos(first.n);
            self.warn(LogMessage::DuplicateNoteReference(key.clone(), pos));
        }
        self.note_pos.push((key.clone(), self.pos(first.n)));
        let bytes = inner.iter().fold(0u64, |sum, line| {
            sum.saturating_add(line.t().len() as u64 + 1)
        });
        self.notes.insert(key, (blocks, bytes));
        Ok(Some(j))
    }

    pub(super) fn resolve_document(&mut self, blocks: Vec<Block>) -> Vec<Block> {
        let blocks = self.resolve_blocks(blocks);
        let mut unused: Vec<(Text, SourcePos)> = Vec::new();
        let mut seen = HashSet::new();
        let used: HashSet<&Text> = self.used_notes.iter().collect();
        for (key, pos) in self.note_pos.iter().rev() {
            if seen.insert(key.clone()) && !used.contains(key) {
                unused.push((key.clone(), pos.clone()));
            }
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
        blocks
    }

    pub(crate) fn resolve_blocks(&mut self, blocks: Vec<Block>) -> Vec<Block> {
        if self.depth >= self.max_depth {
            return blocks;
        }
        self.depth += 1;
        let strip = self.strip_comments;
        let mut out = Vec::new();
        for block in blocks {
            if !self.can_read() {
                break;
            }
            if !(strip && crate::inline::is_comment_block(&block)) {
                out.push(self.resolve_block(block));
            }
        }
        self.depth -= 1;
        out
    }

    fn implicit_figure(&self, xs: &[Inline]) -> Option<Block> {
        let [Inline::Image(attr, alt, target)] = xs else {
            return None;
        };
        if !self.ext(Extension::ImplicitFigures) || alt.is_empty() {
            return None;
        }
        // An Obsidian embed stays an inline image: its alias is no caption.
        if self.ext(Extension::XEmbeds) && attr.has_class(crate::native::EMBED_CLASS) {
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
        Some(Block::Figure(
            Attr::new(id, vec![], placement.into_iter().collect()),
            Caption {
                short: None,
                long: vec![Block::Plain(alt.clone())],
            },
            vec![Block::Plain(vec![Inline::Image(
                image_attr,
                description,
                target.clone(),
            )])],
        ))
    }

    fn resolve_block(&mut self, block: Block) -> Block {
        match block {
            Block::RawBlock(format, raw) if format.as_str() == "tex" => {
                let raw = if self.ext(Extension::LatexMacros) {
                    crate::step(raw.len());
                    self.macros.expand_block(&raw)
                } else {
                    raw
                };
                Block::RawBlock(format, raw)
            }
            // An image alone in a paragraph is a figure, also when the
            // paragraph is plain, as in a tight list item.
            Block::Para(xs) => {
                let xs = self.resolve_inlines(xs);
                self.implicit_figure(&xs).unwrap_or(Block::Para(xs))
            }
            Block::Plain(xs) => {
                let xs = self.resolve_inlines(xs);
                match self.inline_cells {
                    true => Block::Plain(xs),
                    false => self.implicit_figure(&xs).unwrap_or(Block::Plain(xs)),
                }
            }
            Block::Header(level, mut attr, xs) => {
                let xs = self.resolve_inlines(xs);
                self.finish_header(&mut attr, &xs);
                Block::Header(level, attr, xs)
            }
            Block::LineBlock(lines) => Block::LineBlock(
                lines
                    .into_iter()
                    .map(|xs| self.resolve_inlines(xs))
                    .collect(),
            ),
            Block::BlockQuote(xs) => Block::BlockQuote(self.resolve_blocks(xs)),
            Block::Div(attr, xs) => Block::Div(attr, self.resolve_blocks(xs)),
            Block::BulletList(items) => {
                Block::BulletList(items.into_iter().map(|i| self.resolve_blocks(i)).collect())
            }
            Block::OrderedList(attrs, items) => Block::OrderedList(
                attrs,
                items.into_iter().map(|i| self.resolve_blocks(i)).collect(),
            ),
            Block::DefinitionList(items) => Block::DefinitionList(
                items
                    .into_iter()
                    .map(|(term, defs)| {
                        let term = self.resolve_inlines(term);
                        let defs = defs.into_iter().map(|d| self.resolve_blocks(d)).collect();
                        (term, defs)
                    })
                    .collect(),
            ),
            Block::Table(mut table) => {
                let caption = std::mem::take(&mut table.caption.long);
                table.caption.long = self.resolve_blocks(caption);
                let attributes = &mut table.attr.attributes;
                let grid = attributes.iter().any(|(k, _)| k.as_str() == GRID_MARK);
                attributes.retain(|(k, _)| k.as_str() != GRID_MARK);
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
                        let content = std::mem::take(&mut cell.content);
                        cell.content = self.resolve_blocks(content);
                    }
                }
                self.inline_cells = saved;
                Block::Table(table)
            }
            // A figure comes from a paragraph that is resolved already, for
            // example in a metadata value that is resolved a second time.
            other => other,
        }
    }

    pub(crate) fn resolve_inlines(&mut self, inlines: Vec<Inline>) -> Vec<Inline> {
        let mut out = Vec::new();
        for inline in inlines {
            match inline {
                Inline::RawInline(format, text) if format.as_str().starts_with(PLACEHOLDER) => {
                    let (_, position) = format.as_str().split_at(PLACEHOLDER.len());
                    let (line, directory) = position.split_once(':').unwrap_or_default();
                    let previous_line = self.source_line;
                    self.source_line = line.parse().unwrap_or(previous_line);
                    let previous = std::mem::replace(&mut self.inline_directory, directory.into());
                    // The first text takes the list of its inlines, which
                    // has the exact size, as it is.
                    let parsed = self.parse_inlines(&text);
                    if out.is_empty() {
                        out = parsed;
                    } else {
                        out.extend(parsed);
                    }
                    self.inline_directory = previous;
                    self.source_line = previous_line;
                }
                // A raw TeX block of the metadata is a raw inline here. Its
                // macro definitions apply to the body (oracle: 4667).
                Inline::RawInline(format, text) if format.as_str() == "tex" => {
                    self.define_macros(&text);
                    out.push(Inline::RawInline(format, text));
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
        let out = crate::inline::strip_comments(out);
        if self.inline_cells {
            out
        } else {
            crate::inline::normalize(out)
        }
    }

    pub(super) fn resolve_meta(&mut self, value: MetaValue) -> MetaValue {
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
pub(super) fn words(text: &str) -> Vec<Inline> {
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

pub(super) fn source_directory(source: &str) -> &str {
    source.rsplit_once('/').map_or(
        "",
        |(directory, _)| {
            if directory.is_empty() { "/" } else { directory }
        },
    )
}

pub(super) fn rebase_target(target: Text, directory: &str) -> Text {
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
    format!("{}/{target}", directory.trim_end_matches('/'))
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
                let mut value = String::new();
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
                rest.get(..len)?.to_string()
            }
        };
        pairs.push((key.to_string(), value));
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
pub(super) fn mmd_label(s: &str) -> Option<(&str, &str)> {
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
    let mut depth = 0usize;
    let mut escaped = false;
    for (i, c) in inner.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        match c {
            '\\' => escaped = true,
            '[' => depth += 1,
            ']' if depth == 0 => return Some((inner.get(..i)?, inner.get(i + 1..)?)),
            ']' => depth -= 1,
            _ => {}
        }
    }
    None
}

/// Parses a link title at the start of `s` and returns it with the text after it.
pub(crate) fn title_of(s: &str) -> Option<(Text, &str)> {
    let open = s.chars().next()?;
    let close = match open {
        '"' => '"',
        '\'' => '\'',
        '(' => ')',
        _ => return None,
    };
    let inner = s.get(1..)?;
    let mut escaped = false;
    let mut last = None;
    for (i, c) in inner.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        if c == '\\' {
            escaped = true;
        } else if c == close {
            let after = inner.get(i + 1..)?;
            if blank(after) || after.trim_start_matches(SPACE).starts_with('{') {
                last = Some(i);
            }
        }
    }
    let end = last?;
    let title = crate::inline::unescape(inner.get(..end)?);
    Some((title, inner.get(end + 1..)?))
}

/// Normalizes a reference label: lowercase, with runs of white space as one space.
pub(crate) fn normalize_key(label: &str) -> Text {
    label
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

/// Escapes the characters of a URL that Pandoc escapes.
pub(crate) fn escape_uri(url: &str) -> Text {
    let mut out = Text::new();
    for c in url.chars() {
        if c.is_whitespace()
            || matches!(c, '<' | '>' | '|' | '"' | '{' | '}' | '[' | ']' | '^' | '`')
        {
            let mut buf = [0u8; 4];
            for b in c.encode_utf8(&mut buf).bytes() {
                out.push_str(&format!("%{b:02X}"));
            }
        } else {
            out.push(c);
        }
    }
    out
}

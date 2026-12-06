use super::*;

pub(super) fn div_fence(t: &str) -> Option<(usize, &str)> {
    let n = t.len() - t.trim_start_matches(':').len();
    if n < 3 {
        return None;
    }
    Some((n, t.get(n..)?.trim_matches(SPACE)))
}

/// Returns the index of the fence that closes the div whose opening fence
/// is `lines[0]`. One pass with a stack of open fences gives `found` the
/// closer of each opener in it, or `None` for one with no closer. With
/// `raw_html`, a fence line inside a comment or a processing instruction
/// over lines does not count. An opening fence right after a line of a
/// paragraph is text of the paragraph.
fn div_closer_scan(
    lines: &[Ln],
    rules: TokenRules,
    mut found: impl FnMut(usize, Option<usize>),
) -> Option<usize> {
    let mut stack: Vec<usize> = vec![0];
    let mut in_fence: Option<(char, usize)> = None;
    let mut raw_end: Option<usize> = None;
    let mut tokens = TokenIndex::default();
    let view = View { lines, at: 0 };
    let mut after_text = false;
    let mut html_divs = 0usize;
    let mut j = 1;
    while let Some(line) = lines.get(j) {
        crate::step(1);
        let mut text = false;
        if let Some((c, n)) = in_fence {
            let tt = line.t().trim_matches(SPACE);
            if tt.len() - tt.trim_start_matches(c).len() >= n && tt.trim_start_matches(c).is_empty()
            {
                in_fence = None;
            }
        } else if let Some(end) = raw_end {
            if j >= end {
                raw_end = None;
            }
        } else if let Some((c, n, _, _)) = fence_open(line.t()) {
            in_fence = Some((c, n));
        } else if html_divs == 0
            && let Some((_, rest)) = div_fence(line.t())
        {
            if rest.trim_end_matches(':').trim_matches(SPACE).is_empty() {
                if let Some(open) = stack.pop() {
                    found(open, Some(j));
                }
                if stack.is_empty() {
                    return Some(j);
                }
            } else if after_text {
                text = true;
            } else {
                stack.push(j);
            }
        } else {
            let covered = tokens.reach(view, j, rules);
            raw_end = (covered > j).then_some(covered);
            let t = line.t().trim_start_matches(' ');
            if rules.raw_html && t.starts_with("<?") && covered > j {
                break;
            }
            if rules.raw_html
                && t.starts_with('<')
                && let Some((name, closing)) = html_tag_name(t)
                && name == "div"
                && let Some(len) = html_tag_len(t)
            {
                if closing {
                    html_divs = html_divs.saturating_sub(1);
                } else if !t[..len].ends_with("/>")
                    && !t[len..].to_ascii_lowercase().contains("</div")
                {
                    html_divs += 1;
                }
            }
            text = raw_end.is_none()
                && !line.is_blank()
                && !t.starts_with(['#', '>'])
                && !(rules.raw_html && t.starts_with('<'));
        }
        after_text = text;
        j += 1;
    }
    for open in stack {
        found(open, None);
    }
    None
}

/// Returns the text of a line after its block quote and list markers.
pub(super) fn container_content(t: &str) -> &str {
    let mut s = t;
    loop {
        let u = s.trim_start_matches(' ');
        if let Some(r) = u.strip_prefix('>') {
            s = r.strip_prefix(' ').unwrap_or(r);
            continue;
        }
        let digits = u.len() - u.trim_start_matches(|c: char| c.is_ascii_digit()).len();
        let marker = if digits > 0 {
            u.get(digits..)
                .and_then(|r| r.strip_prefix('.').or_else(|| r.strip_prefix(')')))
        } else {
            u.strip_prefix(['-', '*', '+'])
        };
        match marker.and_then(|r| r.strip_prefix(' ')) {
            Some(r) => s = r,
            None => return s,
        }
    }
}

pub(super) fn closes_fence(t: &str, c: char, n: usize) -> bool {
    let tt = container_content(t).trim_matches(SPACE);
    tt.len() - tt.trim_start_matches(c).len() >= n && tt.trim_start_matches(c).is_empty()
}

impl Parser {
    pub(super) fn block_quote(
        &mut self,
        lines: &[Ln],
        out: &mut Vec<Block>,
    ) -> Result<Option<usize>> {
        fn quote_start(s: &str) -> Option<&str> {
            if indent(s) > 3 {
                return None;
            }
            let t = s.trim_start_matches(SPACE).strip_prefix('>')?;
            Some(t.strip_prefix(' ').unwrap_or(t))
        }
        let Some(first) = lines.first() else {
            return Ok(None);
        };
        let Some(text) = quote_start(first.t()) else {
            return Ok(None);
        };
        let single_line = lines.get(1).is_none_or(|l| l.is_blank());
        if single_line && !self.ext(Extension::Alerts) && quote_start(text).is_some() {
            // Nested markers on one line: strip them all at once, so that
            // the line is not copied again for each level.
            let mut levels = 0usize;
            let mut rest = first.t();
            let budget = self.max_depth.saturating_sub(self.depth).max(1);
            while levels < budget
                && indent(rest) <= 3
                && let Some(after) = rest.trim_start_matches(SPACE).strip_prefix('>')
            {
                rest = after.strip_prefix(' ').unwrap_or(after);
                levels += 1;
            }
            let inner = [first.tail(rest, first.n), Ln::new("", 0)];
            let saved = std::mem::replace(&mut self.in_list, false);
            // Each stripped level counts toward the nesting limit.
            self.depth += levels.saturating_sub(1);
            let blocks = self.quote_blocks(&inner, first.n);
            self.depth -= levels.saturating_sub(1);
            self.in_list = saved;
            let mut blocks = blocks?;
            for _ in 0..levels {
                blocks = vec![Block::BlockQuote(blocks)];
            }
            out.extend(blocks);
            return Ok(Some(1));
        }
        let mut inner = self.take_ln_buf();
        inner.push(first.tail(text, first.n));
        let saved = std::mem::replace(&mut self.in_list, false);
        // A fence check needs the memo only rarely, so it starts empty.
        let mut fences: Option<FenceMemo> = None;
        let mut j = 1;
        while let Some(line) = lines.get(j) {
            crate::step(1);
            if line.is_blank() {
                break;
            }
            match quote_start(line.t()) {
                Some(text) => inner.push(line.tail(text, line.n)),
                None if self.ends_lazy_quote(line.t()) => break,
                None if saved && self.def_marker(line.t()).is_some() => break,
                // In a list item, a list marker ends the quote as it ends a
                // paragraph of the item.
                None if saved
                    && indent(line.t()) <= 3
                    && !is_hrule(line.t())
                    && (self.marker(line.t(), None).is_some() || self.foreign_marker(line.t())) =>
                {
                    break;
                }
                // A backtick fence ends a paragraph, so it ends the quote.
                None if line.t().starts_with('`')
                    && self
                        .fenced_code(
                            lines.get(j..).unwrap_or(&[]),
                            j,
                            fences.get_or_insert_with(FenceMemo::default),
                            &mut Vec::new(),
                        )
                        .is_some() =>
                {
                    break;
                }
                None if !self.ext(Extension::BlankBeforeHeader)
                    && line.indent() <= 3
                    && self.atx(line.t().trim_start_matches(SPACE)).is_some() =>
                {
                    inner.push(line.dedent(line.indent()));
                }
                None if j == 1 && blank(text) => inner.push(line.dedent(line.indent())),
                None => inner.push(line.clone()),
            }
            j += 1;
        }
        let trailing_empty = lines
            .get(j - 1)
            .map_or_else(|| Ln::new("", 0), |l| l.as_empty_with_n(0));
        inner.push(trailing_empty);
        let callout = self.callout_header(inner.first());
        let alert = if callout.is_some() {
            None
        } else if self.ext(Extension::Alerts) {
            inner
                .first()
                .and_then(|l| alert_kind(l.t().trim_matches(SPACE)))
        } else {
            None
        };
        let slice_start = usize::from(alert.is_some() || callout.is_some());
        let last = lines.get(j - 1).map_or(0, |l| l.n);
        let blocks = self.quote_blocks(inner.get(slice_start..).unwrap_or(&[]), last);
        self.in_list = saved;
        self.put_ln_buf(inner);
        let blocks = blocks?;
        if let Some(mut callout) = callout {
            callout.body = blocks;
            out.push(callout.into_block());
            return Ok(Some(j));
        }
        match alert {
            Some((class, title)) => {
                let mut content = vec![Block::div(
                    Attr::new("", vec!["title".into()], vec![]),
                    vec![Block::Para(vec![Inline::Str(title.into())])],
                )];
                content.extend(blocks);
                out.push(Block::div(
                    Attr::new("", vec![class.into(), "alert".into()], vec![]),
                    content,
                ));
            }
            None => out.push(Block::BlockQuote(blocks)),
        }
        Ok(Some(j))
    }

    /// Reads the first line of a block quote as a callout header when
    /// `x_callouts` or `x_alerts` is on.
    fn callout_header(&self, first: Option<&Ln>) -> Option<weavon_ast::callout::Callout> {
        let obsidian = self.ext(Extension::XCallouts);
        if !obsidian && !self.ext(Extension::XAlerts) {
            return None;
        }
        crate::native::callout_header(first?.t(), obsidian)
    }

    /// Parses the lines of a block quote whose last line is `last`. Oracle
    /// probes: an unclosed div in it closes 2 lines after that line, also
    /// before a closing tag that cuts the lines (oracle: `<div>`, `> - <div>`,
    /// `</div>` reports line 4).
    fn quote_blocks(&mut self, inner: &[Ln], last: u32) -> Result<Vec<Block>> {
        let end_line = self.end_line;
        let cut_line = self.cut_line.take();
        if last != 0 {
            self.end_line = last.saturating_add(2);
        }
        let blocks = self.blocks(inner);
        self.end_line = end_line;
        self.cut_line = cut_line;
        blocks
    }

    pub(super) fn line_block(&mut self, lines: &[Ln], out: &mut Vec<Block>) -> Option<usize> {
        if !self.ext(Extension::LineBlocks) {
            return None;
        }
        let first = lines.first()?;
        if !(first.t() == "|" || first.t().starts_with("| ")) {
            return None;
        }
        let mut entries: Vec<Text> = Vec::new();
        let mut j = 0;
        while let Some(line) = lines.get(j) {
            crate::step(1);
            if line.t() == "|" || line.t().starts_with("| ") {
                if self.no_final_newline && j + 1 == lines.len() {
                    break;
                }
                let text = line.t().get(1..).unwrap_or("");
                let text = text.strip_prefix(' ').unwrap_or(text);
                entries.push(Text::new(text));
            } else if line.t().starts_with(' ') && !line.is_blank() && !entries.is_empty() {
                if let Some(last) = entries.last_mut() {
                    last.push(' ');
                    last.push_str(line.t());
                }
            } else {
                break;
            }
            j += 1;
        }
        let mut result = Vec::new();
        for entry in entries {
            let spaces = indent(&entry);
            let mut inlines = Vec::new();
            if spaces > 0 {
                let mut nbsp = Text::with_capacity(spaces * 2);
                for _ in 0..spaces {
                    nbsp.push('\u{a0}');
                }
                inlines.push(Inline::Str(nbsp));
            }
            let rest = entry.get(spaces..).unwrap_or("");
            // A line ends without a line break, so its final backslash is
            // text and not an escaped line break.
            if ends_with_escape(rest) {
                inlines.push(self.placeholder(&format!("{rest}\\")));
            } else if !rest.is_empty() {
                inlines.push(self.placeholder(rest));
            }
            result.push(inlines);
        }
        out.push(Block::LineBlock(result));
        Some(j)
    }

    pub(super) fn fenced_div(
        &mut self,
        lines: &[Ln],
        out: &mut Vec<Block>,
    ) -> Result<Option<usize>> {
        if !self.ext(Extension::FencedDivs) {
            return Ok(None);
        }
        let Some(first) = lines.first() else {
            return Ok(None);
        };
        let Some((_, info)) = div_fence(first.t()) else {
            return Ok(None);
        };
        let info = info.trim_end_matches(':').trim_matches(SPACE);
        if info.is_empty() {
            return Ok(None);
        }
        let attr = if info.starts_with('{') {
            match self.parse_attr(info) {
                Some(attr) => attr,
                None if !info.contains(char::is_whitespace) => {
                    Attr::new("", vec![Text::new(info)], vec![])
                }
                None => return Ok(None),
            }
        } else if !info.contains(char::is_whitespace) {
            Attr::new("", vec![Text::new(info)], vec![])
        } else {
            return Ok(None);
        };
        let closer = self.div_closer(lines);
        let closed = closer.is_some();
        let j = closer.map_or(lines.len(), |c| c + 1);
        let inner_end = if closed { j - 1 } else { lines.len() };
        let inner = lines.get(1..inner_end).unwrap_or(&[]);
        let saved = std::mem::replace(&mut self.in_list, false);
        // An unclosed div ends where the lines end (oracle: `- ::: d`, `x`,
        // `- y` gives a `Plain`).
        let end_blank = closed || self.end_blank;
        let saved_div = std::mem::replace(&mut self.in_fenced_div, true);
        self.cover_tokens(lines, 0);
        let blocks = self.blocks_open(inner, end_blank);
        self.in_fenced_div = saved_div;
        self.in_list = saved;
        if !closed {
            let open = self.pos(first.n);
            let close = self.pos(self.end_line);
            self.warn(LogMessage::UnclosedDiv(open, close));
        }
        out.push(Block::div(attr, blocks?));
        Ok(Some(if closed { j } else { lines.len() }))
    }

    /// Returns the index of the fence that closes the div whose opening fence
    /// is `lines[0]`. One pass with a stack of open fences finds the closer of
    /// each opener in it, so a nested div does not search again.
    fn div_closer(&mut self, lines: &[Ln]) -> Option<usize> {
        let first = lines.first()?;
        let rules = self.token_rules(true);
        let key = |line: &Ln| (line.src_id(), line.text_start());
        // An answer holds for a slice that ends at the same line or before
        // it: a closer inside the slice, or no closer up to its end.
        let cached = self
            .div_close
            .get(&key(first))
            .and_then(|&(distance, rest)| match distance {
                Some(d) => (d < lines.len()).then_some(Some(d)),
                None => (lines.len() <= rest).then_some(None),
            });
        let found = match cached {
            Some(distance) => distance,
            None => {
                let mut results = Vec::new();
                let found =
                    div_closer_scan(lines, rules, |open, close| results.push((open, close)));
                for (open, close) in results {
                    if let Some(line) = lines.get(open) {
                        self.kept_sources.push(Rc::clone(&line.src));
                        let rest = lines.len() - open;
                        self.div_close
                            .insert(key(line), (close.map(|c| c - open), rest));
                    }
                }
                found
            }
        };
        #[cfg(test)]
        crate::check_cache(&found, || div_closer_scan(lines, rules, |_, _| {}));
        found
    }
}

fn alert_kind(s: &str) -> Option<(&'static str, &'static str)> {
    match s {
        "[!NOTE]" => Some(("note", "Note")),
        "[!TIP]" => Some(("tip", "Tip")),
        "[!IMPORTANT]" => Some(("important", "Important")),
        "[!WARNING]" => Some(("warning", "Warning")),
        "[!CAUTION]" => Some(("caution", "Caution")),
        _ => None,
    }
}

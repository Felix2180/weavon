//! Cold block rules split out of `weavon-markdown-core` (definition lists,
//! fenced divs, line blocks, literate Haskell, and raw TeX blocks).

use super::*;
use weavon_ast::MetaValue;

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

impl Cold<'_> {
    pub(super) fn definition_list(
        &mut self,
        lines: &[Ln],
        out: &mut Vec<Block>,
    ) -> Result<Option<usize>> {
        if !self.ext(Extension::DefinitionLists) {
            return Ok(None);
        }
        let mut items = Vec::new();
        // A fence check needs the memo only rarely, so it starts empty.
        let mut fences: Option<FenceMemo> = None;
        let mut j = 0;
        while let Some(term) = lines.get(j) {
            if term.is_blank() {
                break;
            }
            let mut k = j + 1;
            let loose = lines.get(k).is_some_and(|l| l.is_blank());
            if loose {
                k += 1;
            }
            let mut first_def = lines.get(k).and_then(|l| self.def_marker(l.t()));
            if first_def.is_none() {
                break;
            }
            // The first definition after a blank line is the caption of a
            // table that follows it: the term is then a paragraph.
            if j == 0
                && loose
                && self.ext(Extension::TableCaptions)
                && lines
                    .get(k)
                    .is_some_and(|l| l.t().trim_start_matches(' ').starts_with(':'))
                && self
                    .without_effects(|p| p.table(lines.get(k..).unwrap_or(&[]), &mut Vec::new()))
                    .is_some()
            {
                return Ok(None);
            }
            let mut defs = Vec::new();
            while let Some(first) = first_def.take() {
                let first_ln = lines.get(k);
                let n = first_ln.map_or(0, |l| l.n);
                let col = first_ln.map_or(4, |l| {
                    let ind = l.indent();
                    let after = l.t().get(ind + 1..).unwrap_or("");
                    let spaces = indent(after);
                    if spaces >= 5 || after.len() == spaces {
                        ind + 2
                    } else {
                        ind + 1 + spaces
                    }
                });
                let first_entry = match (first_ln, first) {
                    (Some(l), Cow::Borrowed(s)) => l.tail(s, n),
                    (_, first) => Ln::new(first, n),
                };
                let mut inner = self.take_ln_buf();
                inner.push(first_entry);
                k += 1;
                let mut prev_blank = false;
                let mut had_blank = false;
                while let Some(line) = lines.get(k) {
                    if line.is_blank() {
                        inner.push(line.as_empty());
                        prev_blank = true;
                        had_blank = true;
                        k += 1;
                        continue;
                    }
                    let ind = line.indent();
                    if ind >= col {
                        inner.push(line.dedent(col));
                        prev_blank = false;
                        k += 1;
                        continue;
                    }
                    // A list marker or a code fence with less indentation
                    // than the content ends the definition list, as in a
                    // list item.
                    let lt = line.t();
                    let fb = lt.as_bytes().get(ind).copied().unwrap_or(0);
                    if prev_blank {
                        break;
                    }
                    if matches!(fb, b':' | b'~')
                        && let Some(next_def) = self.def_marker(lt)
                    {
                        first_def = Some(next_def);
                        break;
                    }
                    if ((matches!(fb, b'*' | b'+' | b'-')
                        || weavon_markdown_core::block::may_start_ordered_list(
                            lt.as_bytes(),
                            ind,
                            fb,
                        ))
                        && !is_hrule(lt)
                        && self.marker(lt, None).is_some())
                        || !had_blank
                            && matches!(fb, b'`' | b'~')
                            && fence_open(lt).is_some()
                            && self
                                .fenced_code(
                                    lines.get(k..).unwrap_or(&[]),
                                    k,
                                    fences.get_or_insert_with(FenceMemo::default),
                                    &mut Vec::new(),
                                )
                                .is_some()
                    {
                        break;
                    }
                    inner.push(line.tail(lt.trim_start_matches(SPACE), line.n));
                    k += 1;
                }
                let preserve_blank = !loose
                    && inner.last().is_some_and(|l| l.is_blank())
                    && inner
                        .iter()
                        .rev()
                        .find(|l| !l.is_blank())
                        .is_some_and(|l| ends_with_space_break(l.t()));
                while inner.last().is_some_and(|l| l.is_blank()) && !loose {
                    inner.pop();
                }
                if preserve_blank {
                    inner.push(Ln::new("", 0));
                }
                let k_back = {
                    let mut b = k;
                    while b > 0 && lines.get(b - 1).is_some_and(|l| l.is_blank()) {
                        b -= 1;
                    }
                    b
                };
                let blocks = if inner.len() == 1
                    && self.depth + 8 < self.max_depth
                    && !self.has_spans
                    && !self.ext(Extension::RebaseRelativePaths)
                    && let Some(only) = inner.first()
                    && !only.is_blank()
                    && only.indent() < 4
                    && (only.flags() & (LN_HAS_LT | LN_HAS_BSLASH | LN_HAS_EAGER_BLOCKER)) == 0
                    && let only_t = only.t()
                    && !ends_with_space_break(only_t)
                    && let only_ind = only.indent()
                    && let Some(&b0) = only_t.as_bytes().get(only_ind)
                    && b0.is_ascii_alphabetic()
                    && (!weavon_markdown_core::block::may_start_ordered_list(
                        only_t.as_bytes(),
                        only_ind,
                        b0,
                    ) || self.marker(only_t, None).is_none())
                {
                    let trimmed = Parser::trim_start_space(only_t);
                    let inlines = self
                        .try_parse_plain_inlines(trimmed)
                        .unwrap_or_else(|| self.parse_inlines_skip_plain(trimmed));
                    self.put_ln_buf(inner);
                    vec![Block::Plain(inlines)]
                } else {
                    // A definition is a list item: a list marker ends its
                    // paragraph, and a nested ordered list starts at 1.
                    let saved = std::mem::replace(&mut self.in_list, true);
                    let blocks = self.blocks(&inner);
                    self.in_list = saved;
                    self.put_ln_buf(inner);
                    let mut blocks = blocks?;
                    if !loose {
                        for block in &mut blocks {
                            if let Block::Para(xs) = block {
                                *block = Block::Plain(std::mem::take(xs));
                            }
                        }
                    }
                    blocks
                };
                defs.push(blocks);
                if first_def.is_none() {
                    let next_def = lines.get(k).and_then(|l| self.def_marker(l.t()));
                    if next_def.is_some() {
                        first_def = next_def;
                    } else {
                        let mut b = k_back;
                        while lines.get(b).is_some_and(|l| l.is_blank()) {
                            b += 1;
                        }
                        k = b;
                        first_def = lines.get(b).and_then(|l| self.def_marker(l.t()));
                    }
                }
            }
            let term_inlines = self.inline_or_placeholder(Parser::trim_space(term.t()));
            items.push((term_inlines, defs));
            j = k;
        }
        if items.is_empty() {
            return Ok(None);
        }
        out.push(Block::DefinitionList(items));
        Ok(Some(j))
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
        let cached =
            self.cold_state().div_close.get(&key(first)).and_then(
                |&(distance, rest)| match distance {
                    Some(d) => (d < lines.len()).then_some(Some(d)),
                    None => (lines.len() <= rest).then_some(None),
                },
            );
        let found = match cached {
            Some(distance) => distance,
            None => {
                let mut results = Vec::new();
                let found =
                    div_closer_scan(lines, rules, |open, close| results.push((open, close)));
                let cs = self.cold_state_mut();
                for (open, close) in results {
                    if let Some(line) = lines.get(open) {
                        cs.kept_sources.push(Rc::clone(&line.src));
                        let rest = lines.len() - open;
                        cs.div_close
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

    /// Returns the index of the line of `lines` that ends a TeX environment
    /// that the paragraph lines `range` leave open: the first line below
    /// them with its `\end`.
    pub(super) fn open_tex_end(&mut self, lines: &[Ln], range: Range<usize>) -> Option<usize> {
        if !self.ext(Extension::RawTex) {
            return None;
        }
        let (start, end) = (range.start, range.end);
        let slice = lines.get(range)?;
        if !slice
            .iter()
            .any(|l| l.has_bslash() && l.t().contains("\\begin{"))
        {
            return None;
        }
        let text: Vec<&str> = slice.iter().map(|l| l.t()).collect();
        let text = text.join("\n");
        crate::step(text.len());
        let (at, name) = text.match_indices("\\begin{").find_map(|(k, _)| {
            let rest = text.get(k + 7..)?;
            let name = rest.get(..rest.find('}')?)?;
            let marker = format!("\\end{{{name}}}");
            (!name.is_empty() && !rest.contains(&marker)).then(|| (k, Text::new(name)))
        })?;
        let after = text
            .get(at + "\\begin{}".len() + name.len()..)
            .unwrap_or("");
        if !checks_nesting(&name, after) {
            return self
                .cold_state_mut()
                .raw_ends
                .first_tex_end(lines, end + 1, &name);
        }
        // The content of the environment holds only whole environments
        // (oracle: `\begin{center}`, `\begin{quote}`, `\end{center}`, ``,
        // `\end{quote}` gives two paragraphs).
        let line = text.get(..at)?.matches('\n').count();
        let byte = at - text.get(..at)?.rfind('\n').map_or(0, |k| k + 1);
        let open = (start + line, byte);
        let (close, _) =
            self.cold_state_mut()
                .raw_ends
                .tex_env_end(lines, lines.len(), open, &name)?;
        (close > end).then_some(close)
    }

    pub(super) fn literate_code(&mut self, lines: &[Ln], out: &mut Vec<Block>) -> Option<usize> {
        if !self.ext(Extension::LiterateHaskell) {
            return None;
        }
        let first = lines.first()?;
        let t = first.t();
        if let Some(track) = t.chars().next().filter(|c| matches!(c, '>' | '<'))
            && (track == '>'
                || t.get(1..)
                    .is_none_or(|r| r.is_empty() || r.starts_with(' ')))
        {
            let mut body = Vec::new();
            let mut j = 0;
            while let Some(rest) = lines.get(j).and_then(|l| l.t().strip_prefix(track)) {
                crate::step(1);
                body.push(rest.strip_prefix(' ').unwrap_or(rest));
                j += 1;
            }
            if lines.get(j).is_some_and(|l| !l.is_blank()) {
                return None;
            }
            let classes = if track == '>' {
                vec!["haskell".into(), "literate".into()]
            } else {
                vec!["haskell".into()]
            };
            out.push(Block::code_block(
                Attr::new("", classes, vec![]),
                Text::new(body.join("\n")),
            ));
            return Some(j);
        }
        if first.indent() > 3
            || !t
                .trim_start_matches(' ')
                .strip_prefix("\\begin{code}")
                .is_some_and(blank)
        {
            return None;
        }
        let (end_line, end) = self.marker_below(lines, "\\end{code}")?;
        let last = lines.get(end_line)?.t();
        if !blank(last.get(end + "\\end{code}".len()..)?) {
            return None;
        }
        let mut body: Vec<&str> = lines
            .get(1..end_line)
            .unwrap_or(&[])
            .iter()
            .map(Ln::t)
            .collect();
        body.push(last.get(..end)?);
        let body = body.join("\n");
        let classes = vec!["haskell".into(), "literate".into()];
        out.push(Block::code_block(
            Attr::new("", classes, vec![]),
            Text::new(body.trim_end_matches('\n')),
        ));
        Some(end_line + 1)
    }

    /// Finds the first `marker` after `lines[0]`: the line and the byte
    /// position. A search that finds none marks each line that it read, so
    /// that a later search from there stops at once.
    fn marker_below(&mut self, lines: &[Ln], marker: &str) -> Option<(usize, usize)> {
        let last = lines.last()?;
        let end_key = (last.src_id(), last.text_start());
        let key = |line: &Ln| (line.src_id(), line.text_start(), Text::new(marker));
        for (k, line) in lines.iter().enumerate().skip(1) {
            crate::step(1);
            if self.cold_state().no_marker_below.get(&key(line)) == Some(&end_key) {
                return None;
            }
            crate::step(line.t().len());
            if let Some(end) = line.t().find(marker) {
                return Some((k, end));
            }
        }
        let cs = self.cold_state_mut();
        for line in lines.iter().skip(1) {
            cs.no_marker_below.insert(key(line), end_key);
            cs.kept_sources.push(Rc::clone(&line.src));
        }
        None
    }

    /// Reads raw TeX at the start of `lines[0]` as a raw block: a macro
    /// definition, an environment that is not math, or commands that
    /// `weavon_latex_reader::raw_tex_block` gives. The text after the raw
    /// TeX on its line is read as blocks.
    pub(super) fn raw_tex_block(
        &mut self,
        lines: &[Ln],
        out: &mut Vec<Block>,
    ) -> Result<Option<usize>> {
        let start = out.len();
        let Some(mut used) = self.raw_tex_unit(lines, out)? else {
            return Ok(None);
        };
        if !lines
            .first()
            .is_some_and(|line| line.t().trim_start_matches(SPACE).starts_with("\\begin{"))
        {
            return Ok(Some(used));
        }
        while out.len() == start + 1 {
            let Some(more) = self.raw_tex_unit(&lines[used..], out)? else {
                break;
            };
            used += more;
            let [Block::RawBlock(first), Block::RawBlock(second), ..] = &mut out[start..] else {
                break;
            };
            first.1.push('\n');
            first.1.push_str(&second.1);
            out.remove(start + 1);
        }
        Ok(Some(used))
    }

    fn raw_tex_unit(&mut self, lines: &[Ln], out: &mut Vec<Block>) -> Result<Option<usize>> {
        if !self.ext(Extension::RawTex) {
            return Ok(None);
        }
        let Some(first) = lines.first() else {
            return Ok(None);
        };
        let s = first.t().trim_start_matches(SPACE);
        if !s.starts_with('\\') || first.indent() > 3 {
            return Ok(None);
        }
        if let Some(rest) = s.strip_prefix("\\begin{") {
            return self.raw_tex_environment(lines, rest, out);
        }
        // Commands: this line and the lines after it that start with a
        // backslash, as a command can follow a command on the next line.
        if !s
            .get(1..)
            .is_some_and(|r| r.starts_with(char::is_alphabetic))
        {
            return Ok(None);
        }
        let Some((line, col, raw)) = raw_tex_commands(
            s,
            lines.get(1..).unwrap_or(&[]),
            &mut self.cold_state_mut().raw_ends,
        ) else {
            return Ok(None);
        };
        self.phase2_extra += 1;
        out.push(Block::raw_block(Format::new("tex"), raw));
        let line_text = if line == 0 {
            s
        } else {
            lines.get(line).map_or("", Ln::t)
        };
        let rest_len = line_text.len().saturating_sub(col);
        Ok(Some(
            self.rest_after(lines, line, rest_len, true, false, out)?,
        ))
    }

    /// Reads an environment that is not math, from `\begin{` to its
    /// `\end`, as a raw block. `rest` is the text after `\begin{`.
    fn raw_tex_environment(
        &mut self,
        lines: &[Ln],
        rest: &str,
        out: &mut Vec<Block>,
    ) -> Result<Option<usize>> {
        let name: Text = rest.chars().take_while(|c| *c != '}').collect();
        if name.is_empty()
            || !rest.get(name.len()..).is_some_and(|r| r.starts_with('}'))
            || MATH_ENVIRONMENTS.contains(&name.trim_end_matches('*'))
        {
            return Ok(None);
        }
        let Some(first) = lines.first() else {
            return Ok(None);
        };
        let open = first.t().len() - first.t().trim_start_matches(SPACE).len();
        let Some((j, close_at)) =
            self.cold_state_mut()
                .raw_ends
                .tex_env_end(lines, lines.len(), (0, open), &name)
        else {
            return Ok(None);
        };
        let line_text = |k: usize| lines.get(k).map_or("", Ln::t);
        let raw = if j == 0 {
            Text::new(first.t().get(open..close_at).unwrap_or(""))
        } else {
            let mut raw = Text::new(first.t().get(open..).unwrap_or(""));
            for k in 1..j {
                crate::step(1);
                raw.push('\n');
                raw.push_str(line_text(k));
            }
            raw.push('\n');
            raw.push_str(line_text(j).get(..close_at).unwrap_or(""));
            raw
        };
        self.phase2_extra += 1;
        out.push(Block::raw_block(Format::new("tex"), raw));
        let rest_len = line_text(j).len().saturating_sub(close_at);
        Ok(Some(self.rest_after(lines, j, rest_len, true, false, out)?))
    }

    /// Keeps the macro definitions of the raw TeX `raw` for the math that
    /// follows, with `latex_macros`.
    pub(crate) fn define_macros(&mut self, raw: &str) {
        if !self.counting
            && self.ext(Extension::LatexMacros)
            && DEFINITIONS.iter().any(|d| raw.contains(d))
        {
            crate::step(raw.len());
            self.cold_state_mut().macros.define(raw);
        }
    }

    /// Expands the macros of the raw TeX read so far.
    pub(crate) fn expand_math(&mut self, math: &str) -> Text {
        if !self.ext(Extension::LatexMacros) {
            return Text::new(math);
        }
        self.cold_state_mut().macros.expand_math(math)
    }

    /// Expands the macros in one raw TeX command.
    pub(crate) fn expand_raw_inline(&mut self, text: &str) -> Text {
        if self.ext(Extension::LatexMacros) {
            self.cold_state_mut().macros.expand_inline(text)
        } else {
            text.into()
        }
    }

    /// Expands the macros in one raw TeX block.
    pub(crate) fn expand_raw_block(&mut self, text: &str) -> Text {
        self.cold_state_mut().macros.expand_block(text)
    }
}

/// The commands that define macros for `latex_macros`.
const DEFINITIONS: &[&str] = &[
    "\\newcommand",
    "\\renewcommand",
    "\\providecommand",
    "\\def",
    "\\gdef",
    "\\edef",
    "\\xdef",
    "\\let",
    "\\DeclareMathOperator",
    "\\newenvironment",
    "\\renewenvironment",
];

/// How the arguments of the last command of a text can continue on the
/// next line.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Arguments {
    /// They cannot: the command is not one of the kinds below.
    Closed,
    /// The line break before them is a space, as for `\section`.
    AfterSpace,
    /// The reader of a definition reads the line break itself.
    AfterLineBreak,
}

/// Reads the raw TeX commands that start `first`, with the lines in `rest`
/// after it that can continue them, as `weavon_latex_reader::raw_tex_block`
/// does. Returns the line of the end (0 for `first`, `k` for `rest[k - 1]`),
/// the byte position of the end in the text of that line, and the raw TeX.
///
/// A line that starts with a backslash can hold the next command. A line
/// that starts with `{` or `[` can hold the arguments of a command of a
/// block or of `\parbox`, as the line break between them is a space in TeX
/// (oracle: `\section`, `{</div>}` is one raw block). The arguments of
/// another command stay on its line (oracle: `\foo`, `{a}` gives a raw
/// block and a paragraph). A group that a line does not close continues on
/// the next line (oracle: `\section{`, `</div>}` is one raw block), and a
/// TeX comment before arguments on the next line is a part of the space
/// (oracle: `\section%`, `{</div>}` is one raw block).
///
/// The lines are read only as far as the commands can reach them: a group
/// that no line of the paragraph closes stops the reading, and the reader
/// checks the text each time that the number of lines doubles. So the work
/// for the commands of many lines stays linear in their size.
pub(super) fn raw_tex_commands(
    first: &str,
    rest: &[Ln],
    ends: &mut RawEnds,
) -> Option<(usize, usize, Text)> {
    let may_span_lines = first.starts_with("\\parbox") || first.starts_with("\\makeatletter");
    // The text that the parse reads, where a line break before arguments
    // is a space and a TeX comment that the commands read is spaces, and
    // the text with the line breaks: both have one length.
    let mut parsed = String::from(first);
    let mut joined = String::from(first);
    let mut groups = Groups::default();
    // The last line so far up to its comment, the position of the comment
    // in `parsed`, and how the arguments of its last command can continue
    // when a line of arguments alone kept them open. The state of the other
    // lines is read only before a line that starts with a group.
    let sign = comment_sign(first);
    let mut last = first.get(..sign.unwrap_or(first.len())).unwrap_or(first);
    groups.read(last);
    let mut comment = sign.map(|k| (k, first.len()));
    let mut kept_open = None;
    blank_group_comment(&mut parsed, &groups, &mut comment);
    // The lines that the parse can read before the next check.
    let mut budget = 1;
    for (k, line) in rest.iter().enumerate() {
        let t = line.t();
        let lead = t.trim_start_matches(SPACE);
        let sign = comment_sign(t);
        let content = t.get(..sign.unwrap_or(t.len())).unwrap_or(t);
        let in_group = groups.open();
        // A line of arguments counts when the command before it takes them.
        let args = if !in_group && lead.starts_with(['{', '[']) {
            let open = match kept_open {
                Some(open) => open,
                // A comment after a bare `\parbox` ends it (oracle:
                // `\parbox%`, `{a}{b}` is text).
                None if comment.is_some() && last.trim_end().ends_with("\\parbox") => {
                    Arguments::Closed
                }
                None => arguments_after(last),
            };
            (open != Arguments::Closed).then(|| (open, argument_groups(content)))
        } else {
            None
        };
        if line.is_blank()
            || joined.len() >= MAX_COMMANDS_LENGTH
            || !(in_group || may_span_lines || args.is_some() || lead.starts_with('\\'))
            // A group that no line of the paragraph closes gives no raw
            // block, or no arguments when it is not one of them, without
            // its lines (oracle: `\section`, `{a`, ``, `b` is text).
            || in_group
                && !ends.group_closes(rest, k, groups.depth, MAX_COMMANDS_LENGTH - joined.len())
        {
            break;
        }
        // The comment before arguments is a part of the space before them.
        let space = comment.filter(|_| args.is_some());
        if k == budget {
            if !commands_reach_end(&parsed, space, &groups, in_group || args.is_some()) {
                break;
            }
            budget *= 2;
        }
        crate::step(1);
        if let Some((from, to)) = space {
            blank_bytes(&mut parsed, from, to);
        }
        parsed.push(match args {
            Some((Arguments::AfterSpace, _)) => ' ',
            _ => '\n',
        });
        let line_start = parsed.len();
        parsed.push_str(t);
        joined.push('\n');
        joined.push_str(t);
        groups.read(content);
        comment = sign.map(|k| (line_start + k, line_start + t.len()));
        blank_group_comment(&mut parsed, &groups, &mut comment);
        last = content;
        kept_open = args.and_then(|(open, only)| only.then_some(open));
    }
    crate::step(parsed.len());
    let (end, raw_len) = crate::raw_tex::block_commands(&parsed)?;
    // The raw TeX is a part of the text; it keeps the line breaks.
    let raw = Text::new(joined.get(..raw_len)?);
    let before = joined.get(..end)?;
    let line = before.matches('\n').count();
    let col = end - before.rfind('\n').map_or(0, |k| k + 1);
    Some((line, col, raw))
}

/// The longest text of raw TeX commands that `raw_tex_commands` reads.
const MAX_COMMANDS_LENGTH: usize = 64 * 1024;

/// Tells whether the raw TeX commands of `parsed` can reach the next line:
/// they reach the end of the text when its open groups close there and the
/// comment `space` is spaces. The reader looks at no text after the end of
/// commands that end before, so more lines do not change them. Commands
/// that the reader does not take can still take arguments on the next line
/// when `arguments_follow`.
fn commands_reach_end(
    parsed: &str,
    space: Option<(usize, usize)>,
    groups: &Groups,
    arguments_follow: bool,
) -> bool {
    let mut text = String::with_capacity(parsed.len() + groups.open.len());
    text.push_str(parsed);
    if let Some((from, to)) = space {
        blank_bytes(&mut text, from, to);
    }
    text.extend(
        groups
            .open
            .iter()
            .rev()
            .map(|&b| if b == b'{' { '}' } else { ']' }),
    );
    crate::step(text.len());
    match crate::raw_tex::block_commands(&text) {
        Some((end, _)) => {
            end >= text
                .get(..parsed.len())
                .unwrap_or(parsed)
                .trim_end_matches([' ', '\t'])
                .len()
        }
        None => arguments_follow,
    }
}

/// The groups of TeX arguments, `{` and `[`, that are open at the end of a
/// line: the openers minus the closers, as `raw_ends::group_delta` counts
/// them, and the open ones in order.
#[derive(Default)]
struct Groups {
    depth: i64,
    open: Vec<u8>,
}

impl Groups {
    fn open(&self) -> bool {
        self.depth > 0
    }

    /// Reads the groups of `t`, which holds no TeX comment. A backslash
    /// escapes the next character.
    fn read(&mut self, t: &str) {
        let bytes = t.as_bytes();
        crate::step(bytes.len());
        let mut k = 0;
        while let Some(&b) = bytes.get(k) {
            match b {
                b'\\' => k += 1,
                b'{' | b'[' => {
                    self.depth += 1;
                    self.open.push(b);
                }
                b'}' | b']' => {
                    self.depth -= 1;
                    self.open.pop();
                }
                _ => {}
            }
            k += 1;
        }
        if self.depth <= 0 {
            self.open.clear();
        }
    }
}

/// Returns the position of the `%` that starts the TeX comment of `t`: no
/// odd run of backslashes escapes it.
fn comment_sign(t: &str) -> Option<usize> {
    let bytes = t.as_bytes();
    crate::step(bytes.len());
    let mut k = 0;
    while let Some(&b) = bytes.get(k) {
        match b {
            b'\\' => k += 1,
            b'%' => return Some(k),
            _ => {}
        }
        k += 1;
    }
    None
}

/// Makes the bytes `from..to` of `parsed` spaces. They are a TeX comment,
/// so they hold whole characters.
fn blank_bytes(parsed: &mut String, from: usize, to: usize) {
    if parsed.is_char_boundary(from) && parsed.is_char_boundary(to) && from <= to {
        parsed.replace_range(from..to, &" ".repeat(to - from));
    }
}

/// Makes the comment of the last line spaces when it is in a group, as the
/// group reads it. A comment outside of a group stays for the next line.
fn blank_group_comment(parsed: &mut String, groups: &Groups, comment: &mut Option<(usize, usize)>) {
    if groups.open()
        && let Some((from, to)) = comment.take()
    {
        blank_bytes(parsed, from, to);
    }
}

/// Tells how the arguments of the command at the end of `line` can
/// continue on the next line. Only a star, options and argument groups
/// follow the command on the line.
fn arguments_after(line: &str) -> Arguments {
    let mut s = line.trim_end_matches([' ', '\t']);
    crate::step(s.len());
    let mut groups = 0;
    loop {
        let (open, close) = match s.as_bytes().last() {
            Some(b'}') => (b'{', b'}'),
            Some(b']') => (b'[', b']'),
            Some(b'*') => {
                s = s.get(..s.len() - 1).unwrap_or("");
                continue;
            }
            _ => break,
        };
        let mut depth = 0usize;
        let mut start = None;
        for (k, &b) in s.as_bytes().iter().enumerate().rev() {
            if b == close {
                depth += 1;
            } else if b == open {
                depth -= 1;
                if depth == 0 {
                    start = Some(k);
                    break;
                }
            }
        }
        let Some(start) = start else {
            return Arguments::Closed;
        };
        s = s.get(..start).unwrap_or("").trim_end_matches([' ', '\t']);
        groups += 1;
    }
    let name_start = s.trim_end_matches(char::is_alphabetic);
    let name = s.get(name_start.len()..).unwrap_or("");
    if !name_start.ends_with('\\') || name.is_empty() {
        return Arguments::Closed;
    }
    // The macro that a definition defines can be a control word without
    // braces (oracle: `\newcommand\x`, `{y}` is one raw block).
    let definer = name_start
        .strip_suffix('\\')
        .unwrap_or("")
        .trim_end_matches([' ', '\t', '*']);
    let definer_start = definer.trim_end_matches(char::is_alphabetic);
    let definer_name = definer.get(definer_start.len()..).unwrap_or("");
    if definer_start.ends_with('\\')
        && !matches!(definer_name, "def" | "gdef" | "edef" | "xdef" | "let")
        && DEFINITIONS.iter().any(|d| d.get(1..) == Some(definer_name))
    {
        Arguments::AfterLineBreak
    } else if name == "parbox"
        || weavon_latex_reader::command_class(name) == weavon_latex_reader::CommandClass::Block
    {
        Arguments::AfterSpace
    } else if groups > 0 && DEFINITIONS.iter().any(|d| d.get(1..) == Some(name)) {
        // The first argument of a definition is on its line (oracle:
        // `\renewcommand`, `{\x}`, `{y}` is text).
        Arguments::AfterLineBreak
    } else {
        Arguments::Closed
    }
}

/// Reads the option and argument groups at the start of `line`, which
/// starts with a group, after spaces. Tells whether the line holds only
/// groups that close on it. A backslash escapes the next character.
fn argument_groups(line: &str) -> bool {
    let bytes = line.as_bytes();
    crate::step(bytes.len());
    let mut k = 0;
    loop {
        while bytes.get(k).is_some_and(|b| matches!(b, b' ' | b'\t')) {
            k += 1;
        }
        let (open, close) = match bytes.get(k) {
            Some(b'{') => (b'{', b'}'),
            Some(b'[') => (b'[', b']'),
            None => return true,
            _ => return false,
        };
        let mut depth = 0usize;
        loop {
            match bytes.get(k) {
                None => return false,
                Some(b'\\') => k += 1,
                Some(&b) if b == open => depth += 1,
                Some(&b) if b == close => {
                    depth -= 1;
                    if depth == 0 {
                        k += 1;
                        break;
                    }
                }
                Some(_) => {}
            }
            k += 1;
        }
    }
}

/// Tells whether the text from byte `i` of `text` starts with raw TeX that
/// Pandoc reads as a block in a paragraph: a command of class `Block` or an
/// environment that is not math, with its end. `ends` gets the last
/// position of each `\end{name}` of `text` at the first environment.
/// `environments` gets the environments of `text` at the first one whose
/// content `checks_nesting` checks.
pub(super) fn tex_block_at<'t>(
    text: &'t str,
    i: usize,
    ends: &mut Option<HashMap<&'t str, usize>>,
    environments: &mut Option<TexText>,
) -> bool {
    use weavon_latex_reader::{CommandClass, RawKind};
    let rest = text.get(i..).unwrap_or("");
    let name_len = rest
        .get(1..)
        .unwrap_or("")
        .find(|c: char| !c.is_alphabetic())
        .unwrap_or(rest.len().saturating_sub(1));
    let name = rest.get(1..1 + name_len).unwrap_or("");
    let window = if name == "begin" {
        let Some(env) = rest
            .strip_prefix("\\begin{")
            .and_then(|r| r.get(..r.find('}')?))
        else {
            return false;
        };
        if MATH_ENVIRONMENTS.contains(&env.trim_end_matches('*')) {
            return false;
        }
        let ends = ends.get_or_insert_with(|| {
            crate::step(text.len());
            let mut ends = HashMap::new();
            for (k, _) in text.match_indices("\\end{") {
                let after = text.get(k + 5..).unwrap_or("");
                if let Some(close) = after.find('}') {
                    ends.insert(after.get(..close).unwrap_or(""), k);
                }
            }
            ends
        });
        let after = rest.get("\\begin{}".len() + env.len()..).unwrap_or("");
        if checks_nesting(env, after)
            && environments
                .get_or_insert_with(|| TexText::new(text))
                .env_end(i, env)
                .is_none()
        {
            return false;
        }
        match ends.get(env) {
            Some(&end) if end > i => rest.get(..end - i + env.len() + 6).unwrap_or(rest),
            _ => return false,
        }
    } else if weavon_latex_reader::command_class(name) == CommandClass::Block {
        let mut window = rest.len().min(1024);
        while !rest.is_char_boundary(window) {
            window -= 1;
        }
        rest.get(..window).unwrap_or("")
    } else {
        return false;
    };
    crate::step(window.len().min(64));
    let raw = if name == "begin" {
        weavon_latex_reader::raw_tex_inline(window)
    } else {
        crate::raw_tex::inline_command(window)
    };
    matches!(
        raw.map(|raw| raw.kind),
        Some(RawKind::Environment { math: false } | RawKind::Command(CommandClass::Block))
    )
}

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

impl Cold<'_> {
    pub fn title_block(&mut self, lines: &[Ln]) -> usize {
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
            let value = MetaValue::MetaInlines(vec![self.placeholder(&date)]);
            self.meta.insert("date", value);
        }
        i
    }

    pub fn mmd_title_block(&mut self, lines: &[Ln]) -> usize {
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
            let value = MetaValue::MetaInlines(vec![self.placeholder(&value)]);
            self.meta.insert(key, value);
        }
        i
    }

    pub fn abbreviation(&mut self, lines: &[Ln]) -> Option<usize> {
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
}

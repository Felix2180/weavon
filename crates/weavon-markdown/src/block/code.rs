use super::*;

pub(super) fn fence_open(s: &str) -> Option<(char, usize, usize, &str)> {
    let ind = indent(s);
    if ind > 3 {
        return None;
    }
    let t = s.get(ind..)?;
    let c = t.chars().next()?;
    if c != '`' && c != '~' {
        return None;
    }
    let n = t.len() - t.trim_start_matches(c).len();
    if n < 3 {
        return None;
    }
    let info = t.get(n..)?;
    if c == '`' && info.contains('`') {
        return None;
    }
    Some((c, n, ind, info))
}

/// Tells whether the line `t` closes a fence of `n` or more characters `c`.
fn closes_code_fence(t: &str, c: char, n: usize) -> bool {
    if indent(t) >= 4 {
        return false;
    }
    let tt = t.trim_matches(SPACE);
    tt.len() - tt.trim_start_matches(c).len() >= n && tt.trim_start_matches(c).is_empty()
}

impl Parser {
    /// Returns the index of the line that ends a TeX environment that the
    /// paragraph lines `range` leave open. `at` is the index of `lines` in
    /// the slice of `fences`.
    pub(super) fn open_tex_end(
        &self,
        lines: &[Ln],
        range: Range<usize>,
        at: usize,
        fences: &mut FenceMemo,
    ) -> Option<usize> {
        if !self.ext(Extension::RawTex) {
            return None;
        }
        let end = range.end;
        let slice = lines.get(range)?;
        if !slice.iter().any(|l| l.t().contains("\\begin{")) {
            return None;
        }
        let text: Vec<&str> = slice.iter().map(|l| l.t()).collect();
        let text = text.join("\n");
        crate::step(text.len());
        let name = text.match_indices("\\begin{").find_map(|(k, _)| {
            let rest = text.get(k + 7..)?;
            let name = rest.get(..rest.find('}')?)?;
            let marker = format!("\\end{{{name}}}");
            (!name.is_empty() && !rest.contains(&marker)).then(|| Text::new(name))
        })?;
        let marker = format!("\\end{{{name}}}");
        let from = at + end + 1;
        if let Some(&(start, found)) = fences.tex_ends.get(&name)
            && from >= start
            && found.is_none_or(|m| m >= from)
        {
            return found.map(|m| m - at);
        }
        let found = lines
            .get(end + 1..)?
            .iter()
            .position(|l| {
                crate::step(1 + l.t().len());
                l.t().contains(&marker)
            })
            .map(|k| at + end + 1 + k);
        fences.tex_ends.insert(name, (from, found));
        found.map(|m| m - at)
    }

    /// Parses a fenced code block at `lines`, which start at line `at` of
    /// the slice of `fences`.
    pub(super) fn fenced_code(
        &mut self,
        lines: &[Ln],
        at: usize,
        fences: &mut FenceMemo,
        out: &mut Vec<Block>,
    ) -> Option<usize> {
        let first = lines.first()?;
        let (c, n, ind, info) = fence_open(first.t())?;
        let (from, end) = (
            fences.tokens.offset + at,
            fences.tokens.offset + at + lines.len(),
        );
        if fences
            .tokens
            .fences_cover(FenceSearch::Block, c, from, n, end)
        {
            #[cfg(test)]
            crate::check_cache(&false, || {
                lines.iter().skip(1).any(|l| closes_code_fence(l.t(), c, n))
            });
            return None;
        }
        let enabled = if c == '`' {
            self.ext(Extension::BacktickCodeBlocks)
        } else {
            self.ext(Extension::FencedCodeBlocks)
        };
        if !enabled {
            return None;
        }
        let info = info.trim_matches(SPACE);
        let mut raw_format = None;
        let attr = if info.is_empty() {
            Attr::default()
        } else if info.starts_with('{') {
            if let Some(format) = self.raw_attribute(info) {
                raw_format = Some(format);
                Attr::default()
            } else if self.ext(Extension::FencedCodeAttributes) {
                self.parse_attr(info)?
            } else {
                return None;
            }
        } else {
            // Oracle probes: `foo{.bar}` is the class `foo` and an attribute
            // block. `foo}` and `f{o` are no fence information.
            let word = info
                .split(|c: char| c.is_whitespace() || c == '{')
                .next()
                .unwrap_or("");
            if word.contains('}') {
                return None;
            }
            let after = info.get(word.len()..).unwrap_or("").trim_matches(SPACE);
            let mut attr = if after.is_empty() {
                Attr::default()
            } else if after.starts_with('{') && self.ext(Extension::FencedCodeAttributes) {
                self.parse_attr(after)?
            } else {
                return None;
            };
            attr.classes.insert(0, language_id(word));
            attr
        };
        let mut j = 1;
        let mut closed = false;
        let mut total_len = 0usize;
        while let Some(line) = lines.get(j) {
            crate::step(1);
            let t = line.t();
            if closes_code_fence(t, c, n) {
                closed = true;
                j += 1;
                break;
            }
            if j > 1 {
                total_len += 1;
            }
            total_len += t.len();
            j += 1;
        }
        if !closed {
            let mut failures = fences.tokens.ensure_fences().borrow_mut();
            failures.record(FenceSearch::Block, c, from, n, end);
            return None;
        }
        let body_end = j - 1;
        let mut text = Text::with_capacity(total_len);
        for (idx, line) in lines.get(1..body_end).unwrap_or(&[]).iter().enumerate() {
            if idx > 0 {
                text.push('\n');
            }
            text.push_str(&line.code_text(ind, self.tab_stop, false));
        }
        match raw_format {
            Some(format) => out.push(Block::raw_block(self.raw_format(&format, &text), text)),
            None => out.push(Block::code_block(attr, text)),
        }
        Some(j)
    }

    fn raw_attribute(&self, info: &str) -> Option<Text> {
        if !self.ext(Extension::RawAttribute) {
            return None;
        }
        let inner = info
            .strip_prefix('{')?
            .strip_suffix('}')?
            .trim_matches(SPACE);
        let name = inner.strip_prefix('=')?;
        (!name.is_empty()
            && name
                .chars()
                .all(|c| c.is_alphanumeric() || c == '_' || c == '-'))
        .then(|| Text::new(name))
    }

    pub(super) fn indented_code(&mut self, lines: &[Ln], out: &mut Vec<Block>) -> usize {
        let mut body: Vec<Cow<'_, str>> = Vec::new();
        let mut j = 0;
        let mut last_text = 0;
        while let Some(line) = lines.get(j) {
            crate::step(1);
            if line.is_blank() {
                body.push(line.code_text(4, self.tab_stop, true));
                j += 1;
                continue;
            }
            if line.indent() < 4 {
                break;
            }
            body.push(line.code_text(4, self.tab_stop, true));
            j += 1;
            last_text = j;
        }
        body.truncate(last_text);
        let attr = Attr::new("", self.indented_code_classes.clone(), vec![]);
        let mut text = Text::default();
        for (idx, line) in body.iter().enumerate() {
            if idx > 0 {
                text.push('\n');
            }
            text.push_str(line);
        }
        out.push(Block::code_block(attr, text));
        last_text
    }

    /// Reads a code block of `literate_haskell`: lines with bird tracks
    /// (`>`, or `<` before a space) that a blank line or the end follows, or
    /// a `code` environment.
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
            if self.no_marker_below.get(&key(line)) == Some(&end_key) {
                return None;
            }
            crate::step(line.t().len());
            if let Some(end) = line.t().find(marker) {
                return Some((k, end));
            }
        }
        for line in lines.iter().skip(1) {
            self.no_marker_below.insert(key(line), end_key);
            self.kept_sources.push(Rc::clone(&line.src));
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
        let mut j = 1;
        let mut bytes = s.len();
        let may_span_lines = s.starts_with("\\parbox") || s.starts_with("\\makeatletter");
        while let Some(line) = lines.get(j) {
            if line.is_blank()
                || bytes >= 64 * 1024
                || (!may_span_lines && !line.t().trim_start_matches(SPACE).starts_with('\\'))
            {
                break;
            }
            bytes = bytes.saturating_add(line.t().len() + 1);
            crate::step(1);
            j += 1;
        }
        let parts: Vec<&str> = std::iter::once(s)
            .chain(lines.get(1..j).unwrap_or(&[]).iter().map(Ln::t))
            .collect();
        let text = parts.join("\n");
        crate::step(text.len());
        let Some((end, raw)) = weavon_latex_reader::raw_tex_block(&text) else {
            return Ok(None);
        };
        let before = text.get(..end).unwrap_or("");
        let line = before.matches('\n').count();
        let line_text = parts.get(line).copied().unwrap_or("");
        let col = end - before.rfind('\n').map_or(0, |k| k + 1);
        out.push(Block::raw_block(Format::new("tex"), raw));
        let rest_len = line_text.len().saturating_sub(col);
        Ok(Some(self.rest_after(lines, line, rest_len, false, out)?))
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
        let end = format!("\\end{{{name}}}");
        let begin = format!("\\begin{{{name}}}");
        // No end marker on this line or below: no search for the closer.
        if !lines.first().is_some_and(|l| l.t().contains(&end))
            && self.marker_below(lines, &end).is_none()
        {
            return Ok(None);
        }
        let mut depth = 0usize;
        for (j, line) in lines.iter().enumerate() {
            crate::step(1);
            let t = if j == 0 {
                line.t().trim_start_matches(SPACE)
            } else {
                line.t()
            };
            // The markers of the line in order; the closer that brings the
            // depth to zero ends the environment.
            let mut marks: Vec<(usize, bool)> = t
                .match_indices(&begin)
                .map(|(k, _)| (k, true))
                .chain(t.match_indices(&end).map(|(k, _)| (k, false)))
                .collect();
            marks.sort_unstable();
            let mut close_at = None;
            for (k, opens) in marks {
                if opens {
                    depth += 1;
                } else {
                    depth = depth.saturating_sub(1);
                    if depth == 0 {
                        close_at = Some(k + end.len());
                        break;
                    }
                }
            }
            let Some(close_at) = close_at else {
                continue;
            };
            let mut body: Vec<&str> = std::iter::once(
                lines
                    .first()
                    .map_or("", |l| l.t().trim_start_matches(SPACE)),
            )
            .chain(lines.get(1..j).unwrap_or(&[]).iter().map(Ln::t))
            .take(j)
            .collect();
            body.push(t.get(..close_at).unwrap_or(t));
            out.push(Block::raw_block(
                Format::new("tex"),
                Text::new(body.join("\n")),
            ));
            let rest_len = t.len().saturating_sub(close_at);
            return Ok(Some(self.rest_after(lines, j, rest_len, false, out)?));
        }
        Ok(None)
    }

    /// Keeps the macro definitions of the raw TeX `raw` for the math that
    /// follows, with `latex_macros`.
    pub(crate) fn define_macros(&mut self, raw: &str) {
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
        if !self.counting
            && self.ext(Extension::LatexMacros)
            && DEFINITIONS.iter().any(|d| raw.contains(d))
        {
            crate::step(raw.len());
            self.macros.define(raw);
        }
    }

    /// Expands the macros of the raw TeX read so far.
    pub(crate) fn expand_math(&mut self, math: &str) -> Text {
        if !self.ext(Extension::LatexMacros) {
            return Text::new(math);
        }
        self.macros.expand_math(math)
    }

    /// Expands the macros in one raw TeX command.
    pub(crate) fn expand_raw_inline(&mut self, text: &str) -> Text {
        if self.ext(Extension::LatexMacros) {
            self.macros.expand_inline(text)
        } else {
            text.into()
        }
    }
}

/// Tells whether the text from byte `i` of `text` starts with raw TeX that
/// Pandoc reads as a block in a paragraph: a command of class `Block` or an
/// environment that is not math, with its end. `ends` gets the last
/// position of each `\end{name}` of `text` at the first environment.
pub(super) fn tex_block_at<'t>(
    text: &'t str,
    i: usize,
    ends: &mut Option<HashMap<&'t str, usize>>,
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
    matches!(
        weavon_latex_reader::raw_tex_inline(window).map(|raw| raw.kind),
        Some(RawKind::Environment { math: false } | RawKind::Command(CommandClass::Block))
    )
}

fn language_id(word: &str) -> Text {
    let lower: Text = word.chars().flat_map(char::to_lowercase).collect();
    match lower.as_str() {
        "c++" => Text::new("cpp"),
        "objective-c" => Text::new("objectivec"),
        _ => lower,
    }
}

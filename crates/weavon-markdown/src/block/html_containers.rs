use super::*;

/// The rest of a line after an HTML element is read in a loop, not by a
/// new level of recursion for each element of the line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum RestHandoff {
    Off,
    /// `rest_as_lines` calls `block_at` for the rest of a line.
    Armed,
    /// That `block_at` calls `html_block` for its first line.
    Html,
    /// That element ends before more text of line `line` of the slice: the
    /// last `len` bytes of its text.
    Deferred {
        line: usize,
        len: usize,
    },
}
/// Makes a line from `rest`, the end of `lines[at]`, that shares its text
/// when it can: a cache keyed by the shared text then knows the line.
fn rest_line(lines: &[Ln], at: usize, rest: &str, n: u32) -> Ln {
    lines
        .get(at)
        .map_or_else(|| Ln::new(rest, n), |line| line.tail(rest, n))
}

impl Parser {
    /// Ends the paragraph of `lines` at the byte offset `k` of its text, where
    /// a block tag or raw TeX of a block starts, and reads it and the rest
    /// as blocks.
    pub(super) fn paragraph_before_tag(
        &mut self,
        lines: &[Ln],
        text: &str,
        k: usize,
        out: &mut Vec<Block>,
    ) -> Result<Option<usize>> {
        let before = text.get(..k).unwrap_or("");
        let l = before.matches('\n').count();
        let col = k - before.rfind('\n').map_or(0, |p| p + 1);
        let (Some(line), Some(rest)) = (lines.get(l), lines.get(l..)) else {
            return Ok(None);
        };
        // The blocks after the tag read the rest of the line again. A
        // budget keeps the time linear for a long line with many tags.
        let again = line.t().len().saturating_sub(col);
        if again > self.split_budget {
            self.split_budget = 0;
            return Ok(None);
        }
        self.split_budget -= again;
        // The tag line starts at the tag for the HTML block, with no copy of
        // the lines after it.
        let saved = line.skip_to(col);
        let mut blocks = Vec::new();
        let parsed = if text.get(k..).is_some_and(|t| t.starts_with('\\')) {
            self.raw_tex_block(rest, &mut blocks)
        } else {
            self.html_block_at(rest, &mut blocks)
        };
        line.restore(saved);
        let Some(n) = parsed? else {
            return Ok(None);
        };
        out.push(Block::Plain(vec![
            self.placeholder(before.trim_matches(SPACE)),
        ]));
        out.extend(blocks);
        Ok(Some(l + n))
    }

    pub(super) fn html_block(
        &mut self,
        lines: &[Ln],
        out: &mut Vec<Block>,
    ) -> Result<Option<usize>> {
        if lines.first().is_none_or(|l| l.indent() > 3) {
            return Ok(None);
        }
        self.html_block_at(lines, out)
    }

    /// Parses an HTML block at the first line, at any indentation.
    pub(super) fn html_block_at(
        &mut self,
        lines: &[Ln],
        out: &mut Vec<Block>,
    ) -> Result<Option<usize>> {
        let defer = std::mem::replace(&mut self.rest, RestHandoff::Off) == RestHandoff::Html;
        if !self.ext(Extension::RawHtml) && !self.ext(Extension::NativeDivs) {
            return Ok(None);
        }
        let Some(first) = lines.first() else {
            return Ok(None);
        };
        let s = first.t().trim_start_matches(SPACE);
        if !s.starts_with('<') {
            return Ok(None);
        }
        // A comment or a processing instruction is a block only at the start
        // of the line.
        if first.t().starts_with('<') && starts_comment_or_pi(s) {
            return self.raw_token_block(lines, defer, out);
        }
        self.html_element_block(lines, defer, out)
    }

    /// Tells whether the start tag at the start of `s`, complete on its
    /// line, gives its element Markdown content with `markdown_attribute`.
    fn markdown_content(&self, s: &str) -> bool {
        let Some(tag) = html_tag_len(s).and_then(|n| s.get(..n)) else {
            return false;
        };
        match tag_parts(tag)
            .1
            .into_iter()
            .find(|(k, _)| k.eq_ignore_ascii_case("markdown"))
        {
            Some((_, value)) => value != "0",
            None => self.markdown_inside,
        }
    }

    /// Parses an HTML element at the first line. A separate function keeps
    /// its large stack frame off the path of a comment.
    #[inline(never)]
    fn html_element_block(
        &mut self,
        lines: &[Ln],
        defer: bool,
        out: &mut Vec<Block>,
    ) -> Result<Option<usize>> {
        let Some(first) = lines.first() else {
            return Ok(None);
        };
        let s = first.t().trim_start_matches(SPACE);
        // Join the lines so that a tag can span lines. A raw element can
        // contain blank lines, so it uses all lines; a tag ends at the first
        // blank line.
        let needs_all = html_tag_name(s).is_some_and(|(name, _)| {
            matches!(name.as_str(), "pre" | "script" | "style" | "textarea")
                || !self.ext(Extension::MarkdownInHtmlBlocks)
                // With `markdown_attribute`, an element without the
                // attribute is raw, except a native div.
                || (self.ext(Extension::MarkdownAttribute)
                    && !(name == "div" && self.ext(Extension::NativeDivs))
                    && !self.markdown_content(s))
        });
        let block_end = if needs_all {
            lines.len()
        } else {
            let mut k = 0;
            while let Some(line) = lines.get(k) {
                if line.is_blank() {
                    break;
                }
                k += 1;
                if line.t().contains('>') {
                    break;
                }
            }
            k
        };
        // One line is not copied: a line with many elements reads each one
        // from the shared text.
        let joined: std::borrow::Cow<'_, str> = if block_end <= 1 {
            std::borrow::Cow::Borrowed(first.t())
        } else {
            let parts: Vec<&str> = lines
                .get(..block_end)
                .unwrap_or(&[])
                .iter()
                .map(|l| l.t())
                .collect();
            let joined = parts.join("\n");
            crate::step(joined.len());
            std::borrow::Cow::Owned(joined)
        };
        let start = joined.len() - joined.trim_start_matches(' ').len();
        let text = joined.get(start..).unwrap_or("");
        // The length of the text after the element on its last line. Only a
        // joined text has a line break, so one long line is not searched
        // again for each of its elements.
        let line_len = |after: &str| {
            if block_end <= 1 {
                after.len()
            } else {
                after.find('\n').unwrap_or(after.len())
            }
        };
        let Some((name, closing)) = html_tag_name(s) else {
            return Ok(None);
        };
        if !BLOCK_TAGS.contains(&name.as_str()) {
            return Ok(None);
        }
        let Some(tag_len) = html_tag_len(text) else {
            return Ok(None);
        };
        let tag = text.get(..tag_len).unwrap_or("");
        let tag_lines = tag.matches('\n').count();
        let after_tag = text.get(tag_len..).unwrap_or("");
        let native_div = name == "div" && !closing && self.ext(Extension::NativeDivs);
        if !self.ext(Extension::RawHtml) && (!native_div || first.indent() > 0) {
            return Ok(None);
        }
        if closing {
            out.push(Block::raw_block(Format::new("html"), Text::new(tag)));
            return Ok(Some(self.rest_after(
                lines,
                tag_lines,
                line_len(after_tag),
                defer,
                out,
            )?));
        }
        let verbatim = matches!(name.as_str(), "pre" | "script" | "style" | "textarea");
        // With `markdown_attribute`, the attribute `markdown` with a value
        // other than `0` makes the content Markdown. Without the attribute,
        // the content of an element inside such an element is Markdown.
        let by_attribute = self.ext(Extension::MarkdownAttribute) && !native_div;
        let in_markdown = native_div
            || if by_attribute {
                self.markdown_content(tag)
            } else {
                self.ext(Extension::MarkdownInHtmlBlocks)
            };
        let inside = by_attribute || self.markdown_inside;
        if verbatim || !in_markdown {
            let close = format!("</{name}");
            let mut depth = 0usize;
            let lower = text.to_ascii_lowercase();
            let open = format!("<{name}");
            let mut idx = 0;
            let mut end = None;
            while idx < lower.len() {
                crate::step(1);
                let rest = lower.get(idx..).unwrap_or("");
                if rest.starts_with(&close) {
                    if depth <= 1 {
                        let close_len = rest.find('>').map_or(rest.len(), |k| k + 1);
                        end = Some(idx + close_len);
                        break;
                    }
                    depth -= 1;
                    idx += close.len();
                } else if rest.starts_with(&open) && !verbatim {
                    depth += 1;
                    idx += open.len();
                } else if rest.starts_with(&open) && depth == 0 {
                    depth = 1;
                    idx += open.len();
                } else if verbatim || !rest.starts_with('<') {
                    idx += rest.chars().next().map_or(1, char::len_utf8);
                } else if rest.starts_with("<!--") {
                    // A comment hides the tags in it. A comment with no end
                    // holds the rest of the text, so no closer follows.
                    match rest.get(4..).and_then(|r| r.find("-->")) {
                        Some(k) => idx += k + 7,
                        None => break,
                    }
                } else if html_tag_name(rest).is_some() {
                    match tag_extent(rest) {
                        Ok(n) => idx += n,
                        Err(true) => break,
                        Err(false) => idx += 1,
                    }
                } else {
                    idx += 1;
                }
            }
            // With no closing tag, and for an element that can be inline,
            // the raw block is the tag alone.
            let inline_element = !verbatim
                && (NON_INTERRUPTING_TAGS.contains(&name.as_str())
                    || MID_LINE_INLINE_TAGS.contains(&name.as_str()));
            let Some(end) = end.filter(|_| !inline_element) else {
                out.push(Block::raw_block(Format::new("html"), Text::new(tag)));
                return Ok(Some(self.rest_after(
                    lines,
                    tag_lines,
                    line_len(after_tag),
                    defer,
                    out,
                )?));
            };
            let raw = text.get(..end).unwrap_or("");
            let used_lines = raw.matches('\n').count();
            let after = text.get(end..).unwrap_or("");
            out.push(Block::raw_block(Format::new("html"), Text::new(raw)));
            return Ok(Some(self.rest_after(
                lines,
                used_lines,
                line_len(after),
                defer,
                out,
            )?));
        }
        // Markdown inside the element: find the matching closing tag.
        let first_rest = after_tag.get(..line_len(after_tag)).unwrap_or("");
        // The line after the tag gives the indentation of the content of a
        // raw element. Each block of the content can start after that many
        // spaces, so indented content is not a code block.
        let content_indent = if native_div || !blank(first_rest) {
            0
        } else {
            lines
                .get(tag_lines + 1)
                .filter(|line| !line.is_blank())
                .map_or(0, Ln::indent)
        };
        let first_line = blank(first_rest).then_some(tag_lines + 1);
        let scan = CloserScan::new(self, &name, first_line, content_indent);
        let closer = self.html_closer(scan, lines);
        if closer.is_none() {
            // No closing tag follows: the element holds the rest of the lines.
            // Consecutive opening tags on the first line nest without copies.
            let mut attrs = vec![(html_attr(tag), 1)];
            let mut text = first_rest.trim_start_matches(SPACE);
            while native_div
                && attrs.len() < self.max_depth.saturating_sub(self.depth).max(1)
                && html_tag_name(text).is_some_and(|(n, c)| n == "div" && !c)
                && let Some(len) = html_tag_len(text)
            {
                let column = if tag_lines == 0 {
                    first.t().len() - text.len() + 1
                } else {
                    1
                };
                attrs.push((html_attr(text.get(..len).unwrap_or("")), column));
                text = text.get(len..).unwrap_or("").trim_start_matches(SPACE);
            }
            self.cover_tokens(lines, tag_lines);
            let following = lines.get(tag_lines + 1..).unwrap_or(&[]);
            let saved = std::mem::replace(&mut self.in_list, false);
            let saved_inside = std::mem::replace(&mut self.markdown_inside, inside);
            let extra = attrs.len().saturating_sub(1);
            self.depth += extra;
            // The content ends where the lines end, so a last paragraph is a
            // `Plain` before an outer closing tag (oracle: `<ol>`, `<li>one`,
            // `</ol>`).
            let end_blank = self.end_blank;
            let blocks = if blank(text) {
                if VOID_TAGS.contains(&name.as_str()) || tag.ends_with("/>") {
                    // An element with no content: only the next line loses
                    // the spaces.
                    if let Some(next) = following.first() {
                        next.gobble(content_indent);
                    }
                } else {
                    self.gobble = content_indent;
                }
                self.blocks_open(following, end_blank)
            } else if let Some(line) = lines.get(tag_lines).filter(|l| l.t().ends_with(text)) {
                // The content starts after the tag on its line: the line
                // starts there while the content is read, so the content is
                // a part of these lines and shares their token index.
                self.cover_tokens(lines, tag_lines.saturating_sub(1));
                let saved = line.skip_to(line.t().len() - text.len());
                let blocks = self.blocks_open(lines.get(tag_lines..).unwrap_or(&[]), end_blank);
                line.restore(saved);
                blocks
            } else {
                let mut inner = vec![rest_line(
                    lines,
                    tag_lines,
                    text,
                    first_n_of(lines, tag_lines),
                )];
                inner.extend(following.iter().cloned());
                self.blocks_open(&inner, end_blank)
            };
            self.depth -= extra;
            self.in_list = saved;
            self.markdown_inside = saved_inside;
            let mut blocks = blocks?;
            if native_div {
                let close = self.pos(self.end_line);
                for (attr, column) in attrs.into_iter().rev() {
                    let mut open = self.pos(first.n);
                    open.column = u32::try_from(column).unwrap_or(1);
                    self.warn(LogMessage::UnclosedDiv(open, close.clone()));
                    blocks = vec![Block::div(attr, blocks)];
                }
                out.extend(blocks);
            } else {
                out.push(Block::raw_block(Format::new("html"), Text::new(tag)));
                out.extend(blocks);
            }
            return Ok(Some(lines.len()));
        }
        let Some((close_line, close_pos)) = closer else {
            return Ok(None);
        };
        let mut inner: Vec<Ln> = Vec::new();
        let mut closer_own_line = true;
        let first_n = first_n_of(lines, tag_lines);
        let first_line = lines.get(tag_lines).map_or("", |l| l.t());
        let first_rest_start = first_line.len().saturating_sub(first_rest.len());
        if close_line == tag_lines {
            let before = first_line.get(first_rest_start..close_pos).unwrap_or("");
            if !blank(before) {
                inner.push(Ln::new(before.trim_start_matches(SPACE), first_n));
                closer_own_line = false;
            }
        } else {
            if !blank(first_rest) {
                inner.push(Ln::new(first_rest.trim_start_matches(SPACE), first_n));
            }
            // Spaces before the closing tag of a native div end its content
            // like text does: the last paragraph is a Plain.
            let spaced_div_closer = |before: &str| native_div && !before.is_empty();
            let before_blank = lines.get(close_line).is_none_or(|l| {
                let before = l.t().get(..close_pos).unwrap_or("");
                blank(before) && !spaced_div_closer(before)
            });
            if !blank(first_rest) || !before_blank {
                inner.extend(
                    lines
                        .get(tag_lines + 1..close_line)
                        .unwrap_or(&[])
                        .iter()
                        .cloned(),
                );
            }
            if let Some(line) = lines.get(close_line) {
                let before = line.t().get(..close_pos).unwrap_or("");
                if !blank(before) {
                    inner.push(Ln::new(before, line.n));
                    closer_own_line = false;
                } else if spaced_div_closer(before) {
                    closer_own_line = false;
                }
            }
        }
        let close_text = lines
            .get(close_line)
            .and_then(|l| l.t().get(close_pos..))
            .unwrap_or("");
        let tag_end = close_text.find('>').map_or(close_text.len(), |k| k + 1);
        let close = Some((
            Text::new(close_text.get(..tag_end).unwrap_or("")),
            close_text.get(tag_end..).unwrap_or(""),
        ));
        let j = close_line + 1;
        // When the content is a run of whole lines, it is a slice of the
        // lines, so a nested element does not copy the lines again.
        let whole_lines = close_line > tag_lines && blank(first_rest) && closer_own_line;
        let saved = std::mem::replace(&mut self.in_list, false);
        let saved_inside = std::mem::replace(&mut self.markdown_inside, inside);
        self.gobble = content_indent;
        let blocks = if whole_lines {
            self.cover_tokens(lines, tag_lines);
            let content = lines.get(tag_lines + 1..close_line).unwrap_or(&[]);
            self.blocks_open(content, native_div)
        } else {
            if native_div && closer_own_line {
                inner.push(Ln::new("", 0));
            }
            self.blocks(&inner)
        };
        self.in_list = saved;
        self.markdown_inside = saved_inside;
        let blocks = blocks?;
        if native_div {
            let attr = html_attr(tag);
            out.push(Block::div(attr, blocks));
        } else {
            let start = if tag.ends_with("/>") {
                Text::new(tag)
            } else {
                render_start_tag(tag)
            };
            out.push(Block::raw_block(Format::new("html"), start));
            out.extend(blocks);
            if let Some((closer, _)) = &close {
                out.push(Block::raw_block(Format::new("html"), closer.clone()));
            }
        }
        if let Some((_, rest)) = close
            && !blank(rest)
        {
            return Ok(Some(self.rest_after(
                lines,
                close_line,
                rest.len(),
                defer,
                out,
            )?));
        }
        Ok(Some(j))
    }

    /// Reads the last `len` bytes of `lines[at]`, the text after an element,
    /// as blocks and returns the number of lines used. With `defer`, the
    /// loop of `rest_as_lines` that reads this element reads the text.
    pub(super) fn rest_after(
        &mut self,
        lines: &[Ln],
        at: usize,
        len: usize,
        defer: bool,
        out: &mut Vec<Block>,
    ) -> Result<usize> {
        let t = lines.get(at).map_or("", Ln::t);
        let rest = t.get(t.len().saturating_sub(len)..).unwrap_or("");
        if blank(rest) {
            return Ok(at + 1);
        }
        let len = rest.trim_start_matches(SPACE).len();
        if defer {
            self.rest = RestHandoff::Deferred { line: at, len };
            return Ok(at + 1);
        }
        self.rest_as_lines(lines, at, len, out)
    }

    /// Reads the last `len` bytes of `lines[at]` and the lines after it as
    /// one block and returns the number of lines used. The line starts
    /// there in place, so the lines are not copied. An element in that
    /// block with more text after it on its line hands the text back to
    /// this loop, so many elements on one line use no recursion.
    fn rest_as_lines(
        &mut self,
        lines: &[Ln],
        mut at: usize,
        mut len: usize,
        out: &mut Vec<Block>,
    ) -> Result<usize> {
        loop {
            let Some(line) = lines.get(at) else {
                return Ok(at + 1);
            };
            let saved = line.skip_to(line.t().len().saturating_sub(len));
            self.rest = RestHandoff::Armed;
            let rest = lines.get(at..).unwrap_or(&[]);
            // The rest of a line inside a container is one more level of
            // recursion, so it counts against the depth limit.
            self.depth += 1;
            self.cover_tokens(lines, at.saturating_sub(1));
            let mut fences = self.fence_memo(rest);
            let used = self.block_at(rest, 0, false, &mut fences, out);
            self.depth -= 1;
            line.restore(saved);
            let handoff = std::mem::replace(&mut self.rest, RestHandoff::Off);
            let used = used?;
            match handoff {
                RestHandoff::Deferred {
                    line,
                    len: rest_len,
                } => {
                    at += line;
                    len = rest_len;
                }
                _ => return Ok(at + used.max(1)),
            }
        }
    }

    /// Reads a comment or a processing instruction at the start of
    /// `lines[0]` as a raw block.
    fn raw_token_block(
        &mut self,
        lines: &[Ln],
        defer: bool,
        out: &mut Vec<Block>,
    ) -> Result<Option<usize>> {
        let Some(first) = lines.first().filter(|_| self.ext(Extension::RawHtml)) else {
            return Ok(None);
        };
        let comment = first.t().starts_with("<!--");
        let found = match html_comment_or_pi_len(first.t()) {
            Some(end) => Some((0, end)),
            None => self.raw_end_below(lines, comment),
        };
        let Some((end_line, end)) = found else {
            return Ok(None);
        };
        // A setext underline on the next line makes the line a heading.
        if end_line == 0 && lines.get(1).is_some_and(|l| is_setext_underline(l.t())) {
            return Ok(None);
        }
        let mut raw = Text::default();
        for (k, line) in lines.iter().take(end_line + 1).enumerate() {
            if k > 0 {
                raw.push('\n');
            }
            let t = line.t();
            raw.push_str(if k == end_line {
                t.get(..end).unwrap_or(t)
            } else {
                t
            });
        }
        crate::step(raw.len());
        out.push(Block::raw_block(Format::new("html"), raw));
        let last = lines.get(end_line).map_or(0, |l| l.t().len());
        Ok(Some(self.rest_after(
            lines,
            end_line,
            last.saturating_sub(end),
            defer,
            out,
        )?))
    }
}

fn first_n_of(lines: &[Ln], index: usize) -> u32 {
    lines.get(index).map_or(0, |l| l.n)
}

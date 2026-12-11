use super::*;

impl<'a> CloserScan<'a> {
    /// Ends the open elements of a list item or a block quote that ends
    /// before the line `j`.
    #[inline(always)]
    pub(super) fn close_ended_frames(
        self,
        st: &mut RunState,
        j: usize,
        found: &mut impl FnMut(Pos, Option<Pos>, usize),
    ) {
        while let Some(frame) = st.stack.pop_if(|f| f.until <= j) {
            let open = frame.open;
            if frame.name == self.name && frame.reported(st.last_indented) {
                found(open, None, frame.until - open.0);
            }
        }
    }

    /// Reads the byte `at.b` at `st.i` of the line.
    #[inline(always)]
    pub(super) fn byte_at(
        self,
        st: &mut RunState,
        line: &ScanLine<'_>,
        at: ByteAt,
        index: &mut TokenIndex,
        raw_ends: &mut RawEnds,
        found: &mut impl FnMut(Pos, Option<Pos>, usize),
    ) -> Step {
        if let Some(step) = self.literal_token_at(st, line, at, index) {
            return step;
        }
        if at.b == b'\\' {
            return self.backslash_at(st, line, at, raw_ends);
        }
        if at.b != b'<' {
            st.i += 1;
            return Step::Next;
        }
        let (j, i, t) = (line.j, st.i, line.t);
        let rest = t.get(i..).unwrap_or("");
        if rest.starts_with("<![CDATA[") {
            return self.cdata_at(st, line);
        }
        let own = self.tag_at(rest).filter(|tag| {
            (!self.column_one_tags(self.name) || i == 0)
                && (!self.line_start_tags(self.name)
                    || at.at_lead
                        && (matches!(tag, Tag::Close) || j == 0 || line.starts_block || i > 0))
        });
        st.lead = own.is_some();
        let top_is_own = st.stack.last().is_none_or(|f| f.name == self.name);
        // In a container, only the tags of its own elements count.
        let top_in_scope = st.stack.last().is_none_or(|f| f.until == line.scope);
        if matches!(own, Some(Tag::Close))
            && top_is_own
            && top_in_scope
            && let Some(step) = self.own_close_tag_at(st, line, found)
        {
            return step;
        }
        // A closing tag of a nested element ends it.
        if !top_is_own
            && top_in_scope
            && let Some(step) = st.nested_close_tag_at(line, rest)
        {
            return step;
        }
        // A tag ends in its list item or block quote: the parse reads
        // the lines of the container apart (oracle: `<div>`,
        // `- <section x="`, `</div>` closes the div at line 3).
        let tag_end = index
            .tag_end(line.view(), (line.off + j, i))
            .map(|end| line.local(end))
            .filter(|end| end.0 < line.scope);
        // A block tag that can also be inline (such as `</script>`,
        // `<video>`, or `<del>`) starts a raw block only where no
        // leading space precedes it; other block tags also interrupt
        // text, including when the tag spans multiple lines.
        let block_tag_place = if is_mid_line_block_tag_name(rest) {
            at.at_block_lead == Some(true) || self.interrupting()
        } else {
            at.block_place(st, line)
        };
        // An opening tag of a block element that starts a block here.
        let nested = match html_tag_name(rest) {
            Some((name, false)) if name == self.name => {
                matches!(own, Some(Tag::Open)).then_some(name)
            }
            Some((name, false)) => {
                (block_tag_place && (!self.column_one_tags(&name) || i == 0)).then_some(name)
            }
            _ => None,
        };
        let Some(name) = nested else {
            return self.other_tag_at(st, line, rest, block_tag_place, tag_end);
        };
        // Only a complete tag that the block parser accepts starts a
        // block (oracle: `<section` or `<section !>` on a line is
        // text).
        let Some(body) = tag_end else {
            st.i += 1;
            return Step::Next;
        };
        self.nested_open_tag(st, line, &name, rest, body, raw_ends)
    }

    /// Skips a token at `st.i` that holds literal text, such as a code span
    /// or a comment.
    #[inline(always)]
    fn literal_token_at(
        self,
        st: &mut RunState,
        line: &ScanLine<'_>,
        at: ByteAt,
        index: &mut TokenIndex,
    ) -> Option<Step> {
        let (j, i, t) = (line.j, st.i, line.t);
        let end = line.local(index.end(line.view(), (line.off + j, i), self.rules)?);
        // A comment where a block starts is a raw block: an
        // indented line after it is code (oracle: `<div>`,
        // `<!--x-->`, `    </div>`, `</div>` closes at line 4).
        let raw_comment =
            at.block_place(st, line) && t.get(i..).is_some_and(|r| r.starts_with("<!--"));
        if end.0 > j {
            st.literal_until = Some((
                end,
                if raw_comment {
                    LiteralEnd::Comment
                } else {
                    LiteralEnd::Inline
                },
            ));
            return Some(Step::Break);
        }
        st.i = end.1;
        if raw_comment {
            st.block_start = t.get(st.i..).is_some_and(blank);
            st.code_after = st.block_start;
            st.block_lead = Some(true);
            st.comment_run = true;
        }
        Some(Step::Next)
    }

    /// Reads a backslash at `st.i`: the start of a raw TeX block, or an
    /// escape.
    #[inline(always)]
    fn backslash_at(
        self,
        st: &mut RunState,
        line: &ScanLine<'_>,
        at: ByteAt,
        raw_ends: &mut RawEnds,
    ) -> Step {
        let (j, i, t) = (line.j, st.i, line.t);
        if self.ext(Extension::RawTex)
            && let Some(end) = raw_tex_block_end(
                line.lines,
                (j, i),
                line.scope,
                at.at_block_lead == Some(true),
                st.raw_ends(raw_ends),
            )
        {
            if end.0 > j {
                st.literal_until = Some((
                    end,
                    LiteralEnd::Tag {
                        raw: false,
                        eats_space: true,
                    },
                ));
                return Step::Break;
            }
            st.i = end.1;
            st.block_start = t.get(end.1..).is_some_and(blank);
            st.block_lead = Some(true);
            st.comment_run = true;
            return Step::Next;
        }
        st.i += 2;
        Step::Next
    }

    /// Skips a CDATA section at `st.i`.
    #[inline(always)]
    fn cdata_at(self, st: &mut RunState, line: &ScanLine<'_>) -> Step {
        let (j, i) = (line.j, st.i);
        let from = (j, i + 9);
        let enclosing = st.stack.last().map_or(self.name, |f| f.name.as_str());
        let end = match &st.cdata {
            Some((start, name, cached))
                if *start <= from
                    && name.as_str() == enclosing
                    && match cached {
                        Ok(e) => *e >= from,
                        Err(limit) => from.0 < *limit,
                    } =>
            {
                *cached
            }
            _ => {
                let res = cdata_end(line.lines, from, enclosing);
                st.cdata = Some((from, Text::new(enclosing), res));
                res
            }
        };
        match end {
            Ok(end) if end.0 > j => {
                st.literal_until = Some((end, LiteralEnd::Inline));
                return Step::Break;
            }
            Ok(end) => st.i = end.1,
            Err(_) => st.i += 1,
        }
        Step::Next
    }

    /// Reads a closing tag of the element at `st.i`, inside an element of
    /// its own: the tag ends the innermost one.
    #[inline(always)]
    fn own_close_tag_at(
        self,
        st: &mut RunState,
        line: &ScanLine<'_>,
        found: &mut impl FnMut(Pos, Option<Pos>, usize),
    ) -> Option<Step> {
        let (j, i) = (line.j, st.i);
        let end = closing_tag_end_cached(
            line.lines,
            (j, i),
            self.name.len(),
            line.scope,
            &mut st.no_close_gt,
        )?;
        if let Some(open) = st.stack.pop() {
            if open.reported(st.last_indented) {
                found(open.open, Some((j, i)), line.lines.len() - open.open.0);
            }
            if st.stack.is_empty() {
                return Some(Step::Found((j, i)));
            }
        }
        Some(st.block_tag_end(line, end, true, false))
    }

    /// Reads a tag at `st.i` that opens no element in the content.
    #[inline(always)]
    fn other_tag_at(
        self,
        st: &mut RunState,
        line: &ScanLine<'_>,
        rest: &str,
        block_tag_place: bool,
        tag_end: Option<Pos>,
    ) -> Step {
        let (j, t) = (line.j, line.t);
        // An unmatched closing block tag (such as an orphan
        // `</section>`, `</pre>`, or `</p>`) is a raw block tag:
        // an indented line or comment (even after spaces) after it
        // starts a block (oracle: `<div>`, `</section> <!--x-->`,
        // `    </div>`, `</div>` puts `</div>` in a code block).
        let orphan_block_close = self.ext(Extension::RawHtml)
            && block_tag_place
            && html_tag_name(rest)
                .is_some_and(|(n, closing)| closing && BLOCK_TAGS.contains(&n.as_str()));
        match tag_end {
            Some(end) if orphan_block_close && end.0 > j => {
                st.literal_until = Some((
                    end,
                    LiteralEnd::Tag {
                        raw: true,
                        eats_space: true,
                    },
                ));
                return Step::Break;
            }
            Some(end) if orphan_block_close => {
                st.code_after = t.get(end.1..).is_some_and(blank);
                st.after_tag(t, end);
                st.comment_run = true;
            }
            Some(end) if end.0 > j => {
                st.literal_until = Some((end, LiteralEnd::Inline));
                return Step::Break;
            }
            Some(end) => st.i = end.1,
            None => st.i += 1,
        }
        Step::Next
    }

    /// Reads the opening tag of the block element `name` at `st.i`, which
    /// ends at `body`.
    #[inline(always)]
    fn nested_open_tag(
        self,
        st: &mut RunState,
        line: &ScanLine<'_>,
        name: &Text,
        rest: &str,
        body: Pos,
        raw_ends: &mut RawEnds,
    ) -> Step {
        let (j, i, t) = (line.j, st.i, line.t);
        let tag_text = if body.0 > j {
            let mut text = rest.to_owned();
            for l in line.lines.get(j + 1..=body.0).unwrap_or(&[]) {
                text.push('\n');
                text.push_str(l.t());
            }
            let cut = text.len() - line.lines.get(body.0).map_or(0, |l| l.t().len()) + body.1;
            text.truncate(cut);
            crate::step(text.len());
            std::borrow::Cow::Owned(text)
        } else {
            std::borrow::Cow::Borrowed(t.get(i..body.1).unwrap_or(""))
        };
        if html_tag_len(&tag_text) != Some(tag_text.len()) {
            st.i += 1;
            return Step::Next;
        }
        let (kind, raw_end) = self.nested_kind(st, line, name, &tag_text, body, raw_ends);
        // A tag of a block precedes the rest of the line.
        st.lead = kind.is_some();
        match kind {
            Some(Nested::Element {
                native_div,
                markdown_inside,
            }) => self.open_element(st, line, name, body, native_div, markdown_inside),
            Some(Nested::Raw) => match raw_end {
                Some(end) => st.block_tag_end(line, end, true, !is_verbatim(name)),
                None => {
                    st.i += 1;
                    Step::Next
                }
            },
            Some(Nested::Tag { raw }) => st.block_tag_end(line, body, raw, !is_verbatim(name)),
            None => {
                if body.0 > j {
                    st.literal_until = Some((body, LiteralEnd::Inline));
                    return Step::Break;
                }
                st.i = body.1;
                Step::Next
            }
        }
    }

    /// Tells what the opening tag `tag_text` of the element `name` at `st.i`
    /// starts, and the end of a raw element.
    #[inline(always)]
    fn nested_kind(
        self,
        st: &mut RunState,
        line: &ScanLine<'_>,
        name: &str,
        tag_text: &str,
        body: Pos,
        raw_ends: &mut RawEnds,
    ) -> (Option<Nested>, Option<Pos>) {
        let inside = st
            .stack
            .last()
            .map_or(self.markdown_inside, |f| f.markdown_inside);
        let kind = if st.stack.is_empty() {
            // The tag of the element itself.
            Some(Nested::Element {
                native_div: false,
                markdown_inside: self.markdown_inside,
            })
        } else {
            self.nested(name, tag_text, inside)
        };
        // The end of a raw element. Without a closer, the raw block
        // is the tag alone, but with `markdown_in_html_blocks` alone
        // the content of `<pre>` and the like is Markdown up to the
        // end (oracle: `<div>`, `<pre>`, `</div>` gives an unclosed
        // div with a raw `</div>`). The search reads only the lines
        // of the container.
        let mut raw_end = None;
        let kind = match kind {
            Some(Nested::Raw) => {
                let bound = line.scope.min(line.lines.len());
                let open = (line.j, st.i);
                let ends = st.raw_ends(raw_ends);
                raw_end = ends.end(line.lines.get(..bound).unwrap_or(&[]), open, body, name);
                if raw_end.is_some() {
                    kind
                } else if is_verbatim(name)
                    && self.ext(Extension::MarkdownInHtmlBlocks)
                    && !self.ext(Extension::MarkdownAttribute)
                {
                    Some(Nested::Element {
                        native_div: false,
                        markdown_inside: inside,
                    })
                } else {
                    Some(Nested::Tag { raw: true })
                }
            }
            _ => kind,
        };
        // The parse reads no element past its depth limit.
        let kind = match kind {
            Some(Nested::Element { .. })
                if !st.stack.is_empty() && st.stack.len() >= self.depth_left =>
            {
                Some(Nested::Tag { raw: false })
            }
            kind => kind,
        };
        (kind, raw_end)
    }

    /// Opens the element `name` with Markdown content at `st.i`, whose tag
    /// ends at `body`.
    #[inline(always)]
    fn open_element(
        self,
        st: &mut RunState,
        line: &ScanLine<'_>,
        name: &Text,
        body: Pos,
        native_div: bool,
        markdown_inside: bool,
    ) -> Step {
        let (j, i, t) = (line.j, st.i, line.t);
        let is_div = name == "div" && self.ext(Extension::NativeDivs);
        st.bare_open = is_div && body.0 == j && t.get(body.1..).is_some_and(blank);
        let indent = if st.stack.is_empty() {
            self.content_indent
        } else if native_div {
            0
        } else {
            line.lines
                .get(body.0)
                .and_then(|l| l.t().get(body.1..))
                .filter(|rest| blank(rest))
                .and_then(|_| line.lines.get(body.0 + 1))
                .filter(|l| !l.is_blank())
                .map_or(0, Ln::indent)
        };
        let frame = Frame {
            open: (j, i),
            name: name.clone(),
            indent,
            markdown_inside,
            until: line.scope,
            quoted: st.in_quote(),
        };
        st.stack.push(frame);
        #[cfg(test)]
        MOST_FRAMES.with(|m| m.set(m.get().max(st.stack.len())));
        if body.0 > j {
            // As on one line, the content of an element that
            // is not a native div starts after the spaces
            // that follow its tag (oracle: `<section`, `>
            // </script>`, `    </section>` makes a code
            // block).
            st.literal_until = Some((
                body,
                LiteralEnd::Tag {
                    raw: false,
                    eats_space: !is_div,
                },
            ));
            return Step::Break;
        }
        let tail = t.get(body.1..).unwrap_or("");
        if is_div && !blank(tail) && super::super::super::indent(tail) >= 4 {
            // The content of a native div starts with the
            // spaces after its tag, so four of them start a
            // code block (oracle: `<div>    x`, `    </div>`
            // holds the closer in the code).
            st.code_after = true;
            return Step::Break;
        }
        st.after_tag(t, body);
        // The content of another element starts after the
        // spaces that follow its tag (oracle: `<section>
        // </script>`, `    </section>` makes a code block).
        st.comment_run = !is_div;
        Step::Next
    }
}

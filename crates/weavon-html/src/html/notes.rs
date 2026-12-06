use super::*;

/// Formats `prefix` followed by decimal `n` into a stack buffer.
fn fmt_prefixed_usize<'a>(buf: &'a mut [u8; 32], prefix: &[u8], mut n: usize) -> &'a str {
    let mut digits = [0u8; 20];
    let mut at = digits.len();
    loop {
        at -= 1;
        digits[at] = b'0' + (n % 10) as u8;
        n /= 10;
        if n == 0 {
            break;
        }
    }
    let dlen = digits.len() - at;
    let plen = prefix.len();
    buf[..plen].copy_from_slice(prefix);
    buf[plen..plen + dlen].copy_from_slice(&digits[at..]);
    std::str::from_utf8(&buf[..plen + dlen]).unwrap_or_default()
}

impl Html<'_> {
    /// Writes a newline and the notes that are not yet in the output, as a
    /// notes section, when there are such notes. `kind` gives the class and
    /// the element. A non-empty `extra_id` is a second `id` attribute, as
    /// Pandoc writes after a heading.
    pub(super) fn end_notes(&mut self, kind: ReferenceLocation, extra_id: &str) -> Result<()> {
        if self.notes.len() > self.pending_from {
            self.out.newline();
            self.footnote_section(kind, extra_id)?;
        }
        Ok(())
    }

    /// Writes the notes that are not yet in the output, as a notes section.
    fn footnote_section(&mut self, kind: ReferenceLocation, extra_id: &str) -> Result<()> {
        let first = self.pending_from;
        let count = self.notes.len() - first;
        self.pending_from = self.notes.len();
        if matches!(self.version, Version::Epub2 | Version::Epub3) {
            let modern = self.version == Version::Epub3;
            self.flushed += count;
            let mut attrs = Vec::new();
            if modern {
                attrs.push(("id".into(), self.prefixed("footnotes")));
            }
            attrs.push(("class".into(), "footnotes footnotes-end-of-document".into()));
            if modern {
                attrs.push(("epub:type".into(), "footnotes".into()));
            }
            let name = if modern { "section" } else { "div" };
            return self.block_element(name, &attrs, |w| {
                w.out.text("<hr />");
                for index in first..first + count {
                    let number = w.note_number(index);
                    let mut attrs = Vec::new();
                    if modern {
                        attrs.push(("epub:type".into(), "footnote".into()));
                        attrs.push(("role".into(), "doc-footnote".into()));
                    }
                    attrs.push(("id".into(), w.prefixed(&format!("fn{number}"))));
                    w.out.cr();
                    let name = if modern { "aside" } else { "div" };
                    w.open(name, &attrs);
                    w.out.newline();
                    w.write_note(index);
                    w.out.newline();
                    w.close(name);
                }
                Ok(())
            });
        }
        let start = self.flushed + 1;
        self.flushed += count;
        self.note_groups += 1;
        let location = kind;
        let id = if self.note_groups > 1 {
            self.prefixed(&format!("footnotes-{}", self.note_groups))
        } else {
            self.prefixed("footnotes")
        };
        let (suffix, name, role) = match location {
            ReferenceLocation::EndOfDocument => ("document", "section", "doc-endnotes"),
            ReferenceLocation::EndOfSection => ("section", "aside", "doc-footnote"),
            ReferenceLocation::EndOfBlock => ("block", "aside", "doc-footnote"),
        };
        let class = if self.slides.is_some() && !self.html5() {
            "footnotes slide".to_owned()
        } else {
            format!("footnotes footnotes-end-of-{suffix}")
        };
        let (name, attrs) = if self.html5() {
            let mut attrs = vec![
                ("id".to_owned(), id),
                ("class".to_owned(), class),
                ("role".to_owned(), role.to_owned()),
            ];
            if !extra_id.is_empty() {
                attrs.push(("id".to_owned(), self.prefixed(extra_id)));
            }
            (name, attrs)
        } else {
            let mut attrs = vec![("class".to_owned(), class)];
            if !extra_id.is_empty() {
                attrs.push(("id".to_owned(), self.prefixed(extra_id)));
            }
            ("div", attrs)
        };
        let ol_attrs = if start > 1 {
            vec![("start".to_owned(), start.to_string())]
        } else {
            Vec::new()
        };
        self.block_element(name, &attrs, |w| {
            if location != ReferenceLocation::EndOfBlock {
                w.out.text("<hr />");
                w.out.cr();
            }
            w.list("ol", &ol_attrs, |w| {
                let mut id_buf = [0u8; 32];
                for index in first..first + count {
                    let number = w.note_number(index);
                    w.out.cr();
                    let id_str = fmt_prefixed_usize(&mut id_buf, b"fn", number);
                    if w.html5() && !w.epub() && w.options.identifier_prefix.is_empty() {
                        w.open_str("li", &[("id", id_str)]);
                    } else {
                        let id = w.prefixed(id_str);
                        w.open_str("li", &[("id", id.as_str())]);
                    }
                    w.write_note(index);
                    w.close("li");
                }
                Ok(())
            })
        })
    }

    fn note_number(&self, index: usize) -> usize {
        self.notes.get(index).map_or(0, |(number, _)| *number)
    }

    /// Writes the recording of a note. The note keeps its recording: a
    /// section inside a later note can write it again.
    fn write_note(&mut self, index: usize) {
        if let Some((_, note)) = self.notes.get(index) {
            self.out.append(note);
        }
    }

    /// Pandoc drops the pending notes at the end of a section that does not write them.
    fn drop_pending_notes(&mut self) {
        if self.notes.len() > self.pending_from {
            self.flushed += self.notes.len() - self.pending_from;
            self.pending_from = self.notes.len();
            self.note_groups += 1;
        }
    }

    /// Writes the pending notes at the end of a section without subsections, as Pandoc
    /// does for `--reference-location=section`.
    /// The section must have a block, and no subsection.
    pub(super) fn flush_leaf_section_notes<B: Borrow<Block>>(
        &mut self,
        children: &[B],
    ) -> Result<()> {
        self.flush_section_notes(children, |writer| {
            children
                .iter()
                .any(|b| writer.section_level(b.borrow()).is_some())
        })
    }

    /// As `flush_leaf_section_notes`, for a section outside the section path:
    /// there, only a div with the class `section` first, or a div that holds
    /// one, is a subsection.
    pub(super) fn flush_loose_section_notes(&mut self, children: &[Block]) -> Result<()> {
        self.flush_section_notes(children, |_| holds_a_section_div(children))
    }

    fn flush_section_notes<B: Borrow<Block>>(
        &mut self,
        children: &[B],
        has_subsection: impl FnOnce(&Self) -> bool,
    ) -> Result<()> {
        if self.reference_location() != ReferenceLocation::EndOfSection {
            return Ok(());
        }
        // A block that gives no HTML still counts.
        if !self.has_section_blocks(children) || has_subsection(self) {
            self.drop_pending_notes();
            return Ok(());
        }
        self.flush_notes(ReferenceLocation::EndOfSection, "")
    }

    /// Writes the pending notes when the reference location is `location`.
    /// Inside a note, only a section div writes the notes of the note.
    pub(super) fn flush_notes(
        &mut self,
        location: ReferenceLocation,
        extra_id: &str,
    ) -> Result<()> {
        if self.reference_location() != location {
            return Ok(());
        }
        self.end_notes(location, extra_id)
    }

    /// Records a note and adds it to the pending notes, and writes its
    /// reference. A note takes the number after the written and the pending
    /// notes. The notes inside a note are pending while its content renders:
    /// a section div there writes them. When the note ends, the pending
    /// notes are those before the note again, also when the section div
    /// wrote them.
    #[inline(never)]
    pub(super) fn note(&mut self, blocks: &[Block], depth: usize) -> Result<()> {
        let pending = self.notes.len();
        let pending_from = self.pending_from;
        let number = self.flushed + (pending - pending_from) + 1;
        // The text of a note is not part of an obfuscated e-mail link.
        let obfuscating = std::mem::replace(&mut self.obfuscating, false);
        let content = self.record_sized(48, 256, |w| match w.version {
            Version::Epub3 => w.blocks(blocks, depth),
            Version::Epub2 => w.epub2_note_content(blocks, number, depth),
            _ => w.note_content(blocks, number, depth),
        });
        self.obfuscating = obfuscating;
        let content = content?;
        for (_, dropped) in self.notes.drain(pending..) {
            self.out.recycle(dropped);
        }
        self.pending_from = pending_from;
        self.notes.push((number, content));
        self.note_ref(number);
        Ok(())
    }

    fn epub2_note_content(&mut self, blocks: &[Block], number: usize, depth: usize) -> Result<()> {
        self.out.text("<p>");
        self.backlink(number);
        self.out.text(". ");
        if let Some((Block::Para(inlines) | Block::Plain(inlines), rest)) = blocks.split_first() {
            self.inlines(inlines, depth)?;
            self.out.text("</p>");
            if !rest.is_empty() {
                self.out.cr();
                self.blocks(rest, depth)?;
            }
        } else {
            self.out.text("</p>");
            if !blocks.is_empty() {
                self.out.cr();
                self.blocks(blocks, depth)?;
            }
        }
        Ok(())
    }

    fn backlink(&mut self, number: usize) {
        if self.html5()
            && !self.epub()
            && !self.revealjs()
            && self.options.identifier_prefix.is_empty()
        {
            let mut href_buf = [0u8; 32];
            let href = fmt_prefixed_usize(&mut href_buf, b"#fnref", number);
            self.out.text_sized("<a", 2);
            self.out.space();
            self.out
                .text_parts_sized(&["href=\"", href, "\""], 7 + href.len(), 7 + href.len());
            self.out.space();
            self.out.text_sized("class=\"footnote-back\"", 21);
            self.out.space();
            self.out
                .text_sized("role=\"doc-backlink\">\u{21A9}\u{FE0E}</a>", 25);
            return;
        }
        let mut attrs = vec![
            (
                "href".to_owned(),
                self.fragment_href(&format!("fnref{number}")),
            ),
            ("class".to_owned(), "footnote-back".to_owned()),
        ];
        if self.html5() {
            attrs.push(("role".to_owned(), "doc-backlink".to_owned()));
        }
        let label = if self.version == Version::Epub2 {
            number.to_string()
        } else {
            "\u{21A9}\u{FE0E}".to_owned()
        };
        self.text_element("a", &attrs, &label);
    }

    fn note_content(&mut self, blocks: &[Block], number: usize, depth: usize) -> Result<()> {
        match blocks.split_last() {
            Some((Block::Para(inlines) | Block::Plain(inlines), init)) => {
                self.blocks(init, depth)?;
                if init.iter().any(|b| self.block_present(b)) {
                    self.out.newline();
                }
                let para = matches!(blocks.last(), Some(Block::Para(_))) && !self.plain_paragraphs;
                if para {
                    self.out.text_sized("<p>", 3);
                }
                self.inlines(inlines, depth)?;
                self.backlink(number);
                if para {
                    self.out.text_sized("</p>", 4);
                }
            }
            Some(_) => {
                self.blocks(blocks, depth)?;
                if blocks.iter().any(|b| self.block_present(b)) {
                    self.out.newline();
                }
                self.backlink(number);
            }
            None => {}
        }
        Ok(())
    }

    fn note_ref(&mut self, number: usize) {
        if self.html5()
            && !self.epub()
            && !self.revealjs()
            && !self.obfuscating
            && self.options.identifier_prefix.is_empty()
        {
            let mut href_buf = [0u8; 32];
            let mut id_buf = [0u8; 32];
            let mut num_buf = [0u8; 32];
            let href = fmt_prefixed_usize(&mut href_buf, b"#fn", number);
            let id = fmt_prefixed_usize(&mut id_buf, b"fnref", number);
            let num = fmt_prefixed_usize(&mut num_buf, b"", number);
            self.out.text_sized("<a", 2);
            self.out.space();
            self.out
                .text_parts_sized(&["href=\"", href, "\""], 7 + href.len(), 7 + href.len());
            self.out.space();
            self.out.text_sized("class=\"footnote-ref\"", 20);
            self.out.space();
            self.out
                .text_parts_sized(&["id=\"", id, "\""], 5 + id.len(), 5 + id.len());
            self.out.space();
            let tail_len = 24 + num.len() + 10;
            self.out.text_parts_sized(
                &["role=\"doc-noteref\"><sup>", num, "</sup></a>"],
                tail_len,
                tail_len,
            );
            return;
        }
        let mut attrs = vec![
            (
                "href".to_owned(),
                if self.revealjs() {
                    format!("#/{}", self.prefixed(&format!("fn{number}")))
                } else {
                    self.fragment_href(&format!("fn{number}"))
                },
            ),
            ("class".to_owned(), "footnote-ref".to_owned()),
            ("id".to_owned(), self.prefixed(&format!("fnref{number}"))),
        ];
        if self.version == Version::Epub3 {
            attrs.push(("epub:type".to_owned(), "noteref".to_owned()));
        }
        if self.html5() {
            attrs.push(("role".to_owned(), "doc-noteref".to_owned()));
        }
        let number = number.to_string();
        let number = if self.obfuscating {
            obfuscate(&number)
        } else {
            number
        };
        self.open("a", &attrs);
        if matches!(self.version, Version::Epub2 | Version::Epub3) {
            self.out.text(&number);
        } else {
            self.text_element("sup", &[], &number);
        }
        self.close("a");
    }
}

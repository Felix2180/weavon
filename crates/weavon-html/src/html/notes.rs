use super::*;

impl Html<'_> {
    /// Renders the notes that are not yet in the output, as a notes section.
    /// `kind` gives the class and the element. A non-empty `extra_id` is a
    /// second `id` attribute, as Pandoc writes after a heading.
    pub(super) fn footnote_section(
        &mut self,
        kind: ReferenceLocation,
        extra_id: &str,
    ) -> Result<Doc> {
        let Some(pending) = self
            .notes
            .get(self.pending_from..)
            .filter(|n| !n.is_empty())
        else {
            return Ok(empty());
        };
        let pending = pending.to_vec();
        self.pending_from = self.notes.len();
        if matches!(self.version, Version::Epub2 | Version::Epub3) {
            let modern = self.version == Version::Epub3;
            let mut body = lit_static("<hr />");
            self.flushed += pending.len();
            for (number, note) in pending {
                let mut attrs = Vec::new();
                if modern {
                    attrs.push(("epub:type".into(), "footnote".into()));
                    attrs.push(("role".into(), "doc-footnote".into()));
                }
                attrs.push(("id".into(), self.prefixed(&format!("fn{number}"))));
                body += cr();
                body += self.block_element(if modern { "aside" } else { "div" }, &attrs, note);
            }
            let mut attrs = Vec::new();
            if modern {
                attrs.push(("id".into(), self.prefixed("footnotes")));
            }
            attrs.push(("class".into(), "footnotes footnotes-end-of-document".into()));
            if modern {
                attrs.push(("epub:type".into(), "footnotes".into()));
            }
            return Ok(self.block_element(if modern { "section" } else { "div" }, &attrs, body));
        }
        let start = self.flushed + 1;
        self.flushed += pending.len();
        self.note_groups += 1;
        let mut items = empty();
        for (number, note) in pending {
            items += cr();
            let attrs = [("id".to_owned(), self.prefixed(&format!("fn{number}")))];
            items += self.inline_element("li", &attrs, note);
        }
        let location = kind;
        let mut body = empty();
        if location != ReferenceLocation::EndOfBlock {
            body += lit_static("<hr />");
            body += cr();
        }
        let ol_attrs = if start > 1 {
            vec![("start".to_owned(), start.to_string())]
        } else {
            Vec::new()
        };
        body += self.list("ol", &ol_attrs, items);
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
        if !self.html5() {
            let mut attrs = vec![("class".to_owned(), class)];
            if !extra_id.is_empty() {
                attrs.push(("id".to_owned(), self.prefixed(extra_id)));
            }
            return Ok(self.block_element("div", &attrs, body));
        }
        let mut attrs = vec![
            ("id".to_owned(), id),
            ("class".to_owned(), class),
            ("role".to_owned(), role.to_owned()),
        ];
        if !extra_id.is_empty() {
            attrs.push(("id".to_owned(), self.prefixed(extra_id)));
        }
        Ok(self.block_element(name, &attrs, body))
    }

    /// Pandoc drops the pending notes at the end of a section that does not write them.
    fn drop_pending_notes(&mut self) {
        if self.notes.len() > self.pending_from {
            self.flushed += self.notes.len() - self.pending_from;
            self.pending_from = self.notes.len();
            self.note_groups += 1;
        }
    }

    /// Adds the pending notes at the end of a section without subsections, as Pandoc
    /// does for `--reference-location=section`.
    /// The section must have a block, and no subsection.
    pub(super) fn flush_leaf_section_notes<B: Borrow<Block>>(
        &mut self,
        doc: &mut Doc,
        children: &[B],
    ) -> Result<()> {
        self.flush_section_notes(doc, children, |writer| {
            children
                .iter()
                .any(|b| writer.section_level(b.borrow()).is_some())
        })
    }

    /// As `flush_leaf_section_notes`, for a section outside the section path:
    /// there, only a div with the class `section` first, or a div that holds
    /// one, is a subsection.
    pub(super) fn flush_loose_section_notes(
        &mut self,
        doc: &mut Doc,
        children: &[Block],
    ) -> Result<()> {
        self.flush_section_notes(doc, children, |_| holds_a_section_div(children))
    }

    fn flush_section_notes<B: Borrow<Block>>(
        &mut self,
        doc: &mut Doc,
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
        self.flush_notes(doc, ReferenceLocation::EndOfSection, "")
    }

    /// Adds the pending notes after `doc` when the reference location is `location`.
    /// Inside a note, only a section div writes the notes of the note.
    pub(super) fn flush_notes(
        &mut self,
        doc: &mut Doc,
        location: ReferenceLocation,
        extra_id: &str,
    ) -> Result<()> {
        if self.reference_location() != location {
            return Ok(());
        }
        let notes = self.footnote_section(location, extra_id)?;
        if !notes.is_empty() {
            *doc += lit_static("\n");
            *doc += notes;
        }
        Ok(())
    }

    /// Renders a note and adds it to the pending notes. A note takes the
    /// number after the written and the pending notes. The notes inside a
    /// note are pending while its content renders: a section div there
    /// writes them. When the note ends, the pending notes are those before
    /// the note again, also when the section div wrote them.
    #[inline(never)]
    pub(super) fn note(&mut self, blocks: &[Block], depth: usize) -> Result<Doc> {
        let pending = self.notes.len();
        let pending_from = self.pending_from;
        let number = self.flushed + (pending - pending_from) + 1;
        let backlink = self.backlink(number);
        // The text of a note is not part of an obfuscated e-mail link.
        let obfuscating = std::mem::replace(&mut self.obfuscating, false);
        let content = match self.version {
            Version::Epub3 => self.blocks(blocks, depth),
            Version::Epub2 => self.epub2_note_content(blocks, backlink, depth),
            _ => self.note_content(blocks, backlink, depth),
        };
        self.obfuscating = obfuscating;
        let content = content?;
        self.notes.truncate(pending);
        self.pending_from = pending_from;
        self.notes.push((number, content));
        Ok(self.note_ref(number))
    }

    fn epub2_note_content(
        &mut self,
        blocks: &[Block],
        mut label: Doc,
        depth: usize,
    ) -> Result<Doc> {
        label += lit_static(". ");
        if let Some((Block::Para(inlines) | Block::Plain(inlines), rest)) = blocks.split_first() {
            label += self.inlines(inlines, depth)?;
            let mut result = self.inline_element("p", &[], label);
            if !rest.is_empty() {
                result += cr();
                result += self.blocks(rest, depth)?;
            }
            Ok(result)
        } else {
            let mut result = self.inline_element("p", &[], label);
            if !blocks.is_empty() {
                result += cr();
                result += self.blocks(blocks, depth)?;
            }
            Ok(result)
        }
    }

    fn backlink(&self, number: usize) -> Doc {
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
        self.inline_element("a", &attrs, lit(&label))
    }

    fn note_content(&mut self, blocks: &[Block], backlink: Doc, depth: usize) -> Result<Doc> {
        Ok(match blocks.split_last() {
            Some((Block::Para(inlines) | Block::Plain(inlines), init)) => {
                let mut doc = self.blocks(init, depth)?;
                if init.iter().any(|b| self.block_present(b)) {
                    doc += lit_static("\n");
                }
                let mut last = self.inlines(inlines, depth)?;
                last += backlink;
                if matches!(blocks.last(), Some(Block::Para(_))) && !self.plain_paragraphs {
                    last = self.inline_element("p", &[], last);
                }
                doc += last;
                doc
            }
            Some(_) => {
                let mut doc = self.blocks(blocks, depth)?;
                if blocks.iter().any(|b| self.block_present(b)) {
                    doc += lit_static("\n");
                }
                doc += backlink;
                doc
            }
            None => empty(),
        })
    }

    fn note_ref(&self, number: usize) -> Doc {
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
        let body = if matches!(self.version, Version::Epub2 | Version::Epub3) {
            lit(&number)
        } else {
            self.inline_element("sup", &[], lit(&number))
        };
        self.inline_element("a", &attrs, body)
    }
}

use super::*;

impl Html<'_> {
    /// Returns the level of the heading at the start of a block: a heading, or a
    /// div whose first block is such a block. Such a block closes the sections
    /// of its level and higher levels. The loop does not recurse, and each div
    /// is walked once in a conversion.
    fn leading_heading_level(&self, block: &Block) -> Option<i64> {
        let mut known = self.leading_levels.borrow_mut();
        let mut walked: Vec<*const Block> = Vec::new();
        let mut current = block;
        let level = loop {
            match current {
                Block::Header(level, ..) => break Some(*level),
                Block::Div(_, content) => {
                    let key: *const Block = current;
                    if let Some(&level) = known.get(&key) {
                        break level;
                    }
                    walked.push(key);
                    #[cfg(test)]
                    crate::table::steps::add(1);
                    match content.first() {
                        Some(first) => current = first,
                        None => break None,
                    }
                }
                _ => break None,
            }
        };
        for key in walked {
            known.insert(key, level);
        }
        level
    }

    /// Returns the level of a block that starts a section: a heading, or a div
    /// whose first block is a heading and that has no other heading of that level
    /// or a lower level.
    pub(super) fn section_level(&self, block: &Block) -> Option<i64> {
        match block {
            Block::Header(level, ..) => Some(*level),
            Block::Div(_, content) => match content.split_first() {
                Some((Block::Header(level, ..), rest))
                    if !self.holds_a_second_section(*level, rest) =>
                {
                    Some(*level)
                }
                _ => None,
            },
            _ => None,
        }
    }

    /// Returns `true` when a block after the first heading of a div starts a
    /// section of the same level or a lower level.
    fn holds_a_second_section(&self, level: i64, rest: &[Block]) -> bool {
        rest.iter()
            .any(|b| self.leading_heading_level(b).is_some_and(|l| l <= level))
    }

    /// Returns, for each block that starts a section, the number of blocks of
    /// its section: up to the next block with a heading at its start of the
    /// same level or a lower level, or to the end of the list. A span does
    /// not change when the list is a part of a larger list, so the children
    /// of a section reuse the spans of their parent. One pass with a stack
    /// keeps the time linear.
    pub(super) fn section_spans<B: Borrow<Block>>(&self, blocks: &[B]) -> Vec<usize> {
        let mut ends = vec![blocks.len(); blocks.len()];
        // The open sections, from the outermost to the innermost.
        let mut open: Vec<(usize, i64)> = Vec::new();
        for (index, block) in blocks.iter().enumerate() {
            #[cfg(test)]
            crate::table::steps::add(1);
            let Some(level) = self.leading_heading_level(block.borrow()) else {
                continue;
            };
            while let Some(&(start, open_level)) = open.last() {
                if open_level < level {
                    break;
                }
                if let Some(end) = ends.get_mut(start) {
                    *end = index;
                }
                open.pop();
            }
            open.push((index, level));
        }
        ends.iter()
            .enumerate()
            .map(|(index, end)| end.saturating_sub(index))
            .collect()
    }

    /// Returns the number of units of `section_units` in a list of blocks:
    /// each heading with the blocks of its section counts as one.
    pub(super) fn section_unit_count(&self, blocks: &[Block]) -> usize {
        let spans = self.section_spans(blocks);
        let mut count = 0;
        let mut index = 0;
        while let Some(block) = blocks.get(index) {
            count += 1;
            index += match block {
                Block::Header(..) => spans.get(index).copied().unwrap_or(1).max(1),
                _ => 1,
            };
        }
        count
    }

    /// Renders blocks and groups each heading with the blocks after it into a section.
    /// Each nested section and each nested div of this path counts as one depth level.
    pub(crate) fn section_blocks(&mut self, blocks: &[Block], depth: usize) -> Result<Doc> {
        self.section_units(blocks, None, depth, "\n", &[])
    }

    /// As `section_blocks`, with `separator` between the units: a block, or a
    /// section. `extra` are attributes after the own attributes of each unit
    /// (the attributes of a wrapper div). `spans` are the section spans of
    /// `blocks` when the caller has them.
    pub(super) fn section_units<B: Borrow<Block>>(
        &mut self,
        blocks: &[B],
        spans: Option<&[usize]>,
        depth: usize,
        separator: &str,
        extra: &[(String, String)],
    ) -> Result<Doc> {
        let depth = self.enter(depth)?;
        let computed;
        let spans = match spans {
            Some(spans) => spans,
            None => {
                computed = self.section_spans(blocks);
                &computed
            }
        };
        let mut doc = empty();
        let mut first = true;
        let mut index = 0;
        while let Some(block) = blocks.get(index).map(Borrow::borrow) {
            let mut next = index + 1;
            let (unit, section) = match block {
                Block::Header(level, attr, inlines) => {
                    let span = spans.get(index).copied().unwrap_or_default();
                    next = (index + span).clamp(index + 1, blocks.len());
                    let section = LooseSection {
                        level: *level,
                        heading: attr,
                        inlines,
                        rest: blocks.get(index + 1..next).unwrap_or_default(),
                        rest_spans: spans.get(index + 1..next),
                    };
                    (self.header_section(&section, depth, extra)?, true)
                }
                Block::Div(attr, content) => {
                    let Some(unit) = self.div_unit(attr, content, depth, extra)? else {
                        index = next;
                        continue;
                    };
                    unit
                }
                other if self.block_present(other) => {
                    (self.block_with(other, depth, extra.to_vec())?, false)
                }
                other => {
                    self.report_skipped_block(other);
                    index = next;
                    continue;
                }
            };
            if !first {
                doc += lit(separator);
            }
            first = false;
            doc += unit;
            // Pandoc writes the pending block notes after each block at level 0
            // and after a section at level 1.
            if self.block_level == 0 || (self.block_level == 1 && section) {
                self.flush_notes(&mut doc, ReferenceLocation::EndOfBlock, "")?;
            }
            index = next;
        }
        Ok(doc)
    }

    fn div_unit(
        &mut self,
        attr: &Attr,
        content: &[Block],
        depth: usize,
        extra: &[(String, String)],
    ) -> Result<Option<(Doc, bool)>> {
        let unit = match div_part(self, attr, content) {
            DivPart::Block if self.hide_slide_notes(attr) => return Ok(None),
            DivPart::Block => (
                self.div(attr, content, depth, true, extra.to_vec())?,
                attr.has_class("section"),
            ),
            DivPart::Heading(heading) => {
                let section = LooseSection {
                    level: heading.level,
                    heading: &heading.attr,
                    inlines: heading.inlines,
                    rest: heading.rest,
                    rest_spans: None,
                };
                (self.header_section(&section, depth, extra)?, true)
            }
            DivPart::Section(own, heading) => {
                (self.div_section(&own, &heading, depth, extra)?, true)
            }
        };
        Ok(Some(unit))
    }

    /// Renders a heading and the blocks of its section. Without a section
    /// element, `extra` goes to the heading and to each unit of the section.
    fn header_section<B: Borrow<Block>>(
        &mut self,
        section: &LooseSection<'_, B>,
        depth: usize,
        extra: &[(String, String)],
    ) -> Result<Doc> {
        let &LooseSection {
            level,
            heading: attr,
            inlines,
            rest: children_blocks,
            rest_spans,
        } = section;
        let number = self.next_section_number(level, attr);
        self.open_toc_entry(level, &attr.id, &attr.classes, number.as_ref(), inlines)?;
        // Pandoc moves the keys `role` and `epub:type` from a heading to its
        // section, and then writes the section element also without
        // `--section-divs`.
        let header_pairs: Vec<(Text, Text)> = attr
            .attributes
            .iter()
            .filter(|(key, value)| !is_section_key(key, value))
            .cloned()
            .collect();
        let header_attr = Attr::new("", attr.classes.clone(), header_pairs);
        if let Some(slides) = self.slides.filter(|slides| level <= slides.level) {
            let section_attr = Attr::new(
                attr.id.clone(),
                self.section_classes(level, &attr.classes, &[]),
                Vec::new(),
            );
            let mut attrs = self.numbered_attrs(
                &section_attr,
                number.as_ref().and_then(|n| n.added.as_deref()),
            );
            attrs.extend(self.key_values(&attr.attributes));
            attrs.extend(extra.iter().cloned());
            let slide = LooseSection {
                heading: &header_attr,
                ..*section
            };
            return self.slide_section(slides, &slide, &attrs, number.as_ref(), depth);
        }
        let moves = attr
            .attributes
            .iter()
            .any(|(key, value)| is_section_key(key, value));
        if self.section_divs() || moves {
            let section_attr = Attr::new(
                attr.id.clone(),
                self.section_classes(level, &attr.classes, &[]),
                attr.attributes.clone(),
            );
            let mut body = self.header(
                level,
                &header_attr,
                Attrs::new(),
                number.as_ref(),
                inlines,
                depth,
            )?;
            if self.block_level == 0 {
                self.flush_notes(&mut body, ReferenceLocation::EndOfBlock, "")?;
            }
            let children = self.section_children(children_blocks, rest_spans, depth, &[])?;
            self.toc_open.pop();
            self.then_section_children(&mut body, children, children_blocks);
            self.flush_leaf_section_notes(&mut body, children_blocks)?;
            let name = if self.html5() { "section" } else { "div" };
            let added = number.as_ref().and_then(|n| n.added.as_deref());
            let mut attrs = self.numbered_attrs(&section_attr, added);
            attrs.extend(extra.iter().cloned());
            return Ok(self.block_element(name, &attrs, body));
        }
        let mut trailing = self.attrs(&Attr::new(attr.id.clone(), Vec::new(), Vec::new()));
        trailing.extend(extra.iter().cloned());
        let mut header = self.header(
            level,
            &header_attr,
            trailing,
            number.as_ref(),
            inlines,
            depth,
        )?;
        if self.block_level == 0 {
            self.flush_notes(&mut header, ReferenceLocation::EndOfBlock, &attr.id)?;
        }
        let children = self.section_children(children_blocks, rest_spans, depth, extra)?;
        self.toc_open.pop();
        self.then_section_children(&mut header, children, children_blocks);
        self.flush_leaf_section_notes(&mut header, children_blocks)?;
        Ok(header)
    }

    pub(super) fn has_section_blocks<B: Borrow<Block>>(&self, blocks: &[B]) -> bool {
        if self.slides.is_some() {
            blocks.iter().any(|block| !slides::is_pause(block.borrow()))
        } else {
            !blocks.is_empty()
        }
    }

    /// Adds the children on a new line. A block that gives no HTML still
    /// ends the heading line. Slide pauses do not count as blocks.
    pub(super) fn then_section_children<B: Borrow<Block>>(
        &self,
        doc: &mut Doc,
        children: Doc,
        blocks: &[B],
    ) {
        if children.is_empty() && self.has_section_blocks(blocks) {
            *doc += lit_static("\n");
        } else {
            then_lines(doc, children);
        }
    }

    /// Records a section heading for the table of contents. The caller pops
    /// `toc_open` after the children of the section. `classes` are the
    /// classes of the heading: a class of a div does not remove its heading.
    /// The entry keeps a copy of the inlines without links and notes, made
    /// within the depth limit.
    #[inline(never)]
    fn open_toc_entry(
        &mut self,
        level: i64,
        id: &str,
        classes: &[Text],
        number: Option<&SectionNumber>,
        inlines: &[Inline],
    ) -> Result<()> {
        if self.epub()
            || (self.slides.is_some() && slides::untitled(inlines))
            || self.toc_hidden
            || !(self.options.table_of_contents && self.options.template.is_some())
        {
            self.toc_open.push(usize::MAX);
            return Ok(());
        }
        let inlines = without_links_and_notes(inlines, self.max_depth)?;
        self.toc_open.push(self.toc_entries.len());
        self.toc_entries.push(TocEntry {
            level,
            id: id.to_owned(),
            number: number.map(|n| n.shown.clone()),
            unlisted: classes.iter().any(|c| c == "unlisted"),
            inlines,
            parent: self
                .toc_open
                .iter()
                .rev()
                .nth(1)
                .copied()
                .filter(|p| self.slides.is_none() || *p != usize::MAX),
        });
        Ok(())
    }

    #[inline(never)]
    fn section_classes(&self, level: i64, header: &[Text], div: &[Text]) -> Vec<Text> {
        let mut classes = Vec::new();
        let slide = self.slides.filter(|slides| level <= slides.level);
        if let Some(slides) = slide {
            if level < slides.level {
                classes.push(Text::from("title-slide"));
            }
            classes.push(Text::from("slide"));
        }
        if self.section_divs() || slide.is_some() {
            if !self.html5() {
                classes.push(Text::from("section"));
            }
            classes.push(format!("level{level}"));
        }
        classes.extend(header.iter().cloned());
        classes.extend(div.iter().cloned());
        classes
    }

    /// Returns the attributes with the added section number before the
    /// pairs: `data-number` in HTML5, `number` in HTML4.
    #[inline(never)]
    fn numbered_attrs(&self, attr: &Attr, added: Option<&str>) -> Attrs {
        let mut attrs = self.attrs(&Attr::new(
            attr.id.clone(),
            attr.classes.clone(),
            Vec::new(),
        ));
        if let Some(number) = added {
            attrs.push((self.number_key().to_owned(), number.to_owned()));
        }
        attrs.extend(self.key_values(&attr.attributes));
        attrs
    }

    fn number_key(&self) -> &'static str {
        if self.html5() {
            "data-number"
        } else {
            "number"
        }
    }

    /// Counts a section heading and returns its number, when sections are numbered.
    fn next_section_number(&mut self, level: i64, attr: &Attr) -> Option<SectionNumber> {
        let generated = self.count_section(level, attr)?;
        Some(match own_number(attr) {
            Some(own) => SectionNumber {
                shown: own.clone(),
                added: None,
            },
            None => SectionNumber {
                shown: generated.clone(),
                added: Some(generated),
            },
        })
    }

    /// Returns the number of a heading that is not on the section path:
    /// its own `number` pair, when sections are numbered.
    pub(super) fn loose_number(&self, attr: &Attr) -> Option<SectionNumber> {
        let own = own_number(attr).filter(|n| {
            self.options.number_sections && !n.is_empty() && !attr.has_class("unnumbered")
        })?;
        Some(SectionNumber {
            shown: own.clone(),
            added: None,
        })
    }

    /// Advances the section counters and returns the generated number.
    /// Pandoc counts the levels from the smallest heading level of the
    /// document, and its counters wrap around as 64-bit integers.
    fn count_section(&mut self, level: i64, attr: &Attr) -> Option<String> {
        if !self.options.number_sections || attr.has_class("unnumbered") {
            return None;
        }
        // With an offset that is not zero, Pandoc counts from level 1 and a
        // heading of level 0 or lower gets an empty number. Without one, it
        // counts from the smallest level of the document.
        let absolute = !self.epub() && self.options.number_offset.iter().any(|offset| *offset != 0);
        let base = if absolute { 1 } else { self.min_level };
        if absolute && level < 1 {
            return Some(String::new());
        }
        let depth = i128::from(level) - i128::from(base) + 1;
        let depth = usize::try_from(depth)
            .ok()
            .filter(|d| (1..=self.max_depth).contains(d))?;
        if self.section_numbers.len() < depth {
            self.section_numbers.resize(depth, 0);
        }
        self.section_numbers.truncate(depth);
        if let Some(last) = self.section_numbers.last_mut() {
            *last = last.wrapping_add(1);
        }
        let parts: Vec<String> = self.section_numbers.iter().map(i64::to_string).collect();
        Some(parts.join("."))
    }

    fn number_and_inlines(
        &mut self,
        number: &str,
        inlines: &[Inline],
        depth: usize,
    ) -> Result<Doc> {
        if number.is_empty() {
            return self.inlines(inlines, depth);
        }
        let attrs = [("class".to_owned(), "header-section-number".to_owned())];
        // Pandoc escapes the number as an attribute value (also `"` and `'`),
        // without the presentation selector of U+21A9.
        let text = escape_attribute(number, false);
        let text = if self.wraps() {
            words(&text)
        } else {
            lit(&text)
        };
        let mut body = self.inline_element("span", &attrs, text);
        body += if self.wraps() {
            space()
        } else {
            lit_static(" ")
        };
        body += self.inlines(inlines, depth)?;
        Ok(body)
    }

    /// Renders a div that is the section element of its first heading.
    fn div_section(
        &mut self,
        section: &SectionAttr,
        heading: &LeadingHeading<'_>,
        depth: usize,
        extra: &[(String, String)],
    ) -> Result<Doc> {
        let &LeadingHeading {
            level,
            attr: ref header,
            inlines,
            rest,
        } = heading;
        let number = self.next_section_number(level, header);
        let id = if section.id.is_empty() {
            &header.id
        } else {
            &section.id
        };
        self.open_toc_entry(level, id, &header.classes, number.as_ref(), inlines)?;
        if let Some(slides) = self.slides.filter(|slides| level <= slides.level) {
            let slide = LooseSection {
                level,
                heading: header,
                inlines,
                rest,
                rest_spans: None,
            };
            let attrs = self.div_section_attrs(section, level, number.as_ref(), extra);
            return self.slide_section(slides, &slide, &attrs, number.as_ref(), depth);
        }
        let mut body = self.header(level, header, Attrs::new(), number.as_ref(), inlines, depth)?;
        if self.block_level == 0 {
            self.flush_notes(&mut body, ReferenceLocation::EndOfBlock, "")?;
        }
        let children = self.section_children(rest, None, depth, &[])?;
        self.toc_open.pop();
        self.then_section_children(&mut body, children, rest);
        self.flush_leaf_section_notes(&mut body, rest)?;
        let name = if self.html5() { "section" } else { "div" };
        let attrs = self.div_section_attrs(section, level, number.as_ref(), extra);
        Ok(self.block_element(name, &attrs, body))
    }

    fn div_section_attrs(
        &self,
        section: &SectionAttr,
        level: i64,
        number: Option<&SectionNumber>,
        extra: &[(String, String)],
    ) -> Attrs {
        let classes = self.section_classes(level, &section.classes, &[]);
        let own = Attr::new(section.id.clone(), classes, section.div_pairs.clone());
        let mut attrs = self.numbered_attrs(&own, None);
        if let Some(added) = number.and_then(|n| n.added.as_ref()) {
            attrs.push((self.number_key().to_owned(), added.clone()));
        }
        attrs.extend(self.key_values(&section.heading_pairs));
        attrs.extend(extra.iter().cloned());
        attrs
    }

    /// Returns the element and the attributes of a heading. HTML5 writes an
    /// added section number before the pairs.
    #[inline(never)]
    fn header_attrs(&self, level: i64, attr: &Attr, added: Option<&str>) -> (String, Attrs) {
        let mut attrs = Attrs::new();
        let mut classes = unique_classes(&attr.classes);
        let name = match level {
            1..=6 => format!("h{level}"),
            7.. => {
                classes.insert(0, "heading".into());
                "p".to_owned()
            }
            _ => "p".to_owned(),
        };
        if !attr.id.is_empty() {
            attrs.push(("id".into(), self.prefixed(&attr.id)));
        }
        if !classes.is_empty() {
            attrs.push(("class".into(), classes.join(" ")));
        }
        if self.html5() {
            if let Some(number) = added {
                attrs.push(("data-number".into(), number.to_owned()));
            }
            attrs.extend(self.key_values(&attr.attributes));
        } else {
            let known: Vec<(Text, Text)> = attr
                .attributes
                .iter()
                .filter(|(key, _)| {
                    HTML4_HEADING_ATTRIBUTES
                        .binary_search(&key.as_str())
                        .is_ok()
                })
                .cloned()
                .collect();
            attrs.extend(self.key_values(&known));
        }
        (name, attrs)
    }

    /// Renders a heading. `trailing` are attributes after its own attributes.
    pub(super) fn header(
        &mut self,
        level: i64,
        attr: &Attr,
        trailing: Attrs,
        number: Option<&SectionNumber>,
        inlines: &[Inline],
        depth: usize,
    ) -> Result<Doc> {
        let added = number.and_then(|n| n.added.as_deref());
        let (name, mut attrs) = self.header_attrs(level, attr, added);
        attrs.extend(trailing);
        let body = match number {
            Some(number) => self.number_and_inlines(&number.shown, inlines, depth)?,
            None => self.inlines(inlines, depth)?,
        };
        Ok(self.inline_element(&name, &attrs, body))
    }

    /// Renders a div whose first class is `section` and whose first block is
    /// a heading, outside the section path. The div is the section of the
    /// heading: the first `section` class goes away, and the other names keep
    /// no special rule. Pandoc writes no element when the div adds nothing to
    /// the heading but an identifier; the identifier then follows the
    /// attributes of the heading.
    pub(super) fn loose_section(
        &mut self,
        div: &Attr,
        section: &LooseSection<'_>,
        depth: usize,
        extra: Attrs,
    ) -> Result<Doc> {
        let &LooseSection {
            level,
            heading,
            inlines,
            rest,
            rest_spans: _,
        } = section;
        let div_classes = div.classes.get(1..).unwrap_or_default();
        let classes = unique_classes(&self.section_classes(level, &[], div_classes));
        let number = self.loose_number(heading);
        let collapses = !self.section_divs()
            && (heading.id.is_empty() || div.id.is_empty() || heading.id == div.id)
            && heading.classes == div_classes
            && heading.attributes == div.attributes;
        // Without an element, `extra` goes to each block of the section.
        let mut trailing = Attrs::new();
        let mut inner_extra = Attrs::new();
        if collapses {
            let classes = list_difference(&classes, &heading.classes);
            let pairs = list_difference(&div.attributes, &heading.attributes);
            trailing = self.attrs(&Attr::new(div.id.clone(), classes, pairs));
            trailing.extend(extra.iter().cloned());
            inner_extra.clone_from(&extra);
        }
        let mut body = self.header(level, heading, trailing, number.as_ref(), inlines, depth)?;
        let mut inner = if self.slides.is_some() && rest.iter().any(slides::is_pause) {
            self.block_content(rest, depth, "\n", &inner_extra)?
        } else {
            self.lines(rest, depth, "\n", &inner_extra)?
        };
        self.flush_loose_section_notes(&mut inner, rest)?;
        if collapses {
            if self.has_section_blocks(rest) {
                body += lit_static("\n");
                body += inner;
            }
            return Ok(body);
        }
        self.then_section_children(&mut body, inner, rest);
        let name = if self.html5() { "section" } else { "div" };
        let mut attrs = self.attrs(&Attr::new(div.id.clone(), classes, div.attributes.clone()));
        attrs.extend(extra);
        Ok(self.block_element(name, &attrs, body))
    }
}

/// Returns `true` when a block is a div with the class `section` first, or a
/// div that holds one at any depth. The walk uses a stack, so it does not recurse.
pub(super) fn holds_a_section_div(blocks: &[Block]) -> bool {
    let mut stack: Vec<&Block> = blocks.iter().collect();
    while let Some(block) = stack.pop() {
        if let Block::Div(attr, content) = block {
            if attr.classes.first().is_some_and(|c| c == "section") {
                return true;
            }
            stack.extend(content.iter());
        }
    }
    false
}

/// Returns the items of `items` without the first occurrence of each item of
/// `remove` (Haskell `\\`). A count map keeps the time linear.
fn list_difference<T: Clone + Eq + std::hash::Hash>(items: &[T], remove: &[T]) -> Vec<T> {
    let mut counts: HashMap<&T, usize> = HashMap::new();
    for item in remove {
        *counts.entry(item).or_default() += 1;
    }
    items
        .iter()
        .filter(|item| match counts.get_mut(item) {
            Some(count) if *count > 0 => {
                *count -= 1;
                false
            }
            _ => true,
        })
        .cloned()
        .collect()
}

/// Returns `true` for a heading attribute that Pandoc moves to the section.
/// `tools/attributes.py` found these keys with the oracle.
/// A `role` with a value that a heading permits stays on the heading.
fn is_section_key(key: &str, value: &str) -> bool {
    SECTION_ATTRIBUTES.contains(&key) && !(key == "role" && HEADING_ROLES.contains(&value))
}

/// The roles that stay on a heading, from the oracle probe of `tools/sections.py`.
const HEADING_ROLES: &[&str] = &[
    "button",
    "heading",
    "menuitem",
    "none",
    "presentation",
    "tab",
    "treeitem",
];

/// The number of a section heading. Pandoc keeps an own `number` pair of
/// the heading: it shows that value and adds no generated number.
pub(super) struct SectionNumber {
    pub(super) shown: String,
    /// The generated number, written as an attribute before the pairs.
    pub(super) added: Option<String>,
}

/// Returns the value of the first `number` pair.
fn own_number(attr: &Attr) -> Option<&Text> {
    attr.attributes
        .iter()
        .find_map(|(key, value)| (key == "number").then_some(value))
}

/// The first heading of a div on the section path, with the attributes that
/// the writer gives to the heading element.
pub(super) struct LeadingHeading<'a> {
    level: i64,
    attr: Attr,
    inlines: &'a [Inline],
    /// The blocks of the div after the heading.
    rest: &'a [Block],
}

/// A div with the class `section` first and a heading first, outside the section path.
pub(super) struct LooseSection<'a, B = Block> {
    pub(super) level: i64,
    pub(super) heading: &'a Attr,
    pub(super) inlines: &'a [Inline],
    /// The blocks of the div after the heading.
    pub(super) rest: &'a [B],
    /// The section spans of `rest`, when the caller has them.
    pub(super) rest_spans: Option<&'a [usize]>,
}

/// The attributes of the section element of a div. Pandoc writes the
/// section number between the two lists of pairs.
pub(super) struct SectionAttr {
    id: Text,
    classes: Vec<Text>,
    /// The pairs of the div whose key is not on the heading; a repeated key
    /// keeps its last pair, at the place of that pair.
    div_pairs: Vec<(Text, Text)>,
    /// The pairs of the heading, also `role` and `epub:type`.
    heading_pairs: Vec<(Text, Text)>,
}

/// The part that a div plays on the section path.
pub(super) enum DivPart<'a> {
    /// A `div` (or a `section` element for the class `section` in HTML5)
    /// whose blocks group their own sections.
    Block,
    /// The div adds nothing to its first heading but an identifier, so the
    /// heading starts its own section with these attributes.
    Heading(LeadingHeading<'a>),
    /// The div is the section element of its first heading.
    Section(SectionAttr, LeadingHeading<'a>),
}

/// Decides the part of a div on the section path. `tools/sections.py`
/// records the oracle matrix of this decision in `sections.jsonl`, and the
/// test `the_section_matrix_replays_with_no_difference` replays it.
/// With numbered sections, the generated number replaces the `number` pairs of the div.
pub(super) fn div_part<'a>(writer: &Html<'_>, div: &Attr, content: &'a [Block]) -> DivPart<'a> {
    let numbered = writer.options.number_sections;
    if never_a_section(div) {
        return DivPart::Block;
    }
    let Some((Block::Header(level, header, inlines), rest)) = content.split_first() else {
        return DivPart::Block;
    };
    if writer.holds_a_second_section(*level, rest) {
        return DivPart::Block;
    }
    let level = *level;
    let classes: Vec<&Text> = div.classes.iter().filter(|c| *c != "section").collect();
    // The section takes the classes of the heading and then of the div, each name once.
    let merged_classes: Vec<Text> = unique_classes(
        &header
            .classes
            .iter()
            .chain(classes.iter().copied())
            .cloned()
            .collect::<Vec<_>>(),
    );
    let header_keys: HashSet<&str> = header.attributes.iter().map(|(k, _)| k.as_str()).collect();
    // Each key keeps its last pair, at the place of that pair.
    let mut seen = HashSet::new();
    let mut div_pairs: Vec<(Text, Text)> = div
        .attributes
        .iter()
        .rev()
        .filter(|(key, _)| !(numbered && key == "number" && !header.has_class("unnumbered")))
        .filter(|(key, _)| !header_keys.contains(key.as_str()) && seen.insert(key.as_str()))
        .cloned()
        .collect();
    div_pairs.reverse();
    let same_id = div.id.is_empty() || header.id.is_empty() || div.id == header.id;
    if same_id
        && div_pairs.is_empty()
        && !header.has_class("section")
        && merged_classes == header.classes
    {
        let mut attr = header.clone();
        if attr.id.is_empty() {
            attr.id.clone_from(&div.id);
        }
        return DivPart::Heading(LeadingHeading {
            level,
            attr,
            inlines,
            rest,
        });
    }
    // A heading with the identifier of the div gives it to the section only.
    let (section_id, header_id) = if div.id.is_empty() || div.id == header.id {
        (header.id.clone(), Text::new())
    } else {
        (div.id.clone(), header.id.clone())
    };
    // The class `section` of the heading does not go to the section.
    let section_classes = header
        .classes
        .iter()
        .filter(|c| *c != "section")
        .chain(classes.iter().copied())
        .cloned()
        .collect();
    // The keys `role` and `epub:type` go to the section only.
    let heading_pairs = header
        .attributes
        .iter()
        .filter(|(key, value)| !is_section_key(key, value))
        .cloned()
        .collect();
    DivPart::Section(
        SectionAttr {
            id: section_id,
            classes: section_classes,
            div_pairs,
            heading_pairs: header.attributes.clone(),
        },
        LeadingHeading {
            level,
            attr: Attr::new(header_id, header.classes.clone(), heading_pairs),
            inlines,
            rest,
        },
    )
}

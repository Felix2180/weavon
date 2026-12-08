use super::*;

/// The kind of a list, for the separator between two adjacent lists.
#[derive(PartialEq, Eq, Clone, Copy)]
pub(super) enum ListKind {
    Bullet,
    Ordered,
    Definition,
}

pub(super) fn list_kind(block: &Block) -> Option<ListKind> {
    match block {
        Block::BulletList(_) => Some(ListKind::Bullet),
        Block::OrderedList(..) => Some(ListKind::Ordered),
        Block::DefinitionList(_) => Some(ListKind::Definition),
        _ => None,
    }
}

/// Returns `true` when a list item starts with a `Plain` block or is empty.
fn starts_plain(item: &[Block]) -> bool {
    matches!(item.first(), None | Some(Block::Plain(_)))
}

fn to_roman(mut number: i64) -> Text {
    const TABLE: &[(i64, &str)] = &[
        (1000, "m"),
        (900, "cm"),
        (500, "d"),
        (400, "cd"),
        (100, "c"),
        (90, "xc"),
        (50, "l"),
        (40, "xl"),
        (10, "x"),
        (9, "ix"),
        (5, "v"),
        (4, "iv"),
        (1, "i"),
    ];
    let mut out = Text::default();
    match number {
        0 => return Text::default(),
        1..4000 => {}
        _ => return Text::from("?"),
    }
    for &(value, digits) in TABLE {
        while number >= value {
            out.push_str(digits);
            number -= value;
        }
    }
    out
}

/// A list that starts below 1 counts its letters from `a`.
fn alpha_number(start: i64, number: i64) -> i64 {
    if start < 1 {
        number.saturating_sub(start).saturating_add(1)
    } else {
        number
    }
}

fn to_alpha(number: i64) -> Text {
    if number < 1 {
        return Text::from("a");
    }
    // Pandoc counts from `z` back to `a`: 27 is `a` again.
    let index = (number - 1) % 26;
    let mut buf = [0u8; 4];
    Text::new(char::from(b'a' + u8::try_from(index).unwrap_or(0)).encode_utf8(&mut buf))
}

impl W<'_> {
    fn task_marker<'b>(&self, item: &'b [Block]) -> Option<(&'static str, &'b [Inline], bool)> {
        if !self.has(Extension::TaskLists) || self.plain() {
            return None;
        }
        let (inlines, para) = match item.first()? {
            Block::Plain(inlines) => (inlines, false),
            Block::Para(inlines) => (inlines, true),
            _ => return None,
        };
        let box_text = match inlines.first()? {
            Inline::Str(s) if s == "\u{2610}" || s == "\u{274F}" => "[ ]",
            Inline::Str(s) if s == "\u{2612}" || s == "\u{2713}" => "[x]",
            _ => return None,
        };
        if !matches!(inlines.get(1), Some(Inline::Space) | None) {
            return None;
        }
        Some((box_text, inlines.get(2..).unwrap_or(&[]), para))
    }

    fn list_item(&mut self, marker: &str, width: usize, item: &[Block]) -> Result<Doc> {
        self.list_level += 1;
        let result = self.list_item_contents(item);
        self.list_level -= 1;
        Ok(hang(width, literal(marker), result?))
    }

    fn list_item_contents(&mut self, item: &[Block]) -> Result<Doc> {
        let Some((task, tail, para)) = self.task_marker(item) else {
            return self.block_list(item);
        };
        let first = self.inline_list(tail, false)?;
        let end = if para { blankline() } else { cr() };
        let rest = self.block_list(item.get(1..).unwrap_or(&[]))?;
        Ok(literal(task) + space() + first + end + rest)
    }

    fn join_items(&self, items: Vec<Doc>, tight: bool) -> Doc {
        if tight {
            vcat(items) + blankline()
        } else {
            let mut out = empty();
            for item in items {
                out += item + blankline();
            }
            out
        }
    }

    pub(super) fn bullet_list(&mut self, items: &[Vec<Block>]) -> Result<Doc> {
        let tight = items.iter().all(|item| starts_plain(item));
        let mut docs = Vec::new();
        let width = if self.variant != Variant::Markua && self.has(Extension::FourSpaceRule) {
            crate::run_length(self.opts.tab_stop).max(2)
        } else {
            2
        };
        let bullet = if self.variant == Variant::Markua {
            '*'
        } else {
            '-'
        };
        let marker = format!("{bullet}{}", " ".repeat(width - 1));
        for item in items {
            docs.push(self.list_item(&marker, width, item)?);
        }
        Ok(self.join_items(docs, tight))
    }

    pub(super) fn ordered_list(
        &mut self,
        attrs: &ListAttributes,
        items: &[Vec<Block>],
    ) -> Result<Doc> {
        let tight = items.iter().all(|item| starts_plain(item));
        let markua = self.variant == Variant::Markua;
        let fancy = markua || self.has(Extension::FancyLists);
        let start =
            if markua || self.has(Extension::Startnum) || self.variant == Variant::Commonmark {
                attrs.start
            } else {
                1
            };
        let mut docs = Vec::new();
        for (index, item) in items.iter().enumerate() {
            let number = start.saturating_add(i64::try_from(index).unwrap_or(0));
            let marker = self.ordered_marker(attrs, number, fancy);
            let tab = crate::run_length(self.opts.tab_stop);
            let length = marker.chars().count();
            // A code block at the start of an item comes one space after the marker.
            let fence_first = matches!(item.first(), Some(Block::CodeBlock(..)));
            let pad = if markua || fence_first {
                1
            } else {
                tab.max(length + 1) - length
            };
            let full = format!("{marker}{}", " ".repeat(pad));
            let width = full.chars().count();
            docs.push(self.list_item(&full, width, item)?);
        }
        Ok(self.join_items(docs, tight))
    }

    fn ordered_marker(&self, attrs: &ListAttributes, number: i64, fancy: bool) -> String {
        if !fancy {
            let delim = match attrs.delim {
                ListNumberDelim::OneParen | ListNumberDelim::TwoParens
                    if self.variant == Variant::Commonmark =>
                {
                    ")"
                }
                _ => ".",
            };
            return format!("{number}{delim}");
        }
        let body: Text = match attrs.style {
            ListNumberStyle::DefaultStyle | ListNumberStyle::Decimal | ListNumberStyle::Example => {
                Text::from(number.to_string())
            }
            ListNumberStyle::LowerRoman => to_roman(number),
            ListNumberStyle::UpperRoman => to_roman(number).to_uppercase(),
            ListNumberStyle::LowerAlpha => to_alpha(alpha_number(attrs.start, number)),
            ListNumberStyle::UpperAlpha => {
                to_alpha(alpha_number(attrs.start, number)).to_uppercase()
            }
        };
        match attrs.delim {
            ListNumberDelim::OneParen => format!("{body})"),
            ListNumberDelim::TwoParens if self.variant == Variant::Markua => format!("{body})"),
            ListNumberDelim::TwoParens => format!("({body})"),
            ListNumberDelim::Period | ListNumberDelim::DefaultDelim => format!("{body}."),
        }
    }

    pub(super) fn definition_list(
        &mut self,
        items: &[(Vec<Inline>, Vec<Vec<Block>>)],
    ) -> Result<Doc> {
        let mut out = empty();
        for (term, definitions) in items {
            let (trailing, term) = match term.split_last() {
                Some((Inline::Space, rest)) => (literal(" "), rest),
                _ => (empty(), term.as_slice()),
            };
            let term_doc = nowrap(self.inlines(term)? + trailing);
            // The first definition sets the spacing of all definitions.
            let tight = definitions
                .first()
                .is_none_or(|d| matches!(d.first(), Some(Block::Plain(_))));
            if self.plain() {
                let mut defs = empty();
                for definition in definitions {
                    self.list_level += 1;
                    let contents = self.block_list(definition);
                    self.list_level -= 1;
                    if !tight {
                        defs += blankline();
                    }
                    defs += contents?;
                }
                out += term_doc + cr() + nest(2, defs) + blankline();
                continue;
            }
            if self.variant != Variant::Markua && !self.has(Extension::DefinitionLists) {
                let mut defs = empty();
                for (index, definition) in definitions.iter().enumerate() {
                    if index > 0 {
                        defs += blankline();
                    }
                    defs += self.block_list(definition)?;
                }
                let brk = "  ";
                out += term_doc + literal(brk) + cr() + defs + blankline();
                continue;
            }
            let width = if self.variant != Variant::Markua && self.has(Extension::FourSpaceRule) {
                crate::run_length(self.opts.tab_stop).max(2)
            } else {
                2
            };
            let marker = format!(":{}", " ".repeat(width - 1));
            let mut defs = empty();
            for definition in definitions {
                self.list_level += 1;
                let contents = self.block_list(definition);
                self.list_level -= 1;
                let contents = hang(width, literal(marker.clone()), contents?);
                if tight {
                    defs += contents + cr();
                } else {
                    defs += blankline() + contents + blankline();
                }
            }
            out += term_doc + cr() + defs + blankline();
        }
        // Pandoc starts a definition list with a blank line, which shows at
        // the start of a quote, a list item or a note.
        Ok(
            if self.has(Extension::DefinitionLists)
                || self.plain()
                || self.variant == Variant::Markua
            {
                blankline() + out
            } else {
                out
            },
        )
    }
}

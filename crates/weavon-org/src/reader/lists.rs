use crate::CrateResult as Result;
use weavon_ast::{Block, Inline, ListAttributes, ListNumberDelim, ListNumberStyle};
use weavon_core::Extension;

use super::Parser;
use super::blocks::{Boundaries, block_mark, silent_greater_block};
use super::directives::Affiliated;

#[derive(Clone, Copy)]
pub(super) struct Marker<'a> {
    indent: usize,
    ordering: Option<(ListNumberStyle, ListNumberDelim)>,
    text: &'a str,
}

pub(super) fn marker(line: &str, fancy: bool) -> Option<Marker<'_>> {
    let text = line.trim_start_matches([' ', '\t']);
    let indent = line.len() - text.len();
    let bytes = text.as_bytes();
    let bullet = *bytes.first()?;
    let (ordering, end) = if matches!(bullet, b'-' | b'+') || (bullet == b'*' && indent > 0) {
        (None, 1)
    } else {
        let (style, end) = if bullet.is_ascii_digit() {
            (
                if fancy {
                    ListNumberStyle::Decimal
                } else {
                    ListNumberStyle::DefaultStyle
                },
                bytes.iter().take_while(|b| b.is_ascii_digit()).count(),
            )
        } else if fancy && bullet.is_ascii_alphabetic() {
            (
                if bullet.is_ascii_lowercase() {
                    ListNumberStyle::LowerAlpha
                } else {
                    ListNumberStyle::UpperAlpha
                },
                1,
            )
        } else {
            return None;
        };
        let delimiter = match (bytes.get(end), fancy) {
            (Some(b'.'), true) => ListNumberDelim::Period,
            (Some(b')'), true) => ListNumberDelim::OneParen,
            (Some(b'.' | b')'), false) => ListNumberDelim::DefaultDelim,
            _ => return None,
        };
        (Some((style, delimiter)), end + 1)
    };
    let tail = text.get(end..)?;
    if !tail.starts_with([' ', '\t']) && !tail.is_empty() {
        return None;
    }
    let text = tail.trim_start_matches([' ', '\t']);
    Some(Marker {
        indent,
        ordering,
        text,
    })
}

impl Marker<'_> {
    fn same_list(self, item: Self) -> bool {
        self.indent == item.indent && self.ordering.is_some() == item.ordering.is_some()
    }
}

impl Parser<'_> {
    /// Reads the list that starts at `lines[start]` and returns it with its
    /// number of lines. `boundaries` belong to `lines`.
    pub(super) fn list(
        &mut self,
        lines: &[&str],
        start: usize,
        boundaries: &Boundaries,
        first: Marker<'_>,
        depth: usize,
    ) -> Result<(Block, usize)> {
        self.check_depth(depth + 1)?;
        let offset = start;
        let lines = lines.get(start..).unwrap_or_default();
        let fancy = self.enabled(Extension::FancyLists);
        let tasks = self.enabled(Extension::TaskLists);
        let definitions = first.ordering.is_none() && definition(first.text).is_some();
        let mut position = 0;
        let mut items = Vec::new();
        let mut terms = Vec::new();
        let mut start = 1;
        let mut loose = false;
        while let Some(item) = lines.get(position).and_then(|line| marker(line, fancy)) {
            if !first.same_list(item) || (definitions && definition(item.text).is_none()) {
                break;
            }
            position += 1;
            let mut body = item.text;
            if item.ordering.is_some()
                && let Some((value, text)) = body
                    .strip_prefix("[@")
                    .and_then(|tail| tail.split_once(']'))
                && let Ok(number) = value.parse()
            {
                if items.is_empty() {
                    start = number;
                }
                body = text.trim_start();
            }
            if definitions && let Some((term, text)) = definition(body) {
                terms.push(self.inlines(term.trim(), depth + 1)?);
                body = text.trim_start();
            }
            let mut checkbox = None;
            if tasks
                && !definitions
                && let Some((mark, text)) = body.split_at_checked(3)
                && matches!(mark, "[ ]" | "[X]" | "[-]")
                && (text.is_empty() || text.starts_with(char::is_whitespace))
            {
                checkbox = Some(if mark == "[X]" { "☒" } else { "☐" });
                body = text.trim_start();
            }
            let marker_column = self.item_offset + item.indent;
            // A `#+begin_` block after a nested list belongs to its last item when
            // the block starts at or right of this column, even at or before the
            // marker of that item.
            let threshold = self
                .item_parent
                .map_or(marker_column + 1, |(parent, threshold)| {
                    threshold.max(marker_column.saturating_sub(parent))
                });
            let mut child = vec![body];
            let mut blank = 0;
            let mut pending_blank = false;
            while let Some(&line) = lines.get(position) {
                let bytes = line.as_bytes();
                let indent = bytes
                    .iter()
                    .position(|&b| b != b' ' && b != b'\t')
                    .unwrap_or(bytes.len());
                if indent == bytes.len()
                    || weavon_core::shared::str_from(line, indent)
                        .trim()
                        .is_empty()
                {
                    blank += 1;
                    position += 1;
                    if blank == 2 {
                        break;
                    }
                    continue;
                }
                if indent <= item.indent {
                    let Some((count, emits_block)) = self.owned_block(
                        lines.get(position..).unwrap_or_default(),
                        offset + position,
                        boundaries,
                        threshold,
                    ) else {
                        break;
                    };
                    if emits_block {
                        if blank > 0 || pending_blank {
                            child.push("");
                            loose = true;
                            blank = 0;
                            pending_blank = false;
                        }
                    } else {
                        pending_blank |= blank > 0;
                        blank = 0;
                    }
                    // The keywords and the first line of the block move to the
                    // start of the item's lines. Their columns are kept aside.
                    for &line in lines.get(position..position + count).unwrap_or_default() {
                        let column = self.column(line);
                        let text = line.trim_start_matches([' ', '\t']);
                        self.moved_columns.insert(text.as_ptr().addr(), column);
                        child.push(text);
                    }
                    position += count - 1;
                    if let Some(end) = boundaries.block_end(offset + position) {
                        child.extend(&lines[position + 1..=end - offset]);
                        position = end - offset;
                    }
                    position += 1;
                    continue;
                }
                if blank > 0 || pending_blank {
                    child.push("");
                    loose = true;
                    blank = 0;
                    pending_blank = false;
                }
                child.push(weavon_core::shared::str_from(line, item.indent + 1));
                // A block belongs to the item when its first line does. Its other
                // lines keep their indentation.
                if let Some(end) = boundaries.block_end(offset + position) {
                    child.extend(&lines[position + 1..=end - offset]);
                    position = end - offset;
                }
                position += 1;
            }
            let outer = (self.item_offset, self.item_parent);
            self.item_offset = marker_column + 1;
            self.item_parent = Some((marker_column, threshold));
            let blocks = self.item_blocks(&child, depth + 1);
            (self.item_offset, self.item_parent) = outer;
            if outer.1.is_none() {
                self.moved_columns.clear();
            }
            let mut blocks = blocks?;
            if let Some(checkbox) = checkbox {
                if let Some(Block::Para(text) | Block::Plain(text)) = blocks.first_mut() {
                    text.splice(
                        0..0,
                        [
                            Inline::Str(weavon_core::shared::text_from(checkbox)),
                            Inline::Space,
                        ],
                    );
                } else {
                    blocks.insert(
                        0,
                        Block::Para(vec![Inline::Str(weavon_core::shared::text_from(checkbox))]),
                    );
                }
            }
            let next_item = lines
                .get(position)
                .and_then(|line| marker(line, fancy))
                .is_some_and(|next| {
                    first.same_list(next) && (!definitions || definition(next.text).is_some())
                });
            if definitions {
                let internal_blank = child.iter().skip(1).any(|line| line.is_empty());
                let keep_last = (blank > 0 || pending_blank) && (next_item || internal_blank);
                if !keep_last
                    && let Some(last @ Block::Para(_)) = blocks.last_mut()
                    && let Block::Para(text) = last
                {
                    *last = Block::Plain(std::mem::take(text));
                }
                if !keep_last && !internal_blank {
                    for block in &mut blocks {
                        if let Block::Para(text) = block {
                            *block = Block::Plain(std::mem::take(text));
                        }
                    }
                }
            } else {
                let is_list = |block: &Block| {
                    matches!(
                        block,
                        Block::BulletList(_) | Block::OrderedList(_) | Block::DefinitionList(_)
                    )
                };
                let trailing_blank = blank == 1 || (blank == 0 && pending_blank);
                loose |= (trailing_blank && next_item && !blocks.last().is_some_and(is_list))
                    || blocks.iter().skip(1).any(|block| !is_list(block));
            }
            items.push(blocks);
            if blank == 2 {
                break;
            }
        }
        if !loose && !definitions {
            for item in &mut items {
                for block in item {
                    if let Block::Para(text) = block {
                        *block = Block::Plain(std::mem::take(text));
                    }
                }
            }
        }
        Ok((
            if definitions {
                Block::DefinitionList(
                    terms
                        .into_iter()
                        .zip(items.into_iter().map(|item| vec![item]))
                        .collect(),
                )
            } else if let Some((style, delim)) = first.ordering {
                Block::ordered_list(
                    ListAttributes {
                        start,
                        style,
                        delim,
                    },
                    items,
                )
            } else {
                Block::BulletList(items)
            },
            position,
        ))
    }
}

impl Parser<'_> {
    /// Returns the source column of `line`, one of the lines of the list item
    /// being read.
    fn column(&self, line: &str) -> usize {
        let text = line.trim_start_matches([' ', '\t']);
        self.moved_columns
            .get(&text.as_ptr().addr())
            .copied()
            .unwrap_or(self.item_offset + line.len() - text.len())
    }

    /// Returns the number of lines up to the `#+begin_` line and whether the
    /// block produces output when `lines` start with a block, after any
    /// affiliated keywords, that belongs to the list item before it. `index` is
    /// the position of `lines[0]` in `boundaries`.
    fn owned_block(
        &self,
        lines: &[&str],
        index: usize,
        boundaries: &Boundaries,
        threshold: usize,
    ) -> Option<(usize, bool)> {
        let mut affiliated = Affiliated::default();
        let mut count = 0;
        while lines.get(count).is_some_and(|line| affiliated.read(line)) {
            count += 1;
        }
        let (name, args) = block_mark(lines.get(count)?, "#+begin_")?;
        boundaries.block_end(index + count)?;
        count += 1;
        lines
            .get(..count)?
            .iter()
            .all(|line| self.column(line) >= threshold)
            .then(|| (count, !silent_greater_block(name, args, &affiliated)))
    }

    /// Reads the blocks of a list item. The text on the line of the marker always
    /// starts a paragraph.
    fn item_blocks(&mut self, lines: &[&str], depth: usize) -> Result<Vec<Block>> {
        self.check_depth(depth)?;
        // Unlike `blocks`, this keeps the source columns of the item's lines
        // for the lists nested in it.
        let boundaries = Boundaries::new(lines);
        if lines.first().is_none_or(|line| line.trim().is_empty()) {
            return self.blocks_from(lines, 0, &boundaries, depth);
        }
        let end = self.paragraph_end(lines, &boundaries, 0);
        let text = self.inlines(&lines.get(..end).unwrap_or_default().join("\n"), depth + 1)?;
        let mut blocks = Vec::new();
        if !text.is_empty() {
            blocks.push(Block::Para(text));
        }
        if end < lines.len() {
            blocks.extend(self.blocks_from(lines, end, &boundaries, depth)?);
        }
        Ok(blocks)
    }
}

fn definition(text: &str) -> Option<(&str, &str)> {
    text.split_once(" :: ")
        .or_else(|| text.strip_suffix(" ::").map(|term| (term, "")))
}

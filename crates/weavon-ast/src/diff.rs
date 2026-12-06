//! Semantic diff of two documents.
//!
//! [`diff_documents`] compares two documents in two stages:
//!
//! 1. It aligns the two lists of blocks. Two blocks match when they are
//!    equal. Between matches, it pairs an old block with a new block of the
//!    same kind and with similar words. For a pair of `Div`, `BlockQuote`,
//!    `BulletList`, `OrderedList` or `Table` blocks, it compares the
//!    content (list items, table rows and table cells) in the same way.
//! 2. In a pair of `Para`, `Plain` or `Header` blocks, it splits the inlines
//!    into words, spaces and formatted units, and aligns these units.
//!
//! The result is a normal document. Inserted and deleted text is in a `Span`
//! with the class `insertion` or `deletion`, the same form that the Pandoc
//! DOCX reader gives for tracked changes. An inserted or deleted block is in a
//! `Div` with the same classes. Each mark has the `author` and `date` pairs
//! from [`DiffOptions`], when they are set.
//!
//! The alignment uses the Myers algorithm. It stops at a fixed edit distance
//! and a fixed number of comparisons. All searches of one diff also share
//! one total budget of comparisons. After a stop, the remaining part is one
//! deletion and one insertion, so the time and memory stay bounded for all
//! inputs. The result is deterministic. [`diff_documents_with_check`] also
//! calls a check at regular intervals, so a server can stop a diff when its
//! deadline passes or its cancel token is set.
//!
//! ```
//! use weavon_ast::diff::{DiffOptions, diff_documents, render_criticmarkup_diff};
//! use weavon_ast::{Block, Inline, Pandoc};
//!
//! fn doc(words: &[&str]) -> Pandoc {
//!     let mut inlines = Vec::new();
//!     for word in words {
//!         if !inlines.is_empty() {
//!             inlines.push(Inline::Space);
//!         }
//!         inlines.push(Inline::Str((*word).into()));
//!     }
//!     Pandoc { meta: Default::default(), blocks: vec![Block::Para(inlines)] }
//! }
//!
//! let result = diff_documents(
//!     &doc(&["a", "red", "door"]),
//!     &doc(&["a", "blue", "door"]),
//!     &DiffOptions::default(),
//! );
//! assert_eq!(result.stats.blocks_modified, 1);
//! assert_eq!(render_criticmarkup_diff(&result.document), "a {~~red~>blue~~} door");
//! ```

use std::collections::HashSet;
use std::collections::hash_map::DefaultHasher;
use std::fmt::{self, Write as _};
use std::hash::{Hash, Hasher};
use std::mem::discriminant;

use crate::walk::{Visitor, Walkable};
use crate::{
    Alignment, Attr, Block, Caption, Cell, Citation, ColSpec, ColWidth, Format, Inline, Pandoc,
    QuoteType, Row, Table, TableBody, TableFoot, TableHead, Text,
};

/// The class of an inserted `Span` or `Div`.
pub const INSERTION_CLASS: &str = "insertion";
/// The class of a deleted `Span` or `Div`.
pub const DELETION_CLASS: &str = "deletion";

/// The settings of a diff.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiffOptions {
    /// The value of the `author` pair of each mark. `None` writes no pair.
    pub author: Option<Text>,
    /// The value of the `date` pair of each mark. `None` writes no pair.
    pub date: Option<Text>,
    /// Compare the words of a changed `Para`, `Plain` or `Header`. When this
    /// is `false`, a changed block becomes a deleted block and an inserted
    /// block.
    pub word_level: bool,
}

impl Default for DiffOptions {
    fn default() -> Self {
        DiffOptions {
            author: None,
            date: None,
            word_level: true,
        }
    }
}

/// The counts of a diff.
///
/// The block counts are for the top-level blocks of the documents. Thus
/// `blocks_unchanged + blocks_removed + blocks_modified` is the number of old
/// blocks, and `blocks_unchanged + blocks_added + blocks_modified` is the
/// number of new blocks. The word counts are for all levels. A word is a
/// `Str`, or a word in code, math or raw text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct DiffStats {
    /// Top-level blocks that are the same in the two documents.
    pub blocks_unchanged: usize,
    /// Top-level blocks that only the new document has.
    pub blocks_added: usize,
    /// Top-level blocks that only the old document has.
    pub blocks_removed: usize,
    /// Top-level old blocks that have a changed new block.
    pub blocks_modified: usize,
    /// Words in insertion marks.
    pub words_added: usize,
    /// Words in deletion marks.
    pub words_removed: usize,
}

/// The result of [`diff_documents`].
#[derive(Debug, Clone, PartialEq)]
pub struct DiffResult {
    /// The new document with insertion and deletion marks. The metadata is
    /// the metadata of the new document.
    pub document: Pandoc,
    /// The counts of the changes.
    pub stats: DiffStats,
}

/// The error of [`diff_documents_with_check`] when the check stops the diff.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DiffCancelled;

impl fmt::Display for DiffCancelled {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("The diff was stopped before it completed.")
    }
}

impl std::error::Error for DiffCancelled {}

/// Compares two documents and returns the new document with change marks.
pub fn diff_documents(old: &Pandoc, new: &Pandoc, options: &DiffOptions) -> DiffResult {
    run(old, new, options, &mut || true).0
}

/// Compares two documents like [`diff_documents`], and calls `check` at
/// regular intervals during the work.
///
/// # Errors
///
/// Returns [`DiffCancelled`] when `check` returns `false`. A server can
/// give a check that reads a cancel token or a deadline.
pub fn diff_documents_with_check(
    old: &Pandoc,
    new: &Pandoc,
    options: &DiffOptions,
    check: &mut dyn FnMut() -> bool,
) -> Result<DiffResult, DiffCancelled> {
    match run(old, new, options, check) {
        (_, true) => Err(DiffCancelled),
        (result, false) => Ok(result),
    }
}

/// Runs a diff. The flag is `true` when `check` stopped it.
fn run(
    old: &Pandoc,
    new: &Pandoc,
    options: &DiffOptions,
    check: &mut dyn FnMut() -> bool,
) -> (DiffResult, bool) {
    let mut differ = Differ {
        options,
        words_added: 0,
        words_removed: 0,
        changes: 0,
        budget: Budget {
            left: TOTAL_WORK,
            since_check: 0,
            check,
            stopped: false,
        },
    };
    differ.budget.stopped = !(differ.budget.check)();
    let (blocks, counts) = if differ.budget.stopped {
        (Vec::new(), Counts::default())
    } else {
        differ.blocks(&old.blocks, &new.blocks)
    };
    let result = DiffResult {
        document: Pandoc {
            meta: new.meta.clone(),
            blocks,
        },
        stats: DiffStats {
            blocks_unchanged: counts.unchanged,
            blocks_added: counts.added,
            blocks_removed: counts.removed,
            blocks_modified: counts.modified,
            words_added: differ.words_added,
            words_removed: differ.words_removed,
        },
    };
    (result, differ.budget.stopped)
}

// ---------------------------------------------------------------------------
// Alignment

/// The maximum edit distance that the Myers search finds. The trace of the
/// search holds at most this number squared entries (4 MiB).
const MAX_EDIT_DISTANCE: usize = 1024;
/// The maximum number of comparisons and diagonal steps of one search.
const MAX_WORK: usize = 20_000_000;
/// The maximum number of steps of all searches of one diff. Each search has
/// its own limit of [`MAX_WORK`], so this limit stops a diff with many large
/// searches.
const TOTAL_WORK: usize = 200_000_000;
/// The number of steps between two calls of the check.
const CHECK_INTERVAL: usize = 1 << 16;

/// The work budget of one diff, shared by all its searches.
struct Budget<'c> {
    /// The steps left for all searches.
    left: usize,
    /// The steps since the last call of `check`.
    since_check: usize,
    check: &'c mut dyn FnMut() -> bool,
    /// `true` after `check` returned `false`.
    stopped: bool,
}

impl Budget<'_> {
    /// Spends `steps`. Returns `false` when the budget is empty or when the
    /// check stops the diff.
    fn spend(&mut self, steps: usize) -> bool {
        if self.stopped {
            return false;
        }
        self.since_check += steps;
        if self.since_check >= CHECK_INTERVAL {
            self.since_check = 0;
            if !(self.check)() {
                self.stopped = true;
                return false;
            }
        }
        match self.left.checked_sub(steps) {
            Some(left) => {
                self.left = left;
                true
            }
            None => {
                self.left = 0;
                false
            }
        }
    }
}
/// The number of new items that the pairing examines for each old item.
const PAIR_WINDOW: usize = 4;
/// The minimum word similarity (Dice coefficient) of a pair, in percent.
const MIN_SIMILARITY_PERCENT: usize = 40;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Edit {
    Same,
    Old,
    New,
}

/// Finds a shortest edit script from `n` old items to `m` new items with the
/// Myers algorithm. Returns `None` when the search exceeds its budget or the
/// shared budget of the diff.
fn myers(
    n: usize,
    m: usize,
    budget: &mut Budget<'_>,
    mut eq: impl FnMut(usize, usize) -> bool,
) -> Option<Vec<Edit>> {
    let max_d = (n + m).min(MAX_EDIT_DISTANCE);
    // Row `d` of the trace starts at `d * d` and holds the furthest `x` of
    // each diagonal `k` in `-d..=d`, at index `k + d`.
    let mut trace: Vec<u32> = Vec::new();
    let mut work = 0usize;
    let row = |trace: &[u32], d: usize, k: isize| -> usize {
        let index = d * d + usize::try_from(k + d as isize).unwrap_or(0);
        trace[index] as usize
    };
    let mut end = None;
    'search: for d in 0..=max_d {
        let di = d as isize;
        trace.resize(trace.len() + 2 * d + 1, 0);
        let mut k = -di;
        while k <= di {
            let mut x = if d == 0 {
                0
            } else if k == -di || (k != di && row(&trace, d - 1, k - 1) < row(&trace, d - 1, k + 1))
            {
                row(&trace, d - 1, k + 1)
            } else {
                row(&trace, d - 1, k - 1) + 1
            };
            let mut y = usize::try_from(x as isize - k).unwrap_or(0);
            while x < n && y < m && eq(x, y) {
                x += 1;
                y += 1;
                work += 1;
                if !budget.spend(1) {
                    return None;
                }
            }
            work += 1;
            if work > MAX_WORK || !budget.spend(1) {
                return None;
            }
            trace[d * d + (k + di) as usize] = u32::try_from(x).ok()?;
            if x >= n && y >= m {
                end = Some(d);
                break 'search;
            }
            k += 2;
        }
    }
    let total = end?;
    let mut edits = Vec::with_capacity(n + m);
    let (mut x, mut y) = (n, m);
    for d in (1..=total).rev() {
        let di = d as isize;
        let k = x as isize - y as isize;
        let prev_k =
            if k == -di || (k != di && row(&trace, d - 1, k - 1) < row(&trace, d - 1, k + 1)) {
                k + 1
            } else {
                k - 1
            };
        let prev_x = row(&trace, d - 1, prev_k);
        let prev_y = usize::try_from(prev_x as isize - prev_k).unwrap_or(0);
        while x > prev_x && y > prev_y {
            edits.push(Edit::Same);
            x -= 1;
            y -= 1;
        }
        if x == prev_x {
            edits.push(Edit::New);
        } else {
            edits.push(Edit::Old);
        }
        x = prev_x;
        y = prev_y;
    }
    edits.extend(std::iter::repeat_n(Edit::Same, x));
    edits.reverse();
    Some(edits)
}

/// One step of an alignment.
enum Step<'a, T> {
    /// The old item and the new item are equal.
    Same(&'a T),
    /// The new item is a changed form of the old item.
    Pair(&'a T, &'a T),
    /// Only the old list has the item.
    Old(&'a T),
    /// Only the new list has the item.
    New(&'a T),
}

impl<T> Clone for Step<'_, T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T> Copy for Step<'_, T> {}

/// Aligns two lists. `pair` tells if an old item and a new item between two
/// matches are one changed item. Its last argument is `true` when the gap has
/// exactly one old item and one new item.
fn align<'a, T: PartialEq + DiffHash>(
    old: &'a [T],
    new: &'a [T],
    pair: &mut dyn FnMut(&T, &T, bool) -> bool,
    budget: &mut Budget<'_>,
) -> Vec<Step<'a, T>> {
    let shorter = old.len().min(new.len());
    let prefix = (0..shorter).take_while(|&i| old[i] == new[i]).count();
    let suffix = (0..shorter - prefix)
        .take_while(|&i| old[old.len() - 1 - i] == new[new.len() - 1 - i])
        .count();
    let (n, m) = (old.len() - prefix - suffix, new.len() - prefix - suffix);
    budget.spend(old.len() + new.len());
    if budget.stopped {
        return Vec::new();
    }
    if n == 0 && m == 0 {
        return new.iter().map(Step::Same).collect();
    }
    let old_mid = &old[prefix..old.len() - suffix];
    let new_mid = &new[prefix..new.len() - suffix];
    let edits = if n == 0 {
        vec![Edit::New; m]
    } else if m == 0 {
        vec![Edit::Old; n]
    } else {
        let old_keys: Vec<u64> = old_mid.iter().map(key).collect();
        let new_keys: Vec<u64> = new_mid.iter().map(key).collect();
        let same = |i: usize, j: usize| old_keys[i] == new_keys[j] && old_mid[i] == new_mid[j];
        let edits = myers(n, m, budget, same);
        if budget.stopped {
            return Vec::new();
        }
        edits.unwrap_or_else(|| {
            let mut edits = vec![Edit::Old; n];
            edits.resize(n + m, Edit::New);
            edits
        })
    };

    let mut steps: Vec<Step<'a, T>> = Vec::with_capacity(old.len().max(new.len()));
    steps.extend(new[..prefix].iter().map(Step::Same));
    let (mut i, mut j) = (prefix, prefix);
    let mut edits = edits.into_iter().peekable();
    while let Some(edit) = edits.next() {
        if edit == Edit::Same {
            steps.push(Step::Same(&new[j]));
            i += 1;
            j += 1;
            continue;
        }
        // A gap: the edits up to the next `Same`.
        let (start_i, start_j) = (i, j);
        let mut edit = Some(edit);
        while let Some(current) = edit {
            // The gap holds no `Same` edit.
            if current == Edit::Old {
                i += 1;
            } else {
                j += 1;
            }
            edit = edits.next_if(|next| *next != Edit::Same);
        }
        pair_gap(&old[start_i..i], &new[start_j..j], pair, &mut steps);
    }
    steps.extend(new[new.len() - suffix..].iter().map(Step::Same));
    steps
}

/// Pairs the old items and the new items of a gap in order. Each old item
/// can pair with one of the next [`PAIR_WINDOW`] new items.
fn pair_gap<'a, T>(
    old: &'a [T],
    new: &'a [T],
    pair: &mut dyn FnMut(&T, &T, bool) -> bool,
    steps: &mut Vec<Step<'a, T>>,
) {
    let one_to_one = old.len() == 1 && new.len() == 1;
    let mut next = 0;
    for old_item in old {
        let end = (next + PAIR_WINDOW).min(new.len());
        match (next..end).find(|&j| pair(old_item, &new[j], one_to_one)) {
            Some(j) => {
                steps.extend(new[next..j].iter().map(Step::New));
                steps.push(Step::Pair(old_item, &new[j]));
                next = j + 1;
            }
            None => steps.push(Step::Old(old_item)),
        }
    }
    steps.extend(new[next..].iter().map(Step::New));
}

/// Structural fingerprint consistent with `PartialEq` (including case-insensitive
/// [`Format`] comparison and signed-zero [`ColWidth`] equality).
trait DiffHash {
    fn diff_hash<H: Hasher>(&self, state: &mut H);
}

impl DiffHash for Format {
    fn diff_hash<H: Hasher>(&self, state: &mut H) {
        weavon_ast_core::case_fold::hash_case_fold(self.as_str(), state);
    }
}

impl DiffHash for ColWidth {
    fn diff_hash<H: Hasher>(&self, state: &mut H) {
        match *self {
            ColWidth::ColWidth(w) => {
                0u8.hash(state);
                let bits = if w == 0.0 {
                    0.0f64.to_bits()
                } else {
                    w.to_bits()
                };
                bits.hash(state);
            }
            ColWidth::ColWidthDefault => 1u8.hash(state),
        }
    }
}

impl DiffHash for ColSpec {
    fn diff_hash<H: Hasher>(&self, state: &mut H) {
        self.align.hash(state);
        self.width.diff_hash(state);
    }
}

impl<T: DiffHash> DiffHash for [T] {
    fn diff_hash<H: Hasher>(&self, state: &mut H) {
        self.len().hash(state);
        for item in self {
            item.diff_hash(state);
        }
    }
}

impl<T: DiffHash> DiffHash for Vec<T> {
    fn diff_hash<H: Hasher>(&self, state: &mut H) {
        self.as_slice().diff_hash(state);
    }
}

impl<T: DiffHash> DiffHash for Option<T> {
    fn diff_hash<H: Hasher>(&self, state: &mut H) {
        match self {
            None => 0u8.hash(state),
            Some(value) => {
                1u8.hash(state);
                value.diff_hash(state);
            }
        }
    }
}

impl DiffHash for Citation {
    fn diff_hash<H: Hasher>(&self, state: &mut H) {
        self.id.hash(state);
        self.prefix.diff_hash(state);
        self.suffix.diff_hash(state);
        self.mode.hash(state);
        self.note_num.hash(state);
        self.hash.hash(state);
    }
}

impl DiffHash for Caption {
    fn diff_hash<H: Hasher>(&self, state: &mut H) {
        self.short.diff_hash(state);
        self.long.diff_hash(state);
    }
}

impl DiffHash for Cell {
    fn diff_hash<H: Hasher>(&self, state: &mut H) {
        self.attr.hash(state);
        self.align.hash(state);
        self.row_span.hash(state);
        self.col_span.hash(state);
        self.content.diff_hash(state);
    }
}

impl DiffHash for Row {
    fn diff_hash<H: Hasher>(&self, state: &mut H) {
        self.attr.hash(state);
        self.cells.diff_hash(state);
    }
}

impl DiffHash for TableHead {
    fn diff_hash<H: Hasher>(&self, state: &mut H) {
        self.attr.hash(state);
        self.rows.diff_hash(state);
    }
}

impl DiffHash for TableBody {
    fn diff_hash<H: Hasher>(&self, state: &mut H) {
        self.attr.hash(state);
        self.row_head_columns.hash(state);
        self.head.diff_hash(state);
        self.body.diff_hash(state);
    }
}

impl DiffHash for TableFoot {
    fn diff_hash<H: Hasher>(&self, state: &mut H) {
        self.attr.hash(state);
        self.rows.diff_hash(state);
    }
}

impl DiffHash for Table {
    fn diff_hash<H: Hasher>(&self, state: &mut H) {
        self.attr.hash(state);
        self.caption.diff_hash(state);
        self.col_specs.diff_hash(state);
        self.head.diff_hash(state);
        self.bodies.diff_hash(state);
        self.foot.diff_hash(state);
    }
}

impl DiffHash for Inline {
    fn diff_hash<H: Hasher>(&self, state: &mut H) {
        discriminant(self).hash(state);
        match self {
            Inline::Str(text) => text.hash(state),
            Inline::Emph(inlines)
            | Inline::Underline(inlines)
            | Inline::Strong(inlines)
            | Inline::Strikeout(inlines)
            | Inline::Superscript(inlines)
            | Inline::Subscript(inlines)
            | Inline::SmallCaps(inlines) => inlines.diff_hash(state),
            Inline::Quoted(quote, inlines) => {
                quote.hash(state);
                inlines.diff_hash(state);
            }
            Inline::Cite(b) => {
                b.0.diff_hash(state);
                b.1.diff_hash(state);
            }
            Inline::Code(b) => {
                b.0.hash(state);
                b.1.hash(state);
            }
            Inline::Space | Inline::SoftBreak | Inline::LineBreak => {}
            Inline::Math(math_type, text) => {
                math_type.hash(state);
                text.hash(state);
            }
            Inline::RawInline(b) => {
                b.0.diff_hash(state);
                b.1.hash(state);
            }
            Inline::Link(b) | Inline::Image(b) => {
                b.0.hash(state);
                b.1.diff_hash(state);
                b.2.hash(state);
            }
            Inline::Note(blocks) => blocks.diff_hash(state),
            Inline::Span(b) => {
                b.0.hash(state);
                b.1.diff_hash(state);
            }
        }
    }
}

impl DiffHash for Block {
    fn diff_hash<H: Hasher>(&self, state: &mut H) {
        discriminant(self).hash(state);
        match self {
            Block::Plain(inlines) | Block::Para(inlines) => inlines.diff_hash(state),
            Block::LineBlock(lines) => lines.diff_hash(state),
            Block::CodeBlock(b) => {
                b.0.hash(state);
                b.1.hash(state);
            }
            Block::RawBlock(b) => {
                b.0.diff_hash(state);
                b.1.hash(state);
            }
            Block::BlockQuote(blocks) => blocks.diff_hash(state),
            Block::OrderedList(b) => {
                b.0.hash(state);
                b.1.diff_hash(state);
            }
            Block::BulletList(items) => items.diff_hash(state),
            Block::DefinitionList(items) => {
                items.len().hash(state);
                for (term, defs) in items {
                    term.diff_hash(state);
                    defs.diff_hash(state);
                }
            }
            Block::Header(b) => {
                b.0.hash(state);
                b.1.hash(state);
                b.2.diff_hash(state);
            }
            Block::HorizontalRule => {}
            Block::Table(table) => table.diff_hash(state),
            Block::Figure(b) => {
                b.0.hash(state);
                b.1.diff_hash(state);
                b.2.diff_hash(state);
            }
            Block::Div(b) => {
                b.0.hash(state);
                b.1.diff_hash(state);
            }
        }
    }
}

/// A hash of the structure of a value. Equal values have equal keys.
fn key<T: DiffHash>(value: &T) -> u64 {
    let mut hasher = DefaultHasher::new();
    value.diff_hash(&mut hasher);
    hasher.finish()
}

// ---------------------------------------------------------------------------
// Words

/// Counts the words, and optionally collects their hashes.
#[derive(Default)]
struct Words {
    count: usize,
    bag: Option<HashSet<u64>>,
}

impl Words {
    fn add(&mut self, text: &str) {
        for word in text.split_whitespace() {
            self.count += 1;
            if let Some(bag) = &mut self.bag {
                let mut hasher = DefaultHasher::new();
                hasher.write(word.as_bytes());
                bag.insert(hasher.finish());
            }
        }
    }
}

impl Visitor for Words {
    fn inline(&mut self, inline: &Inline) {
        match inline {
            Inline::Str(text) | Inline::Math(_, text) => self.add(text),
            Inline::Code(b) => self.add(&b.1),
            Inline::RawInline(b) => self.add(&b.1),
            _ => {}
        }
    }

    fn block(&mut self, block: &Block) {
        match block {
            Block::CodeBlock(b) => self.add(&b.1),
            Block::RawBlock(b) => self.add(&b.1),
            _ => {}
        }
    }
}

fn word_count<T: Walkable>(nodes: &[T]) -> usize {
    let mut words = Words::default();
    nodes.iter().for_each(|node| node.query(&mut words));
    words.count
}

fn word_bag<T: Walkable>(nodes: &[T]) -> HashSet<u64> {
    let mut words = Words {
        count: 0,
        bag: Some(HashSet::new()),
    };
    nodes.iter().for_each(|node| node.query(&mut words));
    words.bag.unwrap_or_default()
}

/// Returns `true` when the word sets of `a` and `b` have a Dice coefficient
/// of at least [`MIN_SIMILARITY_PERCENT`].
fn similar<T: Walkable>(a: &[T], b: &[T]) -> bool {
    let (a, b) = (word_bag(a), word_bag(b));
    let total = a.len() + b.len();
    if total == 0 {
        return true;
    }
    let common = a.intersection(&b).count();
    200 * common >= MIN_SIMILARITY_PERCENT * total
}

// ---------------------------------------------------------------------------
// Diff

#[derive(Default)]
struct Counts {
    unchanged: usize,
    added: usize,
    removed: usize,
    modified: usize,
}

struct Differ<'o, 'c> {
    options: &'o DiffOptions,
    words_added: usize,
    words_removed: usize,
    /// The number of marks so far.
    changes: usize,
    budget: Budget<'c>,
}

impl Differ<'_, '_> {
    fn mark(&self, class: &str) -> Attr {
        let mut attributes = Vec::new();
        if let Some(author) = &self.options.author {
            attributes.push(("author".into(), author.clone()));
        }
        if let Some(date) = &self.options.date {
            attributes.push(("date".into(), date.clone()));
        }
        Attr::new("", vec![class.into()], attributes)
    }

    fn removed_blocks(&mut self, blocks: &[Block]) -> Block {
        self.changes += 1;
        self.words_removed += word_count(blocks);
        Block::div(self.mark(DELETION_CLASS), blocks.to_vec())
    }

    fn added_blocks(&mut self, blocks: &[Block]) -> Block {
        self.changes += 1;
        self.words_added += word_count(blocks);
        Block::div(self.mark(INSERTION_CLASS), blocks.to_vec())
    }

    fn blocks(&mut self, old: &[Block], new: &[Block]) -> (Vec<Block>, Counts) {
        let mut pair = |a: &Block, b: &Block, one_to_one: bool| {
            discriminant(a) == discriminant(b)
                && (one_to_one || similar(std::slice::from_ref(a), std::slice::from_ref(b)))
        };
        let mut out = Vec::with_capacity(new.len());
        let mut counts = Counts::default();
        for step in align(old, new, &mut pair, &mut self.budget) {
            if !self.budget.spend(1) && self.budget.stopped {
                break;
            }
            match step {
                Step::Same(block) => {
                    counts.unchanged += 1;
                    out.push(block.clone());
                }
                Step::Old(block) => {
                    counts.removed += 1;
                    out.push(self.removed_blocks(std::slice::from_ref(block)));
                }
                Step::New(block) => {
                    counts.added += 1;
                    out.push(self.added_blocks(std::slice::from_ref(block)));
                }
                Step::Pair(old_block, new_block) => {
                    let before = self.changes;
                    self.changed_block(old_block, new_block, &mut out);
                    if self.changes > before {
                        counts.modified += 1;
                    } else {
                        counts.unchanged += 1;
                    }
                }
            }
        }
        (out, counts)
    }

    fn changed_block(&mut self, old: &Block, new: &Block, out: &mut Vec<Block>) {
        let word_level = self.options.word_level;
        let block = match (old, new) {
            (Block::Para(a), Block::Para(b)) if word_level => Block::Para(self.inlines(a, b)),
            (Block::Plain(a), Block::Plain(b)) if word_level => Block::Plain(self.inlines(a, b)),
            (Block::Header(a), Block::Header(b)) if word_level && a.0 == b.0 => {
                Block::header(b.0, b.1.clone(), self.inlines(&a.2, &b.2))
            }
            (Block::Div(a), Block::Div(b)) if a.0 == b.0 => {
                Block::div(b.0.clone(), self.blocks(&a.1, &b.1).0)
            }
            (Block::BlockQuote(a), Block::BlockQuote(b)) => Block::BlockQuote(self.blocks(a, b).0),
            (Block::BulletList(a), Block::BulletList(b)) => Block::BulletList(self.items(a, b)),
            (Block::OrderedList(a), Block::OrderedList(b)) if a.0 == b.0 => {
                Block::ordered_list(b.0, self.items(&a.1, &b.1))
            }
            (Block::Table(a), Block::Table(b)) if same_table_shape(a, b) => {
                Block::Table(Box::new(self.table(a, b)))
            }
            _ => {
                let removed = self.removed_blocks(std::slice::from_ref(old));
                out.push(removed);
                self.added_blocks(std::slice::from_ref(new))
            }
        };
        out.push(block);
    }

    fn items(&mut self, old: &[Vec<Block>], new: &[Vec<Block>]) -> Vec<Vec<Block>> {
        let mut pair = |a: &Vec<Block>, b: &Vec<Block>, one_to_one: bool| {
            one_to_one || similar(a.as_slice(), b.as_slice())
        };
        align(old, new, &mut pair, &mut self.budget)
            .into_iter()
            .map(|step| match step {
                Step::Same(item) => item.clone(),
                Step::Old(item) => vec![self.removed_blocks(item)],
                Step::New(item) => vec![self.added_blocks(item)],
                Step::Pair(a, b) => self.blocks(a, b).0,
            })
            .collect()
    }

    fn table(&mut self, old: &Table, new: &Table) -> Table {
        let bodies = old
            .bodies
            .iter()
            .zip(&new.bodies)
            .map(|(a, b)| TableBody {
                attr: b.attr.clone(),
                row_head_columns: b.row_head_columns,
                head: self.rows(&a.head, &b.head),
                body: self.rows(&a.body, &b.body),
            })
            .collect();
        Table {
            attr: new.attr.clone(),
            caption: Caption {
                short: new.caption.short.clone(),
                long: self.blocks(&old.caption.long, &new.caption.long).0,
            },
            col_specs: new.col_specs.clone(),
            head: TableHead {
                attr: new.head.attr.clone(),
                rows: self.rows(&old.head.rows, &new.head.rows),
            },
            bodies,
            foot: TableFoot {
                attr: new.foot.attr.clone(),
                rows: self.rows(&old.foot.rows, &new.foot.rows),
            },
        }
    }

    /// Aligns table rows. A deleted or inserted row keeps its cells, and the
    /// content of each cell is in a mark.
    fn rows(&mut self, old: &[Row], new: &[Row]) -> Vec<Row> {
        let mut pair = |a: &Row, b: &Row, _: bool| a.cells.len() == b.cells.len();
        align(old, new, &mut pair, &mut self.budget)
            .into_iter()
            .map(|step| match step {
                Step::Same(row) => row.clone(),
                Step::Old(row) => self.marked_row(row, false),
                Step::New(row) => self.marked_row(row, true),
                Step::Pair(a, b) => Row {
                    attr: b.attr.clone(),
                    cells: a
                        .cells
                        .iter()
                        .zip(&b.cells)
                        .map(|(old_cell, cell)| Cell {
                            content: self.blocks(&old_cell.content, &cell.content).0,
                            ..cell_without_content(cell)
                        })
                        .collect(),
                },
            })
            .collect()
    }

    fn marked_row(&mut self, row: &Row, added: bool) -> Row {
        let cells = row
            .cells
            .iter()
            .map(|cell| {
                let content = if cell.content.is_empty() {
                    Vec::new()
                } else if added {
                    vec![self.added_blocks(&cell.content)]
                } else {
                    vec![self.removed_blocks(&cell.content)]
                };
                Cell {
                    content,
                    ..cell_without_content(cell)
                }
            })
            .collect();
        Row {
            attr: row.attr.clone(),
            cells,
        }
    }

    /// Stage 2: aligns inline units and marks the changed runs.
    fn inlines(&mut self, old: &[Inline], new: &[Inline]) -> Vec<Inline> {
        let mut pair = |a: &Inline, b: &Inline, _: bool| same_inline_shape(a, b);
        let steps = absorb_spaces(align(old, new, &mut pair, &mut self.budget));
        let mut out = Vec::with_capacity(new.len());
        let mut deleted: Vec<Inline> = Vec::new();
        let mut inserted: Vec<Inline> = Vec::new();
        for step in steps {
            if !self.budget.spend(1) && self.budget.stopped {
                break;
            }
            match step {
                Step::Old(inline) => deleted.push(inline.clone()),
                Step::New(inline) => inserted.push(inline.clone()),
                Step::Same(inline) => {
                    self.flush(&mut deleted, &mut inserted, &mut out);
                    out.push(inline.clone());
                }
                Step::Pair(a, b) => {
                    self.flush(&mut deleted, &mut inserted, &mut out);
                    out.push(self.changed_inline(a, b));
                }
            }
        }
        self.flush(&mut deleted, &mut inserted, &mut out);
        out
    }

    /// Writes one deletion span and one insertion span for a changed run.
    fn flush(
        &mut self,
        deleted: &mut Vec<Inline>,
        inserted: &mut Vec<Inline>,
        out: &mut Vec<Inline>,
    ) {
        if !deleted.is_empty() {
            self.changes += 1;
            self.words_removed += word_count(deleted.as_slice());
            out.push(Inline::span(
                self.mark(DELETION_CLASS),
                std::mem::take(deleted),
            ));
        }
        if !inserted.is_empty() {
            self.changes += 1;
            self.words_added += word_count(inserted.as_slice());
            out.push(Inline::span(
                self.mark(INSERTION_CLASS),
                std::mem::take(inserted),
            ));
        }
    }

    /// Compares the content of two inline containers of the same shape.
    fn changed_inline(&mut self, old: &Inline, new: &Inline) -> Inline {
        let content = self.inlines(inline_children(old), inline_children(new));
        match new {
            Inline::Emph(_) => Inline::Emph(content),
            Inline::Underline(_) => Inline::Underline(content),
            Inline::Strong(_) => Inline::Strong(content),
            Inline::Strikeout(_) => Inline::Strikeout(content),
            Inline::Superscript(_) => Inline::Superscript(content),
            Inline::Subscript(_) => Inline::Subscript(content),
            Inline::SmallCaps(_) => Inline::SmallCaps(content),
            Inline::Quoted(quote, _) => Inline::Quoted(*quote, content),
            Inline::Span(b) => Inline::span(b.0.clone(), content),
            Inline::Link(b) => Inline::link(b.0.clone(), content, b.2.clone()),
            _ => new.clone(),
        }
    }
}

fn cell_without_content(cell: &Cell) -> Cell {
    Cell {
        attr: cell.attr.clone(),
        align: cell.align,
        row_span: cell.row_span,
        col_span: cell.col_span,
        content: Vec::new(),
    }
}

fn same_table_shape(a: &Table, b: &Table) -> bool {
    a.col_specs.len() == b.col_specs.len() && a.bodies.len() == b.bodies.len()
}

fn inline_children(inline: &Inline) -> &[Inline] {
    match inline {
        Inline::Emph(c)
        | Inline::Underline(c)
        | Inline::Strong(c)
        | Inline::Strikeout(c)
        | Inline::Superscript(c)
        | Inline::Subscript(c)
        | Inline::SmallCaps(c)
        | Inline::Quoted(_, c) => c,
        Inline::Span(b) => &b.1,
        Inline::Link(b) => &b.1,
        _ => &[],
    }
}

/// Returns `true` for two containers whose content the diff can compare:
/// the same formatting, or the same attributes and target.
fn same_inline_shape(a: &Inline, b: &Inline) -> bool {
    match (a, b) {
        (Inline::Emph(_), Inline::Emph(_))
        | (Inline::Underline(_), Inline::Underline(_))
        | (Inline::Strong(_), Inline::Strong(_))
        | (Inline::Strikeout(_), Inline::Strikeout(_))
        | (Inline::Superscript(_), Inline::Superscript(_))
        | (Inline::Subscript(_), Inline::Subscript(_))
        | (Inline::SmallCaps(_), Inline::SmallCaps(_)) => true,
        (Inline::Quoted(q1, _), Inline::Quoted(q2, _)) => q1 == q2,
        (Inline::Span(a), Inline::Span(b)) => a.0 == b.0,
        (Inline::Link(a), Inline::Link(b)) => a.0 == b.0 && a.2 == b.2,
        _ => false,
    }
}

/// Moves a run of unchanged spaces between two changes into the changes, so
/// that `a b` to `x y` gives one deletion and one insertion, not two of each.
fn absorb_spaces<'a>(steps: Vec<Step<'a, Inline>>) -> Vec<Step<'a, Inline>> {
    let is_change = |step: &Step<'_, Inline>| matches!(step, Step::Old(_) | Step::New(_));
    let is_space =
        |step: &Step<'_, Inline>| matches!(step, Step::Same(Inline::Space | Inline::SoftBreak));
    let mut out = Vec::with_capacity(steps.len());
    let mut i = 0;
    while i < steps.len() {
        if !is_space(&steps[i]) {
            out.push(steps[i]);
            i += 1;
            continue;
        }
        let start = i;
        while i < steps.len() && is_space(&steps[i]) {
            i += 1;
        }
        let absorb =
            start > 0 && i < steps.len() && is_change(&steps[start - 1]) && is_change(&steps[i]);
        for step in &steps[start..i] {
            match (*step, absorb) {
                (Step::Same(space), true) => out.extend([Step::Old(space), Step::New(space)]),
                (other, _) => out.push(other),
            }
        }
    }
    out
}

// ---------------------------------------------------------------------------
// CriticMarkup text

/// Writes a diff document as plain text with CriticMarkup marks.
///
/// An insertion is `{++text++}`, a deletion is `{--text--}`, and a deletion
/// directly before an insertion is `{~~old~>new~~}`. The text form of the
/// blocks is simple: `#` before a heading, `- ` or `1. ` before a list item,
/// `> ` before a quoted line, code in a fence and a pipe table (`| a | b |`
/// rows, with the separator row after the header).
/// Use the result to inspect or test a diff. It is not the output of a
/// Markdown writer.
pub fn render_criticmarkup_diff(diff: &Pandoc) -> String {
    blocks_text(&diff.blocks)
}

fn change_class(attr: &Attr) -> Option<bool> {
    if attr.has_class(INSERTION_CLASS) {
        Some(true)
    } else if attr.has_class(DELETION_CLASS) {
        Some(false)
    } else {
        None
    }
}

fn blocks_text(blocks: &[Block]) -> String {
    let parts: Vec<String> = blocks.iter().map(block_text).collect();
    parts.join("\n\n")
}

fn prefix_lines(text: &str, first: &str, rest: &str) -> String {
    let mut out = String::new();
    for (index, line) in text.split('\n').enumerate() {
        if index > 0 {
            out.push('\n');
        }
        let prefix = if index == 0 { first } else { rest };
        if line.is_empty() {
            out.push_str(prefix.trim_end());
        } else {
            out.push_str(prefix);
            out.push_str(line);
        }
    }
    out
}

fn block_text(block: &Block) -> String {
    match block {
        Block::Plain(inlines) | Block::Para(inlines) => inlines_text(inlines),
        Block::Header(b) => {
            let (level, _, inlines) = &**b;
            let marks = "#".repeat(usize::try_from(*level).unwrap_or(1).max(1));
            format!("{marks} {}", inlines_text(inlines))
        }
        Block::LineBlock(lines) => {
            let lines: Vec<String> = lines.iter().map(|line| inlines_text(line)).collect();
            lines.join("\n")
        }
        Block::CodeBlock(b) => format!("```\n{}\n```", b.1),
        Block::RawBlock(b) => b.1.to_string(),
        Block::BlockQuote(blocks) => prefix_lines(&blocks_text(blocks), "> ", "> "),
        Block::BulletList(items) => {
            let items: Vec<String> = items
                .iter()
                .map(|item| prefix_lines(&blocks_text(item), "- ", "  "))
                .collect();
            items.join("\n")
        }
        Block::OrderedList(b) => {
            let (attrs, items) = &**b;
            let items: Vec<String> = items
                .iter()
                .zip(attrs.start..)
                .map(|(item, number)| {
                    let first = format!("{number}. ");
                    let rest = " ".repeat(first.len());
                    prefix_lines(&blocks_text(item), &first, &rest)
                })
                .collect();
            items.join("\n")
        }
        Block::DefinitionList(items) => {
            let items: Vec<String> = items
                .iter()
                .map(|(term, definitions)| {
                    let mut text = inlines_text(term);
                    for definition in definitions {
                        text.push('\n');
                        text.push_str(&prefix_lines(&blocks_text(definition), ": ", "  "));
                    }
                    text
                })
                .collect();
            items.join("\n\n")
        }
        Block::HorizontalRule => "---".into(),
        Block::Table(table) => table_text(table),
        Block::Figure(b) => blocks_text(&b.2),
        Block::Div(b) => {
            let (attr, blocks) = &**b;
            match change_class(attr) {
                Some(added) => {
                    let parts: Vec<String> = blocks
                        .iter()
                        .map(|block| wrap(&block_text(block), added))
                        .collect();
                    parts.join("\n\n")
                }
                None => blocks_text(blocks),
            }
        }
    }
}

fn wrap(text: &str, added: bool) -> String {
    if added {
        format!("{{++{text}++}}")
    } else {
        format!("{{--{text}--}}")
    }
}

fn table_text(table: &Table) -> String {
    let body_rows = table
        .bodies
        .iter()
        .flat_map(|body| body.head.iter().chain(&body.body))
        .chain(&table.foot.rows);
    let row_text = |row: &Row| {
        let cells: Vec<String> = row
            .cells
            .iter()
            .map(|cell| {
                blocks_text(&cell.content)
                    .replace("\n\n", " ")
                    .replace('\n', " ")
            })
            .collect();
        format!("| {} |", cells.join(" | "))
    };
    let columns = table
        .col_specs
        .len()
        .max(
            table
                .head
                .rows
                .iter()
                .chain(body_rows.clone())
                .map(|row| row.cells.len())
                .max()
                .unwrap_or(0),
        )
        .max(1);
    let mut lines: Vec<String> = table.head.rows.iter().map(row_text).collect();
    // A pipe table needs a header row and a separator row. A table without
    // a header gets an empty header row.
    if lines.is_empty() {
        lines.push(format!("|{}", "   |".repeat(columns)));
    }
    let separator: String = (0..columns)
        .map(
            |index| match table.col_specs.get(index).map(|spec| &spec.align) {
                Some(Alignment::AlignLeft) => ":---|",
                Some(Alignment::AlignRight) => "---:|",
                Some(Alignment::AlignCenter) => ":---:|",
                _ => "---|",
            },
        )
        .collect();
    lines.push(format!("|{separator}"));
    lines.extend(body_rows.map(row_text));
    if !table.caption.long.is_empty() {
        lines.push(String::new());
        lines.push(format!(
            ": {}",
            blocks_text(&table.caption.long).replace('\n', " ")
        ));
    }
    lines.join("\n")
}

fn inlines_text(inlines: &[Inline]) -> String {
    let mut out = String::new();
    let mut index = 0;
    while index < inlines.len() {
        let inline = &inlines[index];
        index += 1;
        if let Inline::Span(b) = inline
            && change_class(&b.0) == Some(false)
            && let Some(Inline::Span(next_b)) = inlines.get(index)
            && change_class(&next_b.0) == Some(true)
        {
            index += 1;
            let _ = write!(
                out,
                "{{~~{}~>{}~~}}",
                inlines_text(&b.1),
                inlines_text(&next_b.1)
            );
            continue;
        }
        out.push_str(&inline_text(inline));
    }
    out
}

fn inline_text(inline: &Inline) -> String {
    match inline {
        Inline::Str(text) => text.to_string(),
        Inline::Space | Inline::SoftBreak => " ".into(),
        Inline::LineBreak => "\n".into(),
        Inline::Code(b) => format!("`{}`", b.1),
        Inline::Math(_, text) => format!("${text}$"),
        Inline::RawInline(b) => b.1.to_string(),
        Inline::Emph(content) => format!("_{}_", inlines_text(content)),
        Inline::Strong(content) => format!("**{}**", inlines_text(content)),
        Inline::Strikeout(content) => format!("~~{}~~", inlines_text(content)),
        Inline::Superscript(content) => format!("^{}^", inlines_text(content)),
        Inline::Subscript(content) => format!("~{}~", inlines_text(content)),
        Inline::Underline(content) | Inline::SmallCaps(content) => inlines_text(content),
        Inline::Cite(b) => inlines_text(&b.1),
        Inline::Quoted(QuoteType::DoubleQuote, content) => {
            format!("\"{}\"", inlines_text(content))
        }
        Inline::Quoted(QuoteType::SingleQuote, content) => format!("'{}'", inlines_text(content)),
        Inline::Link(b) => format!("[{}]({})", inlines_text(&b.1), b.2.url),
        Inline::Image(b) => format!("![{}]({})", inlines_text(&b.1), b.2.url),
        Inline::Note(blocks) => format!("^[{}]", blocks_text(blocks)),
        Inline::Span(b) => match change_class(&b.0) {
            Some(added) => wrap(&inlines_text(&b.1), added),
            None => inlines_text(&b.1),
        },
    }
}

#[cfg(test)]
mod tests;

use std::cmp::Reverse;
use std::collections::BTreeMap;
use std::ops::Add;

use weavon_core::BlockHash;

use crate::model::{SceneDoc, SceneNode, TreeBlock};

/// One item of the draw order that [`link`] returns.
#[derive(Debug, Clone, PartialEq)]
pub enum Placement<'a> {
    /// Draw tree block `block` with the format of these source nodes. The
    /// block is unchanged.
    Styled {
        /// The index of the top-level tree block.
        block: usize,
        /// The nodes of the span in source order, with each body node between
        /// them that has no [`crate::BlockRef`].
        nodes: Vec<&'a SceneNode>,
    },
    /// Draw tree block `block`, which a filter changed or added, with the
    /// format of the span whose place it takes.
    Replaced {
        /// The index of the top-level tree block.
        block: usize,
        /// The nodes of the span, as in [`Placement::Styled`].
        nodes: Vec<&'a SceneNode>,
    },
    /// Draw tree block `block` with the default format.
    Default {
        /// The index of the top-level tree block.
        block: usize,
    },
    /// Draw a body node that is not in the tree, in its source place.
    Loose(&'a SceneNode),
}

/// Links the body nodes of `scene` to the top-level blocks of the tree.
///
/// `tree` holds each top-level block after the filters ran. The result is
/// the draw order. Each tree index occurs once, in increasing order. When
/// `scene` is `None`, for example for a Markdown source, each block gets
/// [`Placement::Default`].
///
/// Body nodes with one [`crate::BlockRef`] make one span. The blocks of
/// [`SceneDoc::blocks`] align with the tree blocks by hash. The alignment is
/// a longest common subsequence. Among the longest, it has the smallest sum
/// of `|tree index - ordinal|`, then the largest sum of ordinals, then the
/// smallest sum of tree indices. A matched block is [`Placement::Styled`]
/// with all nodes of its span.
///
/// Unmatched blocks pair inside each gap between two matched blocks. The
/// last unmatched tree block of a gap pairs with the last unmatched source
/// block, the one before with the one before, and extra tree blocks pair
/// with the first source block. A pair with a span of the same kind is
/// [`Placement::Replaced`], else the tree block is [`Placement::Default`].
/// A span that is in no such pair is not drawn. A body node with no [`crate::BlockRef`] outside a span is
/// [`Placement::Loose`] and stays between its neighbours.
pub fn link<'a>(scene: Option<&'a SceneDoc>, tree: &[TreeBlock]) -> Vec<Placement<'a>> {
    let Some(scene) = scene else {
        return (0..tree.len())
            .map(|block| Placement::Default { block })
            .collect();
    };
    let source = scene.blocks();
    let (items, spans) = group(scene);
    let pairs = lcs(&hashes(source), &hashes(tree));
    let mut source_match = vec![None; source.len()];
    let mut tree_match = vec![None; tree.len()];
    for &(ordinal, block) in &pairs {
        source_match[ordinal] = Some(block);
        tree_match[block] = Some(ordinal);
    }

    let mut span_at = vec![None; source.len()];
    for (index, span) in spans.iter().enumerate() {
        span_at[span.ordinal] = Some(index);
    }
    let gap_sources = unmatched_by_gap(&source_match, pairs.len());
    let gap_blocks = unmatched_by_gap(&tree_match, pairs.len());

    let mut format: Vec<Format> = tree_match
        .iter()
        .map(
            |ordinal| match ordinal.and_then(|ordinal| span_at[ordinal]) {
                Some(span) => Format::Styled(span),
                None => Format::Default,
            },
        )
        .collect();
    let mut last_block_of = vec![None; spans.len()];
    for (gap_sources, gap_blocks) in gap_sources.iter().zip(&gap_blocks) {
        if gap_sources.is_empty() {
            continue;
        }
        let extra = gap_blocks.len().saturating_sub(gap_sources.len());
        let skip = gap_sources.len().saturating_sub(gap_blocks.len());
        for (j, &block) in gap_blocks.iter().enumerate() {
            let ordinal = gap_sources[(j + skip).saturating_sub(extra)];
            let Some(span) = span_at[ordinal] else {
                continue;
            };
            if source[ordinal].same_kind(&tree[block]) {
                format[block] = Format::Replaced(span);
            }
            last_block_of[span] = Some(block);
        }
    }

    let mut out = Vec::with_capacity(items.len() + tree.len());
    let mut next = 0;
    let mut draw_to = |end: usize, out: &mut Vec<Placement<'a>>| {
        for (block, format) in format.iter().enumerate().take(end).skip(next) {
            out.push(match *format {
                Format::Styled(span) => Placement::Styled {
                    block,
                    nodes: spans[span].nodes.clone(),
                },
                Format::Replaced(span) => Placement::Replaced {
                    block,
                    nodes: spans[span].nodes.clone(),
                },
                Format::Default => Placement::Default { block },
            });
        }
        next = next.max(end);
    };
    for item in items {
        match item {
            Item::Loose(node) => out.push(Placement::Loose(node)),
            Item::Span(span) => {
                let last = source_match[spans[span].ordinal].or(last_block_of[span]);
                if let Some(block) = last {
                    draw_to(block + 1, &mut out);
                }
            }
        }
    }
    draw_to(tree.len(), &mut out);
    out
}

#[derive(Clone, Copy)]
enum Format {
    Styled(usize),
    Replaced(usize),
    Default,
}

enum Item<'a> {
    Span(usize),
    Loose(&'a SceneNode),
}

struct Span<'a> {
    ordinal: usize,
    nodes: Vec<&'a SceneNode>,
}

fn group(scene: &SceneDoc) -> (Vec<Item<'_>>, Vec<Span<'_>>) {
    let mut items = Vec::new();
    let mut spans: Vec<Span<'_>> = Vec::new();
    let mut pending: Vec<&SceneNode> = Vec::new();
    for body in scene.sections().iter().flat_map(|section| &section.nodes) {
        let Some(block) = body.block else {
            pending.push(&body.node);
            continue;
        };
        let ordinal = block.ordinal as usize;
        match (items.last(), spans.last_mut()) {
            (Some(Item::Span(_)), Some(open)) if open.ordinal == ordinal => {
                open.nodes.append(&mut pending);
                open.nodes.push(&body.node);
            }
            _ => {
                items.extend(pending.drain(..).map(Item::Loose));
                items.push(Item::Span(spans.len()));
                spans.push(Span {
                    ordinal,
                    nodes: vec![&body.node],
                });
            }
        }
    }
    items.extend(pending.into_iter().map(Item::Loose));
    (items, spans)
}

fn hashes(blocks: &[TreeBlock]) -> Vec<BlockHash> {
    blocks.iter().map(TreeBlock::hash).collect()
}

/// The indices of the unmatched entries, grouped by the gap between two
/// matched entries that holds them.
fn unmatched_by_gap(matched: &[Option<usize>], pairs: usize) -> Vec<Vec<usize>> {
    let mut gaps = vec![Vec::new(); pairs + 1];
    let mut gap = 0;
    for (index, entry) in matched.iter().enumerate() {
        match entry {
            Some(_) => gap += 1,
            None => gaps[gap].push(index),
        }
    }
    gaps
}

/// The order of alignments: more pairs, then less displacement, then larger
/// ordinals, then smaller tree indices. Each part is a sum over the pairs, so
/// Hirschberg's split finds the best alignment exactly.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
struct Score {
    pairs: i64,
    closeness: i64,
    ordinals: i64,
    early_tree: i64,
}

impl Add for Score {
    type Output = Self;

    fn add(self, other: Self) -> Self {
        Self {
            pairs: self.pairs + other.pairs,
            closeness: self.closeness + other.closeness,
            ordinals: self.ordinals + other.ordinals,
            early_tree: self.early_tree + other.early_tree,
        }
    }
}

fn pair_score(ordinal: usize, block: usize) -> Score {
    Score {
        pairs: 1,
        closeness: -(ordinal.abs_diff(block) as i64),
        ordinals: ordinal as i64,
        early_tree: -(block as i64),
    }
}

fn lcs(source: &[BlockHash], tree: &[BlockHash]) -> Vec<(usize, usize)> {
    let prefix = source.iter().zip(tree).take_while(|(x, y)| x == y).count();
    let mut pairs: Vec<(usize, usize)> = (0..prefix).map(|i| (i, i)).collect();
    let (a, b) = (&source[prefix..], &tree[prefix..]);
    let mut counts: BTreeMap<[u8; 32], [usize; 2]> = BTreeMap::new();
    for hash in a {
        counts.entry(hash.0).or_default()[0] += 1;
    }
    for hash in b {
        counts.entry(hash.0).or_default()[1] += 1;
    }
    let (mut n, mut m) = (a.len(), b.len());
    while n > 0
        && m > 0
        && a[n - 1] == b[m - 1]
        && (n == m || counts.get(&a[n - 1].0) == Some(&[1, 1]))
    {
        if let Some(count) = counts.get_mut(&a[n - 1].0) {
            count[0] -= 1;
            count[1] -= 1;
        }
        n -= 1;
        m -= 1;
    }
    align(&a[..n], &b[..m], prefix, prefix, &mut pairs);
    pairs.extend((0..a.len() - n).map(|i| (prefix + n + i, prefix + m + i)));
    pairs
}

fn align(a: &[BlockHash], b: &[BlockHash], a0: usize, b0: usize, out: &mut Vec<(usize, usize)>) {
    let prefix = if a0 == b0 {
        a.iter().zip(b).take_while(|(x, y)| x == y).count()
    } else {
        0
    };
    out.extend((0..prefix).map(|i| (a0 + i, b0 + i)));
    let (a, b, a0, b0) = (&a[prefix..], &b[prefix..], a0 + prefix, b0 + prefix);
    let suffix = if a0 + a.len() == b0 + b.len() {
        a.iter()
            .rev()
            .zip(b.iter().rev())
            .take_while(|(x, y)| x == y)
            .count()
    } else {
        0
    };
    let (am, bm) = (&a[..a.len() - suffix], &b[..b.len() - suffix]);

    if let [only] = am {
        let best = (0..bm.len())
            .filter(|&j| bm[j] == *only)
            .max_by_key(|&j| pair_score(a0, b0 + j));
        out.extend(best.map(|j| (a0, b0 + j)));
    } else if !am.is_empty() && !bm.is_empty() {
        let mid = am.len() / 2;
        let front = score_row(indexed(&am[..mid], a0), indexed(bm, b0));
        let back = score_row(indexed(&am[mid..], a0 + mid).rev(), indexed(bm, b0).rev());
        let split = (0..=bm.len())
            .max_by_key(|&k| (front[k] + back[bm.len() - k], Reverse(k)))
            .unwrap_or(0);
        align(&am[..mid], &bm[..split], a0, b0, out);
        align(&am[mid..], &bm[split..], a0 + mid, b0 + split, out);
    }

    let (a0, b0) = (a0 + am.len(), b0 + bm.len());
    out.extend((0..suffix).map(|i| (a0 + i, b0 + i)));
}

fn indexed(
    slice: &[BlockHash],
    base: usize,
) -> impl DoubleEndedIterator<Item = (usize, &BlockHash)> + Clone {
    slice
        .iter()
        .enumerate()
        .map(move |(i, hash)| (base + i, hash))
}

/// `row[j]` is the best score of all of `a` against the first `j` items of
/// `b`, in iteration order. Each item carries its absolute index.
fn score_row<'h>(
    a: impl Iterator<Item = (usize, &'h BlockHash)>,
    b: impl Iterator<Item = (usize, &'h BlockHash)> + Clone,
) -> Vec<Score> {
    let mut row = vec![Score::default(); b.clone().count() + 1];
    for (ordinal, x) in a {
        let mut diagonal = Score::default();
        for (j, (block, y)) in b.clone().enumerate() {
            let up = row[j + 1];
            let mut best = up.max(row[j]);
            if x == y {
                best = best.max(diagonal + pair_score(ordinal, block));
            }
            row[j + 1] = best;
            diagonal = up;
        }
    }
    row
}

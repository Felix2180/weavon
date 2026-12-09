use weavon_core::BlockHash;

use crate::model::{BlockRef, SceneDoc, SceneNode};

/// One item of the draw order that [`link`] returns.
#[derive(Debug, Clone, PartialEq)]
pub enum Placement<'a> {
    /// Draw tree block `block` with the format of these source nodes.
    Styled {
        /// The index of the top-level tree block.
        block: usize,
        /// The nodes of the span in source order, with the `None` nodes that
        /// are between them in the source.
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
/// `tree` holds the [`weavon_core::hash_block`] value of each top-level block
/// after the filters ran. The result is the draw order. Each tree index
/// occurs once, in increasing order. `None` is a source with no scene, for
/// example Markdown, so each block gets [`Placement::Default`].
///
/// Body nodes with one [`BlockRef`] make one span. The source block hashes
/// of [`SceneDoc::blocks`] align with the tree hashes by longest common
/// subsequence. Unchanged blocks at the start and at the end match one to one
/// first, so with no filter each span matches the block at its ordinal. A
/// matched block uses all nodes of its span. An unmatched span is not drawn,
/// and the next unmatched tree block takes its place. A `None` node outside a
/// span stays between its neighbours.
pub fn link<'a>(scene: Option<&'a SceneDoc>, tree: &[BlockHash]) -> Vec<Placement<'a>> {
    let (items, source) = scene.map_or((Vec::new(), &[][..]), |scene| {
        (group(scene), scene.blocks())
    });
    let mut source_match = vec![None; source.len()];
    let mut tree_matched = vec![false; tree.len()];
    for (ordinal, block) in lcs(source, tree) {
        source_match[ordinal] = Some(block);
        tree_matched[block] = true;
    }

    let mut out = Vec::with_capacity(items.len() + tree.len());
    let mut next = 0;
    for item in items {
        match item {
            Item::Loose(node) => out.push(Placement::Loose(node)),
            Item::Span(source_block, nodes) => match source_match[source_block.ordinal as usize] {
                Some(block) => {
                    out.extend((next..block).map(|block| Placement::Default { block }));
                    out.push(Placement::Styled { block, nodes });
                    next = block + 1;
                }
                None if tree_matched.get(next) == Some(&false) => {
                    out.push(Placement::Default { block: next });
                    next += 1;
                }
                None => {}
            },
        }
    }
    out.extend((next..tree.len()).map(|block| Placement::Default { block }));
    out
}

enum Item<'a> {
    Span(BlockRef, Vec<&'a SceneNode>),
    Loose(&'a SceneNode),
}

fn group(scene: &SceneDoc) -> Vec<Item<'_>> {
    let mut items = Vec::new();
    let mut pending: Vec<&SceneNode> = Vec::new();
    for body in scene.sections().iter().flat_map(|section| &section.nodes) {
        let Some(block) = body.block else {
            pending.push(&body.node);
            continue;
        };
        match items.last_mut() {
            Some(Item::Span(open, nodes)) if *open == block => {
                nodes.append(&mut pending);
                nodes.push(&body.node);
            }
            _ => {
                items.extend(pending.drain(..).map(Item::Loose));
                items.push(Item::Span(block, vec![&body.node]));
            }
        }
    }
    items.extend(pending.into_iter().map(Item::Loose));
    items
}

/// Returns the matched index pairs `(a, b)` of one longest common
/// subsequence, in increasing order. Memory is linear in the input length.
fn lcs(a: &[BlockHash], b: &[BlockHash]) -> Vec<(usize, usize)> {
    let mut pairs = Vec::new();
    align(a, b, 0, 0, &mut pairs);
    pairs
}

fn align(a: &[BlockHash], b: &[BlockHash], a0: usize, b0: usize, out: &mut Vec<(usize, usize)>) {
    let prefix = a.iter().zip(b).take_while(|(x, y)| x == y).count();
    out.extend((0..prefix).map(|i| (a0 + i, b0 + i)));
    let (a, b) = (&a[prefix..], &b[prefix..]);
    let suffix = a
        .iter()
        .rev()
        .zip(b.iter().rev())
        .take_while(|(x, y)| x == y)
        .count();
    let (am, bm) = (&a[..a.len() - suffix], &b[..b.len() - suffix]);
    let (a0, b0) = (a0 + prefix, b0 + prefix);

    if let [only] = am {
        if let Some(j) = bm.iter().position(|h| h == only) {
            out.push((a0, b0 + j));
        }
    } else if !am.is_empty() && !bm.is_empty() {
        let mid = am.len() / 2;
        let front = lcs_row(am[..mid].iter(), bm.iter());
        let back = lcs_row(am[mid..].iter().rev(), bm.iter().rev());
        let split = (0..=bm.len())
            .max_by_key(|&k| (front[k] + back[bm.len() - k], std::cmp::Reverse(k)))
            .unwrap_or(0);
        align(&am[..mid], &bm[..split], a0, b0, out);
        align(&am[mid..], &bm[split..], a0 + mid, b0 + split, out);
    }

    let (a0, b0) = (a0 + am.len(), b0 + bm.len());
    out.extend((0..suffix).map(|i| (a0 + i, b0 + i)));
}

/// `row[j]` is the LCS length of all of `a` and the first `j` items of `b`.
fn lcs_row<'h>(
    a: impl Iterator<Item = &'h BlockHash>,
    b: impl Iterator<Item = &'h BlockHash> + Clone,
) -> Vec<usize> {
    let mut row = vec![0; b.clone().count() + 1];
    for x in a {
        let mut diagonal = 0;
        for (j, y) in b.clone().enumerate() {
            let up = row[j + 1];
            row[j + 1] = if x == y { diagonal + 1 } else { up.max(row[j]) };
            diagonal = up;
        }
    }
    row
}

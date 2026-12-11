//! The graph model and the layered layout that Mermaid flowcharts,
//! Graphviz DOT and D2 share.
//!
//! The layout has five steps:
//!
//! 1. A depth-first search in node order marks the back edges, so a cycle
//!    cannot cause an endless loop. The ranking reverses each back edge.
//! 2. Each node gets the length of the longest path to it as its rank.
//! 3. An edge that spans more than one rank gets one virtual point on each
//!    rank between its ends.
//! 4. Sweeps down and up order each rank by the barycenter (the mean
//!    position) of the neighbours. Members of one group stay together.
//! 5. The ranks become rows (`TB`, `BT`) or columns (`LR`, `RL`), and each
//!    edge becomes a straight line or a polyline through its virtual points.

use std::collections::HashMap;
use weavon_ast::SortCold as _;

use super::svg::{
    Anchor, GROUP_FILL, LINE_HEIGHT, Marker, NODE_FILL, Stroke, Svg, label_lines, label_size,
};

/// The direction of the ranks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum Direction {
    /// Top to bottom.
    #[default]
    TopBottom,
    /// Bottom to top.
    BottomTop,
    /// Left to right.
    LeftRight,
    /// Right to left.
    RightLeft,
}

impl Direction {
    /// Reads `TD`, `TB`, `BT`, `LR` or `RL` (any case).
    pub(crate) fn parse(text: &str) -> Option<Direction> {
        Some(match text.to_ascii_uppercase().as_str() {
            "TD" | "TB" => Direction::TopBottom,
            "BT" => Direction::BottomTop,
            "LR" => Direction::LeftRight,
            "RL" => Direction::RightLeft,
            _ => return None,
        })
    }

    fn horizontal(self) -> bool {
        matches!(self, Direction::LeftRight | Direction::RightLeft)
    }
}

/// The outline of a node.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum Shape {
    #[default]
    Box,
    Rounded,
    Stadium,
    Diamond,
    Circle,
    Ellipse,
    Database,
    /// Text with no outline.
    Plain,
}

#[derive(Debug, Clone)]
pub(crate) struct Node {
    pub(crate) label: String,
    pub(crate) shape: Shape,
}

#[derive(Debug, Clone)]
pub(crate) struct Edge {
    pub(crate) from: usize,
    pub(crate) to: usize,
    pub(crate) label: Option<String>,
    pub(crate) stroke: Stroke,
    /// An arrowhead at the target.
    pub(crate) head: bool,
    /// An arrowhead at the source.
    pub(crate) tail: bool,
}

#[derive(Debug, Clone)]
pub(crate) struct Group {
    pub(crate) title: String,
    pub(crate) members: Vec<usize>,
    /// The nesting depth: 0 for a group at the top level.
    pub(crate) depth: usize,
}

/// The largest number of groups (or sequence frames) of one diagram.
pub(crate) const MAX_GROUPS: usize = 64;
/// The largest nesting depth of groups (or sequence frames).
pub(crate) const MAX_GROUP_DEPTH: usize = 16;
/// The largest number of characters of one label.
const MAX_LABEL_CHARS: usize = 512;
/// The largest number of lines of one label.
const MAX_LABEL_LINES: usize = 16;
/// The largest number of virtual points for each permitted edge.
const VIRTUAL_POINTS_PER_EDGE: usize = 16;

/// The size limits of one diagram.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Limits {
    /// The largest number of nodes (or participants).
    pub(crate) max_nodes: usize,
    /// The largest number of edges (or sequence events).
    pub(crate) max_edges: usize,
}

impl Limits {
    pub(crate) fn new(max_nodes: usize, max_edges: usize) -> Limits {
        Limits {
            max_nodes,
            max_edges,
        }
    }
}

/// Returns an error for a label with more than 512 characters or more
/// than 16 lines.
pub(crate) fn check_label(label: &str) -> crate::StrResult<()> {
    if label.chars().count() > MAX_LABEL_CHARS {
        return Err(format!(
            "a label has more than {MAX_LABEL_CHARS} characters (the label limit)"
        )
        .into());
    }
    if label_lines(label).len() > MAX_LABEL_LINES {
        return Err(
            format!("a label has more than {MAX_LABEL_LINES} lines (the label limit)").into(),
        );
    }
    Ok(())
}

/// Returns a group or frame title on one line: each run of white space,
/// also a new line, becomes one space.
pub(crate) fn one_line(title: &str) -> String {
    title.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// A graph with limits on its size.
#[derive(Debug, Clone)]
pub(crate) struct Graph {
    pub(crate) direction: Direction,
    pub(crate) nodes: Vec<Node>,
    ids: HashMap<String, usize>,
    pub(crate) edges: Vec<Edge>,
    pub(crate) groups: Vec<Group>,
    limits: Limits,
    /// The default shape of a new node.
    pub(crate) default_shape: Shape,
}

impl Graph {
    pub(crate) fn new(limits: Limits) -> Graph {
        Graph {
            direction: Direction::default(),
            nodes: Vec::new(),
            ids: HashMap::new(),
            edges: Vec::new(),
            groups: Vec::new(),
            limits,
            default_shape: Shape::Box,
        }
    }

    /// Returns the node with the identifier, and makes it when it is new.
    /// A new node gets the identifier as its label.
    pub(crate) fn node(&mut self, id: &str) -> crate::StrResult<usize> {
        if let Some(&index) = self.ids.get(id) {
            return Ok(index);
        }
        if self.nodes.len() >= self.limits.max_nodes {
            return Err(format!(
                "the diagram has more than {} nodes (the node limit)",
                self.limits.max_nodes
            )
            .into());
        }
        let index = self.nodes.len();
        self.nodes.push(Node {
            label: id.to_owned(),
            shape: self.default_shape,
        });
        self.ids.insert(id.to_owned(), index);
        Ok(index)
    }

    /// Returns the identifier of a node.
    pub(crate) fn id_of(&self, node: usize) -> Option<&str> {
        self.ids
            .iter()
            .find(|(_, index)| **index == node)
            .map(|(id, _)| id.as_str())
    }

    /// Returns the node with the identifier, if it exists.
    pub(crate) fn find(&self, id: &str) -> Option<usize> {
        self.ids.get(id).copied()
    }

    /// Adds an edge.
    pub(crate) fn edge(&mut self, edge: Edge) -> crate::StrResult<()> {
        if self.edges.len() >= self.limits.max_edges {
            return Err(format!(
                "the diagram has more than {} edges (the edge limit)",
                self.limits.max_edges
            )
            .into());
        }
        self.edges.push(edge);
        Ok(())
    }

    /// Adds a group and returns its index. A diagram has at most 64
    /// groups, nested at most 16 deep.
    pub(crate) fn group(&mut self, title: String, depth: usize) -> crate::StrResult<usize> {
        if self.groups.len() >= MAX_GROUPS {
            return Err(
                format!("the diagram has more than {MAX_GROUPS} groups (the group limit)").into(),
            );
        }
        if depth >= MAX_GROUP_DEPTH {
            return Err(format!(
                "the groups are nested more than {MAX_GROUP_DEPTH} deep (the group limit)"
            )
            .into());
        }
        self.groups.push(Group {
            title,
            members: Vec::new(),
            depth,
        });
        Ok(self.groups.len() - 1)
    }

    /// Adds a node to each open group when no group holds it yet. A node
    /// stays in the first group that names it.
    pub(crate) fn place_in_groups(&mut self, groups: &[usize], node: usize) {
        if self
            .groups
            .iter()
            .any(|group| group.members.contains(&node))
        {
            return;
        }
        for &group in groups {
            self.add_member(group, node);
        }
    }

    /// Adds a node to a group, once.
    pub(crate) fn add_member(&mut self, group: usize, node: usize) {
        if let Some(group) = self.groups.get_mut(group)
            && !group.members.contains(&node)
        {
            group.members.push(node);
        }
    }
}

/// The space between two ranks.
const RANK_GAP: f64 = 60.0;
/// The space between two nodes in one rank.
const NODE_GAP: f64 = 36.0;
/// The width of a virtual point.
const VIRTUAL_WIDTH: f64 = 12.0;
/// The space between a group border and its members.
const GROUP_PAD: f64 = 14.0;
/// The number of down and up sweeps of the ordering.
const SWEEPS: usize = 4;

/// One item of a rank: a node or a virtual point of an edge.
#[derive(Debug, Clone, Copy)]
struct Item {
    /// The node, or `None` for a virtual point.
    node: Option<usize>,
    /// The size along the rank and across the rank.
    along: f64,
    across: f64,
    /// The group key that keeps group members together.
    group: Option<usize>,
}

/// A size of a node: width and height.
fn node_size(node: &Node) -> (f64, f64) {
    let lines = label_lines(&node.label);
    let (width, height) = label_size(&lines);
    let (width, height) = (width.max(24.0), height.max(LINE_HEIGHT));
    match node.shape {
        Shape::Box | Shape::Rounded | Shape::Plain => (width + 28.0, height + 18.0),
        Shape::Stadium => (width + 40.0, height + 18.0),
        Shape::Database => (width + 28.0, height + 30.0),
        Shape::Diamond => (width * 1.5 + 30.0, height * 1.5 + 28.0),
        Shape::Ellipse => (width * 1.3 + 24.0, height + 24.0),
        Shape::Circle => {
            let side = (width.max(height) + 24.0).max(48.0);
            (side, side)
        }
    }
}

/// Output of the shared Sugiyama layered layout engine.
pub(crate) struct BoxLayout {
    /// Center `(x, y)` of each node.
    pub(crate) node_center: Vec<(f64, f64)>,
    /// Intermediate bend points for each edge (in edge direction from -> to).
    pub(crate) edge_middle: Vec<Vec<(f64, f64)>>,
    /// Bounding box `(x0, y0, x1, y1)` of each group, if non-empty.
    pub(crate) group_boxes: Vec<Option<(f64, f64, f64, f64)>>,
    /// Group indices sorted from outer (depth 0) to inner.
    pub(crate) group_order: Vec<usize>,
    /// Overall bounding box `(min_x, min_y, max_x, max_y)` of nodes and groups.
    pub(crate) bounds: (f64, f64, f64, f64),
}

/// Runs the 5-step layered layout over pre-measured node boxes, edges, and
/// groups. Shared by flowcharts, DOT, D2, ER, Class, and State diagrams.
pub(crate) fn compute_layout(
    direction: Direction,
    sizes: &[(f64, f64)],
    edges: &[(usize, usize)],
    groups: &[Group],
    has_labels: bool,
    limits: Limits,
) -> crate::StrResult<BoxLayout> {
    let count = sizes.len();
    if count == 0 {
        return Ok(BoxLayout {
            node_center: Vec::new(),
            edge_middle: Vec::new(),
            group_boxes: Vec::new(),
            group_order: Vec::new(),
            bounds: (0.0, 0.0, 0.0, 0.0),
        });
    }
    let reversed = mark_back_edges(count, edges);
    let oriented: Vec<(usize, usize)> = edges
        .iter()
        .zip(&reversed)
        .map(|(&(from, to), &backward)| if backward { (to, from) } else { (from, to) })
        .collect();
    let rank = rank_nodes(count, &oriented);
    let ranks = insert_virtual_points(direction, sizes, &oriented, groups, &rank, limits)?;
    let place = order_layers(&ranks.layers, &ranks.chains);
    let grid = assign_coordinates(direction, has_labels, &ranks.layers, &place);
    let node_center: Vec<(f64, f64)> = ranks
        .position
        .iter()
        .map(|&(layer_index, slot)| {
            grid.to_xy(
                grid.centers
                    .get(layer_index)
                    .and_then(|l| l.get(slot))
                    .copied()
                    .unwrap_or((0.0, 0.0)),
            )
        })
        .collect();
    let mut group_order: Vec<usize> = (0..groups.len()).collect();
    group_order.sort_cold_by_key(|&index| groups.get(index).map_or(0, |g| g.depth));
    let group_boxes = group_boxes(groups, &group_order, &node_center, sizes);

    let edge_middle: Vec<Vec<(f64, f64)>> = ranks
        .chains
        .iter()
        .zip(&reversed)
        .map(|(chain, &backward)| {
            let mut middle: Vec<(f64, f64)> = chain
                .iter()
                .skip(1)
                .take(chain.len().saturating_sub(2))
                .filter_map(|&(layer, slot)| grid.centers.get(layer)?.get(slot).copied())
                .map(|point| grid.to_xy(point))
                .collect();
            if backward {
                middle.reverse();
            }
            middle
        })
        .collect();

    let mut overall: Option<(f64, f64, f64, f64)> = None;
    for (&(x, y), &(w, h)) in node_center.iter().zip(sizes) {
        overall = Some(merge(
            overall,
            (x - w / 2.0, y - h / 2.0, x + w / 2.0, y + h / 2.0),
        ));
    }
    for gb in group_boxes.iter().flatten() {
        overall = Some(merge(overall, *gb));
    }

    Ok(BoxLayout {
        node_center,
        edge_middle,
        group_boxes,
        group_order,
        bounds: overall.unwrap_or((0.0, 0.0, 0.0, 0.0)),
    })
}

/// Marks the back edges with an iterative depth-first search, so that the
/// graph without them has no cycle.
fn mark_back_edges(count: usize, edges: &[(usize, usize)]) -> Vec<bool> {
    let mut outgoing: Vec<Vec<usize>> = vec![Vec::new(); count];
    for (index, &(from, to)) in edges.iter().enumerate() {
        if from != to
            && let Some(list) = outgoing.get_mut(from)
        {
            list.push(index);
        }
    }
    let mut reversed = vec![false; edges.len()];
    let mut state = vec![0u8; count]; // 0 new, 1 on the stack, 2 done
    for start in 0..count {
        if state.get(start).copied().unwrap_or(2) != 0 {
            continue;
        }
        let mut stack = vec![(start, 0usize)];
        if let Some(slot) = state.get_mut(start) {
            *slot = 1;
        }
        while let Some(&mut (node, ref mut next)) = stack.last_mut() {
            if let Some(&edge) = outgoing.get(node).and_then(|v| v.get(*next)) {
                *next += 1;
                let target = edges.get(edge).map_or(0, |&(_, t)| t);
                match state.get_mut(target) {
                    Some(slot @ 0) => {
                        *slot = 1;
                        stack.push((target, 0));
                    }
                    Some(1) => {
                        if let Some(slot) = reversed.get_mut(edge) {
                            *slot = true;
                        }
                    }
                    _ => {}
                }
            } else {
                if let Some(slot) = state.get_mut(node) {
                    *slot = 2;
                }
                stack.pop();
            }
        }
    }
    reversed
}

/// Returns the longest path rank of each node in topological order (Kahn,
/// by node index). `oriented` holds each edge with a back edge reversed.
fn rank_nodes(count: usize, oriented: &[(usize, usize)]) -> Vec<usize> {
    let mut indegree = vec![0usize; count];
    let mut forward: Vec<Vec<usize>> = vec![Vec::new(); count];
    for &(from, to) in oriented {
        if from != to {
            if let Some(list) = forward.get_mut(from) {
                list.push(to);
            }
            if let Some(deg) = indegree.get_mut(to) {
                *deg += 1;
            }
        }
    }
    let mut rank = vec![0usize; count];
    let mut ready = Vec::new();
    for (node, &degree) in indegree.iter().enumerate() {
        if degree == 0 {
            ready.push(node);
        }
    }
    while let Some(node) = ready.pop() {
        let next_rank = rank.get(node).copied().unwrap_or(0) + 1;
        for &next in forward.get(node).map(Vec::as_slice).unwrap_or(&[]) {
            if let Some(r) = rank.get_mut(next) {
                *r = (*r).max(next_rank);
            }
            if let Some(deg) = indegree.get_mut(next) {
                *deg -= 1;
                if *deg == 0 {
                    ready.push(next);
                }
            }
        }
    }
    rank
}

/// The ranks of a layout.
struct Ranks {
    /// The items of each rank.
    layers: Vec<Vec<Item>>,
    /// The rank and the slot of each node.
    position: Vec<(usize, usize)>,
    /// The rank and the slot of each point of each edge, from its first end
    /// to its last end.
    chains: Vec<Vec<(usize, usize)>>,
}

/// Puts each node in its rank and adds a virtual point to each rank that a
/// long edge crosses.
fn insert_virtual_points(
    direction: Direction,
    sizes: &[(f64, f64)],
    oriented: &[(usize, usize)],
    groups: &[Group],
    rank: &[usize],
    limits: Limits,
) -> crate::StrResult<Ranks> {
    let count = sizes.len();
    let rank_of = |node: usize| rank.get(node).copied().unwrap_or(0);
    let virtual_points: usize = oriented
        .iter()
        .map(|&(from, to)| rank_of(to).saturating_sub(rank_of(from) + 1))
        .sum();
    let max_virtual = limits.max_edges.saturating_mul(VIRTUAL_POINTS_PER_EDGE);
    if virtual_points > max_virtual {
        return Err(format!(
            "the long edges need more than {max_virtual} bend points (the edge limit)"
        )
        .into());
    }
    let group_of: Vec<Option<usize>> = (0..count)
        .map(|node| {
            groups
                .iter()
                .enumerate()
                .filter(|(_, group)| group.members.contains(&node))
                .max_by_key(|(_, group)| group.depth)
                .map(|(index, _)| index)
        })
        .collect();
    let horizontal = direction.horizontal();
    let rank_count = rank.iter().copied().max().map_or(0, |max| max + 1);
    let mut layers: Vec<Vec<Item>> = vec![Vec::new(); rank_count];
    for (node, ((&(width, height), &rank), &group)) in
        sizes.iter().zip(rank).zip(&group_of).enumerate()
    {
        let (along, across) = if horizontal {
            (height, width)
        } else {
            (width, height)
        };
        if let Some(layer) = layers.get_mut(rank) {
            layer.push(Item {
                node: Some(node),
                along,
                across,
                group,
            });
        }
    }
    let mut chains: Vec<Vec<(usize, usize)>> = Vec::with_capacity(oriented.len());
    let mut position: Vec<(usize, usize)> = vec![(0, 0); count];
    for (layer_index, layer) in layers.iter().enumerate() {
        for (slot, item) in layer.iter().enumerate() {
            if let Some(node) = item.node
                && let Some(pos) = position.get_mut(node)
            {
                *pos = (layer_index, slot);
            }
        }
    }
    for &(from, to) in oriented {
        let mut chain = vec![position.get(from).copied().unwrap_or((0, 0))];
        let shared = match (
            group_of.get(from).copied().flatten(),
            group_of.get(to).copied().flatten(),
        ) {
            (Some(a), Some(b)) if a == b => Some(a),
            _ => None,
        };
        for (layer_index, layer) in layers
            .iter_mut()
            .enumerate()
            .take(rank_of(to))
            .skip(rank_of(from) + 1)
        {
            layer.push(Item {
                node: None,
                along: VIRTUAL_WIDTH,
                across: 0.0,
                group: shared,
            });
            chain.push((layer_index, layer.len() - 1));
        }
        chain.push(position.get(to).copied().unwrap_or((0, 0)));
        chains.push(chain);
    }
    Ok(Ranks {
        layers,
        position,
        chains,
    })
}

/// Orders the items of each rank by the barycenter of their neighbours and
/// returns the place of each item.
fn order_layers(layers: &[Vec<Item>], chains: &[Vec<(usize, usize)>]) -> Vec<Vec<f64>> {
    let mut neighbours_up: Vec<Vec<Vec<usize>>> = layers
        .iter()
        .map(|layer| vec![Vec::new(); layer.len()])
        .collect();
    let mut neighbours_down = neighbours_up.clone();
    for chain in chains {
        for pair in chain.windows(2) {
            let &[(upper_layer, upper), (lower_layer, lower)] = pair else {
                continue;
            };
            if upper_layer + 1 == lower_layer {
                if let Some(list) = neighbours_down
                    .get_mut(upper_layer)
                    .and_then(|l| l.get_mut(upper))
                {
                    list.push(lower);
                }
                if let Some(list) = neighbours_up
                    .get_mut(lower_layer)
                    .and_then(|l| l.get_mut(lower))
                {
                    list.push(upper);
                }
            }
        }
    }
    let mut place: Vec<Vec<f64>> = layers
        .iter()
        .map(|layer| (0..layer.len()).map(|slot| slot as f64).collect())
        .collect();
    for (layer, current) in layers.iter().zip(&mut place) {
        let order: Vec<usize> = (0..layer.len()).collect();
        for (new_place, slot) in group_together(order, layer).into_iter().enumerate() {
            if let Some(value) = current.get_mut(slot) {
                *value = new_place as f64;
            }
        }
    }
    for _ in 0..SWEEPS {
        for layer_index in 1..layers.len() {
            if let Some((left, right)) = place.split_at_mut_checked(layer_index)
                && let (Some(other), Some(current), Some(neigh)) = (
                    left.last(),
                    right.first_mut(),
                    neighbours_up.get(layer_index),
                )
            {
                reorder(layer_index, neigh, other, current, layers);
            }
        }
        for layer_index in (0..layers.len().saturating_sub(1)).rev() {
            if let Some((left, right)) = place.split_at_mut_checked(layer_index + 1)
                && let (Some(current), Some(other), Some(neigh)) = (
                    left.last_mut(),
                    right.first(),
                    neighbours_down.get(layer_index),
                )
            {
                reorder(layer_index, neigh, other, current, layers);
            }
        }
    }
    place
}

/// Orders one rank by the mean place of the neighbours of each item in the
/// next rank, `other`.
fn reorder(
    layer_index: usize,
    neighbours: &[Vec<usize>],
    other: &[f64],
    place: &mut [f64],
    layers: &[Vec<Item>],
) {
    let Some(layer) = layers.get(layer_index) else {
        return;
    };
    let mut keys: Vec<(f64, usize)> = neighbours
        .iter()
        .zip(place.iter())
        .enumerate()
        .map(|(slot, (list, &current))| {
            let key = if list.is_empty() {
                current
            } else {
                list.iter().filter_map(|&n| other.get(n)).sum::<f64>() / list.len() as f64
            };
            (key, slot)
        })
        .collect();
    let p_of = |i: usize| place.get(i).copied().unwrap_or(0.0);
    keys.sort_cold_by(|a, b| a.0.total_cmp(&b.0).then(p_of(a.1).total_cmp(&p_of(b.1))));
    let sorted = group_together(keys.iter().map(|&(_, slot)| slot).collect(), layer);
    for (new_place, slot) in sorted.into_iter().enumerate() {
        if let Some(slot_val) = place.get_mut(slot) {
            *slot_val = new_place as f64;
        }
    }
}

/// The center of each item along and across the ranks.
struct Grid {
    direction: Direction,
    centers: Vec<Vec<(f64, f64)>>,
    /// The size of all ranks together, across the ranks.
    total_across: f64,
}

impl Grid {
    /// Returns the `(x, y)` point of a point along and across the ranks.
    fn to_xy(&self, (along, across): (f64, f64)) -> (f64, f64) {
        let total_across = self.total_across;
        match self.direction {
            Direction::TopBottom => (along, across),
            Direction::BottomTop => (along, total_across - across),
            Direction::LeftRight => (across, along),
            Direction::RightLeft => (total_across - across, along),
        }
    }
}

/// Gives each item its center along and across the ranks.
fn assign_coordinates(
    direction: Direction,
    has_labels: bool,
    layers: &[Vec<Item>],
    place: &[Vec<f64>],
) -> Grid {
    let rank_gap = if has_labels {
        RANK_GAP + 24.0
    } else {
        RANK_GAP
    };
    let mut across_start = Vec::with_capacity(layers.len());
    let mut thickness = Vec::with_capacity(layers.len());
    let mut cursor = 0.0;
    for layer in layers {
        let size = layer.iter().map(|item| item.across).fold(0.0, f64::max);
        across_start.push(cursor);
        thickness.push(size);
        cursor += size + rank_gap;
    }
    let mut centers: Vec<Vec<(f64, f64)>> = Vec::with_capacity(layers.len());
    let mut extents = Vec::with_capacity(layers.len());
    for (((layer, layer_place), &start), &thick) in
        layers.iter().zip(place).zip(&across_start).zip(&thickness)
    {
        let mut slots: Vec<usize> = (0..layer.len()).collect();
        let p_of = |i: usize| layer_place.get(i).copied().unwrap_or(0.0);
        slots.sort_cold_by(|a, b| p_of(*a).total_cmp(&p_of(*b)));
        let mut along = vec![0.0; layer.len()];
        let mut cursor = 0.0;
        let mut previous_group: Option<Option<usize>> = None;
        for slot in slots {
            let Some(&item) = layer.get(slot) else {
                continue;
            };
            if let Some(previous) = previous_group {
                cursor += NODE_GAP;
                if previous != item.group {
                    cursor += GROUP_PAD * 2.0;
                }
            }
            if let Some(val) = along.get_mut(slot) {
                *val = cursor + item.along / 2.0;
            }
            cursor += item.along;
            previous_group = Some(item.group);
        }
        extents.push(cursor);
        let middle = start + thick / 2.0;
        centers.push(along.into_iter().map(|a| (a, middle)).collect());
    }
    let widest = extents.iter().copied().fold(0.0, f64::max);
    for (layer, &extent) in centers.iter_mut().zip(&extents) {
        let shift = (widest - extent) / 2.0;
        for point in layer.iter_mut() {
            point.0 += shift;
        }
    }
    Grid {
        direction,
        centers,
        total_across: cursor - rank_gap,
    }
}

/// Returns the box of each group. `group_order` lists the groups from the
/// outer to the inner.
fn group_boxes(
    groups: &[Group],
    group_order: &[usize],
    node_center: &[(f64, f64)],
    sizes: &[(f64, f64)],
) -> Vec<Option<(f64, f64, f64, f64)>> {
    let mut group_boxes: Vec<Option<(f64, f64, f64, f64)>> = vec![None; groups.len()];
    for &index in group_order.iter().rev() {
        let Some(group) = groups.get(index) else {
            continue;
        };
        let mut bounds: Option<(f64, f64, f64, f64)> = None;
        for &member in &group.members {
            let (x, y) = node_center.get(member).copied().unwrap_or((0.0, 0.0));
            let (width, height) = sizes.get(member).copied().unwrap_or((0.0, 0.0));
            bounds = Some(merge(
                bounds,
                (
                    x - width / 2.0,
                    y - height / 2.0,
                    x + width / 2.0,
                    y + height / 2.0,
                ),
            ));
        }
        for (other, &child_opt) in groups.iter().zip(&group_boxes) {
            if other.depth > group.depth
                && other.members.iter().all(|m| group.members.contains(m))
                && let Some(child_box) = child_opt
            {
                bounds = Some(merge(bounds, child_box));
            }
        }
        if let Some(slot) = group_boxes.get_mut(index) {
            *slot = bounds.map(|(x0, y0, x1, y1)| {
                let title_band = if one_line(&group.title).is_empty() {
                    0.0
                } else {
                    LINE_HEIGHT + 6.0
                };
                (
                    x0 - GROUP_PAD,
                    y0 - GROUP_PAD - title_band,
                    x1 + GROUP_PAD,
                    y1 + GROUP_PAD,
                )
            });
        }
    }
    group_boxes
}

/// Lays out the graph and returns the SVG text. `ids` starts the marker
/// identifiers.
///
/// A label over the label limit, more than 16 virtual points for each
/// permitted edge and a drawing over the size limit of [`Svg::finish`]
/// give an error.
pub(crate) fn render(graph: &Graph, title: &str, ids: &str) -> crate::StrResult<String> {
    for label in graph
        .nodes
        .iter()
        .map(|node| node.label.as_str())
        .chain(graph.edges.iter().filter_map(|edge| edge.label.as_deref()))
        .chain(graph.groups.iter().map(|group| group.title.as_str()))
    {
        check_label(label)?;
    }
    let sizes: Vec<(f64, f64)> = graph.nodes.iter().map(node_size).collect();
    let edge_pairs: Vec<(usize, usize)> = graph.edges.iter().map(|e| (e.from, e.to)).collect();
    let has_labels = graph.edges.iter().any(|edge| edge.label.is_some());
    let layout = compute_layout(
        graph.direction,
        &sizes,
        &edge_pairs,
        &graph.groups,
        has_labels,
        graph.limits,
    )?;

    let mut svg = Svg::new(ids);
    for &index in &layout.group_order {
        if let Some((x0, y0, x1, y1)) = layout.group_boxes.get(index).copied().flatten() {
            svg.rect(x0, y0, x1 - x0, y1 - y0, 6.0, GROUP_FILL, true);
            if let Some(group) = graph.groups.get(index) {
                let title = one_line(&group.title);
                if !title.is_empty() {
                    svg.text(
                        x0 + 8.0,
                        y0 + 4.0 + LINE_HEIGHT / 2.0,
                        &[title],
                        Anchor::Start,
                        true,
                    );
                }
            }
        }
    }
    // Edges.
    let mut labels = Vec::new();
    for (edge, middle) in graph.edges.iter().zip(&layout.edge_middle) {
        let Some((from_node, &from_center, &from_size)) = graph
            .nodes
            .get(edge.from)
            .zip(layout.node_center.get(edge.from))
            .zip(sizes.get(edge.from))
            .map(|((n, c), s)| (n, c, s))
        else {
            continue;
        };
        let Some((to_node, &to_center, &to_size)) = graph
            .nodes
            .get(edge.to)
            .zip(layout.node_center.get(edge.to))
            .zip(sizes.get(edge.to))
            .map(|((n, c), s)| (n, c, s))
        else {
            continue;
        };
        let mut points: Vec<(f64, f64)> = if edge.from == edge.to {
            self_loop_points(from_center, from_size)
        } else {
            let first_toward = middle.first().copied().unwrap_or(to_center);
            let last_from = middle.last().copied().unwrap_or(from_center);
            let start = boundary(from_node, from_size, from_center, first_toward);
            let end = boundary(to_node, to_size, to_center, last_from);
            let mut points = vec![start];
            points.extend_from_slice(middle);
            points.push(end);
            points
        };
        points.dedup_by(|a, b| (a.0 - b.0).abs() < 0.05 && (a.1 - b.1).abs() < 0.05);
        let head = edge.head.then_some(Marker::Arrow);
        let tail = edge.tail.then_some(Marker::Arrow);
        svg.polyline(&points, edge.stroke, tail, head);
        if let Some(label) = &edge.label {
            labels.push((midpoint(&points), label.clone()));
        }
    }
    // Nodes.
    for ((node, &(x, y)), &(width, height)) in
        graph.nodes.iter().zip(&layout.node_center).zip(&sizes)
    {
        draw_node(&mut svg, node, x, y, width, height);
    }
    // Edge labels go last, so a line does not cross them.
    for ((x, y), label) in labels {
        draw_edge_label(&mut svg, x, y, &label);
    }
    svg.finish(title)
}

/// Returns a 4-point self-loop polyline on the right side of a node box.
pub(crate) fn self_loop_points(center: (f64, f64), (width, height): (f64, f64)) -> Vec<(f64, f64)> {
    let (x, y) = center;
    let right = x + width / 2.0;
    let top = y - height / 4.0;
    let bottom = y + height / 4.0;
    vec![
        (right, top),
        (right + 24.0, top),
        (right + 24.0, bottom),
        (right, bottom),
    ]
}

/// Draws an edge label centered at `(x, y)` inside a rounded white pill.
pub(crate) fn draw_edge_label(svg: &mut Svg, x: f64, y: f64, label: &str) {
    let lines = label_lines(label);
    let (width, height) = label_size(&lines);
    svg.rect(
        x - width / 2.0 - 6.0,
        y - height / 2.0 - 2.0,
        width + 12.0,
        height + 4.0,
        (height + 4.0) / 2.0,
        "#ffffff",
        false,
    );
    svg.text(x, y, &lines, Anchor::Middle, false);
}

/// Returns the point where the line from `center` toward `toward` leaves
/// a rectangular box of `(width, height)`.
pub(crate) fn rect_boundary(
    (width, height): (f64, f64),
    center: (f64, f64),
    toward: (f64, f64),
) -> (f64, f64) {
    let (dx, dy) = (toward.0 - center.0, toward.1 - center.1);
    if dx.abs() < 1e-9 && dy.abs() < 1e-9 {
        return center;
    }
    let (half_w, half_h) = (width / 2.0, height / 2.0);
    let sx = if dx.abs() < 1e-9 {
        f64::INFINITY
    } else {
        half_w / dx.abs()
    };
    let sy = if dy.abs() < 1e-9 {
        f64::INFINITY
    } else {
        half_h / dy.abs()
    };
    let scale = sx.min(sy);
    (center.0 + dx * scale, center.1 + dy * scale)
}

fn merge(
    bounds: Option<(f64, f64, f64, f64)>,
    other: (f64, f64, f64, f64),
) -> (f64, f64, f64, f64) {
    match bounds {
        None => other,
        Some(b) => (
            b.0.min(other.0),
            b.1.min(other.1),
            b.2.max(other.2),
            b.3.max(other.3),
        ),
    }
}

/// Orders the slots so that the members of one group are next to each
/// other, at the place of the first member.
fn group_together(order: Vec<usize>, layer: &[Item]) -> Vec<usize> {
    let mut out: Vec<usize> = Vec::with_capacity(order.len());
    let mut done = vec![false; layer.len()];
    for (position, &slot) in order.iter().enumerate() {
        let Some(flag) = done.get_mut(slot) else {
            continue;
        };
        if *flag {
            continue;
        }
        *flag = true;
        out.push(slot);
        if let Some(group) = layer.get(slot).and_then(|item| item.group) {
            for &other in order.iter().skip(position + 1) {
                if let Some(other_flag) = done.get_mut(other)
                    && !*other_flag
                    && layer.get(other).and_then(|item| item.group) == Some(group)
                {
                    *other_flag = true;
                    out.push(other);
                }
            }
        }
    }
    out
}

/// Returns the point where the line from `center` toward `toward` leaves
/// the outline of the node.
fn boundary(
    node: &Node,
    (width, height): (f64, f64),
    center: (f64, f64),
    toward: (f64, f64),
) -> (f64, f64) {
    let (dx, dy) = (toward.0 - center.0, toward.1 - center.1);
    if dx.abs() < 1e-9 && dy.abs() < 1e-9 {
        return center;
    }
    let (half_w, half_h) = (width / 2.0, height / 2.0);
    let scale = match node.shape {
        Shape::Diamond => 1.0 / (dx.abs() / half_w + dy.abs() / half_h),
        Shape::Circle | Shape::Ellipse => {
            1.0 / ((dx / half_w).powi(2) + (dy / half_h).powi(2)).sqrt()
        }
        _ => {
            let sx = if dx.abs() < 1e-9 {
                f64::INFINITY
            } else {
                half_w / dx.abs()
            };
            let sy = if dy.abs() < 1e-9 {
                f64::INFINITY
            } else {
                half_h / dy.abs()
            };
            sx.min(sy)
        }
    };
    (center.0 + dx * scale, center.1 + dy * scale)
}

/// Returns the middle of a polyline, measured along its length.
pub(crate) fn midpoint(points: &[(f64, f64)]) -> (f64, f64) {
    let lengths: Vec<f64> = points
        .windows(2)
        .map(|pair| ((pair[1].0 - pair[0].0).powi(2) + (pair[1].1 - pair[0].1).powi(2)).sqrt())
        .collect();
    let mut left = lengths.iter().sum::<f64>() / 2.0;
    for (pair, length) in points.windows(2).zip(&lengths) {
        if left <= *length && *length > 0.0 {
            let t = left / length;
            return (
                pair[0].0 + (pair[1].0 - pair[0].0) * t,
                pair[0].1 + (pair[1].1 - pair[0].1) * t,
            );
        }
        left -= length;
    }
    points.first().copied().unwrap_or((0.0, 0.0))
}

fn draw_node(svg: &mut Svg, node: &Node, x: f64, y: f64, width: f64, height: f64) {
    let (left, top) = (x - width / 2.0, y - height / 2.0);
    match node.shape {
        Shape::Box => svg.rect(left, top, width, height, 0.0, NODE_FILL, false),
        Shape::Rounded => svg.rect(left, top, width, height, 8.0, NODE_FILL, false),
        Shape::Stadium => svg.rect(left, top, width, height, height / 2.0, NODE_FILL, false),
        Shape::Plain => {}
        Shape::Diamond => svg.polygon(
            &[(x, top), (left + width, y), (x, top + height), (left, y)],
            NODE_FILL,
        ),
        Shape::Circle | Shape::Ellipse => svg.ellipse(x, y, width / 2.0, height / 2.0, NODE_FILL),
        Shape::Database => {
            let ry = 6.0;
            let right = left + width;
            let bottom = top + height;
            let mut data = String::with_capacity(96);
            let mut push_pt = |cmd: &str, px: f64, py: f64| {
                data.push_str(cmd);
                super::svg::push_num(&mut data, px);
                data.push(' ');
                super::svg::push_num(&mut data, py);
            };
            let t1 = top + ry;
            let b1 = bottom - ry;
            let rx = width / 2.0;
            push_pt("M", left, t1);
            push_pt(" A", rx, ry);
            push_pt(" 0 0 1 ", right, t1);
            push_pt(" L", right, b1);
            push_pt(" A", rx, ry);
            push_pt(" 0 0 1 ", left, b1);
            push_pt(" Z M", left, t1);
            push_pt(" A", rx, ry);
            push_pt(" 0 0 0 ", right, t1);
            svg.raw_path(&data, NODE_FILL, (left, top, width, height));
        }
    }
    let lines = label_lines(&node.label);
    let offset = if node.shape == Shape::Database {
        4.0
    } else {
        0.0
    };
    svg.text(x, y + offset, &lines, Anchor::Middle, false);
}

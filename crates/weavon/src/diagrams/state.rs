//! Mermaid state diagrams (`stateDiagram` / `stateDiagram-v2`): parser and SVG layout.
//!
//! Supports start/end pseudo-states (`[*]`), state labels (`state "Desc" as s1`),
//! multi-line state descriptions (`s1 : detail`), transitions with event labels
//! (`A --> B : event`), self-transitions, `direction TB|BT|LR|RL`, and nested
//! composite states (`state Composite { ... }`).

use std::collections::BTreeMap;

use super::graph::{
    BoxLayout, Direction, Limits, MAX_GROUP_DEPTH, MAX_GROUPS, check_label, compute_layout,
    draw_edge_label, midpoint, rect_boundary, self_loop_points,
};
use super::svg::{
    Anchor, FONT_SIZE, LINE_HEIGHT, Marker, NODE_FILL, STROKE, Stroke, Svg, text_width,
};

const MAX_DESCS_PER_STATE: usize = 16;
const COMP_HEADER_H: f64 = 28.0;
const COMP_PAD: f64 = 18.0;
const DESC_FONT: f64 = 12.0;
const DESC_ROW_H: f64 = 18.0;
const START_R: f64 = 8.0;
const END_OUTER_R: f64 = 10.0;
const END_INNER_R: f64 = 6.0;

#[derive(Debug, Clone)]
enum NodeKind {
    Start,
    End,
    Simple {
        label: String,
        descriptions: Vec<String>,
    },
    Composite {
        label: String,
        scope: usize,
    },
}

#[derive(Debug, Clone)]
struct StateEdge {
    from: usize,
    to: usize,
    label: Option<String>,
}

#[derive(Debug, Clone)]
struct StateScope {
    direction: Direction,
    nodes: Vec<NodeKind>,
    ids: BTreeMap<String, usize>,
    edges: Vec<StateEdge>,
    start_node: Option<usize>,
    end_node: Option<usize>,
}

impl StateScope {
    fn new(direction: Direction) -> Self {
        Self {
            direction,
            nodes: Vec::new(),
            ids: BTreeMap::new(),
            edges: Vec::new(),
            start_node: None,
            end_node: None,
        }
    }
}

struct StateDiagram {
    scopes: Vec<StateScope>,
    total_nodes: usize,
    total_edges: usize,
    limits: Limits,
}

impl StateDiagram {
    fn new(limits: Limits) -> Self {
        Self {
            scopes: vec![StateScope::new(Direction::TopBottom)],
            total_nodes: 0,
            total_edges: 0,
            limits,
        }
    }

    fn alloc_node(&mut self, scope_idx: usize, kind: NodeKind) -> Result<usize, String> {
        if self.total_nodes >= self.limits.max_nodes {
            return Err(format!(
                "the diagram has more than {} states (the node limit)",
                self.limits.max_nodes
            ));
        }
        self.total_nodes += 1;
        let scope = &mut self.scopes[scope_idx];
        let idx = scope.nodes.len();
        scope.nodes.push(kind);
        Ok(idx)
    }

    fn ensure_state(
        &mut self,
        scope_idx: usize,
        id: &str,
        label: Option<&str>,
    ) -> Result<usize, String> {
        let key = id.trim();
        if key.is_empty() {
            return Err("a state has no name".to_owned());
        }
        if let Some(&idx) = self.scopes[scope_idx].ids.get(key) {
            if let Some(lbl) = label {
                let clean = unquote(lbl);
                if !clean.is_empty() {
                    match &mut self.scopes[scope_idx].nodes[idx] {
                        NodeKind::Simple { label: cur, .. }
                        | NodeKind::Composite { label: cur, .. } => *cur = clean,
                        NodeKind::Start | NodeKind::End => {}
                    }
                }
            }
            return Ok(idx);
        }
        let display = label
            .map(unquote)
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| key.to_owned());
        let idx = self.alloc_node(
            scope_idx,
            NodeKind::Simple {
                label: display,
                descriptions: Vec::new(),
            },
        )?;
        self.scopes[scope_idx].ids.insert(key.to_owned(), idx);
        Ok(idx)
    }

    fn ensure_start(&mut self, scope_idx: usize) -> Result<usize, String> {
        if let Some(idx) = self.scopes[scope_idx].start_node {
            return Ok(idx);
        }
        let idx = self.alloc_node(scope_idx, NodeKind::Start)?;
        self.scopes[scope_idx].start_node = Some(idx);
        Ok(idx)
    }

    fn ensure_end(&mut self, scope_idx: usize) -> Result<usize, String> {
        if let Some(idx) = self.scopes[scope_idx].end_node {
            return Ok(idx);
        }
        let idx = self.alloc_node(scope_idx, NodeKind::End)?;
        self.scopes[scope_idx].end_node = Some(idx);
        Ok(idx)
    }

    fn ensure_composite(
        &mut self,
        parent_scope: usize,
        id: &str,
        label: Option<&str>,
    ) -> Result<usize, String> {
        if self.scopes.len() > MAX_GROUPS {
            return Err(format!(
                "the diagram has more than {MAX_GROUPS} composite states (the group limit)"
            ));
        }
        let key = id.trim();
        if key.is_empty() {
            return Err("a composite state has no name".to_owned());
        }
        if let Some(&existing) = self.scopes[parent_scope].ids.get(key) {
            if let NodeKind::Composite { scope, label: cur } =
                &mut self.scopes[parent_scope].nodes[existing]
            {
                if let Some(lbl) = label {
                    let clean = unquote(lbl);
                    if !clean.is_empty() {
                        *cur = clean;
                    }
                }
                return Ok(*scope);
            }
            // Upgrade an existing simple state to composite.
            let new_scope_idx = self.scopes.len();
            let dir = self.scopes[parent_scope].direction;
            self.scopes.push(StateScope::new(dir));
            let prev_label = match &self.scopes[parent_scope].nodes[existing] {
                NodeKind::Simple { label: cur, .. } => cur.clone(),
                _ => key.to_owned(),
            };
            let display = label
                .map(unquote)
                .filter(|s| !s.is_empty())
                .unwrap_or(prev_label);
            self.scopes[parent_scope].nodes[existing] = NodeKind::Composite {
                label: display,
                scope: new_scope_idx,
            };
            return Ok(new_scope_idx);
        }
        let new_scope_idx = self.scopes.len();
        let dir = self.scopes[parent_scope].direction;
        self.scopes.push(StateScope::new(dir));
        let display = label
            .map(unquote)
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| key.to_owned());
        let node_idx = self.alloc_node(
            parent_scope,
            NodeKind::Composite {
                label: display,
                scope: new_scope_idx,
            },
        )?;
        self.scopes[parent_scope]
            .ids
            .insert(key.to_owned(), node_idx);
        Ok(new_scope_idx)
    }

    fn push_edge(&mut self, scope_idx: usize, edge: StateEdge) -> Result<(), String> {
        if self.total_edges >= self.limits.max_edges {
            return Err(format!(
                "the diagram has more than {} transitions (the edge limit)",
                self.limits.max_edges
            ));
        }
        self.total_edges += 1;
        self.scopes[scope_idx].edges.push(edge);
        Ok(())
    }
}

/// Parses a Mermaid `stateDiagram` / `stateDiagram-v2` and renders it to SVG.
pub(crate) fn render_state(
    body: &[(usize, &str)],
    limits: Limits,
    ids: &str,
) -> Result<String, String> {
    let mut diagram = StateDiagram::new(limits);
    let mut stack: Vec<usize> = vec![0];
    let mut in_note = false;

    for &(line_number, raw_line) in body {
        let line = strip_comment(raw_line).trim();
        if line.is_empty() {
            continue;
        }
        let fail = |msg: String| format!("line {line_number}: {msg}");

        if in_note {
            if is_end_note(line) {
                in_note = false;
            }
            continue;
        }

        if line == "}" {
            if stack.len() <= 1 {
                return Err(fail("unexpected '}'".to_owned()));
            }
            stack.pop();
            continue;
        }
        if line == "--" {
            // Concurrent region divider inside a composite state.
            continue;
        }

        let current_scope = *stack.last().unwrap_or(&0);
        let first_word = line.split_whitespace().next().unwrap_or_default();

        match first_word {
            "direction" => {
                let token = line
                    .split_whitespace()
                    .nth(1)
                    .ok_or_else(|| fail("missing direction after 'direction'".to_owned()))?;
                diagram.scopes[current_scope].direction = Direction::parse(token)
                    .ok_or_else(|| fail(format!("unknown direction '{token}'")))?;
                continue;
            }
            "title" | "accTitle" | "accDescr" | "classDef" | "class" | "style" => continue,
            word if word.eq_ignore_ascii_case("note") => {
                if !line.contains(':') {
                    in_note = true;
                }
                continue;
            }
            "state" => {
                let rest = line["state".len()..].trim();
                if let Some(before_brace) = rest.strip_suffix('{') {
                    if stack.len() >= MAX_GROUP_DEPTH {
                        return Err(fail(format!(
                            "composite states are nested more than {MAX_GROUP_DEPTH} deep (the group limit)"
                        )));
                    }
                    let (id, label) = parse_state_header(before_brace.trim());
                    let child_scope = diagram
                        .ensure_composite(current_scope, id, label)
                        .map_err(fail)?;
                    stack.push(child_scope);
                    continue;
                }
                // `state "Description" as s1` or `state s1 <<choice>>`
                let head = rest.split("<<").next().unwrap_or(rest).trim();
                let (id, label) = parse_state_header(head);
                diagram
                    .ensure_state(current_scope, id, label)
                    .map_err(fail)?;
                continue;
            }
            _ => {}
        }

        // Transition: `A --> B : label` or `A -> B`
        if let Some((from_raw, to_raw, label)) = split_transition(line) {
            let from = if from_raw == "[*]" {
                diagram.ensure_start(current_scope).map_err(fail)?
            } else {
                diagram
                    .ensure_state(current_scope, from_raw, None)
                    .map_err(fail)?
            };
            let to = if to_raw == "[*]" {
                diagram.ensure_end(current_scope).map_err(fail)?
            } else {
                diagram
                    .ensure_state(current_scope, to_raw, None)
                    .map_err(fail)?
            };
            diagram
                .push_edge(current_scope, StateEdge { from, to, label })
                .map_err(fail)?;
            continue;
        }

        // State description: `s1 : Some detail`
        if let Some((lhs, rhs)) = line.split_once(':') {
            let id = lhs.trim();
            let desc = rhs.trim();
            if !id.is_empty() && !id.contains(char::is_whitespace) {
                let idx = diagram
                    .ensure_state(current_scope, id, None)
                    .map_err(fail)?;
                if !desc.is_empty()
                    && let NodeKind::Simple { descriptions, .. } =
                        &mut diagram.scopes[current_scope].nodes[idx]
                {
                    if descriptions.len() >= MAX_DESCS_PER_STATE {
                        return Err(fail(format!(
                            "state '{id}' has more than {MAX_DESCS_PER_STATE} descriptions"
                        )));
                    }
                    descriptions.push(desc.to_owned());
                }
                continue;
            }
        }

        // Bare state name.
        if !line.contains(char::is_whitespace) {
            diagram
                .ensure_state(current_scope, line, None)
                .map_err(fail)?;
            continue;
        }

        let shown: String = line.chars().take(28).collect();
        return Err(fail(format!("cannot read state statement '{shown}'")));
    }

    if in_note {
        return Err("a note block has no closing 'end note'".to_owned());
    }
    if stack.len() > 1 {
        return Err("a composite state has no closing '}'".to_owned());
    }
    if diagram.total_nodes == 0 {
        return Err("the state diagram has no states".to_owned());
    }

    // Validate all labels against label limits.
    for scope in &diagram.scopes {
        for node in &scope.nodes {
            match node {
                NodeKind::Simple {
                    label,
                    descriptions,
                } => {
                    check_label(label)?;
                    for d in descriptions {
                        check_label(d)?;
                    }
                }
                NodeKind::Composite { label, .. } => check_label(label)?,
                NodeKind::Start | NodeKind::End => {}
            }
        }
        for edge in &scope.edges {
            if let Some(label) = &edge.label {
                check_label(label)?;
            }
        }
    }

    let mut scope_layouts: Vec<Option<ScopeLayout>> =
        (0..diagram.scopes.len()).map(|_| None).collect();
    // Compute bottom-up: higher scope indices are always children of lower indices.
    for scope_idx in (0..diagram.scopes.len()).rev() {
        let computed = compute_scope_layout(&diagram, scope_idx, &scope_layouts)?;
        scope_layouts[scope_idx] = Some(computed);
    }

    let mut svg = Svg::new(ids);
    let mut edge_labels = Vec::new();
    draw_scope(
        &diagram,
        0,
        &scope_layouts,
        (0.0, 0.0),
        &mut svg,
        &mut edge_labels,
    );
    for ((x, y), label) in edge_labels {
        draw_edge_label(&mut svg, x, y, &label);
    }
    svg.finish("State diagram")
}

struct ScopeLayout {
    sizes: Vec<(f64, f64)>,
    layout: BoxLayout,
    width: f64,
    height: f64,
}

fn compute_scope_layout(
    diagram: &StateDiagram,
    scope_idx: usize,
    children: &[Option<ScopeLayout>],
) -> Result<ScopeLayout, String> {
    let scope = &diagram.scopes[scope_idx];
    let sizes: Vec<(f64, f64)> = scope
        .nodes
        .iter()
        .map(|node| measure_node(node, children))
        .collect();
    let edge_pairs: Vec<(usize, usize)> = scope.edges.iter().map(|e| (e.from, e.to)).collect();
    let has_labels = scope.edges.iter().any(|e| e.label.is_some());
    let layout = compute_layout(
        scope.direction,
        &sizes,
        &edge_pairs,
        &[],
        has_labels,
        diagram.limits,
    )?;
    let (min_x, min_y, max_x, max_y) = layout.bounds;
    let width = (max_x - min_x).max(0.0);
    let height = (max_y - min_y).max(0.0);
    Ok(ScopeLayout {
        sizes,
        layout,
        width,
        height,
    })
}

fn measure_node(node: &NodeKind, children: &[Option<ScopeLayout>]) -> (f64, f64) {
    match node {
        NodeKind::Start => (START_R * 2.0 + 4.0, START_R * 2.0 + 4.0),
        NodeKind::End => (END_OUTER_R * 2.0 + 4.0, END_OUTER_R * 2.0 + 4.0),
        NodeKind::Simple {
            label,
            descriptions,
        } => {
            let desc_scale = DESC_FONT / FONT_SIZE;
            let mut w = text_width(label) + 28.0;
            for d in descriptions {
                w = w.max(text_width(d) * desc_scale + 24.0);
            }
            let width = w.max(84.0);
            let height = if descriptions.is_empty() {
                LINE_HEIGHT + 18.0
            } else {
                LINE_HEIGHT + 14.0 + descriptions.len() as f64 * DESC_ROW_H + 8.0
            };
            (width, height)
        }
        NodeKind::Composite { label, scope } => {
            let title_w = text_width(label) + 32.0;
            if let Some(child) = children.get(*scope).and_then(Option::as_ref)
                && child.width > 0.0
            {
                let width = (child.width + COMP_PAD * 2.0).max(title_w).max(140.0);
                let height = COMP_HEADER_H + child.height + COMP_PAD * 2.0;
                (width, height)
            } else {
                (title_w.max(120.0), COMP_HEADER_H + 40.0)
            }
        }
    }
}

fn draw_scope(
    diagram: &StateDiagram,
    scope_idx: usize,
    layouts: &[Option<ScopeLayout>],
    offset: (f64, f64),
    svg: &mut Svg,
    edge_labels: &mut Vec<((f64, f64), String)>,
) {
    let Some(sl) = layouts.get(scope_idx).and_then(Option::as_ref) else {
        return;
    };
    let scope = &diagram.scopes[scope_idx];
    let shift = |(x, y): (f64, f64)| (x + offset.0, y + offset.1);

    // Draw nodes (composite boxes drawn first, then their children inside).
    for (idx, node) in scope.nodes.iter().enumerate() {
        let (cx, cy) = shift(sl.layout.node_center[idx]);
        let (w, h) = sl.sizes[idx];
        let left = cx - w / 2.0;
        let top = cy - h / 2.0;
        match node {
            NodeKind::Start => {
                svg.circle(cx, cy, START_R, STROKE, STROKE);
            }
            NodeKind::End => {
                svg.circle(cx, cy, END_OUTER_R, "#ffffff", STROKE);
                svg.circle(cx, cy, END_INNER_R, STROKE, STROKE);
            }
            NodeKind::Simple {
                label,
                descriptions,
            } => {
                svg.rect(left, top, w, h, 10.0, NODE_FILL, false);
                if descriptions.is_empty() {
                    svg.text(cx, cy, std::slice::from_ref(label), Anchor::Middle, true);
                } else {
                    let header_h = LINE_HEIGHT + 12.0;
                    svg.text(
                        cx,
                        top + header_h / 2.0,
                        std::slice::from_ref(label),
                        Anchor::Middle,
                        true,
                    );
                    svg.line((left, top + header_h), (left + w, top + header_h), false);
                    for (i, desc) in descriptions.iter().enumerate() {
                        let y = top + header_h + 4.0 + (i as f64 + 0.5) * DESC_ROW_H;
                        svg.text_styled(
                            left + 12.0,
                            y,
                            desc,
                            Anchor::Start,
                            DESC_FONT,
                            STROKE,
                            false,
                            false,
                        );
                    }
                }
            }
            NodeKind::Composite {
                label,
                scope: child,
            } => {
                svg.rect(left, top, w, h, 10.0, "#f8fafc", false);
                svg.rect(left, top, w, COMP_HEADER_H, 10.0, NODE_FILL, false);
                svg.line(
                    (left, top + COMP_HEADER_H),
                    (left + w, top + COMP_HEADER_H),
                    false,
                );
                svg.text(
                    cx,
                    top + COMP_HEADER_H / 2.0,
                    std::slice::from_ref(label),
                    Anchor::Middle,
                    true,
                );
                if let Some(child_sl) = layouts.get(*child).and_then(Option::as_ref) {
                    let (cmin_x, cmin_y, _, _) = child_sl.layout.bounds;
                    let inner_x = left + (w - child_sl.width) / 2.0 - cmin_x;
                    let inner_y = top + COMP_HEADER_H + COMP_PAD - cmin_y;
                    draw_scope(
                        diagram,
                        *child,
                        layouts,
                        (inner_x, inner_y),
                        svg,
                        edge_labels,
                    );
                }
            }
        }
    }

    // Draw transitions in this scope.
    for (idx, edge) in scope.edges.iter().enumerate() {
        let from_center = shift(sl.layout.node_center[edge.from]);
        let to_center = shift(sl.layout.node_center[edge.to]);
        let mut points = if edge.from == edge.to {
            self_loop_points(from_center, sl.sizes[edge.from])
        } else {
            let middle: Vec<(f64, f64)> = sl.layout.edge_middle[idx]
                .iter()
                .map(|&p| shift(p))
                .collect();
            let first_toward = middle.first().copied().unwrap_or(to_center);
            let last_from = middle.last().copied().unwrap_or(from_center);
            let start = state_boundary(
                &scope.nodes[edge.from],
                sl.sizes[edge.from],
                from_center,
                first_toward,
            );
            let end = state_boundary(
                &scope.nodes[edge.to],
                sl.sizes[edge.to],
                to_center,
                last_from,
            );
            let mut pts = vec![start];
            pts.extend(middle);
            pts.push(end);
            pts
        };
        points.dedup_by(|a, b| (a.0 - b.0).abs() < 0.05 && (a.1 - b.1).abs() < 0.05);
        svg.polyline(&points, Stroke::Solid, None, Some(Marker::Arrow));
        if let Some(label) = &edge.label {
            edge_labels.push((midpoint(&points), label.clone()));
        }
    }
}

fn state_boundary(
    node: &NodeKind,
    size: (f64, f64),
    center: (f64, f64),
    toward: (f64, f64),
) -> (f64, f64) {
    let radius = match node {
        NodeKind::Start => Some(START_R),
        NodeKind::End => Some(END_OUTER_R),
        _ => None,
    };
    if let Some(r) = radius {
        let dx = toward.0 - center.0;
        let dy = toward.1 - center.1;
        let dist = (dx * dx + dy * dy).sqrt();
        if dist < 1e-9 {
            return center;
        }
        return (center.0 + dx * r / dist, center.1 + dy * r / dist);
    }
    rect_boundary(size, center, toward)
}

fn is_end_note(line: &str) -> bool {
    let mut words = line.split_whitespace();
    words.next().is_some_and(|w| w.eq_ignore_ascii_case("end"))
        && words.next().is_some_and(|w| w.eq_ignore_ascii_case("note"))
        && words.next().is_none()
}

fn strip_comment(line: &str) -> &str {
    match line.find("%%") {
        Some(pos) => &line[..pos],
        None => line,
    }
}

fn unquote(text: &str) -> String {
    let trimmed = text.trim();
    if trimmed.len() >= 2
        && ((trimmed.starts_with('"') && trimmed.ends_with('"'))
            || (trimmed.starts_with('\'') && trimmed.ends_with('\'')))
    {
        trimmed[1..trimmed.len() - 1].to_owned()
    } else {
        trimmed.to_owned()
    }
}

/// Parses `"Long label" as s1` or `s1`.
fn parse_state_header(head: &str) -> (&str, Option<&str>) {
    if let Some((desc, id)) = head.rsplit_once(" as ") {
        return (id.trim(), Some(desc.trim()));
    }
    (head.trim(), None)
}

fn split_transition(line: &str) -> Option<(&str, &str, Option<String>)> {
    let (expr, label) = match line.split_once(':') {
        Some((e, l)) => (
            e.trim(),
            Some(l.trim().to_owned()).filter(|s| !s.is_empty()),
        ),
        None => (line.trim(), None),
    };
    let (from, to) = expr.split_once("-->").or_else(|| expr.split_once("->"))?;
    let from = from.trim();
    let to = to.trim();
    if from.is_empty() || to.is_empty() {
        return None;
    }
    Some((from, to, label))
}

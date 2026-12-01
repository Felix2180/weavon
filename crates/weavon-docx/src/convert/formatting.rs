use weavon_ast::{Attr, Inline, Target};

use super::Converter;
use super::runs::{RawInline, RunAtom, make_change_span};
use crate::styles::{RunProps, VertAlign, is_code_char_style};

impl<'a, 'b> Converter<'a, 'b> {
    pub(super) fn render_raw_inlines(&self, items: Vec<RawInline>) -> Vec<Inline> {
        let mut merged: Vec<RawInline> = Vec::with_capacity(items.len());
        for item in items {
            match (merged.last_mut(), item) {
                (
                    Some(RawInline::Run {
                        props: prev_props,
                        items: prev_items,
                    }),
                    RawInline::Run {
                        props,
                        items: next_items,
                    },
                ) if *prev_props == props => {
                    prev_items.extend(next_items);
                }
                (_, item) => merged.push(item),
            }
        }

        let mut settled = Vec::new();
        let mut stable = 0;
        let mut out = Vec::new();
        for item in merged {
            match item {
                RawInline::Run { props, items } => {
                    out.extend(self.render_run_keeping_spaces(&props, items));
                }
                RawInline::Inline(inl) => out.push(inl),
                RawInline::Tracked { class, info, items } => {
                    let inner = self.render_raw_inlines(items);
                    out.push(make_change_span(class, &info, inner));
                }
                RawInline::Link {
                    target,
                    title,
                    items,
                } => {
                    let inner = self.render_raw_inlines(items);
                    emit_wrapped_moving_spaces(inner, &mut out, |core| {
                        Inline::Link(
                            Attr::default(),
                            core,
                            Target::new(target.clone(), title.clone()),
                        )
                    });
                }
                RawInline::FormatBarrier => {
                    settle(&mut settled, &mut stable, std::mem::take(&mut out));
                }
                RawInline::FldBegin
                | RawInline::FldSeparate
                | RawInline::FldEnd
                | RawInline::FldInstr(_) => {}
            }
        }
        settled.extend(out);
        let merged_fmt = normalize_inline_list(settled);
        lift_edge_spaces_out_of_formatting(merged_fmt)
    }

    fn render_run_keeping_spaces(&self, props: &RunProps, atoms: Vec<RunAtom>) -> Vec<Inline> {
        let is_code = props.style_names.iter().any(|n| is_code_char_style(n));
        if is_code {
            let mut text = String::new();
            let mut trailing = Vec::new();
            for atom in atoms {
                match atom {
                    RunAtom::Text(t) => text.push_str(&t),
                    RunAtom::Tab => text.push('\t'),
                    RunAtom::LineBreak => text.push('\n'),
                    RunAtom::Inline(inl) => trailing.push(inl),
                }
            }
            let mut res = Vec::new();
            if !text.is_empty() {
                res.push(Inline::Code(Attr::default(), text));
            }
            res.extend(trailing);
            match props.vert_align {
                Some(VertAlign::Superscript) => res = vec![Inline::Superscript(res)],
                Some(VertAlign::Subscript) => res = vec![Inline::Subscript(res)],
                _ => {}
            }
            if props.highlight == Some(true) {
                res = vec![Inline::Span(
                    Attr::new("", vec!["mark".into()], vec![]),
                    res,
                )];
            }
            return res;
        }

        let mut inlines = Vec::new();
        for atom in atoms {
            match atom {
                RunAtom::Text(t) => inlines.extend(tokenize_text_preserving_edges(&t)),
                RunAtom::Tab => inlines.push(Inline::Space),
                RunAtom::LineBreak => inlines.push(Inline::LineBreak),
                RunAtom::Inline(inl) => inlines.push(inl),
            }
        }
        inlines = normalize_inline_list(inlines);
        if inlines.is_empty() {
            return inlines;
        }

        // Exact Pandoc 3.13 nesting order (innermost -> outermost), keeping spaces
        // inside so adjacent runs sharing an outer wrapper merge cleanly before
        // edge spaces are lifted out.
        if props.underline == Some(true) {
            inlines = vec![Inline::Underline(inlines)];
        }
        match props.vert_align {
            Some(VertAlign::Superscript) => inlines = vec![Inline::Superscript(inlines)],
            Some(VertAlign::Subscript) => inlines = vec![Inline::Subscript(inlines)],
            _ => {}
        }
        if props.is_strikeout() {
            inlines = vec![Inline::Strikeout(inlines)];
        }
        if props.small_caps == Some(true) {
            inlines = vec![Inline::SmallCaps(inlines)];
        }
        if props.highlight == Some(true) {
            inlines = vec![Inline::Span(
                Attr::new("", vec!["mark".into()], vec![]),
                inlines,
            )];
        }
        if props.bold == Some(true) {
            inlines = vec![Inline::Strong(inlines)];
        }
        if props.italic == Some(true) {
            inlines = vec![Inline::Emph(inlines)];
        }
        if self.keep_styles()
            && let Some(style_name) = &props.style_name
            && !is_default_char_style(style_name)
        {
            inlines = vec![Inline::Span(
                Attr::new(
                    "",
                    vec![],
                    vec![("custom-style".into(), style_name.clone())],
                ),
                inlines,
            )];
        }

        inlines
    }
}

pub(super) fn tokenize_plain_inlines(text: &str) -> Vec<Inline> {
    let mut out = Vec::new();
    for (idx, word) in text.split_whitespace().enumerate() {
        if idx > 0 {
            out.push(Inline::Space);
        }
        out.push(Inline::Str(word.to_owned()));
    }
    out
}

pub(super) fn tokenize_text_preserving_edges(text: &str) -> Vec<Inline> {
    let mut out = Vec::new();
    let mut buf = String::new();

    for ch in text.chars() {
        if matches!(ch, ' ' | '\t' | '\n' | '\r') {
            if !buf.is_empty() {
                out.push(Inline::Str(std::mem::take(&mut buf)));
            }
            let space = if matches!(ch, '\n' | '\r') {
                Inline::SoftBreak
            } else {
                Inline::Space
            };
            push_merging_space(&mut out, space);
        } else {
            buf.push(ch);
        }
    }
    if !buf.is_empty() {
        out.push(Inline::Str(buf));
    }
    out
}

pub(super) fn is_space(inline: &Inline) -> bool {
    matches!(inline, Inline::Space | Inline::SoftBreak)
}

/// Pushes `inline` and merges adjacent white space, as Pandoc does: a
/// `SoftBreak` takes the place of a `Space`.
fn push_merging_space(out: &mut Vec<Inline>, inline: Inline) {
    match (out.last_mut(), inline) {
        (Some(last), next) if is_space(last) && is_space(&next) => {
            if matches!(next, Inline::SoftBreak) {
                *last = next;
            }
        }
        (_, other) => out.push(other),
    }
}

pub(super) fn flatten_code_inlines(items: &[RawInline]) -> Vec<Inline> {
    let mut text = String::new();
    fn collect(items: &[RawInline], out: &mut String) {
        for item in items {
            match item {
                RawInline::Run { items, .. } => {
                    for atom in items {
                        match atom {
                            RunAtom::Text(t) => out.push_str(t),
                            RunAtom::Tab => out.push('\t'),
                            RunAtom::LineBreak => out.push('\n'),
                            RunAtom::Inline(_) => {}
                        }
                    }
                }
                RawInline::Tracked { items, .. } | RawInline::Link { items, .. } => {
                    collect(items, out);
                }
                _ => {}
            }
        }
    }
    collect(items, &mut text);
    if text.is_empty() {
        Vec::new()
    } else {
        vec![Inline::Str(text)]
    }
}

/// Normalizes an inline list by merging adjacent `Str`, collapsing `Space`,
/// and merging adjacent identical formatting wrappers (including across a
/// single `Space`, commuting nested single-child formatting wrappers when
/// both sides share an outer style).
pub(super) fn normalize_inline_list(inlines: Vec<Inline>) -> Vec<Inline> {
    #[cfg(test)]
    tests::WORK_ITEMS.with(|count| count.set(count.get() + inlines.len()));
    let mut out: Vec<Inline> = Vec::with_capacity(inlines.len());
    for inl in inlines {
        push_normalized_inline(&mut out, inl);
    }
    out
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum FmtTag {
    Emph,
    Strong,
    Underline,
    Strikeout,
    SmallCaps,
    Superscript,
    Subscript,
    Mark,
}

macro_rules! formatted_parts {
    ($inline:expr) => {
        match $inline {
            Inline::Emph(v) => Some((FmtTag::Emph, v)),
            Inline::Strong(v) => Some((FmtTag::Strong, v)),
            Inline::Underline(v) => Some((FmtTag::Underline, v)),
            Inline::Strikeout(v) => Some((FmtTag::Strikeout, v)),
            Inline::SmallCaps(v) => Some((FmtTag::SmallCaps, v)),
            Inline::Superscript(v) => Some((FmtTag::Superscript, v)),
            Inline::Subscript(v) => Some((FmtTag::Subscript, v)),
            Inline::Span(attr, v)
                if attr.id.is_empty()
                    && attr.attributes.is_empty()
                    && attr.classes.as_slice() == ["mark"] =>
            {
                Some((FmtTag::Mark, v))
            }
            _ => None,
        }
    };
}

pub(super) fn push_normalized_inline(out: &mut Vec<Inline>, mut inl: Inline) {
    // Merge in place to avoid repeated normalization of a growing run.
    if let Some(prev) = out.last_mut()
        && let Some((tag_a, children_a)) = formatted_parts!(prev)
        && let Some((tag_b, children_b)) = formatted_parts!(&mut inl)
    {
        if tag_a == tag_b {
            for child in std::mem::take(children_b) {
                push_normalized_inline(children_a, child);
            }
            return;
        }
        if let Some(peeled_b) = peel_format_tag(tag_b, children_b, tag_a) {
            push_normalized_inline(children_a, peeled_b);
            return;
        }
        if let Some(peeled_a) = peel_format_tag(tag_a, children_a, tag_b) {
            out.pop();
            let mut combined = vec![peeled_a];
            for child in std::mem::take(children_b) {
                push_normalized_inline(&mut combined, child);
            }
            push_normalized_inline(out, rewrap_formatted(tag_b, combined));
            return;
        }
    }

    match (out.last_mut(), inl) {
        (Some(Inline::Str(prev)), Inline::Str(next)) => prev.push_str(&next),
        (Some(Inline::Code(a1, s1)), Inline::Code(a2, s2)) if *a1 == a2 => {
            s1.push_str(&s2);
        }
        (_, other) => push_merging_space(out, other),
    }
}

/// Applies a `_GoBack` barrier to `settled` followed by `pending`, as
/// `lift_outer_edge_spaces(normalize_inline_list(..))` does for the whole
/// list, in time for the changed items only.
///
/// The items before `stable` do not change in a lift, and no two of them
/// merge. A lift of a later item can expose a formatting chain that merges
/// with a neighbor or that the next lift changes, so the next barrier
/// pushes and lifts the items from `stable` again.
fn settle(settled: &mut Vec<Inline>, stable: &mut usize, pending: Vec<Inline>) {
    let again = settled.split_off(*stable);
    // A push changes only the last items of `settled`. It appends a new item
    // or ends with its changed items, so the length shows the first change.
    let mut touched = settled.len();
    for inl in again.into_iter().chain(pending) {
        push_normalized_inline(settled, inl);
        touched = touched.min(settled.len().saturating_sub(1));
    }
    let changed = settled.split_off(touched);
    *stable = touched + changed.iter().take_while(|inl| is_lifted(inl)).count();
    for item in lift_outer_edge_spaces(changed) {
        push_merging_space(settled, item);
    }
}

/// Returns `true` if [`lift_outer_edge_spaces`] does not change `inl`.
fn is_lifted(inl: &Inline) -> bool {
    let Some((_, children)) = formatted_parts!(inl) else {
        return true;
    };
    match children.as_slice() {
        [] => false,
        [only] if formatted_parts!(only).is_some() => is_lifted(only),
        [first, ..] => !is_space(first) && !children.last().is_some_and(is_space),
    }
}

/// Lifts leading and trailing spaces only through outermost single-child
/// formatting chains (used at `_GoBack` barriers before subsequent runs merge).
fn lift_outer_edge_spaces(inlines: Vec<Inline>) -> Vec<Inline> {
    #[cfg(test)]
    tests::WORK_ITEMS.with(|count| count.set(count.get() + inlines.len()));
    fn lift_single_chain(mut inl: Inline) -> Vec<Inline> {
        let Some((tag, children)) = formatted_parts!(&mut inl) else {
            return vec![inl];
        };
        let inner = std::mem::take(children);
        let unwrapped = match <[Inline; 1]>::try_from(inner) {
            Ok([only]) => lift_single_chain(only),
            Err(many) => many,
        };
        wrap_moving_spaces(unwrapped, |core| rewrap_formatted(tag, core))
    }

    let mut out = Vec::with_capacity(inlines.len());
    for inl in inlines {
        for item in lift_single_chain(inl) {
            push_merging_space(&mut out, item);
        }
    }
    out
}

/// Moves leading and trailing spaces outside formatting. Keeps spaces inside
/// tracked changes.
fn lift_edge_spaces_out_of_formatting(inlines: Vec<Inline>) -> Vec<Inline> {
    let mut out = Vec::with_capacity(inlines.len());
    for mut inl in inlines {
        let lifted = if let Some((tag, children)) = formatted_parts!(&mut inl) {
            let inner = lift_edge_spaces_out_of_formatting(std::mem::take(children));
            wrap_moving_spaces(inner, |core| rewrap_formatted(tag, core))
        } else {
            match inl {
                Inline::Span(attr, inner) if attr.get("custom-style").is_some() => {
                    let inner = lift_edge_spaces_out_of_formatting(inner);
                    wrap_moving_spaces(inner, |core| Inline::Span(attr, core))
                }
                other => {
                    push_merging_space(&mut out, other);
                    continue;
                }
            }
        };
        for item in lifted {
            push_merging_space(&mut out, item);
        }
    }
    out
}

fn rewrap_formatted(tag: FmtTag, inner: Vec<Inline>) -> Inline {
    match tag {
        FmtTag::Emph => Inline::Emph(inner),
        FmtTag::Strong => Inline::Strong(inner),
        FmtTag::Underline => Inline::Underline(inner),
        FmtTag::Strikeout => Inline::Strikeout(inner),
        FmtTag::SmallCaps => Inline::SmallCaps(inner),
        FmtTag::Superscript => Inline::Superscript(inner),
        FmtTag::Subscript => Inline::Subscript(inner),
        FmtTag::Mark => Inline::Span(Attr::new("", vec!["mark".into()], vec![]), inner),
    }
}

fn peel_format_tag(outer: FmtTag, children: &[Inline], target: FmtTag) -> Option<Inline> {
    let [child] = children else {
        return None;
    };
    let (tag, inner) = formatted_parts!(child)?;
    if tag == target {
        return Some(rewrap_formatted(outer, inner.clone()));
    }
    let deeper = peel_format_tag(tag, inner, target)?;
    Some(rewrap_formatted(outer, vec![deeper]))
}

pub(super) fn trim_para_edges(mut inlines: Vec<Inline>) -> Vec<Inline> {
    let start = inlines
        .iter()
        .take_while(|i| matches!(i, Inline::Space | Inline::SoftBreak | Inline::LineBreak))
        .count();
    if start > 0 {
        inlines.drain(..start);
    }
    while matches!(
        inlines.last(),
        Some(Inline::Space | Inline::SoftBreak | Inline::LineBreak)
    ) {
        inlines.pop();
    }
    inlines
}

fn wrap_moving_spaces(
    mut inlines: Vec<Inline>,
    wrap: impl FnOnce(Vec<Inline>) -> Inline,
) -> Vec<Inline> {
    let mut out = Vec::new();
    let lead = inlines.iter().take_while(|i| is_space(i)).count();
    let leading: Vec<Inline> = inlines.drain(..lead).collect();
    let mut trailing = Vec::new();
    while inlines.last().is_some_and(is_space) {
        if let Some(sp) = inlines.pop() {
            trailing.push(sp);
        }
    }
    out.extend(leading);
    if !inlines.is_empty() {
        out.push(wrap(inlines));
    }
    out.extend(trailing);
    out
}

fn emit_wrapped_moving_spaces(
    inlines: Vec<Inline>,
    out: &mut Vec<Inline>,
    wrap: impl FnOnce(Vec<Inline>) -> Inline,
) {
    out.extend(wrap_moving_spaces(inlines, wrap));
}

fn is_default_char_style(name: &str) -> bool {
    matches!(
        name.to_ascii_lowercase().as_str(),
        "default paragraph font" | "hyperlink" | "footnote reference" | "endnote reference"
    )
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::collections::{BTreeMap, HashMap, HashSet};

    use weavon_archive::zip::{Archive, ArchiveLimits, ArchiveWriter};
    use weavon_ast::Text;
    use weavon_core::{Context, Extension, ReaderOptions};

    use super::super::parts::{CommentsPart, NotesPart};
    use super::super::{ChangeInfo, DEFAULT_PAGE_WIDTH};
    use super::*;
    use crate::numbering::Numbering;
    use crate::styles::StyleSheet;

    thread_local! {
        pub(super) static WORK_ITEMS: Cell<usize> = const { Cell::new(0) };
    }

    fn with_converter<R>(keep_styles: bool, f: impl FnOnce(&Converter<'_, '_>) -> R) -> R {
        let bytes = ArchiveWriter::new().finish().unwrap();
        let mut archive = Archive::open(&bytes, ArchiveLimits::default()).unwrap();
        let mut context = Context::pure();
        let mut options = ReaderOptions::default();
        if keep_styles {
            options.extensions.enable(Extension::Styles);
        }
        let notes = NotesPart::default();
        let converter = Converter {
            archive: &mut archive,
            context: &mut context,
            options: &options,
            styles: &StyleSheet::default(),
            numbering: &Numbering::default(),
            footnotes: &notes,
            endnotes: &notes,
            comments: &CommentsPart::default(),
            active_notes: Default::default(),
            active_comments: HashSet::new(),
            expanded_nodes_used: 0,
            max_expanded_nodes: usize::MAX,
            expanded_text_bytes_used: 0,
            max_expanded_text_bytes: u64::MAX,
            media_cache: HashMap::new(),
            table_cells_used: 0,
            depth: 0,
            page_width: DEFAULT_PAGE_WIDTH,
            references: BTreeMap::new(),
            loose_comments: None,
        };
        f(&converter)
    }

    /// The `render_raw_inlines` before the incremental barrier: each barrier
    /// normalizes and lifts all of the output again.
    fn render_reference(conv: &Converter<'_, '_>, items: Vec<RawInline>) -> Vec<Inline> {
        let mut merged: Vec<RawInline> = Vec::with_capacity(items.len());
        for item in items {
            match (merged.last_mut(), item) {
                (
                    Some(RawInline::Run {
                        props: prev_props,
                        items: prev_items,
                    }),
                    RawInline::Run {
                        props,
                        items: next_items,
                    },
                ) if *prev_props == props => prev_items.extend(next_items),
                (_, item) => merged.push(item),
            }
        }
        let mut out = Vec::new();
        for item in merged {
            match item {
                RawInline::Run { props, items } => {
                    out.extend(conv.render_run_keeping_spaces(&props, items));
                }
                RawInline::Inline(inl) => out.push(inl),
                RawInline::Tracked { class, info, items } => {
                    let inner = render_reference(conv, items);
                    out.push(make_change_span(class, &info, inner));
                }
                RawInline::Link {
                    target,
                    title,
                    items,
                } => {
                    let inner = render_reference(conv, items);
                    emit_wrapped_moving_spaces(inner, &mut out, |core| {
                        Inline::Link(
                            Attr::default(),
                            core,
                            Target::new(target.clone(), title.clone()),
                        )
                    });
                }
                RawInline::FormatBarrier => {
                    out = lift_outer_edge_spaces(normalize_inline_list(out));
                }
                RawInline::FldBegin
                | RawInline::FldSeparate
                | RawInline::FldEnd
                | RawInline::FldInstr(_) => {}
            }
        }
        lift_edge_spaces_out_of_formatting(normalize_inline_list(out))
    }

    struct Random(u64);

    impl Random {
        fn below(&mut self, n: u64) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0 % n
        }

        fn flag(&mut self) -> Option<bool> {
            (self.below(3) == 0).then_some(true)
        }

        fn props(&mut self) -> RunProps {
            RunProps {
                bold: self.flag(),
                italic: self.flag(),
                underline: self.flag(),
                strike: self.flag(),
                small_caps: self.flag(),
                highlight: self.flag(),
                vert_align: match self.below(6) {
                    0 => Some(VertAlign::Superscript),
                    1 => Some(VertAlign::Subscript),
                    _ => None,
                },
                style_name: (self.below(6) == 0).then(|| "Strong Text".into()),
                style_names: if self.below(12) == 0 {
                    vec!["Verbatim Char".into()]
                } else {
                    Vec::new()
                },
                ..RunProps::default()
            }
        }

        fn atom(&mut self) -> RunAtom {
            const TEXTS: [&str; 7] = ["a", "b c", " ", " d", "e ", "\n", "  f  "];
            match self.below(10) {
                0 => RunAtom::Tab,
                1 => RunAtom::LineBreak,
                _ => RunAtom::Text(TEXTS[self.below(TEXTS.len() as u64) as usize].into()),
            }
        }

        fn items(&mut self, depth: u32) -> Vec<RawInline> {
            let count = self.below(if depth == 0 { 14 } else { 5 });
            (0..count).map(|_| self.item(depth)).collect()
        }

        fn item(&mut self, depth: u32) -> RawInline {
            match self.below(20) {
                0..=8 => RawInline::Run {
                    props: self.props(),
                    items: (0..=self.below(3)).map(|_| self.atom()).collect(),
                },
                9..=15 => RawInline::FormatBarrier,
                16 => RawInline::Inline(Inline::Space),
                17 if depth == 0 => RawInline::Link {
                    target: "#t".into(),
                    title: Text::new(),
                    items: self.items(depth + 1),
                },
                18 if depth == 0 => RawInline::Tracked {
                    class: "insertion",
                    info: ChangeInfo {
                        author: "A".into(),
                        date: Text::new(),
                    },
                    items: self.items(depth + 1),
                },
                _ => RawInline::Inline(Inline::Str("g".into())),
            }
        }
    }

    fn run(props: RunProps, text: &str) -> RawInline {
        RawInline::Run {
            props,
            items: vec![RunAtom::Text(text.into())],
        }
    }

    #[test]
    fn incremental_barriers_match_the_full_renormalization() {
        let bold_underline = RunProps {
            bold: Some(true),
            underline: Some(true),
            ..RunProps::default()
        };
        let italic_underline = RunProps {
            italic: Some(true),
            underline: Some(true),
            ..RunProps::default()
        };
        let underline = RunProps {
            underline: Some(true),
            ..RunProps::default()
        };
        let mut cases = vec![vec![
            run(bold_underline, "y"),
            run(italic_underline, "a"),
            RawInline::FormatBarrier,
            run(underline.clone(), "z "),
            RawInline::FormatBarrier,
            run(underline, " w"),
        ]];
        let mut random = Random(0x9e37_79b9_7f4a_7c15);
        cases.extend((0..20_000).map(|_| random.items(0)));
        for (index, items) in cases.into_iter().enumerate() {
            let keep_styles = index % 2 == 1;
            let (expected, actual) = with_converter(keep_styles, |conv| {
                (
                    render_reference(conv, items.clone()),
                    conv.render_raw_inlines(items.clone()),
                )
            });
            assert_eq!(actual, expected, "case {index}: {items:?}");
        }
    }

    #[test]
    fn many_barriers_in_one_paragraph_take_linear_work() {
        const PAIRS: usize = 50_000;
        let bold = RunProps {
            bold: Some(true),
            ..RunProps::default()
        };
        let items: Vec<RawInline> = (0..PAIRS)
            .flat_map(|index| {
                let props = if index % 2 == 0 {
                    bold.clone()
                } else {
                    RunProps::default()
                };
                [run(props, "a "), RawInline::FormatBarrier]
            })
            .collect();
        WORK_ITEMS.with(|count| count.set(0));
        let inlines = with_converter(false, |conv| conv.render_raw_inlines(items));
        let work = WORK_ITEMS.with(Cell::get);
        assert_eq!(inlines.len(), 2 * PAIRS);
        assert!(
            work <= 10 * PAIRS,
            "{work} normalized or lifted items for {PAIRS} barriers"
        );
    }
}

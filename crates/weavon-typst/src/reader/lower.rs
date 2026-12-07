use std::rc::Rc;

use weavon_core::Term;

use super::eval::{Element, Evaluator, Scope, Value};
use super::*;

#[derive(Clone, Default)]
pub(super) struct Flow {
    items: Vec<Item>,
    shape: Shape,
}

#[derive(Clone)]
pub(super) enum Item {
    Inline(Inline),
    Block(Block),
    Paragraph,
}

impl Flow {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn depth(&self) -> usize {
        self.shape.depth
    }

    pub fn weight(&self) -> usize {
        self.shape.weight
    }

    pub fn as_slice(&self) -> &[Item] {
        &self.items
    }

    pub fn push(&mut self, item: Item) {
        let shape = match &item {
            Item::Inline(inline) => inline_shape(inline),
            Item::Block(block) => block_shape(block),
            Item::Paragraph => Shape::default(),
        };
        self.shape.add(shape.enclose(0, 32));
        self.items.push(item);
    }

    pub fn append(&mut self, mut flow: Self) {
        self.shape.add(flow.shape);
        self.items.append(&mut flow.items);
    }

    pub fn last(&self) -> Option<&Item> {
        self.items.last()
    }

    pub fn pop(&mut self) -> Option<Item> {
        // The recorded weight and depth remain upper bounds.
        self.items.pop()
    }

    pub fn attach_label(&mut self, id: &str) -> bool {
        let attr = match self.items.last_mut() {
            Some(Item::Block(Block::Header(b))) => &mut b.1,
            Some(Item::Block(Block::Figure(b))) => &mut b.0,
            Some(Item::Block(Block::Div(b))) => &mut b.0,
            _ => return false,
        };
        attr.id = weavon_core::shared::text_from(id);
        self.shape.weight = self.shape.weight.saturating_add(id.len());
        true
    }

    pub fn definition(&mut self, term: Vec<Inline>, definition: Vec<Block>) {
        if let Some(Item::Block(Block::DefinitionList(items))) = self.items.last_mut() {
            let mut shape = shapes(term.iter().map(inline_shape));
            shape.add(shapes(definition.iter().map(block_shape)));
            self.shape.add(shape.enclose(1, 32));
            items.push((term, vec![definition]));
        } else {
            self.push(Item::Block(Block::DefinitionList(vec![(
                term,
                vec![definition],
            )])));
        }
    }
}

impl<const N: usize> From<[Item; N]> for Flow {
    fn from(items: [Item; N]) -> Self {
        items.into_iter().collect()
    }
}

impl FromIterator<Item> for Flow {
    fn from_iter<T: IntoIterator<Item = Item>>(items: T) -> Self {
        let mut flow = Self::new();
        for item in items {
            flow.push(item);
        }
        flow
    }
}

#[derive(Clone, Copy, Default)]
struct Shape {
    depth: usize,
    weight: usize,
}

impl Shape {
    fn add(&mut self, other: Self) {
        self.depth = self.depth.max(other.depth);
        self.weight = self.weight.saturating_add(other.weight);
    }

    fn enclose(self, depth: usize, weight: usize) -> Self {
        Self {
            depth: self.depth.saturating_add(depth),
            weight: self.weight.saturating_add(weight),
        }
    }
}

fn shapes(mut items: impl Iterator<Item = Shape>) -> Shape {
    shapes_dyn(&mut items)
}

#[inline(never)]
fn shapes_dyn(items: &mut dyn Iterator<Item = Shape>) -> Shape {
    let mut shape = Shape::default();
    for item in items {
        shape.add(item);
    }
    shape
}

fn attr_weight(attr: &Attr) -> usize {
    attr.classes
        .iter()
        .map(|c| c.len())
        .chain(
            attr.attributes
                .iter()
                .flat_map(|(key, value)| [key.len(), value.len()]),
        )
        .fold(attr.id.len(), usize::saturating_add)
}

fn inline_weight(inline: &Inline) -> usize {
    let payload = match inline {
        Inline::Str(text) | Inline::Math(_, text) => text.len(),
        Inline::Code(b) => {
            let (attr, text) = &**b;
            attr_weight(attr).saturating_add(text.len())
        }
        Inline::RawInline(b) => {
            let (format, text) = &**b;
            format.0.len().saturating_add(text.len())
        }
        Inline::Link(b) | Inline::Image(b) => {
            let (attr, _, target) = &**b;
            attr_weight(attr)
                .saturating_add(target.url.len())
                .saturating_add(target.title.len())
        }
        Inline::Span(b) => {
            let (attr, _) = &**b;
            attr_weight(attr)
        }
        Inline::Cite(b) => {
            let (citations, _) = &**b;
            citations
                .iter()
                .map(|c| c.id.len().saturating_add(32))
                .fold(0usize, usize::saturating_add)
        }
        _ => 0,
    };
    payload.saturating_add(32)
}

fn inline_shape(inline: &Inline) -> Shape {
    let children = match inline {
        Inline::Emph(xs)
        | Inline::Strong(xs)
        | Inline::Underline(xs)
        | Inline::Strikeout(xs)
        | Inline::Superscript(xs)
        | Inline::Subscript(xs)
        | Inline::SmallCaps(xs)
        | Inline::Quoted(_, xs) => shapes(xs.iter().map(inline_shape)),
        Inline::Cite(b) => {
            let (_, xs) = &**b;
            shapes(xs.iter().map(inline_shape))
        }
        Inline::Link(b) | Inline::Image(b) => {
            let (_, xs, _) = &**b;
            shapes(xs.iter().map(inline_shape))
        }
        Inline::Span(b) => {
            let (_, xs) = &**b;
            shapes(xs.iter().map(inline_shape))
        }
        Inline::Note(blocks) => shapes(blocks.iter().map(block_shape)),
        _ => Shape::default(),
    };
    children.enclose(1, inline_weight(inline))
}

fn block_shape(block: &Block) -> Shape {
    let blocks = |blocks: &[Block]| shapes(blocks.iter().map(block_shape));
    let inlines = |xs: &[Inline]| shapes(xs.iter().map(inline_shape));
    let (children, payload) = match block {
        Block::Plain(xs) | Block::Para(xs) => (inlines(xs), 0),
        Block::Header(b) => {
            let (_, attr, xs) = &**b;
            (inlines(xs), attr_weight(attr))
        }
        Block::LineBlock(lines) => (shapes(lines.iter().map(|line| inlines(line))), 0),
        Block::Div(b) => {
            let (attr, xs) = &**b;
            (blocks(xs), attr_weight(attr))
        }
        Block::BlockQuote(xs) => (blocks(xs), 0),
        Block::Figure(b) => {
            let (attr, caption, xs) = &**b;
            let mut shape = blocks(&caption.long);
            shape.add(blocks(xs));
            (shape, attr_weight(attr))
        }
        Block::BulletList(items) => (
            shapes(items.iter().map(|item| blocks(item).enclose(0, 32))),
            0,
        ),
        Block::OrderedList(b) => {
            let (_, items) = &**b;
            (
                shapes(items.iter().map(|item| blocks(item).enclose(0, 32))),
                0,
            )
        }
        Block::DefinitionList(items) => (
            shapes(items.iter().map(|(term, definitions)| {
                let mut shape = inlines(term);
                shape.add(shapes(definitions.iter().map(|item| blocks(item))));
                shape.enclose(0, 32)
            })),
            0,
        ),
        Block::Table(table) => {
            let mut shape = blocks(&table.caption.long);
            let mut push_rows = |rows: &[Row]| {
                for row in rows {
                    shape.add(
                        Shape::default().enclose(0, attr_weight(&row.attr).saturating_add(32)),
                    );
                    for cell in &row.cells {
                        shape.add(
                            blocks(&cell.content)
                                .enclose(0, attr_weight(&cell.attr).saturating_add(32)),
                        );
                    }
                }
            };
            push_rows(&table.head.rows);
            for body in &table.bodies {
                push_rows(&body.head);
                push_rows(&body.body);
            }
            push_rows(&table.foot.rows);
            (
                shape,
                attr_weight(&table.attr).saturating_add(table.col_specs.len().saturating_mul(32)),
            )
        }
        Block::CodeBlock(b) => {
            let (attr, text) = &**b;
            (
                Shape::default(),
                attr_weight(attr).saturating_add(text.len()),
            )
        }
        Block::RawBlock(b) => {
            let (format, text) = &**b;
            (Shape::default(), format.0.len().saturating_add(text.len()))
        }
        _ => (Shape::default(), 0),
    };
    children.enclose(1, payload.saturating_add(32))
}

pub(super) fn inline_text(text: &str) -> Flow {
    let mut out = Flow::new();
    let mut start = 0;
    let mut space = false;
    for (end, c) in text.char_indices() {
        if c.is_whitespace()
            && c != '\u{a0}'
            && c != '\u{200a}'
            && c != '\u{2000}'
            && c != '\u{2001}'
        {
            if start < end {
                out.push(Item::Inline(Inline::Str(weavon_core::shared::text_from(
                    weavon_core::shared::str_range(text, start, end),
                ))));
            }
            if !space {
                out.push(Item::Inline(Inline::Space));
            }
            space = true;
            start = end + c.len_utf8();
        } else {
            space = false;
        }
    }
    if start < text.len() {
        out.push(Item::Inline(Inline::Str(weavon_core::shared::text_from(
            weavon_core::shared::str_from(text, start),
        ))));
    }
    out
}

pub(super) fn finish(flow: Flow) -> Vec<Block> {
    let mut blocks = Vec::new();
    let mut content = Vec::new();
    for item in flow.items {
        match item {
            Item::Inline(inline) => content.push(inline),
            Item::Paragraph => flush(&mut blocks, &mut content),
            Item::Block(block) => {
                flush(&mut blocks, &mut content);
                blocks.push(block);
            }
        }
    }
    flush(&mut blocks, &mut content);
    blocks
}

fn flush(blocks: &mut Vec<Block>, inlines: &mut Vec<Inline>) {
    let text = normalize(std::mem::take(inlines), true);
    if !text.is_empty() {
        blocks.push(Block::Para(text));
    }
}

pub(super) fn inlines(flow: Flow, trim: bool) -> Vec<Inline> {
    normalize(
        flow.items
            .into_iter()
            .flat_map(|item| match item {
                Item::Inline(inline) => vec![inline],
                Item::Paragraph => vec![Inline::Space],
                Item::Block(Block::Plain(inlines) | Block::Para(inlines)) => inlines,
                Item::Block(Block::Header(b)) => b.2,
                Item::Block(_) => Vec::new(),
            })
            .collect(),
        trim,
    )
}

fn normalize(inlines: Vec<Inline>, trim: bool) -> Vec<Inline> {
    let mut out = Vec::new();
    for i in inlines {
        match (out.last_mut(), i) {
            (Some(Inline::Str(last)), Inline::Str(text)) => last.push_str(&text),
            (Some(Inline::Space), Inline::Space) => {}
            (None, Inline::Space | Inline::SoftBreak) if trim => {}
            (Some(Inline::Emph(last)), Inline::Emph(more))
            | (Some(Inline::Underline(last)), Inline::Underline(more))
            | (Some(Inline::Strong(last)), Inline::Strong(more))
            | (Some(Inline::Subscript(last)), Inline::Subscript(more))
            | (Some(Inline::Superscript(last)), Inline::Superscript(more))
            | (Some(Inline::Strikeout(last)), Inline::Strikeout(more)) => last.extend(more),
            (_, i) => out.push(i),
        }
    }
    if trim {
        while matches!(out.last(), Some(Inline::Space | Inline::SoftBreak)) {
            out.pop();
        }
    }
    out
}

pub(super) fn wrap(flow: Flow, mut wrapper: impl FnMut(Vec<Inline>) -> Inline) -> Flow {
    wrap_dyn(flow, &mut wrapper)
}

#[inline(never)]
fn wrap_dyn(flow: Flow, wrapper: &mut dyn FnMut(Vec<Inline>) -> Inline) -> Flow {
    let mut out = Flow {
        items: Vec::new(),
        shape: flow.shape,
    };
    let mut wrapped = false;
    let mut wrap_run = |run: Vec<Inline>, shape: &mut Shape| {
        wrapped = true;
        let inline = wrapper(run);
        shape.weight = shape
            .weight
            .saturating_add(inline_weight(&inline))
            .saturating_add(32);
        inline
    };
    let mut items = flow.items;
    if let [Item::Block(Block::Header(..))] = items.as_slice()
        && let Some(Item::Block(Block::Header(b))) = items.pop()
    {
        let (level, attr, text) = *b;
        let inline = wrap_run(text, &mut out.shape);
        out.items
            .push(Item::Block(Block::header(level, attr, vec![inline])));
    } else {
        let has_boundary = items.iter().any(|item| !matches!(item, Item::Inline(_)));
        let mut run = Vec::new();
        let mut flush = |out: &mut Flow, run: &mut Vec<Inline>| {
            let keep = run
                .iter()
                .any(|inline| !matches!(inline, Inline::SoftBreak | Inline::Space))
                || (!has_boundary && run.iter().any(|inline| matches!(inline, Inline::Space)));
            if keep {
                let inline = wrap_run(normalize(std::mem::take(run), false), &mut out.shape);
                out.items.push(Item::Inline(inline));
            } else {
                run.clear();
            }
        };
        for item in items {
            match item {
                Item::Inline(inline) => run.push(inline),
                boundary => {
                    flush(&mut out, &mut run);
                    out.items.push(boundary);
                }
            }
        }
        flush(&mut out, &mut run);
    }
    if wrapped {
        out.shape.depth = out.shape.depth.saturating_add(1);
    }
    out
}

pub(super) fn style(name: &str, xs: Vec<Inline>) -> Inline {
    match name {
        "emph" => Inline::Emph(xs),
        "strong" => Inline::Strong(xs),
        "underline" => Inline::Underline(xs),
        "strike" => Inline::Strikeout(xs),
        "sub" => Inline::Subscript(xs),
        "super" => Inline::Superscript(xs),
        "smallcaps" => Inline::SmallCaps(xs),
        "highlight" => Inline::span(
            Attr::new("", vec![weavon_core::shared::text_from("mark")], vec![]),
            xs,
        ),
        "linebreak" => Inline::LineBreak,
        _ => Inline::span(Attr::default(), xs),
    }
}

pub(super) fn raw(lang: &str, text: &str, block: bool) -> Item {
    let classes = if lang.is_empty() {
        vec![]
    } else {
        vec![weavon_core::shared::text_from(lang)]
    };
    let attr = Attr::new("", classes, vec![]);
    if block {
        let margin = text
            .lines()
            .filter(|line| !line.trim().is_empty())
            .map(|line| {
                line.bytes()
                    .take_while(|b| matches!(*b, b' ' | b'\t'))
                    .count()
            })
            .min()
            .unwrap_or(0);
        let text = text
            .split('\n')
            .map(|line| line.get(margin..).unwrap_or(""))
            .collect::<Vec<_>>()
            .join("\n");
        Item::Block(Block::code_block(
            attr,
            weavon_core::shared::text_owned(text),
        ))
    } else {
        Item::Inline(Inline::code(attr, weavon_core::shared::text_from(text)))
    }
}

pub(super) fn citation(id: &str, mode: CitationMode, _supplement: Vec<Inline>) -> Inline {
    Inline::cite(
        vec![Citation {
            id: weavon_core::shared::text_from(id),
            prefix: vec![],
            suffix: vec![],
            mode,
            note_num: 0,
            hash: 0,
        }],
        vec![Inline::Str(weavon_core::shared::text_owned(
            weavon_data::concat3("[", id, "]"),
        ))],
    )
}

pub(super) fn reference(id: &str, supplement: Vec<Inline>) -> Inline {
    Inline::link(
        Attr::new(
            "",
            vec![weavon_core::shared::text_from("typst-ref")],
            vec![],
        ),
        supplement,
        Target::new(weavon_data::concat2("#", id), ""),
    )
}

pub(super) fn remove_east_asian_breaks(flow: &mut Flow) {
    let mut omit = vec![false; flow.items.len()];
    for (index, part) in flow.items.windows(3).enumerate() {
        if let [
            Item::Inline(Inline::Str(left)),
            Item::Inline(Inline::SoftBreak),
            Item::Inline(Inline::Str(right)),
        ] = part
        {
            omit[index + 1] = left
                .chars()
                .next_back()
                .is_some_and(crate::writer::east_asian)
                && right.chars().next().is_some_and(crate::writer::east_asian);
        }
    }
    let mut index = 0;
    flow.items.retain(|_| {
        let keep = !omit[index];
        index += 1;
        keep
    });
}

impl<'a> Evaluator<'a, '_> {
    pub(super) fn content(&mut self, value: Value<'a>, depth: usize, pos: usize) -> Result<Flow> {
        if depth == 0 {
            return Err(crate::BoxError::from(
                self.fail(pos, "The Typst content is nested too deeply."),
            ));
        }
        Ok(match value {
            Value::None | Value::Bool(_) | Value::Function(_) => Flow::new(),
            Value::Content(content) => match Rc::try_unwrap(content) {
                Ok(content) => content,
                Err(content) => {
                    self.spend(content.weight(), pos)?;
                    content.as_ref().clone()
                }
            },
            Value::Element(element) => self.element(&element, depth, pos)?,
            Value::Text(text) => {
                self.spend(text.len(), pos)?;
                inline_text(&text)
            }
            Value::Number(_, _) | Value::Float(_) => inline_text(&self.text(&value, pos)?),
            Value::Label(id) => Flow::from([Item::Inline(Inline::span(
                Attr::new(id.as_ref(), vec![], vec![]),
                vec![],
            ))]),
            Value::Builtin(name) if name.starts_with("sym.") || name.starts_with("emoji.") => {
                let symbol = symbols::lookup(&name).ok_or_else(|| {
                    self.fail(
                        pos,
                        &weavon_data::wrap_debug_str("Symbol ", &name, " not found"),
                    )
                })?;
                Flow::from([Item::Inline(Inline::Str(weavon_core::shared::text_from(
                    symbol,
                )))])
            }
            _ => Flow::new(),
        })
    }

    pub(super) fn document(&mut self, named: &Scope<'a>, depth: usize, pos: usize) -> Result<()> {
        for (key, val) in named {
            let value = match key.as_ref() {
                "title" | "date" => {
                    MetaValue::MetaInlines(inlines(self.content(val.clone(), depth, pos)?, true))
                }
                "author" | "keywords" => {
                    let values = match val {
                        Value::Array(values) => values.as_slice(),
                        _ => std::slice::from_ref(val),
                    };
                    let mut list = Vec::new();
                    for val in values {
                        list.push(MetaValue::MetaInlines(inlines(
                            self.content(val.clone(), depth, pos)?,
                            true,
                        )));
                    }
                    MetaValue::MetaList(list)
                }
                _ => continue,
            };
            self.meta
                .0
                .insert(weavon_core::shared::text_owned(key.to_string()), value);
        }
        Ok(())
    }

    fn element(&mut self, element: &Element<'a>, depth: usize, pos: usize) -> Result<Flow> {
        if depth == 0 {
            return Err(crate::BoxError::from(
                self.fail(pos, "The Typst content is nested too deeply."),
            ));
        }
        let depth = depth - 1;
        let name = element.name.as_str();
        if matches!(
            name,
            "emph"
                | "strong"
                | "underline"
                | "strike"
                | "sub"
                | "super"
                | "smallcaps"
                | "highlight"
        ) {
            let body = element.pos.last().cloned().unwrap_or(Value::None);
            let mut flow = self.content(body, depth, pos)?;
            if matches!(flow.last(), Some(Item::Inline(Inline::SoftBreak))) {
                flow.pop();
            }
            return Ok(wrap(flow, |xs| style(name, xs)));
        }
        self.element_other(element, depth, pos)
    }

    fn element_other(&mut self, element: &Element<'a>, depth: usize, pos: usize) -> Result<Flow> {
        let name = element.name.as_str();
        let first = || element.pos.first().cloned().unwrap_or(Value::None);
        let body = || element.pos.last().cloned().unwrap_or(Value::None);
        let defaults = self.settings.get(name).cloned();
        let setting = |key: &str| {
            element
                .named
                .get(key)
                .or_else(|| defaults.as_ref()?.get(key))
                .cloned()
        };
        let inline = |x| Flow::from([Item::Inline(x)]);
        let block = |x| Flow::from([Item::Block(x)]);
        Ok(match name {
            "parbreak" => Flow::from([Item::Paragraph]),
            "linebreak" => inline(Inline::LineBreak),
            "divider" | "line" => block(Block::HorizontalRule),
            "pagebreak" => block(Block::div(
                Attr::new(
                    "",
                    vec![weavon_core::shared::text_from("page-break")],
                    vec![(
                        weavon_core::shared::text_from("wrapper"),
                        weavon_core::shared::text_from("1"),
                    )],
                ),
                vec![Block::HorizontalRule],
            )),
            "heading" => {
                let level = setting("level").and_then(|v| v.number()).unwrap_or(1.);
                let offset = setting("offset").and_then(|v| v.number()).unwrap_or(0.);
                block(Block::header(
                    (level + offset) as i64,
                    Attr::default(),
                    inlines(self.content(body(), depth, pos)?, true),
                ))
            }
            "title" => {
                if !element.pos.is_empty() {
                    let title = inlines(self.content(body(), depth, pos)?, true);
                    self.meta.0.insert(
                        weavon_core::shared::text_from("title"),
                        MetaValue::MetaInlines(title),
                    );
                }
                Flow::new()
            }
            "text" => {
                let weight = setting("weight").map(|v| self.text(&v, pos)).transpose()?;
                let style_value = setting("style").map(|v| self.text(&v, pos)).transpose()?;
                let mut body = self.content(body(), depth, pos)?;
                if weight.as_deref() == Some("bold") {
                    body = wrap(body, Inline::Strong);
                }
                if style_value.as_deref() == Some("italic") {
                    body = wrap(body, Inline::Emph);
                }
                body
            }
            "link" => {
                let dest = first();
                let mut url = self.text(&dest, pos)?;
                if matches!(dest, Value::Label(_)) {
                    url.insert(0, '#');
                }
                let target = Target::new(url.clone(), "");
                if element.pos.len() <= 1 {
                    inline(Inline::link(
                        Attr::default(),
                        vec![Inline::Str(weavon_core::shared::text_owned(url))],
                        target,
                    ))
                } else {
                    let mut body = self.content(body(), depth, pos)?;
                    let trailing = if matches!(body.last(), Some(Item::Inline(Inline::SoftBreak))) {
                        body.pop()
                    } else {
                        None
                    };
                    let mut result =
                        wrap(body, |xs| Inline::link(Attr::default(), xs, target.clone()));
                    if let Some(trailing) = trailing {
                        result.push(trailing);
                    }
                    result
                }
            }
            "ref" => {
                let supp = setting("supplement").unwrap_or(Value::None);
                inline(reference(
                    &self.text(&first(), pos)?,
                    inlines(self.content(supp, depth, pos)?, true),
                ))
            }
            "cite" => {
                let mode = match setting("form")
                    .map(|v| self.text(&v, pos))
                    .transpose()?
                    .as_deref()
                {
                    Some("prose") => CitationMode::AuthorInText,
                    Some("year") => CitationMode::SuppressAuthor,
                    _ => CitationMode::NormalCitation,
                };
                inline(citation(&self.text(&first(), pos)?, mode, vec![]))
            }
            "bibliography" => {
                let path = first();
                let value = match path {
                    Value::Array(paths) => {
                        let mut out = Vec::with_capacity(paths.len());
                        for path in paths.iter() {
                            out.push(MetaValue::MetaString(weavon_core::shared::text_owned(
                                self.text(path, pos)?,
                            )));
                        }
                        MetaValue::MetaList(out)
                    }
                    path => MetaValue::MetaString(weavon_core::shared::text_owned(
                        self.text(&path, pos)?,
                    )),
                };
                self.meta
                    .0
                    .insert(weavon_core::shared::text_from("bibliography"), value);
                let title = setting("title");
                let title = title
                    .unwrap_or_else(|| Value::Text(self.context.term(Term::References).into()));
                Flow::from([
                    Item::Block(Block::header(
                        1,
                        Attr::default(),
                        inlines(self.content(title, depth, pos)?, true),
                    )),
                    Item::Block(Block::div(Attr::new("refs", vec![], vec![]), vec![])),
                ])
            }
            "raw" => {
                let lang = setting("lang")
                    .map(|v| self.text(&v, pos))
                    .transpose()?
                    .unwrap_or_default();
                let block = matches!(setting("block"), Some(Value::Bool(true)));
                Flow::from([raw(&lang, &self.text(&first(), pos)?, block)])
            }
            "quote" => {
                let block_quote = matches!(setting("block"), Some(Value::Bool(true)));
                let author = setting("attribution");
                let text = self.content(body(), depth, pos)?;
                if block_quote {
                    let mut blocks = finish(text);
                    if let Some(author) = author {
                        let mut text = vec![Inline::Str(weavon_core::shared::text_from("—\u{a0}"))];
                        text.extend(inlines(self.content(author, depth, pos)?, true));
                        blocks.push(Block::Para(normalize(text, true)));
                    }
                    block(Block::BlockQuote(blocks))
                } else {
                    wrap(text, |xs| {
                        Inline::Quoted(QuoteType::DoubleQuote, normalize(xs, true))
                    })
                }
            }
            "footnote" => inline(Inline::Note(finish(self.content(body(), depth, pos)?))),
            "image" => {
                let mut attrs = Vec::new();
                let alt = setting("alt").unwrap_or(Value::None);
                for key in ["width", "height"] {
                    if let Some(Value::Number(size, unit)) = setting(key) {
                        let value = if unit == "%" {
                            format!("{size}%")
                        } else {
                            format!("{size:?}{unit}")
                        };
                        attrs.push((
                            weavon_core::shared::text_from(key),
                            weavon_core::shared::text_owned(value),
                        ));
                    }
                }
                let mut path = self.text(&first(), pos)?;
                if !path.starts_with('/')
                    && let Some((directory, _)) = self.path.rsplit_once('/')
                {
                    path = weavon_data::concat3(directory, "/", &path);
                }
                inline(Inline::image(
                    Attr::new("", vec![], attrs),
                    inlines(self.content(alt, depth, pos)?, true),
                    Target::new(path, ""),
                ))
            }
            "figure" => {
                let caption = setting("caption").unwrap_or(Value::None);
                let content = finish(self.content(first(), depth, pos)?);
                let caption = Caption {
                    short: None,
                    long: finish(self.content(caption, depth, pos)?),
                };
                if let [Block::Table(_)] = content.as_slice() {
                    let mut content = content;
                    if let Some(Block::Table(mut table)) = content.pop() {
                        table.caption = caption;
                        block(Block::Table(table))
                    } else {
                        Flow::new()
                    }
                } else {
                    block(Block::figure(Attr::default(), caption, content))
                }
            }
            "box" | "align" | "rotate" => {
                let attr = match name {
                    "box" => Attr::new("", vec![weavon_core::shared::text_from("box")], vec![]),
                    "align" => Attr::new(
                        "",
                        vec![],
                        vec![(
                            weavon_core::shared::text_from("align"),
                            weavon_ast::Text::from(self.text(&first(), pos)?),
                        )],
                    ),
                    _ => {
                        let angle = match setting("angle").unwrap_or_else(first) {
                            Value::Number(angle, "deg") => Some(angle),
                            Value::Number(angle, "rad") => Some(angle.to_degrees()),
                            _ => None,
                        };
                        let attrs = angle
                            .map(|angle| {
                                (
                                    weavon_core::shared::text_from("angle"),
                                    weavon_core::shared::text_owned(weavon_ast::json::show_double(
                                        angle,
                                    )),
                                )
                            })
                            .into_iter()
                            .collect();
                        Attr::new("", vec![weavon_core::shared::text_from("rotate")], attrs)
                    }
                };
                let value = if name == "rotate" {
                    match setting("body").unwrap_or_else(body) {
                        value @ (Value::Content(_)
                        | Value::Element(_)
                        | Value::Text(_)
                        | Value::Builtin(_)) => value,
                        _ => Value::None,
                    }
                } else {
                    body()
                };
                let body = self.content(value, depth, pos)?;
                if body.as_slice().iter().any(|i| matches!(i, Item::Block(_))) {
                    block(Block::div(attr, finish(body)))
                } else if name == "rotate" && body.as_slice().is_empty() {
                    inline(Inline::span(attr, vec![]))
                } else {
                    wrap(body, |xs| Inline::span(attr.clone(), xs))
                }
            }
            "block" => {
                let mut result = Flow::from([Item::Paragraph]);
                result.append(self.content(body(), depth, pos)?);
                result.push(Item::Paragraph);
                result
            }
            "columns" | "rect" | "circle" | "square" => {
                let attr = if name == "columns" {
                    Attr::new(
                        "",
                        vec![weavon_core::shared::text_from("columns-flow")],
                        vec![(
                            weavon_core::shared::text_from("count"),
                            weavon_ast::Text::from(self.text(&first(), pos)?),
                        )],
                    )
                } else {
                    Attr::new("", vec![weavon_core::shared::text_from(name)], vec![])
                };
                block(Block::div(attr, finish(self.content(body(), depth, pos)?)))
            }
            "lower" | "upper" => {
                let mut text = self.content(body(), depth, pos)?;
                for item in &mut text.items {
                    if let Item::Inline(Inline::Str(s)) = item {
                        let previous = s.len();
                        *s = if name == "lower" {
                            s.to_lowercase()
                        } else {
                            s.to_uppercase()
                        };
                        text.shape.weight = text
                            .shape
                            .weight
                            .saturating_add(s.len().saturating_sub(previous));
                    }
                }
                text
            }
            "label" => inline(Inline::span(
                Attr::new(self.text(&first(), pos)?, vec![], vec![]),
                vec![],
            )),
            "table" | "grid" => {
                let cols = setting("columns");
                let align = setting("align");
                block(Block::Table(Box::new(
                    self.table(element, cols, align, depth, pos)?,
                )))
            }
            "list" | "enum" => {
                let mut items = Vec::new();
                for value in &element.pos {
                    items.push(finish(self.content(value.clone(), depth, pos)?));
                }
                if name == "list" {
                    block(Block::BulletList(items))
                } else {
                    let attr = self.list_attr(Some(&element.named), defaults.as_deref(), pos)?;
                    block(Block::ordered_list(attr, items))
                }
            }
            "terms" => {
                let mut entries = Vec::new();
                for value in &element.pos {
                    if let Value::Array(pair) = value
                        && let [term, body] = pair.as_slice()
                    {
                        let term = inlines(self.content(term.clone(), depth, pos)?, true);
                        let body = finish(self.content(body.clone(), depth, pos)?);
                        entries.push((term, vec![body]));
                    }
                }
                block(Block::DefinitionList(entries))
            }
            "pad" | "place" | "par" => self.content(body(), depth, pos)?,
            _ => Flow::new(),
        })
    }

    pub(super) fn list_attr(
        &mut self,
        args: Option<&Scope<'a>>,
        defaults: Option<&Scope<'a>>,
        pos: usize,
    ) -> Result<ListAttributes> {
        let mut attr = ListAttributes::default();
        {
            let setting = |key| {
                args.and_then(|args| args.get(key))
                    .or_else(|| defaults.and_then(|args| args.get(key)))
            };
            if let Some(start) = setting("start").and_then(Value::number) {
                attr.start = start as i64;
            }
            if let Some(value) = setting("numbering") {
                let pattern = self.text(value, pos)?;
                attr.style = match pattern
                    .find(['a', 'A', 'i', 'I'])
                    .and_then(|n| pattern.as_bytes().get(n))
                {
                    Some(b'a') => ListNumberStyle::LowerAlpha,
                    Some(b'A') => ListNumberStyle::UpperAlpha,
                    Some(b'i') => ListNumberStyle::LowerRoman,
                    Some(b'I') => ListNumberStyle::UpperRoman,
                    _ => ListNumberStyle::Decimal,
                };
                attr.delim = if pattern.starts_with('(') {
                    ListNumberDelim::TwoParens
                } else if pattern.ends_with(')') {
                    ListNumberDelim::OneParen
                } else {
                    ListNumberDelim::Period
                };
            }
        }
        Ok(attr)
    }

    fn table(
        &mut self,
        element: &Element<'a>,
        cols: Option<Value<'a>>,
        align: Option<Value<'a>>,
        depth: usize,
        pos: usize,
    ) -> Result<Table> {
        let count = match &cols {
            Some(Value::Array(widths)) => widths.len(),
            Some(value) => value.number().unwrap_or(1.) as usize,
            None => 1,
        }
        .max(1);
        let mut body = Vec::new();
        let mut head = Vec::new();
        let mut foot = Vec::new();
        for value in &element.pos {
            if let Value::Element(item) = value
                && let Some((_, name)) = item.name.split_once('.')
            {
                match name {
                    "header" => {
                        head.extend(item.pos.iter().cloned());
                        continue;
                    }
                    "footer" => {
                        foot.extend(item.pos.iter().cloned());
                        continue;
                    }
                    "hline" | "vline" => continue,
                    _ => {}
                }
            }
            body.push(value.clone());
        }
        let limit = self.context.limits.max_table_cells;
        let real_cells = head
            .len()
            .saturating_add(body.len())
            .saturating_add(foot.len());
        let extra_columns = count.saturating_sub(real_cells);
        if real_cells > 0 && extra_columns > limit {
            return Err(crate::BoxError::from(
                self.fail(pos, "The Typst table exceeds the cell limit."),
            ));
        }
        self.spend(
            extra_columns.saturating_mul(std::mem::size_of::<ColSpec>()),
            pos,
        )?;
        let mut specs = vec![ColSpec::default(); count];
        if let Some(Value::Array(widths)) = cols {
            let total: f64 = widths
                .iter()
                .filter_map(|w| match w {
                    Value::Number(n, "fr") => Some(n),
                    _ => None,
                })
                .sum();
            if total > 0. && widths.iter().all(|w| matches!(w, Value::Number(_, "fr"))) {
                for (col, w) in specs.iter_mut().zip(widths.iter()) {
                    col.width = ColWidth::ColWidth(w.number().unwrap_or(0.) / total);
                }
            }
        }
        if let Some(align) = align {
            if let Value::Array(aligns) = align {
                for (col, value) in specs.iter_mut().zip(aligns.iter()) {
                    col.align = alignment(&self.text(value, pos)?);
                }
            } else {
                let align = alignment(&self.text(&align, pos)?);
                for col in &mut specs {
                    col.align = align;
                }
            }
        }
        let mut remaining = limit;
        let mut head = self.table_rows(head, count, 0, &mut remaining, depth, pos)?;
        let mut body = self.table_rows(body, count, head.len(), &mut remaining, depth, pos)?;
        let mut foot = self.table_rows(
            foot,
            count,
            head.len() + body.len(),
            &mut remaining,
            depth,
            pos,
        )?;
        let all_plain = [&head, &body, &foot].iter().all(|sec| {
            sec.iter().all(|row| {
                row.cells
                    .iter()
                    .all(|cell| matches!(cell.content.as_slice(), [] | [Block::Para(_)]))
            })
        });
        if all_plain {
            for sec in [&mut head, &mut body, &mut foot] {
                for row in sec.iter_mut() {
                    for cell in &mut row.cells {
                        if let [Block::Para(xs)] = cell.content.as_mut_slice() {
                            cell.content = vec![Block::Plain(std::mem::take(xs))];
                        }
                    }
                }
            }
        }
        Ok(Table {
            col_specs: specs,
            head: TableHead {
                rows: head,
                ..TableHead::default()
            },
            bodies: vec![TableBody {
                body,
                ..TableBody::default()
            }],
            foot: TableFoot {
                rows: foot,
                ..TableFoot::default()
            },
            ..Table::default()
        })
    }

    fn table_cell(&mut self, value: Value<'a>, origin: usize) -> Result<TableCell<'a>> {
        let Value::Element(cell) = &value else {
            return Ok(TableCell::automatic(value, origin));
        };
        if !matches!(cell.name.as_str(), "table.cell" | "grid.cell") {
            return Ok(TableCell::automatic(value, origin));
        }
        let origin = cell.origin;
        let integer = |key, span: bool| match cell.named.get(key) {
            None => Ok(None),
            Some(Value::Builtin(name)) if !span && name == "auto" => Ok(None),
            Some(Value::Number(n, ""))
                if *n >= f64::from(u8::from(span))
                    && *n < usize::MAX as f64
                    && n.fract() == 0.0 =>
            {
                Ok(Some(*n as usize))
            }
            _ => Err(self.fail(
                origin,
                &weavon_data::concat3("Invalid Typst cell ", key, "."),
            )),
        };
        Ok(TableCell {
            x: integer("x", false)?,
            y: integer("y", false)?,
            width: integer("colspan", true)?.unwrap_or(1),
            height: integer("rowspan", true)?.unwrap_or(1),
            align: match cell.named.get("align") {
                Some(value) => alignment(&self.text(value, origin)?),
                None => Alignment::AlignDefault,
            },
            value: cell.pos.last().cloned().unwrap_or(Value::None),
            origin,
        })
    }

    fn table_rows(
        &mut self,
        items: Vec<Value<'a>>,
        cols: usize,
        top: usize,
        remaining: &mut usize,
        depth: usize,
        pos: usize,
    ) -> Result<Vec<Row>> {
        // Each slot is empty, covered by a span, or the start of a cell.
        const COVERED: usize = usize::MAX;
        let max_rows = remaining.saturating_add(items.len()) / cols;
        let mut slots = Vec::new();
        let mut cells = Vec::with_capacity(items.len());
        for value in items {
            cells.push(self.table_cell(value, pos)?);
        }
        let mut next = 0;
        // Reserve exact positions, then cells with one coordinate, then automatic cells.
        for coordinates in [2, 1, 0] {
            for (index, cell) in cells.iter().enumerate() {
                if usize::from(cell.x.is_some()) + usize::from(cell.y.is_some()) != coordinates {
                    continue;
                }
                let TableCell {
                    x,
                    y,
                    width,
                    height,
                    origin,
                    ..
                } = *cell;
                let too_large = || self.fail(origin, "The Typst table exceeds the cell limit.");
                if width > cols || x.is_some_and(|x| x > cols - width) {
                    return Err(crate::BoxError::from(self.fail(
                        origin,
                        "The Typst cell column and span exceed the table width.",
                    )));
                }
                let last_row = max_rows.checked_sub(height).ok_or_else(too_large)?;
                let y = y
                    .map(|row| {
                        row.checked_sub(top).ok_or_else(|| {
                            self.fail(origin, "The Typst cell row is before its table section.")
                        })
                    })
                    .transpose()?;
                if y.is_some_and(|row| row > last_row) {
                    return Err(crate::BoxError::from(too_large()));
                }
                let limit = (last_row + 1) * cols;
                let (start, end, step) = match (x, y) {
                    (Some(x), Some(y)) => (y * cols + x, y * cols + x + 1, 1),
                    (Some(x), None) => (x, limit, cols),
                    (None, Some(y)) => (y * cols, (y + 1) * cols, 1),
                    (None, None) => (next, limit, 1),
                };
                let mut location = None;
                for slot in (start..end).step_by(step) {
                    if slot % cols > cols - width {
                        continue;
                    }
                    self.work(1, origin)?;
                    let bottom = slot + (height - 1) * cols;
                    let mut free = true;
                    let column = slot % cols;
                    let row = slot / cols;
                    for row in row..(row + height).min(slots.len() / cols) {
                        let offset = row * cols + column;
                        self.work(width.div_ceil(16), origin)?;
                        if slots
                            .get(offset..offset + width)
                            .unwrap_or_default()
                            .iter()
                            .any(|&slot| slot != 0)
                        {
                            free = false;
                            break;
                        }
                    }
                    if free {
                        location = Some((slot, bottom));
                        break;
                    }
                }
                let Some((slot, bottom)) = location else {
                    return Err(if y.is_some() {
                        crate::BoxError::from(
                            self.fail(origin, "The requested Typst cell position is occupied."),
                        )
                    } else {
                        crate::BoxError::from(
                            self.fail(origin, "The Typst table exceeds the cell limit."),
                        )
                    });
                };
                slots.resize(slots.len().max((bottom / cols + 1) * cols), 0);
                for offset in (slot..=bottom).step_by(cols) {
                    slots
                        .get_mut(offset..offset + width)
                        .unwrap_or_default()
                        .fill(COVERED);
                }
                slots[slot] = index + 1;
                if coordinates == 0 {
                    next = slot + width;
                }
            }
        }
        // Source cells already use the input budget. Charge gaps and span extensions here.
        *remaining -= slots.len() - cells.len();
        let mut rows = Vec::with_capacity(slots.len() / cols);
        for slots in slots.chunks_exact(cols) {
            let mut row = Row::default();
            for &slot in slots {
                match slot {
                    COVERED => {}
                    0 => row.cells.push(Cell::default()),
                    _ => {
                        let cell = &mut cells[slot - 1];
                        let value = std::mem::replace(&mut cell.value, Value::None);
                        row.cells.push(Cell {
                            content: finish(self.content(value, depth, cell.origin)?),
                            align: cell.align,
                            row_span: cell.height as i64,
                            col_span: cell.width as i64,
                            ..Cell::default()
                        });
                    }
                }
            }
            rows.push(row);
        }
        Ok(rows)
    }
}

struct TableCell<'a> {
    value: Value<'a>,
    x: Option<usize>,
    y: Option<usize>,
    width: usize,
    height: usize,
    align: Alignment,
    origin: usize,
}

impl<'a> TableCell<'a> {
    fn automatic(value: Value<'a>, origin: usize) -> Self {
        Self {
            value,
            x: None,
            y: None,
            width: 1,
            height: 1,
            align: Alignment::AlignDefault,
            origin,
        }
    }
}

fn alignment(text: &str) -> Alignment {
    match text
        .split(" + ")
        .find(|s| matches!(*s, "left" | "right" | "center"))
    {
        Some("left") => Alignment::AlignLeft,
        Some("right") => Alignment::AlignRight,
        Some("center") => Alignment::AlignCenter,
        _ => Alignment::AlignDefault,
    }
}

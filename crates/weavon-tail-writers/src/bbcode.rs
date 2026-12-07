use std::cell::RefCell;

use crate::CrateResult as Result;
use weavon_ast::{
    Attr, Block, Inline, ListNumberStyle, MathType, Pandoc, QuoteType, Table, Target,
};
use weavon_core::shared::stringify;
use weavon_core::{Context, WrapOption, WriterOptions};
use weavon_layout::literal;

use super::{append_output, charge_output, check_output, join_two, push_joined};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Dialect {
    Base,
    Fluxbb,
    Hubzilla,
    Phpbb,
    Steam,
    Xenforo,
}

impl Dialect {
    pub(super) fn from_name(name: &str) -> Option<Self> {
        Some(match name {
            "bbcode" => Self::Base,
            "bbcode_fluxbb" => Self::Fluxbb,
            "bbcode_hubzilla" => Self::Hubzilla,
            "bbcode_phpbb" => Self::Phpbb,
            "bbcode_steam" => Self::Steam,
            "bbcode_xenforo" => Self::Xenforo,
            _ => return None,
        })
    }

    fn rule(self) -> &'static str {
        match self {
            Self::Hubzilla | Self::Steam | Self::Xenforo => "[hr]",
            _ => "* * *",
        }
    }

    fn heading(self, level: i64, text: &str) -> String {
        match self {
            Self::Hubzilla => tag(&weavon_data::prefix_i64("h", level), text),
            Self::Steam => tag(&weavon_data::prefix_i64("h", level.clamp(1, 3)), text),
            Self::Xenforo => pair(&weavon_data::prefix_i64("heading=", level), "heading", text),
            _ => match level {
                1 => tag("u", &tag("b", text)),
                2 => tag("b", text),
                3 => tag("u", text),
                _ => text.into(),
            },
        }
    }

    fn inline_code(self, text: &str) -> String {
        match self {
            Self::Hubzilla => tag("code", text),
            Self::Steam => tag("noparse", text),
            Self::Xenforo => tag("icode", text),
            _ => text.into(),
        }
    }

    fn list(self, ordered: Option<ListNumberStyle>) -> (&'static str, &'static str) {
        match (self, ordered) {
            (Self::Hubzilla, None) => ("ul", "ul"),
            (Self::Steam, Some(_)) => ("olist", "olist"),
            (Self::Fluxbb | Self::Xenforo, Some(_)) => ("list=1", "list"),
            (_, Some(ListNumberStyle::LowerRoman)) => ("list=i", "list"),
            (_, Some(ListNumberStyle::UpperRoman)) => ("list=I", "list"),
            (_, Some(ListNumberStyle::LowerAlpha)) => ("list=a", "list"),
            (_, Some(ListNumberStyle::UpperAlpha)) => ("list=A", "list"),
            (_, Some(_)) => ("list=1", "list"),
            _ => ("list", "list"),
        }
    }
}

pub(super) fn write(
    dialect: Dialect,
    doc: &Pandoc,
    options: &WriterOptions,
    context: &Context,
) -> Result<String> {
    let renderer = RefCell::new(Renderer {
        dialect,
        options,
        notes: Vec::new(),
        limit: context.limits.max_input_size,
        note_budget: context.limits.max_input_size,
    });
    let mut body = renderer.borrow_mut().blocks(&doc.blocks)?;
    let notes = std::mem::take(&mut renderer.borrow_mut().notes);
    if !notes.is_empty() {
        append_output(&mut body, "\n\n", context.limits.max_input_size)?;
        append_output(&mut body, dialect.rule(), context.limits.max_input_size)?;
        for (index, note) in notes.iter().enumerate() {
            append_output(
                &mut body,
                &weavon_data::concat4("\n\n(", &weavon_data::usize_str(index + 1), ") ", note),
                context.limits.max_input_size,
            )?;
        }
    }
    let output = super::render_template(
        doc,
        options,
        context,
        literal(body),
        &mut |blocks| (renderer.borrow_mut().blocks(blocks).map(literal)).map_err(Into::into),
        &mut |inlines| (renderer.borrow_mut().inlines(inlines).map(literal)).map_err(Into::into),
        [],
    )?;
    check_output(output.len(), context.limits.max_input_size)?;
    Ok(output)
}

fn tag(name: &str, text: &str) -> String {
    pair(name, name, text)
}

fn pair(open: &str, close: &str, text: &str) -> String {
    weavon_data::concat_slices(&["[", open, "]", text, "[/", close, "]"])
}

struct Renderer<'a> {
    dialect: Dialect,
    options: &'a WriterOptions,
    notes: Vec<String>,
    limit: u64,
    note_budget: u64,
}

impl Renderer<'_> {
    fn blocks(&mut self, blocks: &[Block]) -> Result<String> {
        let mut out = String::new();
        let mut first = true;
        for block in blocks {
            let part = self.block(block)?;
            push_joined(&mut out, &mut first, &part, "\n\n", self.limit, true)?;
        }
        Ok(out)
    }

    fn block(&mut self, block: &Block) -> Result<String> {
        let output = match block {
            Block::Plain(items) | Block::Para(items) => return self.inlines(items),
            Block::LineBlock(lines) => {
                let mut out = String::new();
                let mut first = true;
                for line in lines {
                    let part = self.inlines(line)?;
                    push_joined(&mut out, &mut first, &part, "\n", self.limit, false)?;
                }
                return Ok(out);
            }
            Block::Header(b) => {
                let (level, _, items) = &**b;
                self.dialect.heading(*level, &self.inlines(items)?)
            }
            Block::CodeBlock(b) => {
                let (attr, code) = &**b;
                let language = attr
                    .classes
                    .first()
                    .filter(|_| self.dialect != Dialect::Fluxbb);
                check_output(
                    code.len()
                        .saturating_add(language.map_or(0, weavon_ast::Text::len)),
                    self.limit,
                )?;
                let open = language
                    .map_or_else(|| "code".into(), |lang| weavon_data::concat2("code=", lang));
                let code = code.strip_suffix('\n').unwrap_or(code);
                pair(&open, "code", &weavon_data::concat2(code, "\n"))
            }
            Block::BlockQuote(blocks) => tag(
                "quote",
                &weavon_data::concat3("\n", &(self.blocks(blocks)?), "\n"),
            ),
            Block::BulletList(items) => return self.list(None, items),
            Block::OrderedList(b) => {
                let (attr, items) = &**b;
                return self.list(Some(attr.style), items);
            }
            Block::DefinitionList(items) => return self.definitions(items),
            Block::HorizontalRule => self.dialect.rule().into(),
            Block::Div(b) => {
                let (_, blocks) = &**b;
                return self.blocks(blocks);
            }
            Block::Figure(b) => {
                let (_, caption, blocks) = &**b;
                let a = self.blocks(blocks)?;
                let b = self.blocks(&caption.long)?;
                return (join_two(&a, &b, "\n", self.limit, true)).map_err(Into::into);
            }
            Block::Table(table) => return self.table(table),
            Block::RawBlock(b) if b.0 == "bbcode" => {
                let (_, text) = &**b;
                check_output(text.len(), self.limit)?;
                text.to_string()
            }
            Block::RawBlock(..) => String::new(),
        };
        check_output(output.len(), self.limit)?;
        Ok(output)
    }

    fn definitions(&mut self, items: &[(Vec<Inline>, Vec<Vec<Block>>)]) -> Result<String> {
        let mut output = String::new();
        if self.dialect == Dialect::Hubzilla {
            append_output(&mut output, "[dl terms=\"b\"]\n", self.limit)?;
            for (term, definitions) in items {
                let term = self.inlines(term)?;
                append_output(
                    &mut output,
                    &weavon_data::concat3("[*= ", &term, "]\n"),
                    self.limit,
                )?;
                for definition in definitions {
                    let definition = self.blocks(definition)?;
                    append_output(&mut output, &definition, self.limit)?;
                    append_output(&mut output, "\n", self.limit)?;
                }
            }
            append_output(&mut output, "[/dl]", self.limit)?;
        } else {
            for (index, (term, definitions)) in items.iter().enumerate() {
                if index != 0 {
                    append_output(&mut output, "\n", self.limit)?;
                }
                let term = self.inlines(term)?;
                append_output(&mut output, &term, self.limit)?;
                append_output(&mut output, "\n", self.limit)?;
                let definitions = self.list(None, definitions)?;
                append_output(&mut output, &definitions, self.limit)?;
            }
        }
        Ok(output)
    }

    fn list(&mut self, ordered: Option<ListNumberStyle>, items: &[Vec<Block>]) -> Result<String> {
        let (open, close) = self.dialect.list(ordered);
        let mut body = weavon_data::concat3("[", open, "]\n");
        for item in items {
            append_output(&mut body, "[*]", self.limit)?;
            let text = self.blocks(item)?;
            append_output(&mut body, &text, self.limit)?;
            append_output(&mut body, "\n", self.limit)?;
        }
        append_output(
            &mut body,
            &weavon_data::concat3("[/", close, "]"),
            self.limit,
        )?;
        Ok(body)
    }

    fn table(&mut self, table: &Table) -> Result<String> {
        if matches!(self.dialect, Dialect::Fluxbb | Dialect::Phpbb) {
            let caption = self.blocks(&table.caption.long)?;
            return (join_two(&caption, "(TABLE)", "\n", self.limit, true)).map_err(Into::into);
        }
        let mut body = String::from("[table]\n");
        for (head, row) in super::rows(table) {
            let cell_tag = if head { "th" } else { "td" };
            append_output(&mut body, "[tr]", self.limit)?;
            for cell in &row.cells {
                let text = self.blocks(&cell.content)?;
                append_output(&mut body, &tag(cell_tag, &text), self.limit)?;
            }
            append_output(&mut body, "[/tr]\n", self.limit)?;
        }
        append_output(&mut body, "[/table]", self.limit)?;
        let caption = self.blocks(&table.caption.long)?;
        (join_two(&caption, &body, "\n", self.limit, true)).map_err(Into::into)
    }

    fn inlines(&mut self, items: &[Inline]) -> Result<String> {
        let mut out = String::new();
        for item in items {
            let part = self.inline(item)?;
            append_output(&mut out, &part, self.limit)?;
        }
        Ok(out)
    }

    fn inline(&mut self, item: &Inline) -> Result<String> {
        let styled = |renderer: &mut Self, name, items: &[Inline]| {
            renderer.inlines(items).map(|text| tag(name, &text))
        };
        let output = match item {
            Inline::Str(text) => return unsmart(text, self.limit),
            Inline::Space => " ".into(),
            Inline::SoftBreak if self.options.wrap_text == WrapOption::WrapPreserve => "\n".into(),
            Inline::SoftBreak => " ".into(),
            Inline::LineBreak => "\n".into(),
            Inline::Strong(items) => styled(self, "b", items)?,
            Inline::Emph(items) => styled(self, "i", items)?,
            Inline::Underline(items) => styled(self, "u", items)?,
            Inline::Strikeout(items) => styled(
                self,
                if self.dialect == Dialect::Steam {
                    "strike"
                } else {
                    "s"
                },
                items,
            )?,
            Inline::Superscript(items) | Inline::Subscript(items) | Inline::SmallCaps(items) => {
                return self.inlines(items);
            }
            Inline::Span(b) => {
                let (_, items) = &**b;
                return self.inlines(items);
            }
            Inline::Cite(b) => {
                let (_, items) = &**b;
                return self.inlines(items);
            }
            Inline::Quoted(kind, items) => {
                let quote = if *kind == QuoteType::SingleQuote {
                    '\''
                } else {
                    '"'
                };
                weavon_data::concat3(
                    (quote).encode_utf8(&mut [0; 4]),
                    &self.inlines(items)?,
                    (quote).encode_utf8(&mut [0; 4]),
                )
            }
            Inline::Code(b) => {
                let (_, text) = &**b;
                check_output(text.len(), self.limit)?;
                self.dialect.inline_code(text)
            }
            Inline::Math(MathType::DisplayMath, text) => {
                check_output(text.len(), self.limit)?;
                let open = if self.dialect == Dialect::Fluxbb {
                    "code"
                } else {
                    "code=latex"
                };
                pair(open, "code", &weavon_data::concat3("$$", text, "$$\n"))
            }
            Inline::Math(MathType::InlineMath, text) => {
                check_output(text.len(), self.limit)?;
                self.dialect
                    .inline_code(&weavon_data::concat3("$", text, "$"))
            }
            Inline::Link(b) => {
                let (_, items, target) = &**b;
                return self.link(items, target);
            }
            Inline::Image(b) => {
                let (attr, items, target) = &**b;
                return self.image(attr, items, target);
            }
            Inline::Note(blocks) => {
                let index = self.notes.len();
                self.notes.push(String::new());
                let note = self.blocks(blocks)?;
                charge_output(&mut self.note_budget, note.len().saturating_add(5))?;
                if let Some(slot) = self.notes.get_mut(index) {
                    *slot = note;
                }
                weavon_data::wrap_u64("(", (index + 1) as u64, ")")
            }
            Inline::RawInline(b) if b.0 == "bbcode" => {
                let (_, text) = &**b;
                check_output(text.len(), self.limit)?;
                text.to_string()
            }
            Inline::RawInline(..) => String::new(),
        };
        check_output(output.len(), self.limit)?;
        Ok(output)
    }

    fn link(&mut self, items: &[Inline], target: &Target) -> Result<String> {
        let label = self.inlines(items)?;
        let output = if let Some(address) = target.url.strip_prefix("mailto:")
            && !matches!(self.dialect, Dialect::Hubzilla | Dialect::Steam)
        {
            if label == address {
                tag("email", &label)
            } else {
                check_output(address.len(), self.limit)?;
                pair(&weavon_data::concat2("email=", address), "email", &label)
            }
        } else if label == target.url || target.url.is_empty() {
            tag("url", &label)
        } else {
            check_output(target.url.len(), self.limit)?;
            pair(&weavon_data::concat2("url=", &(target.url)), "url", &label)
        };
        check_output(output.len(), self.limit)?;
        Ok(output)
    }

    fn image(&mut self, _attr: &Attr, items: &[Inline], target: &Target) -> Result<String> {
        if self.dialect == Dialect::Steam {
            return Ok(String::new());
        }
        check_output(target.url.len(), self.limit)?;
        let alt = unsmart(&stringify(items), self.limit)?;
        let open = match self.dialect {
            Dialect::Phpbb => "img".into(),
            Dialect::Fluxbb if !alt.is_empty() => {
                weavon_data::concat2("img=", &(self.inlines(items)?.replace(['[', ']'], "")))
            }
            _ => {
                let mut open = String::from("img");
                for (key, value) in [("alt", alt.as_str()), ("title", target.title.as_str())] {
                    if !value.is_empty() {
                        check_output(value.len(), self.limit)?;
                        append_output(
                            &mut open,
                            &weavon_data::concat5(" ", key, "=\"", value, "\""),
                            self.limit,
                        )?;
                    }
                }
                open
            }
        };
        check_output(
            open.len()
                .saturating_add(target.url.len())
                .saturating_add(8),
            self.limit,
        )?;
        Ok(pair(&open, "img", &target.url))
    }
}

fn unsmart(text: &str, limit: u64) -> Result<String> {
    let size = text
        .chars()
        .map(|c| match c {
            '‘' | '’' | '“' | '”' => 1,
            '–' => 2,
            _ => c.len_utf8(),
        })
        .sum();
    check_output(size, limit)?;
    Ok(text
        .replace(['‘', '’'], "'")
        .replace(['“', '”'], "\"")
        .replace('…', "...")
        .replace('–', "--")
        .replace('—', "---"))
}

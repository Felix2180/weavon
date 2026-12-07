use std::rc::Rc;

use super::super::lower::{Flow, Item, finish, inline_text, wrap};
use super::super::parser::{Expr, Kind, Mark};
use super::super::{Attr, Block, Extension, Inline, MathType, Result, limit_error, lower, math};
use super::{EvalResult, Evaluator, Interrupt, Scope, Selector, Value};

impl<'a> Evaluator<'a, '_> {
    pub(super) fn markup(&mut self, marks: &'a [Mark<'a>], depth: usize) -> EvalResult<'a, Flow> {
        if depth == 0 {
            return Err(limit_error(0, self.source).into());
        }
        let mut out = Flow::new();
        let mut index = 0;
        while let Some(mark) = marks.get(index) {
            self.step(0, depth)?;
            index += 1;
            let result = if let Mark::Expression(expr) = mark {
                if let Kind::Show(None, transform) = &expr.kind {
                    self.show_rest(
                        transform,
                        marks.get(index..).unwrap_or_default(),
                        &mut out,
                        depth,
                        expr.pos,
                    )
                    .map(|()| marks.len())
                } else {
                    self.markup_expr(expr, marks.get(index), &mut out, depth)
                        .map(|used_label| index + usize::from(used_label))
                }
            } else {
                self.mark(mark, marks, index, &mut out, depth)
            };
            match result {
                Ok(next) => index = next,
                Err(interrupt) => match interrupt {
                    Interrupt::ControlEmpty(control, pos)
                    | Interrupt::ControlEmptyContent(control, pos)
                        if out.is_empty() =>
                    {
                        return Err(Interrupt::ControlEmptyContent(control, pos));
                    }
                    other => match other.into_control() {
                        Ok((control, value, pos)) => {
                            out.append(self.content(value, depth, pos)?);
                            if out.is_empty() {
                                return Err(Interrupt::ControlEmptyContent(control, pos));
                            }
                            let value = self.new_content(out, pos)?;
                            return Err(Interrupt::control(control, value, pos));
                        }
                        Err(other) => return Err(other),
                    },
                },
            }
        }
        if self
            .options
            .extensions
            .contains(Extension::EastAsianLineBreaks)
        {
            lower::remove_east_asian_breaks(&mut out);
        }
        Ok(out)
    }

    fn mark(
        &mut self,
        mark: &'a Mark<'a>,
        marks: &'a [Mark<'a>],
        mut index: usize,
        out: &mut Flow,
        depth: usize,
    ) -> EvalResult<'a, usize> {
        match mark {
            Mark::Text(text) => self.markup_text(text, out, depth)?,
            Mark::Escape(c) => out.push(Item::Inline(Inline::Str(
                weavon_core::shared::text_owned(c.to_string()),
            ))),
            Mark::Space => out.push(Item::Inline(Inline::Space)),
            Mark::Break(_) => out.push(Item::Inline(Inline::SoftBreak)),
            Mark::Paragraph(_) => out.push(Item::Paragraph),
            Mark::Styled(name, body) => {
                let mut flow = self.markup(body, depth - 1)?;
                if *name == "linebreak" {
                    out.push(Item::Inline(Inline::LineBreak));
                } else {
                    // The expression can end with a line break from a content block.
                    if matches!(*name, "emph" | "strong")
                        && matches!(body.last(), Some(Mark::Expression(_)))
                        && matches!(flow.last(), Some(Item::Inline(Inline::SoftBreak)))
                    {
                        flow.pop();
                    }
                    out.append(wrap(flow, |xs| lower::style(name, xs)));
                }
            }
            Mark::Heading(level, title, id) => {
                if self.markup_heading(*level, title, id, out, depth)?
                    && matches!(marks.get(index), Some(Mark::Break(_)))
                {
                    index += 1;
                }
            }
            Mark::Label(id, _) => {
                let anchor = Inline::span(Attr::new(*id, vec![], vec![]), vec![]);
                if matches!(out.last(), Some(Item::Block(Block::Header(..)))) {
                    out.push(Item::Block(Block::Para(vec![anchor])));
                } else {
                    out.push(Item::Inline(anchor));
                }
            }
            Mark::Reference(id, body) => {
                let mut body = if body.is_empty() {
                    Vec::new()
                } else {
                    lower::inlines(self.markup(body, depth - 1)?, true)
                };
                if body.is_empty() {
                    body.push(Inline::Str(weavon_core::shared::text_owned(
                        weavon_data::concat3("[", id, "]"),
                    )));
                }
                out.push(Item::Inline(lower::reference(id, body)));
            }
            Mark::Raw(lang, code, block) => out.push(self.raw(lang, code, *block, 0)?),
            Mark::Math(source, pos) => out.push(self.equation(source, depth, *pos)?),
            Mark::Link(url) => {
                let value = self.call_builtin(
                    "link",
                    vec![Value::Text(Rc::from(*url))],
                    Scope::new(),
                    depth,
                    0,
                )?;
                out.append(self.content(value, depth, 0)?);
            }
            Mark::List(marker, indent, contents) => {
                let (block, end) = self.list(marks, index, marker, *indent, contents, depth)?;
                out.push(Item::Block(block));
                index = end;
            }
            Mark::Term(indent, term, definition) => {
                let term = lower::inlines(self.markup(term, depth - 1)?, true);
                let mut definition = self.markup(definition, depth - 1)?;
                let end = continuation(marks, index, *indent);
                definition
                    .append(self.markup(marks.get(index..end).unwrap_or_default(), depth - 1)?);
                index = end;
                let definition = finish(definition);
                if matches!(out.last(), Some(Item::Inline(Inline::SoftBreak))) {
                    out.pop();
                }
                out.definition(term, definition);
            }
            Mark::Expression(_) => {}
        }
        Ok(index)
    }

    fn show_rest(
        &mut self,
        transform: &'a Expr<'a>,
        marks: &'a [Mark<'a>],
        out: &mut Flow,
        depth: usize,
        pos: usize,
    ) -> EvalResult<'a, ()> {
        let transform = self.eval(transform, depth)?;
        let flow = self.markup(marks, depth - 1)?;
        let value = self.new_content(flow, pos)?;
        let shown = self.transform(transform, value, depth, pos)?;
        out.append(self.content(shown, depth, pos)?);
        Ok(())
    }

    fn markup_expr(
        &mut self,
        expr: &'a Expr<'a>,
        next: Option<&Mark<'a>>,
        out: &mut Flow,
        depth: usize,
    ) -> EvalResult<'a, bool> {
        let value = self.eval(expr, depth)?;
        let mut body = self.content(value, depth, expr.pos)?;
        if let Some(Mark::Label(id, true)) = next
            && body.attach_label(id)
        {
            out.append(body);
            return Ok(true);
        }
        out.append(body);
        Ok(false)
    }

    fn markup_text(&mut self, text: &str, out: &mut Flow, depth: usize) -> EvalResult<'a, ()> {
        self.spend(text.len(), 0)?;
        self.work(text.len() / 64, 0)?;
        let mut text = text
            .replace("---", "—")
            .replace("--", "–")
            .replace("...", "…")
            .replace('~', "\u{a0}");
        if self
            .settings
            .get("smartquote")
            .and_then(|s| s.get("enabled"))
            .is_none_or(Value::truth)
        {
            text = smart_quotes(
                &text,
                !matches!(
                    out.last(),
                    None | Some(Item::Inline(Inline::Space | Inline::SoftBreak))
                        | Some(Item::Paragraph)
                ),
            );
        }
        if let Some(rule) = self.rule(0, 1 + text.len() / 64, |rule| {
            matches!(
                &rule.selector,
                Selector::Text(sel) if sel.len() <= text.len() && text.contains(sel.as_ref())
            )
        })? && let Selector::Text(selector) = rule.selector
        {
            for (i, part) in text.split(selector.as_ref()).enumerate() {
                if i > 0 {
                    let value = self.transform(
                        rule.transform.clone(),
                        Value::Text(selector.clone()),
                        depth,
                        0,
                    )?;
                    out.append(self.content(value, depth, 0)?);
                }
                out.append(inline_text(part));
            }
        } else {
            out.append(inline_text(&text));
        }
        Ok(())
    }

    fn markup_heading(
        &mut self,
        level: i64,
        title: &'a [Mark<'a>],
        id: &str,
        out: &mut Flow,
        depth: usize,
    ) -> EvalResult<'a, bool> {
        let title = self.markup(title, depth - 1)?;
        let heading = Item::Block(Block::header(
            level,
            Attr::new(id, vec![], vec![]),
            lower::inlines(title, true),
        ));
        let selector = weavon_data::prefix_i64("heading:", level);
        if let Some(rule) = self.rule(0, 1, |rule| {
            matches!(
                &rule.selector,
                Selector::Element(sel) if sel.as_ref() == "heading" || sel.as_ref() == selector
            )
        })? {
            let value = self.new_content(Flow::from([heading]), 0)?;
            let changed = self.transform(rule.transform, value, depth, 0)?;
            let body = self.content(changed, depth, 0)?;
            out.append(body);
            return Ok(true);
        } else {
            out.push(heading);
        }
        Ok(false)
    }

    fn list(
        &mut self,
        marks: &'a [Mark<'a>],
        mut index: usize,
        marker: &str,
        indent: usize,
        contents: &'a [Mark<'a>],
        depth: usize,
    ) -> EvalResult<'a, (Block, usize)> {
        self.step(0, depth)?;
        let mut items = vec![finish(self.markup(contents, depth - 1)?)];
        while let Some((at, next, margin, body)) = next_list(marks, index) {
            if margin < indent || is_bullet(marker) != is_bullet(next) && margin == indent {
                break;
            }
            if margin > indent {
                let (nested, end) = self.list(marks, at + 1, next, margin, body, depth - 1)?;
                if let Some(last) = items.last_mut() {
                    last.push(nested);
                }
                index = end;
            } else {
                items.push(finish(self.markup(body, depth - 1)?));
                index = at + 1;
            }
        }
        let block = if is_bullet(marker) {
            Block::BulletList(items)
        } else {
            let settings = self.settings.get("enum").cloned();
            let mut attr = self.list_attr(None, settings.as_deref(), 0)?;
            if let Some(n) = marker.strip_suffix('.').and_then(|n| n.parse().ok()) {
                attr.start = n;
            }
            Block::ordered_list(attr, items)
        };
        Ok((block, index))
    }

    pub(super) fn raw(&mut self, lang: &str, code: &str, block: bool, pos: usize) -> Result<Item> {
        let len = lang.len().saturating_add(code.len());
        self.spend(len, pos)?;
        self.work(len / 64, pos)?;
        Ok(lower::raw(lang, code, block))
    }

    pub(super) fn equation(&mut self, source: &str, depth: usize, pos: usize) -> Result<Item> {
        let kind =
            if source.starts_with(char::is_whitespace) && source.ends_with(char::is_whitespace) {
                MathType::DisplayMath
            } else {
                MathType::InlineMath
            };
        let tex = math::convert(source, depth, &mut |name| {
            let Some(value) = self.lookup(name, pos)? else {
                return Ok(None);
            };
            let text = if let Value::Content(content) = value {
                self.spend(content.weight().saturating_add(2), pos)?;
                self.work(content.weight().div_ceil(64), pos)?;
                let mut text = String::from("{");
                for inline in lower::inlines(content.as_ref().clone(), true) {
                    if let Inline::Math(_, tex) = inline {
                        text.push_str(&tex);
                    }
                }
                text.push('}');
                text
            } else {
                self.text(&value, pos)?
            };
            Ok(Some(text))
        })
        .map_err(|error| match error {
            math::Error::Depth => self.fail(pos, "The Typst equation is nested too deeply."),
            math::Error::Incomplete => {
                self.fail(pos + source.len() + 1, "The Typst equation is incomplete.")
            }
            math::Error::Evaluation(error) => error,
        })?;
        Ok(Item::Inline(Inline::Math(
            kind,
            weavon_core::shared::text_owned(tex),
        )))
    }

    pub(super) fn eval_content(
        &mut self,
        marks: &'a [Mark<'a>],
        depth: usize,
        pos: usize,
    ) -> EvalResult<'a, Value<'a>> {
        let flow = self.scoped(|eval| eval.markup(marks, depth - 1))?;
        self.new_content(flow, pos).map_err(Interrupt::from)
    }
}

fn continuation(marks: &[Mark<'_>], start: usize, indent: usize) -> usize {
    if !matches!(marks.get(start), Some(Mark::Break(next) | Mark::Paragraph(next)) if *next > indent)
    {
        return start;
    }
    marks
        .get(start + 1..)
        .unwrap_or_default()
        .iter()
        .position(
            |mark| matches!(mark, Mark::Break(next) | Mark::Paragraph(next) if *next <= indent),
        )
        .map_or(marks.len(), |offset| start + 1 + offset)
}

fn is_bullet(marker: &str) -> bool {
    marker == "-"
}

type ListMark<'a> = (usize, &'a str, usize, &'a [Mark<'a>]);

fn next_list<'a>(marks: &'a [Mark<'a>], index: usize) -> Option<ListMark<'a>> {
    let (offset, mark) = marks
        .get(index..)
        .unwrap_or_default()
        .iter()
        .enumerate()
        .find(|(_, mark)| !matches!(mark, Mark::Break(_) | Mark::Paragraph(_)))?;
    if let Mark::List(marker, margin, body) = mark {
        Some((index + offset, marker, *margin, body))
    } else {
        None
    }
}

fn smart_quotes(text: &str, follows_word: bool) -> String {
    let mut previous = follows_word;
    text.chars()
        .map(|c| {
            let quote = match c {
                '\'' if previous => '’',
                '\'' => '‘',
                '"' if previous => '”',
                '"' => '“',
                _ => c,
            };
            previous = c.is_alphanumeric() || matches!(c, '.' | ',' | '!' | '?' | ')');
            quote
        })
        .collect()
}

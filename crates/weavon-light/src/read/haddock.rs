use crate::CrateResult as Result;
use weavon_ast::{Attr, Block, Inline};

use super::{State, classed_code, collect_delimited};
use crate::Format;

impl State<'_> {
    pub(super) fn haddock_line(
        &mut self,
        lines: &[&str],
        mut i: usize,
        trim: &str,
        depth: usize,
        out: &mut Vec<Block>,
    ) -> Result<Option<usize>> {
        let format = self.inline.format;
        if format == Format::Haddock {
            if let Some(expr) = trim.strip_prefix(">>> ") {
                let mut xs = vec![
                    classed_code(&["prompt"], ">>>"),
                    Inline::Space,
                    classed_code(&["haskell", "expr"], expr),
                ];
                i += 1;
                while let Some(result) = lines
                    .get(i)
                    .filter(|s| !s.trim().is_empty() && !s.trim_start().starts_with(">>> "))
                {
                    xs.push(Inline::LineBreak);
                    xs.push(classed_code(&["result"], result.trim()));
                    i += 1;
                }
                out.push(Block::Para(xs));
                return Ok(Some(i));
            }
            if trim.starts_with('>') {
                let mut code = Vec::new();
                while let Some(rest) = lines.get(i).and_then(|s| s.trim_start().strip_prefix('>')) {
                    code.push(rest.strip_prefix(' ').unwrap_or(rest));
                    i += 1;
                }
                out.push(Block::code_block(
                    Attr::default(),
                    weavon_core::shared::text_owned(code.join("\n")),
                ));
                return Ok(Some(i));
            }
            if let Some(property) = trim.strip_prefix("prop>") {
                out.push(Block::code_block(
                    Attr::new(
                        "",
                        vec![
                            weavon_core::shared::text_from("property"),
                            weavon_core::shared::text_from("haskell"),
                        ],
                        vec![],
                    ),
                    weavon_core::shared::text_from(property.trim_start()),
                ));
                i += 1;
                return Ok(Some(i));
            }
            if trim == "@"
                && let (text, Some(end)) = collect_delimited(lines, i, "", "\n@")
            {
                let text = text.strip_prefix('\n').unwrap_or(&text);
                let mut xs = Vec::new();
                let mut has_markup = false;
                for line in text.lines() {
                    let contents = self.haddock_code(line, depth)?;
                    has_markup |=
                        !matches!(contents.as_slice(), [Inline::Code(b)] if b.0.is_empty());
                    let module = matches!(contents.first(), Some(Inline::Code(b)) if b.0.has_class("module"));
                    if !xs.is_empty() && !module {
                        xs.push(Inline::LineBreak);
                    }
                    xs.extend(contents);
                }
                out.push(if has_markup {
                    Block::Para(xs)
                } else {
                    Block::code_block(
                        Attr::default(),
                        weavon_core::shared::text_owned(weavon_data::concat2(text, "\n")),
                    )
                });
                i = end;
                return Ok(Some(i));
            }
        }
        Ok(None)
    }
}

use crate::CrateResult as Result;
use weavon_ast::{Attr, Block, Inline};

use super::State;
use crate::Format;

impl State<'_> {
    pub(super) fn t2t_line(
        &mut self,
        lines: &[&str],
        mut i: usize,
        line: &str,
        depth: usize,
        out: &mut Vec<Block>,
    ) -> Result<Option<usize>> {
        let format = self.inline.format;
        if format == Format::T2t
            && let Some((fence, raw)) = [("```", false), ("\"\"\"", true), ("'''", true)]
                .into_iter()
                .find(|(fence, _)| {
                    line.strip_prefix(fence)
                        .is_some_and(|rest| rest.is_empty() || rest.starts_with(' '))
                })
        {
            let start = i;
            i += 1;
            let text = if weavon_core::shared::str_from(line, 3).trim().is_empty() {
                while i < lines.len() && lines[i].trim_end() != fence {
                    i += 1;
                }
                let mut text = lines.get(start + 1..i).unwrap_or_default().join("\n");
                if !text.is_empty() {
                    text.push('\n');
                }
                i = (i + 1).min(lines.len());
                text
            } else {
                weavon_data::concat2(weavon_core::shared::str_from(line, 4).trim_end(), "\n")
            };
            out.push(if raw {
                Block::Para(vec![Inline::Str(weavon_core::shared::text_owned(text))])
            } else {
                Block::code_block(Attr::default(), weavon_core::shared::text_owned(text))
            });
            return Ok(Some(i));
        }
        if format == Format::T2t && line.starts_with('\t') {
            let (end, block) = self.t2t_quote(lines, i, depth)?;
            out.push(block);
            i = end;
            return Ok(Some(i));
        }
        Ok(None)
    }
}

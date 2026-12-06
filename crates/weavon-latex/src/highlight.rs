//! Syntax highlighting for LaTeX code.

use weavon_ast::Attr;
use weavon_core::{Error, LogMessage, Result, WriterOptions};
use weavon_highlight::{
    FormatOptions, Registry, SliceSession, TokenType, format_latex_block, tokenize_slices,
};

use crate::{LatexWriter, blocks::has_number_lines};

/// Adds the syntax definition files of the options to the embedded
/// definitions. The result is `None` when the embedded definitions are
/// enough.
pub(super) fn load_registry(options: &WriterOptions) -> Result<Option<Registry>> {
    if options.highlight_style.is_none() || options.syntax_definitions.is_empty() {
        return Ok(None);
    }
    let mut registry = Registry::embedded().clone();
    registry
        .add_definitions(
            options
                .syntax_definitions
                .iter()
                .map(|file| (file.path.as_str(), &*file.bytes)),
        )
        .map_err(|e| Error::SyntaxMap(e.into()))?;
    Ok(Some(registry))
}

/// The outcome of attempting to highlight code into `LatexWriter::highlight_buf`.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum HighlightOutcome {
    /// Highlighted LaTeX was written into `LatexWriter::highlight_buf`.
    Written,
    /// Highlighting was selected, but the tokenizer failed.
    Failed,
}

/// Lookup table for bytes needing LaTeX escaping in `Highlighting` / `\VERB`.
/// Bit 0 = always escaped; Bit 1 = escaped only in inline `\VERB|...|` (`|`).
const ESCAPE_FLAG: [u8; 256] = {
    let mut t = [0u8; 256];
    let always = *b"\\{}_&%#`'-~^><";
    let mut i = 0;
    while i < always.len() {
        t[always[i] as usize] = 1;
        i += 1;
    }
    t[b'|' as usize] = 2;
    t
};

impl LatexWriter<'_> {
    /// Formats highlighted code into `self.highlight_buf`. Returns `None` when
    /// options and classes do not select highlighting. Reports tokenizer errors
    /// before falling back to plain LaTeX code.
    pub(super) fn highlight_into(
        &mut self,
        attr: &Attr,
        code: &str,
        inline: bool,
    ) -> Option<HighlightOutcome> {
        if self.options.listings {
            return None;
        }
        self.options.highlight_style.as_ref()?;
        let embedded_syntax = if self.registry.is_none() {
            Registry::embedded().lookup_classes(&attr.classes)
        } else {
            None
        };
        let custom_syntax = self
            .registry
            .as_ref()
            .and_then(|r| r.lookup_classes(&attr.classes));
        let has_syntax = embedded_syntax.is_some() || custom_syntax.is_some();
        let number_lines = has_number_lines(attr);
        if !has_syntax && !number_lines {
            return None;
        }
        const BLOCK_END: &str = "\n\\end{Highlighting}\n\\end{Shaded}";
        let mut output = std::mem::take(&mut self.highlight_buf);
        output.clear();
        if inline {
            output.reserve(code.len().saturating_mul(2) + 16);
            output.push_str("\\VERB|");
        } else if !number_lines {
            output.reserve(code.len().saturating_mul(2) + 96);
            output.push_str("\\begin{Shaded}\n\\begin{Highlighting}[]\n");
        } else {
            let start_from = attr
                .get("startFrom")
                .map(|value| [("startFrom".to_owned(), value.to_owned())]);
            let mut opts = FormatOptions::from_attr(
                "",
                &[],
                start_from.as_ref().map_or(&[], |pair| pair.as_slice()),
                "",
            );
            opts.number_lines = true;
            let header = format_latex_block(&opts, &[]);
            output.reserve(header.len() + code.len().saturating_mul(2));
            output.push_str(&header[..header.len() - BLOCK_END.len()]);
        }
        let mut renderer = CodeLatex {
            output: &mut output,
            inline,
            line: 0,
            token: None,
        };
        let lines = code.split_terminator('\n');
        if has_syntax {
            let result = if let Some(syntax) = embedded_syntax {
                let session = self
                    .highlight_session
                    .get_or_insert_with(|| SliceSession::new(Registry::embedded()));
                session.tokenize_slices(syntax, code, self.max_depth, |line, kind, text| {
                    renderer.token(line, kind, text);
                })
            } else if let (Some(registry), Some(syntax)) = (self.registry.as_ref(), custom_syntax) {
                tokenize_slices(
                    registry,
                    syntax,
                    code,
                    self.max_depth,
                    |line, kind, text| {
                        renderer.token(line, kind, text);
                    },
                )
            } else {
                Ok(())
            };
            if let Err(error) = result {
                self.highlight_buf = output;
                self.warnings
                    .push(LogMessage::CouldNotHighlight(error.into()));
                return Some(HighlightOutcome::Failed);
            }
            renderer.advance_to(lines.count().saturating_sub(1));
        } else {
            for (line, text) in lines.enumerate() {
                renderer.token(line, TokenType::Normal, text);
            }
        }
        renderer.close_token();
        if inline {
            output.push('|');
        } else {
            output.push_str(BLOCK_END);
        }
        self.highlight_buf = output;
        Some(HighlightOutcome::Written)
    }

    /// Emits `self.highlight_buf` for a highlighted code block, using the
    /// ASCII multiline sink fast path when possible.
    pub(super) fn emit_highlighted_block(&mut self) {
        let formatted = &self.highlight_buf;
        let all_ascii = formatted
            .bytes()
            .all(|b| (0x20..=0x7e).contains(&b) || b == b'\n');
        if all_ascii {
            // `formatted` always ends with "\n\\end{Shaded}" (12 bytes).
            self.out.text_ascii_multiline(formatted, 12);
        } else {
            self.out.text(formatted);
        }
    }
}

struct CodeLatex<'a> {
    output: &'a mut String,
    inline: bool,
    line: usize,
    token: Option<(TokenType, Option<usize>)>,
}

impl CodeLatex<'_> {
    #[inline]
    fn advance_to(&mut self, line: usize) {
        if line > self.line {
            self.close_token();
            for _ in self.line..line {
                self.output.push('\n');
            }
            self.line = line;
        }
    }

    #[inline]
    fn token(&mut self, line: usize, kind: TokenType, text: &str) {
        self.advance_to(line);
        if self.token.is_none_or(|(current, _)| current != kind) {
            self.close_token();
            // An empty token can end the previous macro.
            if text.is_empty() {
                return;
            }
            if kind == TokenType::Normal {
                self.token = Some((kind, Some(self.output.len())));
            } else {
                self.output.push('\\');
                self.output.push_str(kind.name());
                self.output.push_str("Tok{");
                self.token = Some((kind, None));
            }
        }
        // The oracle leaves a Normal token with only white space outside a macro.
        if let Some((_, Some(start))) = self.token {
            let has_non_ws = if text.is_ascii() {
                text.bytes()
                    .any(|b| !matches!(b, b' ' | b'\t' | b'\r' | b'\n' | 0x0b | 0x0c))
            } else {
                text.chars()
                    .any(|c| !c.is_whitespace() || matches!(c, '\u{85}' | '\u{2028}' | '\u{2029}'))
            };
            if has_non_ws {
                if start == self.output.len() {
                    self.output.push_str("\\NormalTok{");
                } else {
                    self.output.insert_str(start, "\\NormalTok{");
                }
                self.token = Some((kind, None));
            }
        }
        escape_into(self.output, text, self.inline);
    }

    #[inline]
    fn close_token(&mut self) {
        if matches!(self.token.take(), Some((_, None))) {
            self.output.push('}');
        }
    }
}

/// Escapes code for the `Highlighting` environment.
pub(super) fn highlight_escape(code: &str) -> String {
    let mut output = String::with_capacity(code.len());
    escape_into(&mut output, code, false);
    output
}

#[inline]
fn escape_into(output: &mut String, code: &str, inline: bool) {
    let mask = if inline { 3u8 } else { 1u8 };
    let bytes = code.as_bytes();
    let mut start = 0;
    let mut index = 0;
    while index < bytes.len() {
        let byte = bytes[index];
        if (ESCAPE_FLAG[usize::from(byte)] & mask) == 0 {
            index += 1;
            continue;
        }
        let escaped = match byte {
            b'\\' => "\\textbackslash{}",
            b'{' => "\\{",
            b'}' => "\\}",
            b'|' => "\\VerbBar{}",
            b'_' => "\\_",
            b'&' => "\\&",
            b'%' => "\\%",
            b'#' => "\\#",
            b'`' => "\\textasciigrave{}",
            b'\'' => "\\textquotesingle{}",
            b'-' => "{-}",
            b'~' => "\\textasciitilde{}",
            b'^' => "\\^{}",
            b'>' => "\\textgreater{}",
            b'<' => "\\textless{}",
            _ => unreachable!(),
        };
        if start < index {
            output.push_str(&code[start..index]);
        }
        output.push_str(escaped);
        start = index + 1;
        index += 1;
    }
    if start < bytes.len() {
        output.push_str(&code[start..]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn streaming_matches_owned_tokens() {
        let options = WriterOptions::default();
        let registry = Registry::embedded();
        let mut writer = LatexWriter::new(&options, 64, false).unwrap();
        for classes in [&["rust"][..], &["rust", "number-lines"], &["numberLines"]] {
            let attr = Attr::new(
                "",
                classes.iter().map(|class| (*class).into()).collect(),
                vec![("startFrom".into(), "(-2)".into())],
            );
            for code in ["", "\n\n", "\nlet x = \"<&|é'\";\r\n\n// End\n\n"] {
                let owned = registry
                    .highlight_classes(&attr.classes, code, 64)
                    .unwrap()
                    .unwrap();
                let opts = FormatOptions::from_attr(
                    "",
                    &classes
                        .iter()
                        .map(|class| (*class).to_owned())
                        .collect::<Vec<_>>(),
                    &[("startFrom".into(), "(-2)".into())],
                    &owned.language,
                );
                for inline in [true, false] {
                    let Some(HighlightOutcome::Written) =
                        writer.highlight_into(&attr, code, inline)
                    else {
                        panic!("Expected highlighted code");
                    };
                    let expected = if inline {
                        weavon_highlight::format_latex_inline(&opts, &owned.lines)
                    } else {
                        format_latex_block(&opts, &owned.lines)
                    };
                    assert_eq!(
                        writer.highlight_buf, expected,
                        "{classes:?} {inline} {code:?}"
                    );
                }
            }
        }
    }
}

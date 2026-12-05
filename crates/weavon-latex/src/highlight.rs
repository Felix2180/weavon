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

/// The result of highlighting code with a known syntax or with line numbers.
pub(super) enum Highlight {
    /// The formatted code.
    Code(String),
    /// The highlighter failed.
    Failed,
}

impl LatexWriter<'_> {
    /// Formats highlighted code. Returns `None` when the options and classes
    /// do not select highlighting. Reports tokenizer errors before falling back
    /// to plain LaTeX code.
    pub(super) fn highlight(&mut self, attr: &Attr, code: &str, inline: bool) -> Option<Highlight> {
        if self.options.listings {
            return None;
        }
        self.options.highlight_style.as_ref()?;
        let use_embedded = self.registry.is_none();
        let has_syntax = if use_embedded {
            Registry::embedded().lookup_classes(&attr.classes).is_some()
        } else {
            self.registry
                .as_ref()
                .and_then(|r| r.lookup_classes(&attr.classes))
                .is_some()
        };
        let number_lines = has_number_lines(attr);
        if !has_syntax && !number_lines {
            return None;
        }
        const BLOCK_END: &str = "\n\\end{Highlighting}\n\\end{Shaded}";
        let mut output = if inline {
            let mut s = String::with_capacity(code.len().saturating_mul(2) + 16);
            s.push_str("\\VERB|");
            s
        } else if !number_lines {
            let mut s = String::with_capacity(code.len().saturating_mul(2) + 96);
            s.push_str("\\begin{Shaded}\n\\begin{Highlighting}[]\n");
            s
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
            let mut output = format_latex_block(&opts, &[]);
            output.truncate(output.len() - BLOCK_END.len());
            output.reserve(code.len().saturating_mul(2));
            output
        };
        let mut renderer = CodeLatex {
            output: &mut output,
            inline,
            line: 0,
            token: None,
        };
        let lines = code.split_terminator('\n');
        if has_syntax {
            let result = if use_embedded {
                if let Some(syntax) = Registry::embedded().lookup_classes(&attr.classes) {
                    let session = self
                        .highlight_session
                        .get_or_insert_with(|| SliceSession::new(Registry::embedded()));
                    session.tokenize_slices(syntax, code, self.max_depth, |line, kind, text| {
                        renderer.token(line, kind, text);
                    })
                } else {
                    Ok(())
                }
            } else if let Some(registry) = self.registry.as_ref()
                && let Some(syntax) = registry.lookup_classes(&attr.classes)
            {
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
                self.warnings
                    .push(LogMessage::CouldNotHighlight(error.into()));
                return Some(Highlight::Failed);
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
        Some(Highlight::Code(output))
    }
}

struct CodeLatex<'a> {
    output: &'a mut String,
    inline: bool,
    line: usize,
    token: Option<(TokenType, Option<usize>)>,
}

impl CodeLatex<'_> {
    fn advance_to(&mut self, line: usize) {
        if line > self.line {
            self.close_token();
            for _ in self.line..line {
                self.output.push('\n');
            }
            self.line = line;
        }
    }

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
        if let Some((_, Some(start))) = self.token
            && text
                .chars()
                .any(|c| !c.is_whitespace() || matches!(c, '\u{85}' | '\u{2028}' | '\u{2029}'))
        {
            self.output.insert_str(start, "\\NormalTok{");
            self.token = Some((kind, None));
        }
        escape_into(self.output, text, self.inline);
    }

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

fn escape_into(output: &mut String, code: &str, inline: bool) {
    let mut start = 0;
    for (index, byte) in code.bytes().enumerate() {
        let escaped = match byte {
            b'\\' => "\\textbackslash{}",
            b'{' => "\\{",
            b'}' => "\\}",
            b'|' if inline => "\\VerbBar{}",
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
            _ => continue,
        };
        output.push_str(code.get(start..index).unwrap_or_default());
        output.push_str(escaped);
        start = index + 1;
    }
    output.push_str(code.get(start..).unwrap_or_default());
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
                    let Some(Highlight::Code(actual)) = writer.highlight(&attr, code, inline)
                    else {
                        panic!("Expected highlighted code");
                    };
                    let expected = if inline {
                        weavon_highlight::format_latex_inline(&opts, &owned.lines)
                    } else {
                        format_latex_block(&opts, &owned.lines)
                    };
                    assert_eq!(actual, expected, "{classes:?} {inline} {code:?}");
                }
            }
        }
    }
}

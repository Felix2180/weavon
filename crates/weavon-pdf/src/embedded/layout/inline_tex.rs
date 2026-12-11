use super::*;

/// Returns a short form of a formula for a message.
pub(super) fn short(tex: &str) -> String {
    let tex = tex.split_whitespace().collect::<Vec<_>>().join(" ");
    if tex.chars().count() > 60 {
        let start: String = tex.chars().take(57).collect();
        cat3("`", &start, "...`")
    } else {
        cat3("`", &tex, "`")
    }
}

impl<'d> Layout<'d, '_> {
    /// Lays out a formula with the embedded fonts. Returns `None` and
    /// gives the warning `W_PDF_MATH_FALLBACK` when the formula does not
    /// lay out, so the caller writes its text form.
    pub(super) fn formula(
        &mut self,
        tex: &str,
        display: bool,
        style: &RunStyle,
        measure: bool,
    ) -> Result<Option<MathPiece>> {
        let expanded = self.s.macros.expand(tex);
        let depth = self.ctx.limits.max_nesting_depth.clamp(8, 256);
        match math::layout_tex(&expanded, display, depth, &self.ts.fonts) {
            Ok(list) if list.width.is_finite() && list.width > 0.0 => {
                let size = style.font_size();
                let piece = MathPiece {
                    index: self.formulas.len(),
                    width: list.width * size,
                    ascent: list.ascent * size,
                    descent: list.descent * size,
                    display,
                    style: self.ts.intern(style)?,
                };
                if !measure {
                    self.formulas.push(Formula {
                        list,
                        tex: tex.to_owned(),
                        display,
                    });
                }
                Ok(Some(piece))
            }
            Ok(_) => Ok(None),
            Err(_) if measure => Ok(None),
            Err(error) => {
                self.pending_diagnostics.push(
                    Diagnostic::warning(
                        "W_PDF_MATH_FALLBACK",
                        concat_parts(&[
                            "The embedded PDF engine cannot typeset the formula ",
                            &short(tex),
                            ": ",
                            &error.detail(&expanded),
                            ". The PDF shows its text form.",
                        ]),
                    )
                    .with_subject(tex.to_owned())
                    .with_help("Check the TeX syntax of the formula."),
                );
                Ok(None)
            }
        }
    }

    /// Adds the pieces of a raw LaTeX inline. Commands that the engine
    /// does not support give the warning `W_PDF_UNSUPPORTED_RAW_LATEX`.
    pub(super) fn raw_latex_inline(
        &mut self,
        text: &str,
        style: &RunStyle,
        out: &mut Vec<Piece>,
        measure: bool,
    ) -> Result<()> {
        let mut unknown = Vec::new();
        for item in latex_boundary::parse(text, self.s.font_size) {
            match item {
                Tex::Run(run) => {
                    let mut inner = style.clone();
                    inner.bold |= run.bold;
                    inner.italic ^= run.italic;
                    inner.mono |= run.mono;
                    if run.mono {
                        inner.family = None;
                    }
                    self.words(out, &run.text, &inner)?;
                }
                Tex::Break => out.push(Piece::Break),
                Tex::Package { name, .. } if latex_boundary::is_supported_package(&name) => {}
                Tex::Package { .. } => unknown.push("usepackage".to_owned()),
                Tex::Unknown(name) => unknown.push(name),
                Tex::Env { name, .. } => unknown.push(cat3("begin{", &name, "}")),
                Tex::PageBreak | Tex::VSpace(_) | Tex::Define { .. } => {}
            }
        }
        if !measure {
            self.unsupported_latex(unknown);
        }
        Ok(())
    }

    /// Gives the warning `W_PDF_UNSUPPORTED_RAW_LATEX` for commands.
    pub(super) fn unsupported_latex(&mut self, names: Vec<String>) {
        let mut shown: Vec<String> = Vec::new();
        let mut more = false;
        for name in names {
            if shown.contains(&name) {
                continue;
            }
            if shown.len() < 5 {
                shown.push(name);
            } else {
                more = true;
            }
        }
        if shown.is_empty() {
            return;
        }
        let shown: Vec<String> = shown.iter().map(|name| cat2("\\", name)).collect();
        let more = if more { ", ..." } else { "" };
        let help = if self.s.fallback == PdfFallbackMode::Fragment {
            "Use --pdf-fallback=document or an external engine, for example --pdf-engine=lualatex, to typeset the whole document."
        } else {
            "Use --pdf-fallback=fragment to compile it with an external LaTeX engine, --pdf-fallback=document or --pdf-engine=lualatex to typeset the whole document with one."
        };
        self.pending_diagnostics.push(
            Diagnostic::warning(
                "W_PDF_UNSUPPORTED_RAW_LATEX",
                concat_parts(&[
                    "The embedded PDF engine does not support this raw LaTeX and skips it: ",
                    &shown.join(", "),
                    more,
                    ".",
                ]),
            )
            .with_help(help),
        );
    }
}

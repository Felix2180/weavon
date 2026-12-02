//! Clean-room R Markdown and Quarto syntaxes.
//!
//! A fence rule captures the opening delimiter run as `%1`. Both fence
//! rules match at the first character of the line that is not a space, and
//! the spaces at the end of a fence line are tokens of the next context.

use super::{Ctx, Lang, Language, M, Switch::*, opts};
use crate::syntax::Syntax;
use crate::token::TokenType::{self, *};

#[cold]
pub(crate) fn rmarkdown() -> Syntax {
    notebook(super::RMARKDOWN, false)
}

#[cold]
pub(crate) fn quarto() -> Syntax {
    notebook(super::QUARTO, true)
}

#[cold]
fn notebook(language: Language, quarto: bool) -> Syntax {
    let lang = Lang::new(language)
        .context("Start", Normal, |c| {
            c.rule(M::Re(r"^---[ \t]*$"), Normal, Push("Front Matter"))
                .fallthrough(Push("Markdown"))
                .line_empty(Push("Markdown"))
        })
        .context("Front Matter", Attribute, |c| {
            c.rule(
                M::Re(r"^(?:---|\.\.\.)[ \t]*$"),
                Normal,
                PopPush(1, "Markdown"),
            )
            .include("Collection Rules##YAML")
            .fallthrough(Push("Lvl0Text##YAML"))
        })
        .context("Markdown", Normal, |c| {
            let c = c.rule(M::Re(r"[ \t]+(?=```|~~~)"), Normal, Stay);
            let c = if quarto {
                let c = fence(
                    c,
                    r"(```)\{python(?:[ \t,][^}]*)?\}",
                    RegionMarker,
                    "Python Chunk",
                );
                let c = fence(c, r"(`{3,})[ \t]*python[ \t]*$", Information, "Python Code");
                fence(c, r"(`{3,})[ \t]*r[ \t]*$", Information, "R Code")
                    .rule(
                        M::Re(r"`\{python\}(?=[ \t])"),
                        RegionMarker,
                        Push("Inline Python"),
                    )
                    .rule(M::Re(r"`\{r\}(?=[ \t])"), RegionMarker, Push("Inline R"))
            } else {
                c
            };
            // Only R Markdown permits more backticks after the three that
            // `%1` captures.
            let r_chunk = if quarto {
                r"(```)\{r(?:[ \t,][^}]*)?\}"
            } else {
                r"(`{3})`*\{r(?:[ \t,][^}]*)?\}"
            };
            let c = fence(c, r_chunk, RegionMarker, "R Chunk");
            let c = fence(
                c,
                r"(`{3,})[ \t]*(?:bash|sh|shell)[ \t]*$",
                Information,
                "Bash Chunk",
            );
            fence(c, r"(`{3,}|~{3,}).*", Information, "Plain Chunk")
                .rule(M::Re(r"`r(?=[ \t])"), RegionMarker, Push("Inline R"))
                .include("Normal Text##Markdown")
        })
        .context("Inline R", Normal, |c| inline(c, "##R Script"))
        .context("R Chunk", Normal, |c| {
            let c = chunk_end(c);
            let c = if quarto { options(c) } else { c };
            c.include("##R Script")
        })
        .context("Bash Chunk", Normal, |c| {
            block_end(c)
                .include("##Bash")
                .fallthrough(Push("Command##Bash"))
        })
        .context("Plain Chunk", Information, block_end);

    let lang = if quarto {
        lang.context("Inline Python", Normal, |c| inline(c, "##Python"))
            .context("R Code", Normal, |c| {
                options(block_end(c)).include("##R Script")
            })
            .context("Python Code", Normal, |c| {
                options(block_end(c)).include("##Python")
            })
            .context("Python Chunk", Normal, |c| {
                options(chunk_end(c)).include("##Python")
            })
    } else {
        lang
    };
    lang.build()
}

#[cold]
fn options(c: Ctx) -> Ctx {
    c.rule_with(M::Re(r"#\|.*"), Comment, Stay, opts().first_non_space())
}

#[cold]
fn inline(c: Ctx, syntax: &'static str) -> Ctx {
    c.rule(M::Char('`'), RegionMarker, Pop(1))
        .include(syntax)
        .line_end(Pop(1))
}

#[cold]
fn fence(c: Ctx, pattern: &'static str, attr: TokenType, chunk: &'static str) -> Ctx {
    c.rule_with(M::Re(pattern), attr, Push(chunk), opts().first_non_space())
}

/// The end of a `{r}` or `{python}` chunk: the opening run and more
/// backticks.
#[cold]
fn chunk_end(c: Ctx) -> Ctx {
    fence_end(c, r"%1`*(?=[ \t]*$)", RegionMarker)
}

/// The end of a fenced code block: the opening run and more backticks or
/// tildes.
#[cold]
fn block_end(c: Ctx) -> Ctx {
    fence_end(c, r"%1[`~]*(?=[ \t]*$)", Information)
}

#[cold]
fn fence_end(c: Ctx, pattern: &'static str, attr: TokenType) -> Ctx {
    c.dynamic().rule_with(
        M::Re(pattern),
        attr,
        Pop(1),
        opts().dynamic().first_non_space(),
    )
}

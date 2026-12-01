//! Clean-room sed syntax.

use super::{Lang, M, Switch::*, common, opts};
use crate::syntax::Syntax;
use crate::token::TokenType::*;

#[cold]
pub(crate) fn syntax() -> Syntax {
    let delimiter = opts().dynamic();
    let lang = Lang::new(super::SED)
        .context("Normal", Normal, |c| {
            common::hash_comment(c)
                .rule(M::Re(r"([/])|\\([^\s])"), Constant, Push("Address"))
                .rule(M::AnyOf("$!"), Function, Stay)
                .rule(M::Re(r"[0-9]+"), DecVal, Stay)
                .rule(M::Char('s'), Keyword, Push("Substitute"))
                .rule(M::Char('y'), Keyword, Push("Transliterate"))
                .rule(M::AnyOf("aic"), Keyword, Push("Text Start"))
                .rule(M::AnyOf("btT"), Keyword, Push("Label Argument"))
                .rule(M::Char(':'), ControlFlow, Push("Label Argument"))
                .rule(M::AnyOf("rRwW"), Keyword, Push("File"))
                .rule(M::Char('e'), Keyword, Push("Shell"))
                .rule(M::AnyOf("dDFgGhHlnNpPqQvxz="), Keyword, Stay)
        })
        .context("Address", String, |c| {
            c.dynamic()
                .rule_with(M::Char('1'), Constant, Pop(1), delimiter)
                .rule_with(M::Char('2'), Constant, Pop(1), delimiter)
                .include("Pattern Rules")
                .line_end(Pop(1))
        })
        .context("Substitute", Normal, |c| {
            c.rule(M::Re(r"(.)"), Constant, PopPush(1, "Pattern"))
                .line_end(Pop(1))
        })
        .context("Transliterate", Normal, |c| {
            c.rule(
                M::Re(r"(.)"),
                Constant,
                PopPush(1, "Transliteration Pattern"),
            )
            .line_end(Pop(1))
        })
        .context("Pattern", String, |c| {
            c.dynamic()
                .rule_with(
                    M::Re(r"(%1)"),
                    Constant,
                    PopPush(1, "Replacement"),
                    delimiter,
                )
                .rule(M::Str(r"\("), Char, PopPush(1, "Grouped Pattern"))
                .include("Pattern Rules")
                .line_end(Pop(1))
        })
        .context("Pattern Rules", String, |c| {
            c.rule(M::Re(r"\\[()]"), Char, Stay)
                .rule(M::Re(r"\\."), Char, Stay)
                .rule(M::AnyOf("^$[]"), SpecialChar, Stay)
        })
        .context("Grouped Pattern", String, |c| {
            c.rule(M::Re(r"\\[0-9]|&"), SpecialChar, Stay)
                .rule(M::Char('|'), SpecialString, Stay)
                .include("Pattern Rules")
                .line_end(Pop(1))
        })
        .context("Replacement", String, |c| {
            c.dynamic()
                .rule_with(M::Char('1'), Constant, PopPush(1, "Flags"), delimiter)
                .rule(M::Re(r"\\[0-9]|&"), SpecialChar, Stay)
                .rule(M::Re(r"\\."), Char, Stay)
                .line_end(Pop(1))
        })
        .context("Transliteration Pattern", String, |c| {
            c.dynamic()
                .rule_with(
                    M::Re(r"(%1)"),
                    Constant,
                    PopPush(1, "Transliteration Replacement"),
                    delimiter,
                )
                .rule(M::Re(r"\\."), Char, Stay)
                .line_end(Pop(1))
        })
        .context("Transliteration Replacement", String, |c| {
            c.dynamic()
                .rule_with(M::Char('1'), Constant, Pop(1), delimiter)
                .rule(M::Re(r"\\."), Char, Stay)
                .line_end(Pop(1))
        })
        .context("Flags", Normal, |c| {
            c.rule(M::Char('w'), DataType, PopPush(1, "File"))
                .rule(M::Char('e'), DataType, PopPush(1, "Shell"))
                .rule(M::AnyOf("giImMp"), DataType, Stay)
                .rule(M::Re(r"[0-9]+"), DecVal, Stay)
                .fallthrough(Pop(1))
        })
        .context("File", BaseN, |c| {
            c.rule(M::Spaces, Normal, Stay)
                .rule(M::Re(r"\S.*"), BaseN, Stay)
                .line_end(Pop(1))
        })
        .context("Shell", Preprocessor, |c| c.line_end(Pop(1)))
        .context("Label Argument", Normal, |c| {
            c.rule(M::Spaces, Normal, Stay)
                .rule(M::Re(r"[^\s;]+"), ControlFlow, PopPush(1, "After Label"))
                .line_end(Pop(1))
        })
        .context("After Label", Error, |c| {
            c.rule(M::Spaces, Normal, Stay).line_end(Pop(1))
        })
        .context("Text Start", Normal, |c| {
            c.rule(M::Spaces, Normal, Stay)
                .rule(M::LineContinue('\\'), Attribute, PopPush(1, "Text"))
                .fallthrough(PopPush(1, "Text"))
                .line_end(Pop(1))
        })
        .context("Text", Import, |c| {
            c.rule(M::LineContinue('\\'), Attribute, Stay)
                .line_end(Pop(1))
        });
    common::hash_comment_context(lang).build()
}

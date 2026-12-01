//! Clean-room Matlab syntax.

use super::{Ctx, Lang, M, Switch::*, common};
use crate::syntax::Syntax;
use crate::token::TokenType::*;

#[cold]
pub(crate) fn syntax() -> Syntax {
    let lang = Lang::new(super::MATLAB)
        .list("keywords", KEYWORDS)
        .context("Normal", Normal, code)
        .context("After Value", Normal, |c| {
            c.rule(M::Char('\''), Operator, Stay).fallthrough(Pop(1))
        });
    let lang = common::line_comment_context(lang, "Comment");
    let lang = common::quoted(
        lang,
        "Single Quote",
        '\'',
        SpecialString,
        Some(("''", SpecialString)),
    );
    common::quoted(lang, "Double Quote", '"', String, Some((r#""""#, String))).build()
}

#[cold]
fn code(c: Ctx) -> Ctx {
    common::line_comment(c, "%", "Comment")
        .rule(M::Re(r"!.*"), BaseN, Stay)
        .rule(M::Kw("keywords"), Keyword, Stay)
        .rule(M::Str("..."), Operator, Stay)
        .rule(
            M::Re(r"(?:[0-9]+(?:\.[0-9]+)?|\.[0-9]+)(?:[Ee][+-]?[0-9]+)?[ij]?"),
            Float,
            Push("After Value"),
        )
        .rule(M::Ident, Variable, Push("After Value"))
        .rule(M::AnyOf(")]}"), Normal, Push("After Value"))
        .rule(M::Str(".'"), Operator, Stay)
        .rule(M::Char('\''), SpecialString, Push("Single Quote"))
        .rule(M::Char('"'), String, Push("Double Quote"))
        .rule(M::AnyOf("&|<>=~+*/\\^:;,@-"), Operator, Stay)
        .rule(M::Re(r"\.[*/\\^]"), Operator, Stay)
}

const KEYWORDS: &[&str] = &[
    "break",
    "case",
    "catch",
    "classdef",
    "continue",
    "else",
    "elseif",
    "end",
    "events",
    "for",
    "function",
    "global",
    "if",
    "methods",
    "otherwise",
    "parfor",
    "persistent",
    "properties",
    "return",
    "spmd",
    "switch",
    "try",
    "while",
];

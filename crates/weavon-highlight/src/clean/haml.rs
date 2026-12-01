//! Clean-room Haml syntax.

use super::{Ctx, Lang, M, Switch::*, opts};
use crate::syntax::Syntax;
use crate::token::TokenType::*;

#[cold]
pub(crate) fn syntax() -> Syntax {
    Lang::new(super::HAML)
        .context("Normal", Normal, |c| {
            c.rule_with(M::Re(r"!!!.*"), DataType, Stay, opts().first_non_space())
                .rule_with(
                    M::Re(r"(?:-#|/).*"),
                    Comment,
                    Stay,
                    opts().first_non_space(),
                )
                .rule(M::Re(r"^([ \t]*):css\b[ \t]*$"), Other, Push("CSS Filter"))
                .rule(
                    M::Re(r"^([ \t]*):ruby\b[ \t]*$"),
                    Other,
                    Push("Ruby Filter"),
                )
                .rule(
                    M::Re(r"^([ \t]*):[a-z]+[ \t]*$"),
                    Other,
                    Push("Plain Filter"),
                )
                .rule_with(
                    M::Re(r"%[A-Za-z][\w:-]*[!&]?="),
                    Keyword,
                    Push("Ruby Line"),
                    opts().first_non_space(),
                )
                .rule_with(
                    M::Re(r"%[A-Za-z][\w:-]*"),
                    Keyword,
                    Push("Tag"),
                    opts().first_non_space(),
                )
                .rule_with(
                    M::Re(r"[!&]?=|-"),
                    Keyword,
                    Push("Ruby Line"),
                    opts().first_non_space(),
                )
                .rule_with(
                    M::Re(r"\.[A-Za-z_][\w-]*"),
                    DecVal,
                    Push("Tag"),
                    opts().first_non_space(),
                )
                .rule_with(
                    M::Re(r"#[A-Za-z_][\w.-]*"),
                    Float,
                    Push("Tag"),
                    opts().first_non_space(),
                )
                .rule(M::Str("#{"), SpecialChar, Push("Interpolation"))
        })
        .context("Tag", Normal, |c| {
            c.rule(M::Re(r"#[A-Za-z_][\w.-]*"), Float, Stay)
                .rule(M::Re(r"\.[A-Za-z_][\w-]*"), DecVal, Stay)
                .rule(M::AnyOf("/><"), Keyword, Stay)
                .rule(M::Char('{'), Preprocessor, Push("Ruby Attributes"))
                .rule(M::Char('('), Preprocessor, Push("HTML Attributes"))
                .fallthrough(PopPush(1, "Text"))
                .line_end(Pop(1))
        })
        .context("Text", Normal, |c| {
            c.rule(M::Str("#{"), SpecialChar, Push("Interpolation"))
                .line_end(Pop(1))
        })
        .context("HTML Attributes", Normal, |c| {
            c.rule(M::Char(')'), Preprocessor, Pop(1))
                .rule(M::Char('='), Operator, Stay)
                .rule(M::Char('"'), String, Push("HTML String"))
                .rule(M::Char('\''), String, Push("Single HTML String"))
        })
        .context("HTML String", String, |c| {
            c.rule(M::Char('"'), String, Pop(1)).rule(
                M::Str("#{"),
                SpecialChar,
                Push("Interpolation"),
            )
        })
        .context("Single HTML String", String, |c| {
            c.rule(M::Char('\''), String, Pop(1))
        })
        .context("Ruby Attributes", Normal, |c| {
            c.rule(M::Char('}'), Preprocessor, Pop(1))
                .include("Ruby Rules")
        })
        .context("Ruby Line", Normal, |c| {
            c.include("Ruby Rules").line_end(Pop(1))
        })
        .context("Ruby Rules", Normal, |c| {
            c.rule(M::Str("#{"), SpecialChar, Push("Interpolation"))
                .rule(M::Re(r"\.[A-Za-z_]\w*[?!]?"), Attribute, Stay)
                .include("Expr##Ruby")
        })
        .context("Interpolation", Normal, |c| {
            c.rule(M::Char('}'), SpecialChar, Pop(1))
                .include("Expr##Ruby")
        })
        .context("CSS Filter", Normal, |c| filter(c).include("##CSS"))
        .context("Ruby Filter", Normal, |c| filter(c).include("##Ruby"))
        .context("Plain Filter", Normal, filter)
        .build()
}

#[cold]
fn filter(c: Ctx) -> Ctx {
    c.dynamic().rule_with(
        M::Re(r"^(?!%1[ \t])[ \t]*\S"),
        Normal,
        Pop(1),
        opts().dynamic().lookahead(),
    )
}

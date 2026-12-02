//! Clean-room Hamlet syntax.

use super::{Lang, M, Switch::*, opts};
use crate::syntax::Syntax;
use crate::token::TokenType::*;

#[cold]
pub(crate) fn syntax() -> Syntax {
    Lang::new(super::HAMLET)
        .context("Normal", Normal, |c| {
            c.rule(M::Str("<!--"), Normal, Push("HTML Comment"))
                .rule_with(
                    M::Char('$'),
                    Keyword,
                    Push("Directive"),
                    opts().first_non_space(),
                )
                .rule(M::Re(r"<[A-Za-z][\w:-]*"), Keyword, Push("Tag"))
                .rule(M::Str("_{"), Keyword, Push("Message"))
                .rule(M::Re(r"[#^]\{|@\??\{"), Keyword, Push("Interpolation"))
        })
        .context("HTML Comment", Normal, |c| {
            c.rule(M::Str("-->"), Normal, Pop(1))
        })
        .context("Directive", Error, |c| {
            c.rule(M::Spaces, Normal, Stay).line_end(Pop(1))
        })
        .context("Tag", Error, |c| {
            c.rule(M::Char('>'), Keyword, Pop(1))
                .rule(M::Spaces, Keyword, Stay)
                .rule(M::Re(r"\.[A-Za-z_][\w-]*"), String, Stay)
                .rule(M::Re(r#""[^"]*"|'[^']*'"#), String, Stay)
                .rule(M::Re(r":[^:\s>]+:"), Error, Stay)
                .rule(M::Re(r"[^\s>]+"), Error, Stay)
                .line_end(Pop(1))
        })
        .context("Message", Normal, |c| {
            c.rule(M::Char('}'), Keyword, Pop(1))
                .rule(M::Re(r"[A-Z][\w']*"), DataType, Stay)
        })
        .context("Interpolation", Normal, |c| {
            c.rule(M::Char('}'), Keyword, Pop(1))
        })
        .build()
}

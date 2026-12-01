//! Clean-room Diff syntax.

use super::{Lang, M, Switch::*};
use crate::syntax::Syntax;
use crate::token::TokenType::*;

#[cold]
pub(crate) fn syntax() -> Syntax {
    Lang::new(super::DIFF)
        .context("Normal", Normal, |c| {
            c.rule(M::Re(r"^diff(?:\s.*|$)"), Keyword, Push("Unified Diff"))
                .rule(M::Re(r"^Only in [^:]+:.*"), Keyword, Stay)
                .rule(M::Re(r"^\*{3} [0-9,]+ \*{4}.*"), DataType, Stay)
                .rule(M::Re(r"^\*{3,}$"), DataType, Stay)
                .rule(M::Re(r"^\*{3} .*"), Keyword, Push("Context Diff"))
                .include("Headers")
                .rule(M::Re(r"^--- .*"), Keyword, Stay)
                .include("Changes")
        })
        .context("Unified Diff", Normal, |c| {
            c.rule(M::Re(r"^index .*"), Normal, Stay)
                .rule(M::Re(r"^--- .*"), DataType, Pop(1))
                .fallthrough(Pop(1))
        })
        .context("Headers", Normal, |c| {
            c.rule(M::Re(r"^(?:\+\+\+|@@).*"), DataType, Stay).rule(
                M::Re(r"^\d+(?:,\d+)?[acd]\d+(?:,\d+)?$"),
                DataType,
                Stay,
            )
        })
        .context("Context Diff", Normal, |c| {
            c.rule(M::Re(r"^--- .*"), Keyword, Pop(1))
                .include("Headers")
                .include("Changes")
                .fallthrough(Pop(1))
        })
        .context("Changes", Normal, |c| {
            c.rule(M::Re(r"^[+>].*"), Variable, Stay)
                .rule(M::Re(r"^[-!<].*"), String, Stay)
        })
        .build()
}

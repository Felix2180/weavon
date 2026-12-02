//! Clean-room dot syntax.

use super::{Lang, M, Switch::*, common};
use crate::syntax::Syntax;
use crate::token::TokenType::*;

const KEYWORDS: &[&str] = &["digraph", "edge", "node", "subgraph"];
const ATTRIBUTES: &[&str] = &[
    "URL",
    "arrowhead",
    "arrowtail",
    "bgcolor",
    "color",
    "dir",
    "fillcolor",
    "fontcolor",
    "fontname",
    "fontsize",
    "height",
    "label",
    "margin",
    "nodesep",
    "rank",
    "rankdir",
    "ranksep",
    "shape",
    "size",
    "style",
    "weight",
    "width",
];

#[cold]
pub(crate) fn syntax() -> Syntax {
    let lang = Lang::new(super::DOT)
        .list("keywords", KEYWORDS)
        .list("attributes", ATTRIBUTES)
        .context("Normal", Normal, |c| c.include("Graph Rules"))
        .context("Graph", Comment, |c| {
            c.rule(M::Char('}'), Other, Pop(1)).include("Graph Rules")
        })
        .context("Graph Rules", Normal, |c| {
            common::slash_comments(c)
                .rule(M::Char('{'), Other, Push("Graph"))
                .rule(M::Str("->"), Other, Stay)
                .rule(M::AnyOf("[]=;}"), Other, Stay)
                .rule(M::Char('"'), String, Push("String"))
                .rule(M::Re(r"-?(?:[0-9]+(?:\.[0-9]*)?|\.[0-9]+)"), DecVal, Stay)
                .rule(M::Kw("keywords"), Keyword, Stay)
                .rule(M::Kw("attributes"), Attribute, Stay)
                .rule(M::Ident, Variable, Stay)
        });
    common::quoted_multiline(
        common::slash_comment_contexts(lang),
        "String",
        '"',
        String,
        Some((r"\\.", SpecialChar)),
    )
    .build()
}

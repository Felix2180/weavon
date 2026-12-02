//! Clean-room BibTeX syntax.

use super::{Ctx, Lang, M, Switch::*, opts};
use crate::syntax::Syntax;
use crate::token::TokenType::*;

#[cold]
pub(crate) fn syntax() -> Syntax {
    Lang::new(super::BIBTEX)
        .weak_delims("@")
        .list("entries", ENTRIES)
        .context("Normal", Comment, |c| {
            c.rule_with(M::Word("@comment"), Comment, Stay, opts().insensitive())
                .rule_with(
                    M::Word("@string"),
                    Function,
                    Push("Preamble"),
                    opts().insensitive(),
                )
                .rule_with(
                    M::Word("@preamble"),
                    Function,
                    Push("Preamble"),
                    opts().insensitive(),
                )
                .rule(M::KwI("entries"), Variable, Push("Entry Start"))
        })
        .context("Entry Start", Normal, |c| {
            c.rule(M::AnyOf("{("), Normal, PopPush(1, "Key"))
                .rule(M::Spaces, Normal, Stay)
                .fallthrough(Pop(1))
        })
        .context("Key", Normal, |c| {
            c.rule(M::Re(r"[^\s,{}()]+"), Other, Stay)
                .rule(M::Char(','), Normal, PopPush(1, "Entry"))
                .rule(M::AnyOf("})"), Normal, Pop(1))
        })
        .context("Entry", Normal, |c| {
            c.rule(M::AnyOf("})"), Normal, Pop(1))
                .rule(M::Re(r"[A-Za-z_]\w*(?:-[A-Za-z_][\w-]*)?"), DataType, Stay)
                .rule(M::Char('='), Normal, Push("Value"))
                .rule(M::Char('%'), Comment, Push("Comment"))
                .rule(M::Ident, Normal, Stay)
        })
        .context("Value", Normal, |c| {
            c.rule(M::Char(','), Normal, Pop(1))
                .rule_with(M::AnyOf("})"), Normal, Pop(1), opts().lookahead())
                .rule(M::Char('{'), Normal, Push("Braces"))
                .rule(M::Char('"'), Normal, Push("Quoted Value"))
                .rule(M::Ident, String, Stay)
                .include("TeX")
        })
        .context("Braces", Normal, |c| braces(c).include("TeX"))
        .context("Quoted Value", String, |c| {
            c.include("TeX").rule(M::Char('"'), Normal, Pop(1))
        })
        .context("Preamble", Normal, |c| {
            c.rule(M::AnyOf("{("), Normal, PopPush(1, "Preamble Body"))
                .rule(M::Spaces, Normal, Stay)
                .fallthrough(Pop(1))
        })
        .context("Preamble Body", Normal, |c| braces(c).include("TeX"))
        .context("TeX", Normal, |c| {
            c.rule(M::Re(r"\\(?:[A-Za-z]+|[^\s])"), Char, Stay)
        })
        .context("Comment", Comment, |c| c.line_end(Pop(1)))
        .build()
}

#[cold]
fn braces(c: Ctx) -> Ctx {
    c.rule(M::Char('{'), Normal, Push("Braces"))
        .rule(M::AnyOf("})"), Normal, Pop(1))
}

const ENTRIES: &[&str] = &[
    "@article",
    "@book",
    "@booklet",
    "@conference",
    "@electronic",
    "@inbook",
    "@incollection",
    "@inproceedings",
    "@manual",
    "@mastersthesis",
    "@misc",
    "@online",
    "@patent",
    "@phdthesis",
    "@proceedings",
    "@software",
    "@techreport",
    "@thesis",
    "@unpublished",
];

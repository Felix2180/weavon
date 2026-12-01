//! Clean-room DTD syntax.

use super::{Ctx, Lang, M, Switch::*};
use crate::syntax::Syntax;
use crate::token::TokenType::*;

#[cold]
pub(crate) fn syntax() -> Syntax {
    Lang::new(super::DTD)
        .weak_delims("#")
        .list("keywords", KEYWORDS)
        .context("Normal", Normal, |c| c.include("Declarations"))
        .context("Declarations", Normal, |c| {
            c.rule(M::Str("<!--"), Comment, Push("Comment##HTML"))
                .rule(M::Str("<?xml"), Keyword, Push("XML Declaration"))
                .rule(M::Word("<!ELEMENT"), DataType, Push("Declaration"))
                .rule(M::Word("<!ATTLIST"), DataType, Push("Declaration"))
                .rule(M::Word("<!ENTITY"), DataType, Push("Declaration"))
                .rule(M::Word("<!NOTATION"), DataType, Push("Declaration"))
                .rule(M::Str("<![INCLUDE["), ControlFlow, Push("Included"))
                .rule(M::Str("<![IGNORE["), ControlFlow, Push("Ignored"))
                .include("References")
        })
        .context("XML Declaration", Normal, |c| {
            c.rule(M::Str("?>"), Keyword, Pop(1))
        })
        .context("Included", Normal, |c| {
            c.rule(M::Str("]]>"), ControlFlow, Pop(1))
                .include("Declarations")
        })
        .context("Ignored", Normal, |c| {
            c.rule(M::Str("]]>"), ControlFlow, Pop(1))
                .rule(M::Str("<!["), Normal, Push("Ignored"))
        })
        .context("Declaration", Normal, |c| {
            c.rule(M::Char('>'), DataType, Pop(1))
                .rule(M::Kw("keywords"), Keyword, Stay)
                .rule(M::Re(r"%[ \t]+"), DecVal, Stay)
                .include("References")
                .rule(M::AnyOf("(),|"), DecVal, Stay)
                .rule(M::AnyOf("+?*"), Float, Stay)
                .rule(M::Char('"'), String, Push("Double Quoted"))
                .rule(M::Char('\''), String, Push("Single Quoted"))
                .rule(M::Re(r"[A-Za-z_:][\w.:-]*"), Function, Stay)
        })
        .context("Double Quoted", String, |c| quoted(c, '"'))
        .context("Single Quoted", String, |c| quoted(c, '\''))
        .context("References", Normal, |c| {
            c.rule(M::Re(r"%[A-Za-z_:][\w.:-]*;"), DecVal, Stay)
                .include("Entity References##HTML")
        })
        .build()
}

#[cold]
fn quoted(c: Ctx, quote: char) -> Ctx {
    c.rule(M::Char(quote), String, Pop(1)).include("References")
}

const KEYWORDS: &[&str] = &[
    "#FIXED",
    "#IMPLIED",
    "#PCDATA",
    "#REQUIRED",
    "ANY",
    "CDATA",
    "EMPTY",
    "ENTITIES",
    "ENTITY",
    "ID",
    "IDREF",
    "IDREFS",
    "NDATA",
    "NMTOKEN",
    "NMTOKENS",
    "NOTATION",
    "PUBLIC",
    "SYSTEM",
];

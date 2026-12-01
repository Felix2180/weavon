//! Clean-room XSLT syntax.

use super::{Ctx, Lang, M, Switch, Switch::*};
use crate::syntax::Syntax;
use crate::token::TokenType::{self, *};

#[cold]
pub(crate) fn syntax() -> Syntax {
    Lang::new(super::XSLT)
        .weak_delims(":-")
        .list("elements", ELEMENTS)
        .list("xpath attributes", XPATH_ATTRIBUTES)
        .context("Normal", Normal, |c| {
            c.rule(M::Str("<!--"), Comment, Push("Comment##HTML"))
                .rule(M::Str("<?"), Function, Push("Processing Instruction"))
                .rule(M::Re(r"</?(?=[A-Za-z_])"), Keyword, Push("Element"))
                .include("Entity References##HTML")
        })
        .context("Element", Keyword, |c| {
            c.rule(M::Kw("elements"), BuiltIn, PopPush(1, "Stylesheet Tag"))
                .rule(M::Re(r"[A-Za-z_][\w.-]*"), Keyword, PopPush(1, "Tag"))
                .fallthrough(Pop(1))
        })
        .context("Stylesheet Tag", Other, |c| {
            attributes(
                c.rule(M::Spaces, Other, Stay).rule(
                    M::Kw("xpath attributes"),
                    Other,
                    Push("XPath Equals"),
                ),
                M::Re("/?>"),
                Keyword,
            )
        })
        .context("Tag", Other, |c| attributes(c, M::Re("/?>"), Keyword))
        .context("Processing Instruction", Keyword, |c| {
            c.rule(M::Ident, Keyword, PopPush(1, "Processing Attributes"))
        })
        .context("Processing Attributes", Other, |c| {
            attributes(c, M::Str("?>"), Function)
        })
        .context("XPath Equals", Other, |c| {
            c.rule(M::Spaces, Other, Stay)
                .rule(M::Char('='), Other, PopPush(1, "XPath Value"))
                .fallthrough(Pop(1))
        })
        .context("XPath Value", Other, |c| {
            c.rule(M::Spaces, Other, Stay)
                .rule(M::Char('"'), Variable, PopPush(1, "Double XPath"))
                .rule(M::Char('\''), Variable, PopPush(1, "Single XPath"))
                .fallthrough(Pop(1))
        })
        .context("Double XPath", Variable, |c| {
            xpath(c, '"', '\'', "Single String")
        })
        .context("Single XPath", Variable, |c| {
            xpath(c, '\'', '"', "Double String")
        })
        .context("Double String", String, |c| string(c, '"', Pop(1)))
        .context("Single String", String, |c| string(c, '\'', Pop(1)))
        .build()
}

#[cold]
fn attributes(c: Ctx, end: M, attr: TokenType) -> Ctx {
    c.rule(end, attr, Pop(1))
        .rule(M::Char('"'), String, Push("Double String"))
        .rule(M::Char('\''), String, Push("Single String"))
}

#[cold]
fn xpath(c: Ctx, outer: char, inner: char, target: &'static str) -> Ctx {
    c.rule(M::Char(inner), String, Push(target))
        .rule(M::Char(outer), Variable, Pop(1))
        .include("Entity References##HTML")
}

#[cold]
fn string(c: Ctx, quote: char, close: Switch) -> Ctx {
    c.rule(M::Char(quote), String, close)
        .include("Entity References##HTML")
}

const ELEMENTS: &[&str] = &[
    "xsl:apply-imports",
    "xsl:apply-templates",
    "xsl:attribute",
    "xsl:call-template",
    "xsl:choose",
    "xsl:comment",
    "xsl:copy",
    "xsl:copy-of",
    "xsl:element",
    "xsl:for-each",
    "xsl:for-each-group",
    "xsl:function",
    "xsl:if",
    "xsl:import",
    "xsl:include",
    "xsl:key",
    "xsl:message",
    "xsl:namespace",
    "xsl:number",
    "xsl:otherwise",
    "xsl:output",
    "xsl:param",
    "xsl:result-document",
    "xsl:sequence",
    "xsl:sort",
    "xsl:stylesheet",
    "xsl:template",
    "xsl:text",
    "xsl:transform",
    "xsl:value-of",
    "xsl:variable",
    "xsl:when",
    "xsl:with-param",
];

const XPATH_ATTRIBUTES: &[&str] = &[
    "count",
    "from",
    "group-adjacent",
    "group-by",
    "group-ending-with",
    "group-starting-with",
    "match",
    "select",
    "test",
    "use",
    "value",
];

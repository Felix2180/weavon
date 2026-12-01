//! Clean-room RHTML syntax.

use super::{Ctx, Lang, M, Switch, Switch::*, opts};
use crate::syntax::Syntax;
use crate::token::TokenType::*;

#[cold]
pub(crate) fn syntax() -> Syntax {
    let lang = Lang::new(super::RHTML)
        .weak_delims("?!")
        .list("keywords", KEYWORDS)
        .list("functions", FUNCTIONS)
        .list("values", VALUES)
        .context("Normal", Normal, |c| {
            erb(c)
                .rule(M::Str("<!--"), Comment, Push("Comment##HTML"))
                .rule_with(
                    M::Re(r"<!DOCTYPE[ \t]*"),
                    DataType,
                    Push("Doctype"),
                    opts().insensitive(),
                )
                .rule_with(
                    M::Re(r"<script\b"),
                    Keyword,
                    Push("Script Tag"),
                    opts().insensitive(),
                )
                .rule_with(
                    M::Re(r"<style\b"),
                    Keyword,
                    Push("Style Tag"),
                    opts().insensitive(),
                )
                .rule(M::Re(r"</?[A-Za-z][\w:.-]*"), Keyword, Push("Tag"))
                .include("Entity References##HTML")
        })
        .context("Doctype", Normal, |c| {
            c.rule(M::Char('>'), DataType, Pop(1))
        })
        .context("Tag", Error, |c| attributes(c, Pop(1)))
        .context("Script Tag", Error, |c| attributes(c, PopPush(1, "Script")))
        .context("Style Tag", Error, |c| attributes(c, PopPush(1, "Style")))
        .context("Double Quoted Attribute", String, |c| {
            quoted_attribute(c, '"')
        })
        .context("Single Quoted Attribute", String, |c| {
            quoted_attribute(c, '\'')
        })
        .context("Script", Normal, |c| {
            erb(end_tag(c, r"</script\b")).include("Normal##JavaScript")
        })
        .context("Style", Normal, |c| {
            erb(end_tag(c, r"</style\b")).include("##CSS")
        })
        .context("Ruby", Extension, |c| {
            c.rule(M::Str("-%>"), DataType, Pop(1))
                .rule(M::Str("%>"), DataType, Pop(1))
                .rule(M::Re(r"[ \t]*else[ \t]+(?=-?%>)"), Keyword, Stay)
                .rule(M::Spaces, Extension, Stay)
                .rule(M::Kw("keywords"), Keyword, Stay)
                .rule(M::Re(r"\.[A-Za-z_]\w*[?!]?"), Attribute, Stay)
                .rule(M::Char('#'), Extension, Stay)
                .rule(M::Str("%="), Char, Stay)
                .rule(M::Char('|'), Char, Stay)
                .rule(M::Kw("functions"), Function, Stay)
                .rule(M::Kw("values"), DecVal, Stay)
                .rule(M::Re(r"[A-Z][A-Z0-9_]*\b"), Constant, Stay)
                .rule(M::Re(r"[A-Z]\w*"), DataType, Stay)
                .rule(
                    M::Re(r"0[xX][0-9a-fA-F_]+|0[bB][01_]+|0[0-7_]+"),
                    BaseN,
                    Stay,
                )
                .rule(
                    M::Re(r"[0-9][0-9_]*\.[0-9][0-9_]*(?:[eE][+-]?[0-9]+)?"),
                    Float,
                    Stay,
                )
                .rule(M::Re(r"[0-9][0-9_]*"), DecVal, Stay)
                .rule(M::Char(')'), Extension, Stay)
                .rule(M::Re(r"[a-z_]\w*[?!]?"), Extension, Stay)
                .include("Expr##Ruby")
        });
    lang.build()
}

#[cold]
fn erb(c: Ctx) -> Ctx {
    c.rule(M::Re(r"<%[-=]?"), DataType, Push("Ruby"))
}

/// The end tag of a `script` or `style` block. The tag ends at its `>`, as
/// the attributes of a tag do.
#[cold]
fn end_tag(c: Ctx, pattern: &'static str) -> Ctx {
    c.rule_with(
        M::Re(pattern),
        Keyword,
        PopPush(1, "Tag"),
        opts().insensitive(),
    )
}

#[cold]
fn attributes(c: Ctx, close: Switch) -> Ctx {
    erb(c
        .rule(M::Str("/>"), Keyword, Pop(1))
        .rule(M::Char('>'), Keyword, close))
    .rule(M::Spaces, Normal, Stay)
    .rule(M::Char('='), Other, Stay)
    .rule(M::Char('"'), String, Push("Double Quoted Attribute"))
    .rule(M::Char('\''), String, Push("Single Quoted Attribute"))
}

#[cold]
fn quoted_attribute(c: Ctx, quote: char) -> Ctx {
    erb(c.rule(M::Char(quote), String, Pop(1))).include("Entity References##HTML")
}

const KEYWORDS: &[&str] = &[
    "BEGIN", "END", "alias", "and", "begin", "break", "case", "class", "def", "defined?", "do",
    "else", "elsif", "end", "ensure", "for", "if", "in", "module", "next", "not", "or", "redo",
    "rescue", "retry", "return", "then", "undef", "unless", "until", "when", "while", "yield",
];

const FUNCTIONS: &[&str] = &[
    "abort", "eval", "exit", "fail", "p", "print", "puts", "raise", "require", "warn",
];

const VALUES: &[&str] = &[
    "__FILE__", "__LINE__", "false", "nil", "self", "super", "true",
];

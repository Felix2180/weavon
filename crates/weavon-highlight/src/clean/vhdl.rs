//! Clean-room VHDL syntax.

use super::{Ctx, Lang, M, Switch::*, common, opts};
use crate::syntax::Syntax;
use crate::token::TokenType::*;

#[cold]
pub(crate) fn syntax() -> Syntax {
    let lang = Lang::new(super::VHDL)
        .list("keywords", KEYWORDS)
        .list("types", TYPES)
        .list("control", CONTROL)
        .list("other", OTHER_WORDS)
        .context("Normal", Normal, |c| {
            c.rule_with(
                M::Re(r"end(?:[ \t]+\w+)?(?:[ \t]+\w+)?[ \t]*;"),
                ControlFlow,
                Stay,
                opts().insensitive(),
            )
            .rule_with(
                M::Re(r"(?:entity|architecture|component|configuration|package)\b"),
                ControlFlow,
                Push("Declaration"),
                opts().insensitive(),
            )
            .rule_with(
                M::Re(r"process\b"),
                SpecialChar,
                Push("Process"),
                opts().insensitive(),
            )
            .include("Code")
        })
        .context("Process", Normal, |c| {
            c.rule_with(
                M::Re(r"end[ \t]+process\b(?:[ \t]+\w+)?[ \t]*;"),
                SpecialChar,
                Pop(1),
                opts().insensitive(),
            )
            .rule_with(M::Word("begin"), SpecialChar, Stay, opts().insensitive())
            .rule_with(
                M::Re(r"end(?:[ \t]+\w+)?[ \t]*;"),
                ControlFlow,
                Stay,
                opts().insensitive(),
            )
            .include("Code")
        })
        .context("Declaration", Normal, |c| {
            c.rule(M::Spaces, Normal, Stay)
                .rule(M::Ident, DecVal, Pop(1))
                .fallthrough(Pop(1))
        })
        .context("Code", Normal, code)
        .context("Entity Name", Normal, |c| {
            c.rule(M::Spaces, Normal, Stay)
                .rule(M::Ident, Function, Pop(1))
                .fallthrough(Pop(1))
        })
        .context("Type", Normal, |c| {
            c.rule_with(M::Word("is"), Other, Pop(1), opts().insensitive())
                .include("Code")
                .line_end(Pop(1))
        })
        .context("Choice", Normal, |c| {
            c.rule(M::Spaces, Normal, Stay)
                .rule_with(M::Word("others"), Keyword, Pop(1), opts().insensitive())
                .fallthrough(Pop(1))
        })
        .context("Based Value", Normal, |c| {
            c.rule(M::Char('#'), Other, Pop(1))
                .rule(M::Re(r"[0-9a-fA-F_]+"), BaseN, Stay)
                .rule(M::Char('.'), Other, Stay)
                .fallthrough(Pop(1))
        });
    let lang = common::line_comment_context(lang, "Comment");
    common::quoted(lang, "String", '"', String, Some((r#""""#, String))).build()
}

#[cold]
fn code(c: Ctx) -> Ctx {
    common::line_comment(c, "--", "Comment")
        .rule_with(
            M::Word("of"),
            Keyword,
            Push("Entity Name"),
            opts().insensitive(),
        )
        .rule_with(M::Word("type"), Other, Push("Type"), opts().insensitive())
        .rule_with(
            M::Word("when"),
            ControlFlow,
            Push("Choice"),
            opts().insensitive(),
        )
        .rule(M::KwI("control"), ControlFlow, Stay)
        .rule(M::KwI("types"), DataType, Stay)
        .rule(M::KwI("other"), Other, Stay)
        .rule(M::KwI("keywords"), Keyword, Stay)
        .rule(M::Re(r"'[^']'"), BaseN, Stay)
        .rule(M::Char('"'), String, Push("String"))
        .rule(M::Re(r"[0-9][0-9_]*"), DecVal, Stay)
        .rule(M::Re(r"[eE][+-]?[0-9]+"), Float, Stay)
        .rule(M::Char('#'), Other, Push("Based Value"))
        .rule(M::Re(r"<=|>=|:=|=>|/=|\*\*"), Other, Stay)
        .rule(M::AnyOf(".:=,*+-&/<>"), Other, Stay)
        .rule(M::Ident, Normal, Stay)
}

const KEYWORDS: &[&str] = &[
    "abs",
    "access",
    "after",
    "alias",
    "all",
    "and",
    "array",
    "assert",
    "block",
    "body",
    "buffer",
    "bus",
    "context",
    "disconnect",
    "else",
    "end",
    "failure",
    "falling_edge",
    "false",
    "file",
    "generate",
    "generic",
    "group",
    "guarded",
    "impure",
    "in",
    "inertial",
    "inout",
    "is",
    "label",
    "library",
    "linkage",
    "literal",
    "map",
    "mod",
    "nand",
    "new",
    "nor",
    "not",
    "note",
    "null",
    "of",
    "on",
    "open",
    "or",
    "out",
    "port",
    "postponed",
    "procedure",
    "process",
    "protected",
    "pure",
    "range",
    "record",
    "register",
    "reject",
    "rem",
    "report",
    "rising_edge",
    "rol",
    "ror",
    "select",
    "severity",
    "shared",
    "sla",
    "sll",
    "sra",
    "srl",
    "subtype",
    "transport",
    "true",
    "unaffected",
    "units",
    "until",
    "use",
    "wait",
    "warning",
    "with",
    "xnor",
    "xor",
];

const TYPES: &[&str] = &[
    "bit",
    "bit_vector",
    "boolean",
    "character",
    "integer",
    "natural",
    "positive",
    "real",
    "severity_level",
    "signed",
    "std_logic",
    "std_logic_vector",
    "string",
    "time",
    "unsigned",
];

const CONTROL: &[&str] = &[
    "begin",
    "case",
    "component",
    "configuration",
    "else",
    "elsif",
    "exit",
    "for",
    "generic",
    "if",
    "loop",
    "next",
    "package",
    "port",
    "return",
    "then",
    "while",
];

const OTHER_WORDS: &[&str] = &[
    "attribute",
    "constant",
    "downto",
    "others",
    "signal",
    "to",
    "variable",
];

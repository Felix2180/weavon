//! Clean-room Groovy syntax.

use super::{Ctx, Lang, M, Switch::*, common::*, scala};
use crate::syntax::Syntax;
use crate::token::TokenType::*;

#[cold]
pub(crate) fn syntax() -> Syntax {
    let lang = Lang::new(super::GROOVY)
        .list("keywords", KEYWORDS)
        .list("control flow", CONTROL_FLOW)
        .list("builtins", BUILTINS)
        .list("types", TYPES)
        .context("Normal", Normal, |c| {
            word_list_rules(
                comments(c),
                &[
                    ("keywords", Keyword),
                    ("control flow", ControlFlow),
                    ("builtins", BuiltIn),
                    ("types", DataType),
                ],
            )
            .rule(M::Str("$/"), String, Push("Dollar Slashy"))
            .rule(M::Str("\"\"\""), String, Push("Triple Double Quote"))
            .rule(M::Str("'''"), String, Push("Triple Single Quote"))
            .rule(M::Char('"'), String, Push("Double Quote"))
            .rule(M::Char('\''), String, Push("Single Quote"))
            .rule(M::Re(r"@[A-Za-z_]\w*"), Normal, Stay)
            .rule(M::Re(r"[0-9][0-9_]*\.\.[0-9][0-9_]*"), Float, Stay)
            .rule(
                M::Re(r"(?:[0-9][0-9_]*\.[0-9_]*|\.[0-9][0-9_]*)(?:[eE][+-]?[0-9_]+)?[gGdDfF]?"),
                Float,
                Stay,
            )
            .rule(
                M::Re(r"(?:0[xX][0-9A-Fa-f_]+|0[bB][01_]+|0[0-7_]+)[lLiIgG]?\b"),
                BaseN,
                Stay,
            )
            .rule(
                M::Re(r"[0-9][0-9_]*(?:[eE][+-]?[0-9_]+[gGdDfF]?|[gGdDfF])"),
                Float,
                Stay,
            )
            .rule(M::Re(r"[0-9][0-9_]*[lLiI]?"), DecVal, Stay)
            .rule(M::Re(r"[A-Za-z_]\w*(?=\s*\()"), Function, Stay)
            .rule(M::Ident, Normal, Stay)
            .rule(M::Char('.'), Operator, Push("Member"))
            .rule(M::AnyOf("!%&(*+,-/:;<=>?[^{|~"), Operator, Push("Operand"))
            .rule(M::AnyOf(")]}"), Operator, Stay)
        })
        .context("Member", Normal, |c| {
            c.rule(M::Re(r"[A-Za-z_]\w*(?=\s*[({])"), Function, Pop(1))
                .fallthrough(Pop(1))
                .line_end(Pop(1))
        })
        .context("Operand", Normal, |c| {
            comments(c.rule(M::Spaces, Normal, Stay))
                .rule(M::Char('/'), String, PopPush(1, "Slashy"))
                .fallthrough(Pop(1))
                .line_end(Pop(1))
        })
        .context("Documentation", Normal, scala::documentation)
        .context("Doc Argument", Normal, scala::doc_argument)
        .context("Doc Param Text", Normal, scala::doc_param_text)
        .context("Double Quote", String, |c| {
            c.include("Escapes")
                .include("Interpolation Rules")
                .rule(M::Char('"'), String, Pop(1))
                .line_end(Pop(1))
        })
        .context("Single Quote", String, |c| {
            c.include("Escapes")
                .rule(M::Char('\''), String, Pop(1))
                .line_end(Pop(1))
        })
        .context("Triple Double Quote", String, |c| {
            c.include("Escapes").include("Interpolation Rules").rule(
                M::Str("\"\"\""),
                String,
                Pop(1),
            )
        })
        .context("Triple Single Quote", String, |c| {
            c.include("Escapes").rule(M::Str("'''"), String, Pop(1))
        })
        .context("Slashy", String, |c| {
            c.rule(M::Str("\\/"), String, Stay)
                .include("Escapes")
                .include("Interpolation Rules")
                .rule(M::Char('/'), String, Pop(1))
        })
        .context("Dollar Slashy", String, |c| {
            c.rule(M::Str("/$"), String, Pop(1))
                .rule(M::Str("$$"), SpecialChar, Stay)
                .rule(M::Str("$/"), SpecialChar, Stay)
                .include("Interpolation Rules")
        })
        .context("Escapes", Normal, |c| {
            c.rule(
                M::Re(r#"\\(?:u[0-9A-Fa-f]{4}|[0-7]{1,3}|[btnfrs"'\\$])"#),
                SpecialChar,
                Stay,
            )
            .rule(M::Re(r"\\."), Error, Stay)
        })
        .context("Interpolation Rules", Normal, |c| {
            c.rule(M::Str("${"), SpecialString, Push("Interpolation"))
                .rule(M::Re(r"\$[A-Za-z_]\w*"), SpecialString, Stay)
        })
        .context("Interpolation", Normal, |c| {
            c.rule(M::Char('}'), SpecialString, Pop(1))
                .include("Normal")
        });
    slash_comment_contexts(lang).build()
}

#[cold]
fn comments(c: Ctx) -> Ctx {
    slash_comments(c.rule(M::Str("/**/"), Comment, Stay).rule(
        M::Str("/**"),
        Comment,
        Push("Documentation"),
    ))
}

const BUILTINS: &[&str] = &[
    "BigDecimal",
    "BigInteger",
    "Boolean",
    "Character",
    "Double",
    "Exception",
    "File",
    "Float",
    "Integer",
    "List",
    "Long",
    "Map",
    "Object",
    "Runnable",
    "String",
];
const CONTROL_FLOW: &[&str] = &[
    "break", "case", "catch", "continue", "do", "else", "finally", "for", "goto", "if", "return",
    "switch", "throw", "try", "while",
];
const TYPES: &[&str] = &[
    "boolean", "byte", "char", "def", "double", "float", "int", "long", "short", "void",
];
const KEYWORDS: &[&str] = &[
    "abstract",
    "as",
    "assert",
    "class",
    "default",
    "enum",
    "extends",
    "false",
    "implements",
    "import",
    "in",
    "instanceof",
    "interface",
    "native",
    "new",
    "null",
    "package",
    "super",
    "this",
    "throws",
    "trait",
    "true",
    "var",
];

//! Clean-room Kotlin syntax.

use super::{Ctx, Lang, M, Switch::*, common::*, opts};
use crate::syntax::Syntax;
use crate::token::TokenType::*;

#[cold]
pub(crate) fn syntax() -> Syntax {
    let lang = Lang::new(super::KOTLIN)
        .list("keywords", KEYWORDS)
        .list("types", TYPES)
        .list("control flow", CONTROL_FLOW)
        .context("Normal", Normal, |c| {
            c.rule(M::Re(r"(?:import|package)\b"), Keyword, Push("Import"))
                .rule(M::Word("fun"), Keyword, Push("Function"))
                .rule(
                    M::Re(r"(?:class|interface|object)\b"),
                    Keyword,
                    Push("Class Name"),
                )
                .include("Expression")
        })
        .context("Expression", Normal, |c| {
            let c = c
                .rule(M::Str("/**/"), Comment, Stay)
                .rule(M::Str("/*"), Comment, Push("Block Comment"))
                .rule(M::Str("//"), Comment, Push("Line Comment"))
                .rule(M::Re(r"(?:val|var)\b"), Keyword, Push("Variable"));
            word_list_rules(
                c,
                &[
                    ("keywords", Keyword),
                    ("types", Keyword),
                    ("control flow", ControlFlow),
                ],
            )
            .rule(M::Re(r"@(?:[A-Za-z_]\w*)?"), Attribute, Push("Annotation"))
            .rule(M::Str("\"\"\""), String, Push("Raw String"))
            .rule(M::Char('"'), String, Push("String"))
            .rule(
                M::Re(r"'(?:[^'\\]|\\(?:u[0-9A-Fa-f]{4}|[btnr'\x22\\\$]))'"),
                Char,
                Stay,
            )
            .rule(M::Char('\''), Error, Stay)
            .rule(M::Re(r"`[^`]+`"), Normal, Stay)
            .include("Numbers")
            .rule(M::Ident, Normal, Stay)
            .rule(M::AnyOf(super::c::OPERATORS), Operator, Stay)
        })
        .context("Numbers", Normal, |c| {
            c.rule(
                M::Re(r"0[xX][0-9A-Fa-f_]+(?:\.[0-9A-Fa-f_]*)?[pP][+-]?[0-9_]+[fF]?\b"),
                Float,
                Stay,
            )
            .rule(
                M::Re(r"(?:0[xX][0-9A-Fa-f_]+|0[bB][01_]+)[lL]?\b"),
                BaseN,
                Stay,
            )
            .rule(M::Re(r"[0-9][0-9_]*\.\.[0-9][0-9_]*"), Float, Stay)
            .rule(
                M::Re(r"(?:[0-9][0-9_]*\.[0-9_]*|\.[0-9][0-9_]*)(?:[eE][+-]?[0-9_]+)?[fF]?"),
                Float,
                Stay,
            )
            .rule(
                M::Re(r"[0-9][0-9_]*(?:[eE][+-]?[0-9_]+[fF]?|[fF])\b"),
                Float,
                Stay,
            )
            .rule(M::Re(r"[0-9][0-9_]*[lLuU]?\b"), DecVal, Stay)
            .rule(M::Re(r"[0-9][0-9_]*"), Error, Stay)
        })
        .context("Import", Normal, |c| {
            c.rule(M::Word("as"), Keyword, Push("Import Alias"))
                .rule(M::Ident, Import, Stay)
                .rule(M::AnyOf(".*"), Operator, Stay)
                .rule(M::Char(';'), Operator, Pop(1))
                .rule(M::Str("//"), Comment, Push("Line Comment"))
                .line_end(Pop(1))
        })
        .context("Import Alias", Normal, |c| {
            c.rule(M::Spaces, Normal, Stay)
                .rule(M::Ident, DataType, Pop(2))
                .fallthrough(Pop(2))
                .line_end(Pop(2))
        })
        .context("Annotation", Normal, |c| {
            c.rule(M::Char(':'), Operator, PopPush(1, "Annotation Target"))
                .fallthrough(Pop(1))
                .line_end(Pop(1))
        })
        .context("Annotation Target", Normal, |c| {
            c.rule(M::Ident, Attribute, Pop(1))
                .fallthrough(Pop(1))
                .line_end(Pop(1))
        })
        .context("String", String, |c| {
            interpolation(c)
                .rule(M::Re(ESCAPE), SpecialChar, Stay)
                .rule(M::Re(r"\\."), Error, Stay)
                .rule(M::Char('"'), String, Pop(1))
                .line_end(Pop(1))
        })
        .context("Raw String", String, |c| {
            interpolation(c).rule(M::Str("\"\"\""), String, Pop(1))
        })
        .context("Interpolation", Normal, |c| {
            c.rule(M::Char('}'), SpecialString, Pop(1))
                .include("Expression")
        })
        .context("Variable", Normal, |c| {
            c.rule(M::Spaces, Normal, Stay)
                .rule(M::Re(r"\((?=[ \t])"), Operator, PopPush(1, "Destructuring"))
                .rule(M::Char('('), Normal, Stay)
                .rule(M::Re(r"[A-Za-z_]\w*(?=:$)"), Normal, Pop(1))
                .rule(M::Ident, Variable, Pop(1))
                .fallthrough(Pop(1))
                .line_end(Pop(1))
        })
        .context("Destructuring", Normal, |c| {
            c.rule(M::Ident, Variable, Stay)
                .rule(M::Char(','), Operator, Stay)
                .rule(M::Char(')'), Operator, Pop(1))
                .line_end(Pop(1))
        })
        .context("Function", Normal, |c| {
            c.rule(M::Spaces, Normal, Stay)
                .rule(M::Char('<'), Operator, Push("Type Arguments"))
                .rule(M::Re(r"[A-Za-z_]\w*(?=[ \t]*\(\)$)"), Normal, Stay)
                .rule(M::Ident, Function, Stay)
                .rule(M::Char('.'), Operator, Stay)
                .rule(M::Char('('), Operator, PopPush(1, "Parameters"))
                .fallthrough(Pop(1))
                .line_end(Pop(1))
        })
        .context("Class Name", Normal, |c| {
            c.rule(M::Spaces, Normal, Stay)
                .rule(M::Ident, Normal, PopPush(1, "Class Header"))
                .fallthrough(Pop(1))
                .line_end(Pop(1))
        })
        .context("Class Header", Normal, |c| {
            c.rule(M::Spaces, Normal, Stay)
                .rule(M::Char('<'), Operator, Push("Type Arguments"))
                .rule(M::Char('('), Operator, PopPush(1, "Parameters"))
                .rule(M::Char(':'), Operator, PopPush(1, "Parent Types"))
                .fallthrough(Pop(1))
                .line_end(Pop(1))
        })
        .context("Parameters", Normal, |c| {
            c.rule(M::Char(')'), Operator, PopPush(1, "Class Header"))
                .rule(M::Char(':'), Operator, Push("Parameter Type"))
                .rule(M::Char('='), Operator, Push("Default Argument"))
                .rule(M::Char(','), Operator, Stay)
                .rule(M::Re(r"(?:val|var)\b"), Keyword, Push("Variable"))
                .rule(M::Kw("keywords"), Keyword, Stay)
                .rule(M::Ident, Variable, Stay)
                .rule(M::Char('?'), Operator, Stay)
        })
        .context("Parameter Type", Normal, |c| {
            c.rule(M::Spaces, Normal, Stay)
                .rule(M::Ident, DataType, Pop(1))
                .fallthrough(Pop(1))
                .line_end(Pop(1))
        })
        .context("Default Argument", Normal, |c| {
            c.rule_with(M::AnyOf(",)"), Operator, Pop(1), opts().lookahead())
                .rule(M::Char('('), Operator, Push("Parentheses"))
                .include("Expression")
        })
        .context("Parentheses", Normal, |c| {
            c.rule(M::Char(')'), Operator, Pop(1))
                .rule(M::Char('('), Operator, Push("Parentheses"))
                .include("Expression")
        })
        .context("Parent Types", Normal, |c| {
            c.rule(M::Spaces, Normal, Stay)
                .rule(M::Ident, DataType, Stay)
                .rule(M::Char('<'), Operator, Push("Type Arguments"))
                .rule(M::Char('('), Operator, Push("Parentheses"))
                .rule(M::AnyOf(",?"), Operator, Stay)
                .fallthrough(Pop(1))
                .line_end(Pop(1))
        })
        .context("Type Arguments", Normal, |c| {
            c.rule(M::Char('>'), Operator, Pop(1))
                .rule(M::Char('<'), Operator, Push("Type Arguments"))
                .rule(M::Char(':'), Operator, Stay)
                .rule(M::Ident, DataType, Stay)
                .line_end(Pop(1))
        });
    let lang = line_comment_context(lang, "Line Comment");
    nested_comment(lang, "Block Comment", "/*", "*/").build()
}

#[cold]
fn interpolation(c: Ctx) -> Ctx {
    c.rule(M::Str("${"), SpecialString, Push("Interpolation"))
        .rule(M::Re(r"\$[A-Za-z_]\w*"), SpecialString, Stay)
}

const ESCAPE: &str = r#"\\(?:u[0-9A-Fa-f]{4}|[btnr'"\\$])"#;
const TYPES: &[&str] = &[
    "Boolean", "Byte", "Char", "Double", "Float", "Int", "Long", "Nothing", "Short", "String",
    "Unit",
];

const CONTROL_FLOW: &[&str] = &[
    "break", "catch", "continue", "do", "else", "finally", "for", "if", "try", "when", "while",
];
const KEYWORDS: &[&str] = &[
    "abstract",
    "annotation",
    "as",
    "by",
    "class",
    "companion",
    "const",
    "constructor",
    "crossinline",
    "data",
    "dynamic",
    "enum",
    "external",
    "false",
    "final",
    "fun",
    "get",
    "import",
    "in",
    "infix",
    "inline",
    "inner",
    "interface",
    "internal",
    "is",
    "lateinit",
    "noinline",
    "null",
    "object",
    "open",
    "operator",
    "out",
    "override",
    "package",
    "private",
    "protected",
    "public",
    "reified",
    "return",
    "sealed",
    "set",
    "super",
    "tailrec",
    "this",
    "throw",
    "true",
    "typealias",
    "typeof",
    "val",
    "var",
    "vararg",
    "where",
];

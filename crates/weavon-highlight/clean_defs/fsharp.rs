//! Clean-room FSharp syntax.

use super::{Lang, M, Switch::*, common, opts};
use crate::syntax::Syntax;
use crate::token::TokenType::*;

const ESCAPE: &str = r#"\\(?:[\\'"nrtb ]|[0-9]{3}|x[0-9A-Fa-f]{2}|o[0-3][0-7]{2})"#;

#[cold]
pub(crate) fn syntax() -> Syntax {
    let lang = Lang::new(super::FSHARP)
        .list(
            "keywords",
            &[
                "abstract",
                "and",
                "as",
                "assert",
                "base",
                "begin",
                "class",
                "delegate",
                "do",
                "done",
                "downto",
                "elif",
                "else",
                "exception",
                "extern",
                "false",
                "for",
                "fun",
                "function",
                "global",
                "if",
                "in",
                "inherit",
                "inline",
                "internal",
                "lazy",
                "let",
                "match",
                "member",
                "mutable",
                "namespace",
                "new",
                "not",
                "null",
                "of",
                "or",
                "override",
                "private",
                "public",
                "rec",
                "return",
                "static",
                "struct",
                "then",
                "to",
                "true",
                "try",
                "type",
                "upcast",
                "use",
                "val",
                "void",
                "when",
                "while",
                "with",
                "yield",
            ],
        )
        .list(
            "types",
            &[
                "bigint",
                "bool",
                "byte",
                "char",
                "decimal",
                "float",
                "float32",
                "int",
                "int64",
                "nativeint",
                "option",
                "sbyte",
                "seq",
                "string",
                "uint16",
                "uint32",
                "uint64",
                "unit",
            ],
        )
        .list("imports", &["module", "open"])
        .context("Normal", Normal, |c| {
            let c = common::word_list_rules(
                c,
                &[("imports", Other), ("keywords", Keyword), ("types", DataType)],
            );
            c.rule_with(M::Re(r"#[A-Za-z].*"), Other, Stay, opts().first_non_space())
                .rule(M::Str("//"), Normal, Push("Line Comment"))
                .rule(M::Str("(*"), Comment, Push("Comment"))
                .rule(M::Char('"'), String, Push("String"))
                .rule_pattern(format!(r#"'(?:{ESCAPE}|[^'\\])'"#), Char, Stay)
                .rule(
                    M::Re(r"-?0(?:[xX][0-9A-Fa-f_]+|[oO][0-7_]+|[bB][01_]+)"),
                    BaseN,
                    Stay,
                )
                .rule(
                    M::Re(r"-?[0-9][0-9_]*(?:\.[0-9_]*(?:[eE][+-]?[0-9][0-9_]*)?|[eE][+-]?[0-9][0-9_]*)"),
                    Float,
                    Stay,
                )
                .rule(M::Re(r"-?[0-9][0-9_]*"), DecVal, Stay)
                .rule(M::Re(r"\b[A-Z][A-Za-z_0-9]*(?=\.)"), Normal, Push("Module Separator"))
                .rule(M::Re(r"\[<|>\]|\[\||\|\]|[()\[\]{}]"), Operator, Stay)
                .rule(M::Re(r"[A-Za-z_][A-Za-z_0-9']*"), Normal, Stay)
        })
        .context("Module Separator", Normal, |c| {
            c.rule(M::Char('.'), Keyword, Pop(1)).line_end(Pop(1))
        });
    let lang = common::line_comment_context(lang, "Line Comment");
    let lang = common::nested_comment(lang, "Comment", "(*", "*)");
    common::quoted_multiline(lang, "String", '"', String, Some((ESCAPE, SpecialChar))).build()
}

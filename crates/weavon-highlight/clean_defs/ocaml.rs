//! Clean-room Objective Caml syntax.

use super::{Lang, M, Switch::*, common};
use crate::syntax::Syntax;
use crate::token::TokenType::*;

const ESCAPE: &str = r#"\\(?:[\\'"nrtb ]|[0-9]{3}|x[0-9A-Fa-f]{2}|o[0-3][0-7]{2})"#;
const QUOTED_END: &str = r"\|[a-z_]*\}";
const QUOTATION_START: &str = r"<<|<:[a-z_][a-z_0-9]*<";

#[cold]
pub(crate) fn syntax() -> Syntax {
    let lang = Lang::new(super::OCAML)
        .list(
            "keywords",
            &[
                "and",
                "as",
                "asr",
                "assert",
                "begin",
                "class",
                "constraint",
                "do",
                "done",
                "downto",
                "else",
                "end",
                "exception",
                "external",
                "false",
                "for",
                "fun",
                "function",
                "functor",
                "if",
                "in",
                "include",
                "inherit",
                "initializer",
                "land",
                "lazy",
                "let",
                "lor",
                "lsl",
                "lsr",
                "lxor",
                "match",
                "method",
                "mod",
                "module",
                "mutable",
                "new",
                "nonrec",
                "object",
                "of",
                "open",
                "or",
                "private",
                "rec",
                "sig",
                "struct",
                "then",
                "to",
                "true",
                "try",
                "type",
                "val",
                "virtual",
                "when",
                "while",
                "with",
            ],
        )
        .list(
            "types",
            &[
                "Array",
                "Error",
                "Failure",
                "Format",
                "Int64",
                "Invalid_argument",
                "List",
                "Map",
                "None",
                "Not_found",
                "Ok",
                "Printf",
                "Set",
                "Some",
                "String",
                "array",
                "bool",
                "bytes",
                "char",
                "exn",
                "failwith",
                "float",
                "ignore",
                "int",
                "list",
                "not",
                "option",
                "print_endline",
                "raise",
                "ref",
                "string",
                "unit",
            ],
        )
        .context("Normal", Normal, |c| {
            let c = common::word_list_rules(c, &[("keywords", Keyword), ("types", DataType)]);
            c.rule(M::Str("(*"), Comment, Push("Comment"))
                .rule(M::Str("*)"), Error, Stay)
                .rule(M::Re(QUOTED_END), Error, Stay)
                .rule(M::Char('"'), String, Push("String"))
                .rule(M::Re(r"\{[a-z_]*\|"), String, Push("Quoted String"))
                .rule(M::Re(QUOTATION_START), String, Push("Quotation"))
                .rule_pattern(format!(r#"'(?:{ESCAPE}|[^'\\])'"#), Char, Stay)
                .rule(
                    M::Re(r"-?0(?:[xX][0-9A-Fa-f][0-9A-Fa-f_]*|[oO][0-7][0-7_]*|[bB][01][01_]*)"),
                    BaseN,
                    Stay,
                )
                .rule(
                    M::Re(r"-?[0-9][0-9_]*(?:\.[0-9][0-9_]*(?:[eE][+-]?[0-9][0-9_]*)?|[eE][+-]?[0-9][0-9_]*)"),
                    Float,
                    Stay,
                )
                .rule(M::Re(r"-?[0-9][0-9_]*"), DecVal, Stay)
                .rule(M::Re(r"[A-Za-z_][A-Za-z_0-9']*"), Normal, Stay)
        })
        .context("Quoted String", String, |c| {
            c.rule(M::Re(QUOTED_END), String, Pop(1))
        })
        .context("Quotation", String, |c| {
            c.rule(M::Re(QUOTATION_START), String, Push("Quotation"))
                .rule(M::Str(">>"), String, Pop(1))
        });
    let lang = common::nested_comment(lang, "Comment", "(*", "*)");
    common::quoted_multiline(lang, "String", '"', String, Some((ESCAPE, Char))).build()
}

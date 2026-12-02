//! Clean-room AWK syntax.

use super::{Lang, M, Switch::*, common, opts};
use crate::syntax::Syntax;
use crate::token::TokenType::*;

const CONTROL: &[&str] = &[
    "BEGIN",
    "BEGINFILE",
    "END",
    "ENDFILE",
    "break",
    "case",
    "continue",
    "default",
    "do",
    "else",
    "exit",
    "for",
    "if",
    "return",
    "switch",
    "while",
];
const KEYWORDS: &[&str] = &[
    "delete", "function", "getline", "in", "next", "nextfile", "print", "printf",
];
const BUILTINS: &[&str] = &[
    "ARGC",
    "ARGV",
    "CONVFMT",
    "ENVIRON",
    "FIELDWIDTHS",
    "FILENAME",
    "FNR",
    "FPAT",
    "FS",
    "IGNORECASE",
    "NF",
    "NR",
    "OFMT",
    "OFS",
    "ORS",
    "PROCINFO",
    "RLENGTH",
    "RS",
    "RSTART",
    "RT",
    "SUBSEP",
];
const FUNCTIONS: &[&str] = &[
    "atan2", "close", "cos", "exp", "fflush", "gensub", "gsub", "index", "int", "length", "log",
    "match", "mktime", "patsplit", "rand", "sin", "split", "sprintf", "sqrt", "srand", "strftime",
    "strtonum", "sub", "substr", "system", "tolower", "toupper", "typeof",
];

#[cold]
pub(crate) fn syntax() -> Syntax {
    let lang = Lang::new(super::AWK)
        .list("control", CONTROL)
        .list("keywords", KEYWORDS)
        .list("builtins", BUILTINS)
        .list("functions", FUNCTIONS)
        .context("Normal", Normal, |c| {
            common::hash_comment(c)
                .rule_with(M::Str("/^"), Other, Push("Regex"), opts().first_non_space())
                .rule_with(M::Char('/'), Other, Push("Regex"), opts().first_non_space())
                .include("Expressions")
        })
        .context("Expressions", Normal, |c| {
            common::word_list_rules(
                c,
                &[
                    ("control", ControlFlow),
                    ("keywords", Keyword),
                    ("builtins", BuiltIn),
                    ("functions", Function),
                ],
            )
            .rule(M::Char('"'), String, Push("String"))
            .rule(
                M::Re(r"\$(?:[0-9]+|[A-Za-z_][A-Za-z_0-9]*)"),
                DataType,
                Stay,
            )
            .rule(
                M::Re(r"(?<!\w)(?:[0-9]+\.[0-9]*|\.[0-9]+)(?:[eE][+-]?[0-9]+)?"),
                Float,
                Stay,
            )
            .rule(M::Re(r"(?<!\w)[0-9]+"), DecVal, Stay)
            .rule(
                M::Re(r"(?:==|!=|<=|>=|\+\+|--|&&|\|\||[-+*/%^]=)"),
                Operator,
                Stay,
            )
            .rule(M::Re(r"!~|[=~(,]"), Operator, Push("Operand"))
            .rule(M::AnyOf("{};)?<>!:+-*/%^|"), Operator, Stay)
        })
        .context("Operand", Normal, |c| {
            c.rule(M::Spaces, Normal, Stay)
                .rule(M::Str("/^"), Other, PopPush(1, "Regex"))
                .rule(M::Char('/'), Other, PopPush(1, "Regex"))
                .fallthrough(Pop(1))
                .line_end(Pop(1))
        })
        .context("Regex", SpecialString, |c| {
            c.rule(M::Char('/'), Other, Pop(1))
                .rule(M::Char('['), Other, Push("Regex Class"))
                .rule(M::Char('\\'), Other, Push("Regex Escape"))
                .rule(M::AnyOf("$^.*+?(){}|"), Other, Stay)
                .line_end(Pop(1))
        })
        .context("Regex Class", SpecialString, |c| {
            c.rule(M::Char(']'), Other, Pop(1))
                .rule(M::AnyOf("^-"), Other, Stay)
                .rule(M::Char('\\'), Other, Push("Regex Escape"))
                .line_end(Pop(2))
        })
        .context("Regex Escape", SpecialChar, |c| {
            c.rule(M::Re(r"."), SpecialChar, Pop(1)).line_end(Pop(2))
        });
    common::quoted(
        common::hash_comment_context(lang),
        "String",
        '"',
        String,
        Some((r"\\.", SpecialChar)),
    )
    .build()
}

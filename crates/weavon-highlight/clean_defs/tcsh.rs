//! Clean-room Tcsh syntax.

use super::{Lang, M, Switch::*, common};
use crate::syntax::Syntax;
use crate::token::TokenType::*;

const KEYWORDS: &[&str] = &[
    "alias",
    "alloc",
    "bg",
    "bindkey",
    "break",
    "builtins",
    "cd",
    "chdir",
    "complete",
    "continue",
    "dirs",
    "echo",
    "echotc",
    "eval",
    "exec",
    "exit",
    "fg",
    "glob",
    "hashstat",
    "history",
    "hup",
    "jobs",
    "kill",
    "limit",
    "log",
    "logout",
    "nice",
    "nohup",
    "notify",
    "onintr",
    "popd",
    "printenv",
    "pushd",
    "rehash",
    "repeat",
    "sched",
    "set",
    "setenv",
    "settc",
    "setty",
    "shift",
    "source",
    "stop",
    "suspend",
    "time",
    "umask",
    "unalias",
    "uncomplete",
    "unhash",
    "unlimit",
    "unset",
    "unsetenv",
    "wait",
    "where",
    "which",
];
const CONTROL: &[&str] = &["else", "end", "endif", "foreach", "if", "switch", "while"];

fn expansion(c: super::Ctx) -> super::Ctx {
    c.rule(
        M::Re(r"\$\{[^{}]+\}|\$(?:[A-Za-z_][A-Za-z_0-9]*|[0-9]+)(?:\[[^\[\]]+\])?|\$[$?!<*#]"),
        Other,
        Stay,
    )
}

#[cold]
pub(crate) fn syntax() -> Syntax {
    let lang = Lang::new(super::TCSH)
        .list("keywords", KEYWORDS)
        .list("control", CONTROL)
        .context("Normal", Normal, |c| {
            common::hash_comment(c)
                .rule(M::Word("if"), ControlFlow, Push("If"))
                .rule(M::Word("setenv"), Keyword, Push("Environment"))
                .include("Shell")
        })
        .context("Shell", Normal, |c| {
            expansion(c)
                .rule(M::Kw("control"), ControlFlow, Stay)
                .rule(M::Kw("keywords"), Keyword, Stay)
                .rule(M::AnyOf("()"), Keyword, Stay)
                .rule(M::Re(r"&&|\|\||[<>|;&]"), Other, Stay)
                .rule(M::Char('"'), String, Push("Double Quote"))
                .rule(M::Char('\''), String, Push("Single Quote"))
        })
        .context("If", Normal, |c| {
            common::hash_comment(c)
                .rule(M::Word("then"), ControlFlow, Pop(1))
                .rule(M::Re(r"==|!=|<=|>=|[-!<>]"), Other, Stay)
                .include("Shell")
                .line_end(Pop(1))
        })
        .context("Environment", Normal, |c| {
            common::hash_comment(c)
                .rule(M::Spaces, Other, Stay)
                .include("Shell")
                .line_end(Pop(1))
        })
        .context("Double Quote", String, |c| {
            expansion(c)
                .rule(M::Re(r#"\\["\\$`]"#), DataType, Stay)
                .rule(M::Char('"'), String, Pop(1))
                .line_end(Pop(1))
        });
    let lang = common::hash_comment_context(lang);
    common::quoted(lang, "Single Quote", '\'', String, None).build()
}

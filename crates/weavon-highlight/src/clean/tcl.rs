//! Clean-room Tcl/Tk syntax.

use super::{Lang, M, Switch::*, common, opts};
use crate::syntax::Syntax;
use crate::token::TokenType::*;

const COMMANDS: &[&str] = &[
    "after",
    "append",
    "apply",
    "array",
    "bell",
    "binary",
    "bind",
    "break",
    "button",
    "canvas",
    "chan",
    "checkbutton",
    "clock",
    "close",
    "concat",
    "coroutine",
    "destroy",
    "dict",
    "encoding",
    "entry",
    "env",
    "eof",
    "error",
    "eval",
    "exec",
    "expr",
    "fblocked",
    "fconfigure",
    "fcopy",
    "file",
    "fileevent",
    "flush",
    "focus",
    "format",
    "frame",
    "gets",
    "glob",
    "global",
    "grid",
    "incr",
    "info",
    "interp",
    "join",
    "label",
    "lappend",
    "lassign",
    "lindex",
    "linsert",
    "list",
    "listbox",
    "llength",
    "lmap",
    "load",
    "lrange",
    "lrepeat",
    "lreplace",
    "lreverse",
    "lsearch",
    "lset",
    "lsort",
    "menu",
    "message",
    "namespace",
    "open",
    "pack",
    "package",
    "pid",
    "place",
    "proc",
    "puts",
    "pwd",
    "radiobutton",
    "read",
    "regexp",
    "regsub",
    "rename",
    "scale",
    "scan",
    "scrollbar",
    "seek",
    "set",
    "socket",
    "source",
    "split",
    "string",
    "subst",
    "tailcall",
    "tell",
    "text",
    "time",
    "tk",
    "toplevel",
    "trace",
    "unknown",
    "unset",
    "update",
    "uplevel",
    "upvar",
    "variable",
    "vwait",
    "wm",
];
const CONTROL: &[&str] = &[
    "catch", "continue", "else", "elseif", "exit", "for", "foreach", "if", "return", "switch",
    "throw", "try", "while", "yield", "yieldto",
];
const OPTIONS: &[&str] = &[
    "default",
    "exists",
    "forget",
    "get",
    "ifneeded",
    "name",
    "names",
    "present",
    "provide",
    "require",
    "vcompare",
    "versions",
    "vsatisfies",
    "x",
    "y",
];

const VARIABLE: M = M::Re(r"\$(?:\{[^{}]+\}|(?:\w|::)+)");

#[cold]
pub(crate) fn syntax() -> Syntax {
    let lang = Lang::new(super::TCL)
        .additional_delims(":")
        .weak_delims("-")
        .list("commands", COMMANDS)
        .list("control", CONTROL)
        .list("options", OPTIONS)
        .context("Normal", Normal, |c| {
            c.rule_with(
                M::Char('#'),
                Comment,
                Push("Hash Comment"),
                opts().first_non_space(),
            )
            .rule(M::Char(';'), Normal, Push("Command Start"))
            .rule(M::Spaces, Normal, Stay)
            .rule(VARIABLE, DataType, Stay)
            .rule(M::AnyOf("{}[]"), Keyword, Stay)
            .rule(M::Char('"'), String, Push("String"))
            .rule(M::Re(r"\\."), Char, Stay)
            .rule(
                M::Re(r"(?<!\w)(?:[0-9]+\.[0-9]*|\.[0-9]+)(?:[eE][+-]?[0-9]+)?"),
                Float,
                Stay,
            )
            .rule(M::Re(r"(?<!\w)[0-9]+"), DecVal, Stay)
            .rule(
                M::Re(r"::|==|!=|<=|>=|&&|\|\||\*\*|[:+*/%<>=!&|^~]"),
                Operator,
                Stay,
            )
            .include("Words")
        })
        .context("Command Start", Normal, |c| {
            c.rule(M::Spaces, Normal, Stay)
                .rule(M::Char('#'), Comment, PopPush(1, "Hash Comment"))
                .fallthrough(Pop(1))
                .line_end(Pop(1))
        })
        .context("Words", Normal, |c| {
            common::word_list_rules(
                c,
                &[
                    ("control", ControlFlow),
                    ("commands", Keyword),
                    ("options", Other),
                ],
            )
        })
        .context("String", String, |c| {
            c.rule(M::Char('"'), String, Pop(1))
                .rule(M::Re(r"\\."), Char, Stay)
                .rule(VARIABLE, DataType, Stay)
        });
    common::hash_comment_context(lang).build()
}

//! Clean-room Octave syntax.

use super::{Lang, M, Switch::*, common};
use crate::syntax::Syntax;
use crate::token::TokenType::*;

#[cold]
pub(crate) fn syntax() -> Syntax {
    let lang = Lang::new(super::OCTAVE)
        .list("control", CONTROL)
        .list("functions", FUNCTIONS)
        .list("constants", CONSTANTS)
        .context("Normal", Normal, |c| {
            c.rule(M::AnyOf("#%"), Comment, Push("Comment"))
                .rule(M::Kw("control"), ControlFlow, Stay)
                .rule(M::Kw("functions"), Function, Push("After Value"))
                .rule(M::Kw("constants"), BuiltIn, Push("After Value"))
                .rule(
                    M::Re(r"(?:[0-9]+(?:\.[0-9]+)?|\.[0-9]+)(?:[Ee][+-]?[0-9]+)?[ij]?"),
                    Float,
                    Push("After Value"),
                )
                .rule(M::Ident, Normal, Push("After Value"))
                .rule(M::AnyOf(")]}"), Normal, Push("After Value"))
                .rule(M::Str(".'"), Operator, Stay)
                .rule(M::Char('\''), String, Push("Single Quote"))
                .rule(M::Char('"'), String, Push("Double Quote"))
                .rule(M::AnyOf("!&|<>=~+*/\\^:;,@-"), Operator, Stay)
                .rule(M::Re(r"\.[*/\\^]"), Operator, Stay)
        })
        .context("After Value", Normal, |c| {
            c.rule(M::Char('\''), Operator, Stay).fallthrough(Pop(1))
        });
    let lang = common::line_comment_context(lang, "Comment");
    let lang = common::quoted(lang, "Single Quote", '\'', String, Some(("''", String)));
    common::quoted(lang, "Double Quote", '"', String, Some((r"\\.", String))).build()
}

const CONTROL: &[&str] = &[
    "break",
    "case",
    "catch",
    "classdef",
    "continue",
    "do",
    "else",
    "elseif",
    "end",
    "end_try_catch",
    "end_unwind_protect",
    "endclassdef",
    "endenumeration",
    "endevents",
    "endfor",
    "endfunction",
    "endif",
    "endmethods",
    "endparfor",
    "endproperties",
    "endswitch",
    "endwhile",
    "enumeration",
    "events",
    "for",
    "function",
    "global",
    "if",
    "otherwise",
    "parfor",
    "persistent",
    "properties",
    "return",
    "switch",
    "try",
    "until",
    "unwind_protect",
    "unwind_protect_cleanup",
    "while",
];

const FUNCTIONS: &[&str] = &[
    "abs", "cell", "complex", "disp", "double", "eig", "error", "exp", "eye", "false", "find",
    "fprintf", "i", "imag", "int8", "isfinite", "j", "length", "linspace", "logical", "max",
    "mean", "min", "nargin", "ndims", "numel", "ones", "plot", "printf", "rand", "real", "reshape",
    "sin", "size", "sort", "sqrt", "struct", "sum", "true", "uint8", "zeros",
];

const CONSTANTS: &[&str] = &["pi"];

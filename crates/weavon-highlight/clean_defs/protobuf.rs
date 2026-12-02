//! Clean-room Protobuf syntax.

use super::{Lang, M, Switch::*, common::*};
use crate::syntax::Syntax;
use crate::token::TokenType::*;

#[cold]
pub(crate) fn syntax() -> Syntax {
    let lang = Lang::new(super::PROTOBUF)
        .list("keywords", KEYWORDS)
        .list("types", TYPES)
        .list("float constants", FLOAT_CONSTANTS)
        .context("Normal", Normal, |c| {
            word_list_rules(
                slash_comments(c),
                &[
                    ("keywords", Keyword),
                    ("types", DataType),
                    ("float constants", Float),
                ],
            )
            .rule(M::Char('"'), String, Push("Double Quote"))
            .rule(M::Char('\''), String, Push("Single Quote"))
            .rule(M::Re(r"0[xX][0-9A-Fa-f]+|0[0-7]+\b"), BaseN, Stay)
            .rule(M::Re(r"[0-9]+\.[0-9]*(?:[eE][+-]?[0-9]+)?"), Float, Stay)
            .rule(M::Re(r"[0-9]+"), DecVal, Stay)
            .rule(M::Ident, Normal, Stay)
            .rule(M::Char('='), Operator, Stay)
        })
        .context("Escapes", String, |c| {
            c.rule(M::Re(super::c::ESCAPE), Char, Stay)
                .rule(M::Char('\\'), Error, Stay)
        })
        .context("Double Quote", String, |c| {
            c.include("Escapes")
                .rule(M::Char('"'), String, Pop(1))
                .line_end(Pop(1))
        })
        .context("Single Quote", String, |c| {
            c.include("Escapes")
                .rule(M::Char('\''), String, Pop(1))
                .line_end(Pop(1))
        });
    slash_comment_contexts(lang).build()
}

const TYPES: &[&str] = &[
    "bool", "bytes", "double", "fixed32", "fixed64", "float", "int32", "int64", "sfixed32",
    "sfixed64", "sint32", "sint64", "string", "uint32", "uint64",
];
const FLOAT_CONSTANTS: &[&str] = &["inf", "nan"];
const KEYWORDS: &[&str] = &[
    "default",
    "enum",
    "extend",
    "extensions",
    "false",
    "import",
    "message",
    "oneof",
    "option",
    "optional",
    "package",
    "packed",
    "repeated",
    "required",
    "reserved",
    "returns",
    "rpc",
    "service",
    "true",
];

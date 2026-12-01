//! Clean-room Makefile syntax.

use super::{Lang, M, Switch::*, common, opts};
use crate::syntax::Syntax;
use crate::token::TokenType::*;

const CONTROL: &[&str] = &["else", "endif", "ifdef", "ifeq", "ifndef", "ifneq"];
const FUNCTIONS: &[&str] = &[
    "abspath",
    "addprefix",
    "addsuffix",
    "and",
    "basename",
    "call",
    "dir",
    "error",
    "eval",
    "filter",
    "filter-out",
    "findstring",
    "firstword",
    "flavor",
    "foreach",
    "if",
    "info",
    "join",
    "lastword",
    "notdir",
    "or",
    "origin",
    "patsubst",
    "realpath",
    "shell",
    "sort",
    "strip",
    "subst",
    "suffix",
    "value",
    "warning",
    "wildcard",
    "word",
    "wordlist",
    "words",
];
const SPECIAL_TARGETS: &[&str] = &[
    ".DEFAULT",
    ".DELETE_ON_ERROR",
    ".EXPORT_ALL_VARIABLES",
    ".IGNORE",
    ".INTERMEDIATE",
    ".LOW_RESOLUTION_TIME",
    ".NOTPARALLEL",
    ".ONESHELL",
    ".PHONY",
    ".POSIX",
    ".PRECIOUS",
    ".SECONDARY",
    ".SECONDEXPANSION",
    ".SILENT",
    ".SUFFIXES",
    ".WAIT",
];
const DIRECTIVES: &[&str] = &["include", "override", "private", "sinclude", "vpath"];

const ASSIGNMENT: M = M::Re(r":::=|::=|[:+?!]?=");
const END_MARKER: M = M::LineContinue('\\');

#[cold]
pub(crate) fn syntax() -> Syntax {
    let start = opts().first_non_space();
    let lang = Lang::new(super::MAKEFILE)
        .weak_delims(".-")
        .list("control", CONTROL)
        .list("functions", FUNCTIONS)
        .list("special targets", SPECIAL_TARGETS)
        .list("directives", DIRECTIVES)
        .context("Normal", Normal, |c| {
            common::hash_comment(c)
                .rule(M::Re(r"^\t[ \t]*"), Normal, Push("Recipe Start"))
                .rule_with(M::Word("define"), Keyword, Push("Define Header"), start)
                .rule_with(
                    M::Re(r"(?:un)?export\b|undefine\b"),
                    Keyword,
                    Push("Export"),
                    start,
                )
                .rule_with(M::Word("-include"), Keyword, Push("Directive"), start)
                .rule_with(M::Kw("directives"), Keyword, Push("Directive"), start)
                .rule_with(M::Kw("control"), ControlFlow, Push("Conditional"), start)
                .rule_with(
                    M::Re(r"[^\s:#=+?!]+(?=[ \t]*(?::::?=|[:+?!]?=))"),
                    DataType,
                    Push("Assignment"),
                    start,
                )
                .rule_with(
                    M::Kw("special targets"),
                    Other,
                    Push("Special Target"),
                    start,
                )
                .rule_with(
                    M::Re(r"[^:#=]+?::?(?!=)"),
                    DecVal,
                    Push("Prerequisites"),
                    start,
                )
                .include("Expansions")
        })
        .context("Directive", Normal, |c| {
            common::hash_comment(c.include("Expansions")).line_end(Pop(1))
        })
        .context("Conditional", Normal, |c| {
            common::hash_comment(c)
                .rule(M::Kw("control"), ControlFlow, Stay)
                .include("Expansions")
                .line_end(Pop(1))
        })
        .context("Assignment", Normal, |c| {
            c.rule(ASSIGNMENT, Char, PopPush(1, "Value"))
                .line_end(Pop(1))
        })
        .context("Export", DataType, |c| {
            common::hash_comment(c)
                .rule(ASSIGNMENT, Char, PopPush(1, "Value"))
                .include("Expansions")
                .line_end(Pop(1))
        })
        .context("Value", String, |c| {
            common::hash_comment(c)
                .rule(END_MARKER, Char, Stay)
                .include("Expansions")
                .line_end(Pop(1))
        })
        .context("Special Target", Other, |c| {
            c.rule(M::Char(':'), Other, PopPush(1, "Prerequisites"))
                .rule(M::Spaces, Normal, Stay)
                .fallthrough(Pop(1))
        })
        .context("Prerequisites", DataType, |c| {
            common::hash_comment(c)
                .rule(M::Char(';'), Char, PopPush(1, "Recipe Start"))
                .rule(ASSIGNMENT, Char, PopPush(1, "Value"))
                .rule(END_MARKER, Char, Stay)
                .include("Expansions")
                .line_end(Pop(1))
        })
        .context("Recipe Start", Normal, |c| {
            c.rule(M::Spaces, Normal, Stay)
                .rule(M::AnyOf("@-"), Char, PopPush(1, "Recipe"))
                .fallthrough(PopPush(1, "Recipe Text"))
                .line_end(Pop(1))
        })
        .context("Recipe Text", Normal, |c| {
            common::hash_comment(c)
                .include("Expansions")
                .line_end(Pop(1))
        })
        .context("Recipe", Function, |c| {
            common::hash_comment(c)
                .rule(END_MARKER, Char, Stay)
                .rule(M::Char('"'), String, Push("Double Quote"))
                .rule(M::Char('\''), String, Push("Single Quote"))
                .include("Expansions")
                .line_end(Pop(1))
        })
        .context("Double Quote", String, |c| {
            c.rule(M::Char('"'), String, Pop(1))
                .include("Expansions")
                .line_end(Pop(1))
        })
        .context("Single Quote", String, |c| {
            c.rule(M::Char('\''), String, Pop(1))
                .include("Expansions")
                .line_end(Pop(1))
        })
        .context("Define Header", Normal, |c| {
            c.rule(M::Spaces, Normal, Stay)
                .rule(ASSIGNMENT, Char, Stay)
                .rule(M::Re(r"[^\s:=]+"), DataType, Stay)
                .line_end(PopPush(1, "Define Body"))
        })
        .context("Define Body", String, |c| {
            c.rule_with(M::Word("endef"), Keyword, Pop(1), start)
                .rule_with(M::Word("define"), Keyword, Push("Define Header"), start)
                .include("Expansions")
        })
        .context("Expansions", Normal, |c| {
            c.rule(M::Str("$("), Char, Push("Paren Start"))
                .rule(M::Str("${"), Char, Push("Brace Start"))
                .rule(M::Re(r"\$[^\s]"), Char, Stay)
        })
        .context("Paren Start", DataType, |c| {
            c.rule(M::Kw("functions"), Keyword, PopPush(1, "Function Args"))
                .fallthrough(PopPush(1, "Paren Reference"))
        })
        .context("Brace Start", DataType, |c| {
            c.rule(M::Kw("functions"), Keyword, PopPush(1, "Brace Args"))
                .fallthrough(PopPush(1, "Brace Reference"))
        })
        .context("Paren Reference", DataType, |c| {
            c.rule(M::Char(')'), Char, Pop(1))
                .rule(M::Char(':'), Keyword, PopPush(1, "Paren Substitution"))
                .rule(M::Spaces, Error, Stay)
                .include("Expansions")
        })
        .context("Brace Reference", DataType, |c| {
            c.rule(M::Char('}'), Char, Pop(1))
                .rule(M::Char(':'), Keyword, PopPush(1, "Brace Substitution"))
                .rule(M::Spaces, Error, Stay)
                .include("Expansions")
        })
        .context("Paren Substitution", SpecialString, |c| {
            c.rule(M::Char(')'), Char, Pop(1)).include("Substitution")
        })
        .context("Brace Substitution", SpecialString, |c| {
            c.rule(M::Char('}'), Char, Pop(1)).include("Substitution")
        })
        .context("Substitution", SpecialString, |c| {
            c.rule(M::Char('='), Keyword, Stay).include("Expansions")
        })
        .context("Function Args", String, |c| {
            c.rule(M::Char(')'), Char, Pop(1))
                .rule(M::Char(','), Keyword, Stay)
                .include("Expansions")
        })
        .context("Brace Args", String, |c| {
            c.rule(M::Char('}'), Char, Pop(1))
                .rule(M::Char(','), Keyword, Stay)
                .include("Expansions")
        });
    common::hash_comment_context(lang).build()
}

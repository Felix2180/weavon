//! Clean-room MS-DOS Batch syntax.

use super::{Lang, M, Switch::*, common, opts};
use crate::syntax::Syntax;
use crate::token::TokenType::*;

const BUILTINS: &[&str] = &[
    "assoc", "break", "call", "cd", "chdir", "cls", "color", "copy", "date", "del", "dir", "echo",
    "endlocal", "erase", "exit", "ftype", "md", "mkdir", "move", "path", "pause", "popd", "prompt",
    "pushd", "rd", "ren", "rename", "rmdir", "set", "setlocal", "shift", "start", "time", "title",
    "type", "ver", "verify", "vol",
];
const CONTROL: &[&str] = &["else", "for", "goto", "if"];
const KEYWORDS: &[&str] = &[
    "attrib", "chcp", "fc", "find", "findstr", "help", "more", "sort", "subst", "tree", "xcopy",
];

const VARIABLE: M = M::Re(r"[A-Za-z_][A-Za-z_0-9]*");

#[cold]
pub(crate) fn syntax() -> Syntax {
    let start = opts().first_non_space();
    let insensitive = opts().insensitive();
    let lang = Lang::new(super::DOSBAT)
        .list("builtins", BUILTINS)
        .list("control", CONTROL)
        .list("keywords", KEYWORDS)
        .context("Normal", Normal, |c| {
            c.rule_with(M::Str("::"), Comment, Push("Comment"), start)
                .rule_with(M::Re(r":[^\s:]*"), Other, Push("Label"), start)
                .include("Commands")
        })
        .context("Commands", Normal, |c| {
            c.rule_with(M::Word("rem"), Comment, Push("Comment"), insensitive)
                .rule_with(
                    M::Re(r"\becho[ \t]+(?:off|on)\b"),
                    BuiltIn,
                    Stay,
                    insensitive,
                )
                .rule_with(M::Word("set"), BuiltIn, Push("Set"), insensitive)
                .rule_with(M::Word("for"), ControlFlow, Push("For"), insensitive)
                .rule_with(M::Word("if"), ControlFlow, Push("If"), insensitive)
                .rule_with(M::Word("goto"), ControlFlow, Push("Label"), insensitive)
                .rule_with(M::Word("call"), BuiltIn, Push("Label"), insensitive)
                .rule(M::KwI("control"), ControlFlow, Stay)
                .rule(M::KwI("builtins"), BuiltIn, Stay)
                .rule(M::KwI("keywords"), Keyword, Stay)
                .include("Arguments")
        })
        .context("Arguments", Normal, |c| {
            c.include("Expansions")
                .rule(M::Char('"'), String, Push("String"))
                .rule(M::Re(r"(?<!\S)/[a-zA-Z?]\b"), Attribute, Stay)
                .rule(
                    M::Re(r"(?<![0-9])[0-9]+[<>]+&?[0-9]*|[<>]+&?[0-9]*|==|&&|\|\||[()@&|]"),
                    Keyword,
                    Stay,
                )
        })
        .context("Set", Normal, |c| {
            c.rule(M::Spaces, Normal, Stay)
                .rule_with(
                    M::Word("/a"),
                    Attribute,
                    PopPush(1, "Arithmetic"),
                    insensitive,
                )
                .rule_with(M::Word("/p"), Attribute, Stay, insensitive)
                .rule(M::Char('"'), String, PopPush(1, "Quoted Set"))
                .rule(M::Re(r#"[^\s="%]+(?==)"#), Variable, Pop(1))
                .rule(M::Re(r"[^&|()\s][^&|()]*"), Error, Pop(1))
                .line_end(Pop(1))
        })
        .context("Quoted Set", String, |c| {
            c.rule(M::Re(r#"[^="%]+(?==)"#), Variable, Stay)
                .rule(M::Char('='), Normal, PopPush(1, "String"))
                .rule(M::Char('"'), String, Pop(1))
                .line_end(Pop(1))
        })
        .context("Arithmetic", Normal, |c| {
            c.rule(M::Char('"'), String, Push("Quoted Arithmetic"))
                .include("Arithmetic Rules")
                .line_end(Pop(1))
        })
        .context("Quoted Arithmetic", Normal, |c| {
            c.rule(M::Char('"'), String, Pop(1))
                .include("Arithmetic Rules")
                .line_end(Pop(2))
        })
        .context("Arithmetic Rules", Normal, |c| {
            c.include("Expansions")
                .rule(M::Re(r"0[xX][0-9a-fA-F]+"), BaseN, Stay)
                .rule(M::Int, DecVal, Stay)
                .rule(M::Re(r"(?:<<|>>|[+*/%&^|=-])=?|[~!()]"), Operator, Stay)
                .rule(VARIABLE, Variable, Stay)
        })
        .context("If", Normal, |c| {
            c.rule_with(M::Word("not"), Keyword, Stay, insensitive)
                .rule_with(M::Word("defined"), Attribute, Push("Defined"), insensitive)
                .rule_with(
                    M::Re(r"\b(?:exist|errorlevel|cmdextversion)\b"),
                    Attribute,
                    Stay,
                    insensitive,
                )
                .rule(M::Int, DecVal, Stay)
                .include("Commands")
                .line_end(Pop(1))
        })
        .context("Defined", Normal, |c| {
            c.rule(M::Spaces, Normal, Stay)
                .rule(VARIABLE, Variable, Pop(1))
                .fallthrough(Pop(1))
                .line_end(Pop(2))
        })
        .context("For", Normal, |c| {
            c.rule(M::Re(r"%%[A-Za-z0-9]"), Variable, Stay)
                .rule_with(M::Word("in"), Keyword, Stay, insensitive)
                .rule_with(M::Word("do"), Keyword, Pop(1), insensitive)
                .include("Arguments")
                .line_end(Pop(1))
        })
        .context("Label", Normal, |c| {
            c.rule(M::Spaces, Normal, Stay)
                .rule(M::Re(r"[^\s&|()]+"), Other, Pop(1))
                .fallthrough(Pop(1))
                .line_end(Pop(1))
        })
        .context("String", String, |c| {
            c.rule(M::Char('"'), String, Pop(1))
                .include("Expansions")
                .line_end(Pop(1))
        })
        .context("Expansions", Normal, |c| {
            c.rule(M::Re(r"\^."), SpecialChar, Stay)
                .rule(M::Re(r"%%(?=[A-Za-z0-9])"), SpecialChar, Push("Parameter"))
                .rule(
                    M::Re(r"%~[A-Za-z]*(?=[0-9*])"),
                    Preprocessor,
                    Push("Parameter"),
                )
                .rule(M::Re(r"%(?!%)(?=[0-9*])"), Preprocessor, Push("Parameter"))
                .rule(
                    M::Re(r"%(?!%)(?=[A-Za-z_][A-Za-z_0-9]*%)"),
                    Preprocessor,
                    Push("Percent Variable"),
                )
                .rule(
                    M::Re(r"!(?=[A-Za-z_][A-Za-z_0-9]*!)"),
                    Preprocessor,
                    Push("Delayed Variable"),
                )
        })
        .context("Parameter", Variable, |c| {
            c.rule(M::Re(r"."), Variable, Pop(1))
        })
        .context("Percent Variable", Variable, |c| {
            c.rule(M::Char('%'), Preprocessor, Pop(1)).line_end(Pop(1))
        })
        .context("Delayed Variable", Variable, |c| {
            c.rule(M::Char('!'), Preprocessor, Pop(1)).line_end(Pop(1))
        });
    common::line_comment_context(lang, "Comment").build()
}

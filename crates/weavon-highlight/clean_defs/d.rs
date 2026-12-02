//! Clean-room D syntax.

use super::{Lang, M, Switch::*, c, common::*, opts};
use crate::syntax::Syntax;
use crate::token::TokenType::*;

#[cold]
pub(crate) fn syntax() -> Syntax {
    let lang = Lang::new(super::D)
        .list("attributes", ATTRIBUTES)
        .list("builtins", BUILTINS)
        .list("types", TYPES)
        .list("modifiers", MODIFIERS)
        .list("keywords", KEYWORDS)
        .list("other words", OTHER_WORDS)
        .list("declarations", DECLARATIONS)
        .list("scope values", &["exit", "failure", "success"])
        .context("Normal", Normal, |c| c.include("Code"))
        .context("Code", Normal, |c| {
            let c = c
                .rule(M::Str("/**/"), Comment, Stay)
                .rule(M::Str("///"), Comment, Push("Line Documentation"))
                .rule(M::Str("/**"), Comment, Push("Block Documentation"))
                .rule(M::Str("/++"), Comment, Push("Nested Documentation"))
                .rule(M::Str("/+"), Comment, Push("Nested Comment"));
            let c = slash_comments(c)
                .rule(M::Re(r"(?:module|import)\b"), Preprocessor, Push("Import"))
                .rule(M::Re(r"scope(?=\s*\()"), Keyword, Push("Scope Guard"))
                .rule(M::Word("extern"), Information, Push("Condition"))
                .rule(M::Word("version"), DecVal, Push("Version"));
            word_list_rules(
                c,
                &[
                    ("attributes", Attribute),
                    ("builtins", BuiltIn),
                    ("types", DataType),
                    ("modifiers", Function),
                    ("keywords", Keyword),
                    ("other words", Other),
                    ("declarations", Warning),
                ],
            )
            .rule(M::Str("q{"), Keyword, Push("Token String"))
            .rule(M::Str("q\"("), Keyword, Push("Quoted Parentheses"))
            .rule(M::Str("q\"["), Keyword, Push("Quoted Brackets"))
            .rule(M::Str("q\"<"), Keyword, Push("Quoted Angles"))
            .rule(M::Str("q\"{"), Keyword, Push("Quoted Braces"))
            .rule(
                M::Re(r#"q"([A-Za-z_]\w*)$"#),
                Keyword,
                Push("Identifier Delimiter"),
            )
            .rule(
                M::Re(r#"q"([^\w\s])"#),
                Keyword,
                Push("Character Delimiter"),
            )
            .rule(M::Str("r\""), VerbatimString, Push("Raw String"))
            .rule(M::Str("x\""), SpecialString, Push("Hex String"))
            .rule(M::Char('"'), String, Push("String"))
            .rule(M::Char('\''), Char, Push("Char"))
            .rule(M::Char('\x60'), SpecialString, Push("Backtick String"))
            .rule(
                M::Re(r"0[xX][0-9A-Fa-f_]+(?:\.[0-9A-Fa-f_]*)?[pP][+-]?[0-9_]+[fFL]?i?"),
                Float,
                Stay,
            )
            .rule(
                M::Re(
                    r"(?:[0-9][0-9_]*\.(?!\.)[0-9_]*|\.[0-9][0-9_]*)(?:[eE][+-]?[0-9_]+)?[fFL]?i?",
                ),
                Float,
                Stay,
            )
            .rule(
                M::Re(r"[0-9][0-9_]*(?:[eE][+-]?[0-9_]+[fFL]?i?|[fF]i?|L?i)"),
                Float,
                Stay,
            )
            .rule(
                M::Re(r"(?:0[xX][0-9A-Fa-f_]+|0[bB][01_]+|0[0-7_]+)[uUL]{0,2}"),
                BaseN,
                Stay,
            )
            .rule(M::Re(r"[0-9][0-9_]*[uUL]{0,2}"), DecVal, Stay)
            .rule(M::Str(".."), Normal, Stay)
            .rule(M::Re(r"@?[A-Za-z_]\w*"), Normal, Stay)
            .rule(M::AnyOf("!%&()*+,-/:;<=>?[]^{|}~"), Operator, Stay)
        })
        .context("Import", Import, |c| {
            slash_comments(c.rule(M::Char(';'), Operator, Pop(1)))
        })
        .context("Line Documentation", Documentation, |c| c.line_end(Pop(1)))
        .context("Block Documentation", Documentation, |c| {
            c.rule(M::Str("*/"), Comment, Pop(1))
        })
        .context("Nested Documentation", Documentation, |c| {
            c.rule(M::Str("+/"), Comment, Pop(1)).rule(
                M::Str("/+"),
                Comment,
                Push("Nested Comment"),
            )
        })
        .context("Condition", Normal, |c| {
            c.rule(M::Spaces, Normal, Stay)
                .rule(M::Char('('), Normal, PopPush(1, "Condition Value"))
                .fallthrough(Pop(1))
                .line_end(Pop(1))
        })
        .context("Version", Normal, |c| {
            c.rule(M::Spaces, Normal, Stay)
                .rule(M::Char('('), Normal, PopPush(1, "Condition Value"))
                .rule(M::Char('='), Normal, PopPush(1, "Version Assignment"))
                .fallthrough(Pop(1))
                .line_end(Pop(1))
        })
        .context("Version Assignment", Normal, |c| {
            c.rule(M::Char(';'), Normal, Pop(1)).line_end(Pop(1))
        })
        .context("Condition Value", Normal, |c| {
            c.rule(M::Char(')'), Normal, Pop(1)).line_end(Pop(1))
        })
        .context("Scope Guard", Normal, |c| {
            c.rule(M::Spaces, Normal, Stay)
                .rule(M::Char('('), Normal, PopPush(1, "Scope Value"))
                .fallthrough(Pop(1))
                .line_end(Pop(1))
        })
        .context("Scope Value", Normal, |c| {
            c.rule(M::Kw("scope values"), Attribute, Stay)
                .rule(M::Char(')'), Normal, Pop(1))
                .line_end(Pop(1))
        })
        .context("String", String, |c| {
            c.rule(M::Re(c::ESCAPE), SpecialChar, Stay)
                .rule(M::Re(r#""[cwd]?"#), String, Pop(1))
        })
        .context("Hex String", SpecialString, |c| {
            c.rule(M::Char('"'), SpecialString, Pop(1))
                .rule(M::Re(r"[^\s0-9a-fA-F]"), Error, Stay)
        })
        .context("Token String", Normal, |c| {
            c.rule(M::Char('}'), Keyword, Pop(1))
                .rule(M::Char('{'), Operator, Push("Token Braces"))
                .include("Code")
        })
        .context("Token Braces", Normal, |c| {
            c.rule(M::Char('}'), Operator, Pop(1))
                .rule(M::Char('{'), Operator, Push("Token Braces"))
                .include("Code")
        })
        .context("Identifier Delimiter", VerbatimString, |c| {
            c.dynamic()
                .rule_with(M::Str("%1\""), Keyword, Pop(1), opts().dynamic().column(0))
        })
        .context("Character Delimiter", VerbatimString, |c| {
            c.dynamic()
                .rule_with(M::Str("%1\""), Keyword, Pop(1), opts().dynamic())
        });
    let mut lang = lang;
    for (outer, inner, open, close, end) in [
        ("Quoted Parentheses", "Nested Parentheses", '(', ')', ")\""),
        ("Quoted Brackets", "Nested Brackets", '[', ']', "]\""),
        ("Quoted Angles", "Nested Angles", '<', '>', ">\""),
        ("Quoted Braces", "Nested Braces", '{', '}', "}\""),
    ] {
        lang = lang
            .context(outer, VerbatimString, |c| {
                c.rule(M::Str(end), Keyword, Pop(1)).rule(
                    M::Char(open),
                    VerbatimString,
                    Push(inner),
                )
            })
            .context(inner, VerbatimString, |c| {
                c.rule(M::Char(close), VerbatimString, Pop(1)).rule(
                    M::Char(open),
                    VerbatimString,
                    Push(inner),
                )
            });
    }
    let lang = quoted(lang, "Char", '\'', Char, Some((c::ESCAPE, SpecialChar)));
    let lang = quoted_multiline(lang, "Raw String", '"', VerbatimString, None);
    let lang = quoted_multiline(lang, "Backtick String", '\x60', SpecialString, None);
    nested_comment(slash_comment_contexts(lang), "Nested Comment", "/+", "+/").build()
}

const ATTRIBUTES: &[&str] = &[
    "assert", "cast", "delegate", "delete", "false", "function", "in", "is", "new", "null",
    "super", "this", "true", "typeid",
];
const BUILTINS: &[&str] = &["dstring", "ptrdiff_t", "size_t", "string", "wstring"];
const TYPES: &[&str] = &[
    "bool", "byte", "cdouble", "cent", "cfloat", "char", "creal", "dchar", "double", "float",
    "int", "long", "real", "short", "typeof", "ubyte", "ucent", "uint", "ulong", "ushort", "void",
    "wchar",
];
const MODIFIERS: &[&str] = &[
    "abstract",
    "align",
    "auto",
    "const",
    "debug",
    "deprecated",
    "export",
    "final",
    "immutable",
    "inout",
    "invariant",
    "lazy",
    "nothrow",
    "out",
    "override",
    "package",
    "private",
    "protected",
    "public",
    "pure",
    "ref",
    "scope",
    "shared",
    "static",
    "unittest",
];
const KEYWORDS: &[&str] = &[
    "asm",
    "body",
    "break",
    "case",
    "catch",
    "continue",
    "default",
    "do",
    "else",
    "finally",
    "for",
    "foreach",
    "foreach_reverse",
    "goto",
    "if",
    "mixin",
    "return",
    "switch",
    "synchronized",
    "throw",
    "try",
    "while",
    "with",
];
const OTHER_WORDS: &[&str] = &["__FILE__", "__LINE__", "macro", "pragma", "template"];
const DECLARATIONS: &[&str] = &[
    "alias",
    "class",
    "enum",
    "interface",
    "struct",
    "typedef",
    "union",
];

//! Clean-room Prolog syntax.

use super::{Lang, M, Switch::*, common, opts};
use crate::syntax::Syntax;
use crate::token::TokenType::{self, *};

const COMPARISON: &str = r"(?:=:=|=\\=|>=|=<|[<>])(?![!#$&*+\-./:<=>?@\\^~])";

#[cold]
pub(crate) fn syntax() -> Syntax {
    let lang = Lang::new(super::PROLOG)
        .list(
            "keywords",
            &[
                "asserta",
                "assertz",
                "call",
                "catch",
                "dynamic",
                "fail",
                "false",
                "initialization",
                "once",
                "repeat",
                "retract",
                "throw",
                "true",
            ],
        )
        .list(
            "types",
            &[
                "atom",
                "atomic",
                "compound",
                "float",
                "ground",
                "integer",
                "nonvar",
                "number",
                "var",
            ],
        )
        .list(
            "functions",
            &[
                "arg",
                "atom_chars",
                "atom_codes",
                "compare",
                "copy_term",
                "functor",
                "nl",
                "read",
                "write",
            ],
        )
        .list("arithmetic words", &["div", "mod", "rem"])
        .context("Normal", Normal, |c| {
            c.rule(M::AnyOf("])}"), Error, Stay).include("Code")
        })
        .context("Code", Normal, |c| {
            c.include("Literals")
                .rule(M::Char('('), Normal, Push("Parentheses"))
                .rule(M::Char('['), Normal, Push("List"))
                .rule(M::Char('{'), Keyword, Push("Braces"))
                .rule(M::Word("is"), DataType, Push("Arithmetic"))
                .rule(M::Re(COMPARISON), DataType, Push("Arithmetic"))
                .rule(M::Kw("arithmetic words"), Function, Stay)
                .rule(M::Re(r"\|\|"), Function, Stay)
                .include("Punctuation")
        })
        .context("Parentheses", Normal, |c| {
            c.rule(M::Char(')'), Normal, Pop(1)).include("Code")
        })
        .context("List", Normal, |c| {
            c.rule(M::Char(']'), Normal, Pop(1))
                .rule(M::Char(','), Normal, Stay)
                .rule(M::Char('|'), Function, Stay)
                .include("Code")
        })
        .context("Braces", Normal, |c| {
            c.rule(M::Char('}'), Keyword, Pop(1)).include("Code")
        })
        .context("Arithmetic", Normal, |c| {
            c.rule_with(
                M::Re(r"(?:-->|->|:-|\\[+=](?!=)|=(?!=|\.\.|:=|\\=)|[),.;!\]}])"),
                Normal,
                Pop(1),
                opts().lookahead(),
            )
            .rule(M::AnyOf("[{"), Error, Pop(1))
            .rule(M::Char('('), Normal, Push("Arithmetic Parentheses"))
            .rule(M::Re(COMPARISON), Error, Pop(1))
            .include("Arithmetic Rules")
        })
        .context("Arithmetic Parentheses", Normal, |c| {
            c.rule(M::Char(')'), Normal, Pop(1))
                .rule(M::Char('('), Normal, Push("Arithmetic Parentheses"))
                .rule(M::Char(','), Error, Stay)
                .include("Arithmetic Rules")
        })
        .context("Arithmetic Rules", Normal, |c| {
            c.include("Literals")
                .rule(M::Kw("arithmetic words"), DecVal, Stay)
                .rule(M::Str("//"), DecVal, Stay)
                .rule(M::Re(r"\*\*|/"), Float, Stay)
                .rule(M::AnyOf("+-*^"), DataType, Stay)
                .include("Punctuation")
        })
        .context("Literals", Normal, |c| {
            common::line_comment(c, "%", "Comment")
                .rule(M::Str("/*"), Comment, Push("Block Comment"))
                .rule(M::Char('"'), Other, Push("Double Quote"))
                .rule(M::Char('\''), String, Push("Single Quote"))
                .rule(M::Char('`'), String, Push("Backtick"))
                .rule(
                    M::Re(r"\b0(?:x[0-9A-Fa-f]+|o[0-7]+|b[01]+|'(?:\\.|.))"),
                    BaseN,
                    Stay,
                )
                .rule(M::Re(r"\b[0-9]+\.[0-9]+"), Float, Stay)
                .rule(M::Int, DecVal, Stay)
                .rule(M::Re(r"[A-Z_][A-Za-z_0-9]*"), DataType, Stay)
                .rule(M::Kw("keywords"), Keyword, Stay)
                .rule(M::Kw("types"), DataType, Stay)
                .rule(M::Kw("functions"), Function, Stay)
                .rule(M::Kw("alerts"), Alert, Stay)
        })
        .context("Punctuation", Normal, |c| {
            c.rule(M::Ident, Normal, Stay)
                .rule(M::Re(r"<<|>>"), Alert, Stay)
                .rule(
                    M::Re(r"(?:\\==|==|=\.\.|@=<|@>=|@<|@>|\?-|[/]{1,2}|\*\*|[+*^:@-])(?![#$&*+\-./:<=>?@\\^~])"),
                    Function,
                    Stay,
                )
                .rule(
                    M::Re(r"(?:-->|->|:-|\\[+=]|!=|[.=])(?![#$&*+\-./:<=>?@\\^~])|[!,;]"),
                    Keyword,
                    Stay,
                )
                .rule(M::Re(r"[#$&*+\-./:<=>?@\\^~]+"), Normal, Stay)
        })
        .list("alerts", &["xor"])
        .context("Block Comment", Comment, |c| {
            c.rule(M::Str("*/"), Comment, Pop(1)).include("##Comments")
        })
        .context("Double Quote", Error, |c| {
            quoted_rules(c, Other)
                .rule(M::Str("\"\""), Char, Stay)
                .rule(M::Char('"'), Other, Pop(1))
        })
        .context("Single Quote", Error, |c| {
            quoted_rules(c, String)
                .rule(M::Str("''"), Char, Stay)
                .rule(M::Char('\''), String, Pop(1))
        })
        .context("Backtick", Error, |c| {
            quoted_rules(c, String)
                .rule(M::Str("``"), Char, Stay)
                .rule(M::Char('`'), String, Pop(1))
        });
    common::line_comment_context(lang, "Comment").build()
}

fn quoted_rules(c: super::Ctx, punctuation: TokenType) -> super::Ctx {
    c.rule(M::Re(r"\\(?:x[0-9A-Fa-f]+|[0-7]+)\\"), BaseN, Stay)
        .rule(M::Re(r#"\\[abfnrtv\\'"]?"#), Char, Stay)
        .rule(M::Re(r"[~@!+\-0-9]+"), punctuation, Stay)
}

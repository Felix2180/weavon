//! Clean-room Scala syntax.

use super::{Ctx, Lang, M, Switch::*, common::*, opts};
use crate::syntax::Syntax;
use crate::token::TokenType::*;

#[cold]
pub(crate) fn syntax() -> Syntax {
    let lang = Lang::new(super::SCALA)
        .list("keywords", KEYWORDS)
        .list("control flow", CONTROL_FLOW)
        .list("builtins", BUILTINS)
        .list("types", TYPES)
        .context("Normal", Normal, |c| {
            let c = slash_comments(c.rule(M::Str("/**/"), Comment, Stay).rule(
                M::Str("/**"),
                Comment,
                Push("Documentation"),
            ));
            word_list_rules(
                c,
                &[
                    ("keywords", Keyword),
                    ("control flow", ControlFlow),
                    ("builtins", BuiltIn),
                    ("types", Extension),
                ],
            )
            .rule(
                M::Str("s\"\"\""),
                SpecialString,
                Push("Triple Interpolated String"),
            )
            .rule(
                M::Str("f\"\"\""),
                SpecialString,
                Push("Triple Format String"),
            )
            .rule(
                M::Str("raw\"\"\""),
                VerbatimString,
                Push("Triple Raw String"),
            )
            .rule(M::Str("s\""), SpecialString, Push("Interpolated String"))
            .rule(M::Str("f\""), SpecialString, Push("Format String"))
            .rule(M::Str("raw\""), VerbatimString, Push("Raw String"))
            .rule(M::Str("\"\"\""), String, Push("Triple String"))
            .rule(M::Char('"'), String, Push("String"))
            .rule(
                M::Re(r#"'(?:[^'\\]|\\(?:u[0-9A-Fa-f]{4}|[0-7]{1,3}|[btnfr'"\\]))'"#),
                Char,
                Stay,
            )
            .rule(M::Char('\''), Error, Stay)
            .rule(M::Re(r"[0-9]+\.\.[0-9]+"), Float, Stay)
            .rule(
                M::Re(r"(?:[0-9]+\.[0-9]*|\.[0-9]+)(?:[eE][+-]?[0-9]+)?[fFdD]?"),
                Float,
                Stay,
            )
            .rule(M::Re(r"0[xX][0-9A-Fa-f]+[lL]?"), BaseN, Stay)
            .rule(M::Re(r"[0-9]+[lL]?"), DecVal, Stay)
            .rule(M::Re(r"[A-Za-z_]\w*(?=\s*\()"), Function, Stay)
            .rule(M::Ident, Normal, Stay)
            .rule(M::AnyOf("!#%&()*+,-./:;<=>?[\\]^{|}~"), Operator, Stay)
        })
        .context("Documentation", Normal, documentation)
        .context("Doc Argument", Normal, doc_argument)
        .context("Doc Param Text", Normal, doc_param_text)
        .context("Interpolation", Normal, |c| {
            c.rule(M::Char('}'), SpecialString, Pop(1))
                .include("Normal")
        });
    let mut lang = lang
        .context("String", String, |c| {
            escapes(c)
                .rule(M::Char('"'), String, Pop(1))
                .line_end(Pop(1))
        })
        .context("Triple String", String, |c| {
            escapes(c).rule(M::Str("\"\"\""), String, Pop(1))
        });
    for (name, triple_name, token, rules) in [
        (
            "Interpolated String",
            "Triple Interpolated String",
            SpecialString,
            interpolated as fn(Ctx) -> Ctx,
        ),
        (
            "Format String",
            "Triple Format String",
            SpecialString,
            formatted,
        ),
        (
            "Raw String",
            "Triple Raw String",
            VerbatimString,
            interpolation,
        ),
    ] {
        lang = lang
            .context(name, String, |c| {
                rules(c).rule(M::Char('"'), token, Pop(1)).line_end(Pop(1))
            })
            .context(triple_name, String, |c| {
                rules(c).rule(M::Str("\"\"\""), token, Pop(1))
            });
    }
    slash_comment_contexts(lang).build()
}

#[cold]
pub(super) fn documentation(c: Ctx) -> Ctx {
    c.rule(M::Str("*/"), Comment, Pop(1))
        .rule_with(M::Char('*'), Comment, Stay, opts().first_non_space())
        .rule(M::Re(r"[ \t]+(?=@(?:param|throws|exception|author|deprecated|return|see|since|version)\b)"), Comment, Stay)
        .rule(M::Re(r"@(?:param|throws|exception)\b"), Annotation, Push("Doc Argument"))
        .rule(M::Re(r"@(?:author|deprecated|return|see|since|version)\b"), Annotation, Stay)
        .rule(M::Char('@'), Comment, Stay)
        .rule(M::Spaces, Normal, Stay)
        .include("##Comments")
}

#[cold]
pub(super) fn doc_argument(c: Ctx) -> Ctx {
    c.rule(M::Spaces, Comment, Stay)
        .rule(M::Ident, Annotation, PopPush(1, "Doc Param Text"))
        .fallthrough(Pop(1))
        .line_end(Pop(1))
}

#[cold]
pub(super) fn doc_param_text(c: Ctx) -> Ctx {
    c.rule(M::Str("*/"), Comment, Pop(2))
        .rule(M::Spaces, Comment, Pop(1))
        .fallthrough(Pop(1))
        .line_end(Pop(1))
}

#[cold]
fn interpolation(c: Ctx) -> Ctx {
    c.rule(M::Str("${"), SpecialString, Push("Interpolation"))
        .rule(M::Re(r"\$[A-Za-z_]\w*"), SpecialString, Stay)
}

#[cold]
fn interpolated(c: Ctx) -> Ctx {
    interpolation(escapes(c))
}

#[cold]
fn formatted(c: Ctx) -> Ctx {
    interpolated(c.rule(
        M::Re(r"\$[A-Za-z_]\w*%[-+ 0#]*[0-9]*(?:\.[0-9]+)?[A-Za-z]"),
        SpecialString,
        Stay,
    ))
}

#[cold]
fn escapes(c: Ctx) -> Ctx {
    c.rule(
        M::Re(r#"\\(?:u[0-9A-Fa-f]{4}|[0-7]{1,3}|[btnfr"'\\])"#),
        Char,
        Stay,
    )
    .rule(M::Re(r"\\."), Error, Stay)
}

const BUILTINS: &[&str] = &["AnyRef", "Char", "Int", "None", "Seq", "Some", "Unit"];
const CONTROL_FLOW: &[&str] = &[
    "case", "catch", "do", "else", "finally", "for", "if", "match", "return", "throw", "try",
    "while", "yield",
];
const TYPES: &[&str] = &[
    "Any",
    "Array",
    "Boolean",
    "Byte",
    "Double",
    "Exception",
    "Float",
    "IllegalArgumentException",
    "List",
    "Long",
    "Map",
    "Option",
    "Serializable",
    "Shape",
    "Short",
    "String",
    "Vector",
];
const KEYWORDS: &[&str] = &[
    "abstract",
    "class",
    "def",
    "extends",
    "false",
    "final",
    "forSome",
    "implicit",
    "import",
    "lazy",
    "new",
    "null",
    "object",
    "override",
    "package",
    "private",
    "protected",
    "sealed",
    "super",
    "this",
    "trait",
    "true",
    "type",
    "val",
    "var",
    "with",
];

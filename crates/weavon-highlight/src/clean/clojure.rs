//! Clean-room Clojure syntax.

use super::{Lang, M, Switch::*, common};
use crate::syntax::Syntax;
use crate::token::TokenType::*;

#[cold]
pub(crate) fn syntax() -> Syntax {
    let lang = Lang::new(super::CLOJURE)
        .weak_delims("!+-<=>*/?")
        .list(
            "definitions",
            &[
                "def",
                "defmacro",
                "defmethod",
                "defmulti",
                "defn",
                "defn-",
                "defprotocol",
                "defrecord",
                "deftype",
            ],
        )
        .list(
            "keywords",
            &[
                "*",
                "+",
                "-",
                "->",
                "->>",
                "/",
                "<",
                "<=",
                "=",
                "==",
                ">",
                ">=",
                "and",
                "apply",
                "as->",
                "assoc",
                "atom",
                "case",
                "catch",
                "comp",
                "cond",
                "conj",
                "cons",
                "dec",
                "deref",
                "dissoc",
                "do",
                "doseq",
                "e",
                "filter",
                "finally",
                "first",
                "fn",
                "for",
                "hash-map",
                "identity",
                "if",
                "import",
                "in-ns",
                "inc",
                "let",
                "list",
                "loop",
                "map",
                "map?",
                "mapv",
                "mod",
                "name",
                "next",
                "not",
                "not=",
                "ns",
                "or",
                "partial",
                "pos?",
                "pr-str",
                "print",
                "println",
                "recur",
                "reduce",
                "rem",
                "require",
                "reset!",
                "rest",
                "sort",
                "str",
                "swap!",
                "throw",
                "try",
                "update",
                "use",
                "vector",
                "when",
                "when-let",
            ],
        )
        .list("constants", &["false", "nil", "true"])
        .context("Normal", Normal, |c| {
            common::line_comment(c, ";", "Comment")
                .rule(M::Str("#_"), Comment, Stay)
                .rule(M::Str("#\""), SpecialString, Push("Regex"))
                .rule(M::Char('"'), String, Push("String"))
                .rule(M::Kw("definitions"), BuiltIn, Push("Definition Name"))
                .rule(M::Kw("keywords"), Keyword, Stay)
                .rule(M::Kw("constants"), Variable, Stay)
                .rule(M::Re(r"%[0-9]*|#'[^\s()\[\]{};,]+"), Variable, Stay)
                .rule(M::Re(r"::?[A-Za-z0-9./#-]+"), Attribute, Stay)
                .rule(M::Re(r"~@[^\s()\[\]{};,]*|['`~@][^\s()\[\]{};,]+"), Attribute, Stay)
                .rule(M::Re(r"[A-Za-z][A-Za-z_0-9-]*#"), Attribute, Stay)
                .rule(M::Re(r"\\(?:backspace|formfeed|newline|space|tab|u[0-9A-Fa-f]{1,4}|o[0-7]{1,3}|.)"), Char, Stay)
                .rule(M::Re(r"[-+](?=[0-9]{1,2}[rR][0-9A-Za-z])"), Normal, Stay)
                .rule(M::Re(r"(?:3[7-9]|[4-9][0-9])[rR][0-9A-Za-z]+"), Error, Stay)
                .rule(M::Re(r"0[xX][0-9A-Fa-f]+|(?:[0-9]|[12][0-9]|3[0-6])[rR][0-9A-Za-z]+"), BaseN, Stay)
                .rule(
                    M::Re(r"(?:[0-9]+\.[0-9]*|\.[0-9]+)(?:[eE][+-]?[0-9]+)?M?|[0-9]+/[0-9]+"),
                    Float,
                    Stay,
                )
                .rule(M::Re(r"[0-9]+N?"), DecVal, Stay)
                .rule(M::Re(r"[-+][0-9]+\."), Normal, Stay)
                .rule(M::Re(r"[A-Za-z_+*/!?<=>\-$][A-Za-z_0-9+*/!?<=>\-$@]*"), Normal, Stay)
        })
        .context("Definition Name", Normal, |c| {
            c.rule(M::Re(r"[ \t,]*[A-Za-z_+*/!?<=>\-$][A-Za-z_0-9+*/!?<=>.\-$]*[ \t,]*"), Function, Pop(1))
                .rule(M::Re(r"[ \t,]+"), Function, Stay)
                .fallthrough(Pop(1))
        });
    let lang = common::line_comment_context(lang, "Comment");
    let lang = common::quoted_multiline(
        lang,
        "Regex",
        '"',
        SpecialString,
        Some((r#"\\[\\"]"#, SpecialChar)),
    );
    common::quoted_multiline(
        lang,
        "String",
        '"',
        String,
        Some((r#"\\(?:[\\'"0abtnfr]|x[0-9A-Fa-f]{1,2})"#, SpecialChar)),
    )
    .build()
}

//! Clean-room syntax definitions for functional, logic, and formal languages:
//! Agda, ATS, Curry, Idris, Literate Curry, OCamllex, OCamlyacc, Pure, TLA+.

use super::{Lang, M, Switch::*, common, opts};
use crate::syntax::Syntax;
use crate::token::TokenType::*;

pub(crate) fn agda() -> Syntax {
    let lang = Lang::new(super::AGDA)
        .weak_delims("-")
        .list("keywords", AGDA_KEYWORDS)
        .list("types", AGDA_TYPES)
        .context("Normal", Normal, |c| {
            let c = common::line_comment(c, "--", "Line Comment");
            c.rule(M::Str("{-#"), Preprocessor, Push("Pragma"))
                .rule(M::Str("{-"), Comment, Push("Block Comment"))
                .rule(M::Char('"'), String, Push("String"))
                .rule(M::Re(r"'(?:[^'\\]|\\.)'"), Char, Stay)
                .rule(M::Kw("keywords"), Keyword, Stay)
                .rule(M::Kw("types"), DataType, Stay)
                .rule(M::Re(r"0[xX][0-9A-Fa-f_]+"), BaseN, Stay)
                .rule(M::Re(r"[0-9]+\.[0-9]+(?:[eE][+-]?[0-9]+)?"), Float, Stay)
                .rule(M::Re(r"[0-9]+"), DecVal, Stay)
                .rule(M::Re(r"[A-Z][A-Za-z0-9_']*"), DataType, Stay)
                .rule(M::Re(r"[a-z_][A-Za-z0-9_']*"), Normal, Stay)
                .rule(M::AnyOf("(){}[];:.,=@|\\->"), Operator, Stay)
        })
        .context("Pragma", Preprocessor, |c| {
            c.rule(M::Str("#-}"), Preprocessor, Pop(1))
        });
    let lang = common::line_comment_context(lang, "Line Comment");
    let lang = common::nested_comment(lang, "Block Comment", "{-", "-}");
    common::quoted(lang, "String", '"', String, Some((r"\\.", SpecialChar))).build()
}

pub(crate) fn ats() -> Syntax {
    let lang = Lang::new(super::ATS)
        .list("keywords", ATS_KEYWORDS)
        .list("control", ATS_CONTROL)
        .list("types", ATS_TYPES)
        .context("Normal", Normal, |c| {
            let c = common::slash_comments(c);
            c.rule(M::Str("(*"), Comment, Push("ML Comment"))
                .rule_with(
                    M::Re(r"#[a-z]+"),
                    Preprocessor,
                    Stay,
                    opts().first_non_space(),
                )
                .rule(M::Char('"'), String, Push("String"))
                .rule(M::Re(r"'(?:[^'\\]|\\.)'"), Char, Stay)
                .rule(M::Kw("control"), ControlFlow, Stay)
                .rule(M::Kw("keywords"), Keyword, Stay)
                .rule(M::Kw("types"), DataType, Stay)
                .rule(M::Re(r"0[xX][0-9A-Fa-f]+"), BaseN, Stay)
                .rule(M::Re(r"[0-9]+\.[0-9]+(?:[eE][+-]?[0-9]+)?"), Float, Stay)
                .rule(M::Re(r"[0-9]+"), DecVal, Stay)
                .rule(M::Ident, Normal, Stay)
                .rule(M::AnyOf("+-*/%=<>!&|^~?:;,()[]{}.@"), Operator, Stay)
        });
    let lang = common::slash_comment_contexts(lang);
    let lang = common::nested_comment(lang, "ML Comment", "(*", "*)");
    common::quoted(lang, "String", '"', String, Some((r"\\.", SpecialChar))).build()
}

pub(crate) fn curry() -> Syntax {
    let lang = Lang::new(super::CURRY)
        .list("keywords", CURRY_KEYWORDS)
        .list("control", CURRY_CONTROL)
        .list("types", CURRY_TYPES)
        .context("Normal", Normal, |c| {
            c.rule(M::Str("{-#"), Preprocessor, Push("Pragma"))
                .rule(M::Str("{-"), Comment, Push("Block Comment"))
                .rule(M::Str("--"), Comment, Push("Line Comment"))
                .rule(M::Char('"'), String, Push("String"))
                .rule(M::Re(r"'(?:[^'\\]|\\.)'"), Char, Stay)
                .rule(M::Kw("control"), ControlFlow, Stay)
                .rule(M::Kw("keywords"), Keyword, Stay)
                .rule(M::Kw("types"), DataType, Stay)
                .rule(M::Re(r"0[xX][0-9A-Fa-f]+|0[oO][0-7]+"), BaseN, Stay)
                .rule(M::Re(r"[0-9]+\.[0-9]+(?:[eE][+-]?[0-9]+)?"), Float, Stay)
                .rule(M::Re(r"[0-9]+"), DecVal, Stay)
                .rule(M::Re(r"[A-Z][A-Za-z0-9_']*"), DataType, Stay)
                .rule(M::Re(r"[a-z_][A-Za-z0-9_']*"), Normal, Stay)
                .rule(M::AnyOf("+-*/%=<>!&|^~?:;,.()[]{}\\@"), Operator, Stay)
        })
        .context("Pragma", Preprocessor, |c| {
            c.rule(M::Str("#-}"), Preprocessor, Pop(1))
        });
    let lang = common::line_comment_context(lang, "Line Comment");
    let lang = common::nested_comment(lang, "Block Comment", "{-", "-}");
    common::quoted(lang, "String", '"', String, Some((r"\\.", SpecialChar))).build()
}

pub(crate) fn idris() -> Syntax {
    let lang = Lang::new(super::IDRIS)
        .list("keywords", IDRIS_KEYWORDS)
        .list("control", IDRIS_CONTROL)
        .list("types", IDRIS_TYPES)
        .context("Normal", Normal, |c| {
            c.rule(M::Str("|||"), Documentation, Push("Doc Comment"))
                .rule(M::Str("--"), Comment, Push("Line Comment"))
                .rule(M::Str("{-"), Comment, Push("Block Comment"))
                .rule(M::Str("\"\"\""), String, Push("Triple String"))
                .rule(M::Char('"'), String, Push("String"))
                .rule(M::Re(r"'(?:[^'\\]|\\.)'"), Char, Stay)
                .rule_with(
                    M::Re(r"%[a-z_]+"),
                    Preprocessor,
                    Stay,
                    opts().first_non_space(),
                )
                .rule(M::Kw("control"), ControlFlow, Stay)
                .rule(M::Kw("keywords"), Keyword, Stay)
                .rule(M::Kw("types"), DataType, Stay)
                .rule(
                    M::Re(r"0[xX][0-9A-Fa-f_]+|0[bB][01_]+|0[oO][0-7_]+"),
                    BaseN,
                    Stay,
                )
                .rule(M::Re(r"[0-9]+\.[0-9]+(?:[eE][+-]?[0-9]+)?"), Float, Stay)
                .rule(M::Re(r"[0-9][0-9_]*"), DecVal, Stay)
                .rule(M::Re(r"[A-Z][A-Za-z0-9_']*"), DataType, Stay)
                .rule(M::Re(r"[a-z_][A-Za-z0-9_']*"), Normal, Stay)
                .rule(M::AnyOf("+-*/%=<>!&|^~?:;,.()[]{}\\@"), Operator, Stay)
        })
        .context("Doc Comment", Documentation, |c| {
            c.rule(M::Spaces, Documentation, Stay).line_end(Pop(1))
        })
        .context("Triple String", String, |c| {
            c.rule(M::Re(r"\\."), SpecialChar, Stay)
                .rule(M::Str("\"\"\""), String, Pop(1))
        });
    let lang = common::line_comment_context(lang, "Line Comment");
    let lang = common::nested_comment(lang, "Block Comment", "{-", "-}");
    common::quoted(lang, "String", '"', String, Some((r"\\.", SpecialChar))).build()
}

pub(crate) fn literate_curry() -> Syntax {
    Lang::new(super::LITERATE_CURRY)
        .context("Text", Normal, |c| {
            c.rule_with(M::Char('>'), Other, Push("Bird"), opts().column(0))
                .rule(M::Re(r"^\\begin\{code\}"), Preprocessor, Push("LaTeX Code"))
        })
        .context("Bird", Normal, |c| {
            c.include("Normal##Curry").line_end(Pop(1))
        })
        .context("LaTeX Code", Normal, |c| {
            c.rule(M::Re(r"^\\end\{code\}"), Preprocessor, Pop(1))
                .include("Normal##Curry")
        })
        .build()
}

pub(crate) fn ocamllex() -> Syntax {
    let lang = Lang::new(super::OCAMLLEX)
        .list("lex_keywords", OCAMLLEX_KEYWORDS)
        .list("ocaml_keywords", OCAML_MINI_KEYWORDS)
        .context("Normal", Normal, |c| {
            c.rule(M::Str("(*"), Comment, Push("Comment"))
                .rule(M::Char('"'), String, Push("String"))
                .rule(M::Re(r"'(?:[^'\\]|\\.)'"), Char, Stay)
                .rule(M::Char('{'), Preprocessor, Push("Action"))
                .rule(M::Kw("lex_keywords"), Keyword, Stay)
                .rule(M::Kw("ocaml_keywords"), ControlFlow, Stay)
                .rule(M::Re(r"[0-9]+"), DecVal, Stay)
                .rule(M::Ident, Normal, Stay)
                .rule(M::AnyOf("|*+?()[]-=^_"), Operator, Stay)
        })
        .context("Action", Normal, |c| {
            c.rule(M::Char('}'), Preprocessor, Pop(1))
                .rule(M::Char('{'), Normal, Push("Action Brace"))
                .include("Normal##Objective Caml")
        })
        .context("Action Brace", Normal, |c| {
            c.rule(M::Char('}'), Normal, Pop(1))
                .rule(M::Char('{'), Normal, Push("Action Brace"))
                .include("Normal##Objective Caml")
        });
    let lang = common::nested_comment(lang, "Comment", "(*", "*)");
    common::quoted(lang, "String", '"', String, Some((r"\\.", SpecialChar))).build()
}

pub(crate) fn ocamlyacc() -> Syntax {
    let lang = Lang::new(super::OCAMLYACC)
        .list("ocaml_keywords", OCAML_MINI_KEYWORDS)
        .context("Normal", Normal, |c| {
            let c = common::slash_comments(c);
            c.rule(M::Str("(*"), Comment, Push("ML Comment"))
                .rule(M::Str("%{"), Preprocessor, Push("Header"))
                .rule_with(M::Str("%%"), RegionMarker, Stay, opts().column(0))
                .rule(M::Re(r"%[a-z_]+"), Preprocessor, Stay)
                .rule(M::Char('{'), Preprocessor, Push("Action"))
                .rule(M::Char('"'), String, Push("String"))
                .rule(M::Re(r"'(?:[^'\\]|\\.)'"), Char, Stay)
                .rule(M::Re(r"\$[0-9]+"), Variable, Stay)
                .rule(M::Kw("ocaml_keywords"), Keyword, Stay)
                .rule(M::Re(r"[A-Z][A-Z0-9_]*"), Constant, Stay)
                .rule(M::Ident, Normal, Stay)
                .rule(M::AnyOf(":;|<>()"), Operator, Stay)
        })
        .context("Header", Normal, |c| {
            c.rule(M::Str("%}"), Preprocessor, Pop(1))
                .include("Normal##Objective Caml")
        })
        .context("Action", Normal, |c| {
            c.rule(M::Char('}'), Preprocessor, Pop(1))
                .rule(M::Char('{'), Normal, Push("Action Brace"))
                .include("Normal##Objective Caml")
        })
        .context("Action Brace", Normal, |c| {
            c.rule(M::Char('}'), Normal, Pop(1))
                .rule(M::Char('{'), Normal, Push("Action Brace"))
                .include("Normal##Objective Caml")
        });
    let lang = common::slash_comment_contexts(lang);
    let lang = common::nested_comment(lang, "ML Comment", "(*", "*)");
    common::quoted(lang, "String", '"', String, Some((r"\\.", SpecialChar))).build()
}

pub(crate) fn pure() -> Syntax {
    let lang = Lang::new(super::PURE)
        .list("keywords", PURE_KEYWORDS)
        .list("control", PURE_CONTROL)
        .list("types", PURE_TYPES)
        .context("Normal", Normal, |c| {
            let c = common::slash_comments(c);
            c.rule_with(M::Re(r"#!.*"), Preprocessor, Stay, opts().column(0))
                .rule(M::Char('"'), String, Push("String"))
                .rule(M::Kw("control"), ControlFlow, Stay)
                .rule(M::Kw("keywords"), Keyword, Stay)
                .rule(M::Kw("types"), DataType, Stay)
                .rule(M::Re(r"0[xX][0-9A-Fa-f]+|0[bB][01]+"), BaseN, Stay)
                .rule(M::Re(r"[0-9]+\.[0-9]+(?:[eE][+-]?[0-9]+)?"), Float, Stay)
                .rule(M::Re(r"[0-9]+L?"), DecVal, Stay)
                .rule(M::Ident, Normal, Stay)
                .rule(M::AnyOf("+-*/%=<>!&|^~?:;,.()[]{}\\"), Operator, Stay)
        });
    let lang = common::slash_comment_contexts(lang);
    common::quoted(lang, "String", '"', String, Some((r"\\.", SpecialChar))).build()
}

pub(crate) fn tlaplus() -> Syntax {
    let lang = Lang::new(super::TLAPLUS)
        .list("keywords", TLA_KEYWORDS)
        .list("constants", TLA_CONSTANTS)
        .context("Normal", Normal, |c| {
            c.rule(M::Str("\\*"), Comment, Push("Line Comment"))
                .rule(M::Str("(*"), Comment, Push("Block Comment"))
                .rule(M::Re(r"----|===="), RegionMarker, Stay)
                .rule(M::Char('"'), String, Push("String"))
                .rule(M::Re(r"\\[A-Za-z]+"), Operator, Stay)
                .rule(M::Kw("keywords"), Keyword, Stay)
                .rule(M::Kw("constants"), Constant, Stay)
                .rule(M::Re(r"[0-9]+"), DecVal, Stay)
                .rule(M::Ident, Normal, Stay)
                .rule(M::AnyOf("/\\=<>+-*#:,.()[]{}|~!&'@"), Operator, Stay)
        });
    let lang = common::line_comment_context(lang, "Line Comment");
    let lang = common::nested_comment(lang, "Block Comment", "(*", "*)");
    common::quoted(lang, "String", '"', String, Some((r"\\.", SpecialChar))).build()
}

const AGDA_KEYWORDS: &[&str] = &[
    "abstract",
    "codata",
    "coinductive",
    "constructor",
    "data",
    "do",
    "eta-equality",
    "field",
    "forall",
    "hiding",
    "import",
    "in",
    "inductive",
    "infix",
    "infixl",
    "infixr",
    "instance",
    "interleaved",
    "let",
    "macro",
    "module",
    "mutual",
    "no-eta-equality",
    "open",
    "overlap",
    "pattern",
    "postulate",
    "primitive",
    "private",
    "public",
    "quote",
    "quoteContext",
    "quoteGoal",
    "quoteTerm",
    "record",
    "renaming",
    "rewrite",
    "syntax",
    "tactic",
    "unquote",
    "unquoteDecl",
    "unquoteDef",
    "using",
    "variable",
    "where",
    "with",
];

const AGDA_TYPES: &[&str] = &["Level", "Prop", "SSet", "Set", "Set0", "Set1"];

const ATS_KEYWORDS: &[&str] = &[
    "absprop",
    "abstype",
    "absview",
    "absviewtype",
    "absvtype",
    "and",
    "as",
    "assume",
    "begin",
    "castfn",
    "classdec",
    "dataprop",
    "datasort",
    "datatype",
    "dataview",
    "dataviewtype",
    "datavtype",
    "dynload",
    "end",
    "exception",
    "extern",
    "extype",
    "extval",
    "fn",
    "fnx",
    "fun",
    "implement",
    "in",
    "infix",
    "infixl",
    "infixr",
    "lam",
    "let",
    "llam",
    "local",
    "macdef",
    "macrodef",
    "nonfix",
    "of",
    "op",
    "overload",
    "postfix",
    "praxi",
    "prefix",
    "prfn",
    "prfun",
    "prval",
    "rec",
    "ref",
    "sortdef",
    "sta",
    "stacst",
    "stadef",
    "staload",
    "static",
    "symintr",
    "tkindef",
    "typedef",
    "val",
    "var",
    "viewdef",
    "viewtypedef",
    "vtypedef",
    "where",
    "with",
    "withtype",
];

const ATS_CONTROL: &[&str] = &[
    "case", "do", "else", "for", "if", "raise", "sif", "then", "try", "when", "while",
];

const ATS_TYPES: &[&str] = &[
    "bool", "char", "double", "float", "int", "lint", "ptr", "size_t", "string", "uint", "void",
];

const CURRY_KEYWORDS: &[&str] = &[
    "class",
    "data",
    "default",
    "deriving",
    "external",
    "forall",
    "foreign",
    "free",
    "hiding",
    "import",
    "in",
    "infix",
    "infixl",
    "infixr",
    "instance",
    "let",
    "module",
    "newtype",
    "qualified",
    "type",
    "where",
];

const CURRY_CONTROL: &[&str] = &["case", "do", "else", "fcase", "if", "of", "then"];

const CURRY_TYPES: &[&str] = &[
    "Bool", "Char", "Either", "Float", "IO", "Int", "Maybe", "Ordering", "String", "Success",
];

const IDRIS_KEYWORDS: &[&str] = &[
    "abstract",
    "auto",
    "codata",
    "constructor",
    "covering",
    "data",
    "default",
    "dsl",
    "export",
    "forall",
    "hiding",
    "implementation",
    "implicit",
    "import",
    "impossible",
    "in",
    "infix",
    "infixl",
    "infixr",
    "interface",
    "let",
    "module",
    "mutual",
    "namespace",
    "parameters",
    "partial",
    "prefix",
    "private",
    "proof",
    "public",
    "record",
    "rewrite",
    "total",
    "using",
    "where",
    "with",
];

const IDRIS_CONTROL: &[&str] = &["case", "do", "else", "if", "of", "then"];

const IDRIS_TYPES: &[&str] = &[
    "Bool", "Char", "Double", "IO", "Int", "Integer", "List", "Maybe", "Nat", "String", "Type",
    "Vect", "Void",
];

const OCAMLLEX_KEYWORDS: &[&str] = &[
    "and", "as", "eof", "let", "parse", "refill", "rule", "shortest",
];

const OCAML_MINI_KEYWORDS: &[&str] = &[
    "begin", "else", "end", "fun", "function", "if", "in", "match", "rec", "then", "try", "type",
    "val", "with",
];

const PURE_KEYWORDS: &[&str] = &[
    "const",
    "def",
    "end",
    "extern",
    "in",
    "infix",
    "infixl",
    "infixr",
    "interface",
    "let",
    "namespace",
    "nonfix",
    "of",
    "outfix",
    "postfix",
    "prefix",
    "private",
    "public",
    "type",
    "using",
    "with",
];

const PURE_CONTROL: &[&str] = &[
    "case",
    "catch",
    "else",
    "if",
    "otherwise",
    "then",
    "throw",
    "when",
];

const PURE_TYPES: &[&str] = &[
    "bigint", "bool", "char", "double", "expr", "int", "long", "matrix", "pointer", "short",
    "string", "void",
];

const TLA_KEYWORDS: &[&str] = &[
    "ACTION",
    "ASSUME",
    "ASSUMPTION",
    "AXIOM",
    "BY",
    "CASE",
    "CHOOSE",
    "CONSTANT",
    "CONSTANTS",
    "COROLLARY",
    "DEF",
    "DEFINE",
    "DEFS",
    "DOMAIN",
    "ELSE",
    "ENABLED",
    "EXCEPT",
    "EXTENDS",
    "HAVE",
    "HIDE",
    "IF",
    "IN",
    "INSTANCE",
    "LAMBDA",
    "LEMMA",
    "LET",
    "LOCAL",
    "MODULE",
    "NEW",
    "OBVIOUS",
    "OMITTED",
    "ONLY",
    "OTHER",
    "PICK",
    "PROOF",
    "PROPOSITION",
    "PROVE",
    "QED",
    "RECURSIVE",
    "SF_",
    "STATE",
    "SUBSET",
    "SUFFICES",
    "TAKE",
    "TEMPORAL",
    "THEN",
    "THEOREM",
    "UNCHANGED",
    "UNION",
    "USE",
    "VARIABLE",
    "VARIABLES",
    "WF_",
    "WITH",
    "WITNESS",
];

const TLA_CONSTANTS: &[&str] = &["BOOLEAN", "FALSE", "Int", "Nat", "Real", "STRING", "TRUE"];

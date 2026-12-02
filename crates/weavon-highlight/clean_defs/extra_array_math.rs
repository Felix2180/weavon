//! Clean-room syntax definitions for array, computer-algebra, and statistical languages:
//! GAP, J, K, Mathematica, Maxima, Q, Scilab, Stata.

use super::{Lang, M, Switch::*, common, opts};
use crate::syntax::Syntax;
use crate::token::TokenType::*;

pub(crate) fn gap() -> Syntax {
    let lang = Lang::new(super::GAP)
        .list("keywords", GAP_KEYWORDS)
        .list("control", GAP_CONTROL)
        .list("constants", GAP_CONSTANTS)
        .context("Normal", Normal, |c| {
            let c = common::hash_comment(c);
            c.rule(M::Char('"'), String, Push("String"))
                .rule(M::Re(r"'(?:[^'\\]|\\.)'"), Char, Stay)
                .rule(M::Kw("control"), ControlFlow, Stay)
                .rule(M::Kw("keywords"), Keyword, Stay)
                .rule(M::Kw("constants"), Constant, Stay)
                .rule(M::Re(r"[0-9]+\.[0-9]+(?:[eE][+-]?[0-9]+)?"), Float, Stay)
                .rule(M::Re(r"[0-9]+"), DecVal, Stay)
                .rule(M::Ident, Normal, Stay)
                .rule(M::AnyOf("+-*/^=<>:.,;()[]{}!~"), Operator, Stay)
        });
    let lang = common::hash_comment_context(lang);
    common::quoted(lang, "String", '"', String, Some((r"\\.", SpecialChar))).build()
}

pub(crate) fn j_lang() -> Syntax {
    let lang = Lang::new(super::J)
        .weak_delims(".")
        .list("control", J_CONTROL)
        .context("Normal", Normal, |c| {
            let c = common::line_comment(c, "NB.", "Comment");
            c.rule(M::Char('\''), String, Push("String"))
                .rule(M::Kw("control"), ControlFlow, Stay)
                .rule(
                    M::Re(r"(?:for|goto|label)_[A-Za-z0-9_]+\."),
                    ControlFlow,
                    Stay,
                )
                .rule(M::Re(r"[0-9]+b[0-9A-Za-z.]+"), BaseN, Stay)
                .rule(
                    M::Re(r"_?[0-9]+\.[0-9]+(?:[eEjJpP]_?[0-9.]+)?"),
                    Float,
                    Stay,
                )
                .rule(M::Re(r"_?[0-9]+"), DecVal, Stay)
                .rule(M::Str("=:"), Operator, Stay)
                .rule(M::Str("=."), Operator, Stay)
                .rule(M::Ident, Normal, Stay)
                .rule(M::AnyOf("+-*%^$=<>~|,.#:;!@&?/{}[]()\\\""), Operator, Stay)
        });
    let lang = common::line_comment_context(lang, "Comment");
    common::quoted(lang, "String", '\'', String, Some(("''", SpecialChar))).build()
}

pub(crate) fn k_lang() -> Syntax {
    let lang = Lang::new(super::K)
        .list("control", K_CONTROL)
        .context("Normal", Normal, |c| {
            c.rule_with(
                M::Char('/'),
                Comment,
                Push("Comment"),
                opts().first_non_space(),
            )
            .rule(M::Re(r"[ \t]+/"), Comment, Push("Comment"))
            .rule_with(M::Re(r"\\[a-zA-Z]+"), Preprocessor, Stay, opts().column(0))
            .rule(M::Char('"'), String, Push("String"))
            .rule(M::Re(r"`[A-Za-z0-9_.]*"), Constant, Stay)
            .rule(M::Kw("control"), ControlFlow, Stay)
            .rule(M::Re(r"0x[0-9A-Fa-f]+"), BaseN, Stay)
            .rule(M::Re(r"0[nNwW]"), Constant, Stay)
            .rule(M::Re(r"[0-9]+\.[0-9]*(?:[eE][+-]?[0-9]+)?"), Float, Stay)
            .rule(M::Re(r"[0-9]+"), DecVal, Stay)
            .rule(M::Ident, Normal, Stay)
            .rule(M::AnyOf("+-*%^$=<>~|,.#:;!@&?/'\\()[]{}"), Operator, Stay)
        });
    let lang = common::line_comment_context(lang, "Comment");
    common::quoted(lang, "String", '"', String, Some((r"\\.", SpecialChar))).build()
}

pub(crate) fn mathematica() -> Syntax {
    let lang = Lang::new(super::MATHEMATICA)
        .list("builtins", MATHEMATICA_BUILTINS)
        .list("constants", MATHEMATICA_CONSTANTS)
        .context("Normal", Normal, |c| {
            c.rule(M::Str("(*"), Comment, Push("Comment"))
                .rule(M::Char('"'), String, Push("String"))
                .rule(M::Re(r"##?[0-9]*"), Variable, Stay)
                .rule(M::Kw("builtins"), BuiltIn, Stay)
                .rule(M::Kw("constants"), Constant, Stay)
                .rule(M::Re(r"[0-9]+\^\^[0-9A-Za-z.]+"), BaseN, Stay)
                .rule(M::Re(r"[0-9]+\.[0-9]*(?:\*\^[+-]?[0-9]+)?"), Float, Stay)
                .rule(M::Re(r"[0-9]+"), DecVal, Stay)
                .rule(M::Re(r"[A-Za-z$][A-Za-z0-9$`]*"), Normal, Stay)
                .rule(M::AnyOf("+-*/^=<>!&|?:;,.()[]{}@~_"), Operator, Stay)
        });
    let lang = common::nested_comment(lang, "Comment", "(*", "*)");
    common::quoted(lang, "String", '"', String, Some((r"\\.", SpecialChar))).build()
}

pub(crate) fn maxima() -> Syntax {
    let lang = Lang::new(super::MAXIMA)
        .weak_delims("%")
        .list("keywords", MAXIMA_KEYWORDS)
        .list("builtins", MAXIMA_BUILTINS)
        .list("constants", MAXIMA_CONSTANTS)
        .context("Normal", Normal, |c| {
            c.rule(M::Str("/*"), Comment, Push("Comment"))
                .rule(M::Char('"'), String, Push("String"))
                .rule(M::Kw("keywords"), Keyword, Stay)
                .rule(M::Kw("builtins"), BuiltIn, Stay)
                .rule(M::Kw("constants"), Constant, Stay)
                .rule(M::Re(r"[0-9]+\.[0-9]+(?:[eEbB][+-]?[0-9]+)?"), Float, Stay)
                .rule(M::Re(r"[0-9]+"), DecVal, Stay)
                .rule(M::Ident, Normal, Stay)
                .rule(M::AnyOf("+-*/^=<>#:;,$()[]{}!~'"), Operator, Stay)
        });
    let lang = common::nested_comment(lang, "Comment", "/*", "*/");
    common::quoted(lang, "String", '"', String, Some((r"\\.", SpecialChar))).build()
}

pub(crate) fn q_lang() -> Syntax {
    let lang = Lang::new(super::Q)
        .list("keywords", Q_KEYWORDS)
        .context("Normal", Normal, |c| {
            c.rule_with(
                M::Char('/'),
                Comment,
                Push("Comment"),
                opts().first_non_space(),
            )
            .rule(M::Re(r"[ \t]+/"), Comment, Push("Comment"))
            .rule_with(M::Re(r"\\[a-zA-Z]+"), Preprocessor, Stay, opts().column(0))
            .rule(M::Char('"'), String, Push("String"))
            .rule(M::Re(r"`[A-Za-z0-9_.:/]*"), Constant, Stay)
            .rule(M::Kw("keywords"), Keyword, Stay)
            .rule(M::Re(r"0x[0-9A-Fa-f]+"), BaseN, Stay)
            .rule(M::Re(r"0[nNwW][bhijefcspmdznuvt]?"), Constant, Stay)
            .rule(M::Re(r"[0-9]{4}\.[0-9]{2}\.[0-9]{2}"), DecVal, Stay)
            .rule(
                M::Re(r"[0-9]+\.[0-9]*(?:[eE][+-]?[0-9]+)?[ef]?"),
                Float,
                Stay,
            )
            .rule(M::Re(r"[0-9]+[bhijefcspmdznuvt]?"), DecVal, Stay)
            .rule(M::Ident, Normal, Stay)
            .rule(M::AnyOf("+-*%^$=<>~|,.#:;!@&?/'\\()[]{}"), Operator, Stay)
        });
    let lang = common::line_comment_context(lang, "Comment");
    common::quoted(lang, "String", '"', String, Some((r"\\.", SpecialChar))).build()
}

pub(crate) fn scilab() -> Syntax {
    let lang = Lang::new(super::SCI)
        .weak_delims("%")
        .list("keywords", SCILAB_KEYWORDS)
        .list("constants", SCILAB_CONSTANTS)
        .context("Normal", Normal, |c| {
            let c = common::slash_comments(c);
            c.rule(M::Kw("keywords"), Keyword, Stay)
                .rule(M::Kw("constants"), Constant, Stay)
                .rule(M::Char('"'), String, Push("Double String"))
                .rule(
                    M::Re(r"(?:[0-9]+(?:\.[0-9]+)?|\.[0-9]+)(?:[eEdD][+-]?[0-9]+)?"),
                    Float,
                    Push("After Value"),
                )
                .rule(M::Ident, Normal, Push("After Value"))
                .rule(M::AnyOf(")]}"), Normal, Push("After Value"))
                .rule(M::Char('\''), String, Push("Single String"))
                .rule(M::AnyOf("+-*/\\^=<>~&|:;,()[]{}.@"), Operator, Stay)
        })
        .context("After Value", Normal, |c| {
            c.rule(M::Char('\''), Operator, Stay).fallthrough(Pop(1))
        });
    let lang = common::slash_comment_contexts(lang);
    let lang = common::quoted(
        lang,
        "Double String",
        '"',
        String,
        Some(("\"\"", SpecialChar)),
    );
    common::quoted(
        lang,
        "Single String",
        '\'',
        String,
        Some(("''", SpecialChar)),
    )
    .build()
}

pub(crate) fn stata() -> Syntax {
    let lang = Lang::new(super::STATA)
        .list("keywords", STATA_KEYWORDS)
        .list("types", STATA_TYPES)
        .context("Normal", Normal, |c| {
            let c = common::slash_comments(c);
            c.rule_with(
                M::Char('*'),
                Comment,
                Push("Star Comment"),
                opts().first_non_space(),
            )
            .rule(M::Str("`\""), String, Push("Compound String"))
            .rule(M::Char('"'), String, Push("String"))
            .rule(M::Re(r"`[A-Za-z_][A-Za-z0-9_]*'"), Variable, Stay)
            .rule(M::Re(r"\$\{?[A-Za-z_][A-Za-z0-9_]*\}?"), Variable, Stay)
            .rule(M::Kw("keywords"), Keyword, Stay)
            .rule(M::Kw("types"), DataType, Stay)
            .rule(M::Re(r"[0-9]+\.[0-9]+(?:[eE][+-]?[0-9]+)?"), Float, Stay)
            .rule(M::Re(r"[0-9]+"), DecVal, Stay)
            .rule(M::Ident, Normal, Stay)
            .rule(M::AnyOf("+-*/^=<>!&|~?:;,.()[]{}"), Operator, Stay)
        })
        .context("Compound String", String, |c| {
            c.rule(M::Str("\"'"), String, Pop(1))
        });
    let lang = common::slash_comment_contexts(lang);
    let lang = common::line_comment_context(lang, "Star Comment");
    common::quoted(lang, "String", '"', String, None).build()
}

const GAP_KEYWORDS: &[&str] = &[
    "Assert",
    "Info",
    "TryNextMethod",
    "and",
    "atomic",
    "end",
    "function",
    "in",
    "local",
    "mod",
    "not",
    "or",
    "readonly",
    "readwrite",
    "rec",
];

const GAP_CONTROL: &[&str] = &[
    "break", "continue", "do", "elif", "else", "fi", "for", "if", "od", "repeat", "return", "then",
    "until", "while",
];

const GAP_CONSTANTS: &[&str] = &["fail", "false", "infinity", "true"];

const J_CONTROL: &[&str] = &[
    "assert.",
    "break.",
    "case.",
    "catch.",
    "catchd.",
    "catcht.",
    "continue.",
    "do.",
    "else.",
    "elseif.",
    "end.",
    "fcase.",
    "for.",
    "if.",
    "return.",
    "select.",
    "throw.",
    "try.",
    "while.",
    "whilst.",
];

const K_CONTROL: &[&str] = &["do", "if", "while"];

const MATHEMATICA_BUILTINS: &[&str] = &[
    "Append",
    "Apply",
    "Association",
    "Begin",
    "BeginPackage",
    "Block",
    "Break",
    "Cases",
    "Catch",
    "Continue",
    "D",
    "Do",
    "End",
    "EndPackage",
    "Expand",
    "Factor",
    "First",
    "Flatten",
    "For",
    "FullSimplify",
    "Function",
    "Graphics",
    "Grid",
    "If",
    "Integrate",
    "Join",
    "Last",
    "Length",
    "Limit",
    "List",
    "Map",
    "MatrixForm",
    "Module",
    "Most",
    "N",
    "Part",
    "Plot",
    "Prepend",
    "Print",
    "Product",
    "Rest",
    "Return",
    "Rule",
    "Select",
    "Series",
    "Simplify",
    "Solve",
    "Sort",
    "Sum",
    "Switch",
    "Table",
    "Throw",
    "Which",
    "While",
    "With",
];

const MATHEMATICA_CONSTANTS: &[&str] = &[
    "All",
    "Automatic",
    "E",
    "False",
    "I",
    "Infinity",
    "None",
    "Null",
    "Pi",
    "True",
];

const MAXIMA_KEYWORDS: &[&str] = &[
    "and", "do", "else", "elseif", "for", "from", "if", "in", "not", "or", "step", "then", "thru",
    "unless", "while",
];

const MAXIMA_BUILTINS: &[&str] = &[
    "block",
    "define",
    "diff",
    "ev",
    "expand",
    "factor",
    "integrate",
    "kill",
    "limit",
    "load",
    "local",
    "makelist",
    "map",
    "matrix",
    "plot2d",
    "plot3d",
    "print",
    "ratsimp",
    "return",
    "simplify",
    "solve",
    "subst",
    "sum",
    "taylor",
    "trigsimp",
];

const MAXIMA_CONSTANTS: &[&str] = &[
    "%e", "%gamma", "%i", "%phi", "%pi", "false", "ind", "inf", "infinity", "minf", "true", "und",
];

const Q_KEYWORDS: &[&str] = &[
    "abs",
    "acos",
    "aj",
    "aj0",
    "all",
    "and",
    "any",
    "asc",
    "asin",
    "asof",
    "atan",
    "attr",
    "avg",
    "avgs",
    "bin",
    "binr",
    "by",
    "ceiling",
    "cols",
    "cor",
    "cos",
    "count",
    "cov",
    "cross",
    "csv",
    "cut",
    "delete",
    "deltas",
    "desc",
    "dev",
    "differ",
    "distinct",
    "div",
    "do",
    "each",
    "ej",
    "ema",
    "enlist",
    "eval",
    "except",
    "exec",
    "exit",
    "exp",
    "fby",
    "fills",
    "first",
    "flip",
    "floor",
    "from",
    "get",
    "group",
    "hclose",
    "hcount",
    "hdel",
    "hopen",
    "hsym",
    "iasc",
    "idesc",
    "if",
    "ij",
    "in",
    "insert",
    "inter",
    "inv",
    "key",
    "keys",
    "last",
    "like",
    "lj",
    "load",
    "log",
    "lower",
    "lsq",
    "ltrim",
    "mavg",
    "max",
    "maxs",
    "mcount",
    "md5",
    "mdev",
    "med",
    "meta",
    "min",
    "mins",
    "mmax",
    "mmin",
    "mmu",
    "mod",
    "msum",
    "neg",
    "next",
    "not",
    "null",
    "or",
    "over",
    "parse",
    "peach",
    "pj",
    "prd",
    "prds",
    "prev",
    "prior",
    "rand",
    "rank",
    "ratios",
    "raze",
    "read0",
    "read1",
    "reciprocal",
    "reverse",
    "rotate",
    "rtrim",
    "save",
    "scan",
    "scov",
    "sdev",
    "select",
    "set",
    "show",
    "signum",
    "sin",
    "sqrt",
    "ss",
    "ssr",
    "string",
    "sublist",
    "sum",
    "sums",
    "sv",
    "system",
    "tables",
    "tan",
    "til",
    "trim",
    "type",
    "uj",
    "ungroup",
    "union",
    "update",
    "upper",
    "upsert",
    "value",
    "var",
    "vs",
    "wavg",
    "where",
    "while",
    "within",
    "wj",
    "wsum",
    "xasc",
    "xbar",
    "xcol",
    "xcols",
    "xdesc",
    "xexp",
    "xgroup",
    "xkey",
    "xlog",
    "xprev",
    "xrank",
];

const SCILAB_KEYWORDS: &[&str] = &[
    "abort",
    "break",
    "case",
    "catch",
    "clear",
    "continue",
    "do",
    "else",
    "elseif",
    "end",
    "endfunction",
    "for",
    "function",
    "global",
    "if",
    "pause",
    "quit",
    "resume",
    "return",
    "select",
    "then",
    "try",
    "while",
];

const SCILAB_CONSTANTS: &[&str] = &[
    "%F", "%T", "%e", "%eps", "%f", "%i", "%inf", "%io", "%nan", "%pi", "%s", "%t", "%z",
];

const STATA_KEYWORDS: &[&str] = &[
    "append",
    "assert",
    "by",
    "bysort",
    "capture",
    "cd",
    "clear",
    "collapse",
    "confirm",
    "continue",
    "count",
    "describe",
    "di",
    "display",
    "do",
    "drop",
    "egen",
    "else",
    "end",
    "ereturn",
    "estimates",
    "exit",
    "expand",
    "export",
    "foreach",
    "format",
    "forvalues",
    "gen",
    "generate",
    "global",
    "graph",
    "help",
    "if",
    "import",
    "in",
    "infile",
    "input",
    "keep",
    "label",
    "levelsof",
    "list",
    "local",
    "log",
    "logit",
    "macro",
    "mata",
    "matrix",
    "merge",
    "nobreak",
    "noisily",
    "order",
    "preserve",
    "probit",
    "program",
    "quietly",
    "recode",
    "reg",
    "regress",
    "rename",
    "replace",
    "reshape",
    "restore",
    "return",
    "sample",
    "save",
    "scalar",
    "set",
    "sort",
    "sreturn",
    "sum",
    "summarize",
    "syntax",
    "sysuse",
    "tab",
    "table",
    "tabulate",
    "tempname",
    "tempvar",
    "test",
    "twoway",
    "use",
    "version",
    "webuse",
    "while",
    "xtreg",
    "xtset",
];

const STATA_TYPES: &[&str] = &["byte", "double", "float", "int", "long", "str", "strL"];

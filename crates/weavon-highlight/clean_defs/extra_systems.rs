//! Clean-room syntax definitions for systems, Pascal-family, BASIC, and parser-generator languages:
//! Ada, Eiffel, IDL, Lex/Flex, Modula-3, MonoBasic, Pascal, PureBasic, Yacc/Bison.

use super::{Lang, M, Switch::*, common, opts};
use crate::syntax::Syntax;
use crate::token::TokenType::*;

pub(crate) fn ada() -> Syntax {
    let lang = Lang::new(super::ADA)
        .list("keywords", ADA_KEYWORDS)
        .list("control", ADA_CONTROL)
        .list("types", ADA_TYPES)
        .context("Normal", Normal, |c| {
            let c = common::line_comment(c, "--", "Line Comment");
            c.rule(M::Char('"'), String, Push("String"))
                .rule(M::Re(r"'[^']'"), Char, Stay)
                .rule(M::Re(r"'[A-Za-z][A-Za-z0-9_]*"), Attribute, Stay)
                .rule(M::KwI("control"), ControlFlow, Stay)
                .rule(M::KwI("keywords"), Keyword, Stay)
                .rule(M::KwI("types"), DataType, Stay)
                .rule(
                    M::Re(r"[0-9]+#[0-9A-Fa-f_]+(?:\.[0-9A-Fa-f_]+)?#(?:[eE][+-]?[0-9_]+)?"),
                    BaseN,
                    Stay,
                )
                .rule(
                    M::Re(r"[0-9][0-9_]*\.[0-9][0-9_]*(?:[eE][+-]?[0-9_]+)?"),
                    Float,
                    Stay,
                )
                .rule(M::Re(r"[0-9][0-9_]*(?:[eE][+-]?[0-9_]+)?"), DecVal, Stay)
                .rule(M::Ident, Normal, Stay)
                .rule(M::AnyOf("+-*/=<>:&|.,;()"), Operator, Stay)
        });
    let lang = common::line_comment_context(lang, "Line Comment");
    common::quoted(lang, "String", '"', String, Some(("\"\"", SpecialChar))).build()
}

pub(crate) fn eiffel() -> Syntax {
    let lang = Lang::new(super::EIFFEL)
        .list("keywords", EIFFEL_KEYWORDS)
        .list("control", EIFFEL_CONTROL)
        .list("types", EIFFEL_TYPES)
        .list("constants", EIFFEL_CONSTANTS)
        .context("Normal", Normal, |c| {
            let c = common::line_comment(c, "--", "Line Comment");
            c.rule(M::Str("\"["), VerbatimString, Push("Verbatim"))
                .rule(M::Char('"'), String, Push("String"))
                .rule(M::Re(r"'(?:[^'%]|%.)'"), Char, Stay)
                .rule(M::Kw("control"), ControlFlow, Stay)
                .rule(M::Kw("keywords"), Keyword, Stay)
                .rule(M::Kw("types"), DataType, Stay)
                .rule(M::Kw("constants"), Constant, Stay)
                .rule(
                    M::Re(r"0[xX][0-9A-Fa-f_]+|0[bB][01_]+|0[cC][0-7_]+"),
                    BaseN,
                    Stay,
                )
                .rule(
                    M::Re(r"[0-9][0-9_]*\.[0-9][0-9_]*(?:[eE][+-]?[0-9_]+)?"),
                    Float,
                    Stay,
                )
                .rule(M::Re(r"[0-9][0-9_]*"), DecVal, Stay)
                .rule(M::Ident, Normal, Stay)
                .rule(M::AnyOf("+-*/=<>~:?.,;()[]{}!@#|\\"), Operator, Stay)
        })
        .context("Verbatim", VerbatimString, |c| {
            c.rule(M::Str("]\""), VerbatimString, Pop(1))
        });
    let lang = common::line_comment_context(lang, "Line Comment");
    common::quoted(lang, "String", '"', String, Some(("%.", SpecialChar))).build()
}

pub(crate) fn idl() -> Syntax {
    let lang = Lang::new(super::IDL)
        .list("keywords", IDL_KEYWORDS)
        .list("types", IDL_TYPES)
        .list("constants", IDL_CONSTANTS)
        .context("Normal", Normal, |c| {
            let c = common::slash_comments(c);
            c.rule_with(
                M::Re(r"#[ \t]*[a-z]+"),
                Preprocessor,
                Stay,
                opts().first_non_space(),
            )
            .rule(M::Char('"'), String, Push("String"))
            .rule(M::Re(r"'(?:[^'\\]|\\.)'"), Char, Stay)
            .rule(M::Kw("keywords"), Keyword, Stay)
            .rule(M::Kw("types"), DataType, Stay)
            .rule(M::Kw("constants"), Constant, Stay)
            .rule(M::Re(r"0[xX][0-9A-Fa-f]+"), BaseN, Stay)
            .rule(M::Re(r"[0-9]+\.[0-9]+(?:[eE][+-]?[0-9]+)?"), Float, Stay)
            .rule(M::Re(r"[0-9]+"), DecVal, Stay)
            .rule(M::Ident, Normal, Stay)
            .rule(M::AnyOf("+-*/%=<>!&|^~?:;,.()[]{}"), Operator, Stay)
        });
    let lang = common::slash_comment_contexts(lang);
    common::quoted(lang, "String", '"', String, Some((r"\\.", SpecialChar))).build()
}

pub(crate) fn lex() -> Syntax {
    let lang = Lang::new(super::LEX)
        .list("keywords", C_MINI_KEYWORDS)
        .list("types", C_MINI_TYPES)
        .context("Normal", Normal, |c| {
            let c = common::slash_comments(c);
            c.rule(M::Str("%{"), Preprocessor, Push("C Block"))
                .rule_with(M::Str("%%"), RegionMarker, Stay, opts().column(0))
                .rule_with(
                    M::Re(r"%[a-zA-Z0-9_-]+"),
                    Preprocessor,
                    Stay,
                    opts().column(0),
                )
                .rule(M::Char('"'), String, Push("String"))
                .rule(M::Re(r"'(?:[^'\\]|\\.)'"), Char, Stay)
                .rule(M::Re(r"<[A-Za-z0-9_,*]+>"), Attribute, Stay)
                .rule(M::Kw("keywords"), Keyword, Stay)
                .rule(M::Kw("types"), DataType, Stay)
                .rule(M::Re(r"0[xX][0-9A-Fa-f]+"), BaseN, Stay)
                .rule(M::Re(r"[0-9]+\.[0-9]+(?:[eE][+-]?[0-9]+)?"), Float, Stay)
                .rule(M::Re(r"[0-9]+"), DecVal, Stay)
                .rule(M::Ident, Normal, Stay)
                .rule(M::AnyOf("+-*/%=<>!&|^~?:;,.()[]{}"), Operator, Stay)
        })
        .context("C Block", Normal, |c| {
            c.rule(M::Str("%}"), Preprocessor, Pop(1))
                .include("Normal##C")
        });
    let lang = common::slash_comment_contexts(lang);
    common::quoted(lang, "String", '"', String, Some((r"\\.", SpecialChar))).build()
}

pub(crate) fn modula3() -> Syntax {
    let lang = Lang::new(super::MODULA3)
        .list("keywords", MODULA3_KEYWORDS)
        .list("control", MODULA3_CONTROL)
        .list("types", MODULA3_TYPES)
        .list("constants", MODULA3_CONSTANTS)
        .context("Normal", Normal, |c| {
            c.rule(M::Str("(*"), Comment, Push("Comment"))
                .rule(M::Str("<*"), Preprocessor, Push("Pragma"))
                .rule(M::Char('"'), String, Push("String"))
                .rule(M::Re(r"'(?:[^'\\]|\\.)'"), Char, Stay)
                .rule(M::Kw("control"), ControlFlow, Stay)
                .rule(M::Kw("keywords"), Keyword, Stay)
                .rule(M::Kw("types"), DataType, Stay)
                .rule(M::Kw("constants"), Constant, Stay)
                .rule(M::Re(r"[0-9]+_[0-9A-Fa-f]+"), BaseN, Stay)
                .rule(
                    M::Re(r"[0-9]+\.[0-9]+(?:[eEdDxX][+-]?[0-9]+)?"),
                    Float,
                    Stay,
                )
                .rule(M::Re(r"[0-9]+"), DecVal, Stay)
                .rule(M::Ident, Normal, Stay)
                .rule(M::AnyOf("+-*/=<>#:;,()[]{}.^&|"), Operator, Stay)
        })
        .context("Pragma", Preprocessor, |c| {
            c.rule(M::Str("*>"), Preprocessor, Pop(1))
        });
    let lang = common::nested_comment(lang, "Comment", "(*", "*)");
    common::quoted(lang, "String", '"', String, Some((r"\\.", SpecialChar))).build()
}

pub(crate) fn monobasic() -> Syntax {
    let lang = Lang::new(super::MONOBASIC)
        .list("keywords", VB_KEYWORDS)
        .list("control", VB_CONTROL)
        .list("types", VB_TYPES)
        .list("constants", VB_CONSTANTS)
        .context("Normal", Normal, |c| {
            c.rule(M::Char('\''), Comment, Push("Comment"))
                .rule_with(
                    M::Re(r"#[ \t]*(?:If|ElseIf|Else|End|Const|Region|ExternalSource)\b"),
                    Preprocessor,
                    Stay,
                    opts().first_non_space().insensitive(),
                )
                .rule(M::Char('"'), String, Push("String"))
                .rule(M::KwI("control"), ControlFlow, Stay)
                .rule(M::KwI("keywords"), Keyword, Stay)
                .rule(M::KwI("types"), DataType, Stay)
                .rule(M::KwI("constants"), Constant, Stay)
                .rule(M::Re(r"&[Hh][0-9A-Fa-f]+|&[Oo][0-7]+"), BaseN, Stay)
                .rule(
                    M::Re(r"[0-9]+\.[0-9]+(?:[eE][+-]?[0-9]+)?[FRDfrd]?"),
                    Float,
                    Stay,
                )
                .rule(M::Re(r"[0-9]+[SILUCsiluc]*"), DecVal, Stay)
                .rule(M::Ident, Normal, Stay)
                .rule(M::AnyOf("+-*/\\^=<>:&.,()"), Operator, Stay)
        });
    let lang = common::line_comment_context(lang, "Comment");
    common::quoted(lang, "String", '"', String, Some(("\"\"", SpecialChar))).build()
}

pub(crate) fn pascal() -> Syntax {
    let lang = Lang::new(super::PASCAL)
        .list("keywords", PASCAL_KEYWORDS)
        .list("control", PASCAL_CONTROL)
        .list("types", PASCAL_TYPES)
        .list("constants", PASCAL_CONSTANTS)
        .context("Normal", Normal, |c| {
            let c = common::line_comment(c, "//", "Line Comment");
            c.rule(M::Str("{$"), Preprocessor, Push("Directive Brace"))
                .rule(M::Str("(*$"), Preprocessor, Push("Directive Paren"))
                .rule(M::Char('{'), Comment, Push("Brace Comment"))
                .rule(M::Str("(*"), Comment, Push("Paren Comment"))
                .rule(M::Char('\''), String, Push("String"))
                .rule(M::Re(r"#(?:\$[0-9A-Fa-f]+|[0-9]+)"), Char, Stay)
                .rule(M::KwI("control"), ControlFlow, Stay)
                .rule(M::KwI("keywords"), Keyword, Stay)
                .rule(M::KwI("types"), DataType, Stay)
                .rule(M::KwI("constants"), Constant, Stay)
                .rule(M::Re(r"\$[0-9A-Fa-f]+|%[01]+|&[0-7]+"), BaseN, Stay)
                .rule(M::Re(r"[0-9]+\.[0-9]+(?:[eE][+-]?[0-9]+)?"), Float, Stay)
                .rule(M::Re(r"[0-9]+"), DecVal, Stay)
                .rule(M::Ident, Normal, Stay)
                .rule(M::AnyOf("+-*/=<>:;,()[]^.@"), Operator, Stay)
        })
        .context("Directive Brace", Preprocessor, |c| {
            c.rule(M::Char('}'), Preprocessor, Pop(1))
        })
        .context("Directive Paren", Preprocessor, |c| {
            c.rule(M::Str("*)"), Preprocessor, Pop(1))
        })
        .context("Brace Comment", Comment, |c| {
            c.rule(M::Spaces, Comment, Stay)
                .rule(M::Char('}'), Comment, Pop(1))
                .include("##Comments")
        })
        .context("Paren Comment", Comment, |c| {
            c.rule(M::Spaces, Comment, Stay)
                .rule(M::Str("*)"), Comment, Pop(1))
                .include("##Comments")
        });
    let lang = common::line_comment_context(lang, "Line Comment");
    common::quoted(lang, "String", '\'', String, Some(("''", SpecialChar))).build()
}

pub(crate) fn purebasic() -> Syntax {
    let lang = Lang::new(super::PUREBASIC)
        .list("keywords", PUREBASIC_KEYWORDS)
        .list("control", PUREBASIC_CONTROL)
        .list("constants", PUREBASIC_CONSTANTS)
        .context("Normal", Normal, |c| {
            let c = common::line_comment(c, ";", "Comment");
            c.rule(M::Str("~\""), String, Push("Escaped String"))
                .rule(M::Char('"'), String, Push("String"))
                .rule(M::Re(r"'[^']+'"), Char, Stay)
                .rule(M::Re(r"#[A-Za-z_][A-Za-z0-9_]*"), Constant, Stay)
                .rule(M::KwI("control"), ControlFlow, Stay)
                .rule(M::KwI("keywords"), Keyword, Stay)
                .rule(M::KwI("constants"), Constant, Stay)
                .rule(M::Re(r"\$[0-9A-Fa-f]+|%[01]+"), BaseN, Stay)
                .rule(M::Re(r"[0-9]+\.[0-9]+(?:[eE][+-]?[0-9]+)?"), Float, Stay)
                .rule(M::Re(r"[0-9]+"), DecVal, Stay)
                .rule(M::Ident, Normal, Stay)
                .rule(M::AnyOf("+-*/=<>!&|^~?:;,.()[]@\\"), Operator, Stay)
        });
    let lang = common::line_comment_context(lang, "Comment");
    let lang = common::quoted(lang, "String", '"', String, None);
    common::quoted(
        lang,
        "Escaped String",
        '"',
        String,
        Some((r"\\.", SpecialChar)),
    )
    .build()
}

pub(crate) fn yacc() -> Syntax {
    let lang = Lang::new(super::YACC)
        .list("keywords", C_MINI_KEYWORDS)
        .list("types", C_MINI_TYPES)
        .context("Normal", Normal, |c| {
            let c = common::slash_comments(c);
            c.rule(M::Str("%{"), Preprocessor, Push("C Block"))
                .rule_with(M::Str("%%"), RegionMarker, Stay, opts().column(0))
                .rule(M::Re(r"%[a-zA-Z0-9_-]+"), Preprocessor, Stay)
                .rule(
                    M::Re(r"\$(?:<[^>]+>)?(?:\$|[0-9]+)|@(?:\$|[0-9]+)"),
                    Variable,
                    Stay,
                )
                .rule(M::Char('"'), String, Push("String"))
                .rule(M::Re(r"'(?:[^'\\]|\\.)'"), Char, Stay)
                .rule(M::Kw("keywords"), Keyword, Stay)
                .rule(M::Kw("types"), DataType, Stay)
                .rule(M::Re(r"0[xX][0-9A-Fa-f]+"), BaseN, Stay)
                .rule(M::Re(r"[0-9]+\.[0-9]+(?:[eE][+-]?[0-9]+)?"), Float, Stay)
                .rule(M::Re(r"[0-9]+"), DecVal, Stay)
                .rule(M::Ident, Normal, Stay)
                .rule(M::AnyOf("+-*/%=<>!&|^~?:;,.()[]{}"), Operator, Stay)
        })
        .context("C Block", Normal, |c| {
            c.rule(M::Str("%}"), Preprocessor, Pop(1))
                .include("Normal##C")
        });
    let lang = common::slash_comment_contexts(lang);
    common::quoted(lang, "String", '"', String, Some((r"\\.", SpecialChar))).build()
}

const ADA_KEYWORDS: &[&str] = &[
    "abs",
    "abstract",
    "accept",
    "access",
    "aliased",
    "all",
    "and",
    "array",
    "at",
    "begin",
    "body",
    "constant",
    "declare",
    "delay",
    "delta",
    "digits",
    "end",
    "entry",
    "exception",
    "function",
    "generic",
    "in",
    "interface",
    "is",
    "limited",
    "mod",
    "new",
    "not",
    "null",
    "of",
    "or",
    "others",
    "out",
    "overriding",
    "package",
    "pragma",
    "private",
    "procedure",
    "protected",
    "range",
    "record",
    "rem",
    "renames",
    "requeue",
    "reverse",
    "separate",
    "some",
    "subtype",
    "synchronized",
    "tagged",
    "task",
    "terminate",
    "type",
    "use",
    "with",
    "xor",
];

const ADA_CONTROL: &[&str] = &[
    "abort", "case", "do", "else", "elsif", "exit", "for", "goto", "if", "loop", "raise", "return",
    "select", "then", "until", "when", "while",
];

const ADA_TYPES: &[&str] = &[
    "boolean",
    "character",
    "duration",
    "float",
    "integer",
    "long_float",
    "long_integer",
    "natural",
    "positive",
    "short_integer",
    "string",
    "wide_character",
    "wide_string",
];

const EIFFEL_KEYWORDS: &[&str] = &[
    "agent",
    "alias",
    "all",
    "and",
    "as",
    "assign",
    "attached",
    "attribute",
    "check",
    "class",
    "convert",
    "create",
    "debug",
    "deferred",
    "detachable",
    "end",
    "ensure",
    "expanded",
    "export",
    "external",
    "feature",
    "frozen",
    "implies",
    "inherit",
    "invariant",
    "like",
    "local",
    "not",
    "note",
    "obsolete",
    "old",
    "once",
    "only",
    "or",
    "redefine",
    "rename",
    "require",
    "select",
    "separate",
    "some",
    "undefine",
    "variant",
    "xor",
];

const EIFFEL_CONTROL: &[&str] = &[
    "across", "do", "else", "elseif", "from", "if", "inspect", "loop", "rescue", "retry", "then",
    "until", "when",
];

const EIFFEL_TYPES: &[&str] = &[
    "ANY",
    "ARRAY",
    "BOOLEAN",
    "CHARACTER",
    "CHARACTER_32",
    "CHARACTER_8",
    "DOUBLE",
    "INTEGER",
    "INTEGER_16",
    "INTEGER_32",
    "INTEGER_64",
    "INTEGER_8",
    "NATURAL",
    "NONE",
    "POINTER",
    "REAL",
    "REAL_32",
    "REAL_64",
    "STRING",
    "STRING_32",
    "STRING_8",
    "TUPLE",
];

const EIFFEL_CONSTANTS: &[&str] = &["Current", "False", "Precursor", "Result", "True", "Void"];

const IDL_KEYWORDS: &[&str] = &[
    "ValueBase",
    "abstract",
    "any",
    "attribute",
    "bitfield",
    "bitmask",
    "bitset",
    "case",
    "component",
    "const",
    "consumes",
    "context",
    "custom",
    "default",
    "emits",
    "enum",
    "eventtype",
    "exception",
    "factory",
    "finder",
    "fixed",
    "getraises",
    "home",
    "import",
    "in",
    "inout",
    "interface",
    "local",
    "manages",
    "map",
    "mirrorport",
    "module",
    "multiple",
    "native",
    "oneway",
    "out",
    "port",
    "porttype",
    "primarykey",
    "private",
    "provides",
    "public",
    "publishes",
    "raises",
    "readonly",
    "sequence",
    "setraises",
    "struct",
    "supports",
    "switch",
    "truncatable",
    "typedef",
    "typeid",
    "typename",
    "typeprefix",
    "union",
    "unsigned",
    "uses",
    "valuetype",
    "void",
];

const IDL_TYPES: &[&str] = &[
    "Object", "boolean", "char", "double", "float", "int16", "int32", "int64", "int8", "long",
    "octet", "short", "string", "uint16", "uint32", "uint64", "uint8", "wchar", "wstring",
];

const IDL_CONSTANTS: &[&str] = &["FALSE", "TRUE"];

const C_MINI_KEYWORDS: &[&str] = &[
    "break", "case", "const", "continue", "default", "do", "else", "enum", "extern", "for", "goto",
    "if", "return", "sizeof", "static", "struct", "switch", "typedef", "union", "while",
];

const C_MINI_TYPES: &[&str] = &[
    "char", "double", "float", "int", "long", "short", "signed", "size_t", "unsigned", "void",
];

const MODULA3_KEYWORDS: &[&str] = &[
    "AND",
    "ANY",
    "ARRAY",
    "AS",
    "BEGIN",
    "BITS",
    "BRANDED",
    "BY",
    "CONST",
    "DIV",
    "END",
    "EVAL",
    "EXCEPTION",
    "EXPORTS",
    "FROM",
    "GENERIC",
    "IMPORT",
    "IN",
    "INTERFACE",
    "LOCK",
    "METHODS",
    "MOD",
    "MODULE",
    "NOT",
    "OBJECT",
    "OF",
    "OR",
    "OVERRIDES",
    "PROCEDURE",
    "RAISES",
    "READONLY",
    "RECORD",
    "REF",
    "REVEAL",
    "ROOT",
    "SET",
    "TO",
    "TYPE",
    "UNSAFE",
    "UNTRACED",
    "VALUE",
    "VAR",
    "WITH",
];

const MODULA3_CONTROL: &[&str] = &[
    "CASE", "DO", "ELSE", "ELSIF", "EXCEPT", "EXIT", "FINALLY", "FOR", "IF", "LOOP", "RAISE",
    "REPEAT", "RETURN", "THEN", "TRY", "TYPECASE", "UNTIL", "WHILE",
];

const MODULA3_TYPES: &[&str] = &[
    "ADDRESS", "BOOLEAN", "CARDINAL", "CHAR", "EXTENDED", "INTEGER", "LONGCARD", "LONGINT",
    "LONGREAL", "MUTEX", "NULL", "REAL", "REFANY", "TEXT", "WIDECHAR",
];

const MODULA3_CONSTANTS: &[&str] = &["FALSE", "NIL", "TRUE"];

const VB_KEYWORDS: &[&str] = &[
    "addressof",
    "alias",
    "and",
    "andalso",
    "as",
    "byref",
    "byval",
    "call",
    "class",
    "const",
    "declare",
    "default",
    "delegate",
    "dim",
    "end",
    "enum",
    "event",
    "explicit",
    "friend",
    "function",
    "get",
    "handles",
    "implements",
    "imports",
    "in",
    "inherits",
    "interface",
    "is",
    "isnot",
    "let",
    "lib",
    "like",
    "mod",
    "module",
    "mustinherit",
    "mustoverride",
    "namespace",
    "new",
    "not",
    "notinheritable",
    "notoverridable",
    "of",
    "operator",
    "option",
    "optional",
    "or",
    "orelse",
    "overloads",
    "overridable",
    "overrides",
    "paramarray",
    "partial",
    "private",
    "property",
    "protected",
    "public",
    "readonly",
    "redim",
    "set",
    "shadows",
    "shared",
    "static",
    "strict",
    "structure",
    "sub",
    "synclock",
    "typeof",
    "using",
    "with",
    "withevents",
    "writeonly",
    "xor",
];

const VB_CONTROL: &[&str] = &[
    "case", "catch", "continue", "do", "each", "else", "elseif", "exit", "finally", "for", "goto",
    "if", "loop", "next", "on", "resume", "return", "select", "step", "stop", "then", "throw",
    "to", "try", "until", "wend", "when", "while",
];

const VB_TYPES: &[&str] = &[
    "boolean", "byte", "char", "date", "decimal", "double", "integer", "long", "object", "sbyte",
    "short", "single", "string", "uinteger", "ulong", "ushort",
];

const VB_CONSTANTS: &[&str] = &["false", "me", "mybase", "myclass", "nothing", "true"];

const PASCAL_KEYWORDS: &[&str] = &[
    "absolute",
    "abstract",
    "and",
    "array",
    "as",
    "asm",
    "begin",
    "class",
    "const",
    "constructor",
    "destructor",
    "div",
    "end",
    "exports",
    "external",
    "file",
    "finalization",
    "forward",
    "function",
    "generic",
    "implementation",
    "in",
    "inherited",
    "initialization",
    "inline",
    "interface",
    "is",
    "label",
    "library",
    "mod",
    "not",
    "object",
    "of",
    "operator",
    "or",
    "out",
    "overload",
    "override",
    "packed",
    "private",
    "procedure",
    "program",
    "property",
    "protected",
    "public",
    "published",
    "read",
    "record",
    "reintroduce",
    "resourcestring",
    "sealed",
    "self",
    "set",
    "shl",
    "shr",
    "specialize",
    "static",
    "strict",
    "threadvar",
    "type",
    "unit",
    "uses",
    "var",
    "virtual",
    "with",
    "write",
    "xor",
];

const PASCAL_CONTROL: &[&str] = &[
    "break",
    "case",
    "continue",
    "do",
    "downto",
    "else",
    "except",
    "exit",
    "finally",
    "for",
    "goto",
    "if",
    "on",
    "otherwise",
    "raise",
    "repeat",
    "then",
    "to",
    "try",
    "until",
    "while",
];

const PASCAL_TYPES: &[&str] = &[
    "ansistring",
    "boolean",
    "byte",
    "cardinal",
    "char",
    "comp",
    "currency",
    "double",
    "extended",
    "int64",
    "integer",
    "longint",
    "longword",
    "pointer",
    "qword",
    "real",
    "shortint",
    "shortstring",
    "single",
    "smallint",
    "string",
    "unicodestring",
    "variant",
    "widechar",
    "widestring",
    "word",
];

const PASCAL_CONSTANTS: &[&str] = &["false", "nil", "true"];

const PUREBASIC_KEYWORDS: &[&str] = &[
    "and",
    "array",
    "as",
    "compilerelse",
    "compilerendif",
    "compilerif",
    "data",
    "datasection",
    "declare",
    "declaremodule",
    "define",
    "dim",
    "disableexplicit",
    "enableexplicit",
    "enddatasection",
    "endenumeration",
    "endimport",
    "endinterface",
    "endmacro",
    "endmodule",
    "endprocedure",
    "endstructure",
    "enumeration",
    "global",
    "import",
    "includefile",
    "interface",
    "list",
    "macro",
    "map",
    "module",
    "newlist",
    "newmap",
    "not",
    "or",
    "procedure",
    "procedurec",
    "proceduredll",
    "protected",
    "read",
    "redim",
    "restore",
    "shared",
    "static",
    "structure",
    "unusemodule",
    "usemodule",
    "xincludefile",
    "xor",
];

const PUREBASIC_CONTROL: &[&str] = &[
    "break",
    "case",
    "continue",
    "default",
    "else",
    "elseif",
    "endif",
    "endselect",
    "for",
    "foreach",
    "forever",
    "gosub",
    "goto",
    "if",
    "next",
    "procedurereturn",
    "repeat",
    "return",
    "select",
    "step",
    "to",
    "until",
    "wend",
    "while",
];

const PUREBASIC_CONSTANTS: &[&str] = &["false", "null", "true"];

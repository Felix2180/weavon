//! Clean-room syntax definitions for scripting, build, and graphics languages:
//! ActionScript, Boo, Crystal, GDScript, Meson, Pike, PostScript, POV-Ray.

use super::{Lang, M, Switch::*, common, opts};
use crate::syntax::Syntax;
use crate::token::TokenType::*;

pub(crate) fn actionscript() -> Syntax {
    let lang = Lang::new(super::ACTIONSCRIPT)
        .list("keywords", AS_KEYWORDS)
        .list("control", AS_CONTROL)
        .list("types", AS_TYPES)
        .list("constants", AS_CONSTANTS)
        .context("Normal", Normal, |c| {
            let c = common::slash_comments(c);
            c.rule(M::Char('"'), String, Push("Double String"))
                .rule(M::Char('\''), String, Push("Single String"))
                .rule(M::Kw("control"), ControlFlow, Stay)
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
    let lang = common::quoted(
        lang,
        "Double String",
        '"',
        String,
        Some((r"\\.", SpecialChar)),
    );
    common::quoted(
        lang,
        "Single String",
        '\'',
        String,
        Some((r"\\.", SpecialChar)),
    )
    .build()
}

pub(crate) fn boo() -> Syntax {
    let lang = Lang::new(super::BOO)
        .list("keywords", BOO_KEYWORDS)
        .list("control", BOO_CONTROL)
        .list("types", BOO_TYPES)
        .list("constants", BOO_CONSTANTS)
        .context("Normal", Normal, |c| {
            let c = common::hash_comment(c);
            let c = common::slash_comments(c);
            c.rule(M::Str("\"\"\""), String, Push("Triple String"))
                .rule(M::Char('"'), String, Push("Double String"))
                .rule(M::Char('\''), String, Push("Single String"))
                .rule(M::Kw("control"), ControlFlow, Stay)
                .rule(M::Kw("keywords"), Keyword, Stay)
                .rule(M::Kw("types"), DataType, Stay)
                .rule(M::Kw("constants"), Constant, Stay)
                .rule(M::Re(r"0[xX][0-9A-Fa-f]+"), BaseN, Stay)
                .rule(
                    M::Re(r"[0-9]+\.[0-9]+(?:[eE][+-]?[0-9]+)?[fFdD]?"),
                    Float,
                    Stay,
                )
                .rule(M::Re(r"[0-9]+[lL]?"), DecVal, Stay)
                .rule(M::Ident, Normal, Stay)
                .rule(M::AnyOf("+-*/%=<>!&|^~?:;,.()[]{}@"), Operator, Stay)
        })
        .context("Triple String", String, |c| {
            c.rule(M::Re(r"\\."), SpecialChar, Stay)
                .rule(M::Str("\"\"\""), String, Pop(1))
        });
    let lang = common::hash_comment_context(lang);
    let lang = common::slash_comment_contexts(lang);
    let lang = common::quoted(
        lang,
        "Double String",
        '"',
        String,
        Some((r"\\.", SpecialChar)),
    );
    common::quoted(
        lang,
        "Single String",
        '\'',
        String,
        Some((r"\\.", SpecialChar)),
    )
    .build()
}

pub(crate) fn crystal() -> Syntax {
    let lang = Lang::new(super::CRYSTAL)
        .weak_delims("?!")
        .list("keywords", CRYSTAL_KEYWORDS)
        .list("control", CRYSTAL_CONTROL)
        .list("types", CRYSTAL_TYPES)
        .list("constants", CRYSTAL_CONSTANTS)
        .context("Normal", Normal, |c| {
            let c = common::hash_comment(c);
            c.rule(M::Char('"'), String, Push("String"))
                .rule(M::Re(r"'(?:[^'\\]|\\.)'"), Char, Stay)
                .rule(M::Re(r":[A-Za-z_][A-Za-z0-9_]*[?!]?"), Constant, Stay)
                .rule(M::Re(r"@@?[A-Za-z_][A-Za-z0-9_]*"), Variable, Stay)
                .rule(M::Re(r"\$[A-Za-z0-9_~?!]+"), Variable, Stay)
                .rule(M::Re(r"@\[[^\]]*\]"), Attribute, Stay)
                .rule(M::Kw("control"), ControlFlow, Stay)
                .rule(M::Kw("keywords"), Keyword, Stay)
                .rule(M::Kw("types"), DataType, Stay)
                .rule(M::Kw("constants"), Constant, Stay)
                .rule(
                    M::Re(r"0[xX][0-9A-Fa-f_]+|0[bB][01_]+|0[oO][0-7_]+"),
                    BaseN,
                    Stay,
                )
                .rule(
                    M::Re(r"[0-9][0-9_]*\.[0-9][0-9_]*(?:[eE][+-]?[0-9_]+)?(?:_?f(?:32|64))?"),
                    Float,
                    Stay,
                )
                .rule(
                    M::Re(r"[0-9][0-9_]*(?:_?[iu](?:8|16|32|64|128))?"),
                    DecVal,
                    Stay,
                )
                .rule(M::Re(r"[A-Z][A-Za-z0-9_]*"), DataType, Stay)
                .rule(M::Ident, Normal, Stay)
                .rule(M::AnyOf("+-*/%=<>!&|^~?:;,.()[]{}"), Operator, Stay)
        })
        .context("String", String, |c| {
            c.rule(M::Re(r"\\."), SpecialChar, Stay)
                .rule(M::Str("#{"), SpecialChar, Push("Interpolation"))
                .rule(M::Char('"'), String, Pop(1))
        })
        .context("Interpolation", Normal, |c| {
            c.rule(M::Char('}'), SpecialChar, Pop(1)).include("Normal")
        });
    common::hash_comment_context(lang).build()
}

pub(crate) fn gdscript() -> Syntax {
    let lang = Lang::new(super::GDSCRIPT)
        .list("keywords", GDSCRIPT_KEYWORDS)
        .list("control", GDSCRIPT_CONTROL)
        .list("types", GDSCRIPT_TYPES)
        .list("constants", GDSCRIPT_CONSTANTS)
        .context("Normal", Normal, |c| {
            let c = common::hash_comment(c);
            c.rule(M::Str("\"\"\""), String, Push("Triple Double"))
                .rule(M::Str("'''"), String, Push("Triple Single"))
                .rule(M::Char('"'), String, Push("Double String"))
                .rule(M::Char('\''), String, Push("Single String"))
                .rule(M::Re(r"@[A-Za-z_][A-Za-z0-9_]*"), Attribute, Stay)
                .rule(M::Re(r"[$%][A-Za-z_][A-Za-z0-9_/]*"), Variable, Stay)
                .rule(M::Kw("control"), ControlFlow, Stay)
                .rule(M::Kw("keywords"), Keyword, Stay)
                .rule(M::Kw("types"), DataType, Stay)
                .rule(M::Kw("constants"), Constant, Stay)
                .rule(M::Re(r"0[xX][0-9A-Fa-f_]+|0[bB][01_]+"), BaseN, Stay)
                .rule(
                    M::Re(r"[0-9][0-9_]*\.[0-9][0-9_]*(?:[eE][+-]?[0-9_]+)?"),
                    Float,
                    Stay,
                )
                .rule(M::Re(r"[0-9][0-9_]*"), DecVal, Stay)
                .rule(M::Ident, Normal, Stay)
                .rule(M::AnyOf("+-*/%=<>!&|^~?:;,.()[]{}"), Operator, Stay)
        })
        .context("Triple Double", String, |c| {
            c.rule(M::Re(r"\\."), SpecialChar, Stay)
                .rule(M::Str("\"\"\""), String, Pop(1))
        })
        .context("Triple Single", String, |c| {
            c.rule(M::Re(r"\\."), SpecialChar, Stay)
                .rule(M::Str("'''"), String, Pop(1))
        });
    let lang = common::hash_comment_context(lang);
    let lang = common::quoted(
        lang,
        "Double String",
        '"',
        String,
        Some((r"\\.", SpecialChar)),
    );
    common::quoted(
        lang,
        "Single String",
        '\'',
        String,
        Some((r"\\.", SpecialChar)),
    )
    .build()
}

pub(crate) fn meson() -> Syntax {
    let lang = Lang::new(super::MESON)
        .list("keywords", MESON_KEYWORDS)
        .list("control", MESON_CONTROL)
        .list("builtins", MESON_BUILTINS)
        .list("constants", MESON_CONSTANTS)
        .context("Normal", Normal, |c| {
            let c = common::hash_comment(c);
            c.rule(M::Str("'''"), String, Push("Triple String"))
                .rule(M::Char('\''), String, Push("String"))
                .rule(M::Kw("control"), ControlFlow, Stay)
                .rule(M::Kw("keywords"), Keyword, Stay)
                .rule(M::Kw("builtins"), BuiltIn, Stay)
                .rule(M::Kw("constants"), Constant, Stay)
                .rule(
                    M::Re(r"0[xX][0-9A-Fa-f]+|0[bB][01]+|0[oO][0-7]+"),
                    BaseN,
                    Stay,
                )
                .rule(M::Re(r"[0-9]+"), DecVal, Stay)
                .rule(M::Ident, Normal, Stay)
                .rule(M::AnyOf("+-*/%=<>!?:.,()[]{}"), Operator, Stay)
        })
        .context("Triple String", String, |c| {
            c.rule(M::Re(r"\\."), SpecialChar, Stay)
                .rule(M::Str("'''"), String, Pop(1))
        });
    let lang = common::hash_comment_context(lang);
    common::quoted(lang, "String", '\'', String, Some((r"\\.", SpecialChar))).build()
}

pub(crate) fn pike() -> Syntax {
    let lang = Lang::new(super::PIKE)
        .list("keywords", PIKE_KEYWORDS)
        .list("control", PIKE_CONTROL)
        .list("types", PIKE_TYPES)
        .context("Normal", Normal, |c| {
            let c = common::slash_comments(c);
            c.rule_with(
                M::Re(r"#[ \t]*[a-z]+"),
                Preprocessor,
                Stay,
                opts().first_non_space(),
            )
            .rule(M::Str("#\""), String, Push("Multi String"))
            .rule(M::Char('"'), String, Push("String"))
            .rule(M::Re(r"'(?:[^'\\]|\\.)'"), Char, Stay)
            .rule(M::Kw("control"), ControlFlow, Stay)
            .rule(M::Kw("keywords"), Keyword, Stay)
            .rule(M::Kw("types"), DataType, Stay)
            .rule(M::Re(r"0[xX][0-9A-Fa-f]+|0[bB][01]+"), BaseN, Stay)
            .rule(M::Re(r"[0-9]+\.[0-9]+(?:[eE][+-]?[0-9]+)?"), Float, Stay)
            .rule(M::Re(r"[0-9]+"), DecVal, Stay)
            .rule(M::Ident, Normal, Stay)
            .rule(M::AnyOf("+-*/%=<>!&|^~?:;,.()[]{}"), Operator, Stay)
        });
    let lang = common::slash_comment_contexts(lang);
    let lang = common::quoted(lang, "String", '"', String, Some((r"\\.", SpecialChar)));
    common::quoted_multiline(
        lang,
        "Multi String",
        '"',
        String,
        Some((r"\\.", SpecialChar)),
    )
    .build()
}

pub(crate) fn postscript() -> Syntax {
    let lang = Lang::new(super::POSTSCRIPT)
        .list("keywords", PS_KEYWORDS)
        .list("constants", PS_CONSTANTS)
        .context("Normal", Normal, |c| {
            c.rule_with(
                M::Str("%%"),
                Preprocessor,
                Push("DSC Comment"),
                opts().column(0),
            )
            .rule(M::Char('%'), Comment, Push("Comment"))
            .rule(M::Char('('), String, Push("String"))
            .rule(M::Str("<~"), VerbatimString, Push("Ascii85"))
            .rule(M::Char('<'), BaseN, Push("Hex String"))
            .rule(M::Re(r"//?[A-Za-z_][A-Za-z0-9_.+-]*"), Variable, Stay)
            .rule(M::Kw("keywords"), Keyword, Stay)
            .rule(M::Kw("constants"), Constant, Stay)
            .rule(M::Re(r"[0-9]+#[0-9A-Za-z]+"), BaseN, Stay)
            .rule(
                M::Re(r"[+-]?[0-9]+\.[0-9]*(?:[eE][+-]?[0-9]+)?"),
                Float,
                Stay,
            )
            .rule(M::Re(r"[+-]?[0-9]+"), DecVal, Stay)
            .rule(M::Ident, Normal, Stay)
            .rule(M::AnyOf("{}[]"), Operator, Stay)
        })
        .context("DSC Comment", Preprocessor, |c| {
            c.rule(M::Spaces, Preprocessor, Stay).line_end(Pop(1))
        })
        .context("String", String, |c| {
            c.rule(M::Re(r"\\."), SpecialChar, Stay)
                .rule(M::Char('('), String, Push("String"))
                .rule(M::Char(')'), String, Pop(1))
        })
        .context("Ascii85", VerbatimString, |c| {
            c.rule(M::Str("~>"), VerbatimString, Pop(1))
        })
        .context("Hex String", BaseN, |c| c.rule(M::Char('>'), BaseN, Pop(1)));
    common::line_comment_context(lang, "Comment").build()
}

pub(crate) fn povray() -> Syntax {
    let lang = Lang::new(super::POVRAY)
        .list("keywords", POVRAY_KEYWORDS)
        .list("constants", POVRAY_CONSTANTS)
        .context("Normal", Normal, |c| {
            let c = common::slash_comments(c);
            c.rule(M::Re(r"#[a-z_]+"), Preprocessor, Stay)
                .rule(M::Char('"'), String, Push("String"))
                .rule(M::Kw("keywords"), Keyword, Stay)
                .rule(M::Kw("constants"), Constant, Stay)
                .rule(M::Re(r"[0-9]+\.[0-9]+(?:[eE][+-]?[0-9]+)?"), Float, Stay)
                .rule(M::Re(r"[0-9]+"), DecVal, Stay)
                .rule(M::Ident, Normal, Stay)
                .rule(M::AnyOf("+-*/%=<>!&|?:;,.()[]{}"), Operator, Stay)
        });
    let lang = common::slash_comment_contexts(lang);
    common::quoted(lang, "String", '"', String, Some((r"\\.", SpecialChar))).build()
}

const AS_KEYWORDS: &[&str] = &[
    "as",
    "class",
    "const",
    "delete",
    "dynamic",
    "extends",
    "final",
    "function",
    "get",
    "implements",
    "import",
    "in",
    "include",
    "instanceof",
    "interface",
    "internal",
    "is",
    "namespace",
    "native",
    "new",
    "override",
    "package",
    "private",
    "protected",
    "public",
    "set",
    "static",
    "super",
    "this",
    "typeof",
    "use",
    "var",
    "void",
    "with",
];

const AS_CONTROL: &[&str] = &[
    "break", "case", "catch", "continue", "default", "do", "else", "finally", "for", "if",
    "return", "switch", "throw", "try", "while",
];

const AS_TYPES: &[&str] = &[
    "Array", "Boolean", "Date", "Error", "Function", "Number", "Object", "RegExp", "String",
    "Vector", "XML", "XMLList", "int", "uint",
];

const AS_CONSTANTS: &[&str] = &["Infinity", "NaN", "false", "null", "true", "undefined"];

const BOO_KEYWORDS: &[&str] = &[
    "abstract",
    "and",
    "as",
    "callable",
    "cast",
    "class",
    "constructor",
    "def",
    "destructor",
    "enum",
    "event",
    "final",
    "from",
    "get",
    "import",
    "in",
    "interface",
    "internal",
    "is",
    "isa",
    "macro",
    "namespace",
    "not",
    "of",
    "or",
    "override",
    "partial",
    "private",
    "protected",
    "public",
    "ref",
    "set",
    "static",
    "struct",
    "transient",
    "virtual",
];

const BOO_CONTROL: &[&str] = &[
    "break",
    "continue",
    "elif",
    "else",
    "ensure",
    "except",
    "for",
    "given",
    "goto",
    "if",
    "otherwise",
    "pass",
    "raise",
    "return",
    "try",
    "unless",
    "when",
    "while",
    "yield",
];

const BOO_TYPES: &[&str] = &[
    "bool", "byte", "char", "date", "decimal", "double", "duck", "int", "long", "object", "sbyte",
    "short", "single", "string", "timespan", "uint", "ulong", "ushort", "void",
];

const BOO_CONSTANTS: &[&str] = &["false", "null", "self", "super", "true"];

const CRYSTAL_KEYWORDS: &[&str] = &[
    "abstract",
    "alias",
    "annotation",
    "as",
    "as?",
    "asm",
    "begin",
    "class",
    "def",
    "end",
    "enum",
    "extend",
    "fun",
    "in",
    "include",
    "instance_sizeof",
    "is_a?",
    "lib",
    "macro",
    "module",
    "nil?",
    "of",
    "offsetof",
    "out",
    "pointerof",
    "private",
    "protected",
    "require",
    "responds_to?",
    "select",
    "sizeof",
    "struct",
    "type",
    "typeof",
    "uninitialized",
    "union",
    "verbatim",
    "with",
];

const CRYSTAL_CONTROL: &[&str] = &[
    "break", "case", "do", "else", "elsif", "ensure", "for", "if", "next", "rescue", "return",
    "then", "unless", "until", "when", "while", "yield",
];

const CRYSTAL_TYPES: &[&str] = &[
    "Array", "Bool", "Char", "Float32", "Float64", "Hash", "Int128", "Int16", "Int32", "Int64",
    "Int8", "Nil", "Number", "Object", "Proc", "Range", "Regex", "Set", "Slice", "String",
    "Struct", "Symbol", "Tuple", "UInt128", "UInt16", "UInt32", "UInt64", "UInt8", "Value", "Void",
];

const CRYSTAL_CONSTANTS: &[&str] = &["false", "nil", "self", "super", "true"];

const GDSCRIPT_KEYWORDS: &[&str] = &[
    "and",
    "as",
    "assert",
    "await",
    "class",
    "class_name",
    "const",
    "enum",
    "extends",
    "func",
    "in",
    "is",
    "not",
    "or",
    "preload",
    "signal",
    "static",
    "super",
    "trait",
    "var",
    "void",
];

const GDSCRIPT_CONTROL: &[&str] = &[
    "break",
    "breakpoint",
    "continue",
    "elif",
    "else",
    "for",
    "if",
    "match",
    "pass",
    "return",
    "when",
    "while",
    "yield",
];

const GDSCRIPT_TYPES: &[&str] = &[
    "Array",
    "Basis",
    "Callable",
    "Color",
    "Dictionary",
    "Node",
    "NodePath",
    "Object",
    "Plane",
    "Quaternion",
    "RID",
    "Rect2",
    "Signal",
    "String",
    "StringName",
    "Transform2D",
    "Transform3D",
    "Variant",
    "Vector2",
    "Vector2i",
    "Vector3",
    "Vector3i",
    "Vector4",
    "Vector4i",
    "bool",
    "float",
    "int",
];

const GDSCRIPT_CONSTANTS: &[&str] = &["INF", "NAN", "PI", "TAU", "false", "null", "self", "true"];

const MESON_KEYWORDS: &[&str] = &["and", "in", "not", "or"];

const MESON_CONTROL: &[&str] = &[
    "break",
    "continue",
    "elif",
    "else",
    "endforeach",
    "endif",
    "foreach",
    "if",
];

const MESON_BUILTINS: &[&str] = &[
    "add_global_arguments",
    "add_project_arguments",
    "add_project_link_arguments",
    "assert",
    "benchmark",
    "both_libraries",
    "build_machine",
    "configure_file",
    "custom_target",
    "declare_dependency",
    "dependency",
    "error",
    "executable",
    "files",
    "find_program",
    "get_option",
    "host_machine",
    "import",
    "include_directories",
    "install_data",
    "install_headers",
    "install_man",
    "join_paths",
    "library",
    "meson",
    "message",
    "option",
    "project",
    "run_command",
    "shared_library",
    "static_library",
    "subdir",
    "summary",
    "target_machine",
    "test",
    "warning",
];

const MESON_CONSTANTS: &[&str] = &["false", "true"];

const PIKE_KEYWORDS: &[&str] = &[
    "class",
    "constant",
    "enum",
    "extern",
    "final",
    "import",
    "inherit",
    "inline",
    "lambda",
    "local",
    "nomask",
    "optional",
    "predef",
    "private",
    "protected",
    "public",
    "sscanf",
    "static",
    "this",
    "this_program",
    "typedef",
    "variant",
];

const PIKE_CONTROL: &[&str] = &[
    "break", "case", "catch", "continue", "default", "do", "else", "for", "foreach", "gauge", "if",
    "return", "switch", "throw", "while",
];

const PIKE_TYPES: &[&str] = &[
    "array", "float", "function", "int", "mapping", "mixed", "multiset", "object", "program",
    "string", "void",
];

const PS_KEYWORDS: &[&str] = &[
    "abs",
    "add",
    "arc",
    "arcn",
    "begin",
    "clear",
    "cleartomark",
    "clip",
    "closepath",
    "concat",
    "copy",
    "cos",
    "count",
    "curveto",
    "def",
    "dict",
    "div",
    "dup",
    "end",
    "eofill",
    "exch",
    "exit",
    "fill",
    "findfont",
    "for",
    "forall",
    "grestore",
    "gsave",
    "idiv",
    "if",
    "ifelse",
    "index",
    "lineto",
    "loop",
    "mark",
    "mod",
    "moveto",
    "mul",
    "neg",
    "newpath",
    "pop",
    "repeat",
    "rlineto",
    "rmoveto",
    "roll",
    "rotate",
    "scale",
    "scalefont",
    "setcmykcolor",
    "setfont",
    "setgray",
    "setlinewidth",
    "setrgbcolor",
    "show",
    "showpage",
    "sin",
    "sqrt",
    "stop",
    "stopped",
    "stroke",
    "sub",
    "translate",
];

const PS_CONSTANTS: &[&str] = &["false", "null", "true"];

const POVRAY_KEYWORDS: &[&str] = &[
    "angle",
    "background",
    "blob",
    "box",
    "camera",
    "clock",
    "color",
    "colour",
    "cone",
    "cylinder",
    "difference",
    "direction",
    "finish",
    "fog",
    "global_settings",
    "height_field",
    "interior",
    "intersection",
    "isosurface",
    "lathe",
    "light_source",
    "location",
    "look_at",
    "material",
    "matrix",
    "media",
    "merge",
    "mesh",
    "mesh2",
    "normal",
    "object",
    "pigment",
    "plane",
    "polygon",
    "prism",
    "rgb",
    "rgbf",
    "rgbft",
    "rgbt",
    "right",
    "rotate",
    "scale",
    "sky_sphere",
    "sor",
    "sphere",
    "srgb",
    "superellipsoid",
    "text",
    "texture",
    "torus",
    "transform",
    "translate",
    "union",
    "up",
];

const POVRAY_CONSTANTS: &[&str] = &["false", "no", "off", "on", "true", "yes"];

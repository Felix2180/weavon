//! Clean-room SCSS syntax. SASS includes its keyword lists.

mod lists;

use super::{Lang, M, Switch::*, common, opts};
use crate::syntax::Syntax;
use crate::token::TokenType::*;
use lists::{ANNOTATIONS, AT_RULES, MEDIA_FEATURES, MEDIA_OPERATORS, OPERATORS, VALUE_KEYWORDS};
pub(super) use lists::{COLORS, COMMON_PROPERTIES, PROPERTIES, VALUES, merge_words};

const FUNCTIONS: &[&str] = &[
    "abs",
    "acos",
    "adjust-color",
    "alpha",
    "asin",
    "atan",
    "atan2",
    "attr",
    "blue",
    "blur",
    "brightness",
    "calc",
    "circle",
    "clamp",
    "color",
    "color-mix",
    "conic-gradient",
    "contrast",
    "counter",
    "counters",
    "darken",
    "drop-shadow",
    "env",
    "fit-content",
    "grayscale",
    "green",
    "hsl",
    "hue",
    "hue-rotate",
    "image",
    "image-set",
    "index",
    "inset",
    "invert",
    "lighten",
    "linear-gradient",
    "local",
    "map-get",
    "matrix",
    "max",
    "min",
    "mix",
    "nth",
    "opacity",
    "paint",
    "path",
    "perspective",
    "polygon",
    "radial-gradient",
    "red",
    "repeat",
    "repeating-linear-gradient",
    "rgb",
    "rgba",
    "rotate",
    "round",
    "saturate",
    "saturation",
    "scale",
    "selector-nest",
    "sepia",
    "skew",
    "symbols",
    "tan",
    "translate",
    "unit",
    "url",
    "var",
];
const PAGE_PSEUDO_CLASSES: &[&str] = &["blank", "first", "left", "recto", "right", "verso"];
const MEDIA_TYPES: &[&str] = &["all", "print", "screen", "speech"];
const PSEUDO_CLASSES: &[&str] = &[
    "active",
    "any-link",
    "autofill",
    "checked",
    "current",
    "default",
    "defined",
    "dir",
    "disabled",
    "empty",
    "enabled",
    "first",
    "first-child",
    "first-of-type",
    "focus",
    "focus-visible",
    "focus-within",
    "fullscreen",
    "has",
    "host",
    "host-context",
    "hover",
    "in-range",
    "indeterminate",
    "invalid",
    "is",
    "lang",
    "last-child",
    "last-of-type",
    "left",
    "link",
    "local-link",
    "modal",
    "not",
    "nth-child",
    "nth-last-child",
    "nth-last-of-type",
    "nth-of-type",
    "only-child",
    "only-of-type",
    "optional",
    "out-of-range",
    "paused",
    "placeholder-shown",
    "playing",
    "read-only",
    "read-write",
    "required",
    "right",
    "root",
    "scope",
    "target",
    "user-invalid",
    "user-valid",
    "valid",
    "visited",
    "where",
];
const SPECIAL_VALUES: &[&str] = &["false", "null", "true"];
const SUB_PROPERTIES: &[&str] = &[
    "accent",
    "action",
    "additive",
    "adjust",
    "after",
    "align",
    "alternates",
    "anchor",
    "area",
    "areas",
    "as",
    "ascent",
    "asian",
    "aspect",
    "attachment",
    "auto",
    "backdrop",
    "backface",
    "base",
    "basis",
    "before",
    "behavior",
    "bidi",
    "blend",
    "block",
    "block-start",
    "bottom-left",
    "bottom-right",
    "box",
    "box-decoration",
    "break",
    "caps",
    "caption",
    "caret",
    "cells",
    "change",
    "character",
    "chars",
    "clamp",
    "clip",
    "collapse",
    "color-adjust",
    "colors",
    "column",
    "combine",
    "composite",
    "composition",
    "count",
    "counter",
    "decoration",
    "delay",
    "depth",
    "descent",
    "distance",
    "duration",
    "east",
    "emoji",
    "emphasis",
    "empty",
    "end",
    "end-start",
    "events",
    "family",
    "feature",
    "feature-settings",
    "fill",
    "fill-color",
    "fill-mode",
    "fit",
    "flow",
    "forced",
    "function",
    "grow",
    "gutter",
    "hanging",
    "hyphenate",
    "image",
    "image-width",
    "increment",
    "indent",
    "index",
    "initial",
    "ink",
    "inline",
    "inline-style",
    "inside",
    "intrinsic",
    "items",
    "iteration",
    "justify",
    "kerning",
    "language",
    "last",
    "layout",
    "letter",
    "ligatures",
    "limit",
    "line",
    "line-clamp",
    "list",
    "math",
    "max",
    "min",
    "mix",
    "mode",
    "name",
    "numeric",
    "object",
    "optical",
    "orientation",
    "origin",
    "outset",
    "outside",
    "override",
    "overscroll",
    "paint",
    "palette",
    "path",
    "place",
    "play",
    "play-state",
    "pointer",
    "position-x",
    "position-y",
    "print",
    "property",
    "punctuation",
    "radius",
    "ratio",
    "rendering",
    "repeat",
    "reset",
    "row",
    "rows",
    "ruby",
    "rule",
    "scheme",
    "scroll",
    "scrollbar",
    "select",
    "self",
    "set",
    "settings",
    "shadow",
    "shape",
    "shrink",
    "side",
    "sizing",
    "skip",
    "slice",
    "small",
    "small-caps",
    "snap",
    "source",
    "space",
    "spacing",
    "span",
    "speak",
    "start",
    "state",
    "stop",
    "stretch",
    "stroke",
    "stroke-color",
    "stroke-width",
    "style",
    "synthesis",
    "tab",
    "table",
    "template",
    "text",
    "text-decoration-skip",
    "thickness",
    "threshold",
    "timing",
    "top-left",
    "top-right",
    "touch",
    "type",
    "underline",
    "unicode",
    "upright",
    "user",
    "value",
    "variant",
    "variation",
    "vertical",
    "weight",
    "white",
    "will",
    "word",
    "wrap",
    "writing",
];
const VENDOR_PROPERTIES: &[&str] = &[
    "-moz-box",
    "-ms-filter",
    "-ms-flex",
    "-ms-linear-gradient",
    "-ms-text-size-adjust",
    "-o-linear-gradient",
    "-webkit-box-reflect",
    "-webkit-linear-gradient",
    "-webkit-text-decoration-skip",
    "-webkit-text-size-adjust",
];
const PSEUDO_ELEMENTS: &[&str] = &[
    "after",
    "backdrop",
    "before",
    "cue",
    "cue-region",
    "first-letter",
    "first-line",
    "marker",
    "part",
    "placeholder",
    "selection",
    "slotted",
];

const IDENT: M = M::Re(r"-?[\w-]+");
const VARIABLE: M = M::Re(r"\$[\w-]+");
const INTERPOLATION: M = M::Str("#{");
const ESCAPE: M = M::Re(r"\\(?:[0-9a-fA-F]{1,6}[ \t]?|.)");
const NUMBER: M = M::Re(r"(?:[0-9]*\.[0-9]+|[0-9]+)(?:[eE][+-]?[0-9]+)?");
const PSEUDO: M = M::Re(r"::?[\w-]+");
const PSEUDO_FUNCTION: M = M::Re(r"::?[\w-]+\(");

#[cold]
pub(crate) fn syntax() -> Syntax {
    let lang = Lang::new(super::SCSS)
        .weak_delims("-")
        .additional_delims("@#$\"'")
        .list("annotations", ANNOTATIONS)
        .list("at-rules", AT_RULES)
        .list("colors", COLORS)
        .list("media features", MEDIA_FEATURES)
        .list("media operators", MEDIA_OPERATORS)
        .list("operators", OPERATORS)
        .list("properties", PROPERTIES)
        .list("value keywords", VALUE_KEYWORDS)
        .list("values", VALUES)
        .list("@page pseudo-classes", PAGE_PSEUDO_CLASSES)
        .list("functions", FUNCTIONS)
        .list("loops", &["from", "in", "through", "to"])
        .list("media types", MEDIA_TYPES)
        .list("pseudo-classes", PSEUDO_CLASSES)
        .list("pseudo-elements", PSEUDO_ELEMENTS)
        .list("special values", SPECIAL_VALUES)
        .list("sub-properties", SUB_PROPERTIES)
        .list("vendor properties", VENDOR_PROPERTIES)
        .context("Normal", Normal, |c| {
            c.include("Common")
                .rule(M::Word("@media"), Import, Push("Media"))
                .rule(M::Word("@import"), Import, Push("Media"))
                .rule(M::Word("@page"), Import, Push("Page"))
                .rule(M::Word("@supports"), Import, Push("Supports"))
                .rule(M::Word("@keyframes"), Import, Push("Keyframes"))
                .rule(M::Re(r"@(?:if|else|while)\b"), Import, Push("Condition"))
                .rule(M::Re(r"@(?:each|for)\b"), Import, Push("Loop"))
                .rule(
                    M::Re(r"@(?:function|include|mixin|return|use|forward)\b"),
                    Import,
                    Push("Expression"),
                )
                .rule(M::Char('@'), Import, Push("At Rule"))
                .rule_with(
                    M::Re(r"(?<![\w-])--[\w-]+(?=[ \t]*:)"),
                    Variable,
                    Push("Declaration"),
                    opts().lookahead(),
                )
                .rule_with(
                    M::Re(r"\$[\w-]+(?=[ \t]*:)"),
                    Variable,
                    Push("Declaration"),
                    opts().lookahead(),
                )
                .rule_with(
                    M::Re(r"(?<![\w-])[\w-]+(?=[ \t]*:)"),
                    Normal,
                    Push("Property"),
                    opts().lookahead(),
                )
                .include("Selectors")
                .rule(M::Char(':'), Char, Push("Value"))
                .rule(IDENT, Normal, Stay)
        })
        .context("Property", Normal, |c| {
            c.rule(M::KwI("properties"), Keyword, PopPush(1, "Declaration"))
                .rule(
                    M::KwI("vendor properties"),
                    Keyword,
                    PopPush(1, "Declaration"),
                )
                .rule(M::KwI("sub-properties"), Keyword, PopPush(1, "Declaration"))
                .rule(IDENT, Normal, PopPush(1, "After Selector Word"))
        })
        .context("After Selector Word", Normal, |c| {
            c.rule_with(
                M::Re(r"::?[\w-]+(?=\(|[ \t]*[,{])"),
                Normal,
                Pop(1),
                opts().lookahead(),
            )
            .rule(M::Str("::"), Information, PopPush(1, "Pseudo Name"))
            .rule(M::Char(':'), Char, PopPush(1, "Value"))
            .rule(M::Spaces, Normal, Stay)
            .fallthrough(Pop(1))
            .line_end(Pop(1))
        })
        .context("Pseudo Name", Information, |c| {
            c.rule(M::Re(r"[\w-]+"), Information, Pop(1))
                .fallthrough(Pop(1))
                .line_end(Pop(1))
        })
        .context("Declaration", Normal, |c| {
            c.rule(VARIABLE, Variable, Stay)
                .rule(M::Re(r"--[\w-]+"), Variable, Stay)
                .rule(M::Char(':'), Char, PopPush(1, "Value"))
                .rule(M::Spaces, Normal, Stay)
                .fallthrough(Pop(1))
                .line_end(Pop(1))
        })
        .context("Value", Normal, |c| {
            c.include("End Statement")
                .rule(M::Char('('), Normal, Push("Map"))
                .include("Values")
        })
        .context("Map", Normal, |c| {
            c.rule(M::Char(')'), Normal, Pop(1))
                .rule(M::Char('('), Normal, Push("Map"))
                .include("Values")
        })
        .context("Expression", Normal, |c| {
            c.include("End Statement")
                .rule(M::Word("as"), Keyword, Stay)
                .include("Values")
        })
        .context("Condition", Normal, |c| {
            c.include("End Statement")
                .rule(VARIABLE, Variable, Stay)
                .rule(M::Kw("operators"), Operator, Stay)
                .rule(NUMBER, DecVal, Push("Unit"))
                .include("Operators")
                .include("Common")
                .rule(IDENT, Normal, Stay)
        })
        .context("Loop", Normal, |c| {
            c.include("End Statement")
                .rule(VARIABLE, Variable, Stay)
                .rule(M::Kw("loops"), Keyword, Stay)
                .rule(NUMBER, DecVal, Push("Unit"))
                .include("Common")
                .include("Operators")
                .rule(IDENT, Normal, Stay)
        })
        .context("At Rule", Import, |c| {
            c.rule(M::Re(r"[\w-]+"), Import, Pop(1))
                .fallthrough(Pop(1))
                .line_end(Pop(1))
        })
        .context("Media", Normal, |c| {
            c.include("End Statement")
                .include("Common")
                .rule(M::KwI("media types"), Annotation, Stay)
                .rule(M::KwI("media operators"), Keyword, Stay)
                .rule(M::Char('('), Function, Push("Media Feature"))
                .rule(M::Str("url("), Function, Push("Url"))
                .rule(IDENT, Normal, Stay)
        })
        .context("Media Feature", Normal, |c| {
            c.rule(M::Char(')'), Function, Pop(1))
                .rule(M::KwI("media features"), Keyword, Stay)
                .rule(M::Char(':'), Char, Stay)
                .include("Values")
        })
        .context("Supports", Normal, |c| {
            c.include("End Statement")
                .rule(M::KwI("media operators"), Keyword, Stay)
                .rule(M::Char('('), Function, Push("Supports Feature"))
                .include("Common")
        })
        .context("Supports Feature", Normal, |c| {
            c.rule(M::Char(')'), Function, Pop(1))
                .rule(M::KwI("properties"), Keyword, Push("Parameter Value"))
                .include("Values")
        })
        .context("Page", Normal, |c| {
            c.include("End Statement")
                .rule(M::Re(r":[\w-]+"), Information, Stay)
                .include("Selectors")
        })
        .context("Keyframes", Normal, |c| {
            c.rule(M::Char('{'), Normal, PopPush(1, "Keyframe Selectors"))
                .rule(M::Char(';'), Operator, Pop(1))
                .include("Common")
        })
        .context("Keyframe Selectors", Normal, |c| {
            c.rule(M::Char('}'), Normal, Pop(1))
                .rule(M::Char('{'), Normal, Push("Keyframe Block"))
                .rule(M::Re(r"(?<![\d.])(?:[0-9]*\.[0-9]+|[0-9]+)%"), DecVal, Stay)
                .rule(M::Word("from"), DecVal, Stay)
                .rule(M::Word("to"), DecVal, Stay)
                .rule(M::Char(','), Operator, Stay)
                .include("Common")
        })
        .context("Keyframe Block", Normal, |c| {
            c.rule(M::Char('}'), Normal, Pop(1)).include("Normal")
        })
        .context("Selectors", Normal, |c| {
            c.rule(PSEUDO_FUNCTION, Information, Push("Pseudo Arguments"))
                .rule(PSEUDO, Information, Stay)
                .rule(M::Char('('), Information, Push("Pseudo Arguments"))
                .rule(M::Re(r"\.(?:[\w-]+|(?=#\{))"), Function, Stay)
                .rule(M::Re(r"#[-\w]+"), Preprocessor, Stay)
                .rule(M::Re(r"%[\w-]+"), BuiltIn, Stay)
                .rule(M::Char('['), Extension, Push("Selector Attribute"))
                .rule(M::AnyOf(",;"), Operator, Stay)
                .include("Operators")
        })
        .context("Pseudo Arguments", Normal, |c| {
            c.rule(M::Char(')'), Information, Pop(1))
                .include("Common")
                .include("Selectors")
        })
        .context("Selector Attribute", Normal, |c| {
            c.rule(M::Char(']'), Extension, Pop(1))
                .rule(M::Re(r"[~|^$*]?="), Operator, Stay)
                .include("Common")
                .rule(IDENT, SpecialString, Stay)
        })
        .context("End Statement", Normal, |c| {
            c.rule(M::Char(';'), Operator, Pop(1))
                .rule(M::Char('{'), Normal, Pop(1))
                .rule_with(M::Char('}'), Normal, Pop(1), opts().lookahead())
        })
        .context("Values", Normal, |c| {
            c.include("Common")
                .rule(M::Str("url("), Function, Push("Url"))
                .rule(
                    M::Re(r"(?<![\w-])[A-Za-z_-][\w-]*\.(?=[A-Za-z_])"),
                    Normal,
                    Stay,
                )
                .rule(
                    M::Re(r"(?<![\w-])[A-Za-z_-][\w-]*\("),
                    Function,
                    Push("Function"),
                )
                .rule(
                    M::Re(concat!(
                        r"#[0-9a-fA-F]{8}\b|#[0-9a-fA-F]{6}\b",
                        r"|#[0-9a-fA-F]{4}\b|#[0-9a-fA-F]{3}\b",
                    )),
                    Constant,
                    Stay,
                )
                .rule(NUMBER, DecVal, Push("Unit"))
                .rule(VARIABLE, Variable, Stay)
                .rule(M::Word("revert-layer"), BuiltIn, Stay)
                .rule(M::Kw("value keywords"), BuiltIn, Stay)
                .rule(M::KwI("values"), DecVal, Stay)
                .rule(M::KwI("colors"), Constant, Stay)
                .rule(M::Char(','), Operator, Stay)
                .include("Operators")
                .rule(IDENT, Normal, Stay)
        })
        .context("Function", Normal, |c| {
            c.rule(M::Char(')'), Function, Pop(1))
                .rule(VARIABLE, Variable, Push("Parameter Value"))
                .rule(M::Char('('), Normal, Push("Map"))
                .include("Values")
        })
        .context("Parameter Value", Normal, |c| {
            c.rule(M::Char(':'), Char, Pop(1))
                .rule(M::Spaces, Normal, Stay)
                .fallthrough(Pop(1))
                .line_end(Pop(1))
        })
        .context("Unit", Normal, |c| {
            c.rule(
                M::Re(concat!(
                    r"%(?![\d.])|(?:ch|cm|deg|dpi|dpcm|dppx|em|ex|fr|grad|Hz|in|kHz|mm",
                    r"|ms|pc|pt|px|rad|rem|s|turn|vh|vmax|vmin|vw)\b",
                )),
                DataType,
                Pop(1),
            )
            .fallthrough(Pop(1))
            .line_end(Pop(1))
        })
        .context("Url", Normal, |c| {
            c.rule(M::Char(')'), Function, Pop(1))
                .rule(M::Spaces, Normal, Stay)
                .include("Common")
                .rule(M::Re(r#"[^\s'")#][^)"'#]*"#), String, Stay)
        })
        .context("Operators", Normal, |c| {
            c.rule(M::Re(r"==|!=|<=|>=|&&|\|\||[!+*/%<>=~&-]"), Operator, Stay)
        })
        .context("Common", Normal, |c| {
            common::slash_comments(c)
                .rule(INTERPOLATION, Operator, Push("Interpolation"))
                .rule(M::Char('"'), String, Push("Double Quote"))
                .rule(M::Char('\''), String, Push("Single Quote"))
                .rule(
                    M::Re(r"!(?:default|global|important|optional)\b"),
                    Attribute,
                    Stay,
                )
        })
        .context("Interpolation", Normal, |c| {
            c.rule(M::Char('}'), Operator, Pop(1))
                .include("Values")
                .rule(M::Char(':'), Char, Stay)
        })
        .context("Double Quote", String, |c| {
            c.rule(M::Char('"'), String, Pop(1))
                .rule(ESCAPE, SpecialChar, Stay)
                .rule(INTERPOLATION, Operator, Push("Interpolation"))
                .line_end(Pop(1))
        })
        .context("Single Quote", String, |c| {
            c.rule(M::Char('\''), String, Pop(1))
                .rule(ESCAPE, SpecialChar, Stay)
                .rule(INTERPOLATION, Operator, Push("Interpolation"))
                .line_end(Pop(1))
        });
    common::slash_comment_contexts(lang).build()
}

//! Clean-room syntax definitions for document, music, typesetting, and wiki markup languages:
//! ABC, ConTeXt, Jira, LilyPond, MediaWiki, Metafont, noweb, Texinfo, Textile.

use super::{Lang, M, Switch::*, common, opts};
use crate::syntax::Syntax;
use crate::token::TokenType::*;

pub(crate) fn abc() -> Syntax {
    let lang = Lang::new(super::ABC).context("Normal", Normal, |c| {
        c.rule_with(
            M::Re(r"%%[A-Za-z0-9_-]+"),
            Preprocessor,
            Stay,
            opts().column(0),
        )
        .rule(M::Char('%'), Comment, Push("Comment"))
        .rule_with(M::Re(r"[A-Za-z]:"), Keyword, Stay, opts().column(0))
        .rule(M::Char('"'), String, Push("String"))
        .rule(M::Re(r"\|:|:\||::|\|\||\|\]|\[\||\|"), Operator, Stay)
        .rule(M::Re(r"[0-9]+(?:/[0-9]*)?|/[0-9]*"), DecVal, Stay)
        .rule(M::Re(r"[_^=]?[A-Ga-gzZxX][,']*"), Variable, Stay)
        .rule(M::AnyOf("()[]{}-<>~.!+"), Operator, Stay)
    });
    let lang = common::line_comment_context(lang, "Comment");
    common::quoted(lang, "String", '"', String, Some((r"\\.", SpecialChar))).build()
}

pub(crate) fn context_tex() -> Syntax {
    let lang = Lang::new(super::CONTEXT)
        .context("Normal", Normal, |c| {
            let c = common::line_comment(c, "%", "Comment");
            c.rule(M::Str("$$"), SpecialString, Push("Display Math"))
                .rule(M::Char('$'), SpecialString, Push("Inline Math"))
                .rule(M::Re(r"\\(?:start|stop)[A-Za-z]+"), ControlFlow, Stay)
                .rule(
                    M::Re(r"\\(?:setup|define|use|enable|disable)[A-Za-z]+"),
                    Keyword,
                    Stay,
                )
                .rule(M::Re(r"\\[A-Za-z@]+|\\."), Function, Stay)
                .rule(M::AnyOf("{}[]&~^_"), Operator, Stay)
        })
        .context("Display Math", SpecialString, |c| {
            c.rule(M::Str("$$"), SpecialString, Pop(1)).rule(
                M::Re(r"\\[A-Za-z]+|\\."),
                Keyword,
                Stay,
            )
        })
        .context("Inline Math", SpecialString, |c| {
            c.rule(M::Char('$'), SpecialString, Pop(1))
                .rule(M::Re(r"\\[A-Za-z]+|\\."), Keyword, Stay)
                .line_end(Pop(1))
        });
    common::line_comment_context(lang, "Comment").build()
}

pub(crate) fn jira() -> Syntax {
    Lang::new(super::JIRA)
        .context("Normal", Normal, |c| {
            c.rule_with(M::Re(r"h[1-6]\."), Keyword, Stay, opts().column(0))
                .rule_with(M::Str("bq."), Keyword, Stay, opts().column(0))
                .rule_with(M::Re(r"[#*+-]+ "), Operator, Stay, opts().column(0))
                .rule_with(M::Str("||"), Operator, Stay, opts().column(0))
                .rule(M::Str("{{"), VerbatimString, Push("Mono"))
                .rule(
                    M::Re(r"\{[a-zA-Z][a-zA-Z0-9_-]*(?::[^}\n]*)?\}"),
                    Preprocessor,
                    Stay,
                )
                .rule(M::Char('['), SpecialString, Push("Link"))
                .rule(M::AnyOf("*_+-^~|"), Operator, Stay)
        })
        .context("Mono", VerbatimString, |c| {
            c.rule(M::Str("}}"), VerbatimString, Pop(1))
                .line_end(Pop(1))
        })
        .context("Link", SpecialString, |c| {
            c.rule(M::Char(']'), SpecialString, Pop(1)).line_end(Pop(1))
        })
        .build()
}

pub(crate) fn lilypond() -> Syntax {
    let lang = Lang::new(super::LILYPOND)
        .weak_delims("\\-")
        .list("keywords", LILYPOND_KEYWORDS)
        .context("Normal", Normal, |c| {
            c.rule(M::Str("%{"), Comment, Push("Block Comment"))
                .rule(M::Char('%'), Comment, Push("Line Comment"))
                .rule(M::Char('"'), String, Push("String"))
                .rule(M::Kw("keywords"), Keyword, Stay)
                .rule(M::Re(r"\\[A-Za-z][A-Za-z0-9_-]*"), Function, Stay)
                .rule(M::Re(r"##[tf]"), Constant, Stay)
                .rule(M::Re(r"#'?[A-Za-z0-9_-]+"), Preprocessor, Stay)
                .rule(M::Re(r"[0-9]+(?:\.[0-9]+)?"), DecVal, Stay)
                .rule(M::AnyOf("{}<>()[]|~^_=*:/\\"), Operator, Stay)
        })
        .context("Block Comment", Comment, |c| {
            c.rule(M::Spaces, Comment, Stay)
                .rule(M::Str("%}"), Comment, Pop(1))
                .include("##Comments")
        });
    let lang = common::line_comment_context(lang, "Line Comment");
    common::quoted(lang, "String", '"', String, Some((r"\\.", SpecialChar))).build()
}

pub(crate) fn mediawiki() -> Syntax {
    Lang::new(super::MEDIAWIKI)
        .context("Normal", Normal, |c| {
            c.rule(M::Str("<!--"), Comment, Push("Comment"))
                .rule_with(
                    M::Re(r"={1,6}[^=\n]+={1,6}"),
                    Keyword,
                    Stay,
                    opts().column(0),
                )
                .rule_with(M::Re(r"[*#:;]+"), Operator, Stay, opts().column(0))
                .rule_with(
                    M::Re(r"\{\||\|\-|\|\}|[!|]"),
                    Operator,
                    Stay,
                    opts().column(0),
                )
                .rule(M::Str("{{{"), Variable, Push("Param"))
                .rule(M::Str("{{"), Preprocessor, Push("Template"))
                .rule(M::Str("[["), SpecialString, Push("Link"))
                .rule(M::Re(r"__[A-Z]+__"), Preprocessor, Stay)
                .rule(M::Re(r"</?[A-Za-z][A-Za-z0-9-]*[^>]*>"), Function, Stay)
                .rule(M::Re(r"'{2,5}"), Operator, Stay)
        })
        .context("Comment", Comment, |c| {
            c.rule(M::Spaces, Comment, Stay)
                .rule(M::Str("-->"), Comment, Pop(1))
                .include("##Comments")
        })
        .context("Param", Variable, |c| {
            c.rule(M::Str("}}}"), Variable, Pop(1))
        })
        .context("Template", Preprocessor, |c| {
            c.rule(M::Str("}}"), Preprocessor, Pop(1))
                .rule(M::Char('|'), Operator, Stay)
        })
        .context("Link", SpecialString, |c| {
            c.rule(M::Str("]]"), SpecialString, Pop(1))
                .rule(M::Char('|'), Operator, Stay)
        })
        .build()
}

pub(crate) fn metafont() -> Syntax {
    let lang = Lang::new(super::METAFONT)
        .list("keywords", METAFONT_KEYWORDS)
        .list("types", METAFONT_TYPES)
        .list("constants", METAFONT_CONSTANTS)
        .context("Normal", Normal, |c| {
            let c = common::line_comment(c, "%", "Comment");
            c.rule(M::Char('"'), String, Push("String"))
                .rule(M::Kw("keywords"), Keyword, Stay)
                .rule(M::Kw("types"), DataType, Stay)
                .rule(M::Kw("constants"), Constant, Stay)
                .rule(M::Re(r"[0-9]+\.[0-9]+"), Float, Stay)
                .rule(M::Re(r"[0-9]+"), DecVal, Stay)
                .rule(M::Ident, Normal, Stay)
                .rule(M::AnyOf("+-*/=<>:;,()[]{}#&@."), Operator, Stay)
        });
    let lang = common::line_comment_context(lang, "Comment");
    common::quoted(lang, "String", '"', String, None).build()
}

pub(crate) fn noweb() -> Syntax {
    let lang = Lang::new(super::NOWEB)
        .context("Normal", Normal, |c| {
            c.rule_with(
                M::Str("<<"),
                RegionMarker,
                Push("Chunk Header"),
                opts().column(0),
            )
            .rule(M::Char('%'), Comment, Push("Comment"))
            .rule(M::Str("[["), VerbatimString, Push("Inline Code"))
            .rule(M::Re(r"\\[A-Za-z@]+"), Keyword, Stay)
        })
        .context("Chunk Header", RegionMarker, |c| {
            c.rule(M::Str(">>="), RegionMarker, PopPush(1, "Code Chunk"))
                .line_end(Pop(1))
        })
        .context("Code Chunk", Normal, |c| {
            c.rule_with(M::Char('@'), RegionMarker, Pop(1), opts().column(0))
                .rule(M::Str("<<"), Variable, Push("Chunk Ref"))
                .rule(M::Str("//"), Comment, Push("Line Comment"))
                .rule(M::Str("/*"), Comment, Push("Block Comment"))
                .rule(M::Char('"'), String, Push("String"))
                .rule(M::Re(r"[0-9]+\.[0-9]+"), Float, Stay)
                .rule(M::Re(r"[0-9]+"), DecVal, Stay)
                .rule(M::Ident, Normal, Stay)
                .rule(M::AnyOf("+-*/%=<>!&|^~?:;,.()[]{}"), Operator, Stay)
        })
        .context("Chunk Ref", Variable, |c| {
            c.rule(M::Str(">>"), Variable, Pop(1)).line_end(Pop(1))
        })
        .context("Inline Code", VerbatimString, |c| {
            c.rule(M::Str("]]"), VerbatimString, Pop(1))
                .line_end(Pop(1))
        });
    let lang = common::line_comment_context(lang, "Comment");
    let lang = common::slash_comment_contexts(lang);
    common::quoted(lang, "String", '"', String, Some((r"\\.", SpecialChar))).build()
}

pub(crate) fn texinfo() -> Syntax {
    let lang = Lang::new(super::TEXINFO)
        .weak_delims("@")
        .list("keywords", TEXINFO_KEYWORDS)
        .context("Normal", Normal, |c| {
            c.rule(M::Re(r"@c(?:omment)?(?=[ \t]|$)"), Comment, Push("Comment"))
                .rule(M::Re(r"@[@{}.:*!]"), SpecialChar, Stay)
                .rule(M::Kw("keywords"), Keyword, Stay)
                .rule(M::Re(r"@[A-Za-z][A-Za-z0-9-]*"), Function, Stay)
                .rule(M::AnyOf("{}"), Operator, Stay)
        });
    common::line_comment_context(lang, "Comment").build()
}

pub(crate) fn textile() -> Syntax {
    Lang::new(super::TEXTILE)
        .context("Normal", Normal, |c| {
            c.rule_with(
                M::Re(r"(?:h[1-6]|p|bq|bc|pre|notextile|table|fn[0-9]+)\.{1,2}"),
                Keyword,
                Stay,
                opts().column(0),
            )
            .rule_with(M::Re(r"[*#]+ "), Operator, Stay, opts().column(0))
            .rule(M::Char('@'), VerbatimString, Push("Code"))
            .rule(M::Re(r"</?[A-Za-z][A-Za-z0-9-]*[^>]*>"), Function, Stay)
            .rule(M::Re(r"\[[0-9]+\]"), DecVal, Stay)
            .rule(M::AnyOf("*_+-^~|!?"), Operator, Stay)
        })
        .context("Code", VerbatimString, |c| {
            c.rule(M::Char('@'), VerbatimString, Pop(1))
                .line_end(Pop(1))
        })
        .build()
}

const LILYPOND_KEYWORDS: &[&str] = &[
    r"\absolute",
    r"\addlyrics",
    r"\alternative",
    r"\bar",
    r"\book",
    r"\bookpart",
    r"\chordmode",
    r"\clef",
    r"\context",
    r"\drummode",
    r"\figuremode",
    r"\fixed",
    r"\header",
    r"\include",
    r"\key",
    r"\language",
    r"\layout",
    r"\lyricmode",
    r"\lyricsto",
    r"\markup",
    r"\markuplist",
    r"\midi",
    r"\new",
    r"\once",
    r"\override",
    r"\paper",
    r"\partial",
    r"\relative",
    r"\repeat",
    r"\revert",
    r"\score",
    r"\sequential",
    r"\set",
    r"\simultaneous",
    r"\tempo",
    r"\time",
    r"\times",
    r"\transpose",
    r"\tuplet",
    r"\tweak",
    r"\unset",
    r"\version",
    r"\with",
];

const METAFONT_KEYWORDS: &[&str] = &[
    "addto",
    "also",
    "and",
    "atleast",
    "begingroup",
    "contour",
    "controls",
    "cull",
    "curl",
    "cycle",
    "def",
    "delimiters",
    "display",
    "doublepath",
    "else",
    "elseif",
    "end",
    "enddef",
    "endfor",
    "endgroup",
    "exitif",
    "exitunless",
    "expandafter",
    "expr",
    "fi",
    "for",
    "forever",
    "forsuffixes",
    "if",
    "input",
    "interim",
    "let",
    "message",
    "newinternal",
    "not",
    "or",
    "outer",
    "pickup",
    "primary",
    "primarydef",
    "save",
    "secondary",
    "secondarydef",
    "shipout",
    "show",
    "special",
    "step",
    "suffix",
    "tension",
    "tertiary",
    "tertiarydef",
    "text",
    "to",
    "until",
    "vardef",
    "withpen",
    "withweight",
];

const METAFONT_TYPES: &[&str] = &[
    "boolean",
    "numeric",
    "pair",
    "path",
    "pen",
    "picture",
    "string",
    "transform",
];

const METAFONT_CONSTANTS: &[&str] = &["false", "nullpen", "nullpicture", "pencircle", "true"];

const TEXINFO_KEYWORDS: &[&str] = &[
    "@anchor",
    "@appendix",
    "@author",
    "@bye",
    "@chapter",
    "@cindex",
    "@clear",
    "@code",
    "@command",
    "@contents",
    "@copying",
    "@deffn",
    "@defmac",
    "@defun",
    "@defvar",
    "@dfn",
    "@display",
    "@email",
    "@emph",
    "@end",
    "@enumerate",
    "@env",
    "@example",
    "@file",
    "@findex",
    "@format",
    "@heading",
    "@ifdocbook",
    "@ifhtml",
    "@ifinfo",
    "@ifnottex",
    "@iftex",
    "@ifxml",
    "@ignore",
    "@include",
    "@insertcopying",
    "@itemize",
    "@kbd",
    "@key",
    "@kindex",
    "@lisp",
    "@macro",
    "@menu",
    "@node",
    "@option",
    "@pindex",
    "@printindex",
    "@pxref",
    "@quotation",
    "@ref",
    "@samp",
    "@section",
    "@set",
    "@setfilename",
    "@settitle",
    "@strong",
    "@subheading",
    "@subsection",
    "@subsubsection",
    "@subtitle",
    "@table",
    "@tindex",
    "@title",
    "@titlepage",
    "@top",
    "@unnumbered",
    "@uref",
    "@url",
    "@value",
    "@var",
    "@verbatim",
    "@vindex",
    "@xref",
];

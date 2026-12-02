//! Clean-room syntax definitions for web templates, SGML, and XML schema/UI languages:
//! ASP, ColdFusion, Django HTML Template, JSP, RELAX NG, RelaxNG-Compact, SGML, XUL.

use super::{Ctx, Lang, M, Switch::*, common};
use crate::syntax::Syntax;
use crate::token::TokenType::*;

fn xml_markup(c: Ctx) -> Ctx {
    c.rule(M::Str("<!--"), Comment, Push("XML Comment"))
        .rule(M::Str("<![CDATA["), VerbatimString, Push("CDATA"))
        .rule(M::Str("<?"), Preprocessor, Push("PI"))
        .rule(M::Re(r"<!DOCTYPE\b"), Preprocessor, Push("Declaration"))
        .rule(
            M::Re(r"<!(?:ELEMENT|ATTLIST|ENTITY|NOTATION)\b"),
            Preprocessor,
            Push("Declaration"),
        )
        .rule(M::Re(r"</?[A-Za-z_][A-Za-z0-9_.:-]*"), Keyword, Push("Tag"))
        .rule(
            M::Re(r"&(?:#[0-9]+|#[xX][0-9A-Fa-f]+|[A-Za-z_][A-Za-z0-9_.-]*);"),
            DecVal,
            Stay,
        )
}

fn xml_support_contexts(lang: Lang) -> Lang {
    let lang = lang
        .context("XML Comment", Comment, |c| {
            c.rule(M::Spaces, Comment, Stay)
                .rule(M::Str("-->"), Comment, Pop(1))
                .include("##Comments")
        })
        .context("CDATA", VerbatimString, |c| {
            c.rule(M::Str("]]>"), VerbatimString, Pop(1))
        })
        .context("PI", Preprocessor, |c| {
            c.rule(M::Str("?>"), Preprocessor, Pop(1))
        })
        .context("Declaration", Preprocessor, |c| {
            c.rule(M::Char('"'), String, Push("Double String"))
                .rule(M::Char('\''), String, Push("Single String"))
                .rule(M::Char('>'), Preprocessor, Pop(1))
        })
        .context("Tag", Normal, |c| {
            c.rule(M::Str("/>"), Keyword, Pop(1))
                .rule(M::Char('>'), Keyword, Pop(1))
                .rule(M::Char('"'), String, Push("Double String"))
                .rule(M::Char('\''), String, Push("Single String"))
                .rule(M::Re(r"[A-Za-z_][A-Za-z0-9_.:-]*"), Attribute, Stay)
                .rule(M::Char('='), Operator, Stay)
        });
    let lang = common::quoted(lang, "Double String", '"', String, None);
    common::quoted(lang, "Single String", '\'', String, None)
}

pub(crate) fn asp() -> Syntax {
    let lang = Lang::new(super::ASP)
        .list("keywords", ASP_KEYWORDS)
        .list("control", ASP_CONTROL)
        .list("constants", ASP_CONSTANTS)
        .context("Normal", Normal, |c| {
            let c = c
                .rule(M::Str("<%="), Preprocessor, Push("ASP Script"))
                .rule(M::Str("<%@"), Preprocessor, Push("ASP Script"))
                .rule(M::Str("<%"), Preprocessor, Push("ASP Script"));
            xml_markup(c)
        })
        .context("ASP Script", Normal, |c| {
            c.rule(M::Str("%>"), Preprocessor, Pop(1))
                .rule(M::Char('\''), Comment, Push("ASP Comment"))
                .rule(M::Char('"'), String, Push("ASP String"))
                .rule(M::KwI("control"), ControlFlow, Stay)
                .rule(M::KwI("keywords"), Keyword, Stay)
                .rule(M::KwI("constants"), Constant, Stay)
                .rule(M::Re(r"[0-9]+\.[0-9]+"), Float, Stay)
                .rule(M::Re(r"[0-9]+"), DecVal, Stay)
                .rule(M::Ident, Normal, Stay)
                .rule(M::AnyOf("+-*/=<>:&.,()"), Operator, Stay)
        });
    let lang = common::line_comment_context(lang, "ASP Comment");
    let lang = common::quoted(lang, "ASP String", '"', String, Some(("\"\"", SpecialChar)));
    xml_support_contexts(lang).build()
}

pub(crate) fn coldfusion() -> Syntax {
    let lang = Lang::new(super::COLDFUSION)
        .context("Normal", Normal, |c| {
            let c = c
                .rule(M::Str("<!---"), Comment, Push("CF Comment"))
                .rule(M::Re(r"</?cf[A-Za-z0-9_]*"), Function, Push("Tag"))
                .rule(M::Str("##"), SpecialChar, Stay)
                .rule(M::Char('#'), Variable, Push("CF Expr"));
            xml_markup(c)
        })
        .context("CF Comment", Comment, |c| {
            c.rule(M::Spaces, Comment, Stay)
                .rule(M::Str("--->"), Comment, Pop(1))
                .include("##Comments")
        })
        .context("CF Expr", Variable, |c| {
            c.rule(M::Char('#'), Variable, Pop(1))
                .rule(M::Char('"'), String, Push("Double String"))
                .rule(M::Char('\''), String, Push("Single String"))
                .rule(M::Re(r"[0-9]+(?:\.[0-9]+)?"), DecVal, Stay)
                .line_end(Pop(1))
        });
    xml_support_contexts(lang).build()
}

pub(crate) fn django_template() -> Syntax {
    let lang = Lang::new(super::DJANGO_TEMPLATE)
        .list("tags", DJANGO_TAGS)
        .list("ops", DJANGO_OPS)
        .context("Normal", Normal, |c| {
            let c = c
                .rule(M::Str("{#"), Comment, Push("Django Comment"))
                .rule(M::Str("{%"), Preprocessor, Push("Django Tag"))
                .rule(M::Str("{{"), Variable, Push("Django Var"));
            xml_markup(c)
        })
        .context("Django Comment", Comment, |c| {
            c.rule(M::Spaces, Comment, Stay)
                .rule(M::Str("#}"), Comment, Pop(1))
                .include("##Comments")
        })
        .context("Django Tag", Normal, |c| {
            c.rule(M::Str("%}"), Preprocessor, Pop(1))
                .rule(M::Char('"'), String, Push("Double String"))
                .rule(M::Char('\''), String, Push("Single String"))
                .rule(M::Kw("tags"), Keyword, Stay)
                .rule(M::Kw("ops"), Operator, Stay)
                .rule(M::Re(r"\|[A-Za-z_][A-Za-z0-9_]*"), Function, Stay)
                .rule(M::Re(r"[0-9]+\.[0-9]+"), Float, Stay)
                .rule(M::Re(r"[0-9]+"), DecVal, Stay)
                .rule(M::Ident, Variable, Stay)
                .rule(M::AnyOf("=<>!+-*/:.,()"), Operator, Stay)
        })
        .context("Django Var", Variable, |c| {
            c.rule(M::Str("}}"), Variable, Pop(1))
                .rule(M::Char('"'), String, Push("Double String"))
                .rule(M::Char('\''), String, Push("Single String"))
                .rule(M::Re(r"\|[A-Za-z_][A-Za-z0-9_]*"), Function, Stay)
                .rule(M::Re(r"[0-9]+\.[0-9]+"), Float, Stay)
                .rule(M::Re(r"[0-9]+"), DecVal, Stay)
                .rule(M::AnyOf(".:()"), Operator, Stay)
        });
    xml_support_contexts(lang).build()
}

pub(crate) fn jsp() -> Syntax {
    let lang = Lang::new(super::JSP)
        .list("keywords", JSP_JAVA_KEYWORDS)
        .list("types", JSP_JAVA_TYPES)
        .context("Normal", Normal, |c| {
            let c = c
                .rule(M::Str("<%--"), Comment, Push("JSP Comment"))
                .rule(M::Str("<%@"), Preprocessor, Push("JSP Script"))
                .rule(M::Str("<%!"), Preprocessor, Push("JSP Script"))
                .rule(M::Str("<%="), Preprocessor, Push("JSP Script"))
                .rule(M::Str("<%"), Preprocessor, Push("JSP Script"))
                .rule(M::Str("${"), Variable, Push("EL Expr"))
                .rule(M::Str("#{"), Variable, Push("EL Expr"))
                .rule(
                    M::Re(r"</?jsp:[A-Za-z_][A-Za-z0-9_.-]*"),
                    Function,
                    Push("Tag"),
                );
            xml_markup(c)
        })
        .context("JSP Comment", Comment, |c| {
            c.rule(M::Spaces, Comment, Stay)
                .rule(M::Str("--%>"), Comment, Pop(1))
                .include("##Comments")
        })
        .context("JSP Script", Normal, |c| {
            let c = common::slash_comments(c);
            c.rule(M::Str("%>"), Preprocessor, Pop(1))
                .rule(M::Char('"'), String, Push("Java String"))
                .rule(M::Re(r"'(?:[^'\\]|\\.)'"), Char, Stay)
                .rule(M::Kw("keywords"), Keyword, Stay)
                .rule(M::Kw("types"), DataType, Stay)
                .rule(M::Re(r"[0-9]+\.[0-9]+"), Float, Stay)
                .rule(M::Re(r"[0-9]+"), DecVal, Stay)
                .rule(M::Ident, Normal, Stay)
                .rule(M::AnyOf("+-*/%=<>!&|^~?:;,.()[]{}"), Operator, Stay)
        })
        .context("EL Expr", Variable, |c| {
            c.rule(M::Char('}'), Variable, Pop(1))
                .rule(M::Char('"'), String, Push("Double String"))
                .rule(M::Char('\''), String, Push("Single String"))
                .rule(M::Re(r"[0-9]+(?:\.[0-9]+)?"), DecVal, Stay)
                .rule(M::AnyOf("+-*/%=<>!&|?:.()[]"), Operator, Stay)
        });
    let lang = common::slash_comment_contexts(lang);
    let lang = common::quoted(
        lang,
        "Java String",
        '"',
        String,
        Some((r"\\.", SpecialChar)),
    );
    xml_support_contexts(lang).build()
}

pub(crate) fn relaxng() -> Syntax {
    let lang = Lang::new(super::RELAXNG).context("Normal", Normal, xml_markup);
    xml_support_contexts(lang).build()
}

pub(crate) fn relaxng_compact() -> Syntax {
    let lang = Lang::new(super::RELAXNG_COMPACT)
        .list("keywords", RNC_KEYWORDS)
        .context("Normal", Normal, |c| {
            let c = common::hash_comment(c);
            c.rule(M::Str("\"\"\""), String, Push("Triple Double"))
                .rule(M::Str("'''"), String, Push("Triple Single"))
                .rule(M::Char('"'), String, Push("Double String"))
                .rule(M::Char('\''), String, Push("Single String"))
                .rule(M::Kw("keywords"), Keyword, Stay)
                .rule(M::Ident, Normal, Stay)
                .rule(M::AnyOf("=|&,*+?-~(){}[]:"), Operator, Stay)
        })
        .context("Triple Double", String, |c| {
            c.rule(M::Str("\"\"\""), String, Pop(1))
        })
        .context("Triple Single", String, |c| {
            c.rule(M::Str("'''"), String, Pop(1))
        });
    let lang = common::hash_comment_context(lang);
    let lang = common::quoted(lang, "Double String", '"', String, None);
    common::quoted(lang, "Single String", '\'', String, None).build()
}

pub(crate) fn sgml() -> Syntax {
    let lang = Lang::new(super::SGML).context("Normal", Normal, xml_markup);
    xml_support_contexts(lang).build()
}

pub(crate) fn xul() -> Syntax {
    let lang = Lang::new(super::XUL).context("Normal", Normal, xml_markup);
    xml_support_contexts(lang).build()
}

const ASP_KEYWORDS: &[&str] = &[
    "and", "byref", "byval", "call", "class", "const", "dim", "end", "explicit", "function", "in",
    "is", "mod", "new", "not", "option", "or", "preserve", "private", "property", "public",
    "redim", "rem", "set", "sub", "with", "xor",
];

const ASP_CONTROL: &[&str] = &[
    "case", "do", "each", "else", "elseif", "error", "exit", "for", "if", "loop", "next", "on",
    "resume", "select", "step", "then", "to", "until", "wend", "while",
];

const ASP_CONSTANTS: &[&str] = &["empty", "false", "nothing", "null", "true"];

const DJANGO_TAGS: &[&str] = &[
    "autoescape",
    "block",
    "comment",
    "csrf_token",
    "cycle",
    "debug",
    "elif",
    "else",
    "empty",
    "endautoescape",
    "endblock",
    "endcomment",
    "endfilter",
    "endfor",
    "endif",
    "endifchanged",
    "endspaceless",
    "endverbatim",
    "endwith",
    "extends",
    "filter",
    "firstof",
    "for",
    "if",
    "ifchanged",
    "include",
    "load",
    "lorem",
    "now",
    "regroup",
    "resetcycle",
    "spaceless",
    "templatetag",
    "url",
    "verbatim",
    "widthratio",
    "with",
];

const DJANGO_OPS: &[&str] = &["and", "as", "by", "in", "not", "only", "or"];

const JSP_JAVA_KEYWORDS: &[&str] = &[
    "break",
    "case",
    "catch",
    "class",
    "continue",
    "default",
    "do",
    "else",
    "extends",
    "false",
    "final",
    "finally",
    "for",
    "if",
    "implements",
    "import",
    "instanceof",
    "interface",
    "new",
    "null",
    "package",
    "private",
    "protected",
    "public",
    "return",
    "static",
    "super",
    "switch",
    "this",
    "throw",
    "throws",
    "true",
    "try",
    "while",
];

const JSP_JAVA_TYPES: &[&str] = &[
    "Object", "String", "boolean", "byte", "char", "double", "float", "int", "long", "short",
    "void",
];

const RNC_KEYWORDS: &[&str] = &[
    "attribute",
    "datatypes",
    "default",
    "div",
    "element",
    "empty",
    "external",
    "grammar",
    "include",
    "inherit",
    "list",
    "mixed",
    "namespace",
    "notAllowed",
    "parent",
    "start",
    "string",
    "text",
    "token",
];

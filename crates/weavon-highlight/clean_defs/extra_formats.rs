//! Clean-room syntax definitions for structured data, config, man-page, and RTF formats:
//! ASN.1, Debian Control, desktop, mandoc, Roff, RTF, xorg.conf.

use super::{Lang, M, Switch::*, common, opts};
use crate::syntax::Syntax;
use crate::token::TokenType::*;

pub(crate) fn asn1() -> Syntax {
    let lang = Lang::new(super::ASN1)
        .weak_delims("-")
        .list("keywords", ASN1_KEYWORDS)
        .list("types", ASN1_TYPES)
        .list("constants", ASN1_CONSTANTS)
        .context("Normal", Normal, |c| {
            let c = common::line_comment(c, "--", "Line Comment");
            c.rule(M::Str("/*"), Comment, Push("Block Comment"))
                .rule(M::Char('"'), String, Push("String"))
                .rule(M::Re(r"'[0-9A-Fa-f \t]*'[HhBb]"), BaseN, Stay)
                .rule(M::Str("::="), Operator, Stay)
                .rule(M::Kw("keywords"), Keyword, Stay)
                .rule(M::Kw("types"), DataType, Stay)
                .rule(M::Kw("constants"), Constant, Stay)
                .rule(M::Re(r"[0-9]+\.[0-9]+"), Float, Stay)
                .rule(M::Re(r"[0-9]+"), DecVal, Stay)
                .rule(M::Ident, Normal, Stay)
                .rule(M::AnyOf("{}()[].,|;:"), Operator, Stay)
        })
        .context("Block Comment", Comment, |c| {
            c.rule(M::Spaces, Comment, Stay)
                .rule(M::Str("*/"), Comment, Pop(1))
                .include("##Comments")
        });
    let lang = common::line_comment_context(lang, "Line Comment");
    common::quoted(lang, "String", '"', String, Some(("\"\"", SpecialChar))).build()
}

pub(crate) fn debian_control() -> Syntax {
    let lang = Lang::new(super::DEBIAN_CONTROL).context("Normal", Normal, |c| {
        c.rule_with(M::Char('#'), Comment, Push("Comment"), opts().column(0))
            .rule_with(
                M::Re(r"[A-Za-z0-9][A-Za-z0-9_-]*:"),
                Keyword,
                Stay,
                opts().column(0),
            )
            .rule(M::Re(r"\$\{[A-Za-z0-9:_-]+\}"), Variable, Stay)
            .rule(M::Re(r"<<|<=|>=|>>|="), Operator, Stay)
            .rule(M::Re(r"<[^>\n]+>"), SpecialString, Stay)
            .rule(M::Re(r"[0-9][0-9.]*"), DecVal, Stay)
    });
    common::line_comment_context(lang, "Comment").build()
}

pub(crate) fn desktop() -> Syntax {
    let lang = Lang::new(super::DESKTOP)
        .list("keys", DESKTOP_KEYS)
        .list("constants", DESKTOP_CONSTANTS)
        .context("Normal", Normal, |c| {
            c.rule_with(
                M::Char('#'),
                Comment,
                Push("Comment"),
                opts().first_non_space(),
            )
            .rule_with(
                M::Re(r"\[[^\]\n]+\]"),
                RegionMarker,
                Stay,
                opts().first_non_space(),
            )
            .rule(M::Kw("keys"), Keyword, Stay)
            .rule(M::Re(r"\[[A-Za-z0-9_.@-]+\]"), Attribute, Stay)
            .rule(M::Char('='), Operator, Push("Value"))
            .rule(M::Ident, DataType, Stay)
        })
        .context("Value", String, |c| {
            c.rule(M::Kw("constants"), Constant, Stay)
                .rule(M::Re(r"%[fFuUdDnNickvm%]"), SpecialChar, Stay)
                .rule(M::Char(';'), Operator, Stay)
                .line_end(Pop(1))
        });
    common::line_comment_context(lang, "Comment").build()
}

pub(crate) fn mandoc() -> Syntax {
    let lang = Lang::new(super::MANDOC)
        .list("macros", MANDOC_MACROS)
        .context("Normal", Normal, |c| {
            c.rule_with(
                M::Re(r#"[.'][ \t]*\\""#),
                Comment,
                Push("Comment"),
                opts().column(0),
            )
            .rule(M::Str("\\#"), Comment, Push("Comment"))
            .rule_with(
                M::Re(r"[.'][ \t]*"),
                Operator,
                Push("Macro Line"),
                opts().column(0),
            )
            .rule(
                M::Re(r"\\(?:f[A-Za-z]|f\[[^\]]*\]|\*\[[^\]]*\]|\(..|.)"),
                SpecialChar,
                Stay,
            )
        })
        .context("Macro Line", Normal, |c| {
            c.rule(M::Str("\\\""), Comment, PopPush(1, "Comment"))
                .rule(M::Char('"'), String, Push("String"))
                .rule(M::Kw("macros"), Keyword, Stay)
                .rule(
                    M::Re(r"\\(?:f[A-Za-z]|f\[[^\]]*\]|\*\[[^\]]*\]|\(..|.)"),
                    SpecialChar,
                    Stay,
                )
                .rule(M::Re(r"-[A-Za-z0-9]+"), Attribute, Stay)
                .line_end(Pop(1))
        });
    let lang = common::line_comment_context(lang, "Comment");
    common::quoted(lang, "String", '"', String, Some((r"\\.", SpecialChar))).build()
}

pub(crate) fn roff() -> Syntax {
    let lang = Lang::new(super::ROFF)
        .list("requests", ROFF_REQUESTS)
        .context("Normal", Normal, |c| {
            c.rule_with(
                M::Re(r#"[.'][ \t]*\\""#),
                Comment,
                Push("Comment"),
                opts().column(0),
            )
            .rule(M::Str("\\#"), Comment, Push("Comment"))
            .rule_with(
                M::Re(r"[.'][ \t]*"),
                Operator,
                Push("Request"),
                opts().column(0),
            )
            .rule(
                M::Re(r"\\(?:f[A-Za-z]|f\[[^\]]*\]|\*\[[^\]]*\]|n\[[^\]]*\]|\[[^\]]*\]|\(..|.)"),
                SpecialChar,
                Stay,
            )
        })
        .context("Request", Normal, |c| {
            c.rule(M::Str("\\\""), Comment, PopPush(1, "Comment"))
                .rule(M::Char('"'), String, Push("String"))
                .rule(M::Kw("requests"), Keyword, Stay)
                .rule(M::Re(r"[+-]?[0-9]+(?:\.[0-9]+)?[icpPvmun]?"), DecVal, Stay)
                .rule(
                    M::Re(
                        r"\\(?:f[A-Za-z]|f\[[^\]]*\]|\*\[[^\]]*\]|n\[[^\]]*\]|\[[^\]]*\]|\(..|.)",
                    ),
                    SpecialChar,
                    Stay,
                )
                .line_end(Pop(1))
        });
    let lang = common::line_comment_context(lang, "Comment");
    common::quoted(lang, "String", '"', String, Some((r"\\.", SpecialChar))).build()
}

pub(crate) fn rtf() -> Syntax {
    Lang::new(super::RTF)
        .context("Normal", Normal, |c| {
            c.rule(M::Re(r"\\'[0-9A-Fa-f]{2}"), SpecialChar, Stay)
                .rule(M::Str("\\*"), Preprocessor, Stay)
                .rule(M::Re(r"\\[a-zA-Z]+(?:-?[0-9]+)?"), Keyword, Stay)
                .rule(M::Re(r"\\."), SpecialChar, Stay)
                .rule(M::AnyOf("{}"), Operator, Stay)
        })
        .build()
}

pub(crate) fn xorg() -> Syntax {
    let lang = Lang::new(super::XORG)
        .list("sections", XORG_SECTIONS)
        .list("keywords", XORG_KEYWORDS)
        .list("constants", XORG_CONSTANTS)
        .context("Normal", Normal, |c| {
            let c = common::hash_comment(c);
            c.rule(M::Char('"'), String, Push("String"))
                .rule(M::KwI("sections"), RegionMarker, Stay)
                .rule(M::KwI("keywords"), Keyword, Stay)
                .rule(M::KwI("constants"), Constant, Stay)
                .rule(M::Re(r"0[xX][0-9A-Fa-f]+"), BaseN, Stay)
                .rule(M::Re(r"[0-9]+\.[0-9]+"), Float, Stay)
                .rule(M::Re(r"[0-9]+"), DecVal, Stay)
                .rule(M::Ident, Normal, Stay)
        });
    let lang = common::hash_comment_context(lang);
    common::quoted(lang, "String", '"', String, Some((r"\\.", SpecialChar))).build()
}

const ASN1_KEYWORDS: &[&str] = &[
    "ABSENT",
    "ALL",
    "APPLICATION",
    "AUTOMATIC",
    "BEGIN",
    "BY",
    "CHOICE",
    "CLASS",
    "COMPONENT",
    "COMPONENTS",
    "CONSTRAINED",
    "CONTAINING",
    "DEFAULT",
    "DEFINED",
    "DEFINITIONS",
    "ENCODED",
    "END",
    "EXCEPT",
    "EXPLICIT",
    "EXPORTS",
    "EXTENSIBILITY",
    "FROM",
    "IDENTIFIED",
    "IMPLICIT",
    "IMPLIED",
    "IMPORTS",
    "INCLUDES",
    "INSTANCE",
    "INTERSECTION",
    "MAX",
    "MIN",
    "MINUS-INFINITY",
    "OF",
    "OPTIONAL",
    "PATTERN",
    "PDV",
    "PLUS-INFINITY",
    "PRESENT",
    "PRIVATE",
    "SEQUENCE",
    "SET",
    "SETTINGS",
    "SIZE",
    "SYNTAX",
    "TAGS",
    "UNION",
    "UNIQUE",
    "UNIVERSAL",
    "WITH",
];

const ASN1_TYPES: &[&str] = &[
    "BIT",
    "BMPString",
    "BOOLEAN",
    "CHARACTER",
    "DATE",
    "DATE-TIME",
    "DURATION",
    "EMBEDDED",
    "ENUMERATED",
    "EXTERNAL",
    "GeneralString",
    "GeneralizedTime",
    "GraphicString",
    "IA5String",
    "INTEGER",
    "ISO646String",
    "NULL",
    "NumericString",
    "OBJECT",
    "OCTET",
    "OID-IRI",
    "ObjectDescriptor",
    "PrintableString",
    "REAL",
    "RELATIVE-OID",
    "RELATIVE-OID-IRI",
    "STRING",
    "T61String",
    "TIME",
    "TIME-OF-DAY",
    "TeletexString",
    "UTCTime",
    "UTF8String",
    "UniversalString",
    "VideotexString",
    "VisibleString",
];

const ASN1_CONSTANTS: &[&str] = &["FALSE", "TRUE"];

const DESKTOP_KEYS: &[&str] = &[
    "Actions",
    "Categories",
    "Comment",
    "DBusActivatable",
    "Exec",
    "GenericName",
    "Hidden",
    "Icon",
    "Implements",
    "Keywords",
    "MimeType",
    "Name",
    "NoDisplay",
    "NotShowIn",
    "OnlyShowIn",
    "Path",
    "PrefersNonDefaultGPU",
    "SingleMainWindow",
    "StartupNotify",
    "StartupWMClass",
    "Terminal",
    "TryExec",
    "Type",
    "URL",
    "Version",
];

const DESKTOP_CONSTANTS: &[&str] = &["Application", "Directory", "Link", "false", "true"];

const MANDOC_MACROS: &[&str] = &[
    "An", "Aq", "Ar", "At", "Bd", "Bl", "Bq", "Brq", "Bx", "Cm", "Dd", "Dl", "Dq", "Dt", "Dv",
    "Dx", "Ed", "El", "Em", "Er", "Ev", "Ex", "Fa", "Fc", "Fl", "Fn", "Fo", "Ft", "Fx", "Ic", "In",
    "It", "Lb", "Li", "Lk", "Lp", "Mt", "Nd", "Nm", "No", "Ns", "Nx", "Oc", "Oo", "Op", "Os", "Ox",
    "Pa", "Pp", "Pq", "Ql", "Qq", "Re", "Rs", "Rv", "Sh", "Sq", "Ss", "St", "Sx", "Sy", "Ta", "Ux",
    "Va", "Vt", "Xr",
];

const ROFF_REQUESTS: &[&str] = &[
    "B", "BI", "BR", "EE", "EN", "EQ", "EX", "I", "IB", "IP", "IR", "LP", "ME", "MT", "OP", "P",
    "PE", "PP", "PS", "RB", "RE", "RI", "RS", "SB", "SH", "SM", "SS", "SY", "TE", "TH", "TP", "TS",
    "UE", "UR", "YS", "ab", "ad", "af", "am", "as", "bp", "br", "ce", "de", "de1", "do", "ds",
    "el", "fi", "ft", "hy", "ie", "if", "ig", "in", "ll", "mso", "na", "ne", "nf", "nh", "nr",
    "pl", "po", "ps", "rj", "rm", "rn", "rr", "so", "sp", "ta", "ti", "tm", "tr", "vs", "while",
];

const XORG_SECTIONS: &[&str] = &["endsection", "endsubsection", "section", "subsection"];

const XORG_KEYWORDS: &[&str] = &[
    "boardname",
    "busid",
    "defaultdepth",
    "depth",
    "device",
    "disable",
    "display",
    "dri",
    "driver",
    "extensions",
    "files",
    "fontpath",
    "horizsync",
    "identifier",
    "inputclass",
    "inputdevice",
    "load",
    "matchdriver",
    "matchiskeyboard",
    "matchispointer",
    "matchistouchpad",
    "matchproduct",
    "matchvendor",
    "modeline",
    "modes",
    "module",
    "modulepath",
    "monitor",
    "option",
    "outputclass",
    "screen",
    "serverflags",
    "serverlayout",
    "usemodes",
    "vendorname",
    "vertrefresh",
    "viewport",
    "virtual",
];

const XORG_CONSTANTS: &[&str] = &["false", "no", "off", "on", "true", "yes"];

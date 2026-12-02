//! Clean-room Verilog syntax.

use super::{Ctx, Lang, M, Switch::*, common, opts};
use crate::syntax::Syntax;
use crate::token::TokenType::*;

#[cold]
pub(crate) fn syntax() -> Syntax {
    let lang = Lang::new(super::VERILOG)
        .weak_delims("$")
        .additional_delims("'")
        .list("keywords", KEYWORDS)
        .list("types", TYPES)
        .context("Normal", Normal, |c| {
            common::slash_comments(c)
                .rule(M::Word("`include"), Other, Push("Include"))
                .rule_with(
                    M::Re(r"`[A-Za-z_]\w*"),
                    Other,
                    Push("Directive"),
                    opts().first_non_space(),
                )
                .rule(M::Re(r"`[A-Za-z_]\w*"), Other, Stay)
                .rule(M::Kw("keywords"), Keyword, Stay)
                .rule(M::Kw("types"), DataType, Stay)
                .rule(M::Re(r"\$[A-Za-z_]\w*"), DataType, Stay)
                .rule(M::Char('"'), String, Push("String"))
                .include("Numbers")
                .rule(M::Ident, Normal, Stay)
                .rule(M::AnyOf("!%&()*+,-:;<=>?@[]^{}|~/"), Operator, Stay)
        })
        .context("Directive", Other, directive)
        .context("Include", Other, |c| {
            directive(c.rule(M::Char('"'), Float, Push("Include Path")).rule(
                M::Char('<'),
                Float,
                Push("Angle Path"),
            ))
        })
        .context("Angle Path", Float, |c| {
            c.rule(M::Char('>'), Float, Pop(1)).line_end(Pop(1))
        })
        .context("Numbers", Normal, numbers);
    let lang = common::quoted(lang, "Include Path", '"', Float, None);
    let lang = common::slash_comment_contexts(lang);
    common::quoted(lang, "String", '"', String, Some((ESCAPE, Char))).build()
}

pub(super) const ESCAPE: &str = r#"\\(?:[abfnrtv"'\\]|[0-7]{1,3}|x[0-9a-fA-F]{1,2})"#;

#[cold]
fn directive(c: Ctx) -> Ctx {
    c.rule(M::Str("//"), Comment, PopPush(1, "Line Comment"))
        .rule(M::Str("/*"), Comment, PopPush(1, "Block Comment"))
        .line_end(Pop(1))
}

#[cold]
pub(super) fn numbers(c: Ctx) -> Ctx {
    c.rule(M::Re(r"[0-9_]*'[bB][01xXzZ?_]+"), BaseN, Stay)
        .rule(M::Re(r"[0-9_]*'[oO][0-7xXzZ?_]+"), BaseN, Stay)
        .rule(M::Re(r"[0-9_]*'[dD][0-9xXzZ?_]+"), BaseN, Stay)
        .rule(M::Re(r"[0-9_]*'[hH][0-9a-fA-FxXzZ?_]+"), BaseN, Stay)
        .rule(M::Re(r"#[0-9]+"), BaseN, Stay)
        .rule(
            M::Re(r"(?:[0-9]+\.[0-9]*|\.[0-9]+)(?:[eE][+-]?[0-9]+)?"),
            Float,
            Stay,
        )
        .rule(M::Re(r"[0-9][0-9_]*"), DecVal, Stay)
}

const KEYWORDS: &[&str] = &[
    "always",
    "assign",
    "begin",
    "case",
    "casex",
    "casez",
    "default",
    "defparam",
    "disable",
    "else",
    "end",
    "endcase",
    "endfunction",
    "endgenerate",
    "endmodule",
    "endprimitive",
    "endspecify",
    "endtable",
    "endtask",
    "for",
    "force",
    "forever",
    "fork",
    "function",
    "generate",
    "if",
    "initial",
    "join",
    "module",
    "negedge",
    "posedge",
    "primitive",
    "release",
    "repeat",
    "specify",
    "table",
    "task",
    "wait",
    "while",
];

const TYPES: &[&str] = &[
    "$display",
    "$fclose",
    "$finish",
    "$fopen",
    "$fwrite",
    "$monitor",
    "$readmemb",
    "$readmemh",
    "$realtime",
    "$signed",
    "$stop",
    "$strobe",
    "$time",
    "$write",
    "and",
    "automatic",
    "buf",
    "bufif0",
    "bufif1",
    "cmos",
    "event",
    "genvar",
    "inout",
    "input",
    "integer",
    "localparam",
    "nand",
    "nmos",
    "nor",
    "not",
    "notif0",
    "notif1",
    "or",
    "output",
    "parameter",
    "pmos",
    "pulldown",
    "pullup",
    "rcmos",
    "real",
    "realtime",
    "reg",
    "rnmos",
    "rpmos",
    "rtran",
    "rtranif0",
    "rtranif1",
    "scalared",
    "signed",
    "supply0",
    "supply1",
    "time",
    "tran",
    "tranif0",
    "tranif1",
    "tri",
    "tri0",
    "tri1",
    "triand",
    "trior",
    "trireg",
    "vectored",
    "wand",
    "wire",
    "wor",
    "xnor",
    "xor",
];

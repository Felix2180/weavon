//! Parse failures and the Parsec-style `expecting` lists of their messages.

use super::text_commands::push_text_command_tokens;

/// A parse failure: the character offset of the problem in the formula after
/// macro expansion, and its description. Boxed to 8 bytes so `Parsed<T>` stays
/// register-sized across the recursive parser.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ParseFailure(Box<ParseFailureInner>);

#[derive(Clone, Debug, PartialEq, Eq)]
struct ParseFailureInner {
    column: usize,
    message: String,
}

impl ParseFailure {
    #[cold]
    #[inline(never)]
    pub(crate) fn new(column: usize, message: String) -> Self {
        Self(Box::new(ParseFailureInner { column, message }))
    }

    pub(crate) fn column(&self) -> usize {
        self.0.column
    }

    pub(crate) fn message(&self) -> &str {
        &self.0.message
    }

    pub(crate) fn into_parts(self) -> (usize, String) {
        let inner = *self.0;
        (inner.column, inner.message)
    }
}

pub(super) type Parsed<T> = Result<T, ParseFailure>;

/// Shared token-list fragments for Pandoc/texmath Parsec error messages.
const TOK_SKIP: &str = r#""%", "\\label", "\\tag", "\\nonumber", whitespace, "\\allowbreak""#;
const TOK_OPS_BASE: &str = r#""!", "'", "''", "'''", "''''", "*", "+", ",", "-", ".", "/", ":", ":=", ";", "<", "=", ">", "?", "@", "~""#;
const TOK_HYPER: &str = r#""\\hyperref", "``", "''", "`", "~""#;

const TEXT_AFTER_WORD: &str =
    r#"letter, white space, "{", text, "}", "\\", "$", "$$", "\\(" or "\\[""#;

#[derive(Clone, Copy)]
pub(super) enum Expect {
    Space,
    Delimiter,
    Columns,
    BraceAfter,
    BraceAfterInOperatorName,
    BraceStartSpaced,
    BraceStartPlain,
    EndAfter,
    EndStart,
    Modulo,
    Cell,
    LaterCell,
    Dollar,
    Bracket,
    Argument,
    Script,
    Text,
    EofAfterTextWord,
    EofAfterTextSymbol,
    EofAfterEmptyGroup,
    EofAfterTextSpace,
    EofAfterSpaceCommand,
    EofAfterTextBackslash,
    Bare(&'static str),
    Style,
    Environment,
}

#[cold]
#[inline(never)]
pub(super) fn expecting(kind: Expect) -> String {
    let mut s = String::from("expecting ");
    let push_ops = |out: &mut String| {
        out.push_str(r#"digit, ".", "#);
        out.push_str(TOK_OPS_BASE);
        out.push_str(r#", "_", "^", "'", "\\left", "\\lVert""#);
    };
    let push_atom = |out: &mut String| {
        out.push_str("letter, ");
        push_ops(out);
        out.push_str(", ");
        out.push_str(TOK_HYPER);
        out.push_str(", ");
        push_text_command_tokens(out);
    };
    let push_brace_start = |out: &mut String| {
        out.push_str(TOK_SKIP);
        out.push_str(r#", "\\", "{", "\\operatorname", "#);
        push_atom(out);
    };
    match kind {
        Expect::Space => {
            s.push_str(r#""%", "\\label", "\\tag", "\\nonumber", whitespace or "\\allowbreak""#);
        }
        Expect::Delimiter => {
            s.push_str(TOK_SKIP);
            s.push_str(r#", "\\", ".", "<" or ">""#);
        }
        Expect::Columns => {
            s.push_str(TOK_SKIP);
            s.push_str(r#", white space or "{""#);
        }
        Expect::BraceAfterInOperatorName => {
            s = expecting(Expect::BraceAfter).replacen(r#""\\operatorname", "#, "", 1);
        }
        Expect::BraceAfter => {
            s.push_str(r#""\\", "{", "\\operatorname", "#);
            push_atom(&mut s);
            s.push_str(r#", white space or "}""#);
        }
        Expect::BraceStartSpaced => {
            s.push_str("space, ");
            push_brace_start(&mut s);
            s.push_str(r#", white space or "}""#);
        }
        Expect::BraceStartPlain => {
            s.push_str("white space, ");
            push_brace_start(&mut s);
            s.push_str(r#" or "}""#);
        }
        Expect::EndAfter => {
            s.push_str(r#""\\", "{", "\\operatorname", "#);
            push_atom(&mut s);
            s.push_str(" or end of input");
        }
        Expect::EndStart => {
            push_brace_start(&mut s);
            s.push_str(" or end of input");
        }
        Expect::Modulo => {
            s.push_str(TOK_SKIP);
            s.push_str(r#", "\\", "{", "\\operatorname", letter, "#);
            push_ops(&mut s);
            s.push_str(", ");
            s.push_str(TOK_HYPER);
            s.push_str(" or ");
            push_text_command_tokens(&mut s);
        }
        Expect::Cell => {
            s.push_str(r#""\\", "\\end", "\\\\", "\\cr", "{", "\\operatorname", "#);
            push_atom(&mut s);
            s.push_str(r#", "&" or white space"#);
        }
        Expect::LaterCell => s.push_str(r#""&", "\\\\", "\\cr", white space or "\\end""#),
        Expect::Dollar => {
            s.push_str(r#""\\", "{", "\\operatorname", "#);
            push_atom(&mut s);
            s.push_str(r#" or "$""#);
        }
        Expect::Bracket => {
            s.push_str(r#""\\", "]", "{", "\\operatorname", "#);
            push_atom(&mut s);
            s.push_str(" or white space");
        }
        Expect::Argument => {
            s.push_str(TOK_SKIP);
            s.push_str(", ");
            s.push_str(TOK_OPS_BASE);
            s.push_str(r#", "\\" or "{""#);
        }
        Expect::Script => {
            s.push_str(TOK_SKIP);
            s.push_str(r#", "\\operatorname", "{", letter, digit, "#);
            s.push_str(TOK_OPS_BASE);
            s.push_str(r#", "_", "^", "'", "\\left", "\\lVert", "\\", "#);
            s.push_str(TOK_HYPER);
            s.push_str(" or ");
            push_text_command_tokens(&mut s);
        }
        Expect::Text => s.push_str(r#"text, "}", "\\", "{", "$", "$$", "\\(" or "\\[""#),
        Expect::EofAfterTextWord => s.push_str(TEXT_AFTER_WORD),
        Expect::EofAfterTextSymbol => s.push_str(&TEXT_AFTER_WORD["letter, ".len()..]),
        Expect::EofAfterEmptyGroup => s.push_str(&TEXT_AFTER_WORD["letter, white space, ".len()..]),
        Expect::EofAfterTextSpace => {
            s.push_str("space, ");
            s.push_str(&TEXT_AFTER_WORD["letter, white space, ".len()..]);
        }
        Expect::EofAfterSpaceCommand => {
            s.push_str(r#""}", text, "\\", "{", "$", "$$", "\\(" or "\\[""#);
        }
        Expect::EofAfterTextBackslash => s.push_str(r#"text, " ", "!", ",", ":", ";" or ">""#),
        Expect::Bare(name) => s.push_str(name),
        Expect::Style => {
            s.push_str("letter, ");
            s.push_str(TOK_SKIP);
            s.push_str(r#", "{", "\\operatorname", "#);
            push_ops(&mut s);
            s.push_str(r#", "\\", "#);
            s.push_str(TOK_HYPER);
            s.push_str(" or ");
            push_text_command_tokens(&mut s);
        }
        Expect::Environment => s.push_str(
            r#"white space or "Bmatrix", "Vmatrix", "align", "alignat", "aligned", "alignedat", "array", "bmatrix", "cases", "eqnarray", "equation", "flalign", "flaligned", "gather", "gathered", "matrix", "multline", "multlined", "pmatrix", "smallmatrix", "split", "vmatrix""#,
        ),
    }
    s
}

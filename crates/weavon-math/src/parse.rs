//! The TeX math parser.

mod commands;
mod groups;
mod text;
mod text_commands;

use weavon_ast::Text;

use self::commands::sym;
use self::groups::{Delimiter, word_at};
use crate::macros;
use crate::tree::{Class, Exp};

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

type Parsed<T> = Result<T, ParseFailure>;

/// Where a list of expressions ends.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Stop {
    End,
    Brace,
    Bracket,
    Right,
    /// The end of a table cell: `&`, `\\` or `\end`.
    Cell,
    /// The `$` that ends math in text.
    Dollar,
    /// The `\)` that ends math in text.
    MathClose,
    /// The `\rVert` that closes `\lVert`.
    Bars,
}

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
    /// After a text command with a name of letters, at the end of the input.
    TextAfterWord,
    /// After a text command with a name of one other character, at the end
    /// of the input.
    TextAfterSymbol,
    /// After an accent and an empty group, at the end of the input.
    TextAfterGroup,
    /// After a text command and white space, at the end of the input.
    TextAfterSpace,
    /// After a space command such as `\,` in text, at the end of the input.
    TextAfterSpaceCommand,
    /// After a backslash in text, at the end of the input.
    TextEscape,
    /// One expected item with no list, as `expecting text`.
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
        text_commands::push_text_command_tokens(out);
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
            text_commands::push_text_command_tokens(&mut s);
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
            text_commands::push_text_command_tokens(&mut s);
        }
        Expect::Text => s.push_str(r#"text, "}", "\\", "{", "$", "$$", "\\(" or "\\[""#),
        Expect::TextAfterWord => s.push_str(TEXT_AFTER_WORD),
        Expect::TextAfterSymbol => s.push_str(&TEXT_AFTER_WORD["letter, ".len()..]),
        Expect::TextAfterGroup => s.push_str(&TEXT_AFTER_WORD["letter, white space, ".len()..]),
        Expect::TextAfterSpace => {
            s.push_str("space, ");
            s.push_str(&TEXT_AFTER_WORD["letter, white space, ".len()..]);
        }
        Expect::TextAfterSpaceCommand => {
            s.push_str(r#""}", text, "\\", "{", "$", "$$", "\\(" or "\\[""#);
        }
        Expect::TextEscape => s.push_str(r#"text, " ", "!", ",", ":", ";" or ">""#),
        Expect::Bare(name) => s.push_str(name),
        Expect::Style => {
            s.push_str("letter, ");
            s.push_str(TOK_SKIP);
            s.push_str(r#", "{", "\\operatorname", "#);
            push_ops(&mut s);
            s.push_str(r#", "\\", "#);
            s.push_str(TOK_HYPER);
            s.push_str(" or ");
            text_commands::push_text_command_tokens(&mut s);
        }
        Expect::Environment => s.push_str(
            r#"white space or "Bmatrix", "Vmatrix", "align", "alignat", "aligned", "alignedat", "array", "bmatrix", "cases", "eqnarray", "equation", "flalign", "flaligned", "gather", "gathered", "matrix", "multline", "multlined", "pmatrix", "smallmatrix", "split", "vmatrix""#,
        ),
    }
    s
}

/// An infix fraction command, for example `\\over`.
struct Infix {
    name: &'static str,
    /// The delimiters around the fraction.
    fence: Option<(&'static str, &'static str)>,
    /// The fraction has a line.
    line: bool,
}

const fn infix(
    name: &'static str,
    fence: Option<(&'static str, &'static str)>,
    line: bool,
) -> Infix {
    Infix { name, fence, line }
}

static INFIX: &[Infix] = &[
    infix("over", None, true),
    infix("atop", None, false),
    infix("choose", Some(("(", ")")), false),
    infix("brace", Some(("{", "}")), false),
    infix("brack", Some(("[", "]")), false),
];

/// The style commands. In a list they change nothing in the output.
const STYLES: &[&str] = &[
    "displaystyle",
    "scriptscriptstyle",
    "scriptstyle",
    "textstyle",
];

/// Function names that take their scripts above and below in display math.
const LIMIT_FUNCS: &[&str] = &[
    "Pr", "det", "gcd", "inf", "lim", "liminf", "limsup", "max", "min", "sup",
];

/// The nesting levels that one command counts. The function that reads a
/// command uses much more stack than the function that reads a group. With
/// this number, the deepest nesting at the default limit of 128 levels fits
/// in a stack of 1 MB in a debug build.
const COMMAND_LEVELS: usize = 4;

#[cfg(test)]
thread_local! {
    /// The number of characters that the parser read on this thread: the
    /// step count of the time tests.
    pub(crate) static PEEKS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Parses a TeX math formula. Nesting deeper than `max_depth` is a failure.
pub(crate) fn parse(tex: &str, max_depth: usize) -> Parsed<Vec<Exp>> {
    let mut parser = Parser {
        chars: macros::expand(tex),
        pos: 0,
        depth: 0,
        max_depth,
        paired_bars: None,
        in_operator_name: false,
    };
    parser.list(Stop::End)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ScriptSide {
    Sub,
    Sup,
}

impl ScriptSide {
    fn apply(self, base: Exp, arg: Exp, other: Option<Exp>, limits: Option<bool>) -> Exp {
        let (sub, sup) = match self {
            Self::Sub => (Some(arg), other),
            Self::Sup => (other, Some(arg)),
        };
        Exp::Scripts {
            base: Box::new(base),
            sub: sub.map(Box::new),
            sup: sup.map(Box::new),
            limits,
        }
    }
}

#[derive(Clone, Copy)]
enum ScriptMarker {
    Argument(ScriptSide),
    Prime,
}

impl ScriptMarker {
    fn side(self) -> ScriptSide {
        match self {
            Self::Argument(side) => side,
            Self::Prime => ScriptSide::Sup,
        }
    }
}

struct Parser {
    chars: Vec<char>,
    pos: usize,
    depth: usize,
    max_depth: usize,
    /// The place of each `\lVert` that has its `\rVert`, in rising order.
    /// The parser finds the places when it reads the first `\lVert`.
    paired_bars: Option<Vec<usize>>,
    /// The parser reads the argument of `\operatorname`, where the oracle
    /// does not expect `\operatorname`.
    in_operator_name: bool,
}

/// Reports whether the oracle reads `c` as white space: the line and
/// paragraph separators and U+0085 are not white space there.
pub(crate) fn is_tex_space(c: char) -> bool {
    c.is_whitespace() && !matches!(c, '\u{85}' | '\u{2028}' | '\u{2029}')
}

/// A character as the oracle shows it in a message.
fn quoted(c: char) -> String {
    match c {
        '\\' => "\"\\\\\"".to_string(),
        '"' => "\"\\\"\"".to_string(),
        c => format!("\"{c}\""),
    }
}

pub(super) fn char_text(c: char) -> Text {
    let mut buf = [0u8; 4];
    Text::new(c.encode_utf8(&mut buf))
}

fn primes(count: usize) -> Text {
    let mut text = Text::default();
    for _ in 0..count / 4 {
        text.push('\u{2057}');
    }
    text.push_str(match count % 4 {
        1 => "\u{2032}",
        2 => "\u{2033}",
        3 => "\u{2034}",
        _ => "",
    });
    text
}

impl Parser {
    fn fail<T>(&self, message: impl Into<String>) -> Parsed<T> {
        Err(ParseFailure::new(self.pos, message.into()))
    }

    #[cold]
    #[inline(never)]
    fn fail_expect<T>(&self, found: &str, expect: Expect) -> Parsed<T> {
        Err(ParseFailure::new(
            self.pos,
            format!("{found}\n  {}", expecting(expect)),
        ))
    }

    fn unexpected<T>(&self) -> Parsed<T> {
        match self.peek() {
            None => self.fail("unexpected eof"),
            Some(c) => self.fail(format!("unexpected '{c}'")),
        }
    }

    fn text(&self, start: usize) -> Text {
        self.chars
            .get(start..self.pos)
            .map(|cs| cs.iter().copied().collect())
            .unwrap_or_default()
    }

    fn peek(&self) -> Option<char> {
        #[cfg(test)]
        PEEKS.with(|peeks| peeks.set(peeks.get() + 1));
        self.chars.get(self.pos).copied()
    }

    fn peek_at(&self, offset: usize) -> Option<char> {
        #[cfg(test)]
        PEEKS.with(|peeks| peeks.set(peeks.get() + 1));
        self.chars.get(self.pos + offset).copied()
    }

    /// Skips white space, comments and the commands that the oracle reads as
    /// white space.
    fn skip_space(&mut self) {
        loop {
            match self.peek() {
                Some(c) if is_tex_space(c) => self.pos += 1,
                Some('%') => {
                    while self.peek().is_some_and(|c| c != '\n') {
                        self.pos += 1;
                    }
                }
                Some('\\') if self.at_word("nonumber") => self.pos += 9,
                Some('\\') if self.at_word("allowbreak") => self.pos += 11,
                Some('\\') if self.at_word("label") || self.at_word("tag") => {
                    let start = self.pos;
                    let is_tag = self.at_word("tag");
                    self.pos += if is_tag { 4 } else { 6 };
                    let starred = if is_tag {
                        self.skip_plain_space();
                        if self.peek() == Some('*') {
                            self.pos += 1;
                            true
                        } else {
                            false
                        }
                    } else {
                        false
                    };
                    if !self.skip_flat_group(!starred) {
                        self.pos = start;
                        return;
                    }
                }
                _ => return,
            }
        }
    }

    fn enter(&mut self) -> Parsed<()> {
        if self.depth >= self.max_depth {
            return self.fail("maximum nesting depth exceeded");
        }
        self.depth += 1;
        Ok(())
    }

    /// Reports whether the input at the cursor is `\NAME` and no more letters.
    fn at_word(&self, name: &str) -> bool {
        word_at(&self.chars, self.pos, name)
    }

    /// The length of the style command at the cursor, with its backslash.
    fn style_command(&self) -> Option<usize> {
        STYLES
            .iter()
            .find(|name| self.at_word(name))
            .map(|name| name.len() + 1)
    }

    /// Reads a style command at the cursor in a list. The oracle writes no
    /// element for it, and the rest of the list is read as if it were not
    /// there. A second style command, or the end of the list, directly after
    /// it is a failure. `false`: no style command is at the cursor.
    fn style_switch(&mut self, stop: Stop) -> Parsed<bool> {
        let Some(len) = self.style_command() else {
            return Ok(false);
        };
        self.pos += len;
        let after_name = self.pos;
        self.skip_space();
        if let Some(len) = self.style_command() {
            let name = self
                .chars
                .get(self.pos + 1..self.pos + len)
                .unwrap_or_default();
            let name: String = name.iter().collect();
            self.pos += len;
            return self.unknown(&name);
        }
        if self.at_list_end(stop) {
            return match self.peek() {
                _ if self.pos != after_name => self.unexpected(),
                None => self.fail_expect("unexpected eof", Expect::Style),
                Some(c) => self.fail_expect(&format!("unexpected \"{c}\""), Expect::Style),
            };
        }
        Ok(true)
    }

    /// Length of a row-ending separator at the cursor: `\\` (2) or `\cr` (3).
    pub(super) fn row_end_len(&self) -> Option<usize> {
        if self.peek() == Some('\\') && self.peek_at(1) == Some('\\') {
            Some(2)
        } else if self.at_word("cr") {
            Some(3)
        } else {
            None
        }
    }

    /// Reports whether the list that ends at `stop` ends at the cursor, or
    /// an infix fraction command comes.
    fn at_list_end(&self, stop: Stop) -> bool {
        let row_end = self.row_end_len().is_some();
        match self.peek() {
            None | Some('}' | '&') => true,
            Some(']') => stop == Stop::Bracket,
            Some('$') => stop == Stop::Dollar,
            Some('\\') => {
                self.infix().is_some()
                    || (stop == Stop::Cell && (row_end || self.at_word("end")))
                    || (stop == Stop::Right && (self.at_word("right") || self.at_word("middle")))
                    || (stop == Stop::MathClose && self.peek_at(1) == Some(')'))
                    || (stop == Stop::Bars && self.at_word("rVert"))
            }
            Some(_) => false,
        }
    }

    /// The infix fraction command at the cursor.
    fn infix(&self) -> Option<&'static Infix> {
        INFIX.iter().find(|infix| self.at_word(infix.name))
    }

    fn list(&mut self, stop: Stop) -> Parsed<Vec<Exp>> {
        self.enter()?;
        let mut items = Vec::new();
        let mut over = None;
        loop {
            let starts_with_space = self.peek().is_some_and(is_tex_space);
            self.skip_space();
            match self.peek() {
                None if matches!(stop, Stop::End | Stop::Right) => break,
                None => {
                    let start = items.is_empty() && over.is_none();
                    return self.list_eof(stop, start, starts_with_space);
                }
                Some('}') if stop == Stop::Brace => {
                    self.pos += 1;
                    break;
                }
                Some(']') if stop == Stop::Bracket => {
                    self.pos += 1;
                    break;
                }
                Some('$') if stop == Stop::Dollar => {
                    self.pos += 1;
                    break;
                }
                Some('&') if stop == Stop::Cell => break,
                Some(c @ ('}' | '&' | '$' | '#' | '"')) => {
                    let start = items.is_empty() && over.is_none();
                    return self.list_stray(stop, start, c);
                }
                Some('\\') => {
                    if stop == Stop::Cell && (self.row_end_len().is_some() || self.at_word("end")) {
                        break;
                    }
                    if stop == Stop::Right && self.at_word("right") {
                        break;
                    }
                    if stop == Stop::Bars && self.at_word("rVert") {
                        self.pos += 6;
                        break;
                    }
                    if stop == Stop::MathClose && self.peek_at(1) == Some(')') {
                        self.pos += 2;
                        break;
                    }
                    if stop == Stop::Cell && self.at_word("hline") {
                        self.pos += 6;
                    } else if stop == Stop::Right && self.at_word("middle") {
                        items.push(self.middle()?);
                    } else if self.style_switch(stop)? {
                        continue;
                    } else if let Some(infix) = self.infix() {
                        if over.is_some() {
                            return self.fail("unexpected control sequence");
                        }
                        self.pos += infix.name.len() + 1;
                        over = Some((std::mem::take(&mut items), infix));
                    } else {
                        items.push(self.scripted()?);
                    }
                }
                Some(_) => items.push(self.scripted()?),
            }
        }
        self.depth -= 1;
        Ok(finish_list(items, over))
    }

    /// The error at the end of the input inside a list.
    fn list_eof<T>(&self, stop: Stop, start: bool, starts_with_space: bool) -> Parsed<T> {
        let expect = match stop {
            Stop::Brace if start && starts_with_space => Expect::BraceStartSpaced,
            Stop::Brace if start => Expect::BraceStartPlain,
            Stop::Brace => Expect::BraceAfter,
            Stop::Bracket => Expect::Bracket,
            Stop::Cell => Expect::Cell,
            _ => return self.fail("unexpected eof"),
        };
        self.fail_expect("unexpected eof", expect)
    }

    /// The error of a character `c` that cannot stand in a list.
    fn list_stray<T>(&self, stop: Stop, start: bool, c: char) -> Parsed<T> {
        match stop {
            Stop::End if start => self.fail_expect(&format!("unexpected '{c}'"), Expect::EndStart),
            Stop::End => self.fail_expect(&format!("unexpected '{c}'"), Expect::EndAfter),
            Stop::Dollar => self.fail_expect(&format!("unexpected \"{c}\""), Expect::Dollar),
            Stop::Brace if !start && c == '$' => {
                let expect = if self.in_operator_name {
                    Expect::BraceAfterInOperatorName
                } else {
                    Expect::BraceAfter
                };
                self.fail_expect("unexpected \"$\"", expect)
            }
            _ => self.unexpected(),
        }
    }

    /// A `\middle` delimiter, after the backslash.
    fn middle(&mut self) -> Parsed<Exp> {
        self.pos += 7;
        let after = self.pos;
        let delimiter = match self.delimiter(false)? {
            Delimiter::Missing => {
                self.pos = after;
                return self.unknown("middle");
            }
            Delimiter::Invisible => Text::default(),
            Delimiter::Visible(text) => text,
        };
        Ok(Exp::Middle(delimiter))
    }

    fn scripted(&mut self) -> Parsed<Exp> {
        self.enter()?;
        let base = if matches!(self.peek(), Some('^' | '_')) {
            self.scripts_on(sym(Class::Ord, ""))?
        } else {
            self.atom()?
        };
        let result = self.scripts_on(base);
        self.depth -= 1;
        result
    }

    fn scripts_on(&mut self, base: Exp) -> Parsed<Exp> {
        let mut limits = None;
        self.skip_space();
        if self.peek() == Some('\\') && (self.at_word("limits") || self.at_word("nolimits")) {
            let on = self.at_word("limits");
            self.pos += if on { 7 } else { 9 };
            limits = Some(on);
            self.skip_space();
        }
        let Some(marker) = self.script_marker() else {
            return Ok(base);
        };
        let arg = self.read_script(marker)?;
        self.skip_space();
        let other = self.other_script(marker.side())?;
        Ok(marker.side().apply(base, arg, other, limits))
    }

    fn script_marker(&self) -> Option<ScriptMarker> {
        match self.peek()? {
            '^' => Some(ScriptMarker::Argument(ScriptSide::Sup)),
            '_' => Some(ScriptMarker::Argument(ScriptSide::Sub)),
            '\'' => Some(ScriptMarker::Prime),
            _ => None,
        }
    }

    fn read_script(&mut self, marker: ScriptMarker) -> Parsed<Exp> {
        match marker {
            ScriptMarker::Argument(_) => {
                self.pos += 1;
                self.script_argument()
            }
            ScriptMarker::Prime => Ok(self.prime_marks()),
        }
    }

    /// The prime marks at the cursor, as the superscript that they make.
    fn prime_marks(&mut self) -> Exp {
        let start = self.pos;
        while self.peek() == Some('\'') {
            self.pos += 1;
        }
        Exp::Sym(Class::Op, primes(self.pos - start))
    }

    /// A script takes one argument. Braces keep a sequence of tokens together.
    /// A style command is not an argument: the oracle reports it after the
    /// white space that follows it.
    fn script_argument(&mut self) -> Parsed<Exp> {
        self.skip_space();
        if let Some(len) = self.style_command() {
            let name: String = self
                .chars
                .get(self.pos + 1..self.pos + len)
                .unwrap_or_default()
                .iter()
                .collect();
            self.pos += len;
            self.skip_space();
            return self.fail_expect(
                &format!("unexpected control sequence \\{name}"),
                Expect::Space,
            );
        }
        match self.peek() {
            None => self.fail_expect("unexpected eof", Expect::Script),
            Some('^' | '_') => {
                self.enter()?;
                let result = self.scripts_on(sym(Class::Ord, ""));
                self.depth -= 1;
                result
            }
            _ => self.expression(),
        }
    }

    fn other_script(&mut self, side: ScriptSide) -> Parsed<Option<Exp>> {
        self.script_marker()
            .filter(|m| m.side() != side)
            .map(|marker| self.read_script(marker))
            .transpose()
    }

    /// One argument of a command: a group, one digit, one character or one
    /// control sequence that takes no argument.
    fn argument(&mut self) -> Parsed<Exp> {
        self.argument_with(false)
    }

    /// An argument of a command. Only `\sqrt` with no index and `\mathop`
    /// take a text command (`text_command`) as their argument.
    fn argument_with(&mut self, text_command: bool) -> Parsed<Exp> {
        self.skip_space();
        let start = self.pos;
        if self.peek().is_none() {
            // Right after a command name the oracle names the command.
            let letters = self.chars[..start]
                .iter()
                .rev()
                .take_while(|c| c.is_alphabetic())
                .count();
            let name_start = start - letters;
            let found =
                if letters > 0 && name_start > 0 && self.chars.get(name_start - 1) == Some(&'\\') {
                    let name: String = self.chars[name_start..start].iter().collect();
                    format!("unexpected control sequence \\{name}")
                } else {
                    "unexpected eof".to_string()
                };
            return self.fail_expect(&found, Expect::Argument);
        }
        let exp = self.expression()?;
        if self.chars.get(start) == Some(&'\\') {
            if !text_command && matches!(exp, Exp::Sym(Class::Text, _) | Exp::PaddedText(_)) {
                return self.refuse_text_argument(start);
            }
            let mut end = start + 1;
            while self.chars.get(end).is_some_and(|c| c.is_alphabetic()) {
                end += 1;
            }
            if end > start + 1 && self.pos != end {
                let name: String = self
                    .chars
                    .get(start + 1..end)
                    .unwrap_or_default()
                    .iter()
                    .collect();
                self.pos = end;
                return self.unknown(&name);
            }
        }
        Ok(exp)
    }

    /// The oracle refuses a text command as an argument here. Its message
    /// names the character after the command name and its white space.
    fn refuse_text_argument<T>(&mut self, start: usize) -> Parsed<T> {
        self.pos = start + 1;
        self.control_name()?;
        self.skip_plain_space();
        let found = self.peek().map_or_else(
            || "unexpected eof".to_string(),
            |c| format!("unexpected {}", quoted(c)),
        );
        self.fail_expect(&found, Expect::Space)
    }

    /// A group, one digit or one atom with its own arguments.
    fn expression(&mut self) -> Parsed<Exp> {
        self.skip_space();
        match self.peek() {
            None => self.fail("unexpected eof"),
            Some('{') => {
                self.pos += 1;
                Ok(single(self.list(Stop::Brace)?))
            }
            Some('^' | '_' | '}' | '&') => self.unexpected(),
            Some(c) if c.is_ascii_digit() => {
                self.pos += 1;
                Ok(Exp::Num(char_text(c)))
            }
            // One argument is one character: `.5` is a point and a digit.
            Some('.') => {
                self.pos += 1;
                Ok(sym(Class::Ord, "."))
            }
            Some(_) => self.atom(),
        }
    }

    /// The text of a group in braces, without parsing.
    fn raw_group(&mut self) -> Parsed<Text> {
        self.skip_plain_space();
        if self.peek() != Some('{') {
            return self.unexpected();
        }
        self.pos += 1;
        let mut level = 0usize;
        let start = self.pos;
        loop {
            match self.peek() {
                None => return self.fail("unexpected eof"),
                Some('}') if level == 0 => {
                    let text = self.text(start);
                    self.pos += 1;
                    return Ok(text);
                }
                Some(c) => {
                    if c == '{' {
                        level += 1;
                    } else if c == '}' {
                        level -= 1;
                    } else if c == '\\' {
                        self.pos += 1;
                    }
                    self.pos += 1;
                }
            }
        }
    }

    /// Skips a flat `{...}` group up to the first `}` without tracking nested
    /// braces or backslash escapes, matching Pandoc/texmath `\label`, `\tag`,
    /// and `\tag*`.
    fn skip_flat_group(&mut self, allow_leading_space: bool) -> bool {
        let saved = self.pos;
        if allow_leading_space {
            self.skip_plain_space();
        }
        if self.peek() != Some('{') {
            self.pos = saved;
            return false;
        }
        self.pos += 1;
        while let Some(c) = self.peek() {
            self.pos += 1;
            if c == '}' {
                return true;
            }
        }
        self.pos = saved;
        false
    }

    fn skip_plain_space(&mut self) {
        while self.peek().is_some_and(is_tex_space) {
            self.pos += 1;
        }
    }

    fn number(&mut self) -> Exp {
        let start = self.pos;
        while self.peek().is_some_and(|c| c.is_ascii_digit()) {
            self.pos += 1;
        }
        if self.peek() == Some('.') && self.peek_at(1).is_some_and(|c| c.is_ascii_digit()) {
            self.pos += 1;
            while self.peek().is_some_and(|c| c.is_ascii_digit()) {
                self.pos += 1;
            }
        }
        Exp::Num(self.text(start))
    }

    /// The name of the control sequence after its backslash.
    fn control_name(&mut self) -> Parsed<Text> {
        let start = self.pos;
        match self.peek() {
            None => self.fail("unexpected eof"),
            // The oracle reads a letter of any script as part of a control word.
            Some(c) if c.is_alphabetic() => {
                while self.peek().is_some_and(char::is_alphabetic) {
                    self.pos += 1;
                }
                Ok(self.text(start))
            }
            Some(c) => {
                self.pos += 1;
                Ok(char_text(c))
            }
        }
    }

    /// The failure for a control sequence that the oracle does not know. The
    /// oracle reports it after the white space that follows the name.
    fn unknown<T>(&mut self, name: &str) -> Parsed<T> {
        self.skip_plain_space();
        self.fail_expect(
            &format!("unexpected control sequence \\{name}"),
            Expect::Space,
        )
    }

    /// A command after its backslash.
    fn command(&mut self) -> Parsed<Exp> {
        let name = self.control_name()?;
        let after_name = self.pos;
        if self.depth + COMMAND_LEVELS > self.max_depth {
            return self.fail("maximum nesting depth exceeded");
        }
        self.depth += COMMAND_LEVELS;
        let result = self.known_command(&name);
        self.depth -= COMMAND_LEVELS;
        match result {
            Ok(Some(exp)) => Ok(exp),
            Ok(None) => {
                self.pos = after_name;
                self.unknown(&name)
            }
            Err(failure) => Err(failure),
        }
    }
}

/// The items of a list, with the fraction of an infix command such as
/// `\over` when the list has one.
fn finish_list(mut items: Vec<Exp>, over: Option<(Vec<Exp>, &'static Infix)>) -> Vec<Exp> {
    let Some((num, infix)) = over else {
        // A list of one group is the list of the group.
        return match items.pop() {
            Some(Exp::Group(inner)) if items.is_empty() => inner,
            Some(other) => {
                items.push(other);
                items
            }
            None => items,
        };
    };
    let frac = Exp::Frac {
        num: Box::new(single(num)),
        den: Box::new(single(items)),
        line: infix.line,
    };
    vec![match infix.fence {
        None => frac,
        Some((open, close)) => Exp::Fenced {
            open: Some(Text::const_new(open)),
            body: vec![frac],
            close: Some(Text::const_new(close)),
        },
    }]
}

/// The class of a character that is not ASCII. `None`: the crate has no
/// oracle result for the character.
fn char_class(c: char) -> Option<Class> {
    match crate::symbols::char_class(c) {
        Some(class) => Some(class),
        None if c.is_alphabetic() => Some(Class::Ident),
        None if c.is_numeric() => Some(Class::Ord),
        None => None,
    }
}

/// The expression for a list: the item itself when the list has one item.
pub(crate) fn single(mut items: Vec<Exp>) -> Exp {
    if items.len() == 1
        && let Some(exp) = items.pop()
    {
        return exp;
    }
    Exp::Group(items)
}

/// The argument of a class command as one symbol of `class`: a symbol, or
/// text with its edge spaces and its style. `None`: the argument keeps its
/// own items.
fn classed(class: Class, arg: &Exp) -> Option<Exp> {
    match arg {
        Exp::Sym(old, text) if !matches!(old, Class::Func | Class::FuncLimits) => {
            Some(Exp::Sym(class, text.clone()))
        }
        Exp::Text(None, text) => Some(Exp::Sym(class, text.clone())),
        Exp::Text(Some(style), text) => {
            Some(Exp::Styled(style, vec![Exp::Sym(class, text.clone())]))
        }
        Exp::PaddedText(items) => items.iter().find_map(|item| match item {
            Exp::Text(..) => classed(class, item),
            _ => None,
        }),
        _ => None,
    }
}

fn flatten(exp: Exp) -> Vec<Exp> {
    match exp {
        Exp::Group(items) => items,
        other => vec![other],
    }
}

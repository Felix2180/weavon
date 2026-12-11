use weavon_ast::Text;

use super::failure::{Expect, Parsed};
use super::groups::paired_bars;
use super::text::padded_text;
use super::text_commands::text_command;
use super::{LIMIT_FUNCS, Parser, Stop, char_class, char_text, classed, flatten, primes, single};
use crate::symbols::negation;
use crate::tree::{Aligns, Alphabet, Class, Exp, Mark, Space, Wrap};

const fn space(width: &'static str, text: &'static str) -> Space {
    Space { width, text }
}

pub(super) const THIN: Space = space("0.167em", "\u{2006}");
pub(super) const MEDIUM: Space = space("0.222em", "\u{a0}");
pub(super) const THICK: Space = space("0.278em", "\u{2005}");
pub(super) const NEGATIVE: Space = space("-0.167em", "\u{200a}");
/// The space that the oracle puts next to text with a space at its edge.
pub(super) const TEXT_EDGE: Space = space("0.333em", "");

fn lookup_space(name: &str) -> Option<Space> {
    Some(match name {
        "\n" | " " | ":" | ">" => MEDIUM,
        "!" | "negthinspace" => NEGATIVE,
        "," | "thinspace" => THIN,
        ";" | "thickspace" => THICK,
        "negmedspace" => space("-0.222em", "\u{200a}"),
        "negthickspace" => space("-0.278em", "\u{200a}"),
        "enspace" => space("0.5em", "\u{2000}"),
        "qquad" => space("2.0em", "\u{200a}\u{2001}\u{2001}"),
        "quad" => space("1.0em", "\u{200a}\u{2001}"),
        _ => return None,
    })
}

/// Packed accent table: `name|mathml|inline|u` (empty inline = None, `1` = under).
const ACCENTS_PACKED: &str = "\
acute|\u{301}|\u{301}|0\n\
bar|\u{203e}|\u{304}|0\n\
breve|\u{306}|\u{306}|0\n\
check|\u{30c}|\u{30c}|0\n\
Dot|\u{307}|\u{307}|0\n\
Vec|\u{2192}|\u{20d7}|0\n\
ddddot|\u{20dc}||0\n\
dddot|\u{20db}||0\n\
ddot|\u{308}||0\n\
dot|\u{307}|\u{307}|0\n\
grave|\u{300}|\u{300}|0\n\
hat|\u{302}|\u{302}|0\n\
mathring|\u{30a}|\u{30a}|0\n\
overbrace|\u{23de}||0\n\
overleftarrow|\u{20d6}|\u{20d6}|0\n\
overleftrightarrow|\u{20e1}||0\n\
overbracket|\u{23b4}||0\n\
overline|\u{af}||0\n\
overparen|\u{23dc}||0\n\
overrightarrow|\u{2192}|\u{20d7}|0\n\
tilde|\u{303}|\u{303}|0\n\
underbrace|\u{23df}||1\n\
underbracket|\u{23b5}||1\n\
underleftarrow|\u{20ee}||0\n\
underline|_||1\n\
underparen|\u{23dd}||1\n\
underrightarrow|\u{20ef}||0\n\
utilde|\u{330}||0\n\
vec|\u{2192}|\u{20d7}|0\n\
widehat|\u{302}|\u{302}|0\n\
widetilde|\u{303}|\u{303}|0";

fn lookup_accent(name: &str) -> Option<Mark> {
    for line in ACCENTS_PACKED.lines() {
        let (k, rest) = line.split_once('|')?;
        if k == name {
            let (mathml, rest) = rest.split_once('|')?;
            let (inline, under) = rest.split_once('|')?;
            return Some(Mark {
                mathml,
                inline: (!inline.is_empty()).then_some(inline),
                under: under == "1",
            });
        }
    }
    None
}

const fn alphabet(
    ident: &'static str,
    other: &'static str,
    wrap: Wrap,
    inline_chars: bool,
) -> Alphabet {
    Alphabet {
        ident,
        other,
        wrap,
        inline_chars,
        upright_bold: false,
    }
}

pub(super) const NORMAL: Alphabet = alphabet("normal", "normal", Wrap::Plain, false);
const BOLD: Alphabet = alphabet("bold-italic", "bold", Wrap::Strong, false);
const UPRIGHT_BOLD: Alphabet = Alphabet {
    upright_bold: true,
    ..BOLD
};
const DOUBLE_STRUCK: Alphabet = alphabet("double-struck", "double-struck", Wrap::Plain, true);
const SCRIPT: Alphabet = alphabet("script", "script", Wrap::Plain, true);

static ALPHABET_POOL: [Alphabet; 13] = [
    NORMAL,                                                                // 0
    BOLD,                                                                  // 1
    UPRIGHT_BOLD,                                                          // 2
    DOUBLE_STRUCK,                                                         // 3
    SCRIPT,                                                                // 4
    alphabet("bold-script", "bold-script", Wrap::Strong, true),            // 5
    alphabet("bold-fraktur", "bold-fraktur", Wrap::Strong, true),          // 6
    alphabet("bold-italic", "bold-italic", Wrap::StrongEmph, false),       // 7
    alphabet("fraktur", "fraktur", Wrap::Plain, true),                     // 8
    alphabet("italic", "italic", Wrap::Emph, false),                       // 9
    alphabet("sans-serif", "sans-serif", Wrap::Plain, false),              // 10
    alphabet("sans-serif-italic", "sans-serif-italic", Wrap::Emph, false), // 11
    alphabet("monospace", "monospace", Wrap::Code, false),                 // 12
];

const ALPHABETS_PACKED: &str = "bm=1 boldsymbol=1 mathbb=3 mathbf=2 mathbfcal=5 mathbffrak=6 mathbfit=7 mathcal=4 mathds=3 mathfrak=8 mathit=9 mathrm=0 mathscr=4 mathsf=10 mathsfit=11 mathtt=12 mathup=0 pmb=1";

pub(super) fn lookup_alphabet(name: &str) -> Option<&'static Alphabet> {
    for entry in ALPHABETS_PACKED.split(' ') {
        if let Some((k, idx)) = entry.split_once('=')
            && k == name
        {
            return idx.parse::<usize>().ok().and_then(|i| ALPHABET_POOL.get(i));
        }
    }
    None
}

fn lookup_text_style(name: &str) -> Option<&'static Alphabet> {
    let idx = match name {
        "textbf" => 1,
        "textit" => 9,
        "textsf" => 10,
        "texttt" => 12,
        _ => return None,
    };
    ALPHABET_POOL.get(idx)
}

/// The size commands: the name without `l` or `r` at its end, and the size.
pub(super) fn lookup_size(name: &str) -> Option<&'static str> {
    Some(match name {
        "Big" => "180%",
        "Bigg" => "300%",
        "big" => "120%",
        "bigg" => "240%",
        _ => return None,
    })
}

/// The class and the text of the delimiter command `name`, when the sorted
/// list `accepted` holds it.
pub(super) fn delimiter_command(
    name: &str,
    is_accepted: fn(&str) -> bool,
) -> Option<(Class, &'static str)> {
    match name {
        "{" => Some((Class::Open, "{")),
        "}" => Some((Class::Close, "}")),
        "|" => Some((Class::Close, "\u{2225}")),
        _ => is_accepted(name).then(|| symbol(name)).flatten(),
    }
}

pub(super) fn symbol(name: &str) -> Option<(Class, &'static str)> {
    let (class, text) = crate::symbols::symbol(name)?;
    let class = match class {
        Class::Func if LIMIT_FUNCS.contains(&name) => Class::FuncLimits,
        other => other,
    };
    Some((class, text))
}

pub(super) fn symbol_text_command(name: &str) -> bool {
    match symbol(name) {
        Some((class, _)) if class != Class::Text => false,
        _ => text_command(name).is_some(),
    }
}

#[inline(never)]
pub(super) fn sym(class: Class, text: &str) -> Exp {
    Exp::Sym(class, crate::text_new(text))
}

/// The handler of one command or of a family of commands.
type Handler = fn(&mut Parser, &str) -> Parsed<Option<Exp>>;

impl Parser {
    pub(super) fn atom(&mut self) -> Parsed<Exp> {
        let Some(c) = self.peek() else {
            return self.fail("unexpected eof");
        };
        if c.is_ascii_digit() || (c == '.' && self.peek_at(1).is_some_and(|d| d.is_ascii_digit())) {
            return Ok(self.number());
        }
        if c == '\'' {
            let start = self.pos;
            while self.pos - start < 4 && self.peek() == Some('\'') {
                self.pos += 1;
            }
            return Ok(Exp::Sym(Class::Ord, primes(self.pos - start)));
        }
        self.pos += 1;
        let exp = match c {
            '{' => single(self.list(Stop::Brace)?),
            '\\' => return self.command(),
            '~' => Exp::Space(MEDIUM),
            '+' => sym(Class::Bin, "+"),
            '-' => sym(Class::Bin, "\u{2212}"),
            '*' => sym(Class::Bin, "*"),
            ':' if self.peek() == Some('=') => {
                self.pos += 1;
                sym(Class::Rel, ":=")
            }
            '=' | '<' | '>' | ':' => Exp::Sym(Class::Rel, char_text(c)),
            ',' | ';' => Exp::Sym(Class::Punct, char_text(c)),
            '(' | '[' | '|' => Exp::Sym(Class::Open, char_text(c)),
            ')' | ']' => Exp::Sym(Class::Close, char_text(c)),
            '.' | '/' | '!' | '?' | '@' => Exp::Sym(Class::Ord, char_text(c)),
            '`' => Exp::Text(None, Text::const_new("\u{2018}")),
            c if !c.is_ascii() => match char_class(c) {
                Some(class) => Exp::Sym(class, char_text(c)),
                None => {
                    self.pos -= 1;
                    return self.fail(format!("the character '{c}' has no conversion"));
                }
            },
            c if c.is_ascii_alphabetic() => Exp::Sym(Class::Ident, char_text(c)),
            _ => {
                self.pos -= 1;
                return self.unexpected();
            }
        };
        Ok(exp)
    }

    /// The expression of the command `name`. `None`: the oracle does not
    /// know the command.
    ///
    /// Each command has its own handler function. The frame of this function
    /// stays small, and a deep formula has one frame of it for each nested
    /// command.
    pub(super) fn known_command(&mut self, name: &str) -> Parsed<Option<Exp>> {
        let handler: Handler = if lookup_space(name).is_some() {
            Parser::space_command
        } else if lookup_accent(name).is_some() {
            Parser::accent_command
        } else if lookup_alphabet(name).is_some() {
            Parser::alphabet_command
        } else if self.size(name).is_some() {
            Parser::sized_command
        } else {
            match name {
                "{" | "}" | "|" | "$" | "%" | "#" | "&" | "_" | "^" => Parser::escaped_command,
                "ensuremath" => Parser::ensuremath_command,
                "frac" | "dfrac" | "tfrac" | "binom" => Parser::fraction_command,
                "genfrac" => Parser::genfrac_command,
                "sqrt" | "surd" => Parser::root_command,
                "left" => Parser::left_command,
                "text" | "mbox" | "textrm" | "textbf" | "textit" | "textsf" | "texttt" => {
                    Parser::text_style_command
                }
                "operatorname" => Parser::operatorname_command,
                "mathop" => Parser::mathop_command,
                "lVert" => Parser::bars_command,
                "end" => Parser::end_command,
                "mathbin" | "mathrel" | "mathord" | "mathpunct" | "mathopen" | "mathclose" => {
                    Parser::class_name_command
                }
                "displaystyle" | "textstyle" | "scriptstyle" | "scriptscriptstyle" => {
                    Parser::style_command_argument
                }
                "color" => Parser::color_command,
                "boxed" | "cancel" | "bcancel" | "xcancel" | "phantom" => Parser::enclose_command,
                "stackrel" | "overset" | "underset" => Parser::stack_command,
                "xrightarrow" | "xleftarrow" => Parser::arrow_command,
                "substack" => Parser::substack_command,
                "bmod" | "mod" | "pmod" | "pod" => Parser::modulo_command,
                "not" => Parser::not_command,
                "begin" => Parser::begin_command,
                _ => Parser::symbol_command,
            }
        };
        handler(self, name)
    }

    fn space_command(&mut self, name: &str) -> Parsed<Option<Exp>> {
        Ok(lookup_space(name).map(Exp::Space))
    }

    fn accent_command(&mut self, name: &str) -> Parsed<Option<Exp>> {
        let Some(mark) = lookup_accent(name) else {
            return Ok(None);
        };
        let body = Box::new(self.argument()?);
        Ok(Some(Exp::Accent { body, mark }))
    }

    fn alphabet_command(&mut self, name: &str) -> Parsed<Option<Exp>> {
        let Some(alphabet) = lookup_alphabet(name) else {
            return Ok(None);
        };
        let arg = self.argument()?;
        Ok(Some(Exp::Styled(alphabet, flatten(arg))))
    }

    fn sized_command(&mut self, name: &str) -> Parsed<Option<Exp>> {
        match self.size(name) {
            Some(percent) => self.sized(percent),
            None => Ok(None),
        }
    }

    fn escaped_command(&mut self, name: &str) -> Parsed<Option<Exp>> {
        Ok(Some(match name {
            "{" => sym(Class::Open, "{"),
            "}" => sym(Class::Close, "}"),
            "|" => sym(Class::Close, "\u{2225}"),
            _ => sym(Class::Ord, name),
        }))
    }

    fn ensuremath_command(&mut self, _name: &str) -> Parsed<Option<Exp>> {
        self.skip_space();
        if self.peek() != Some('{') {
            return self.fail(
                r#"unexpected control sequence \ensuremath
  expecting "%", "\\label", "\\tag", "\\nonumber", whitespace, "\\allowbreak" or "{""#,
            );
        }
        Ok(Some(self.expression()?))
    }

    fn fraction_command(&mut self, name: &str) -> Parsed<Option<Exp>> {
        Ok(Some(match name {
            "dfrac" => Exp::Display(true, Box::new(self.fraction(true)?)),
            "tfrac" => Exp::Display(false, Box::new(self.fraction(true)?)),
            "binom" => Exp::Fenced {
                open: Some(crate::text_new("(")),
                body: vec![self.fraction(false)?],
                close: Some(crate::text_new(")")),
            },
            _ => self.fraction(true)?,
        }))
    }

    fn genfrac_command(&mut self, _name: &str) -> Parsed<Option<Exp>> {
        Ok(Some(self.genfrac()?))
    }

    fn root_command(&mut self, name: &str) -> Parsed<Option<Exp>> {
        if name == "surd" {
            return Ok(Some(Exp::Sqrt(Box::new(self.argument()?))));
        }
        self.skip_space();
        Ok(Some(if self.peek() == Some('[') {
            self.pos += 1;
            let index = self.list(Stop::Bracket)?;
            let body = self.argument()?;
            Exp::Root(Box::new(body), Box::new(single(index)))
        } else if self.peek().is_none() {
            sym(Class::Op, "\u{221a}")
        } else {
            Exp::Sqrt(Box::new(self.argument_with(true)?))
        }))
    }

    fn left_command(&mut self, _name: &str) -> Parsed<Option<Exp>> {
        match self.fenced()? {
            Some(exp) => Ok(Some(exp)),
            None => self.fail_expect("unexpected control sequence \\left", Expect::Delimiter),
        }
    }

    fn text_style_command(&mut self, name: &str) -> Parsed<Option<Exp>> {
        let style = match name {
            "text" | "mbox" | "textrm" => None,
            _ => lookup_text_style(name),
        };
        Ok(Some(self.text_command(style)?))
    }

    fn operatorname_command(&mut self, _name: &str) -> Parsed<Option<Exp>> {
        let limits = self.peek() == Some('*');
        if limits {
            self.pos += 1;
        }
        let class = if limits {
            Class::FuncLimits
        } else {
            Class::Func
        };
        Ok(Some(self.operator(class, true)?))
    }

    fn mathop_command(&mut self, _name: &str) -> Parsed<Option<Exp>> {
        let (start, depth) = (self.pos, self.depth);
        let arg = self.argument_with(true);
        let end = self.pos;
        if let Some(exp) = arg.as_ref().ok().and_then(|arg| classed(Class::Op, arg)) {
            return Ok(Some(exp));
        }
        (self.pos, self.depth) = (start, depth);
        match self.operator(Class::Func, false) {
            Ok(exp) => Ok(Some(exp)),
            Err(failure) => match arg {
                // `\mathop` takes any math list. An enclosed base such as
                // `\boxed{x}` still becomes an operator atom and keeps its
                // scripts. A nested `$` stays an error, as the oracle
                // reports it.
                Ok(arg @ Exp::Enclose(..)) if !self.chars[start..end].contains(&'$') => {
                    (self.pos, self.depth) = (end, depth);
                    Ok(Some(Exp::Limits(Box::new(arg))))
                }
                Ok(_) => Err(failure),
                Err(arg_failure) => Err(arg_failure),
            },
        }
    }

    fn bars_command(&mut self, name: &str) -> Parsed<Option<Exp>> {
        let place = self.pos - 6;
        let paired = self
            .paired_bars
            .get_or_insert_with(|| paired_bars(&self.chars))
            .binary_search(&place)
            .is_ok();
        if !paired {
            return Ok(symbol(name).map(|(class, text)| sym(class, text)));
        }
        let body = self.list(Stop::Bars)?;
        Ok(Some(Exp::Fenced {
            open: Some(crate::text_new("\u{2016}")),
            body,
            close: Some(crate::text_new("\u{2016}")),
        }))
    }

    fn end_command(&mut self, name: &str) -> Parsed<Option<Exp>> {
        if self.peek() == Some('{') {
            return self.fail_expect("unexpected \"{\"", Expect::Space);
        }
        self.symbol_command(name)
    }

    fn class_name_command(&mut self, name: &str) -> Parsed<Option<Exp>> {
        Ok(Some(self.class_command(name)?))
    }

    fn style_command_argument(&mut self, _name: &str) -> Parsed<Option<Exp>> {
        Ok(Some(self.expression()?))
    }

    fn color_command(&mut self, _name: &str) -> Parsed<Option<Exp>> {
        self.skip_plain_space();
        if self.peek() != Some('{') {
            return Ok(None);
        }
        self.argument()?;
        Ok(Some(self.argument()?))
    }

    fn enclose_command(&mut self, name: &str) -> Parsed<Option<Exp>> {
        let body = Box::new(self.argument()?);
        Ok(Some(match name {
            "phantom" => Exp::Phantom(body),
            "boxed" => Exp::Enclose("box", body),
            "cancel" => Exp::Enclose("updiagonalstrike", body),
            "bcancel" => Exp::Enclose("downdiagonalstrike", body),
            _ => Exp::Enclose("updiagonalstrike downdiagonalstrike", body),
        }))
    }

    fn stack_command(&mut self, name: &str) -> Parsed<Option<Exp>> {
        let script = Some(Box::new(self.argument()?));
        let base = Box::new(self.argument()?);
        let (under, over) = if name == "underset" {
            (script, None)
        } else {
            (None, script)
        };
        Ok(Some(Exp::Stack { base, under, over }))
    }

    fn arrow_command(&mut self, name: &str) -> Parsed<Option<Exp>> {
        let arrow = if name == "xrightarrow" {
            "\u{2192}"
        } else {
            "\u{2190}"
        };
        self.skip_space();
        let mut under = None;
        if self.peek() == Some('[') {
            self.pos += 1;
            under = Some(Box::new(single(self.list(Stop::Bracket)?)));
        }
        let over = Some(Box::new(self.argument()?));
        Ok(Some(Exp::Stack {
            base: Box::new(sym(Class::Op, arrow)),
            under,
            over,
        }))
    }

    fn substack_command(&mut self, _name: &str) -> Parsed<Option<Exp>> {
        self.skip_space();
        if self.peek() != Some('{') {
            return self.unexpected();
        }
        self.pos += 1;
        let rows = self.rows(Stop::Brace, true)?;
        Ok(Some(Exp::Table {
            aligns: Aligns::All("center"),
            rows,
            cells_in_mrow: true,
        }))
    }

    fn modulo_command(&mut self, name: &str) -> Parsed<Option<Exp>> {
        Ok(Some(self.modulo(name)?))
    }

    fn not_command(&mut self, _name: &str) -> Parsed<Option<Exp>> {
        self.negation()
    }

    fn begin_command(&mut self, _name: &str) -> Parsed<Option<Exp>> {
        self.begin()
    }

    fn symbol_command(&mut self, name: &str) -> Parsed<Option<Exp>> {
        if let Some((class, text)) = symbol(name).filter(|(class, _)| *class != Class::Text) {
            return Ok(Some(sym(class, text)));
        }
        let Some(command) = text_command(name) else {
            return Ok(None);
        };
        let text = self.math_text_command(name, command)?;
        Ok(Some(if text.as_str() == " " {
            padded_text(None, text)
        } else {
            Exp::Sym(Class::Text, text)
        }))
    }

    fn fraction(&mut self, line: bool) -> Parsed<Exp> {
        let num = Box::new(self.argument()?);
        let den = Box::new(self.argument()?);
        Ok(Exp::Frac { num, den, line })
    }

    /// `\genfrac{open}{close}{thickness}{style}{num}{den}`.
    fn genfrac(&mut self) -> Parsed<Exp> {
        let open = self.raw_group()?;
        let close = self.raw_group()?;
        let thickness = self.raw_group()?;
        let style = self.raw_group()?;
        let known = [&open, &close]
            .iter()
            .all(|d| matches!(d.as_str(), "" | "(" | ")" | "[" | "]" | "|" | "."));
        if !known
            || !matches!(thickness.as_str(), "" | "0pt" | "1pt" | "2pt")
            || !matches!(style.as_str(), "" | "0" | "1" | "2" | "3")
        {
            return self.fail("this form of \\genfrac has no conversion");
        }
        let mut frac = self.fraction(thickness != "0pt")?;
        if style == "0" {
            frac = Exp::Display(true, Box::new(frac));
        }
        Ok(Exp::Fenced {
            open: Some(open).filter(|d| !d.is_empty()),
            body: vec![frac],
            close: Some(close).filter(|d| !d.is_empty()),
        })
    }

    /// `\mathbin` and the other commands that set the class of their
    /// argument.
    fn class_command(&mut self, name: &str) -> Parsed<Exp> {
        let class = match name {
            "mathbin" => Class::Bin,
            "mathrel" => Class::Rel,
            "mathpunct" => Class::Punct,
            "mathopen" => Class::Open,
            "mathclose" => Class::Close,
            _ => Class::Ord,
        };
        let arg = self.argument()?;
        if let Some(exp) = classed(class, &arg) {
            return Ok(exp);
        }
        match arg {
            Exp::Num(_) | Exp::Sym(..) | Exp::Group(_) | Exp::Styled(..) => Ok(arg),
            _ => self.fail("this argument of a class command has no conversion"),
        }
    }

    /// `\bmod`, `\mod`, `\pmod` and `\pod` with their argument.
    fn modulo(&mut self, name: &str) -> Parsed<Exp> {
        self.skip_space();
        if self.peek().is_none() {
            return self.fail_expect(
                &format!("unexpected control sequence \\{name}"),
                Expect::Modulo,
            );
        }
        let arg = self.argument()?;
        let wide = space("0.444em", "\u{2000}");
        let mut items = vec![Exp::Space(if name == "mod" { wide } else { MEDIUM })];
        let parens = matches!(name, "pmod" | "pod");
        if parens {
            items.push(sym(Class::Open, "("));
        }
        if name != "pod" {
            items.push(sym(Class::Func, "mod"));
            items.push(Exp::Space(MEDIUM));
        }
        items.push(arg);
        if parens {
            items.push(sym(Class::Close, ")"));
        }
        Ok(Exp::Group(items))
    }

    /// `\not` with the symbol after it.
    fn negation(&mut self) -> Parsed<Option<Exp>> {
        fn append_slash(mut text: Text) -> Text {
            text.push('\u{338}');
            text
        }
        self.skip_space();
        let start = self.pos;
        let exp = match self.argument() {
            Ok(Exp::Sym(Class::Rel, text)) if self.chars.get(start) != Some(&'{') => {
                let negated =
                    negation(text.as_str()).map_or_else(|| append_slash(text), crate::text_new);
                Exp::Sym(Class::Rel, negated)
            }
            Ok(Exp::Sym(Class::Ident, text)) if self.chars.get(start) != Some(&'{') => {
                Exp::Sym(Class::Ident, append_slash(text))
            }
            // An upright Greek letter is negated as a command, not as a
            // character.
            Ok(Exp::Sym(Class::IdentUpright, text)) if self.chars.get(start) == Some(&'\\') => {
                Exp::Sym(Class::Ident, append_slash(text))
            }
            Ok(Exp::Num(text)) if self.chars.get(start) != Some(&'{') => {
                Exp::Num(append_slash(text))
            }
            _ => {
                self.pos = start;
                return self.fail("this use of \\not has no conversion");
            }
        };
        Ok(Some(exp))
    }
}

#[cfg(test)]
mod tests {
    use super::ALPHABETS_PACKED;

    #[test]
    fn alphabets_table_is_strictly_sorted() {
        let names: Vec<&str> = ALPHABETS_PACKED
            .split(' ')
            .filter_map(|e| e.split_once('=').map(|(k, _)| k))
            .collect();
        for pair in names.windows(2) {
            assert!(
                pair[0] < pair[1],
                "ALPHABETS out of order: {:?} >= {:?}",
                pair[0],
                pair[1]
            );
        }
    }
}

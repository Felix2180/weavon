use weavon_ast::Text;

use super::groups::paired_bars;
use super::{
    EXPECTING_DELIMITER, EXPECTING_END_START, EXPECTING_SPACE, LIMIT_FUNCS, Parsed, Parser, Stop,
    char_class, char_text, classed, flatten, primes, single,
};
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

const SPACES: &[(&str, Space)] = &[
    ("\n", MEDIUM),
    (" ", MEDIUM),
    ("!", NEGATIVE),
    (",", THIN),
    (":", MEDIUM),
    (";", THICK),
    (">", MEDIUM),
    ("enspace", space("0.5em", "\u{2000}")),
    ("qquad", space("2.0em", "\u{200a}\u{2001}\u{2001}")),
    ("quad", space("1.0em", "\u{200a}\u{2001}")),
];

const fn mark(mathml: &'static str, inline: Option<&'static str>, under: bool) -> Mark {
    Mark {
        mathml,
        inline,
        under,
    }
}

const ACCENTS: &[(&str, Mark)] = &[
    ("acute", mark("\u{301}", Some("\u{301}"), false)),
    ("bar", mark("\u{203e}", Some("\u{304}"), false)),
    ("breve", mark("\u{306}", Some("\u{306}"), false)),
    ("check", mark("\u{30c}", Some("\u{30c}"), false)),
    ("Dot", mark("\u{307}", Some("\u{307}"), false)),
    ("Vec", mark("\u{2192}", Some("\u{20d7}"), false)),
    ("ddddot", mark("\u{20dc}", None, false)),
    ("dddot", mark("\u{20db}", None, false)),
    ("ddot", mark("\u{308}", None, false)),
    ("dot", mark("\u{307}", Some("\u{307}"), false)),
    ("grave", mark("\u{300}", Some("\u{300}"), false)),
    ("hat", mark("\u{302}", Some("\u{302}"), false)),
    ("mathring", mark("\u{30a}", Some("\u{30a}"), false)),
    ("overbrace", mark("\u{23de}", None, false)),
    ("overleftarrow", mark("\u{20d6}", Some("\u{20d6}"), false)),
    ("overleftrightarrow", mark("\u{20e1}", None, false)),
    ("overbracket", mark("\u{23b4}", None, false)),
    ("overline", mark("\u{af}", None, false)),
    ("overparen", mark("\u{23dc}", None, false)),
    ("overrightarrow", mark("\u{2192}", Some("\u{20d7}"), false)),
    ("tilde", mark("\u{303}", Some("\u{303}"), false)),
    ("underbrace", mark("\u{23df}", None, true)),
    ("underbracket", mark("\u{23b5}", None, true)),
    ("underleftarrow", mark("\u{20ee}", None, false)),
    ("underline", mark("_", None, true)),
    ("underparen", mark("\u{23dd}", None, true)),
    ("underrightarrow", mark("\u{20ef}", None, false)),
    ("utilde", mark("\u{330}", None, false)),
    ("vec", mark("\u{2192}", Some("\u{20d7}"), false)),
    ("widehat", mark("\u{302}", Some("\u{302}"), false)),
    ("widetilde", mark("\u{303}", Some("\u{303}"), false)),
];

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

pub(super) static ALPHABETS: &[(&str, Alphabet)] = &[
    ("bm", BOLD),
    ("boldsymbol", BOLD),
    ("mathbb", DOUBLE_STRUCK),
    ("mathbf", UPRIGHT_BOLD),
    (
        "mathbfcal",
        alphabet("bold-script", "bold-script", Wrap::Strong, true),
    ),
    (
        "mathbffrak",
        alphabet("bold-fraktur", "bold-fraktur", Wrap::Strong, true),
    ),
    (
        "mathbfit",
        alphabet("bold-italic", "bold-italic", Wrap::StrongEmph, false),
    ),
    ("mathcal", SCRIPT),
    ("mathds", DOUBLE_STRUCK),
    (
        "mathfrak",
        alphabet("fraktur", "fraktur", Wrap::Plain, true),
    ),
    ("mathit", alphabet("italic", "italic", Wrap::Emph, false)),
    ("mathrm", NORMAL),
    ("mathscr", SCRIPT),
    (
        "mathsf",
        alphabet("sans-serif", "sans-serif", Wrap::Plain, false),
    ),
    (
        "mathsfit",
        alphabet("sans-serif-italic", "sans-serif-italic", Wrap::Emph, false),
    ),
    (
        "mathtt",
        alphabet("monospace", "monospace", Wrap::Code, false),
    ),
    ("mathup", NORMAL),
    ("pmb", BOLD),
];

/// The text commands that set a style, sorted by name. `\text`, `\textrm`
/// and `\mbox` set no style.
static TEXT_STYLES: &[(&str, Alphabet)] = &[
    ("textbf", BOLD),
    ("textit", alphabet("italic", "italic", Wrap::Emph, false)),
    (
        "textsf",
        alphabet("sans-serif", "sans-serif", Wrap::Plain, false),
    ),
    (
        "texttt",
        alphabet("monospace", "monospace", Wrap::Code, false),
    ),
];

/// The size commands: the name without `l` or `r` at its end, and the size.
pub(super) const SIZES: &[(&str, &str)] = &[
    ("Big", "180%"),
    ("Bigg", "300%"),
    ("big", "120%"),
    ("bigg", "240%"),
];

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

pub(super) fn lookup<T: 'static>(table: &'static [(&str, T)], name: &str) -> Option<&'static T> {
    table.iter().find(|(n, _)| *n == name).map(|(_, v)| v)
}

pub(super) fn sym(class: Class, text: &str) -> Exp {
    Exp::Sym(class, Text::new(text))
}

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
            while self.peek() == Some('\'') {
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
    pub(super) fn known_command(&mut self, name: &str) -> Parsed<Option<Exp>> {
        if let Some(space) = lookup(SPACES, name) {
            return Ok(Some(Exp::Space(*space)));
        }
        if let Some(mark) = lookup(ACCENTS, name) {
            let body = Box::new(self.argument()?);
            return Ok(Some(Exp::Accent { body, mark }));
        }
        if let Some(alphabet) = lookup(ALPHABETS, name) {
            let arg = self.argument()?;
            return Ok(Some(Exp::Styled(alphabet, flatten(arg))));
        }
        if let Some(percent) = self.size(name) {
            return self.sized(percent);
        }
        let exp = match name {
            "{" => sym(Class::Open, "{"),
            "}" => sym(Class::Close, "}"),
            "|" => sym(Class::Close, "\u{2225}"),
            "$" | "%" | "#" | "&" | "_" | "^" => sym(Class::Ord, name),
            "ensuremath" => {
                self.skip_space();
                if self.peek() != Some('{') {
                    return self.fail(
                        r#"unexpected control sequence \ensuremath
  expecting "%", "\\label", "\\tag", "\\nonumber", whitespace, "\\allowbreak" or "{""#,
                    );
                }
                self.expression()?
            }
            "frac" => self.fraction(true)?,
            "dfrac" => Exp::Display(true, Box::new(self.fraction(true)?)),
            "tfrac" => Exp::Display(false, Box::new(self.fraction(true)?)),
            "binom" => Exp::Fenced {
                open: Some("(".into()),
                body: vec![self.fraction(false)?],
                close: Some(")".into()),
            },
            "genfrac" => self.genfrac()?,
            "sqrt" => {
                self.skip_space();
                if self.peek() == Some('[') {
                    self.pos += 1;
                    let index = self.list(Stop::Bracket)?;
                    let body = self.argument()?;
                    Exp::Root(Box::new(body), Box::new(single(index)))
                } else if self.peek().is_none() {
                    sym(Class::Op, "\u{221a}")
                } else {
                    Exp::Sqrt(Box::new(self.argument()?))
                }
            }
            "surd" => Exp::Sqrt(Box::new(self.argument()?)),
            "left" => match self.fenced()? {
                Some(exp) => exp,
                None => {
                    return self.fail(format!(
                        "unexpected control sequence \\left\n  {EXPECTING_DELIMITER}"
                    ));
                }
            },
            "text" | "mbox" | "textrm" => self.text_command(None)?,
            "textbf" | "textit" | "textsf" | "texttt" => {
                self.text_command(lookup(TEXT_STYLES, name))?
            }
            "operatorname" => {
                let limits = self.peek() == Some('*');
                if limits {
                    self.pos += 1;
                }
                let class = if limits {
                    Class::FuncLimits
                } else {
                    Class::Func
                };
                self.operator(class, true)?
            }
            "mathop" => {
                let (start, depth) = (self.pos, self.depth);
                let arg = self.argument().ok();
                match arg.as_ref().and_then(|arg| classed(Class::Op, arg)) {
                    Some(exp) => exp,
                    None => {
                        (self.pos, self.depth) = (start, depth);
                        self.operator(Class::Func, false)?
                    }
                }
            }
            "lVert" => {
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
                Exp::Fenced {
                    open: Some("\u{2016}".into()),
                    body,
                    close: Some("\u{2016}".into()),
                }
            }
            "end" if self.peek() == Some('{') => {
                return self.fail(format!("unexpected \"{{\"\n  {EXPECTING_SPACE}"));
            }
            "mathbin" | "mathrel" | "mathord" | "mathpunct" | "mathopen" | "mathclose" => {
                self.class_command(name)?
            }
            "displaystyle" | "textstyle" | "scriptstyle" | "scriptscriptstyle" => {
                self.expression()?
            }
            "color" => {
                self.skip_plain_space();
                if self.peek() != Some('{') {
                    return Ok(None);
                }
                self.argument()?;
                self.argument()?
            }
            "boxed" => Exp::Enclose("box", Box::new(self.argument()?)),
            "cancel" => Exp::Enclose("updiagonalstrike", Box::new(self.argument()?)),
            "bcancel" => Exp::Enclose("downdiagonalstrike", Box::new(self.argument()?)),
            "xcancel" => Exp::Enclose(
                "updiagonalstrike downdiagonalstrike",
                Box::new(self.argument()?),
            ),
            "phantom" => Exp::Phantom(Box::new(self.argument()?)),
            "stackrel" | "overset" | "underset" => {
                let script = Some(Box::new(self.argument()?));
                let base = Box::new(self.argument()?);
                let (under, over) = if name == "underset" {
                    (script, None)
                } else {
                    (None, script)
                };
                Exp::Stack { base, under, over }
            }
            "xrightarrow" | "xleftarrow" => {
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
                Exp::Stack {
                    base: Box::new(sym(Class::Op, arrow)),
                    under,
                    over,
                }
            }
            "substack" => {
                self.skip_space();
                if self.peek() != Some('{') {
                    return self.unexpected();
                }
                self.pos += 1;
                let rows = self.rows(Stop::Brace, true)?;
                Exp::Table {
                    aligns: Aligns::All("center"),
                    rows,
                    cells_in_mrow: true,
                }
            }
            "bmod" | "mod" | "pmod" | "pod" => self.modulo(name)?,
            "not" => return self.negation(),
            "begin" => return self.begin(),
            _ => match symbol(name) {
                Some((class, text)) => sym(class, text),
                None => return Ok(None),
            },
        };
        Ok(Some(exp))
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
            let expected = EXPECTING_END_START
                .strip_suffix(" or end of input")
                .unwrap_or(EXPECTING_END_START)
                .replacen(r#", "\\ ""#, r#" or "\\ ""#, 1);
            return self.fail(format!(
                "unexpected control sequence \\{name}\n  {expected}"
            ));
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
        const SLASH: char = '\u{338}';
        self.skip_space();
        let start = self.pos;
        let exp = match self.argument() {
            Ok(Exp::Sym(Class::Rel, text)) if self.chars.get(start) != Some(&'{') => {
                let negated = negation(text.as_str())
                    .map_or_else(|| Text::from(format!("{text}{SLASH}")), Text::new);
                Exp::Sym(Class::Rel, negated)
            }
            Ok(Exp::Sym(Class::Ident, text)) if self.chars.get(start) != Some(&'{') => {
                Exp::Sym(Class::Ident, Text::from(format!("{text}{SLASH}")))
            }
            // An upright Greek letter is negated as a command, not as a
            // character.
            Ok(Exp::Sym(Class::IdentUpright, text)) if self.chars.get(start) == Some(&'\\') => {
                Exp::Sym(Class::Ident, Text::from(format!("{text}{SLASH}")))
            }
            Ok(Exp::Num(text)) if self.chars.get(start) != Some(&'{') => {
                Exp::Num(Text::from(format!("{text}{SLASH}")))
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
    use super::ALPHABETS;

    #[test]
    fn alphabets_table_is_strictly_sorted() {
        for pair in ALPHABETS.windows(2) {
            assert!(
                pair[0].0 < pair[1].0,
                "ALPHABETS out of order: {:?} >= {:?}",
                pair[0].0,
                pair[1].0
            );
        }
    }
}

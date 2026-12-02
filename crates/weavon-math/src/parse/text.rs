use weavon_ast::Text;

use super::commands::{
    ALPHABETS, MEDIUM, NEGATIVE, NORMAL, TEXT_EDGE, THICK, THIN, lookup, symbol,
};
use super::{
    EXPECTING_DOLLAR, EXPECTING_TEXT, LIMIT_FUNCS, Parsed, Parser, Stop, char_text, flatten,
    is_tex_space, single,
};
use crate::render::{variant_char, variant_chars};
use crate::tree::{Alphabet, Class, Exp};

struct TextShape {
    items: usize,
    /// A group of other than one item stands beside other items.
    grouped: bool,
}

impl Parser {
    /// The content of `\operatorname{...}` or of `\mathop{...}`. Content
    /// that is text gives a function name of the class `class`. One
    /// construct that is not text is upright when `upright` is set.
    pub(super) fn operator(&mut self, class: Class, upright: bool) -> Parsed<Exp> {
        self.skip_plain_space();
        if self.peek() != Some('{') {
            return match self.peek() {
                Some(c) if c.is_ascii_alphanumeric() => {
                    self.pos += 1;
                    Ok(Exp::Sym(class, char_text(c)))
                }
                _ => self.unexpected(),
            };
        }
        let (start, depth) = (self.pos, self.depth);
        self.pos += 1;
        let mut name = Text::default();
        match self.operator_text(&mut name)? {
            Some(shape) if !(upright && shape.grouped) => {
                // The name of a function with limits keeps its limits.
                let class = if LIMIT_FUNCS.contains(&name.as_str()) {
                    Class::FuncLimits
                } else {
                    class
                };
                return Ok(Exp::Sym(class, name));
            }
            // `\operatorname` with a group of other than one item beside
            // other items is upright math, as `\mathrm` is.
            Some(_) => {
                (self.pos, self.depth) = (start, depth);
                let arg = self.argument()?;
                let styled = Exp::Styled(&NORMAL, flatten(arg));
                return Ok(if class == Class::FuncLimits {
                    Exp::Limits(Box::new(styled))
                } else {
                    styled
                });
            }
            None => {}
        }
        (self.pos, self.depth) = (start, depth);
        if !upright {
            return self.fail("this operator has no conversion");
        }
        let arg = self.argument()?;
        let construct = matches!(
            arg,
            Exp::Sqrt(_)
                | Exp::Root(..)
                | Exp::Frac { .. }
                | Exp::Fenced { .. }
                | Exp::Accent { .. }
                | Exp::Table { .. }
        );
        if construct {
            return Ok(Exp::Styled(&NORMAL, vec![arg]));
        }
        self.fail("this operator name has no conversion")
    }

    /// Reads the content of a group as the text of an operator name, up to
    /// the closing brace. `None`: the content is not text, and the cursor
    /// has no meaning.
    fn operator_text(&mut self, out: &mut Text) -> Parsed<Option<TextShape>> {
        self.enter()?;
        let mut shape = TextShape {
            items: 0,
            grouped: false,
        };
        let mut odd_group = false;
        loop {
            let Some(c) = self.peek() else {
                return self.fail("unexpected eof");
            };
            self.pos += 1;
            shape.items += 1;
            match c {
                '}' => {
                    shape.items -= 1;
                    break;
                }
                '{' => {}
                c if is_tex_space(c) => {
                    shape.items -= 1;
                    continue;
                }
                '\\' => {
                    let name = self.control_name()?;
                    let alphabet = lookup(ALPHABETS, &name).map(|alphabet| alphabet.other);
                    match (name.as_str(), alphabet, symbol(&name)) {
                        (",", _, _) => out.push('\u{2006}'),
                        (" ", _, _) => out.push('\u{a0}'),
                        ("text" | "textrm" | "mbox", _, _) | (_, Some(_), _) => {
                            // The crate has oracle results only for letters
                            // and digits in a nested group.
                            if self.peek() != Some('{') {
                                return Ok(None);
                            }
                            self.pos += 1;
                            let pairs = alphabet.map_or(&[][..], variant_chars);
                            loop {
                                match self.peek() {
                                    Some('}') => break,
                                    Some(c) if c.is_ascii_alphanumeric() => {
                                        out.push(variant_char(pairs, c));
                                    }
                                    _ => return Ok(None),
                                }
                                self.pos += 1;
                            }
                            self.pos += 1;
                        }
                        (_, _, Some((_, text))) => out.push_str(text),
                        _ => return Ok(None),
                    }
                    continue;
                }
                '^' | '_' | '&' | '$' | '#' | '%' | '~' | '"' | '\0'..='\u{1f}' | '\u{7f}' => {
                    return Ok(None);
                }
                c => {
                    out.push(c);
                    continue;
                }
            }
            let Some(inner) = self.operator_text(out)? else {
                return Ok(None);
            };
            shape.grouped |= inner.grouped;
            odd_group |= inner.items != 1;
        }
        shape.grouped |= odd_group && shape.items > 1;
        self.depth -= 1;
        Ok(Some(shape))
    }

    /// `\text{...}` and its relatives: text with math in `$...$` or `\(...\)`.
    pub(super) fn text_command(&mut self, style: Option<&'static Alphabet>) -> Parsed<Exp> {
        self.skip_plain_space();
        match self.peek() {
            Some('{') => self.pos += 1,
            Some(c) if c.is_alphanumeric() => {
                self.pos += 1;
                return Ok(Exp::Text(style, char_text(c)));
            }
            _ => return self.unexpected(),
        }
        let mut pieces = Vec::new();
        self.text_pieces(style, &mut pieces)?;
        if pieces.is_empty() {
            pieces.push(Exp::Text(style, Text::default()));
        }
        Ok(single(pieces))
    }

    fn text_pieces(
        &mut self,
        style: Option<&'static Alphabet>,
        pieces: &mut Vec<Exp>,
    ) -> Parsed<()> {
        self.enter()?;
        let mut text = Text::default();
        let flush = |text: &mut Text, pieces: &mut Vec<Exp>| {
            if text.is_empty() {
                return;
            }
            let (before, after) = (text.starts_with(' '), text.ends_with(' '));
            let piece = Exp::Text(style, std::mem::take(text));
            if !before && !after {
                pieces.push(piece);
                return;
            }
            let mut items = Vec::new();
            if before {
                items.push(Exp::Space(TEXT_EDGE));
            }
            items.push(piece);
            if after {
                items.push(Exp::Space(TEXT_EDGE));
            }
            pieces.push(Exp::PaddedText(items));
        };
        loop {
            let Some(c) = self.peek() else {
                return self.fail(format!("unexpected eof\n  {EXPECTING_TEXT}"));
            };
            self.pos += 1;
            match c {
                '}' => break,
                '{' => {
                    flush(&mut text, pieces);
                    self.text_pieces(style, pieces)?;
                }
                '$' => {
                    flush(&mut text, pieces);
                    // Math in text cannot start with white space or a comment.
                    if let Some(c) = self.peek().filter(|c| *c == '%' || is_tex_space(*c)) {
                        return self.fail(format!("unexpected \"{c}\"\n  {EXPECTING_DOLLAR}"));
                    }
                    // Nor with a command that the oracle reads as white space.
                    if ["label", "tag", "nonumber", "allowbreak"]
                        .iter()
                        .any(|name| self.at_word(name))
                    {
                        self.pos += 1;
                        let name = self.control_name()?;
                        return self.unknown(&name);
                    }
                    let math = self.list(Stop::Dollar)?;
                    if math.is_empty() {
                        self.pos -= 1;
                        return self.unexpected();
                    }
                    pieces.push(single(math));
                }
                '\\' => {
                    let Some(next) = self.peek() else {
                        return self.fail("unexpected eof");
                    };
                    if next.is_ascii_alphabetic() {
                        let start = self.pos;
                        let name = self.control_name()?;
                        if let Some(value) = text_word(&name) {
                            text.push_str(value);
                            if self.peek() == Some('{') && self.peek_at(1) == Some('}') {
                                self.pos += 2;
                            } else {
                                while self.peek().is_some_and(is_tex_space) {
                                    self.pos += 1;
                                }
                            }
                            continue;
                        }
                        self.pos = start;
                    }
                    let width = match next {
                        '$' | '%' | '{' | '}' | '&' | '_' | '#' | ' ' => {
                            text.push(next);
                            None
                        }
                        '(' => {
                            self.pos += 1;
                            flush(&mut text, pieces);
                            pieces.push(single(self.list(Stop::MathClose)?));
                            continue;
                        }
                        ',' => Some(THIN),
                        '!' => Some(NEGATIVE),
                        ':' | '>' => Some(MEDIUM),
                        ';' => Some(THICK),
                        _ => {
                            let shown = if next == '\\' {
                                "\\\\".to_string()
                            } else {
                                next.to_string()
                            };
                            return self.fail(format!(
                                "unexpected \"{shown}\"\n  expecting \" \", \"!\", \",\", \":\", \";\" or \">\""
                            ));
                        }
                    };
                    self.pos += 1;
                    if let Some(width) = width {
                        flush(&mut text, pieces);
                        pieces.push(Exp::Space(width));
                    } else {
                        // The oracle reads an escaped character as a
                        // control word: the white space after it goes.
                        while self.peek().is_some_and(is_tex_space) {
                            self.pos += 1;
                        }
                    }
                }
                '~' => text.push('\u{a0}'),
                '`' if self.peek() == Some('`') => {
                    self.pos += 1;
                    text.push('\u{201c}');
                }
                '`' => text.push('\u{2018}'),
                '\'' if self.peek() == Some('\'') => {
                    self.pos += 1;
                    text.push('\u{201d}');
                }
                '\'' => text.push('\u{2019}'),
                '-' if self.peek() == Some('-') => {
                    self.pos += 1;
                    if self.peek() == Some('-') {
                        return self.fail("this dash in text has no conversion");
                    }
                    text.push('\u{2013}');
                }
                '%' => {
                    self.pos -= 1;
                    return self.fail("a comment in text has no conversion");
                }
                // A run of white space that starts with a space or a tab is
                // one space; a line feed alone stays.
                ' ' | '\t' => {
                    text.push(' ');
                    while matches!(self.peek(), Some(' ' | '\t' | '\n')) {
                        self.pos += 1;
                    }
                }
                c => text.push(c),
            }
        }
        flush(&mut text, pieces);
        self.depth -= 1;
        Ok(())
    }
}

fn text_word(name: &str) -> Option<&'static str> {
    match name {
        "quad" => Some("\u{2000}"),
        "ldots" => Some("…"),
        _ => symbol(name).and_then(|(class, text)| (class == Class::Text).then_some(text)),
    }
}

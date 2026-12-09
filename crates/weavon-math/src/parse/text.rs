use weavon_ast::Text;

use super::commands::{
    MEDIUM, NEGATIVE, NORMAL, TEXT_EDGE, THICK, THIN, lookup_alphabet, symbol, symbol_text_command,
};
use super::text_commands::{
    Skipped, TextCommand, accented, longest_word_prefix, starts_command_name, text_command,
};
use super::{Expect, LIMIT_FUNCS, Parsed, Parser, Stop, char_text, flatten, is_tex_space, single};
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
                Some('\\') => {
                    let start = self.pos;
                    self.pos += 1;
                    let name = self.control_name()?;
                    self.pos = start;
                    if symbol_text_command(&name) {
                        self.refuse_text_argument(start)
                    } else {
                        self.unexpected()
                    }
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
        self.in_operator_name = true;
        let arg = self.argument();
        self.in_operator_name = false;
        let arg = arg?;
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
                    let alphabet = lookup_alphabet(&name).map(|alphabet| alphabet.other);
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
                        (name, _, None) => match text_command(name) {
                            Some(command) => out.push_str(&self.math_text_command(name, command)?),
                            None => return Ok(None),
                        },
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
            Some('\\') => {
                self.pos += 1;
                return self.unbraced_text_command(style);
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
            if !text.is_empty() {
                pieces.push(padded_text(style, std::mem::take(text)));
            }
        };
        loop {
            let Some(c) = self.peek() else {
                return self.fail_expect("unexpected eof", Expect::Text);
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
                        return self.fail_expect(&format!("unexpected \"{c}\""), Expect::Dollar);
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
                        return self.fail_expect("unexpected eof", Expect::TextEscape);
                    };
                    let width = match next {
                        '(' => {
                            self.pos += 1;
                            flush(&mut text, pieces);
                            pieces.push(single(self.list(Stop::MathClose)?));
                            continue;
                        }
                        ',' => THIN,
                        '!' => NEGATIVE,
                        ':' | '>' => MEDIUM,
                        ';' => THICK,
                        _ => {
                            self.text_mode_command(&mut text)?;
                            continue;
                        }
                    };
                    self.pos += 1;
                    flush(&mut text, pieces);
                    pieces.push(Exp::Space(width));
                    if self.peek().is_none() {
                        return self.fail_expect("unexpected eof", Expect::TextAfterSpaceCommand);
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
                        self.pos += 1;
                        text.push('\u{2014}');
                    } else {
                        text.push('\u{2013}');
                    }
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

    /// The argument of `\text` with no braces is a space command or one
    /// text command, read as in math.
    fn unbraced_text_command(&mut self, style: Option<&'static Alphabet>) -> Parsed<Exp> {
        let width = match self.peek() {
            Some(',') => THIN,
            Some('!') => NEGATIVE,
            Some(':' | '>') => MEDIUM,
            Some(';') => THICK,
            _ => {
                let start = self.pos;
                let name = self.control_name()?;
                let Some(command) = text_command(&name) else {
                    self.pos = start;
                    return self.unexpected_escape();
                };
                let text = self.math_text_command(&name, command)?;
                return Ok(padded_text(style, text));
            }
        };
        self.pos += 1;
        Ok(Exp::Space(width))
    }

    fn unexpected_escape<T>(&self) -> Parsed<T> {
        let shown = match self.peek() {
            Some('\\') => "\\\\".to_string(),
            Some(c) => c.to_string(),
            None => String::new(),
        };
        self.fail(format!(
            "unexpected \"{shown}\"\n  expecting \" \", \"!\", \",\", \":\", \";\" or \">\""
        ))
    }

    fn text_mode_command(&mut self, text: &mut Text) -> Parsed<()> {
        let start = self.pos;
        let name = self.control_name()?;
        let Some(command) = text_command(&name) else {
            // The oracle reads the longest command name that starts the word.
            if let Some(prefix) = longest_word_prefix(&name) {
                self.pos = start + prefix.chars().count();
                return self.fail("expecting text");
            }
            if self.peek().is_none() && starts_command_name(&name) {
                return self.fail_expect("unexpected eof", Expect::Bare("text"));
            }
            self.pos = start;
            return self.unexpected_escape();
        };
        if let TextCommand::Char = command {
            text.push(self.char_argument()?);
            return Ok(());
        }
        let skipped = self.skip_text_command_end();
        // The oracle names the white space and the brace after a command
        // only when the command starts a run of text.
        let at_end = match skipped {
            _ if !text.is_empty() => Expect::Text,
            Skipped::Nothing if name.starts_with(char::is_alphabetic) => Expect::TextAfterWord,
            Skipped::Nothing => Expect::TextAfterSymbol,
            Skipped::Space => Expect::TextAfterSpace,
            Skipped::Group => Expect::TextAfterGroup,
        };
        match command {
            TextCommand::Symbol(value) => {
                text.push_str(value);
                if self.peek().is_none() && skipped != Skipped::Group {
                    return self.fail_expect("unexpected eof", at_end);
                }
            }
            TextCommand::Accent(pairs) => {
                let Some(base) = self.accent_base() else {
                    return self.fail_expect("unexpected eof", at_end);
                };
                match accented(pairs, base) {
                    Some(value) => text.push_str(value),
                    None => text.push(base),
                }
            }
            TextCommand::Char => {}
        }
        Ok(())
    }
}

pub(super) fn padded_text(style: Option<&'static Alphabet>, text: Text) -> Exp {
    let (before, after) = (text.starts_with(' '), text.ends_with(' '));
    let piece = Exp::Text(style, text);
    if !before && !after {
        return piece;
    }
    let mut items = Vec::new();
    if before {
        items.push(Exp::Space(TEXT_EDGE));
    }
    items.push(piece);
    if after {
        items.push(Exp::Space(TEXT_EDGE));
    }
    Exp::PaddedText(items)
}

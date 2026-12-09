//! The text symbols, the accents and `\char`. The oracle knows these
//! commands in text and in math, with the results of this table.

use weavon_ast::Text;

use super::{Parsed, Parser, char_text, is_tex_space, quoted};

#[derive(Clone, Copy)]
pub(super) enum TextCommand {
    Symbol(&'static str),
    /// Words of a letter and the letter with the accent, with a space
    /// between the words. Each other character stays as it is.
    Accent(&'static str),
    /// `\char`, a backquote and a character: the character.
    Char,
}

use TextCommand::{Accent, Char, Symbol};

/// The commands, in the order of the expecting list of the oracle.
const TEXT_COMMANDS: &[(&str, TextCommand)] = &[
    (" ", Symbol(" ")),
    ("\"", Accent(DIAERESIS)),
    ("#", Symbol("#")),
    ("$", Symbol("$")),
    ("%", Symbol("%")),
    ("&", Symbol("&")),
    ("'", Accent(ACUTE)),
    (".", Accent(DOT)),
    ("=", Accent(MACRON)),
    ("AA", Symbol("Å")),
    ("AE", Symbol("Æ")),
    ("L", Symbol("Ł")),
    ("O", Symbol("Ø")),
    ("OE", Symbol("Œ")),
    ("^", Accent(CIRCUMFLEX)),
    ("_", Symbol("_")),
    ("`", Accent(GRAVE)),
    ("aa", Symbol("å")),
    ("ae", Symbol("æ")),
    ("c", Accent(CEDILLA)),
    ("char", Char),
    ("l", Symbol("ł")),
    ("ldots", Symbol("…")),
    ("o", Symbol("ø")),
    ("oe", Symbol("œ")),
    ("quad", Symbol("\u{2000}")),
    ("ss", Symbol("ß")),
    ("textasciicircum", Symbol("^")),
    ("textasciitilde", Symbol("~")),
    ("textbackslash", Symbol("\\")),
    ("u", Accent(BREVE)),
    ("v", Accent(CARON)),
    ("{", Symbol("{")),
    ("}", Symbol("}")),
    ("~", Accent(TILDE)),
];

const DIAERESIS: &str = "AÄ EË IÏ OÖ UÜ aä eë iï oö uü yÿ";
const ACUTE: &str = "AÁ CĆ EÉ IÍ LĹ NŃ OÓ RŔ SŚ UÚ YÝ ZŹ aá cć eé ií lĺ nń oó rŕ sś uú yý zź";
const DOT: &str = "CĊ EĖ GĠ Iİ ZŻ cċ eė gġ zż";
const MACRON: &str = "AĀ EĒ IĪ OŌ UŪ aā eē iī oō uū";
const CIRCUMFLEX: &str = "AÂ CĈ EÊ GĜ HĤ IÎ JĴ OÔ SŜ UÛ WŴ YŶ aâ cĉ eê gĝ hĥ iî jĵ oô sŝ uû wŵ yŷ";
const GRAVE: &str = "AÀ EÈ IÌ OÒ UÙ aà eè iì oò uù";
/// The oracle writes `o` and `O` with the combining cedilla.
const CEDILLA: &str = "CÇ EȨ HḨ OO\u{327} SŞ TŢ cç eȩ hḩ oo\u{327} sş tţ";
const BREVE: &str = "AĂ EĔ GĞ IĬ OŎ UŬ aă eĕ gğ iĭ oŏ uŭ";
const CARON: &str = "AǍ CČ DĎ EĚ GǦ HȞ IǏ KǨ LĽ NŇ OǑ RŘ SŠ TŤ UǓ ZŽ aǎ cč dď eě gǧ hȟ iǐ jǰ kǩ lľ nň oǒ rř sš tť uǔ zž";
const TILDE: &str = "AÃ IĨ NÑ OÕ UŨ aã iĩ nñ oõ uũ";

pub(super) fn text_command(name: &str) -> Option<TextCommand> {
    TEXT_COMMANDS
        .iter()
        .find(|(known, _)| *known == name)
        .map(|(_, command)| *command)
}

/// The longest command name with letters that starts the control word `word`.
pub(super) fn longest_word_prefix(word: &str) -> Option<&'static str> {
    TEXT_COMMANDS
        .iter()
        .map(|(name, _)| *name)
        .filter(|name| {
            name.starts_with(|c: char| c.is_ascii_alphabetic()) && word.starts_with(name)
        })
        .max_by_key(|name| name.len())
}

pub(super) fn starts_command_name(word: &str) -> bool {
    TEXT_COMMANDS
        .iter()
        .any(|(name, _)| name.len() > word.len() && name.starts_with(word))
}

/// Writes the commands as the expecting list of the oracle shows them.
pub(super) fn push_text_command_tokens(out: &mut String) {
    for (index, (name, _)) in TEXT_COMMANDS.iter().enumerate() {
        if index > 0 {
            out.push_str(", ");
        }
        out.push_str("\"\\\\");
        out.push_str(&name.replace('"', "\\\""));
        out.push('"');
    }
}

/// The text of the accent with the words `pairs` on `base`.
pub(super) fn accented(pairs: &'static str, base: char) -> Option<&'static str> {
    pairs.split(' ').find_map(|word| word.strip_prefix(base))
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Skipped {
    Nothing,
    Space,
    /// An empty group, after white space or not.
    Group,
}

impl Parser {
    pub(super) fn skip_text_command_end(&mut self) -> Skipped {
        let start = self.pos;
        self.skip_plain_space();
        if self.skip_empty_group() {
            Skipped::Group
        } else if self.pos == start {
            Skipped::Nothing
        } else {
            Skipped::Space
        }
    }

    /// A brace that does not close after the character is the argument.
    pub(super) fn accent_base(&mut self) -> Option<char> {
        if self.peek() == Some('{') {
            let open = self.pos;
            self.pos += 1;
            self.skip_plain_space();
            if let Some(c) = self.peek() {
                self.pos += 1;
                self.skip_plain_space();
                if self.peek() == Some('}') {
                    self.pos += 1;
                    return Some(c);
                }
            }
            self.pos = open;
        }
        let c = self.peek()?;
        self.pos += 1;
        Some(c)
    }

    pub(super) fn char_argument(&mut self) -> Parsed<char> {
        let start = self.pos;
        self.skip_plain_space();
        let after_space = self.pos > start;
        let after_group = self.peek() == Some('{');
        if after_group {
            self.pos += 1;
            self.skip_plain_space();
            if self.peek() != Some('}') {
                return self.unexpected_here(r#"white space or "}""#);
            }
            self.pos += 1;
        }
        if self.peek() != Some('`') {
            let expect = match (after_group, after_space) {
                (true, _) => r#""`""#,
                (false, true) => r#"space, "{" or "`""#,
                (false, false) => r#"letter, white space, "{" or "`""#,
            };
            return self.unexpected_here(expect);
        }
        self.pos += 1;
        match self.peek() {
            Some(c) => {
                self.pos += 1;
                Ok(c)
            }
            None => self.fail("unexpected eof"),
        }
    }

    /// An accent with no argument stands for its own name.
    pub(super) fn math_text_command(&mut self, name: &str, command: TextCommand) -> Parsed<Text> {
        Ok(match command {
            TextCommand::Symbol(value) => {
                if name.starts_with(char::is_alphabetic) {
                    self.skip_text_command_end();
                }
                Text::new(value)
            }
            TextCommand::Char => char_text(self.char_argument()?),
            TextCommand::Accent(pairs) => {
                self.skip_text_command_end();
                match self.accent_base() {
                    Some(base) => accented(pairs, base).map_or_else(|| char_text(base), Text::new),
                    None => Text::new(name),
                }
            }
        })
    }

    fn skip_empty_group(&mut self) -> bool {
        if self.peek() != Some('{') {
            return false;
        }
        let mut end = self.pos + 1;
        while self.chars.get(end).is_some_and(|c| is_tex_space(*c)) {
            end += 1;
        }
        if self.chars.get(end) != Some(&'}') {
            return false;
        }
        self.pos = end + 1;
        true
    }

    fn unexpected_here<T>(&self, expect: &str) -> Parsed<T> {
        let found = self.peek().map_or_else(|| "eof".to_string(), quoted);
        self.fail(format!("unexpected {found}\n  expecting {expect}"))
    }
}

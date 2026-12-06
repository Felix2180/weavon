use weavon_ast::SortCold as _;
use weavon_ast::Text;

use super::commands::{SIZES, delimiter_command, lookup, sym};
use super::{
    EXPECTING_CELL, EXPECTING_COLUMNS, EXPECTING_DELIMITER, EXPECTING_ENVIRONMENT,
    EXPECTING_LATER_CELL, EXPECTING_SPACE, ParseFailure, Parsed, Parser, Stop, char_text,
    is_tex_space, quoted, single,
};
use crate::symbols::{is_delimiter, is_sized_delimiter};
use crate::tree::{Aligns, Exp, Row};

struct Environment {
    open: Option<&'static str>,
    close: Option<&'static str>,
    aligns: Aligns,
}

fn environment(name: &str) -> Option<Environment> {
    let (open, close, aligns) = match name {
        "matrix" | "smallmatrix" | "gather" | "gathered" | "multline" => {
            (None, None, Aligns::All("center"))
        }
        "pmatrix" => (Some("("), Some(")"), Aligns::All("center")),
        "bmatrix" => (Some("["), Some("]"), Aligns::All("center")),
        "Bmatrix" => (Some("{"), Some("}"), Aligns::All("center")),
        "vmatrix" => (Some("\u{2223}"), Some("\u{2223}"), Aligns::All("center")),
        "Vmatrix" => (Some("\u{2225}"), Some("\u{2225}"), Aligns::All("center")),
        "cases" => (Some("{"), None, Aligns::FirstRow("left")),
        "aligned" | "align" | "split" | "alignat" | "alignedat" => (None, None, Aligns::Pairs),
        "eqnarray" => (None, None, Aligns::Cycle(&["right", "center", "left"])),
        "flalign" => (None, None, Aligns::Cycle(&["left", "right"])),
        _ => return None,
    };
    Some(Environment {
        open,
        close,
        aligns,
    })
}

pub(super) enum Delimiter {
    Missing,
    Invisible,
    Visible(Text),
}

impl Delimiter {
    fn into_visible(self) -> Option<Text> {
        match self {
            Self::Missing | Self::Invisible => None,
            Self::Visible(text) => Some(text),
        }
    }
}

/// Reports whether `chars` holds `\NAME` at `at`, and no more letters.
pub(super) fn word_at(chars: &[char], at: usize, name: &str) -> bool {
    let mut i = at + 1;
    for c in name.chars() {
        if chars.get(i) != Some(&c) {
            return false;
        }
        i += 1;
    }
    !chars.get(i).is_some_and(char::is_ascii_alphabetic)
}

/// The place of each `\lVert` that has its `\rVert` in the same group.
pub(super) fn paired_bars(chars: &[char]) -> Vec<usize> {
    let mut open: Vec<(usize, usize)> = Vec::new();
    let mut paired = Vec::new();
    let mut level = 0usize;
    let mut i = 0;
    while let Some(&c) = chars.get(i) {
        match c {
            '{' => level += 1,
            '}' => {
                level = level.saturating_sub(1);
                while open.last().is_some_and(|(_, at)| *at > level) {
                    open.pop();
                }
            }
            '%' => {
                while chars.get(i).is_some_and(|c| *c != '\n') {
                    i += 1;
                }
            }
            '\\' if word_at(chars, i, "lVert") => open.push((i, level)),
            '\\' if word_at(chars, i, "rVert") => {
                if open.last().is_some_and(|(_, at)| *at == level)
                    && let Some((place, _)) = open.pop()
                {
                    paired.push(place);
                }
            }
            '\\' => i += 1,
            _ => {}
        }
        i += 1;
    }
    paired.sort_cold();
    paired
}

impl Parser {
    pub(super) fn size(&self, name: &str) -> Option<&'static str> {
        let base = name
            .strip_suffix(['l', 'r'])
            .filter(|base| lookup(SIZES, base).is_some())
            .unwrap_or(name);
        lookup(SIZES, base).copied()
    }

    pub(super) fn sized(&mut self, percent: &'static str) -> Parsed<Option<Exp>> {
        self.skip_plain_space();
        let delimiter = match self.peek() {
            Some('(' | ')' | '[' | ']' | '|' | '/' | '.' | '+' | '<' | '>') => self.atom()?,
            Some('\\') => {
                self.pos += 1;
                let name = self.control_name()?;
                match delimiter_command(&name, is_sized_delimiter) {
                    Some((class, text)) => sym(class, text),
                    None => return self.not_a_delimiter(),
                }
            }
            _ => return Ok(None),
        };
        Ok(Some(Exp::Sized(percent, Box::new(delimiter))))
    }

    /// The failure after a control sequence that is not a delimiter. The
    /// oracle reports the character after it.
    fn not_a_delimiter<T>(&mut self) -> Parsed<T> {
        self.skip_plain_space();
        let found = match self.peek() {
            None => "unexpected eof".to_string(),
            Some(c) => format!("unexpected {}", quoted(c)),
        };
        self.fail(format!("{found}\n  {EXPECTING_SPACE}"))
    }

    pub(super) fn delimiter(&mut self, strict: bool) -> Parsed<Delimiter> {
        self.skip_space();
        let start = self.pos;
        let Some(c) = self.peek() else {
            return Ok(Delimiter::Missing);
        };
        self.pos += 1;
        let text = match c {
            '.' => return Ok(Delimiter::Invisible),
            '(' | ')' | '[' | ']' | '|' => char_text(c),
            '<' => Text::const_new("\u{27e8}"),
            '>' => Text::const_new("\u{27e9}"),
            '\\' => {
                let name = self.control_name()?;
                match delimiter_command(&name, is_delimiter) {
                    Some((_, text)) => Text::new(text),
                    None if strict => return self.not_a_delimiter(),
                    None => {
                        self.pos = start;
                        return Ok(Delimiter::Missing);
                    }
                }
            }
            _ => {
                self.pos = start;
                return Ok(Delimiter::Missing);
            }
        };
        Ok(Delimiter::Visible(text))
    }

    pub(super) fn fenced(&mut self) -> Parsed<Option<Exp>> {
        let open = self.delimiter(true)?;
        if matches!(open, Delimiter::Missing) {
            return Ok(None);
        }
        let body = self.list(Stop::Right)?;
        let close = if self.peek().is_some() {
            self.pos += "\\right".len();
            let close = self.delimiter(true)?;
            if matches!(close, Delimiter::Missing) {
                let found = if self.peek().is_none() {
                    "unexpected eof"
                } else {
                    "unexpected control sequence \\right"
                };
                return self.fail(format!("{found}\n  {EXPECTING_DELIMITER}"));
            }
            close.into_visible()
        } else {
            None
        };
        Ok(Some(Exp::Fenced {
            open: open.into_visible(),
            body,
            close,
        }))
    }

    fn environment_name(&mut self) -> Parsed<String> {
        let name = self.raw_group()?;
        Ok(name.trim().to_string())
    }

    /// `\begin{name} ... \end{name}` after `\begin`.
    pub(super) fn begin(&mut self) -> Parsed<Option<Exp>> {
        let start = self.pos;
        let name = self.environment_name()?;
        let base = name.strip_suffix('*').unwrap_or(&name);
        if base == "equation" {
            let items = self.list(Stop::Cell)?;
            if items.is_empty() {
                return self.unexpected();
            }
            self.end(&name)?;
            return Ok(Some(single(items)));
        }
        let (environment, array) = match (base, environment(base)) {
            ("array", _) => (
                Environment {
                    open: None,
                    close: None,
                    aligns: self.array_columns()?,
                },
                true,
            ),
            (_, Some(environment)) => (environment, false),
            (_, None) => {
                self.pos = start;
                self.skip_plain_space();
                self.pos += 1;
                self.skip_plain_space();
                let first = self.peek().unwrap_or(' ');
                return self.fail(format!("unexpected \"{first}\"\n  {EXPECTING_ENVIRONMENT}"));
            }
        };
        if !array && matches!(base, "alignat" | "alignedat") {
            self.expect_brace()?;
            self.raw_group()?;
        }
        let spaced_size = array || base == "eqnarray";
        let rows = self.rows(Stop::Cell, spaced_size)?;
        self.end(&name)?;
        let table = Exp::Table {
            aligns: environment.aligns,
            rows,
            cells_in_mrow: false,
        };
        if environment.open.is_none() && environment.close.is_none() {
            return Ok(Some(table));
        }
        Ok(Some(Exp::Fenced {
            open: environment.open.map(Text::const_new),
            body: vec![table],
            close: environment.close.map(Text::const_new),
        }))
    }

    fn expect_brace(&mut self) -> Parsed<()> {
        self.skip_space();
        let found = match self.peek() {
            Some('{') => return Ok(()),
            None => "unexpected eof".to_string(),
            Some(c) => format!("unexpected {}", quoted(c)),
        };
        self.fail(format!("{found}\n  {EXPECTING_COLUMNS}"))
    }

    fn array_columns(&mut self) -> Parsed<Aligns> {
        self.expect_brace()?;
        let start = self.pos;
        let spec: Vec<char> = self.raw_group()?.chars().collect();
        let mut columns: Vec<(&'static str, bool)> = Vec::new();
        let mut i = 0;
        while let Some(&c) = spec.get(i) {
            i += 1;
            match c {
                'l' => columns.push(("left", false)),
                'c' => columns.push(("center", false)),
                'r' => columns.push(("right", false)),
                'p' | '@' => {
                    if c == 'p' {
                        columns.push(("left", false));
                    }
                    if spec.get(i) == Some(&'{') {
                        while spec.get(i).is_some_and(|c| *c != '}') {
                            i += 1;
                        }
                        i += 1;
                    }
                }
                '*' | '{' | '}' | '\\' | '0'..='9' => {
                    self.pos = start;
                    return self.fail("this column description has no conversion");
                }
                _ => {}
            }
        }
        // Columns that are right and left by turns have no padding inside a pair.
        let pairs = !columns.is_empty()
            && columns.len().is_multiple_of(2)
            && columns
                .iter()
                .enumerate()
                .all(|(i, (align, _))| *align == if i % 2 == 0 { "right" } else { "left" });
        for column in &mut columns {
            column.1 = pairs;
        }
        Ok(Aligns::Columns(columns))
    }

    /// The rows of a table up to `\end` (for `Stop::Cell`) or to the closing
    /// brace. The size `[...]` of a row end can come after comments, and
    /// after white space when `spaced_size` is set (`array`, `eqnarray`).
    pub(super) fn rows(&mut self, stop: Stop, spaced_size: bool) -> Parsed<Vec<Row>> {
        let mut rows = Vec::new();
        let mut row = Vec::new();
        loop {
            let cell = if stop == Stop::Cell {
                let later = !row.is_empty();
                match self.list(Stop::Cell) {
                    // In a cell after `&`, Pandoc 3.13 expects only the end of the cell.
                    Err(failure) if later && failure.message.ends_with(EXPECTING_CELL) => {
                        return Err(ParseFailure {
                            column: failure.column,
                            message: format!("unexpected eof\n  {EXPECTING_LATER_CELL}"),
                        });
                    }
                    cell => cell?,
                }
            } else {
                self.substack_line()?
            };
            row.push(cell);
            match self.peek() {
                Some('&') if stop == Stop::Cell => self.pos += 1,
                Some('\\') if self.row_end_len().is_some() => {
                    self.pos += self.row_end_len().unwrap_or(2);
                    let after = self.pos;
                    loop {
                        match self.peek() {
                            Some('%') => {
                                while self.peek().is_some_and(|c| c != '\n') {
                                    self.pos += 1;
                                }
                                self.pos += 1;
                            }
                            Some(c) if spaced_size && is_tex_space(c) => self.pos += 1,
                            _ => break,
                        }
                    }
                    if self.peek() != Some('[') {
                        self.pos = after;
                    } else {
                        while self.peek().is_some_and(|c| c != ']') {
                            self.pos += 1;
                        }
                        self.pos += 1;
                    }
                    rows.push(std::mem::take(&mut row));
                }
                Some('}') if stop == Stop::Brace => {
                    self.pos += 1;
                    break;
                }
                _ => break,
            }
        }
        rows.push(row);
        Ok(rows)
    }

    /// One line of `\substack`: the items up to `\\` or the closing brace.
    fn substack_line(&mut self) -> Parsed<Vec<Exp>> {
        self.enter()?;
        let mut items = Vec::new();
        loop {
            self.skip_space();
            match self.peek() {
                None => return self.fail("unexpected eof"),
                Some('}') => break,
                Some('\\') if self.row_end_len().is_some() => break,
                Some('&') => return self.unexpected(),
                Some('\\') if self.style_switch(Stop::Cell)? => {}
                Some(_) => items.push(self.scripted()?),
            }
        }
        self.depth -= 1;
        Ok(items)
    }

    /// `\end{name}` at the cursor.
    pub(super) fn end(&mut self, name: &str) -> Parsed<()> {
        if !self.at_word("end") {
            return self.unexpected();
        }
        self.pos += 4;
        let start = self.pos;
        let found = self.environment_name()?;
        if found != name.trim() {
            self.pos = start + 1;
            self.skip_plain_space();
            let first = found.chars().next().unwrap_or('}');
            return self.fail(format!(
                "unexpected \"{first}\"\n  expecting white space or \"{}\"",
                name.trim()
            ));
        }
        Ok(())
    }
}

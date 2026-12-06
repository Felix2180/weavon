//! The markup inside CSL JSON strings: a port of `pCslJson` (`Citeproc.Types`)
//! and `renderCslJson` (`Citeproc.CslJson`) of `citeproc` 0.14.1.1.
//!
//! The markup is a small subset of HTML (`<i>`, `<b>`, `<sc>`, some `span`
//! forms) and quotation marks. Text that is not valid markup stays text.
//!
//! The upstream parser backtracks. Its result at a position does not depend
//! on the enclosing markup, so this parser fills tables from the end of the
//! text to the start: the end of the item at each position, and the end of
//! each closing tag search. Time and memory are linear in the text length.

use crate::unicode_class::is_alpha_num;

/// A style that markup gives to its content.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Style {
    /// Quotation marks.
    Quoted,
    /// `<i>`.
    Italic,
    /// Normal font style (only from a style, not from the parser).
    Normal,
    /// `<b>`.
    Bold,
    /// `<u>`.
    Underline,
    /// `<span class="nodecor">`.
    NoDecoration,
    /// `<sc>` or `<span style="font-variant:small-caps;">`.
    SmallCaps,
    /// `<span class="baseline">`.
    Baseline,
    /// `<sup>`.
    Superscript,
    /// `<sub>`.
    Subscript,
    /// `<span class="nocase">`: no case change.
    NoCase,
    /// A span with empty attributes from reference metadata.
    PlainSpan,
}

/// A part of formatted text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Markup {
    /// Plain text.
    Text(String),
    /// Content with a style.
    Styled(Style, Vec<Markup>),
    /// A display block (`csl-` and the class).
    Div(String, Vec<Markup>),
    /// A link.
    Link(String, Vec<Markup>),
}

/// The markup is nested deeper than the depth limit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TooDeep;

/// The closing strings of the tags. The parser adds the four quote closers:
/// the index of a string in [`Parser::closers`] is the closer of a [`Group`].
const TAG_CLOSERS: [&str; 7] = [
    "</i>", "</b>", "</u>", "</span>", "</sup>", "</sub>", "</sc>",
];

/// The quotation marks that open and close a quoted part (`lookupQuotes`):
/// the outer pair and the inner pair.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Quotes {
    /// The outer opening and closing marks.
    pub outer: (String, String),
    /// The inner opening and closing marks.
    pub inner: (String, String),
}

impl Default for Quotes {
    fn default() -> Quotes {
        Quotes {
            outer: ("\u{201C}".into(), "\u{201D}".into()),
            inner: ("\u{2018}".into(), "\u{2019}".into()),
        }
    }
}

const NONE: u32 = u32::MAX;

/// Matches the rest of an opening `span` tag and returns the position after it.
type SpanOpen = fn(&Parser, usize) -> Option<usize>;

#[derive(Debug, Clone, Copy)]
enum Item {
    /// Plain text from `start` to `end`. `apostrophe` is the position of an
    /// apostrophe that becomes `’`.
    Text {
        end: usize,
        apostrophe: Option<usize>,
    },
    /// Styled content from `start` to `content_end`, then the closer to `end`.
    Group {
        style: Style,
        start: usize,
        content_end: usize,
        end: usize,
    },
    /// One special character.
    Symbol { end: usize },
}

impl Item {
    fn end(self) -> usize {
        match self {
            Item::Text { end, .. } | Item::Group { end, .. } | Item::Symbol { end } => end,
        }
    }
}

struct Parser {
    chars: Vec<char>,
    /// The tag closers, then the closers of `"`, `'`, the outer and the inner quotes.
    closers: Vec<Vec<char>>,
    /// The quote openers and the index of their closers, in the order of `pOpenQuote`.
    openers: Vec<(Vec<char>, usize)>,
    /// The characters of the four quote strings (`P.inClass`, with its ranges).
    quote_class: Vec<(char, char)>,
    /// For each position: the end of the run of letters and digits that are not special.
    word_end: Vec<u32>,
    /// For each position: the end of the run of other characters that are not special.
    other_end: Vec<u32>,
    /// For each position: the end of the run of letters and digits.
    alnum_end: Vec<u32>,
    /// For each position: the end of the item there.
    item_end: Vec<u32>,
    /// For each closer and position: the end of the closer that `manyTill` finds.
    till: Vec<Vec<u32>>,
}

/// Parses the markup of a CSL JSON string with the default quotation marks
/// (`parseCslJson mempty`, the form of reference values).
///
/// Groups deeper than `max_depth` give [`TooDeep`].
pub fn parse(text: &str, max_depth: usize) -> Result<Vec<Markup>, TooDeep> {
    parse_with_quotes(text, &Quotes::default(), max_depth)
}

/// Parses the markup of a text with the quotation marks of a locale
/// (`parseCslJson locale`, the form of style text).
///
/// Groups deeper than `max_depth` give [`TooDeep`].
pub fn parse_with_quotes(
    text: &str,
    quotes: &Quotes,
    max_depth: usize,
) -> Result<Vec<Markup>, TooDeep> {
    let parser = Parser::new(text, quotes);
    parser.build(0, parser.chars.len(), max_depth)
}

/// The characters of `P.inClass`: `a-b` is a range.
fn char_class(text: &str) -> Vec<(char, char)> {
    let chars: Vec<char> = text.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while let Some(&c) = chars.get(i) {
        if let Some(&[_, '-', end]) = chars.get(i..i + 3) {
            out.push((c, end));
            i += 3;
        } else {
            out.push((c, c));
            i += 1;
        }
    }
    out
}

fn is_apostrophe(c: char) -> bool {
    c == '\'' || c == '\u{2019}'
}

fn is_space_char(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n' | '\r')
}

fn to_u32(value: usize) -> u32 {
    u32::try_from(value).unwrap_or(NONE)
}

fn from_u32(value: u32) -> Option<usize> {
    (value != NONE).then_some(value as usize)
}

impl Parser {
    fn new(text: &str, quotes: &Quotes) -> Parser {
        let chars: Vec<char> = text.chars().collect();
        let n = chars.len();
        let mut closers: Vec<Vec<char>> = TAG_CLOSERS.iter().map(|t| t.chars().collect()).collect();
        let quote_pairs = [
            ("\"", "\""),
            ("'", "'"),
            (quotes.outer.0.as_str(), quotes.outer.1.as_str()),
            (quotes.inner.0.as_str(), quotes.inner.1.as_str()),
        ];
        let mut openers = Vec::new();
        for (open, close) in quote_pairs {
            // An empty opener would give an item of no length: the oracle
            // does not end for it.
            if !open.is_empty() {
                openers.push((open.chars().collect(), closers.len()));
            }
            closers.push(close.chars().collect());
        }
        let quote_class = char_class(&format!(
            "{}{}{}{}",
            quotes.outer.0, quotes.outer.1, quotes.inner.0, quotes.inner.1
        ));
        let mut parser = Parser {
            word_end: vec![to_u32(n); n + 1],
            other_end: vec![to_u32(n); n + 1],
            alnum_end: vec![to_u32(n); n + 1],
            item_end: vec![NONE; n + 1],
            till: vec![vec![NONE; n + 1]; closers.len()],
            chars,
            closers,
            openers,
            quote_class,
        };
        let get_u32 = |v: &[u32], i: usize| v.get(i).copied().unwrap_or(NONE);
        let set_u32 = |v: &mut [u32], i: usize, val: u32| {
            if let Some(slot) = v.get_mut(i) {
                *slot = val;
            }
        };
        for p in (0..n).rev() {
            let Some(&c) = parser.chars.get(p) else {
                continue;
            };
            let alnum = is_alpha_num(c);
            let special = parser.is_special(c);
            let we = if alnum && !special {
                get_u32(&parser.word_end, p + 1)
            } else {
                to_u32(p)
            };
            set_u32(&mut parser.word_end, p, we);
            let oe = if !alnum && !special {
                get_u32(&parser.other_end, p + 1)
            } else {
                to_u32(p)
            };
            set_u32(&mut parser.other_end, p, oe);
            let ae = if alnum {
                get_u32(&parser.alnum_end, p + 1)
            } else {
                to_u32(p)
            };
            set_u32(&mut parser.alnum_end, p, ae);
            let item_end = parser.item(p).end();
            set_u32(&mut parser.item_end, p, to_u32(item_end));
            for closer in 0..parser.closers.len() {
                let Some(closer_chars) = parser.closers.get(closer) else {
                    continue;
                };
                let val = if parser.starts_with_chars(p, closer_chars) {
                    to_u32(p + closer_chars.len())
                } else {
                    parser
                        .till
                        .get(closer)
                        .and_then(|t| t.get(item_end))
                        .copied()
                        .unwrap_or(NONE)
                };
                if let Some(slot) = parser.till.get_mut(closer).and_then(|t| t.get_mut(p)) {
                    *slot = val;
                }
            }
        }
        parser
    }

    fn is_special(&self, c: char) -> bool {
        matches!(c, '<' | '>' | '\'' | '"' | '\u{2019}')
            || (!c.is_ascii()
                && (self.quote_class.iter().any(|(a, b)| (*a..=*b).contains(&c))
                    || superscript(c).is_some()))
    }

    fn starts_with(&self, p: usize, text: &str) -> bool {
        (p..)
            .zip(text.chars())
            .all(|(q, c)| self.chars.get(q) == Some(&c))
    }

    fn starts_with_chars(&self, p: usize, text: &[char]) -> bool {
        self.chars
            .get(p..p + text.len())
            .is_some_and(|slice| slice == text)
    }

    /// Matches a literal and returns the position after it.
    fn literal(&self, p: usize, text: &str) -> Option<usize> {
        self.starts_with(p, text).then(|| p + text.chars().count())
    }

    fn skip_space(&self, mut p: usize) -> usize {
        while self.chars.get(p).copied().is_some_and(is_space_char) {
            p += 1;
        }
        p
    }

    /// The content between an opening string that ends at `start` and a closer.
    fn group(&self, style: Style, start: usize, closer: usize) -> Option<Item> {
        let end = from_u32(*self.till.get(closer)?.get(start)?)?;
        let closer_len = self.closers.get(closer)?.len();
        Some(Item::Group {
            style,
            start,
            content_end: end - closer_len,
            end,
        })
    }

    /// The item at position `p < len`, in the order of `P.choice` of `pCslJson`.
    fn item(&self, p: usize) -> Item {
        if let Some(item) = self.text(p) {
            return item;
        }
        if let Some(item) = self.quoted(p) {
            return item;
        }
        if let Some(item) = self.tag(p) {
            return item;
        }
        Item::Symbol { end: p + 1 }
    }

    fn text(&self, p: usize) -> Option<Item> {
        let word_end = self.word_end.get(p).copied().unwrap_or(0) as usize;
        if word_end > p {
            let apostrophe = self
                .chars
                .get(word_end)
                .copied()
                .filter(|c| is_apostrophe(*c))
                .map(|_| word_end)
                .filter(|q| self.alnum_end.get(q + 1).copied().unwrap_or(0) as usize > q + 1);
            return Some(match apostrophe {
                Some(q) => Item::Text {
                    end: self.alnum_end.get(q + 1).copied().unwrap_or(0) as usize,
                    apostrophe: Some(q),
                },
                None => Item::Text {
                    end: word_end,
                    apostrophe: None,
                },
            });
        }
        let other_end = self.other_end.get(p).copied().unwrap_or(0) as usize;
        (other_end > p).then_some(Item::Text {
            end: other_end,
            apostrophe: None,
        })
    }

    /// `pCslQuoted`: the first opener that matches decides.
    fn quoted(&self, p: usize) -> Option<Item> {
        let (open, closer) = self
            .openers
            .iter()
            .find(|(open, _)| self.starts_with_chars(p, open))?;
        let start = p + open.len();
        let next = *self.chars.get(start)?;
        if is_space_char(next) || self.closers.get(*closer).is_some_and(|c| c == &[next]) {
            return None;
        }
        self.group(Style::Quoted, start, *closer)
    }

    fn tag(&self, p: usize) -> Option<Item> {
        const SIMPLE: [(&str, Style, usize); 6] = [
            ("<i>", Style::Italic, 0),
            ("<b>", Style::Bold, 1),
            ("<u>", Style::Underline, 2),
            ("<sup>", Style::Superscript, 4),
            ("<sub>", Style::Subscript, 5),
            ("<sc>", Style::SmallCaps, 6),
        ];
        if self.chars.get(p) != Some(&'<') {
            return None;
        }
        for (open, style, closer) in SIMPLE {
            if let Some(item) = self
                .literal(p, open)
                .and_then(|start| self.group(style, start, closer))
            {
                return Some(item);
            }
        }
        let after_span = self.skip_space(self.literal(p, "<span")?);
        let spans: [(Style, SpanOpen); 4] = [
            (Style::NoDecoration, |s, q| {
                s.class_span(q, "class=\"nodecor\"")
            }),
            (Style::SmallCaps, Parser::small_caps_span),
            (Style::Baseline, |s, q| s.literal(q, "class=\"baseline\">")),
            (Style::NoCase, |s, q| s.class_span(q, "class=\"nocase\"")),
        ];
        spans.iter().find_map(|(style, open)| {
            open(self, after_span).and_then(|start| self.group(*style, start, 3))
        })
    }

    fn class_span(&self, p: usize, class: &str) -> Option<usize> {
        let q = self.skip_space(self.literal(p, class)?);
        self.literal(q, ">")
    }

    fn small_caps_span(&self, p: usize) -> Option<usize> {
        let q = self.skip_space(self.literal(p, "style=\"font-variant:")?);
        let q = self.skip_space(self.literal(q, "small-caps;")?);
        let q = self.skip_space(self.literal(q, "\"")?);
        self.literal(q, ">")
    }

    fn build(&self, mut p: usize, end: usize, depth: usize) -> Result<Vec<Markup>, TooDeep> {
        let mut out = Vec::new();
        while p < end {
            let item = self.item(p);
            match item {
                Item::Text { end, apostrophe } => {
                    let mut text: String = self
                        .chars
                        .get(p..end)
                        .unwrap_or(&[])
                        .iter()
                        .enumerate()
                        .map(|(i, c)| {
                            if Some(p + i) == apostrophe {
                                '\u{2019}'
                            } else {
                                *c
                            }
                        })
                        .collect();
                    add_narrow_space(&mut text);
                    out.push(Markup::Text(text));
                }
                Item::Symbol { .. } => {
                    if let Some(&c) = self.chars.get(p) {
                        let c = if is_apostrophe(c) { '\u{2019}' } else { c };
                        out.push(Markup::Text(c.to_string()));
                    }
                }
                Item::Group {
                    style,
                    start,
                    content_end,
                    ..
                } => {
                    let inner = depth.checked_sub(1).ok_or(TooDeep)?;
                    out.push(Markup::Styled(
                        style,
                        self.build(start, content_end, inner)?,
                    ));
                }
            }
            p = item.end();
        }
        Ok(out)
    }
}

fn add_narrow_space(text: &mut String) {
    if !text.contains([' ']) {
        return;
    }
    let replaced = text
        .replace("\u{AB} ", "\u{AB}\u{202F}")
        .replace(" \u{BB}", "\u{202F}\u{BB}")
        .replace(" !", "\u{202F}!")
        .replace(" ?", "\u{202F}?")
        .replace(" ;", "\u{202F};");
    *text = replaced;
}

/// Renders markup as a CSL JSON string (`renderCslJson False` with the
/// default locale).
///
/// The walk keeps its pending work on the heap, so a deep tree cannot
/// overflow the stack.
pub fn render(markup: &[Markup]) -> String {
    const NORMAL_STYLE: &str = "<span style=\"font-style:normal;\">";
    let mut out = String::new();
    let top = Context {
        outer_quotes: true,
        italics: true,
        bold: true,
        small_caps: true,
    };
    let mut work: Vec<Step<'_>> = markup.iter().rev().map(|m| Step::Node(m, top)).collect();
    while let Some(step) = work.pop() {
        let (markup, c) = match step {
            Step::Close(close) => {
                out.push_str(close);
                continue;
            }
            Step::Node(markup, c) => (markup, c),
        };
        let (parts, inner, close) = match markup {
            Markup::Text(text) => {
                let mut chars = text.chars();
                match (chars.next().and_then(superscript), chars.next()) {
                    (Some(base), None) => {
                        out.push_str("<sup>");
                        out.push_str(base);
                        out.push_str("</sup>");
                    }
                    _ => out.push_str(text),
                }
                continue;
            }
            Markup::Styled(style, parts) => {
                let (open, inner, close): (&str, Context, &str) = match style {
                    Style::Quoted if c.outer_quotes => (
                        "\u{201C}",
                        Context {
                            outer_quotes: false,
                            ..c
                        },
                        "\u{201D}",
                    ),
                    Style::Quoted => (
                        "\u{2018}",
                        Context {
                            outer_quotes: true,
                            ..c
                        },
                        "\u{2019}",
                    ),
                    Style::Normal if c.italics => ("", c, ""),
                    Style::NoCase => ("", c, ""),
                    Style::Normal => (NORMAL_STYLE, c, "</span>"),
                    Style::Italic if c.italics => (
                        "<i>",
                        Context {
                            italics: false,
                            ..c
                        },
                        "</i>",
                    ),
                    Style::Italic => (NORMAL_STYLE, Context { italics: true, ..c }, "</span>"),
                    Style::Bold if c.bold => ("<b>", Context { bold: false, ..c }, "</b>"),
                    Style::Bold => (
                        "<span style=\"font-weight:normal;\">",
                        Context { bold: true, ..c },
                        "</span>",
                    ),
                    Style::Underline => ("<u>", c, "</u>"),
                    Style::NoDecoration => {
                        out.push_str("<span style=\"");
                        if !c.small_caps {
                            out.push_str("font-variant:normal;");
                        }
                        if !c.bold {
                            out.push_str("font-weight:normal;");
                        }
                        if !c.italics {
                            out.push_str("font-style:normal;");
                        }
                        ("\">", c, "</span>")
                    }
                    Style::SmallCaps if c.small_caps => (
                        "<span style=\"font-variant:small-caps;\">",
                        Context {
                            small_caps: false,
                            ..c
                        },
                        "</span>",
                    ),
                    Style::SmallCaps => (
                        "<span style=\"font-variant:normal;\">",
                        Context {
                            small_caps: true,
                            ..c
                        },
                        "</span>",
                    ),
                    Style::Superscript => ("<sup>", c, "</sup>"),
                    Style::Subscript => ("<sub>", c, "</sub>"),
                    Style::Baseline => ("<span class=\"baseline\">", c, "</span>"),
                    Style::PlainSpan => ("", c, ""),
                };
                out.push_str(open);
                (parts, inner, close)
            }
            Markup::Div(class, parts) => {
                out.push_str(&format!("<div class=\"csl-{class}\">"));
                (parts, c, "</div>")
            }
            Markup::Link(url, parts) => {
                out.push_str(&format!("<a href=\"{url}\">"));
                (parts, c, "</a>")
            }
        };
        work.push(Step::Close(close));
        work.extend(parts.iter().rev().map(|m| Step::Node(m, inner)));
    }
    out
}

#[derive(Debug, Clone, Copy)]
struct Context {
    outer_quotes: bool,
    italics: bool,
    bold: bool,
    small_caps: bool,
}

/// Pending work of [`render`].
enum Step<'a> {
    Node(&'a Markup, Context),
    Close(&'static str),
}

/// Drops the children on the heap: the derived drop recurses once for each level.
impl Drop for Markup {
    fn drop(&mut self) {
        let mut pending = take_children(self);
        while let Some(mut markup) = pending.pop() {
            pending.append(&mut take_children(&mut markup));
        }
    }
}

fn take_children(markup: &mut Markup) -> Vec<Markup> {
    match markup {
        Markup::Text(_) => Vec::new(),
        Markup::Styled(_, parts) | Markup::Div(_, parts) | Markup::Link(_, parts) => {
            std::mem::take(parts)
        }
    }
}

/// The plain character of a superscript character (`superscriptChars`).
fn superscript(c: char) -> Option<&'static str> {
    SUPERSCRIPTS
        .binary_search_by_key(&c, |&(key, _)| key)
        .ok()
        .and_then(|index| SUPERSCRIPTS.get(index))
        .map(|&(_, span)| superscript_text(span))
}

/// A string of `SUPERSCRIPT_TEXT`: its start and end byte offsets.
type Span = (u16, u16);

fn superscript_text((start, end): Span) -> &'static str {
    SUPERSCRIPT_TEXT
        .get(usize::from(start)..usize::from(end))
        .unwrap_or_default()
}

/// The text of `SUPERSCRIPTS`.
const SUPERSCRIPT_TEXT: &str = concat!(
    "\u{1D02}\u{1D16}\u{1D17}\u{1D1D}\u{1D25}\u{2212}\u{4E00}\u{4E01}\u{4E09}\u{4E0A}\u{4E0B}",
    "\u{4E19}\u{4E2D}\u{4E59}\u{4E8C}\u{4EBA}\u{56DB}\u{5730}\u{5929}\u{7532}SMTM\u{C6}",
    "\u{14B}\u{18E}\u{222}\u{250}\u{251}\u{254}\u{259}\u{25B}\u{25C}\u{263}\u{266}\u{26F}",
    "\u{279}\u{27B}\u{281}\u{294}\u{295}\u{3B2}\u{3B3}\u{3B4}\u{3C6}\u{3C7}\u{648}\u{64A}()+0",
    "123456789=ABDEGHIJKLNOPRUWabdeghijklmnoprstuvwxy",
);

/// `superscriptChars` of `Citeproc.Types`, sorted by the first column.
static SUPERSCRIPTS: [(char, Span); 104] = [
    ('\u{00AA}', (144, 145)),
    ('\u{00B2}', (119, 120)),
    ('\u{00B3}', (120, 121)),
    ('\u{00B9}', (118, 119)),
    ('\u{00BA}', (156, 157)),
    ('\u{02B0}', (149, 150)),
    ('\u{02B1}', (86, 88)),
    ('\u{02B2}', (151, 152)),
    ('\u{02B3}', (158, 159)),
    ('\u{02B4}', (90, 92)),
    ('\u{02B5}', (92, 94)),
    ('\u{02B6}', (94, 96)),
    ('\u{02B7}', (163, 164)),
    ('\u{02B8}', (165, 166)),
    ('\u{02C0}', (96, 98)),
    ('\u{02C1}', (98, 100)),
    ('\u{02E0}', (84, 86)),
    ('\u{02E1}', (153, 154)),
    ('\u{02E2}', (159, 160)),
    ('\u{02E3}', (164, 165)),
    ('\u{02E4}', (98, 100)),
    ('\u{06E5}', (110, 112)),
    ('\u{06E6}', (112, 114)),
    ('\u{1D2C}', (128, 129)),
    ('\u{1D2D}', (64, 66)),
    ('\u{1D2E}', (129, 130)),
    ('\u{1D30}', (130, 131)),
    ('\u{1D31}', (131, 132)),
    ('\u{1D32}', (68, 70)),
    ('\u{1D33}', (132, 133)),
    ('\u{1D34}', (133, 134)),
    ('\u{1D35}', (134, 135)),
    ('\u{1D36}', (135, 136)),
    ('\u{1D37}', (136, 137)),
    ('\u{1D38}', (137, 138)),
    ('\u{1D39}', (61, 62)),
    ('\u{1D3A}', (138, 139)),
    ('\u{1D3C}', (139, 140)),
    ('\u{1D3D}', (70, 72)),
    ('\u{1D3E}', (140, 141)),
    ('\u{1D3F}', (141, 142)),
    ('\u{1D40}', (62, 63)),
    ('\u{1D41}', (142, 143)),
    ('\u{1D42}', (143, 144)),
    ('\u{1D43}', (144, 145)),
    ('\u{1D44}', (72, 74)),
    ('\u{1D45}', (74, 76)),
    ('\u{1D46}', (0, 3)),
    ('\u{1D47}', (145, 146)),
    ('\u{1D48}', (146, 147)),
    ('\u{1D49}', (147, 148)),
    ('\u{1D4A}', (78, 80)),
    ('\u{1D4B}', (80, 82)),
    ('\u{1D4C}', (82, 84)),
    ('\u{1D4D}', (148, 149)),
    ('\u{1D4F}', (152, 153)),
    ('\u{1D50}', (154, 155)),
    ('\u{1D51}', (66, 68)),
    ('\u{1D52}', (156, 157)),
    ('\u{1D53}', (76, 78)),
    ('\u{1D54}', (3, 6)),
    ('\u{1D55}', (6, 9)),
    ('\u{1D56}', (157, 158)),
    ('\u{1D57}', (160, 161)),
    ('\u{1D58}', (161, 162)),
    ('\u{1D59}', (9, 12)),
    ('\u{1D5A}', (88, 90)),
    ('\u{1D5B}', (162, 163)),
    ('\u{1D5C}', (12, 15)),
    ('\u{1D5D}', (100, 102)),
    ('\u{1D5E}', (102, 104)),
    ('\u{1D5F}', (104, 106)),
    ('\u{1D60}', (106, 108)),
    ('\u{1D61}', (108, 110)),
    ('\u{2070}', (117, 118)),
    ('\u{2071}', (150, 151)),
    ('\u{2074}', (121, 122)),
    ('\u{2075}', (122, 123)),
    ('\u{2076}', (123, 124)),
    ('\u{2077}', (124, 125)),
    ('\u{2078}', (125, 126)),
    ('\u{2079}', (126, 127)),
    ('\u{207A}', (116, 117)),
    ('\u{207B}', (15, 18)),
    ('\u{207C}', (127, 128)),
    ('\u{207D}', (114, 115)),
    ('\u{207E}', (115, 116)),
    ('\u{207F}', (155, 156)),
    ('\u{2120}', (60, 62)),
    ('\u{2122}', (62, 64)),
    ('\u{3192}', (18, 21)),
    ('\u{3193}', (42, 45)),
    ('\u{3194}', (24, 27)),
    ('\u{3195}', (48, 51)),
    ('\u{3196}', (27, 30)),
    ('\u{3197}', (36, 39)),
    ('\u{3198}', (30, 33)),
    ('\u{3199}', (57, 60)),
    ('\u{319A}', (39, 42)),
    ('\u{319B}', (33, 36)),
    ('\u{319C}', (21, 24)),
    ('\u{319D}', (54, 57)),
    ('\u{319E}', (51, 54)),
    ('\u{319F}', (45, 48)),
];

#[cfg(test)]
mod tests {
    use super::*;

    fn text(t: &str) -> Markup {
        Markup::Text(t.into())
    }

    fn styled(style: Style, parts: Vec<Markup>) -> Markup {
        Markup::Styled(style, parts)
    }

    fn round_trip(input: &str) -> String {
        render(&parse(input, 128).unwrap())
    }

    #[test]
    fn the_superscript_table_is_sorted() {
        assert!(SUPERSCRIPTS.windows(2).all(|w| w[0].0 < w[1].0));
        let mut fp: u64 = 0xcbf2_9ce4_8422_2325;
        for &(c, span) in &SUPERSCRIPTS {
            let s = SUPERSCRIPT_TEXT
                .get(usize::from(span.0)..usize::from(span.1))
                .expect("valid span");
            assert_eq!(superscript(c), Some(s));
            for byte in u32::from(c).to_le_bytes().into_iter().chain([0xFF]) {
                fp = (fp ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
            }
            for byte in s.bytes().chain([0xFF]) {
                fp = (fp ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
            }
        }
        assert_eq!(fp, 0x8de7_763a_317e_8ec6);
        assert_eq!(superscript('a'), None);
    }

    #[test]
    fn tags_give_styles() {
        assert_eq!(
            parse("<i>a</i><b>b</b>", 128).unwrap(),
            vec![
                styled(Style::Italic, vec![text("a")]),
                styled(Style::Bold, vec![text("b")])
            ]
        );
        assert_eq!(
            parse("<span  class=\"nocase\" >n</span>", 128).unwrap(),
            vec![styled(Style::NoCase, vec![text("n")])]
        );
        assert_eq!(
            parse("<span class=\"baseline\">x</span>", 128).unwrap(),
            vec![styled(Style::Baseline, vec![text("x")])]
        );
    }

    #[test]
    fn quotes_and_apostrophes() {
        assert_eq!(parse("don't", 128).unwrap(), vec![text("don\u{2019}t")]);
        assert_eq!(
            parse("\" x\"", 128).unwrap(),
            vec![text("\""), text(" "), text("x"), text("\"")]
        );
        assert_eq!(parse("\"\"", 128).unwrap(), vec![text("\""), text("\"")]);
        assert_eq!(
            parse("'a'", 128).unwrap(),
            vec![styled(Style::Quoted, vec![text("a")])]
        );
    }

    #[test]
    fn unclosed_tags_are_text() {
        assert_eq!(
            parse("<i>open", 128).unwrap(),
            vec![text("<"), text("i"), text(">"), text("open")]
        );
    }

    #[test]
    fn rendering_matches_the_oracle() {
        // Oracle: `pandoc -f csljson -t csljson` of each title.
        assert_eq!(
            round_trip("<sc>c</sc>"),
            "<span style=\"font-variant:small-caps;\">c</span>"
        );
        assert_eq!(
            round_trip("\"q 'in' q\""),
            "\u{201C}q \u{2018}in\u{2019} q\u{201D}"
        );
        assert_eq!(
            round_trip("x ; y ? z ! \u{AB} w \u{BB}"),
            "x\u{202F}; y\u{202F}? z\u{202F}! \u{AB}\u{202F}w\u{202F}\u{BB}"
        );
        assert_eq!(round_trip("\u{B2}"), "<sup>2</sup>");
        assert_eq!(round_trip("a\u{B2}"), "a<sup>2</sup>");
        assert_eq!(
            round_trip("<i><i>nest</i></i>"),
            "<i><span style=\"font-style:normal;\">nest</span></i>"
        );
        assert_eq!(round_trip("<span class=\"nocase\">n</span>"), "n");
    }

    #[test]
    fn rendering_of_each_style() {
        let all = |style| render(&[styled(style, vec![styled(style, vec![text("x")])])]);
        assert_eq!(all(Style::Normal), "x");
        assert_eq!(
            render(&[styled(
                Style::Italic,
                vec![styled(Style::Normal, vec![text("x")])]
            )]),
            "<i><span style=\"font-style:normal;\">x</span></i>"
        );
        assert_eq!(
            all(Style::Bold),
            "<b><span style=\"font-weight:normal;\">x</span></b>"
        );
        assert_eq!(
            all(Style::SmallCaps),
            "<span style=\"font-variant:small-caps;\"><span style=\"font-variant:normal;\">x</span></span>"
        );
        assert_eq!(all(Style::Underline), "<u><u>x</u></u>");
        assert_eq!(all(Style::Superscript), "<sup><sup>x</sup></sup>");
        assert_eq!(all(Style::Subscript), "<sub><sub>x</sub></sub>");
        assert_eq!(
            all(Style::Baseline),
            "<span class=\"baseline\"><span class=\"baseline\">x</span></span>"
        );
        assert_eq!(
            all(Style::NoDecoration),
            "<span style=\"\"><span style=\"\">x</span></span>"
        );
        assert_eq!(
            render(&[styled(
                Style::Italic,
                vec![styled(
                    Style::Bold,
                    vec![styled(
                        Style::SmallCaps,
                        vec![styled(Style::NoDecoration, vec![text("x")])]
                    )]
                )]
            )]),
            "<i><b><span style=\"font-variant:small-caps;\"><span style=\"font-variant:normal;font-weight:normal;font-style:normal;\">x</span></span></b></i>"
        );
        assert_eq!(
            render(&[
                Markup::Div("block".into(), vec![text("d")]),
                Markup::Link("u".into(), vec![text("l")])
            ]),
            "<div class=\"csl-block\">d</div><a href=\"u\">l</a>"
        );
    }

    #[test]
    fn depth_beyond_the_limit_is_an_error() {
        let deep = format!("{}x{}", "<b>".repeat(5), "</b>".repeat(5));
        assert!(parse(&deep, 5).is_ok());
        assert_eq!(parse(&deep, 4), Err(TooDeep));
    }
}

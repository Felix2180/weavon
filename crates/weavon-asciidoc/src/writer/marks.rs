//! Native mode: the choice between the constrained mark (`_a_`) and the
//! unconstrained mark (`__a__`) of a format.
//!
//! The rule follows the quote substitutions of Asciidoctor 2.0.26
//! (`QUOTE_SUBS` in `lib/asciidoctor.rb`). A constrained mark works only when
//! the character before it is not a word character and not `;`, `:` or `}`,
//! the character after it is not a word character, and the text in it does
//! not start or end with whitespace. Asciidoctor replaces the formats one
//! kind at a time, in a fixed order, so a format that it replaced earlier
//! shows the edge of an HTML tag or a character reference to a later one.
//! An unconstrained mark works everywhere except after the `[text]` of a
//! macro, which Asciidoctor then reads as the role of the format.
//! `tools/asciidoc-grid/grid.py` checks the rule with Asciidoctor.

use weavon_ast::ucd::{GeneralCategory, general_category_15_1};
use weavon_ast::{Block, Inline, MathType};

/// The place of a format kind in the order of the quote substitutions.
pub(super) const STRONG: u8 = 0;
pub(super) const QUOTE: u8 = 1;
pub(super) const CODE: u8 = 3;
pub(super) const EMPH: u8 = 4;
pub(super) const MARK: u8 = 5;
pub(super) const SCRIPT: u8 = 6;

/// What Asciidoctor sees at one edge of a written inline.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Edge {
    Text(char),
    /// The mark of a format. After Asciidoctor replaces the format, a format
    /// of a later kind sees `done` in place of `mark`. `parent` marks the
    /// edge of the format that holds the item.
    Mark {
        order: u8,
        mark: char,
        done: char,
        parent: bool,
    },
    /// The `]` of a macro with text in its brackets. `guard` is the
    /// character before the `[`.
    Bracket(char),
}

impl Edge {
    pub(super) fn format(order: u8, mark: char, at_end: bool) -> Self {
        let done = match (order == QUOTE, at_end) {
            (true, false) => '&',
            (true, true) => ';',
            (false, false) => '<',
            (false, true) => '>',
        };
        Edge::Mark {
            order,
            mark,
            done,
            parent: false,
        }
    }

    fn parent(self) -> Self {
        match self {
            Edge::Mark {
                order, mark, done, ..
            } => Edge::Mark {
                order,
                mark,
                done,
                parent: true,
            },
            edge => edge,
        }
    }

    fn seen_by(self, order: u8) -> char {
        match self {
            Edge::Text(ch) => ch,
            Edge::Bracket(_) => ']',
            Edge::Mark { order: o, done, .. } if o < order => done,
            Edge::Mark { mark, .. } => mark,
        }
    }
}

/// The edges next to an inline list: the item before its first item and the
/// item after its last item. `None` is the start or end of the text.
#[derive(Clone, Copy, Default)]
pub(super) struct Around {
    pub(super) before: Option<Edge>,
    pub(super) after: Option<Edge>,
    /// The marks that an enclosing format opens in the unconstrained form,
    /// as bits of [`bit`]. An unconstrained mark inside the same
    /// unconstrained mark closes the outer format.
    open: u8,
}

impl Around {
    /// The edges that the first and the last item of a format body see,
    /// when the format has the mark `mark` in the form `form`.
    pub(super) fn inside(self, order: u8, mark: char, form: Form) -> Around {
        let unconstrained = if form == Form::Constrained {
            0
        } else {
            bit(mark)
        };
        Around {
            before: Some(Edge::format(order, mark, true).parent()),
            after: Some(Edge::format(order, mark, false).parent()),
            open: self.open | unconstrained,
        }
    }
}

fn bit(mark: char) -> u8 {
    match mark {
        '*' => 1,
        '_' => 2,
        '#' => 4,
        '`' => 8,
        _ => 0,
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Form {
    Constrained,
    Unconstrained,
    /// Unconstrained after `{empty}`, which ends the `[text]` of a macro.
    Separated,
}

/// A format kind: its place in the order and its mark character.
#[derive(Clone, Copy)]
pub(super) struct Kind {
    pub(super) order: u8,
    pub(super) mark: char,
    /// The format starts with its own `[role]`, so a macro before it
    /// cannot give it one.
    pub(super) role: bool,
}

/// Selects the form that Asciidoctor reads as `kind`, the shorter one when
/// both work.
pub(super) fn form(kind: Kind, around: Around, body: Body) -> Form {
    let Kind { order, mark, role } = kind;
    let breaks = |ch: char| {
        is_word(ch)
            || matches!(ch, ';' | ':' | '}' | '&')
            || mark == '`' && matches!(ch, '"' | '\'' | '`')
    };
    // Asciidoctor cannot nest a kind in the same kind, so the edge of a
    // parent with the same mark does not count.
    let own = |edge: Option<Edge>| match edge {
        Some(Edge::Mark {
            parent: true,
            mark: m,
            ..
        }) if m == mark => None,
        edge => edge,
    };
    let before = match own(around.before) {
        None => true,
        Some(Edge::Bracket(guard)) if !role => breaks(guard),
        Some(edge) => {
            let ch = edge.seen_by(order);
            !breaks(ch) && ch != mark
        }
    };
    let after = if body.moved {
        Some(Edge::Text(' '))
    } else {
        own(around.after)
    };
    let after = after.is_none_or(|edge| {
        let ch = edge.seen_by(order);
        !(is_word(ch) || ch == mark || mark == '`' && matches!(ch, '"' | '\''))
    });
    // `\S` of Ruby: only ASCII whitespace is a space.
    let content = [body.first, body.last].into_iter().flatten().all(|edge| {
        let ch = edge.seen_by(order);
        !matches!(ch, ' ' | '\t' | '\n' | '\u{b}' | '\u{c}' | '\r')
    });
    if before && after && content || around.open & bit(mark) != 0 {
        Form::Constrained
    } else if !role && matches!(around.before, Some(Edge::Bracket(_))) {
        Form::Separated
    } else {
        Form::Unconstrained
    }
}

/// The edges of the first and the last written item of a format body.
#[derive(Clone, Copy)]
pub(super) struct Body {
    pub(super) first: Option<Edge>,
    pub(super) last: Option<Edge>,
    /// The writer moves trailing spaces of the body out of the format.
    pub(super) moved: bool,
}

/// True when the `[text]` of a macro ends right before the format.
pub(super) fn after_bracket(around: Around) -> bool {
    matches!(around.before, Some(Edge::Bracket(_)))
}

/// `\p{Word}` of Ruby, or a wider set: a wider set only selects the
/// unconstrained form more often.
fn is_word(ch: char) -> bool {
    ch.is_alphanumeric()
        || matches!(ch, '\u{200c}' | '\u{200d}')
        || matches!(
            general_category_15_1(ch),
            GeneralCategory::NonSpacingMark
                | GeneralCategory::SpacingCombiningMark
                | GeneralCategory::EnclosingMark
                | GeneralCategory::ConnectorPunctuation
        )
}

/// Settings that change the written edges of an inline.
#[derive(Clone, Copy)]
pub(super) struct Edges {
    pub(super) in_link: bool,
    pub(super) in_table: bool,
}

impl Edges {
    /// The edges of the first and the last written item of `inlines`.
    /// With `chomped`, the last edge skips trailing spaces, which the
    /// writer moves out of the format.
    pub(super) fn of(self, inlines: &[Inline], chomped: bool) -> Body {
        let first = inlines.iter().find_map(|item| self.edge(item, false));
        // The body moves its trailing spaces out, with the trailing spaces
        // that its last format moved out.
        let last = inlines
            .iter()
            .rev()
            .skip_while(|item| chomped && matches!(item, Inline::Space | Inline::SoftBreak))
            .find_map(|item| {
                if chomped {
                    self.mark_edge(item, true)
                } else {
                    self.edge(item, true)
                }
            });
        let moved = chomped && ends_in_space(inlines);
        Body { first, last, moved }
    }

    /// The edges of each item of `inlines`, each with the edges of its
    /// written neighbours. An item that writes nothing is skipped.
    pub(super) fn around(self, inlines: &[Inline], outer: Around) -> Vec<Around> {
        let mut out = vec![outer; inlines.len()];
        let mut before = outer.before;
        for (item, slot) in inlines.iter().zip(out.iter_mut()) {
            slot.before = before;
            before = self.edge(item, true).or(before);
        }
        let mut after = outer.after;
        for (item, slot) in inlines.iter().zip(out.iter_mut()).rev() {
            slot.after = after;
            after = self.edge(item, false).or(after);
        }
        out
    }

    pub(super) fn edge(self, inline: &Inline, at_end: bool) -> Option<Edge> {
        if at_end && moves_space(inline) {
            Some(Edge::Text(' '))
        } else {
            self.mark_edge(inline, at_end)
        }
    }

    /// The edge of `inline` before the writer moves trailing spaces out.
    fn mark_edge(self, inline: &Inline, at_end: bool) -> Option<Edge> {
        let format = |order, mark| Some(Edge::format(order, mark, at_end));
        let pick = |open, close| if at_end { close } else { open };
        let text = |value: &str| {
            let ch = if at_end {
                value.chars().next_back()
            } else {
                value.chars().next()
            }?;
            Some(Edge::Text(self.escaped(ch, at_end)))
        };
        let bracket = |guard: Option<char>, empty: bool| {
            Some(match (at_end, empty) {
                (true, false) => Edge::Bracket(guard.unwrap_or('\u{97}')),
                (true, true) => Edge::Text(']'),
                (false, _) => Edge::Text('a'),
            })
        };
        match inline {
            Inline::Str(value) => text(value),
            Inline::Space | Inline::SoftBreak => Some(Edge::Text(' ')),
            Inline::LineBreak => Some(Edge::Text(pick(' ', '\n'))),
            Inline::Strong(_) => format(STRONG, '*'),
            Inline::Emph(body) => match body.as_slice() {
                [Inline::Strong(_)] => format(STRONG, '*'),
                _ => format(EMPH, '_'),
            },
            Inline::Code(_) => format(CODE, '`'),
            Inline::Strikeout(_) | Inline::Underline(_) | Inline::SmallCaps(_) => {
                format(MARK, pick('[', '#'))
            }
            Inline::Superscript(body) if at_end && ends_in_break(body) => Some(Edge::Text('\n')),
            Inline::Subscript(body) if at_end && ends_in_break(body) => Some(Edge::Text('\n')),
            Inline::Quoted(_, body) if at_end && ends_in_break(body) => Some(Edge::Text('\n')),
            Inline::Superscript(_) => format(SCRIPT, '^'),
            Inline::Subscript(_) => format(SCRIPT + 1, '~'),
            Inline::Quoted(..) => format(QUOTE, pick('"', '"')),
            Inline::Cite(b) => self.side(&b.1, at_end),
            Inline::Span(b) => {
                let (attr, body) = &**b;
                if attr.id.is_empty() && attr.classes.is_empty() {
                    self.side(body, at_end)
                } else if body.is_empty() {
                    Some(Edge::Text(pick('[', ']')))
                } else if attr.id.is_empty() && attr.classes == ["mark"] {
                    format(MARK, '#')
                } else {
                    format(MARK, pick('[', '#'))
                }
            }
            // `latexmath:[...]` is a passthrough, which Asciidoctor replaces
            // with a control character before the quote substitutions.
            Inline::Math(MathType::InlineMath, _) => Some(Edge::Text('\u{96}')),
            Inline::Math(MathType::DisplayMath, _) => Some(Edge::Text('\n')),
            Inline::RawInline(b) if b.0.0.eq_ignore_ascii_case("asciidoc") => {
                let ch = if at_end {
                    b.1.chars().next_back()
                } else {
                    b.1.chars().next()
                }?;
                Some(Edge::Text(ch))
            }
            Inline::RawInline(_) => None,
            Inline::Link(b) => {
                let (_, body, target) = &**b;
                let url = target.url.strip_prefix("mailto:").unwrap_or(&target.url);
                let autolink = matches!(body.as_slice(), [Inline::Str(label)] if label == url);
                let explicit = ["--", "__", "[", "]"]
                    .iter()
                    .any(|s| target.url.contains(s));
                if autolink && !explicit {
                    return text(url);
                }
                // `link:++url++[` hides the URL in a passthrough.
                let guard = if explicit {
                    None
                } else {
                    target.url.chars().next_back()
                };
                bracket(guard, autolink || body.is_empty())
            }
            Inline::Image(b) => {
                let (_, body, target) = &**b;
                bracket(target.url.chars().next_back(), body.is_empty())
            }
            Inline::Note(blocks) => match blocks.as_slice() {
                [Block::Para(body) | Block::Plain(body)] => bracket(Some(':'), body.is_empty()),
                _ => Some(Edge::Text(pick('f', ']'))),
            },
        }
    }

    fn side(self, inlines: &[Inline], at_end: bool) -> Option<Edge> {
        let body = self.of(inlines, false);
        if at_end { body.last } else { body.first }
    }

    /// The character that `escape` writes for `ch` at one edge of a text.
    pub(super) fn escaped(self, ch: char, at_end: bool) -> char {
        let passthrough = matches!(
            ch,
            '*' | '_' | '`' | '#' | '{' | '[' | ']' | '<' | '>' | '\\'
        ) || ch == '|' && !self.in_table;
        match ch {
            // Asciidoctor replaces a passthrough with control characters.
            _ if passthrough => '\u{96}',
            '+' | '|' => {
                if at_end {
                    '}'
                } else {
                    '{'
                }
            }
            ',' if self.in_link => {
                if at_end {
                    ';'
                } else {
                    '&'
                }
            }
            _ => ch,
        }
    }
}

/// True when the writer moves a trailing hard break out of `body`, as it does
/// for a quote, a superscript and a subscript in native mode, so that the
/// format ends in a line break.
fn ends_in_break(body: &[Inline]) -> bool {
    match body
        .iter()
        .rev()
        .find(|item| !matches!(item, Inline::Space | Inline::SoftBreak))
    {
        Some(Inline::LineBreak) => true,
        Some(Inline::Quoted(_, inner) | Inline::Superscript(inner) | Inline::Subscript(inner)) => {
            ends_in_break(inner)
        }
        _ => false,
    }
}

/// True when the writer moves a trailing space out of `body`.
fn ends_in_space(body: &[Inline]) -> bool {
    body.last()
        .is_some_and(|item| matches!(item, Inline::Space | Inline::SoftBreak) || moves_space(item))
}

/// True when `inline` is a format that writes its trailing space after its
/// closing mark.
fn moves_space(inline: &Inline) -> bool {
    match inline {
        Inline::Strong(body)
        | Inline::Emph(body)
        | Inline::Strikeout(body)
        | Inline::Underline(body)
        | Inline::SmallCaps(body) => ends_in_space(body),
        _ => false,
    }
}

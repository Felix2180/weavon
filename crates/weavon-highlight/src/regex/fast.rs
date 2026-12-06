//! A backtracking matcher for a subset of patterns, with the result of the
//! set search and without its allocations.
//!
//! The set search takes the final state with the smallest path. For the
//! patterns of [`Fast::new`], that state is the first final state of a
//! depth-first search that tries the choices in path order:
//!
//! - each repetition has a body of one character, and the offsets of its
//!   entry states never grow in path order (see [`check`]);
//! - no back-reference, subroutine call, `%N` or look-behind occurs.
//!
//! The duplicate removal of the set search only drops a state whose state
//! (offset and captures) a preferred state has, and equal states have the
//! same futures. The size limit of the set search keeps the preferred
//! states; the matcher stops with [`Bail`] before it tries more states than
//! that limit can drop. On [`Bail`] the caller runs the set search, so the
//! result never differs from it.

use super::characters::{CharPred, is_word_char};
use super::{Direction, Regex};

/// The largest capture group number plus one.
pub(super) const GROUPS: usize = 10;

/// The captures of a match by group number: (byte offset, byte length).
pub(super) type Slots = [Option<(usize, usize)>; GROUPS];

/// The most choices that one call tries before it gives up. It is below the
/// size limit of the set search (2000).
const MAX_TRIES: usize = 1000;

/// The deepest recursion of one call before it gives up.
const MAX_DEPTH: usize = 256;

/// The deepest pattern tree that [`Fast::new`] accepts.
const MAX_TREE_DEPTH: usize = 64;

/// The call gave up; carries the steps already spent and whether the step
/// budget itself was exhausted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Bail {
    pub(super) steps: usize,
    pub(super) budget_exhausted: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BailReason {
    Limit,
    Budget,
}

/// One character test with a bitmap for the ASCII characters.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Pred {
    ascii: u128,
    /// `None` for `.`, which accepts each character.
    other: Option<CharPred>,
}

impl Pred {
    fn new(pred: Option<&CharPred>) -> Pred {
        let ascii = match pred {
            None => u128::MAX,
            Some(p) => p.ascii_bits(),
        };
        Pred {
            ascii,
            other: pred.cloned(),
        }
    }

    #[inline(always)]
    fn matches(&self, c: char) -> bool {
        match u8::try_from(c) {
            Ok(b) if b < 128 => self.ascii >> b & 1 == 1,
            _ => self.other.as_ref().is_none_or(|p| p.matches(c)),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Node {
    Char(Pred),
    /// A literal sequence of exact ASCII bytes, collapsed from adjacent `Char` nodes.
    Lit(Box<[u8]>),
    Seq(Box<[Node]>),
    /// The alternatives in order of preference.
    Alt(Box<[Node]>),
    /// One or more characters of the test.
    Repeat {
        pred: Pred,
        lazy: bool,
    },
    Capture(usize, Box<Node>),
    Ahead {
        negative: bool,
        body: Box<Node>,
    },
    Atomic(Box<Node>),
    Begin,
    End,
    Boundary,
    Null,
}

/// Direct flat matcher for the most common capture-free regex shapes
/// (identifiers, integer literals, simple character runs, exact ASCII literals).
/// Avoids constructing `Run` / `Cont` recursion frames and stack `Slots`.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Direct {
    Lit(Box<[u8]>),
    Repeat(Pred),
    CharThenRepeat {
        first: Pred,
        rest: Pred,
    },
    CharRepeatOpt {
        first: Pred,
        rest: Pred,
        opt: Pred,
    },
    Char2Repeat {
        first: Pred,
        second: Pred,
        rest: Pred,
    },
}

impl Direct {
    fn from_node(node: &Node) -> Option<Self> {
        match node {
            Node::Lit(bytes) => Some(Direct::Lit(bytes.clone())),
            Node::Repeat { pred, lazy: false } => Some(Direct::Repeat(pred.clone())),
            Node::Seq(items) => match items.as_ref() {
                [Node::Char(first), Node::Alt(alts)] => match alts.as_ref() {
                    [
                        Node::Repeat {
                            pred: rest,
                            lazy: false,
                        },
                        Node::Null,
                    ] => Some(Direct::CharThenRepeat {
                        first: first.clone(),
                        rest: rest.clone(),
                    }),
                    _ => None,
                },
                [Node::Char(first), Node::Alt(alts1), Node::Alt(alts2)] => {
                    match (alts1.as_ref(), alts2.as_ref()) {
                        (
                            [
                                Node::Repeat {
                                    pred: rest,
                                    lazy: false,
                                },
                                Node::Null,
                            ],
                            [Node::Char(opt), Node::Null],
                        ) if Chars::of(rest).disjoint(Chars::of(opt)) => {
                            Some(Direct::CharRepeatOpt {
                                first: first.clone(),
                                rest: rest.clone(),
                                opt: opt.clone(),
                            })
                        }
                        _ => None,
                    }
                }
                [
                    Node::Char(first),
                    Node::Char(second),
                    Node::Repeat {
                        pred: rest,
                        lazy: false,
                    },
                ] => Some(Direct::Char2Repeat {
                    first: first.clone(),
                    second: second.clone(),
                    rest: rest.clone(),
                }),
                _ => None,
            },
            _ => None,
        }
    }

    #[inline(always)]
    fn scan_one(pred: &Pred, input: &str, pos: usize) -> Option<usize> {
        let bytes = input.as_bytes();
        let &b = bytes.get(pos)?;
        if b < 128 {
            ((pred.ascii >> b) & 1 == 1).then_some(pos + 1)
        } else {
            let c = input.get(pos..)?.chars().next()?;
            pred.matches(c).then_some(pos + c.len_utf8())
        }
    }

    #[inline(always)]
    fn scan_repeat(
        pred: &Pred,
        input: &str,
        mut pos: usize,
        steps: &mut usize,
        max_steps: usize,
    ) -> Result<usize, Bail> {
        let bytes = input.as_bytes();
        let ascii = pred.ascii;
        let mut budget_left = max_steps.saturating_sub(*steps);
        while pos < bytes.len() {
            let b = bytes[pos];
            if b < 128 {
                if (ascii >> b) & 1 == 0 {
                    break;
                }
                if budget_left == 0 {
                    return Err(Bail {
                        steps: max_steps,
                        budget_exhausted: true,
                    });
                }
                budget_left -= 1;
                pos += 1;
            } else {
                let Some(c) = input.get(pos..).and_then(|s| s.chars().next()) else {
                    break;
                };
                if !pred.matches(c) {
                    break;
                }
                if budget_left == 0 {
                    return Err(Bail {
                        steps: max_steps,
                        budget_exhausted: true,
                    });
                }
                budget_left -= 1;
                pos += c.len_utf8();
            }
        }
        *steps = max_steps - budget_left;
        Ok(pos)
    }

    #[inline]
    fn run(&self, input: &str, max_steps: usize) -> Result<(Option<usize>, usize), Bail> {
        if max_steps == 0 {
            return Err(Bail {
                steps: 0,
                budget_exhausted: true,
            });
        }
        match self {
            Direct::Lit(lit) => {
                let n = lit.len();
                if n > max_steps {
                    return Err(Bail {
                        steps: max_steps,
                        budget_exhausted: true,
                    });
                }
                if input
                    .as_bytes()
                    .get(..n)
                    .is_some_and(|slice| slice == &**lit)
                {
                    Ok((Some(n), n))
                } else {
                    Ok((None, n))
                }
            }
            Direct::Repeat(pred) => {
                let mut steps = 1usize;
                let end = Self::scan_repeat(pred, input, 0, &mut steps, max_steps)?;
                Ok(((end > 0).then_some(end), steps))
            }
            Direct::CharThenRepeat { first, rest } => {
                let Some(pos) = Self::scan_one(first, input, 0) else {
                    return Ok((None, 1));
                };
                let mut steps = 2usize.min(max_steps);
                if max_steps < 2 {
                    return Err(Bail {
                        steps: max_steps,
                        budget_exhausted: true,
                    });
                }
                let end = Self::scan_repeat(rest, input, pos, &mut steps, max_steps)?;
                Ok((Some(end), steps))
            }
            Direct::CharRepeatOpt { first, rest, opt } => {
                let Some(pos) = Self::scan_one(first, input, 0) else {
                    return Ok((None, 1));
                };
                if max_steps < 2 {
                    return Err(Bail {
                        steps: max_steps,
                        budget_exhausted: true,
                    });
                }
                let mut steps = 2usize;
                let mut end = Self::scan_repeat(rest, input, pos, &mut steps, max_steps)?;
                if let Some(after_opt) = Self::scan_one(opt, input, end) {
                    if steps >= max_steps {
                        return Err(Bail {
                            steps: max_steps,
                            budget_exhausted: true,
                        });
                    }
                    steps += 1;
                    end = after_opt;
                }
                Ok((Some(end), steps))
            }
            Direct::Char2Repeat {
                first,
                second,
                rest,
            } => {
                let Some(p1) = Self::scan_one(first, input, 0) else {
                    return Ok((None, 1));
                };
                if max_steps < 2 {
                    return Err(Bail {
                        steps: max_steps,
                        budget_exhausted: true,
                    });
                }
                let Some(p2) = Self::scan_one(second, input, p1) else {
                    return Ok((None, 2));
                };
                let mut steps = 2usize;
                let end = Self::scan_repeat(rest, input, p2, &mut steps, max_steps)?;
                Ok(((end > p2).then_some(end), steps))
            }
        }
    }
}

/// A pattern in the form of the backtracking matcher.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Fast {
    root: Node,
    direct: Option<Direct>,
    /// True when the pattern has a capture group.
    captures: bool,
}

impl Fast {
    /// The matcher for `re`, or `None` when the depth-first search can give
    /// a different result from the set search.
    pub(super) fn new(re: &Regex) -> Option<Fast> {
        check(re, ONE, 0)?;
        let mut captures = false;
        let root = build(re, &mut captures)?;
        let direct = (!captures).then(|| Direct::from_node(&root)).flatten();
        Some(Fast {
            root,
            direct,
            captures,
        })
    }

    #[inline(always)]
    pub(super) fn has_captures(&self) -> bool {
        self.captures
    }

    /// Matches at byte 0 of `input` when `self.captures` is false, avoiding
    /// capture slot initialization and conversion.
    #[inline]
    pub(super) fn run_no_captures(
        &self,
        input: &str,
        max_steps: usize,
    ) -> Result<(Option<usize>, usize), Bail> {
        if let Some(direct) = &self.direct {
            return direct.run(input, max_steps);
        }
        let mut run = Run {
            input,
            slots: [None; GROUPS],
            tries: 0,
            steps: 0,
            max_steps,
            depth: 0,
        };
        match run.node(&self.root, 0, &Cont::Done) {
            Ok(found) => Ok((found, run.steps)),
            Err(reason) => Err(Bail {
                steps: run.steps,
                budget_exhausted: matches!(reason, BailReason::Budget),
            }),
        }
    }

    /// Matches at byte 0 of `input`: the length of the match, with the
    /// captures in `slots`, and the work in steps. `max_steps` bounds the
    /// work.
    pub(super) fn run(
        &self,
        input: &str,
        slots: &mut Slots,
        max_steps: usize,
    ) -> Result<(Option<usize>, usize), Bail> {
        if let Some(direct) = &self.direct {
            return direct.run(input, max_steps);
        }
        let mut run = Run {
            input,
            slots: [None; GROUPS],
            tries: 0,
            steps: 0,
            max_steps,
            depth: 0,
        };
        match run.node(&self.root, 0, &Cont::Done) {
            Ok(found) => {
                if found.is_some() && self.captures {
                    *slots = run.slots;
                }
                Ok((found, run.steps))
            }
            Err(reason) => Err(Bail {
                steps: run.steps,
                budget_exhausted: matches!(reason, BailReason::Budget),
            }),
        }
    }
}

/// A set of characters for the analysis of [`check`]: the ASCII characters
/// as a bitmap, and whether the set can hold other characters.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Chars {
    ascii: u128,
    wide: bool,
}

impl Chars {
    const NONE: Chars = Chars {
        ascii: 0,
        wide: false,
    };
    const ALL: Chars = Chars {
        ascii: u128::MAX,
        wide: true,
    };

    fn of(pred: &Pred) -> Chars {
        Chars {
            ascii: pred.ascii,
            wide: pred.other.as_ref().is_none_or(may_be_wide),
        }
    }

    /// The characters that can start a match of `re`; `None` when `re`
    /// can match the empty string or its first characters are not known.
    fn first(re: &Regex) -> Option<Chars> {
        let first = super::first_chars(re)?;
        Some(Chars {
            ascii: first.ascii,
            wide: first.preds.iter().any(may_be_wide),
        })
    }

    fn union(self, other: Chars) -> Chars {
        Chars {
            ascii: self.ascii | other.ascii,
            wide: self.wide || other.wide,
        }
    }

    fn disjoint(self, other: Chars) -> bool {
        self.ascii & other.ascii == 0 && !(self.wide && other.wide)
    }
}

/// False when `pred` matches ASCII characters only.
pub(super) fn may_be_wide(pred: &CharPred) -> bool {
    use super::characters::CharClass;
    match pred {
        CharPred::Is(x) => *x >= 128,
        CharPred::Range(_, hi) => *hi >= 128,
        CharPred::AnyOf(cs) => cs.iter().any(|c| *c >= 128),
        CharPred::Class(CharClass::Digit | CharClass::HexDigit | CharClass::Ascii) => false,
        CharPred::Set { items, fold: false } => items.iter().any(may_be_wide),
        // A case-insensitive test can match a character that is not ASCII
        // and maps to an ASCII one.
        CharPred::IsFold(_) | CharPred::Class(_) | CharPred::Not(_) | CharPred::Set { .. } => true,
    }
}

/// The states that a node receives or gives, in path order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    /// Any states.
    Many,
    /// The offsets of the states never grow in path order, and the
    /// character at the offset of each state but the first is in the set.
    /// With the empty set, there is at most one state.
    Mono(Chars),
}

const ONE: Kind = Kind::Mono(Chars::NONE);

/// Whether the depth-first search gives the result of the set search, as
/// in the module comment, for `re` with the states `input`. Returns the
/// states that `re` gives.
///
/// A repetition must receive [`Kind::Mono`] states. When two of its entry
/// states reach the same state, the set search keeps the one that got
/// there in fewer passes, which is the one with the larger entry offset:
/// with offsets that never grow in path order, that is also the preferred
/// one. Equal states have the same futures, so the dropped one changes
/// nothing.
fn check(re: &Regex, input: Kind, depth: usize) -> Option<Kind> {
    if depth > MAX_TREE_DEPTH {
        return None;
    }
    let depth = depth + 1;
    match re {
        Regex::MatchConcat(items) => items.iter().try_fold(input, |k, r| check(r, k, depth)),
        Regex::MatchAlt(..) => {
            let mut node = re;
            let mut alts = Vec::new();
            while let Regex::MatchAlt(a, b) = node {
                alts.push(a.as_ref());
                node = b;
            }
            alts.push(node);
            // An optional part `X?` whose first character cannot be at a
            // state but the first: only the first state enters `X`, and the
            // states of `X` come before the states that skip it.
            if let ([x, Regex::MatchNull], Kind::Mono(f)) = (alts.as_slice(), input)
                && let Some(d) = Chars::first(x)
                && d.disjoint(f)
            {
                return Some(match check(x, ONE, depth)? {
                    Kind::Mono(fx) => Kind::Mono(fx.union(d).union(f)),
                    Kind::Many => Kind::Many,
                });
            }
            let mut out = Chars::NONE;
            let mut mono = true;
            for alt in &alts {
                match check(alt, input, depth)? {
                    Kind::Mono(f) => out = out.union(f),
                    Kind::Many => mono = false,
                }
            }
            // With one state and first characters that exclude each other,
            // at most one alternative gives states.
            let firsts: Option<Vec<Chars>> = alts.iter().map(|a| Chars::first(a)).collect();
            let disjoint = firsts.is_some_and(|firsts| {
                firsts
                    .iter()
                    .enumerate()
                    .all(|(i, a)| firsts.iter().skip(i + 1).all(|b| a.disjoint(*b)))
            });
            Some(if input == ONE && mono && disjoint {
                Kind::Mono(out)
            } else {
                Kind::Many
            })
        }
        Regex::MatchSome(body) => {
            let Kind::Mono(f) = input else {
                return None;
            };
            let c = Chars::of(&one_char(body)?);
            // An entry state but the first is before a character of `f`,
            // which the body does not match, so it gives no state.
            Some(if c.disjoint(f) {
                Kind::Mono(c.union(f))
            } else {
                Kind::Many
            })
        }
        Regex::Lazy(inner) => match inner.as_ref() {
            Regex::MatchSome(_) => {
                check(inner, input, depth)?;
                Some(Kind::Many)
            }
            _ => None,
        },
        Regex::MatchCapture(group, r) => {
            if *group >= GROUPS {
                return None;
            }
            if input == ONE {
                check(r, ONE, depth)
            } else {
                check(r, Kind::Many, depth)?;
                Some(Kind::Many)
            }
        }
        Regex::AssertPositive(Direction::Forward, r)
        | Regex::AssertNegative(Direction::Forward, r) => {
            check(r, ONE, depth)?;
            Some(input)
        }
        Regex::Possessive(r) => {
            check(r, ONE, depth)?;
            Some(if input == ONE { ONE } else { Kind::Many })
        }
        Regex::MatchChar(_) | Regex::MatchAnyChar => Some(match input {
            Kind::Mono(f) if Chars::of(&one_char(re)?).disjoint(f) => ONE,
            Kind::Mono(_) => Kind::Mono(Chars::ALL),
            Kind::Many => Kind::Many,
        }),
        Regex::MatchNull
        | Regex::AssertBeginning
        | Regex::AssertEnd
        | Regex::AssertWordBoundary => Some(input),
        Regex::AssertPositive(Direction::Backward, _)
        | Regex::AssertNegative(Direction::Backward, _)
        | Regex::MatchDynamic(_)
        | Regex::MatchCaptured(..)
        | Regex::Subroutine(_) => None,
    }
}

/// The test of a node that consumes exactly one character.
fn one_char(re: &Regex) -> Option<Pred> {
    match re {
        Regex::MatchChar(p) => Some(Pred::new(Some(p))),
        Regex::MatchAnyChar => Some(Pred::new(None)),
        _ => None,
    }
}

fn exact_ascii_byte(pred: &Pred) -> Option<u8> {
    if pred.ascii.count_ones() != 1 {
        return None;
    }
    let other = pred.other.as_ref()?;
    if may_be_wide(other) {
        return None;
    }
    Some(pred.ascii.trailing_zeros() as u8)
}

fn build(re: &Regex, captures: &mut bool) -> Option<Node> {
    Some(match re {
        Regex::MatchChar(_) | Regex::MatchAnyChar => Node::Char(one_char(re)?),
        Regex::MatchConcat(items) => {
            // The parts in one list: a nested sequence or a null part adds
            // nothing to the search. Adjacent exact ASCII characters collapse
            // into one `Node::Lit` slice check.
            let mut raw_parts = Vec::with_capacity(items.len());
            for item in items {
                match build(item, captures)? {
                    Node::Null => {}
                    Node::Seq(inner) => raw_parts.extend(inner.into_vec()),
                    other => raw_parts.push(other),
                }
            }
            let mut parts: Vec<Node> = Vec::with_capacity(raw_parts.len());
            let mut lit_buf: Vec<u8> = Vec::new();
            let flush_lit = |parts: &mut Vec<Node>, lit_buf: &mut Vec<u8>| {
                if lit_buf.len() >= 2 {
                    parts.push(Node::Lit(std::mem::take(lit_buf).into_boxed_slice()));
                } else if let Some(b) = lit_buf.pop() {
                    parts.push(Node::Char(Pred {
                        ascii: 1u128 << b,
                        other: Some(CharPred::Is(u32::from(b))),
                    }));
                }
            };
            for part in raw_parts {
                match &part {
                    Node::Char(pred) if exact_ascii_byte(pred).is_some() => {
                        if let Some(b) = exact_ascii_byte(pred) {
                            lit_buf.push(b);
                        }
                    }
                    Node::Lit(bytes) => lit_buf.extend_from_slice(bytes),
                    _ => {
                        flush_lit(&mut parts, &mut lit_buf);
                        parts.push(part);
                    }
                }
            }
            flush_lit(&mut parts, &mut lit_buf);
            match parts.len() {
                0 => Node::Null,
                1 => parts.pop()?,
                _ => Node::Seq(parts.into_boxed_slice()),
            }
        }
        Regex::MatchAlt(..) => {
            let mut node = re;
            let mut alts = Vec::new();
            while let Regex::MatchAlt(a, b) = node {
                alts.push(build(a, captures)?);
                node = b;
            }
            alts.push(build(node, captures)?);
            Node::Alt(alts.into_boxed_slice())
        }
        Regex::MatchSome(body) => Node::Repeat {
            pred: one_char(body)?,
            lazy: false,
        },
        Regex::Lazy(inner) => match inner.as_ref() {
            Regex::MatchSome(body) => Node::Repeat {
                pred: one_char(body)?,
                lazy: true,
            },
            _ => return None,
        },
        Regex::MatchCapture(group, r) => {
            *captures = true;
            Node::Capture(*group, Box::new(build(r, captures)?))
        }
        Regex::AssertPositive(Direction::Forward, r) => Node::Ahead {
            negative: false,
            body: Box::new(build(r, captures)?),
        },
        Regex::AssertNegative(Direction::Forward, r) => Node::Ahead {
            negative: true,
            body: Box::new(build(r, captures)?),
        },
        Regex::Possessive(r) => Node::Atomic(Box::new(build(r, captures)?)),
        Regex::MatchNull => Node::Null,
        Regex::AssertBeginning => Node::Begin,
        Regex::AssertEnd => Node::End,
        Regex::AssertWordBoundary => Node::Boundary,
        Regex::AssertPositive(Direction::Backward, _)
        | Regex::AssertNegative(Direction::Backward, _)
        | Regex::MatchDynamic(_)
        | Regex::MatchCaptured(..)
        | Regex::Subroutine(_) => return None,
    })
}

/// The rest of the pattern after a node.
enum Cont<'n, 'k> {
    Done,
    /// The parts of a sequence, then `next`.
    Seq {
        items: &'n [Node],
        next: &'k Cont<'n, 'k>,
    },
    /// The end of capture `group` that started at `start`, then `next`.
    Capture {
        group: usize,
        start: usize,
        next: &'k Cont<'n, 'k>,
    },
}

struct Run<'i> {
    input: &'i str,
    slots: Slots,
    tries: usize,
    steps: usize,
    max_steps: usize,
    depth: usize,
}

impl Run<'_> {
    /// The character at `pos` and the offset after it.
    #[inline(always)]
    fn next_char(&self, pos: usize) -> Option<(char, usize)> {
        let bytes = self.input.as_bytes();
        let b = *bytes.get(pos)?;
        if b < 128 {
            return Some((char::from(b), pos + 1));
        }
        let c = self.input.get(pos..)?.chars().next()?;
        Some((c, pos + c.len_utf8()))
    }

    #[inline(always)]
    fn charge(&mut self) -> Result<(), BailReason> {
        if self.steps >= self.max_steps {
            return Err(BailReason::Budget);
        }
        self.steps += 1;
        Ok(())
    }

    #[inline(always)]
    fn try_choice(&mut self) -> Result<(), BailReason> {
        self.tries += 1;
        if self.tries > MAX_TRIES {
            return Err(BailReason::Limit);
        }
        Ok(())
    }

    fn node(
        &mut self,
        node: &Node,
        pos: usize,
        k: &Cont<'_, '_>,
    ) -> Result<Option<usize>, BailReason> {
        self.charge()?;
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            self.depth -= 1;
            return Err(BailReason::Limit);
        }
        let out = self.node_inner(node, pos, k);
        self.depth -= 1;
        out
    }

    fn node_inner(
        &mut self,
        node: &Node,
        pos: usize,
        k: &Cont<'_, '_>,
    ) -> Result<Option<usize>, BailReason> {
        match node {
            Node::Char(pred) => match self.next_char(pos) {
                Some((c, after)) if pred.matches(c) => self.proceed(after, k),
                _ => Ok(None),
            },
            Node::Lit(lit) => {
                let n = lit.len();
                if self.steps.saturating_add(n.saturating_sub(1)) >= self.max_steps {
                    self.steps = self.max_steps;
                    return Err(BailReason::Budget);
                }
                self.steps += n.saturating_sub(1);
                if self
                    .input
                    .as_bytes()
                    .get(pos..pos + n)
                    .is_some_and(|slice| slice == &**lit)
                {
                    self.proceed(pos + n, k)
                } else {
                    Ok(None)
                }
            }
            Node::Seq(items) => self.proceed(pos, &Cont::Seq { items, next: k }),
            Node::Alt(alts) => {
                for alt in alts {
                    self.try_choice()?;
                    if let Some(end) = self.node(alt, pos, k)? {
                        return Ok(Some(end));
                    }
                }
                Ok(None)
            }
            Node::Repeat { pred, lazy } => self.repeat(pred, *lazy, pos, k),
            Node::Capture(group, body) => {
                let next = Cont::Capture {
                    group: *group,
                    start: pos,
                    next: k,
                };
                self.node(body, pos, &next)
            }
            Node::Ahead { negative, body } => {
                let saved = self.slots;
                let found = self.node(body, pos, &Cont::Done)?.is_some();
                if *negative {
                    self.slots = saved;
                }
                if found == *negative {
                    self.slots = saved;
                    return Ok(None);
                }
                let out = self.proceed(pos, k)?;
                if out.is_none() {
                    self.slots = saved;
                }
                Ok(out)
            }
            Node::Atomic(body) => {
                let saved = self.slots;
                let Some(end) = self.node(body, pos, &Cont::Done)? else {
                    self.slots = saved;
                    return Ok(None);
                };
                let out = self.proceed(end, k)?;
                if out.is_none() {
                    self.slots = saved;
                }
                Ok(out)
            }
            Node::Begin if pos == 0 => self.proceed(pos, k),
            Node::End if pos == self.input.len() => self.proceed(pos, k),
            Node::Boundary if self.at_word_boundary(pos) => self.proceed(pos, k),
            Node::Null => self.proceed(pos, k),
            Node::Begin | Node::End | Node::Boundary => Ok(None),
        }
    }

    /// At byte 0 and at the end of the input there is always a boundary,
    /// as in the set search.
    #[inline(always)]
    fn at_word_boundary(&self, pos: usize) -> bool {
        let bytes = self.input.as_bytes();
        if pos == 0 || pos >= bytes.len() {
            return true;
        }
        let prev_b = bytes[pos - 1];
        let next_b = bytes[pos];
        if prev_b < 128 && next_b < 128 {
            let pw = prev_b.is_ascii_alphanumeric() || prev_b == b'_';
            let nw = next_b.is_ascii_alphanumeric() || next_b == b'_';
            return pw != nw;
        }
        let prev = self.input.get(..pos).and_then(|s| s.chars().next_back());
        let next = self.input.get(pos..).and_then(|s| s.chars().next());
        match (prev, next) {
            (Some(p), Some(n)) => is_word_char(p) != is_word_char(n),
            _ => true,
        }
    }

    fn repeat(
        &mut self,
        pred: &Pred,
        lazy: bool,
        pos: usize,
        k: &Cont<'_, '_>,
    ) -> Result<Option<usize>, BailReason> {
        if lazy {
            let mut end = pos;
            while let Some((c, after)) = self.next_char(end) {
                if !pred.matches(c) {
                    break;
                }
                end = after;
                self.charge()?;
                self.try_choice()?;
                if let Some(found) = self.proceed(end, k)? {
                    return Ok(Some(found));
                }
            }
            return Ok(None);
        }
        let bytes = self.input.as_bytes();
        let ascii = pred.ascii;
        let mut end = pos;
        let mut budget_left = self.max_steps.saturating_sub(self.steps);
        while end < bytes.len() {
            let b = bytes[end];
            if b < 128 {
                if (ascii >> b) & 1 == 0 {
                    break;
                }
                if budget_left == 0 {
                    self.steps = self.max_steps;
                    return Err(BailReason::Budget);
                }
                budget_left -= 1;
                end += 1;
            } else {
                self.steps = self.max_steps - budget_left;
                let Some((c, after)) = self.next_char(end) else {
                    break;
                };
                if !pred.matches(c) {
                    break;
                }
                self.charge()?;
                budget_left = self.max_steps.saturating_sub(self.steps);
                end = after;
            }
        }
        self.steps = self.max_steps - budget_left;
        // The longest run first, then one character less each time.
        while end > pos {
            self.try_choice()?;
            if let Some(found) = self.proceed(end, k)? {
                return Ok(Some(found));
            }
            if bytes[end - 1] < 128 {
                end -= 1;
            } else {
                end = self
                    .input
                    .get(..end)
                    .and_then(|s| s.chars().next_back())
                    .map_or(pos, |c| end - c.len_utf8());
            }
        }
        Ok(None)
    }

    fn proceed(&mut self, mut pos: usize, k: &Cont<'_, '_>) -> Result<Option<usize>, BailReason> {
        match k {
            Cont::Done => Ok(Some(pos)),
            Cont::Seq { items, next } => {
                let mut items = *items;
                // Advance deterministic prefix items iteratively without recursing.
                while let Some((first, rest)) = items.split_first() {
                    match first {
                        Node::Char(pred) => {
                            self.charge()?;
                            match self.next_char(pos) {
                                Some((c, after)) if pred.matches(c) => {
                                    pos = after;
                                    items = rest;
                                }
                                _ => return Ok(None),
                            }
                        }
                        Node::Lit(lit) => {
                            let n = lit.len();
                            if self.steps.saturating_add(n) > self.max_steps {
                                self.steps = self.max_steps;
                                return Err(BailReason::Budget);
                            }
                            self.steps += n;
                            if self
                                .input
                                .as_bytes()
                                .get(pos..pos + n)
                                .is_some_and(|slice| slice == &**lit)
                            {
                                pos += n;
                                items = rest;
                            } else {
                                return Ok(None);
                            }
                        }
                        Node::Begin => {
                            self.charge()?;
                            if pos != 0 {
                                return Ok(None);
                            }
                            items = rest;
                        }
                        Node::End => {
                            self.charge()?;
                            if pos != self.input.len() {
                                return Ok(None);
                            }
                            items = rest;
                        }
                        Node::Boundary => {
                            self.charge()?;
                            if !self.at_word_boundary(pos) {
                                return Ok(None);
                            }
                            items = rest;
                        }
                        Node::Null => {
                            self.charge()?;
                            items = rest;
                        }
                        _ => {
                            let k = Cont::Seq { items: rest, next };
                            return self.node(first, pos, &k);
                        }
                    }
                }
                self.proceed(pos, next)
            }
            Cont::Capture { group, start, next } => {
                let slot = self.slots.get_mut(*group).ok_or(BailReason::Limit)?;
                let old = slot.replace((*start, pos - start));
                let out = self.proceed(pos, next)?;
                if out.is_none()
                    && let Some(slot) = self.slots.get_mut(*group)
                {
                    *slot = old;
                }
                Ok(out)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::super::{DeadEnds, Search, match_budgeted};
    use super::*;
    use crate::registry::Registry;
    use crate::syntax::{Matcher, Rule};

    const SAMPLES: &str = include_str!("../../data/samples.txt");

    /// A match: its length and its captures.
    type Found = (usize, BTreeMap<usize, (usize, usize)>);

    /// The result of the set search alone, with a large budget.
    fn set_search(c: &super::super::Compiled, input: &str) -> Option<Found> {
        let (found, _) = match_budgeted(
            &c.groups,
            &c.expression,
            input,
            Search {
                max_steps: 10_000_000,
                ordered: false,
                probe: false,
                dead_ends: &mut DeadEnds::default(),
                base: 0,
            },
        );
        found.map(|m| (m.len, m.captures))
    }

    fn fast_search(f: &Fast, input: &str) -> Option<Option<Found>> {
        let mut slots = [None; GROUPS];
        let (found, _) = f.run(input, &mut slots, usize::MAX).ok()?;
        Some(found.map(|len| {
            let caps = (0..)
                .zip(slots)
                .filter_map(|(g, s)| Some((g, s?)))
                .collect();
            (len, caps)
        }))
    }

    /// A small deterministic generator of test inputs.
    struct Lcg(u64);

    impl Lcg {
        fn next(&mut self, n: usize) -> usize {
            self.0 = self
                .0
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            (self.0 >> 33) as usize % n.max(1)
        }
    }

    /// Compares the matcher with the set search on each text of up to six
    /// characters over a small alphabet, for patterns near the limits of
    /// [`check`]. Some of them must give `None`: there the set search keeps
    /// a state of a worse path.
    #[test]
    fn fast_matcher_agrees_on_all_short_texts() {
        let patterns = [
            r"(?:|a)\w*",
            r"a??\w*",
            r"(?:a|aa)+",
            r"a?a*",
            r"a?\w*b",
            r"[ab]*a*b",
            r"[0-9][0-9_]*\.[0-9_]*(?:[eE][+-]?[0-9]+)?",
            r"(?:[0-9][0-9_]*(?:\.[0-9_]*)?|\.[0-9][0-9_]*)(?:[eE][+-]?[0-9]+)?[jJ]",
            r"a*(?:\.a*)?(?:e[+-]?a+)?",
            r"(a*)(b?)(?=a)\w*",
            r"(?:ab|a)b*",
            r"(?>a*)a",
            r"a*?b",
            r"(?:a|b)?[ab]+",
            r"\b\w+\b",
            r"e?\.?e+",
            r"(?!a)\w+|a",
            r"[^a]*a",
            r"(?:a+)?b",
        ];
        let alphabet = ['a', 'b', '1', '.', 'e', '_', '\u{e9}'];
        let mut texts = vec![String::new()];
        let mut level = vec![String::new()];
        for _ in 0..6 {
            level = level
                .iter()
                .flat_map(|t| alphabet.iter().map(move |c| format!("{t}{c}")))
                .collect();
            texts.extend(level.iter().cloned());
        }
        let mut failures = Vec::new();
        let mut accepted = Vec::new();
        for pattern in patterns {
            let Ok(compiled) = super::super::compile(pattern, true, false) else {
                failures.push(format!("{pattern:?} does not compile"));
                continue;
            };
            let Some(f) = &compiled.fast else { continue };
            accepted.push(pattern);
            for text in &texts {
                let Some(got) = fast_search(f, text) else {
                    continue;
                };
                let want = set_search(&compiled, text);
                if got != want && failures.len() < 20 {
                    failures.push(format!(
                        "{pattern:?} on {text:?}: fast {got:?}, set {want:?}"
                    ));
                }
            }
        }
        assert_eq!(failures, Vec::<String>::new());
        // The number patterns of the clean-room languages are accepted;
        // the patterns with a worse kept state are not.
        assert!(accepted.contains(&patterns[6]) && accepted.contains(&patterns[7]));
        assert!(!accepted.contains(&patterns[0]) && !accepted.contains(&patterns[1]));
    }

    /// Compares the matcher with the set search for each pattern of the
    /// embedded definitions, at each position of the sample lines of the
    /// language and on generated text.
    #[test]
    fn fast_matcher_agrees_with_the_set_search() {
        let registry = Registry::embedded();
        let mut by_lang: BTreeMap<String, Vec<&str>> = BTreeMap::new();
        for part in SAMPLES.split('\u{c}').skip(1) {
            let (lang, code) = part.split_once('\n').unwrap_or((part, ""));
            by_lang
                .entry(lang.to_string())
                .or_default()
                .extend(code.lines());
        }
        let (mut patterns, mut fast, mut runs, mut bails) = (0, 0, 0, 0);
        let mut failures = Vec::new();
        let mut rng = Lcg(7);
        for (lang, lines) in &by_lang {
            let Some(syntax) = registry.lookup(lang) else {
                continue;
            };
            let alphabet: Vec<char> = {
                let mut cs: Vec<char> = lines.iter().flat_map(|l| l.chars()).collect();
                cs.sort_unstable();
                cs.dedup();
                cs.extend([' ', 'a', '0', '_', '\u{e9}', '\u{3b1}', '"', '\'']);
                cs
            };
            let mut rules: Vec<&Rule> = syntax.contexts.values().flat_map(|c| &c.rules).collect();
            while let Some(rule) = rules.pop() {
                rules.extend(&rule.children);
                let Matcher::RegExpr(re) = &rule.matcher else {
                    continue;
                };
                let Ok(compiled) = re.compiled() else {
                    continue;
                };
                patterns += 1;
                let Some(f) = &compiled.fast else { continue };
                fast += 1;
                let mut inputs: Vec<String> = Vec::new();
                for line in lines {
                    for (i, c) in line.char_indices() {
                        if compiled.can_start_with(c) && inputs.len() < 400 {
                            inputs.push(line[i..].to_string());
                        }
                    }
                }
                for _ in 0..150 {
                    let n = rng.next(12);
                    inputs.push((0..n).map(|_| alphabet[rng.next(alphabet.len())]).collect());
                }
                for input in &inputs {
                    runs += 1;
                    let Some(got) = fast_search(f, input) else {
                        bails += 1;
                        continue;
                    };
                    let want = set_search(compiled, input);
                    if got != want && failures.len() < 20 {
                        failures.push(format!(
                            "{lang}: {:?} on {input:?}: fast {got:?}, set {want:?}",
                            re.source
                        ));
                    }
                }
            }
        }
        eprintln!("patterns {patterns}, fast {fast}, runs {runs}, bails {bails}");
        assert_eq!(failures, Vec::<String>::new());
        assert!(fast * 2 > patterns, "{fast} of {patterns}");
    }

    #[test]
    fn greedy_scan_stops_at_step_budget_and_fallback_uses_remaining_budget() {
        let greedy = super::super::compile("a+b", true, false).expect("compile a+b");
        let fast = greedy.fast.as_ref().expect("a+b uses fast matcher");
        let long_a = "a".repeat(100_000);
        let budget = 25;

        let mut slots = [None; GROUPS];
        let bail = fast
            .run(&long_a, &mut slots, budget)
            .expect_err("small budget should exhaust during greedy scan");
        assert!(bail.budget_exhausted);
        assert_eq!(bail.steps, budget);

        let (found, steps) = greedy
            .search(&long_a, budget, &mut DeadEnds::default(), 0)
            .expect("search should run");
        assert!(found.is_none());
        assert!(steps <= budget, "steps {steps} exceeded budget {budget}");

        // Force a non-budget bail (MAX_TRIES) so Compiled::search falls back to
        // the set matcher with only the remaining budget.
        let alt = super::super::compile("a+b|a", true, false).expect("compile a+b|a");
        let alt_fast = alt.fast.as_ref().expect("a+b|a uses fast matcher");
        let input = "a".repeat(MAX_TRIES + 50);
        let mut slots = [None; GROUPS];
        let limit_bail = alt_fast
            .run(&input, &mut slots, 100_000)
            .expect_err("should hit MAX_TRIES and bail to fallback");
        assert!(!limit_bail.budget_exhausted);
        assert!(limit_bail.steps > MAX_TRIES);

        // With only 2 steps left for fallback, the set matcher cannot finish
        // and total steps must stay within budget.
        let tight_budget = limit_bail.steps + 2;
        let (found_tight, steps_tight) = alt
            .search(&input, tight_budget, &mut DeadEnds::default(), 0)
            .expect("tight search should run");
        assert!(found_tight.is_none());
        assert!(
            steps_tight <= tight_budget,
            "steps {steps_tight} exceeded tight budget {tight_budget}"
        );

        // With enough remaining budget, fallback finds the match and reports
        // fast_steps + fallback_steps.
        let generous_budget = limit_bail.steps + 50_000;
        let (found_ok, steps_ok) = alt
            .search(&input, generous_budget, &mut DeadEnds::default(), 0)
            .expect("generous search should run");
        assert_eq!(found_ok.map(|m| m.len), Some(1));
        assert!(steps_ok > limit_bail.steps);
        assert!(steps_ok <= generous_budget);
    }
}

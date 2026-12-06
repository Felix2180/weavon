//! Hot regex runtime types and fast backtracking matcher compiled at `opt-level = "s"`.

use std::collections::{HashMap, HashSet};

pub mod characters;
pub mod fast;

pub use characters::{CharPred, is_alpha_num, is_word_char};

/// Fallback set-based matcher callback supplied by `weavon-highlight`.
pub type MatchBudgetedFn =
    fn(&HashMap<usize, Regex>, &Regex, &str, Search<'_>) -> (Option<RegexMatch>, usize);

/// Dynamic `%N` placeholder substitution callback supplied by `weavon-highlight`.
pub type SubstituteDynamicFn =
    for<'a> fn(&Regex, &dyn Fn(usize) -> Option<&'a str>) -> Result<Option<Regex>, String>;

/// Cold regex compilation, fallback set matching, and dynamic substitution hooks
/// supplied by `weavon-highlight` (`opt-level = "z"`).
#[derive(Clone, Copy)]
pub struct RegexHooks {
    /// Compiles a KDE regex pattern string into a [`Compiled`] matcher.
    pub compile: fn(&str, bool, bool) -> Result<Compiled, String>,
    /// Runs the general set-based fallback matcher when [`fast::Fast`] bails or does not apply.
    pub match_budgeted: MatchBudgetedFn,
    /// Substitutes dynamic `%N` placeholders in a regex AST.
    pub substitute_dynamic: SubstituteDynamicFn,
    /// Collects capturing group sub-patterns for subroutine calls.
    pub capturing_groups: fn(&Regex) -> HashMap<usize, Regex>,
}

/// The direction in which a sub-pattern consumes the input. Look-behind
/// assertions match backward.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    /// From left to right.
    Forward,
    /// From right to left.
    Backward,
}

/// A compiled pattern: the abstract syntax tree of `Regex.KDE`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Regex {
    /// `.`: any one character.
    MatchAnyChar,
    /// `%N`: the text of capture N of the rule that started the context.
    MatchDynamic(usize),
    /// One character that satisfies the predicate.
    MatchChar(CharPred),
    /// One or more repetitions (greedy).
    MatchSome(Box<Regex>),
    /// Two alternatives; the left one is preferred.
    MatchAlt(Box<Regex>, Box<Regex>),
    /// A sequence of sub-patterns.
    MatchConcat(Vec<Regex>),
    /// A capturing group with its number.
    MatchCapture(usize, Box<Regex>),
    /// A back-reference to a group; the flag is case sensitivity.
    MatchCaptured(usize, bool),
    /// `\b`.
    AssertWordBoundary,
    /// `^`, `\A` or `\G`.
    AssertBeginning,
    /// `$`.
    AssertEnd,
    /// `(?=...)` or `(?<=...)`.
    AssertPositive(Direction, Box<Regex>),
    /// `(?!...)` or `(?<!...)`.
    AssertNegative(Direction, Box<Regex>),
    /// A possessive quantifier or an atomic group `(?>...)`.
    Possessive(Box<Regex>),
    /// Marks a lazy repetition. It only wraps `MatchSome`.
    Lazy(Box<Regex>),
    /// `(?N)` or `(?R)` (group 0).
    Subroutine(usize),
    /// The empty pattern.
    MatchNull,
}

/// The characters that can start a match.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FirstChars {
    /// Non-ASCII fallback predicates.
    pub preds: Vec<CharPred>,
    /// 128-bit ASCII start mask.
    pub ascii: u128,
}

impl FirstChars {
    /// Builds a [`FirstChars`] summary from character predicates.
    pub fn new(preds: Vec<CharPred>) -> FirstChars {
        let ascii = preds.iter().fold(0, |bits, p| bits | p.ascii_bits());
        FirstChars { preds, ascii }
    }

    /// Tests whether a match can start with `c`.
    #[inline(always)]
    pub fn allows(&self, c: char) -> bool {
        match u8::try_from(c) {
            Ok(b) if b < 128 => self.ascii >> b & 1 == 1,
            _ => self.preds.iter().any(|p| p.matches(c)),
        }
    }
}

/// A compiled KDE regular expression with fast prefix filters and optional fast engine.
#[derive(Debug, Clone, PartialEq)]
pub struct Compiled {
    /// Parsed regex AST.
    pub expression: Regex,
    /// Capturing groups by group number.
    pub groups: HashMap<usize, Regex>,
    /// Allowed first-character summary.
    pub first: Option<FirstChars>,
    /// Allowed second-byte ASCII mask and non-ASCII allowance for >=2-byte patterns.
    pub second: Option<(u128, bool)>,
    /// Required ASCII byte mask checked on short tails.
    pub must_have: Option<u128>,
    /// Fast backtracking matcher when applicable.
    pub fast: Option<fast::Fast>,
    /// Whether ordered search applies.
    pub ordered: bool,
    /// Whether dead-end probe applies.
    pub probe: bool,
}

impl Compiled {
    /// False when no match can start with `c`.
    #[inline(always)]
    pub fn can_start_with(&self, c: char) -> bool {
        self.first.as_ref().is_none_or(|first| first.allows(c))
    }

    /// 128-bit mask of ASCII bytes that a match can start with.
    #[inline(always)]
    pub fn ascii_start_mask(&self) -> u128 {
        self.first.as_ref().map_or(u128::MAX, |first| first.ascii)
    }

    /// Quick prefix filter rejecting inputs that cannot match.
    #[inline(always)]
    pub fn prefix_allows(&self, input: &str) -> bool {
        let bytes = input.as_bytes();
        if let Some(first) = &self.first {
            let Some(&b0) = bytes.first() else {
                return false;
            };
            if b0 < 128 {
                if (first.ascii >> b0) & 1 == 0 {
                    return false;
                }
            } else if !input.chars().next().is_some_and(|c| first.allows(c)) {
                return false;
            }
        }
        if let Some((second_ascii, second_wide)) = self.second {
            let Some(&b1) = bytes.get(1) else {
                return false;
            };
            if b1 < 128 {
                if (second_ascii >> b1) & 1 == 0 {
                    return false;
                }
            } else if !second_wide {
                return false;
            }
        }
        if let Some(mask) = self.must_have
            && bytes.len() <= 64
            && !bytes.iter().any(|&b| b < 128 && (mask >> b) & 1 != 0)
        {
            return false;
        }
        true
    }

    /// Runs prefix filter + fast engine + cold fallback matcher.
    pub fn search_with(
        &self,
        input: &str,
        max_steps: usize,
        dead_ends: &mut DeadEnds,
        base: usize,
        fallback: MatchBudgetedFn,
    ) -> Option<(Option<RegexMatch>, usize)> {
        if !self.prefix_allows(input) {
            return None;
        }
        Some(self.search_after_prefix_with(input, max_steps, dead_ends, base, fallback))
    }

    /// Runs the compiled matcher after the caller has already verified [`Compiled::prefix_allows`].
    pub fn search_after_prefix_with(
        &self,
        input: &str,
        max_steps: usize,
        dead_ends: &mut DeadEnds,
        base: usize,
        fallback: MatchBudgetedFn,
    ) -> (Option<RegexMatch>, usize) {
        let mut fast_steps = 0;
        let compiled_key = std::ptr::from_ref(self) as usize;
        if let Some(fast) = &self.fast
            && !(self.probe && !dead_ends.1.is_empty() && dead_ends.1.contains(&compiled_key))
        {
            if !fast.has_captures() {
                match fast.run_no_captures(input, max_steps) {
                    Ok((found, steps)) => {
                        let found = found.map(|len| RegexMatch {
                            len,
                            captures: Vec::new(),
                        });
                        return (found, steps);
                    }
                    Err(bail) => {
                        fast_steps = bail.steps;
                        if bail.budget_exhausted || fast_steps >= max_steps {
                            return (None, fast_steps.min(max_steps));
                        }
                        if self.probe {
                            dead_ends.1.insert(compiled_key);
                        }
                    }
                }
            } else {
                let mut slots = [None; fast::GROUPS];
                match fast.run(input, &mut slots, max_steps) {
                    Ok((found, steps)) => {
                        let found = found.map(|len| RegexMatch {
                            len,
                            captures: (0..)
                                .zip(slots)
                                .filter_map(|(group, slot)| Some((group, slot?)))
                                .collect(),
                        });
                        return (found, steps);
                    }
                    Err(bail) => {
                        fast_steps = bail.steps;
                        if bail.budget_exhausted || fast_steps >= max_steps {
                            return (None, fast_steps.min(max_steps));
                        }
                        if self.probe {
                            dead_ends.1.insert(compiled_key);
                        }
                    }
                }
            }
        }
        let remaining_budget = max_steps.saturating_sub(fast_steps);
        let (found, fallback_steps) = fallback(
            &self.groups,
            &self.expression,
            input,
            Search {
                max_steps: remaining_budget,
                ordered: self.ordered,
                probe: self.probe,
                dead_ends,
                base,
            },
        );
        let total_steps = if fast_steps > 0 {
            fast_steps.saturating_add(fallback_steps).min(max_steps)
        } else {
            fallback_steps
        };
        (found, total_steps)
    }
}

/// A successful match.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RegexMatch {
    /// The byte length of the matched prefix of the input.
    pub len: usize,
    /// Group number to (byte offset, byte length) in the input, sorted by group number.
    pub captures: Vec<(usize, (usize, usize))>,
}

/// How one match call searches.
pub struct Search<'a> {
    /// The work budget of the call in steps.
    pub max_steps: usize,
    /// Whether ordered search runs first.
    pub ordered: bool,
    /// Whether the probe runs first.
    pub probe: bool,
    /// The memory of the probe for the line that holds the input.
    pub dead_ends: &'a mut DeadEnds,
    /// The byte offset of the input in that line.
    pub base: usize,
}

/// The deepest pattern tree that [`first_chars`] looks into.
pub const MAX_FIRST_DEPTH: usize = 64;

/// The first characters of the matches of `re`, or `None` when the pattern
/// can match the empty string, or when its first step is not one simple
/// character.
pub fn first_chars(re: &Regex) -> Option<FirstChars> {
    let mut preds = Vec::new();
    first_into(re, &mut preds, 0).then(|| FirstChars::new(preds))
}

fn first_into(re: &Regex, out: &mut Vec<CharPred>, depth: usize) -> bool {
    if depth > MAX_FIRST_DEPTH {
        return false;
    }
    match re {
        Regex::MatchChar(p) => {
            out.push(p.clone());
            true
        }
        Regex::MatchAlt(a, b) => first_into(a, out, depth + 1) && first_into(b, out, depth + 1),
        Regex::MatchSome(r) | Regex::Lazy(r) | Regex::Possessive(r) | Regex::MatchCapture(_, r) => {
            first_into(r, out, depth + 1)
        }
        Regex::MatchConcat(items) => {
            for item in items {
                match item {
                    Regex::AssertBeginning
                    | Regex::AssertEnd
                    | Regex::AssertWordBoundary
                    | Regex::AssertPositive(..)
                    | Regex::AssertNegative(..) => continue,
                    other => return first_into(other, out, depth + 1),
                }
            }
            false
        }
        _ => false,
    }
}

/// The memory of the probe for one line.
#[derive(Debug, Default)]
pub struct DeadEnds(pub HashSet<(usize, usize)>, pub HashSet<usize>);

impl DeadEnds {
    /// Forgets all dead ends, for a new line.
    pub fn clear(&mut self) {
        self.0.clear();
        self.1.clear();
    }
}

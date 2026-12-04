//! A port of `Regex.KDE` from skylighting-core 0.15: the regular expression
//! engine for the patterns in KDE syntax definitions.
//!
//! The matcher is set based. It follows all alternatives at the same time.
//! Each partial match records its choices in a path. The match with the
//! smallest path is the match that a backtracking engine such as PCRE finds
//! first. A match always starts at byte 0 of the input (an implicit `^`).
//!
//! The tokenizer gives the matcher the rest of the current line, as
//! skylighting does. Look-behind therefore cannot see text before the
//! current position, and `^`, `\A` and `\G` all mean "byte 0 of the input".

use std::collections::{BTreeMap, HashMap, HashSet};

mod characters;
mod compile;
mod fast;
mod match_set;
mod search;
#[cfg(test)]
mod tests;

use characters::CharPred;
pub(crate) use characters::{is_alpha_num, is_word_char};
pub(crate) use compile::compile_expression;
use compile::{MAX_TREE_DEPTH, MAX_TREE_NODES, children, mconcat, too_large};
pub(crate) use match_set::match_budgeted;
#[cfg(test)]
pub(crate) use search::with_probe_check;
use search::{ordered_search_applies, probe_applies};

/// The direction in which a sub-pattern consumes the input. Look-behind
/// assertions match backward.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Direction {
    /// From left to right.
    Forward,
    /// From right to left.
    Backward,
}

/// A compiled pattern: the abstract syntax tree of `Regex.KDE`.
///
/// `MatchConcat` holds a flat list where the Haskell type nests binary
/// nodes. The matcher flattens nested concatenations, so the two forms give
/// the same results.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Regex {
    /// `.`: any one character.
    MatchAnyChar,
    /// `%N`: the text of capture N of the rule that started the context.
    /// Without substitution it matches the literal text `%N`.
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

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Compiled {
    pub(crate) expression: Regex,
    groups: HashMap<usize, Regex>,
    first: Option<FirstChars>,
    /// The backtracking matcher, for a pattern where it gives the result
    /// of the set search.
    fast: Option<fast::Fast>,
    ordered: bool,
    probe: bool,
}

impl Compiled {
    /// False when no match can start with `c`: [`Compiled::search`] then
    /// returns `None` at once.
    #[inline(always)]
    pub(crate) fn can_start_with(&self, c: char) -> bool {
        self.first.as_ref().is_none_or(|first| first.allows(c))
    }

    pub(crate) fn search(
        &self,
        input: &str,
        max_steps: usize,
        dead_ends: &mut DeadEnds,
        base: usize,
    ) -> Option<(Option<RegexMatch>, usize)> {
        if let Some(first) = &self.first
            && !input.chars().next().is_some_and(|c| first.allows(c))
        {
            return None;
        }
        let mut fast_steps = 0;
        let compiled_key = std::ptr::from_ref(self) as usize;
        if let Some(fast) = &self.fast
            && !(self.probe && dead_ends.1.contains(&compiled_key))
        {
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
                    return Some((found, steps));
                }
                Err(bail) => {
                    fast_steps = bail.steps;
                    if bail.budget_exhausted || fast_steps >= max_steps {
                        return Some((None, fast_steps.min(max_steps)));
                    }
                    if self.probe {
                        dead_ends.1.insert(compiled_key);
                    }
                }
            }
        }
        let remaining_budget = max_steps.saturating_sub(fast_steps);
        let (found, fallback_steps) = match_budgeted(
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
        Some((found, total_steps))
    }

    #[cfg(test)]
    pub(crate) fn search_set(
        &self,
        input: &str,
        search: Search<'_>,
    ) -> (Option<RegexMatch>, usize) {
        match_budgeted(&self.groups, &self.expression, input, search)
    }
}

pub(crate) fn compile(
    pattern: &str,
    case_sensitive: bool,
    minimal: bool,
) -> Result<Compiled, String> {
    let expression = compile_expression(pattern, case_sensitive, minimal)?;
    Ok(Compiled {
        groups: capturing_groups(&expression),
        first: first_chars_of_match(&expression),
        fast: fast::Fast::new(&expression),
        ordered: ordered_search_applies(&expression),
        probe: probe_applies(&expression),
        expression,
    })
}

/// The characters that can start a match: each match of the pattern
/// consumes a first character that satisfies one of the predicates. A
/// bitmap holds the result of the predicates for each ASCII character.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct FirstChars {
    preds: Vec<CharPred>,
    ascii: u128,
}

impl FirstChars {
    fn new(preds: Vec<CharPred>) -> FirstChars {
        let ascii = (0..128u8)
            .filter(|&b| preds.iter().any(|p| p.matches(char::from(b))))
            .fold(0, |bits, b| bits | 1 << b);
        FirstChars { preds, ascii }
    }

    /// Tests whether a match can start with `c`.
    #[inline(always)]
    pub(crate) fn allows(&self, c: char) -> bool {
        match u8::try_from(c) {
            Ok(b) if b < 128 => self.ascii >> b & 1 == 1,
            _ => self.preds.iter().any(|p| p.matches(c)),
        }
    }
}

/// The deepest pattern tree that [`first_chars`] looks into.
const MAX_FIRST_DEPTH: usize = 64;

/// The first characters of the matches of `re`, or `None` when the pattern
/// can match the empty string, or when its first step is not one simple
/// character (a back-reference, `%N`, a subroutine, `.`).
pub(crate) fn first_chars(re: &Regex) -> Option<FirstChars> {
    let mut preds = Vec::new();
    first_into(re, &mut preds, 0).then(|| FirstChars::new(preds))
}

/// The first characters of the matches of `re`, also through optional
/// parts: the first characters of `a?b` are those of `a` and of `b`.
/// `None` when the pattern can match the empty string or when a possible
/// first step is not one simple character.
fn first_chars_of_match(re: &Regex) -> Option<FirstChars> {
    let mut preds = Vec::new();
    (nullable_first_into(re, &mut preds, 0) == Some(false)).then(|| FirstChars::new(preds))
}

/// Adds the characters that can start a non-empty match of `re` to `out`.
/// The result tells whether `re` can match the empty string; `None` when
/// the first characters are not known.
fn nullable_first_into(re: &Regex, out: &mut Vec<CharPred>, depth: usize) -> Option<bool> {
    if depth > MAX_FIRST_DEPTH {
        return None;
    }
    match re {
        Regex::MatchChar(p) => {
            out.push(p.clone());
            Some(false)
        }
        Regex::MatchNull
        | Regex::AssertBeginning
        | Regex::AssertEnd
        | Regex::AssertWordBoundary
        | Regex::AssertPositive(..)
        | Regex::AssertNegative(..) => Some(true),
        Regex::MatchAlt(a, b) => {
            let a = nullable_first_into(a, out, depth + 1)?;
            let b = nullable_first_into(b, out, depth + 1)?;
            Some(a || b)
        }
        Regex::MatchSome(r) | Regex::Lazy(r) | Regex::Possessive(r) | Regex::MatchCapture(_, r) => {
            nullable_first_into(r, out, depth + 1)
        }
        Regex::MatchConcat(items) => {
            for item in items {
                if !nullable_first_into(item, out, depth + 1)? {
                    return Some(false);
                }
            }
            Some(true)
        }
        Regex::MatchAnyChar
        | Regex::MatchDynamic(_)
        | Regex::MatchCaptured(..)
        | Regex::Subroutine(_) => None,
    }
}

/// Adds the first characters of `re` to `out`; false when they are not known.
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
                    // Zero-width parts only restrict the match; the first
                    // character comes from a later part.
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

/// The capturing groups of a pattern by number, with the whole pattern at
/// key 0. For a number that occurs more than once (`(?|...)`), the first
/// group in pattern order wins, as with Haskell's left-biased union.
pub(crate) fn capturing_groups(re: &Regex) -> HashMap<usize, Regex> {
    let mut groups = HashMap::new();
    let mut stack = vec![re];
    while let Some(node) = stack.pop() {
        match node {
            Regex::MatchCapture(i, inner) => {
                groups.entry(*i).or_insert_with(|| inner.as_ref().clone());
                stack.push(inner);
            }
            Regex::MatchAlt(a, b) => {
                stack.push(b);
                stack.push(a);
            }
            _ => stack.extend(children(node).iter().rev()),
        }
    }
    groups.insert(0, re.clone());
    groups
}

/// Replaces each `%N` with the literal text of capture N. A missing
/// capture gives no match. The replacement is case sensitive and leaves
/// placeholders inside `Possessive` and `Lazy` unchanged.
///
/// Checks the node and byte budgets before cloning the tree or expanding
/// captures. The budgets include the copies made for the group table.
pub(crate) fn substitute_dynamic<'c>(
    re: &Regex,
    capture: &impl Fn(usize) -> Option<&'c str>,
) -> Result<Option<Regex>, String> {
    let mut nodes = 0;
    let mut bytes = 0;
    let mut replacements = Vec::new();
    // The result tree and group 0 each contain the full pattern.
    let mut pending = vec![(re, 1, 2, true)];
    while let Some((node, depth, copies, substitute)) = pending.pop() {
        let (size, depth) = match node {
            Regex::MatchDynamic(n) if substitute => {
                let Some(text) = capture(*n) else {
                    return Ok(None);
                };
                bytes += text.len().saturating_mul(copies).min(MAX_TREE_NODES + 1);
                if bytes > MAX_TREE_NODES {
                    return Err(format!("captured text exceeds {MAX_TREE_NODES} bytes"));
                }
                replacements.push(text);
                if text.is_empty() {
                    (1, depth)
                } else {
                    // A concatenation contains the characters and a null node.
                    (text.chars().count() + 2, depth + 1)
                }
            }
            Regex::MatchAlt(a, b) => {
                pending.push((b, depth + 1, copies, substitute));
                pending.push((a, depth + 1, copies, substitute));
                (1, depth)
            }
            _ => {
                let copies = copies + usize::from(matches!(node, Regex::MatchCapture(..)));
                let substitute =
                    substitute && !matches!(node, Regex::Possessive(_) | Regex::Lazy(_));
                pending.extend(
                    children(node)
                        .iter()
                        .rev()
                        .map(|child| (child, depth + 1, copies, substitute)),
                );
                (1, depth)
            }
        };
        nodes += size * copies;
        if nodes > MAX_TREE_NODES || depth > MAX_TREE_DEPTH {
            return Err(too_large());
        }
    }

    // An explicit stack instead of recursion: the tree can be
    // `MAX_TREE_DEPTH` levels deep.
    let mut out = re.clone();
    let mut replacements = replacements.into_iter();
    let mut stack = vec![&mut out];
    while let Some(node) = stack.pop() {
        if matches!(node, Regex::MatchDynamic(_)) {
            let Some(text) = replacements.next() else {
                return Ok(None);
            };
            *node = mconcat(
                text.chars()
                    .map(|c| Regex::MatchChar(CharPred::is(c)))
                    .collect(),
            );
            continue;
        }
        match node {
            Regex::MatchAlt(a, b) => {
                stack.push(b);
                stack.push(a);
            }
            Regex::MatchConcat(items) => stack.extend(items.iter_mut().rev()),
            Regex::MatchSome(r)
            | Regex::MatchCapture(_, r)
            | Regex::AssertPositive(_, r)
            | Regex::AssertNegative(_, r) => stack.push(r),
            _ => {}
        }
    }
    Ok(Some(out))
}

/// A successful match.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct RegexMatch {
    /// The byte length of the matched prefix of the input.
    pub(crate) len: usize,
    /// Group number to (byte offset, byte length) in the input. A group
    /// captured inside a look-behind has length 0 (skylighting stores a
    /// negative length, which also slices to the empty string).
    pub(crate) captures: BTreeMap<usize, (usize, usize)>,
}

/// Matches `re` at the start of `input` and returns the match that PCRE
/// finds first. Computes the capturing groups for subroutine calls.
#[cfg(test)]
pub(crate) fn match_regex(re: &Regex, input: &str) -> Option<RegexMatch> {
    match_with_groups(&capturing_groups(re), re, input)
}

/// Like [`match_regex`] with the groups from [`capturing_groups`], so that
/// a caller can compute them once per pattern.
#[cfg(test)]
pub(crate) fn match_with_groups(
    groups: &HashMap<usize, Regex>,
    re: &Regex,
    input: &str,
) -> Option<RegexMatch> {
    tests::run_match(groups, re, input, tests::MAX_STEPS)
}

/// How one match call searches.
pub(crate) struct Search<'a> {
    /// The work budget of the call in steps.
    pub(crate) max_steps: usize,
    /// From [`ordered_search_applies`]: the ordered search runs first.
    pub(crate) ordered: bool,
    /// From [`probe_applies`]: the probe runs on the whole pattern first.
    pub(crate) probe: bool,
    /// The memory of the probe for the line that holds the input.
    pub(crate) dead_ends: &'a mut DeadEnds,
    /// The byte offset of the input in that line.
    pub(crate) base: usize,
}

/// The memory of the probe for one line: the ends of a pass of a
/// repetition from which the rest of the pattern (or of the assertion that
/// holds the repetition) has no match, by (address of the repeated
/// pattern, byte offset in the line). The addresses belong to the compiled
/// patterns of the syntax definitions, so the memory is valid for each
/// call on the same line. A pattern that lives for one call only (a
/// dynamic rule) needs its own empty memory.
/// Tuple field `0` stores dead-end `(pattern_ptr, line_offset)` pairs for the
/// probe; field `1` stores `Compiled` pointers whose fast matcher bailed on the
/// current line so subsequent positions go directly to the memoized probe.
#[derive(Debug, Default)]
pub(crate) struct DeadEnds(HashSet<(usize, usize)>, HashSet<usize>);

impl DeadEnds {
    /// Forgets all dead ends, for a new line.
    pub(crate) fn clear(&mut self) {
        self.0.clear();
        self.1.clear();
    }
}

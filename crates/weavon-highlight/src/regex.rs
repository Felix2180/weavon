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
    /// For patterns that always consume >= 2 bytes with an ASCII byte 0:
    /// ASCII bitmap of allowed byte 1 values. Non-ASCII byte 1 is always
    /// allowed conservatively when `second_wide` is true.
    second: Option<(u128, bool)>,
    /// Required ASCII byte set: every match must contain at least one byte from
    /// this mask (checked on short tails `<= 64` bytes to reject e.g. float/complex
    /// regexes on integer literals without entering the matcher).
    must_have: Option<u128>,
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

    /// 128-bit mask of ASCII bytes that a match can start with.
    #[inline(always)]
    pub(crate) fn ascii_start_mask(&self) -> u128 {
        self.first.as_ref().map_or(u128::MAX, |first| first.ascii)
    }

    #[inline(always)]
    pub(crate) fn prefix_allows(&self, input: &str) -> bool {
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

    pub(crate) fn search(
        &self,
        input: &str,
        max_steps: usize,
        dead_ends: &mut DeadEnds,
        base: usize,
    ) -> Option<(Option<RegexMatch>, usize)> {
        if !self.prefix_allows(input) {
            return None;
        }
        Some(self.search_after_prefix(input, max_steps, dead_ends, base))
    }

    /// Runs the compiled matcher after the caller has already verified
    /// [`Compiled::prefix_allows`].
    pub(crate) fn search_after_prefix(
        &self,
        input: &str,
        max_steps: usize,
        dead_ends: &mut DeadEnds,
        base: usize,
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
                            captures: BTreeMap::new(),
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
        (found, total_steps)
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
    let first = first_chars_of_match(&expression);
    let must_have = required_ascii_mask(&expression, 0).filter(|&mask| {
        mask.count_ones() <= 6
            && first
                .as_ref()
                .is_none_or(|f| (f.ascii & !mask) != 0 || f.preds.iter().any(fast::may_be_wide))
    });
    Ok(Compiled {
        groups: capturing_groups(&expression),
        first,
        second: second_chars_of_match(&expression),
        must_have,
        fast: fast::Fast::new(&expression),
        ordered: ordered_search_applies(&expression),
        probe: probe_applies(&expression),
        expression,
    })
}

/// Summary of the first two bytes of a pattern, used to derive a fast 2nd-byte
/// filter for patterns that always match >= 2 bytes starting with an ASCII byte.
#[derive(Clone, Copy)]
struct Prefix2 {
    min_len: u8,
    nullable: bool,
    len1_possible: bool,
    b0_ascii: u128,
    b0_wide: bool,
    b1_ascii: u128,
    b1_wide: bool,
}

impl Prefix2 {
    const EPS: Self = Self {
        min_len: 0,
        nullable: true,
        len1_possible: false,
        b0_ascii: 0,
        b0_wide: false,
        b1_ascii: 0,
        b1_wide: false,
    };

    fn alt(self, other: Self) -> Self {
        Self {
            min_len: self.min_len.min(other.min_len),
            nullable: self.nullable || other.nullable,
            len1_possible: self.len1_possible || other.len1_possible,
            b0_ascii: self.b0_ascii | other.b0_ascii,
            b0_wide: self.b0_wide || other.b0_wide,
            b1_ascii: self.b1_ascii | other.b1_ascii,
            b1_wide: self.b1_wide || other.b1_wide,
        }
    }

    fn concat(self, other: Self) -> Self {
        let mut b0_ascii = self.b0_ascii;
        let mut b0_wide = self.b0_wide;
        let mut b1_ascii = self.b1_ascii;
        let mut b1_wide = self.b1_wide;
        if self.nullable {
            b0_ascii |= other.b0_ascii;
            b0_wide |= other.b0_wide;
            b1_ascii |= other.b1_ascii;
            b1_wide |= other.b1_wide;
        }
        if self.len1_possible {
            if self.b0_wide {
                b1_ascii = u128::MAX;
                b1_wide = true;
            } else {
                b1_ascii |= other.b0_ascii;
                b1_wide |= other.b0_wide;
            }
        }
        Self {
            min_len: self.min_len.saturating_add(other.min_len).min(2),
            nullable: self.nullable && other.nullable,
            len1_possible: (self.nullable && other.len1_possible)
                || (self.len1_possible && other.nullable),
            b0_ascii,
            b0_wide,
            b1_ascii,
            b1_wide,
        }
    }
}

fn prefix2_of(re: &Regex, depth: usize) -> Option<Prefix2> {
    if depth > MAX_FIRST_DEPTH {
        return None;
    }
    match re {
        Regex::MatchChar(p) => Some(Prefix2 {
            min_len: 1,
            nullable: false,
            len1_possible: true,
            b0_ascii: p.ascii_bits(),
            b0_wide: fast::may_be_wide(p),
            b1_ascii: 0,
            b1_wide: false,
        }),
        Regex::MatchAnyChar => Some(Prefix2 {
            min_len: 1,
            nullable: false,
            len1_possible: true,
            b0_ascii: u128::MAX,
            b0_wide: true,
            b1_ascii: 0,
            b1_wide: false,
        }),
        Regex::MatchNull
        | Regex::AssertBeginning
        | Regex::AssertEnd
        | Regex::AssertWordBoundary
        | Regex::AssertPositive(..)
        | Regex::AssertNegative(..) => Some(Prefix2::EPS),
        Regex::MatchCapture(_, r) | Regex::Possessive(r) => prefix2_of(r, depth + 1),
        Regex::MatchSome(r) | Regex::Lazy(r) => {
            let one = prefix2_of(r, depth + 1)?;
            // `r+` is `r` followed by zero or more `r`s; for the first 2 bytes,
            // repeating at most twice captures all possible byte-0 and byte-1 values.
            let two = one.concat(one);
            Some(one.alt(two))
        }
        Regex::MatchAlt(a, b) => Some(prefix2_of(a, depth + 1)?.alt(prefix2_of(b, depth + 1)?)),
        Regex::MatchConcat(items) => {
            let mut acc = Prefix2::EPS;
            for item in items {
                acc = acc.concat(prefix2_of(item, depth + 1)?);
            }
            Some(acc)
        }
        Regex::MatchDynamic(_) | Regex::MatchCaptured(..) | Regex::Subroutine(_) => None,
    }
}

fn second_chars_of_match(re: &Regex) -> Option<(u128, bool)> {
    let p = prefix2_of(re, 0)?;
    if p.min_len >= 2 && !p.b0_wide && !(p.b1_ascii == u128::MAX && p.b1_wide) {
        Some((p.b1_ascii, p.b1_wide))
    } else {
        None
    }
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
        let ascii = preds.iter().fold(0, |bits, p| bits | p.ascii_bits());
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
/// Returns a small ASCII byte bitmask where every match of `re` must contain at
/// least one byte from the mask, or `None` if unknown or not purely ASCII.
fn required_ascii_mask(re: &Regex, depth: usize) -> Option<u128> {
    if depth > MAX_FIRST_DEPTH {
        return None;
    }
    match re {
        Regex::MatchChar(p) => {
            if fast::may_be_wide(p) {
                return None;
            }
            let mut mask = 0u128;
            for b in 0u8..128 {
                if p.matches(char::from(b)) {
                    mask |= 1u128 << b;
                }
            }
            (mask != 0).then_some(mask)
        }
        Regex::MatchSome(r) | Regex::Lazy(r) | Regex::Possessive(r) | Regex::MatchCapture(_, r) => {
            required_ascii_mask(r, depth + 1)
        }
        Regex::MatchAlt(a, b) => {
            Some(required_ascii_mask(a, depth + 1)? | required_ascii_mask(b, depth + 1)?)
        }
        Regex::MatchConcat(items) => {
            let mut best: Option<u128> = None;
            for item in items {
                if let Some(m) = required_ascii_mask(item, depth + 1)
                    && best.is_none_or(|b| m.count_ones() < b.count_ones())
                {
                    best = Some(m);
                }
            }
            best
        }
        _ => None,
    }
}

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

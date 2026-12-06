//! Cold regex compilation, fallback set matching, and analysis compiled at `opt-level = "z"`.

use std::collections::HashMap;

mod compile;
#[cfg(test)]
mod fast_tests;
mod match_set;
mod search;
#[cfg(test)]
mod tests;

pub(crate) use weavon_highlight_core::regex::{
    CharPred, Compiled, Direction, FirstChars, Regex, RegexHooks, RegexMatch, Search, characters,
    fast,
};
#[cfg(test)]
pub(crate) use weavon_highlight_core::regex::{DeadEnds, is_word_char};

pub(crate) use compile::compile_expression;
use compile::{MAX_TREE_DEPTH, MAX_TREE_NODES, children, mconcat, too_large};
pub(crate) use match_set::match_budgeted;
#[cfg(test)]
pub(crate) use search::with_probe_check;
use search::{ordered_search_applies, probe_applies};

/// Cold regex hooks passed into `weavon-highlight-core`'s hot tokenizer.
pub(crate) const COLD_HOOKS: RegexHooks = RegexHooks {
    compile,
    match_budgeted,
    substitute_dynamic,
    capturing_groups,
};

#[cold]
#[inline(never)]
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
#[cold]
#[inline(never)]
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
#[cold]
#[inline(never)]
pub(crate) fn substitute_dynamic<'c>(
    re: &Regex,
    capture: &dyn Fn(usize) -> Option<&'c str>,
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

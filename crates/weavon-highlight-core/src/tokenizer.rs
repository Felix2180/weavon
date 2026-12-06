//! A port of `Skylighting.Tokenizer` from skylighting-core 0.15: it splits
//! code into typed tokens with the rules of a KDE syntax definition.
//!
//! The tokenizer works line by line, with a stack of contexts. In each step
//! it tries the rules of the top context at the current position. A rule that
//! fails leaves no trace: the line state goes back to its value before the
//! attempt. The context stack changes only after a rule has matched, so the
//! state that a failed attempt can change is the scalar line state.

use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hasher};
use std::ops::Range;
use std::rc::Rc;
use std::time::Instant;

use crate::regex;
/// Trait implemented by `weavon_highlight::Registry` so the hot tokenizer
/// can resolve cross-syntax contexts without depending on the cold registry crate.
pub trait SyntaxLookup {
    /// Looks up a syntax definition by full name.
    fn get(&self, name: &str) -> Option<&Syntax>;
}
pub use crate::regex::RegexHooks;
use crate::syntax::{
    Context, ContextName, ContextSwitch, FirstCharIndex, KeywordGroup, KeywordList, Matcher, Re,
    Rule, Syntax,
};
use crate::token::{SourceLine, Token, TokenType};

mod matchers;

/// The limit of steps without progress (skylighting `loopLimit`). After it,
/// the rest of the line gets the attribute of the current context.
const LOOP_LIMIT: usize = 1024;

/// The deepest nesting of rule attempts through child rules and
/// `IncludeRules`, if `max_depth` is not smaller. A deeper attempt is an
/// error.
pub const MAX_RULE_DEPTH: usize = 32;

/// The regular expression work budget of a line, per byte of the line, in
/// matcher steps. It keeps the regular expression work of a line linear in
/// the line length, also for a pattern that scans the rest of the line at
/// each position. When the budget of a line is used up, `RegExpr` rules do
/// not match for the rest of that line.
pub const REGEX_STEPS_PER_BYTE: usize = 1_500;

/// The largest number of rule attempts for one token. Includes that fan out
/// in a bad definition could otherwise take exponential time. Above the
/// limit, tokenization stops with an error.
pub const MAX_RULE_ATTEMPTS: usize = 100_000;

/// Highlights `text` with `syntax`. `registry` supplies the contexts of
/// other syntaxes for context switches and `IncludeRules`. `max_depth` is
/// the largest size of the context stack; a deeper push is an error.
///
/// ```ignore
/// use weavon_highlight::{Registry, highlight};
/// let registry = Registry::embedded();
/// let Some(rust) = registry.lookup("rust") else { return };
/// let lines = highlight(registry, rust, "let x = 1; // note\nx\n", 64);
/// let texts: Option<Vec<String>> = lines
///     .ok()
///     .map(|ls| ls.iter().map(|l| l.iter().map(|t| t.1.as_str()).collect()).collect());
/// assert_eq!(texts, Some(vec!["let x = 1; // note".to_string(), "x".to_string()]));
/// ```
///
/// # Errors
///
/// Returns the error text of skylighting, for example for a context switch
/// to an unknown context, a regular expression that does not compile, or a
/// context stack deeper than `max_depth`. Pandoc then shows plain code.
pub fn highlight(
    registry: &dyn SyntaxLookup,
    hooks: RegexHooks,
    syntax: &Syntax,
    text: &str,
    max_depth: usize,
) -> Result<Vec<SourceLine>, String> {
    tokenize(registry, hooks, syntax, text, max_depth)
}

/// The number of context targets that [`Tokenizer::target`] keeps in a
/// list.
const LISTED_TARGETS: usize = 16;

/// The switch of a fallthrough without a target.
const POP: &[ContextSwitch] = &[ContextSwitch::Pop];

/// The number of lines between two checks of the deadline of
/// [`highlight_with_deadline`].
const DEADLINE_LINES: usize = 64;

/// The reason that [`highlight_with_deadline`] gives no tokens.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HighlightError {
    /// The error text of skylighting, as [`highlight`] gives it.
    Failed(String),
    /// The deadline passed before the highlighter got to the last line.
    DeadlinePassed,
}

impl std::fmt::Display for HighlightError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Failed(message) => f.write_str(message),
            Self::DeadlinePassed => f.write_str("The highlight deadline passed."),
        }
    }
}

impl std::error::Error for HighlightError {}

/// Highlights `text` as [`highlight`] does, and stops when `deadline`
/// passes. The highlighter checks the deadline before the first line and
/// then each 64 lines. `None` is no deadline.
///
/// ```ignore
/// use std::time::Instant;
/// use weavon_highlight::{HighlightError, Registry, highlight_with_deadline};
/// let registry = Registry::embedded();
/// let Some(rust) = registry.lookup("rust") else { return };
/// let late = highlight_with_deadline(registry, rust, "let x;", 64, Some(Instant::now()));
/// assert_eq!(late, Err(HighlightError::DeadlinePassed));
/// assert!(highlight_with_deadline(registry, rust, "let x;", 64, None).is_ok());
/// ```
///
/// # Errors
///
/// Returns [`HighlightError::DeadlinePassed`] when the deadline passes,
/// and otherwise the errors of [`highlight`] as
/// [`HighlightError::Failed`].
pub fn highlight_with_deadline(
    registry: &dyn SyntaxLookup,
    hooks: RegexHooks,
    syntax: &Syntax,
    text: &str,
    max_depth: usize,
    deadline: Option<Instant>,
) -> Result<Vec<SourceLine>, HighlightError> {
    Tokenizer::new(registry, hooks, syntax, text, max_depth)
        .map_err(HighlightError::Failed)?
        .run_until(text, deadline)
}

#[cold]
#[inline(never)]
fn err_too_many_attempts() -> String {
    format!("More than {MAX_RULE_ATTEMPTS} rule attempts at one position")
}

#[cold]
#[inline(never)]
fn err_rule_depth(limit: usize) -> String {
    format!("Child rules or IncludeRules nest deeper than {limit}")
}

/// Reusable scratch state for [`SliceSessionCore::tokenize_slices`], caching
/// resolved context targets and internal buffers across code blocks that share
/// a `Registry`.
pub struct SliceSessionCore<'s> {
    registry: &'s dyn SyntaxLookup,
    hooks: RegexHooks,
    last_syntax: Option<(*const Syntax, &'s Context, Option<&'s Syntax>)>,
    targets: Vec<(*const ContextName, &'s Context)>,
    more_targets: AddressMap<*const ContextName, &'s Context>,
    including: Vec<&'s Context>,
    dead_ends: regex::DeadEnds,
    range_memo: AddressMap<char, (usize, Option<usize>)>,
    stop_masks: Vec<(*const Context, Option<u128>)>,
}

impl<'s> SliceSessionCore<'s> {
    /// Creates a new reusable session bound to `registry`.
    pub fn new(registry: &'s dyn SyntaxLookup, hooks: RegexHooks) -> Self {
        Self {
            registry,
            hooks,
            last_syntax: None,
            targets: Vec::new(),
            more_targets: AddressMap::default(),
            including: Vec::new(),
            dead_ends: regex::DeadEnds::default(),
            range_memo: AddressMap::default(),
            stop_masks: Vec::new(),
        }
    }

    /// Calls `emit` with the zero-based line index, token type, and a slice of
    /// `text`, as [`tokenize_slices`] does while reusing cached context targets
    /// and scratch buffers across calls.
    pub fn tokenize_slices<'text>(
        &mut self,
        syntax: &'s Syntax,
        text: &'text str,
        max_depth: usize,
        emit: impl FnMut(usize, TokenType, &'text str),
    ) -> Result<(), String> {
        self.tokenize_slices_counted(syntax, text, max_depth, None, emit)
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    /// Calls `emit` with the zero-based line index, token type, and a slice of
    /// `text`, optionally checking `deadline`, and returns the total line count.
    pub fn tokenize_slices_counted<'text>(
        &mut self,
        syntax: &'s Syntax,
        text: &'text str,
        max_depth: usize,
        deadline: Option<Instant>,
        mut emit: impl FnMut(usize, TokenType, &'text str),
    ) -> Result<usize, HighlightError> {
        let syntax_ptr = std::ptr::from_ref(syntax);
        let (start, own) = match self.last_syntax {
            Some((ptr, start, own)) if ptr == syntax_ptr => (start, own),
            _ => {
                let start = lookup_context(syntax, &syntax.starting_context).ok_or_else(|| {
                    HighlightError::Failed("No starting context specified".into())
                })?;
                let own = self
                    .registry
                    .get(&syntax.name)
                    .filter(|own| std::ptr::eq(*own, syntax));
                self.last_syntax = Some((syntax_ptr, start, own));
                (start, own)
            }
        };
        let mut tokenizer =
            Tokenizer::new_resolved(self.registry, self.hooks, start, own, text, max_depth);
        std::mem::swap(&mut tokenizer.targets, &mut self.targets);
        std::mem::swap(&mut tokenizer.more_targets, &mut self.more_targets);
        std::mem::swap(&mut tokenizer.including, &mut self.including);
        std::mem::swap(&mut tokenizer.dead_ends, &mut self.dead_ends);
        std::mem::swap(&mut tokenizer.range_memo, &mut self.range_memo);
        std::mem::swap(&mut tokenizer.stop_masks, &mut self.stop_masks);
        tokenizer.including.clear();
        let result = (|| {
            let mut count = 0usize;
            for (i, line) in lines(text).enumerate() {
                if let Some(deadline) = deadline
                    && i.is_multiple_of(DEADLINE_LINES)
                    && Instant::now() >= deadline
                {
                    return Err(HighlightError::DeadlinePassed);
                }
                count = i + 1;
                let mut pending: Option<Piece> = None;
                let mut flush = |(kind, start, end)| {
                    if let Some(slice) = line.get(start..end) {
                        emit(i, kind, slice);
                    }
                };
                tokenizer
                    .scan_line(line, i + 1, |(kind, start, end)| {
                        if let Some((previous_kind, _, previous_end)) = &mut pending
                            && *previous_kind == kind
                            && *previous_end == start
                        {
                            *previous_end = end;
                        } else if let Some(previous) = pending.replace((kind, start, end)) {
                            flush(previous);
                        }
                    })
                    .map_err(HighlightError::Failed)?;
                if let Some(previous) = pending {
                    flush(previous);
                }
            }
            Ok(count)
        })();
        std::mem::swap(&mut tokenizer.targets, &mut self.targets);
        std::mem::swap(&mut tokenizer.more_targets, &mut self.more_targets);
        std::mem::swap(&mut tokenizer.including, &mut self.including);
        std::mem::swap(&mut tokenizer.dead_ends, &mut self.dead_ends);
        std::mem::swap(&mut tokenizer.range_memo, &mut self.range_memo);
        std::mem::swap(&mut tokenizer.stop_masks, &mut self.stop_masks);
        result
    }
}

/// Calls `emit` with the zero-based line index, token type, and a slice of `text`.
///
/// Empty lines produce no calls. Line feeds are excluded from the slices.
/// A token whose text spans a gap in the input is emitted as separate slices.
/// The tokenizer keeps its context across lines.
///
/// # Errors
///
/// Returns the same error as [`highlight`]. The callback can receive slices
/// before an error occurs.
pub fn tokenize_slices<'text>(
    registry: &dyn SyntaxLookup,
    hooks: RegexHooks,
    syntax: &Syntax,
    text: &'text str,
    max_depth: usize,
    emit: impl FnMut(usize, TokenType, &'text str),
) -> Result<(), String> {
    SliceSessionCore::new(registry, hooks).tokenize_slices(syntax, text, max_depth, emit)
}

/// The crate-internal entry point; see [`highlight`].
pub fn tokenize(
    registry: &dyn SyntaxLookup,
    hooks: RegexHooks,
    syntax: &Syntax,
    text: &str,
    max_depth: usize,
) -> Result<Vec<SourceLine>, String> {
    Tokenizer::new(registry, hooks, syntax, text, max_depth)?.run(text)
}

/// The largest regular expression work of one line of `text`, in matcher
/// steps per byte of the line. The budget tests of the clean-room languages
/// use it, with the context stack limit of the writers (128).
#[cfg(any(test, feature = "test-hooks"))]
pub fn worst_regex_steps_per_byte(
    registry: &dyn SyntaxLookup,
    hooks: RegexHooks,
    syntax: &Syntax,
    text: &str,
) -> Result<usize, String> {
    let mut tk = Tokenizer::new(registry, hooks, syntax, text, 128)?;
    let mut worst = 0;
    for (i, l) in lines(text).enumerate() {
        let before = tk.regex_steps;
        tk.scan_line(l, i + 1, |_| {})?;
        worst = worst.max((tk.regex_steps - before) / (l.len() + 1));
    }
    Ok(worst)
}

/// The lines of a text as `Data.ByteString.lines` gives them: a final
/// newline gives no extra empty line, and `\r` stays in the line.
pub fn lines(text: &str) -> impl Iterator<Item = &str> {
    let body = text.strip_suffix('\n').unwrap_or(text);
    let none = text.is_empty();
    body.split('\n').filter(move |_| !none)
}

/// `Data.Char.isSpace` on one byte of `Data.ByteString.Char8`.
fn is_space_byte(b: u8) -> bool {
    matches!(b, 9..=13 | 32 | 0xa0)
}

/// Haskell `lookupContext`: an empty name means the starting context.
pub fn lookup_context<'s>(syntax: &'s Syntax, name: &str) -> Option<&'s Context> {
    if name.is_empty() {
        if syntax.starting_context.is_empty() {
            None
        } else {
            syntax.context(&syntax.starting_context)
        }
    } else {
        syntax.context(name)
    }
}

/// The smallest and the largest number of rules of a context with an
/// index. A context of one rule gains nothing from it.
const INDEXED_RULES: std::ops::RangeInclusive<usize> = 2..=64;

fn plain_keyword_delims(rule: &Rule) -> Option<u128> {
    if rule.column.is_some()
        || rule.first_non_space
        || rule.dynamic
        || !rule.children.is_empty()
        || rule.lookahead
        || !rule.context_switch.is_empty()
    {
        return None;
    }
    let Matcher::Keyword(attr, KeywordList::Resolved(words)) = &rule.matcher else {
        return None;
    };
    if words.is_folded() {
        return None;
    }
    attr.delims.ascii_only()
}

/// The index of `rules` by the next character, or `None` for a context
/// whose number of rules is not in [`INDEXED_RULES`].
fn rule_index(
    rules: &[Rule],
    compile: fn(&str, bool, bool) -> Result<regex::Compiled, String>,
) -> Option<Box<FirstCharIndex>> {
    if !INDEXED_RULES.contains(&rules.len()) {
        return None;
    }
    let mut kw_groups = Vec::new();
    let mut kw_group_of = [u8::MAX; 64];
    let mut start = 0usize;
    while start < rules.len() {
        let Some(delims) = plain_keyword_delims(&rules[start]) else {
            start += 1;
            continue;
        };
        let mut end = start + 1;
        while end < rules.len() && plain_keyword_delims(&rules[end]) == Some(delims) {
            end += 1;
        }
        if end - start >= 2
            && kw_groups.len() < usize::from(u8::MAX)
            && let Some(group) = KeywordGroup::build(start, &rules[start..end], delims)
        {
            let gi = kw_groups.len() as u8;
            kw_groups.push(group);
            for slot in &mut kw_group_of[start..end] {
                *slot = gi;
            }
        }
        start = end;
    }
    let mut index = Box::new(FirstCharIndex {
        ascii: [0; 128],
        other: 0,
        static_mask: 0,
        deferred_rules: 0,
        kw_groups: kw_groups.into_boxed_slice(),
        kw_group_of,
    });
    for (i, rule) in rules.iter().enumerate() {
        let bit = 1u64 << i;
        let is_deferred = match &rule.matcher {
            Matcher::IncludeRules(_) => {
                rule.column.is_none()
                    && !rule.first_non_space
                    && rule.children.is_empty()
                    && !rule.lookahead
                    && rule.context_switch.is_empty()
            }
            Matcher::StringDetect(s) => {
                rule.dynamic
                    && rule.case_sensitive
                    && rule.column.is_none()
                    && !rule.first_non_space
                    && rule.children.is_empty()
                    && s.len() == 2
                    && s.as_bytes()[0] == b'%'
                    && s.as_bytes()[1].is_ascii_digit()
            }
            _ => false,
        };
        if is_deferred {
            index.deferred_rules |= bit;
        }
        let ascii_mask = rule_ascii_mask(rule, compile);
        if !is_deferred {
            index.static_mask |= ascii_mask;
        }
        if ascii_mask == u128::MAX {
            for slot in &mut index.ascii {
                *slot |= bit;
            }
        } else {
            let mut m = ascii_mask;
            while m != 0 {
                let b = m.trailing_zeros() as usize;
                index.ascii[b] |= bit;
                m &= m - 1;
            }
        }
        if may_start_non_ascii(rule) {
            index.other |= bit;
        }
    }
    Some(index)
}

const ASCII_DIGITS_MASK: u128 = 0x03ffu128 << b'0';
const ASCII_SPACES_MASK: u128 =
    (1u128 << 9) | (1u128 << 10) | (1u128 << 11) | (1u128 << 12) | (1u128 << 13) | (1u128 << 32);
const ASCII_IDENT_MASK: u128 =
    (0x03ff_ffffu128 << b'A') | (0x03ff_ffffu128 << b'a') | (1u128 << b'_');

/// 128-bit mask of ASCII bytes that `rule` may start with, computed in O(1)
/// instead of probing all 128 bytes individually.
fn rule_ascii_mask(
    rule: &Rule,
    compile: fn(&str, bool, bool) -> Result<regex::Compiled, String>,
) -> u128 {
    match &rule.matcher {
        Matcher::DetectChar(d) | Matcher::Detect2Chars(d, _) => {
            if rule.dynamic && d.is_ascii_digit() {
                u128::MAX
            } else if d.is_ascii() {
                1u128 << (*d as u8)
            } else {
                0
            }
        }
        Matcher::AnyChar(set) => set.ascii_mask(),
        Matcher::StringDetect(s) => {
            if rule.dynamic || !rule.case_sensitive {
                u128::MAX
            } else {
                match s.as_bytes().first() {
                    Some(&b) if b < 128 => 1u128 << b,
                    _ => 0,
                }
            }
        }
        Matcher::WordDetect(s) => {
            if !rule.case_sensitive {
                u128::MAX
            } else {
                match s.as_bytes().first() {
                    Some(&b) if b < 128 => 1u128 << b,
                    _ => 0,
                }
            }
        }
        Matcher::RegExpr(re) => {
            if rule.dynamic {
                u128::MAX
            } else {
                match re.compiled_with(compile) {
                    Ok(compiled) => compiled.ascii_start_mask(),
                    Err(_) => u128::MAX,
                }
            }
        }
        Matcher::Keyword(attr, KeywordList::Resolved(words)) => {
            !attr.delims.ascii_mask() & words.first_ascii_mask()
        }
        Matcher::Int | Matcher::HlCOct | Matcher::HlCHex => ASCII_DIGITS_MASK,
        Matcher::Float => ASCII_DIGITS_MASK | (1u128 << b'.'),
        Matcher::HlCStringChar => 1u128 << b'\\',
        Matcher::HlCChar => 1u128 << b'\'',
        Matcher::DetectSpaces => ASCII_SPACES_MASK,
        Matcher::DetectIdentifier => ASCII_IDENT_MASK,
        Matcher::LineContinue(d) | Matcher::RangeDetect(d, _) => {
            if d.is_ascii() {
                1u128 << (*d as u8)
            } else {
                0
            }
        }
        Matcher::Keyword(_, KeywordList::Unresolved(_)) | Matcher::IncludeRules(_) => u128::MAX,
    }
}

/// False when `rule` cannot match before a non-ASCII character.
fn may_start_non_ascii(rule: &Rule) -> bool {
    match &rule.matcher {
        Matcher::DetectChar(d) | Matcher::Detect2Chars(d, _) => {
            rule.dynamic && d.is_ascii_digit() || !d.is_ascii()
        }
        Matcher::LineContinue(d) | Matcher::RangeDetect(d, _) => !d.is_ascii(),
        Matcher::StringDetect(s) => {
            rule.dynamic || !rule.case_sensitive || s.bytes().next().is_some_and(|b| b >= 128)
        }
        Matcher::WordDetect(s) => {
            !rule.case_sensitive || s.bytes().next().is_some_and(|b| b >= 128)
        }
        Matcher::AnyChar(set) => set.has_non_ascii(),
        Matcher::Int
        | Matcher::HlCOct
        | Matcher::HlCHex
        | Matcher::Float
        | Matcher::HlCStringChar
        | Matcher::HlCChar
        | Matcher::DetectSpaces
        | Matcher::DetectIdentifier => false,
        Matcher::RegExpr(_) | Matcher::Keyword(..) | Matcher::IncludeRules(_) => true,
    }
}

/// A token of the current line before [`normalize`]: the type and the
/// byte range of the text in the line.
pub type Piece = (TokenType, usize, usize);

/// `normalizeHighlighting`: drops empty tokens and joins a token with the
/// directly following tokens of the same type. Each token of the result
/// gets one allocation for its text.
#[cfg(any(test, feature = "test-hooks"))]
pub fn normalize(line: &str, pieces: &[Piece]) -> Vec<Token> {
    normalize_inner(line, pieces)
}
fn normalize_inner(line: &str, pieces: &[Piece]) -> Vec<Token> {
    let mut count = 0;
    join_pieces(pieces, |_, _| count += 1);
    let mut out = Vec::with_capacity(count);
    join_pieces(pieces, |tt, group| {
        let len = group.iter().map(|(_, s, e)| e - s).sum();
        let mut text = String::with_capacity(len);
        for (_, s, e) in group {
            text.push_str(line.get(*s..*e).unwrap_or(""));
        }
        out.push((tt, text));
    });
    out
}

/// Calls `emit` for each token of [`normalize`] with the pieces that make
/// its text, in order.
fn join_pieces(pieces: &[Piece], mut emit: impl FnMut(TokenType, &[Piece])) {
    // The type and the pieces of the last token of the result.
    let mut last: Option<(TokenType, usize, usize)> = None;
    // True when the last token can take more text: the pieces between it
    // and the current one were all of its type.
    let mut open = false;
    for (i, &(tt, start, end)) in pieces.iter().enumerate() {
        match &mut last {
            Some((last_tt, _, to)) if open && *last_tt == tt => *to = i + 1,
            _ if start == end => open = false,
            _ => {
                if let Some((last_tt, from, to)) = last {
                    emit(last_tt, pieces.get(from..to).unwrap_or(&[]));
                }
                last = Some((tt, i, i + 1));
                open = true;
            }
        }
    }
    if let Some((last_tt, from, to)) = last {
        emit(last_tt, pieces.get(from..to).unwrap_or(&[]));
    }
}

/// The ranges of one match in the input. Rule attempts share the captures.
#[derive(Clone, Default)]
struct Captures<'l>(Option<Rc<CaptureSet<'l>>>);

struct CaptureSet<'l> {
    line: &'l str,
    /// The groups in ascending order.
    groups: Vec<(usize, Range<usize>)>,
}

impl Captures<'_> {
    fn get(&self, n: usize) -> Option<&str> {
        let set = self.0.as_deref()?;
        let (_, range) = set.groups.iter().find(|(group, _)| *group == n)?;
        Some(set.line.get(range.clone()).unwrap_or(""))
    }

    fn is_empty(&self) -> bool {
        self.0.is_none()
    }

    fn clear(&mut self) {
        self.0 = None;
    }
}

/// A hasher for keys that are addresses or characters: one multiplication
/// instead of SipHash.
#[derive(Default)]
struct AddressHasher(u64);

impl Hasher for AddressHasher {
    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.write_u64(u64::from(b));
        }
    }

    fn write_u32(&mut self, n: u32) {
        self.write_u64(u64::from(n));
    }

    fn write_u64(&mut self, n: u64) {
        self.0 = (self.0 ^ n).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    }

    fn write_usize(&mut self, n: usize) {
        self.write_u64(n as u64);
    }

    fn finish(&self) -> u64 {
        self.0 ^ self.0 >> 29
    }
}

type AddressMap<K, V> = HashMap<K, V, BuildHasherDefault<AddressHasher>>;

/// `Ok(None)` is a failed attempt; `Err` stops tokenization.
type Attempt<T> = Result<Option<T>, String>;

/// A byte range of the current line.
pub type Span = (usize, usize);

type DynamicCache = AddressMap<*const Re, Option<Rc<Dynamic>>>;

struct Frame<'s, 'l> {
    context: &'s Context,
    captures: Captures<'l>,
    /// The dynamic patterns of the context with these captures, by the
    /// address of the rule pattern. Lazily allocated only when a dynamic
    /// regex actually runs in this frame.
    dynamic: Option<Box<DynamicCache>>,
    /// Cached stop mask for this frame (`None` = uncomputed, `Some(mask)` = cached).
    stop_mask: Option<Option<u128>>,
}

impl<'s, 'l> Frame<'s, 'l> {
    #[inline(always)]
    fn new(context: &'s Context) -> Self {
        Frame {
            context,
            captures: Captures::default(),
            dynamic: None,
            stop_mask: None,
        }
    }
}

/// Small inline-backed context frame stack so shallow code blocks (depth <= 4)
/// perform zero heap allocations for the frame stack.
struct FrameStack<'s, 'l> {
    inline: [Option<Frame<'s, 'l>>; 4],
    inline_len: usize,
    overflow: Vec<Frame<'s, 'l>>,
}

impl<'s, 'l> FrameStack<'s, 'l> {
    #[inline(always)]
    fn with_root(root: Frame<'s, 'l>) -> Self {
        Self {
            inline: [Some(root), None, None, None],
            inline_len: 1,
            overflow: Vec::new(),
        }
    }

    #[inline(always)]
    fn len(&self) -> usize {
        self.inline_len + self.overflow.len()
    }

    #[inline(always)]
    fn last(&self) -> Option<&Frame<'s, 'l>> {
        if let Some(frame) = self.overflow.last() {
            Some(frame)
        } else if self.inline_len > 0 {
            self.inline[self.inline_len - 1].as_ref()
        } else {
            None
        }
    }

    #[inline(always)]
    fn last_mut(&mut self) -> Option<&mut Frame<'s, 'l>> {
        if let Some(frame) = self.overflow.last_mut() {
            Some(frame)
        } else if self.inline_len > 0 {
            self.inline[self.inline_len - 1].as_mut()
        } else {
            None
        }
    }

    #[inline(always)]
    fn push(&mut self, frame: Frame<'s, 'l>) {
        if self.inline_len < self.inline.len() && self.overflow.is_empty() {
            self.inline[self.inline_len] = Some(frame);
            self.inline_len += 1;
        } else {
            self.overflow.push(frame);
        }
    }

    #[inline(always)]
    fn pop(&mut self) -> Option<Frame<'s, 'l>> {
        if let Some(frame) = self.overflow.pop() {
            Some(frame)
        } else if self.inline_len > 0 {
            self.inline_len -= 1;
            self.inline[self.inline_len].take()
        } else {
            None
        }
    }

    #[inline(always)]
    fn context_at(&self, idx: usize) -> Option<&'s Context> {
        if idx < self.inline_len {
            self.inline[idx].as_ref().map(|f| f.context)
        } else {
            self.overflow.get(idx - self.inline_len).map(|f| f.context)
        }
    }
}

struct Dynamic {
    re: regex::Regex,
    groups: HashMap<usize, regex::Regex>,
}

#[derive(Clone, Copy)]
struct Cursor {
    byte_pos: usize,
    endline: bool,
    prev_char: char,
    char_column: usize,
    loop_counter: usize,
}

impl Cursor {
    fn new(endline: bool) -> Self {
        Self {
            byte_pos: 0,
            endline,
            prev_char: '\n',
            char_column: 0,
            loop_counter: 0,
        }
    }
}

struct Snapshot<'l> {
    cursor: Cursor,
    line_continuation: bool,
    captures: Captures<'l>,
}

pub struct Tokenizer<'s, 'l> {
    registry: &'s dyn SyntaxLookup,
    hooks: RegexHooks,
    /// The syntax of the call when the registry holds it under its name:
    /// most targets are in it, and it needs no registry lookup.
    own: Option<&'s Syntax>,
    stack: FrameStack<'s, 'l>,
    max_depth: usize,
    line: &'l str,
    cursor: Cursor,
    line_continuation: bool,
    /// A byte index, as skylighting computes it, compared with the
    /// character column.
    first_nonspace: Option<usize>,
    captures: Captures<'l>,
    rule_depth: usize,
    /// The contexts whose rules an `IncludeRules` is trying now, to stop a
    /// cycle of includes.
    including: Vec<&'s Context>,
    /// The contexts of the targets of includes and pushes, by the address
    /// of the target name in the rule or context. Most highlight calls use
    /// few targets: the first [`LISTED_TARGETS`] are in a list, which is
    /// faster than a hash table; the others are in `more_targets`.
    targets: Vec<(*const ContextName, &'s Context)>,
    more_targets: AddressMap<*const ContextName, &'s Context>,
    /// The regular expression steps that the current line can still use.
    regex_budget: usize,
    /// The budget per byte of a line ([`REGEX_STEPS_PER_BYTE`]).
    pub regex_steps_per_byte: usize,
    /// The memory of the regular expression probe for the current line.
    dead_ends: regex::DeadEnds,
    /// All regular expression steps of the run, for the measurements.
    #[cfg(any(test, feature = "test-hooks"))]
    pub regex_steps: usize,
    #[cfg(any(test, feature = "test-hooks"))]
    pub regex_profile: HashMap<&'s str, (usize, usize)>,
    /// Runs the set search alone too for each call of a static pattern, and
    /// counts the calls where the two results differ.
    #[cfg(any(test, feature = "test-hooks"))]
    pub compare_engines: Option<(usize, usize)>,
    attempts: usize,
    /// For `RangeDetect`: for each end character, the position of a search
    /// and its result in the current line.
    range_memo: AddressMap<char, (usize, Option<usize>)>,
    /// Cached capture-independent stop masks across frames and code blocks.
    stop_masks: Vec<(*const Context, Option<u128>)>,
    /// For keyword rules: the byte position in the current line, the
    /// delimiters (ASCII only) and the byte length of the word there.
    word_end: Option<(usize, u128, usize)>,
    /// Work counter for the linear-time test.
    #[cfg(any(test, feature = "test-hooks"))]
    pub steps: usize,
}

impl<'s, 'l> Tokenizer<'s, 'l> {
    pub fn new(
        registry: &'s dyn SyntaxLookup,
        hooks: RegexHooks,
        syntax: &'s Syntax,
        text: &'l str,
        max_depth: usize,
    ) -> Result<Self, String> {
        let start = lookup_context(syntax, &syntax.starting_context)
            .ok_or_else(|| "No starting context specified".to_string())?;
        let own = registry
            .get(&syntax.name)
            .filter(|own| std::ptr::eq(*own, syntax));
        Ok(Self::new_resolved(
            registry, hooks, start, own, text, max_depth,
        ))
    }

    fn new_resolved(
        registry: &'s dyn SyntaxLookup,
        hooks: RegexHooks,
        start: &'s Context,
        own: Option<&'s Syntax>,
        text: &'l str,
        max_depth: usize,
    ) -> Self {
        Tokenizer {
            registry,
            hooks,
            own,
            stack: FrameStack::with_root(Frame::new(start)),
            max_depth: max_depth.max(1),
            line: "",
            cursor: Cursor::new(text.is_empty()),
            line_continuation: false,
            first_nonspace: None,
            captures: Captures::default(),
            rule_depth: 0,
            including: Vec::new(),
            targets: Vec::new(),
            more_targets: AddressMap::default(),
            regex_budget: 0,
            regex_steps_per_byte: REGEX_STEPS_PER_BYTE,
            dead_ends: regex::DeadEnds::default(),
            #[cfg(any(test, feature = "test-hooks"))]
            regex_steps: 0,
            #[cfg(any(test, feature = "test-hooks"))]
            regex_profile: HashMap::new(),
            #[cfg(any(test, feature = "test-hooks"))]
            compare_engines: None,
            attempts: 0,
            range_memo: AddressMap::default(),
            stop_masks: Vec::new(),
            word_end: None,
            #[cfg(any(test, feature = "test-hooks"))]
            steps: 0,
        }
    }

    fn charge(&mut self, n: usize) {
        #[cfg(any(test, feature = "test-hooks"))]
        {
            self.steps += n;
        }
        let _ = n;
    }

    pub fn run(&mut self, text: &'l str) -> Result<Vec<SourceLine>, String> {
        self.run_until(text, None)
            .map_err(|error| error.to_string())
    }

    fn run_until(
        &mut self,
        text: &'l str,
        deadline: Option<Instant>,
    ) -> Result<Vec<SourceLine>, HighlightError> {
        let mut pieces = Vec::new();
        lines(text)
            .enumerate()
            .map(|(i, line)| {
                if i % DEADLINE_LINES == 0 && deadline.is_some_and(|d| Instant::now() >= d) {
                    return Err(HighlightError::DeadlinePassed);
                }
                pieces.clear();
                self.scan_line(line, i + 1, |piece| pieces.push(piece))
                    .map_err(HighlightError::Failed)?;
                Ok(normalize_inner(line, &pieces))
            })
            .collect()
    }

    #[inline(always)]
    fn top(&self) -> Option<&Frame<'s, 'l>> {
        self.stack.last()
    }

    #[inline(always)]
    fn top_context(&self) -> Result<&'s Context, String> {
        self.top()
            .map(|f| f.context)
            .ok_or_else(|| "Empty context stack".to_string())
    }

    #[inline(always)]
    fn rest(&self) -> &'l str {
        self.line.get(self.cursor.byte_pos..).unwrap_or("")
    }

    /// The character at the cursor.
    #[inline(always)]
    fn next_char(&self) -> Option<char> {
        match self.line.as_bytes().get(self.cursor.byte_pos) {
            Some(&b) if b < 128 => Some(char::from(b)),
            Some(_) => self.rest().chars().next(),
            None => None,
        }
    }

    fn snapshot(&self) -> Snapshot<'l> {
        Snapshot {
            cursor: self.cursor,
            line_continuation: self.line_continuation,
            captures: self.captures.clone(),
        }
    }

    fn restore(&mut self, s: Snapshot<'l>) {
        self.cursor = s.cursor;
        self.line_continuation = s.line_continuation;
        self.captures = s.captures;
    }

    pub fn scan_line(
        &mut self,
        line: &'l str,
        linenum: usize,
        mut emit: impl FnMut(Piece),
    ) -> Result<(), String> {
        self.line = line;
        self.cursor = Cursor::new(line.is_empty());
        self.line_continuation = false;
        self.first_nonspace = line.bytes().position(|b| !is_space_byte(b));
        self.range_memo.clear();
        self.word_end = None;
        self.dead_ends.clear();
        self.regex_budget = self.regex_steps_per_byte.saturating_mul(line.len() + 1);
        if line.is_empty() {
            self.switch_until_stable(|c| &c.line_empty_context)?;
            return Ok(());
        }
        while let Some(piece) = self.get_token()? {
            if let Some(piece) = piece {
                emit(piece);
            }
        }
        if self.cursor.endline {
            if !self.line_continuation {
                self.switch_until_stable(|c| &c.line_end_context)?;
            }
            Ok(())
        } else {
            Err(format!(
                "Could not match anything at line {linenum} column {}",
                self.cursor.char_column
            ))
        }
    }

    /// `handleEmptyLine` and `checkLineEnd`: applies the switches of each
    /// new top context until the stack stays the same or a context has no
    /// switches, at most `LOOP_LIMIT` times.
    fn switch_until_stable(
        &mut self,
        pick: fn(&Context) -> &Vec<ContextSwitch>,
    ) -> Result<(), String> {
        for _ in 0..LOOP_LIMIT {
            let switches = pick(self.top_context()?);
            if switches.is_empty() {
                return Ok(());
            }
            // Only the frames that the pops can reach can change.
            let len = self.stack.len();
            let pops = switches
                .iter()
                .filter(|s| matches!(s, ContextSwitch::Pop))
                .count()
                .min(len);
            let start = len - pops;
            let saved: Vec<&'s Context> = (start..len)
                .filter_map(|idx| self.stack.context_at(idx))
                .collect();
            self.switch(switches)?;
            let same = self.stack.len() == len
                && (start..len).zip(&saved).all(|(idx, c)| {
                    self.stack
                        .context_at(idx)
                        .is_some_and(|fc| std::ptr::eq(fc, *c))
                });
            if same {
                return Ok(());
            }
        }
        Ok(())
    }

    fn switch(&mut self, switches: &'s [ContextSwitch]) -> Result<(), String> {
        for s in switches {
            match s {
                ContextSwitch::Pop => {
                    if self.stack.len() > 1 {
                        self.stack.pop();
                    }
                }
                ContextSwitch::Push(target) => {
                    let (syn, name) = target;
                    let context = self
                        .target(target)
                        .ok_or_else(|| format!("Unknown syntax or context: ({syn:?},{name:?})"))?;
                    if self.stack.len() >= self.max_depth {
                        return Err(format!(
                            "Context stack deeper than {} at context {name}##{syn}",
                            self.max_depth
                        ));
                    }
                    self.stack.push(Frame::new(context));
                }
            }
        }
        Ok(())
    }

    /// The context of a target name. The cache key is the address of the
    /// name, which lives as long as the registry.
    fn target(&mut self, target: &'s ContextName) -> Option<&'s Context> {
        let key = std::ptr::from_ref(target);
        if let Some(&(k, context)) = self.targets.first()
            && k == key
        {
            return Some(context);
        }
        if let Some(&(_, context)) = self.targets.iter().find(|(k, _)| *k == key) {
            return Some(context);
        }
        if let Some(&context) = self.more_targets.get(&key) {
            return Some(context);
        }
        let (syn, name) = target;
        let syntax = match self.own {
            Some(own) if own.name == *syn => Some(own),
            _ => self.registry.get(syn),
        };
        let context = syntax.and_then(|s| lookup_context(s, name))?;
        if self.targets.len() < LISTED_TARGETS {
            self.targets.push((key, context));
        } else {
            self.more_targets.insert(key, context);
        }
        Some(context)
    }

    fn add_captures(&mut self) {
        if !self.captures.is_empty() {
            let captures = self.captures.clone();
            if let Some(top) = self.stack.last_mut() {
                top.captures = captures;
                if let Some(dynamic) = top.dynamic.as_mut() {
                    dynamic.clear();
                }
                top.stop_mask = None;
            }
        }
    }

    fn get_capture(&self, n: usize) -> Option<&str> {
        self.top().and_then(|f| f.captures.get(n))
    }

    /// `getToken`. `Ok(None)` is a failure; `Ok(Some(None))` is a step
    /// without a token.
    fn get_token(&mut self) -> Attempt<Option<Piece>> {
        if self.cursor.endline {
            return Ok(None);
        }
        let context = self.top_context()?;
        if self.cursor.loop_counter > LOOP_LIMIT {
            let start = self.cursor.byte_pos;
            let rest = self.rest();
            if let Some(last) = rest.chars().next_back() {
                self.cursor.prev_char = last;
            }
            self.cursor.char_column += rest.chars().count();
            self.charge(rest.len());
            self.cursor.byte_pos = self.line.len();
            self.cursor.endline = true;
            return Ok(Some(Some((context.attribute, start, self.line.len()))));
        }
        self.cursor.loop_counter += 1;
        self.attempts = 0;
        // Fast path: when no rule in `context` (or its included contexts) can
        // start with the next ASCII byte, skip `try_rules` completely and scan
        // the entire non-stop ASCII run in one pass.
        if !context.fallthrough
            && context.fallthrough_context.is_empty()
            && let Some(&b0) = self.line.as_bytes().get(self.cursor.byte_pos)
            && b0 < 128
            && let Some(stop_mask) = self.cached_stop_mask(context)
            && (stop_mask >> b0) & 1 == 0
            && let Some(piece) = self.take_non_stop_ascii(stop_mask, context.attribute)
        {
            return Ok(Some(Some(piece)));
        }
        if let Some(result) = self.try_rules(context)? {
            return Ok(Some(result));
        }
        if !context.fallthrough_context.is_empty() {
            self.switch(&context.fallthrough_context)?;
            Ok(Some(None))
        } else if context.fallthrough {
            self.switch(POP)?;
            Ok(Some(None))
        } else {
            Ok(self
                .normal_chunk()
                .map(|(start, end)| Some((context.attribute, start, end))))
        }
    }

    #[inline]
    fn take_non_stop_ascii(&mut self, stop_mask: u128, attr: TokenType) -> Option<Piece> {
        let bytes = self.line.as_bytes();
        let pos = self.cursor.byte_pos;
        let mut n = 0;
        while pos + n < bytes.len() {
            let b = bytes[pos + n];
            if b >= 128 || (stop_mask >> b) & 1 != 0 {
                break;
            }
            if b == b' ' {
                n += 1;
                while pos + n < bytes.len() && bytes[pos + n] == b' ' {
                    n += 1;
                }
            } else if b.is_ascii_alphanumeric() {
                let word_start = n;
                n += 1;
                let mut non_ascii = false;
                while pos + n < bytes.len() {
                    let c = bytes[pos + n];
                    if c < 128 {
                        if !c.is_ascii_alphanumeric() {
                            break;
                        }
                        n += 1;
                    } else {
                        non_ascii = true;
                        break;
                    }
                }
                if non_ascii {
                    n = word_start;
                    break;
                }
            } else {
                n += 1;
            }
        }
        self.take_ascii(n).map(|(start, end)| (attr, start, end))
    }

    /// Moves the cursor over `byte_len` ASCII bytes (caller guarantees all
    /// `byte_len` bytes are `< 128` and within `self.line`).
    #[inline(always)]
    fn take_ascii(&mut self, byte_len: usize) -> Option<Span> {
        if byte_len == 0 {
            return None;
        }
        let start = self.cursor.byte_pos;
        let end = start + byte_len;
        let last_b = *self.line.as_bytes().get(end - 1)?;
        self.charge(byte_len);
        self.cursor.byte_pos = end;
        self.cursor.endline = end >= self.line.len();
        self.cursor.prev_char = char::from(last_b);
        self.cursor.char_column += byte_len;
        self.cursor.loop_counter = 0;
        Some((start, end))
    }

    /// Moves the cursor over `byte_len` bytes (must land on a UTF-8 char
    /// boundary) and gives their byte range. Fast path when the slice is ASCII.
    #[inline(always)]
    fn take_bytes(&mut self, byte_len: usize) -> Option<Span> {
        if byte_len == 0 {
            return None;
        }
        let start = self.cursor.byte_pos;
        let end = start + byte_len;
        let taken = self.line.get(start..end)?;
        let bytes = taken.as_bytes();
        let (chars, last) = if bytes.is_ascii() {
            (byte_len, char::from(bytes[byte_len - 1]))
        } else {
            (taken.chars().count(), taken.chars().next_back()?)
        };
        self.charge(byte_len);
        self.cursor.byte_pos = end;
        self.cursor.endline = end >= self.line.len();
        self.cursor.prev_char = last;
        self.cursor.char_column += chars;
        self.cursor.loop_counter = 0;
        Some((start, end))
    }

    /// Moves the cursor over `n` characters and gives their byte range.
    #[inline(always)]
    fn take_chars(&mut self, n: usize) -> Option<Span> {
        if n == 0 {
            return None;
        }
        let start = self.cursor.byte_pos;
        let rest = self.rest();
        let bytes = rest.as_bytes();
        let (end, last) = if n == 1 {
            let &b = bytes.first()?;
            if b < 128 {
                (1, char::from(b))
            } else {
                let c = rest.chars().next()?;
                (c.len_utf8(), c)
            }
        } else if let Some(prefix) = bytes.get(..n)
            && prefix.iter().all(|&b| b < 128)
        {
            (n, char::from(prefix[n - 1]))
        } else {
            let end = rest.char_indices().nth(n).map_or(rest.len(), |(i, _)| i);
            let taken = rest.get(..end)?;
            let last = taken.chars().next_back()?;
            (end, last)
        };
        self.charge(end);
        self.cursor.byte_pos += end;
        self.cursor.endline = self.cursor.byte_pos >= self.line.len();
        self.cursor.prev_char = last;
        self.cursor.char_column += n;
        self.cursor.loop_counter = 0;
        Some((start, start + end))
    }

    #[inline]
    fn cached_stop_mask(&mut self, context: &'s Context) -> Option<u128> {
        if let Some(cached) = self.stack.last().and_then(|f| f.stop_mask) {
            return cached;
        }
        let key = std::ptr::from_ref(context);
        let no_captures = self.stack.last().is_none_or(|f| f.captures.is_empty());
        if self.max_depth >= 4
            && no_captures
            && let Some(&(_, mask)) = self.stop_masks.iter().find(|&&(k, _)| k == key)
        {
            if let Some(top) = self.stack.last_mut() {
                top.stop_mask = Some(mask);
            }
            return mask;
        }
        let mut used_capture = false;
        let mask = self.stop_mask_for(context, 0, &mut 0, &mut used_capture);
        if let Some(top) = self.stack.last_mut() {
            top.stop_mask = Some(mask);
        }
        if !used_capture && self.max_depth >= 4 && self.stop_masks.len() < 32 {
            self.stop_masks.push((key, mask));
        }
        mask
    }

    /// Returns a 128-bit mask of all ASCII bytes that could start any rule in
    /// `context` (recursively resolving plain `IncludeRules` and dynamic `%N`
    /// `StringDetect` captures), or `None` if the context cannot be summarized.
    fn stop_mask_for(
        &mut self,
        context: &'s Context,
        depth: usize,
        rule_budget: &mut usize,
        used_capture: &mut bool,
    ) -> Option<u128> {
        if depth > 3 || depth >= MAX_RULE_DEPTH.min(self.max_depth) {
            return None;
        }
        *rule_budget += context.rules.len();
        if *rule_budget > MAX_RULE_ATTEMPTS {
            return None;
        }
        let index = context
            .index
            .0
            .get_or_init(|| rule_index(&context.rules, self.hooks.compile));
        let index = index.as_deref()?;
        let mut mask = index.static_mask;
        let mut deferred = index.deferred_rules;
        while deferred != 0 {
            let i = deferred.trailing_zeros() as usize;
            deferred &= deferred - 1;
            let rule = &context.rules[i];
            match &rule.matcher {
                Matcher::StringDetect(s) => {
                    *used_capture = true;
                    let digit = usize::from(s.as_bytes()[1] - b'0');
                    if let Some(cap) = self.get_capture(digit) {
                        let &first = cap.as_bytes().first()?;
                        if first >= 128 {
                            return None;
                        }
                        mask |= 1u128 << first;
                    }
                }
                Matcher::IncludeRules(target) => {
                    let sub = self.target(target)?;
                    mask |= self.stop_mask_for(sub, depth + 1, rule_budget, used_capture)?;
                }
                _ => return None,
            }
        }
        Some(mask)
    }

    /// Tries the rules of `context` in order and gives the result of the
    /// first rule that matches. The index of the context leaves out the
    /// rules that [`Tokenizer::cannot_match`] rejects for the next
    /// character; they count as attempts all the same.
    fn try_rules(&mut self, context: &'s Context) -> Attempt<Option<Piece>> {
        let index = context
            .index
            .0
            .get_or_init(|| rule_index(&context.rules, self.hooks.compile));
        let Some(index) = index else {
            for rule in &context.rules {
                if let Some(result) = self.try_rule(rule)? {
                    return Ok(Some(result));
                }
            }
            return Ok(None);
        };
        let next_byte = self.line.as_bytes().get(self.cursor.byte_pos).copied();
        let mut candidates = match next_byte {
            None => 0,
            Some(b) if b < 128 => index.ascii[usize::from(b)],
            Some(_) => index.other,
        };
        let limit = MAX_RULE_DEPTH.min(self.max_depth);
        if self.rule_depth < limit {
            let mut next = 0;
            while candidates != 0 {
                let i = candidates.trailing_zeros() as usize;
                candidates &= candidates - 1;
                let gi = index.kw_group_of[i];
                if gi != u8::MAX {
                    let group = &index.kw_groups[usize::from(gi)];
                    let end_rule = usize::from(group.start_rule) + usize::from(group.len);
                    let prev_ok = match u8::try_from(self.cursor.prev_char) {
                        Ok(b) if b < 128 => (group.delims_ascii >> b) & 1 == 1,
                        _ => false,
                    };
                    if prev_ok {
                        let pos = self.cursor.byte_pos;
                        let rest = self.rest();
                        let word_len = match self.word_end {
                            Some((at, set, len)) if at == pos && set == group.delims_ascii => len,
                            _ => {
                                let bytes = rest.as_bytes();
                                let ascii = group.delims_ascii;
                                let mut w = 0;
                                while w < bytes.len() {
                                    let b = bytes[w];
                                    if b < 128 && (ascii >> b) & 1 == 1 {
                                        break;
                                    }
                                    w += 1;
                                }
                                self.word_end = Some((pos, ascii, w));
                                w
                            }
                        };
                        self.charge(word_len);
                        if word_len > 0
                            && let Some(word) = rest.get(..word_len)
                            && let Some((tt, rel)) = group.lookup(word)
                        {
                            let hit = usize::from(group.start_rule) + usize::from(rel);
                            let attempts = hit - next + 1;
                            self.charge(attempts);
                            self.attempts += attempts;
                            if self.attempts > MAX_RULE_ATTEMPTS {
                                return Err(err_too_many_attempts());
                            }
                            if !self.captures.is_empty() {
                                self.captures.clear();
                            }
                            let span = if word.is_ascii() {
                                self.take_ascii(word_len)
                            } else {
                                self.take_bytes(word_len)
                            };
                            return Ok(Some(
                                span.and_then(|(s, e)| (s != e).then_some((tt, s, e))),
                            ));
                        }
                    }
                    let skipped = end_rule - next;
                    self.charge(skipped);
                    self.attempts += skipped;
                    if self.attempts > MAX_RULE_ATTEMPTS {
                        return Err(err_too_many_attempts());
                    }
                    if end_rule >= 64 {
                        candidates = 0;
                    } else {
                        candidates &= !((1u64 << end_rule) - 1);
                    }
                    next = end_rule;
                    continue;
                }
                let skipped = i - next;
                if skipped > 0 {
                    self.charge(skipped);
                    self.attempts += skipped;
                    if self.attempts > MAX_RULE_ATTEMPTS {
                        return Err(err_too_many_attempts());
                    }
                }
                next = i + 1;
                let rule = &context.rules[i];
                if let Matcher::IncludeRules(target) = &rule.matcher
                    && rule.column.is_none()
                    && !rule.first_non_space
                    && rule.children.is_empty()
                    && !rule.lookahead
                    && rule.context_switch.is_empty()
                {
                    self.attempts += 1;
                    self.charge(1);
                    if self.attempts > MAX_RULE_ATTEMPTS {
                        return Err(err_too_many_attempts());
                    }
                    if let Some(b) = next_byte
                        && b < 128
                        && self.including.is_empty()
                        && self.rule_depth + 1 < limit
                        && let Some(sub) = self.target(target)
                        && self.attempts.saturating_add(sub.rules.len()) <= MAX_RULE_ATTEMPTS
                        && let Some(sub_index) = sub.index.0.get().and_then(|o| o.as_deref())
                        && sub_index.ascii[usize::from(b)] == 0
                    {
                        self.charge(sub.rules.len());
                        self.attempts += sub.rules.len();
                        continue;
                    }
                    self.rule_depth += 1;
                    let include_attr = rule.include_attribute.then_some(rule.attribute);
                    let res = self.include_rules(include_attr, target);
                    self.rule_depth -= 1;
                    if let Some(result) = res? {
                        return Ok(Some(result));
                    }
                    continue;
                }
                if let Some(result) = self.try_rule_with(rule, true)? {
                    return Ok(Some(result));
                }
            }
            let tail = context.rules.len() - next;
            if tail > 0 {
                self.charge(tail);
                self.attempts += tail;
                if self.attempts > MAX_RULE_ATTEMPTS {
                    return Err(err_too_many_attempts());
                }
            }
            return Ok(None);
        }
        let mut next = 0;
        while candidates != 0 {
            let i = candidates.trailing_zeros() as usize;
            candidates &= candidates - 1;
            self.skip_rules(i - next)?;
            next = i + 1;
            if let Some(rule) = context.rules.get(i)
                && let Some(result) = self.try_rule(rule)?
            {
                return Ok(Some(result));
            }
        }
        self.skip_rules(context.rules.len() - next)?;
        Ok(None)
    }

    /// The attempts of `n` rules that the index leaves out, with the checks
    /// that [`Tokenizer::try_rule`] makes before it rejects each one.
    fn skip_rules(&mut self, n: usize) -> Result<(), String> {
        if n == 0 {
            return Ok(());
        }
        self.charge(n);
        self.attempts += 1;
        if self.attempts > MAX_RULE_ATTEMPTS {
            return Err(err_too_many_attempts());
        }
        let limit = MAX_RULE_DEPTH.min(self.max_depth);
        if self.rule_depth >= limit {
            return Err(err_rule_depth(limit));
        }
        self.attempts += n - 1;
        if self.attempts > MAX_RULE_ATTEMPTS {
            return Err(err_too_many_attempts());
        }
        Ok(())
    }

    /// `tryRule`. A failure restores the line state.
    fn try_rule(&mut self, rule: &'s Rule) -> Attempt<Option<Piece>> {
        self.try_rule_with(rule, false)
    }

    fn try_rule_with(&mut self, rule: &'s Rule, indexed: bool) -> Attempt<Option<Piece>> {
        self.attempts += 1;
        self.charge(1);
        if self.attempts > MAX_RULE_ATTEMPTS {
            return Err(err_too_many_attempts());
        }
        let limit = MAX_RULE_DEPTH.min(self.max_depth);
        if self.rule_depth >= limit {
            return Err(err_rule_depth(limit));
        }
        let mut precompiled: Option<&'s regex::Compiled> = None;
        if indexed {
            if rule.column.is_some_and(|n| n != self.cursor.char_column)
                || rule.first_non_space && self.first_nonspace != Some(self.cursor.char_column)
            {
                return Ok(None);
            }
            match &rule.matcher {
                Matcher::Keyword(attr, KeywordList::Resolved(_))
                    if !attr.delims.contains(self.cursor.prev_char) =>
                {
                    return Ok(None);
                }
                Matcher::Int | Matcher::HlCOct | Matcher::HlCHex | Matcher::Float
                    if !rule.word_delimiters.contains(self.cursor.prev_char) =>
                {
                    return Ok(None);
                }
                Matcher::LineContinue(c)
                    if self.line.len() - self.cursor.byte_pos != c.len_utf8() =>
                {
                    return Ok(None);
                }
                Matcher::RegExpr(re) if !rule.dynamic => {
                    if let Ok(compiled) = re.compiled_with(self.hooks.compile) {
                        if !compiled.prefix_allows(self.rest()) {
                            return Ok(None);
                        }
                        precompiled = Some(compiled);
                    }
                }
                _ => {}
            }
        } else if self.cannot_match(rule) {
            return Ok(None);
        }
        self.rule_depth += 1;
        let result = if self.captures.is_empty() {
            let saved_cursor = self.cursor;
            let saved_cont = self.line_continuation;
            let res = self.try_rule_inner(rule, precompiled);
            if matches!(res, Ok(None)) {
                self.cursor = saved_cursor;
                self.line_continuation = saved_cont;
                if !self.captures.is_empty() {
                    self.captures.clear();
                }
            }
            res
        } else {
            let before = self.snapshot();
            let res = self.try_rule_inner(rule, precompiled);
            if matches!(res, Ok(None)) {
                self.restore(before);
            }
            res
        };
        self.rule_depth -= 1;
        result
    }

    /// True when `rule` fails at the cursor for a reason that a test of the
    /// position and the next character shows. The full attempt then gives
    /// the same failure, after a snapshot and a restore.
    fn cannot_match(&self, rule: &Rule) -> bool {
        let Some(first) = self.next_char() else {
            return true;
        };
        if rule.column.is_some_and(|n| n != self.cursor.char_column)
            || rule.first_non_space && self.first_nonspace != Some(self.cursor.char_column)
        {
            return true;
        }
        let pos = self.cursor.byte_pos;
        let byte = self.line.as_bytes().get(pos).copied().unwrap_or(0);
        let prev_delim = || rule.word_delimiters.contains(self.cursor.prev_char);
        // In a dynamic rule, a digit of `DetectChar` stands for a capture.
        let literal = |c: char| !(rule.dynamic && c.is_ascii_digit());
        match &rule.matcher {
            Matcher::DetectChar(c) | Matcher::Detect2Chars(c, _) => literal(*c) && first != *c,
            Matcher::AnyChar(set) => !set.contains(first),
            Matcher::StringDetect(s) => {
                !rule.dynamic && rule.case_sensitive && s.as_bytes().first() != Some(&byte)
            }
            Matcher::WordDetect(s) => rule.case_sensitive && s.as_bytes().first() != Some(&byte),
            Matcher::RegExpr(re) => match re.compiled_with(self.hooks.compile) {
                Ok(compiled) => !rule.dynamic && !compiled.can_start_with(first),
                Err(_) => false,
            },
            Matcher::Keyword(attr, KeywordList::Resolved(_)) => {
                !attr.delims.contains(self.cursor.prev_char) || attr.delims.contains(first)
            }
            Matcher::Int | Matcher::HlCOct | Matcher::HlCHex => {
                !byte.is_ascii_digit() || !prev_delim()
            }
            Matcher::Float => !(byte.is_ascii_digit() || byte == b'.') || !prev_delim(),
            Matcher::HlCStringChar => byte != b'\\',
            Matcher::HlCChar => byte != b'\'',
            Matcher::DetectSpaces => !is_space_byte(byte),
            Matcher::DetectIdentifier => !(byte.is_ascii_alphabetic() || byte == b'_'),
            Matcher::LineContinue(c) => self.line.len() - pos != c.len_utf8() || first != *c,
            Matcher::RangeDetect(c, _) => first != *c,
            Matcher::Keyword(_, KeywordList::Unresolved(_)) | Matcher::IncludeRules(_) => false,
        }
    }

    fn try_rule_inner(
        &mut self,
        rule: &'s Rule,
        precompiled: Option<&'s regex::Compiled>,
    ) -> Attempt<Option<Piece>> {
        if self.cursor.byte_pos >= self.line.len() {
            return Ok(None);
        }
        let cursor = self.cursor;
        if !self.captures.is_empty() {
            self.captures.clear();
        }
        let attr = rule.attribute;
        let token = match &rule.matcher {
            Matcher::IncludeRules(target) => {
                let include_attr = rule.include_attribute.then_some(attr);
                match self.include_rules(include_attr, target)? {
                    Some(t) => t,
                    None => return Ok(None),
                }
            }
            matcher => match self.match_text(rule, matcher, precompiled)? {
                Some((start, end)) => (start != end).then_some((attr, start, end)),
                None => return Ok(None),
            },
        };
        let mut child_token = None;
        for child in &rule.children {
            if let Some(t) = self.try_rule(child)? {
                child_token = t;
                break;
            }
        }
        let token = match token {
            None => None,
            Some(_) if rule.lookahead => {
                self.cursor = cursor;
                None
            }
            Some((tt, start, mut end)) => {
                // The child matched at the end of the text of the rule.
                if let Some((_, child_start, child_end)) = child_token {
                    debug_assert_eq!(child_start, end);
                    end = child_end;
                }
                Some((tt, start, end))
            }
        };
        self.switch(&rule.context_switch)?;
        self.add_captures();
        Ok(Some(token))
    }

    fn include_rules(
        &mut self,
        include_attr: Option<TokenType>,
        target: &'s ContextName,
    ) -> Attempt<Option<Piece>> {
        let Some(context) = self.target(target) else {
            let (syn, name) = target;
            let current = self.top_context()?;
            return Err(format!(
                "IncludeRules in {} requires undefined context {name}##{syn}",
                current.syntax
            ));
        };
        // An include of a context whose rules are being tried at this
        // position can only repeat the same attempts.
        if self.including.iter().any(|c| std::ptr::eq(*c, context)) {
            return Ok(None);
        }
        let limit = MAX_RULE_DEPTH.min(self.max_depth);
        if self.rule_depth < limit
            && self.attempts.saturating_add(context.rules.len()) <= MAX_RULE_ATTEMPTS
            && let Some(index) = context
                .index
                .0
                .get_or_init(|| rule_index(&context.rules, self.hooks.compile))
        {
            let candidates = match self.line.as_bytes().get(self.cursor.byte_pos) {
                None => 0,
                Some(&b) if b < 128 => index.ascii[usize::from(b)],
                Some(_) => index.other,
            };
            if candidates == 0 {
                self.charge(context.rules.len());
                self.attempts += context.rules.len();
                return Ok(None);
            }
        }
        self.including.push(context);
        let found = self.try_rules(context);
        self.including.pop();
        let Some(token) = found? else {
            return Ok(None);
        };
        self.captures.clear();
        Ok(Some(match (token, include_attr) {
            (Some((TokenType::Normal, start, end)), Some(a)) => Some((a, start, end)),
            (t, _) => t,
        }))
    }
}

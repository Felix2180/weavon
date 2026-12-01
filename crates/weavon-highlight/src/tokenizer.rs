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
use crate::registry::Registry;
use crate::syntax::{
    Context, ContextName, ContextSwitch, FirstCharIndex, KeywordList, Matcher, Re, Rule, Syntax,
};
use crate::token::{SourceLine, Token, TokenType};

mod matchers;
#[cfg(test)]
mod tests;

/// The limit of steps without progress (skylighting `loopLimit`). After it,
/// the rest of the line gets the attribute of the current context.
const LOOP_LIMIT: usize = 1024;

/// The deepest nesting of rule attempts through child rules and
/// `IncludeRules`, if `max_depth` is not smaller. A deeper attempt is an
/// error.
pub(crate) const MAX_RULE_DEPTH: usize = 32;

/// The regular expression work budget of a line, per byte of the line, in
/// matcher steps. It keeps the regular expression work of a line linear in
/// the line length, also for a pattern that scans the rest of the line at
/// each position. When the budget of a line is used up, `RegExpr` rules do
/// not match for the rest of that line.
pub(crate) const REGEX_STEPS_PER_BYTE: usize = 1_500;

/// The largest number of rule attempts for one token. Includes that fan out
/// in a bad definition could otherwise take exponential time. Above the
/// limit, tokenization stops with an error.
pub(crate) const MAX_RULE_ATTEMPTS: usize = 100_000;

/// Highlights `text` with `syntax`. `registry` supplies the contexts of
/// other syntaxes for context switches and `IncludeRules`. `max_depth` is
/// the largest size of the context stack; a deeper push is an error.
///
/// ```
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
    registry: &Registry,
    syntax: &Syntax,
    text: &str,
    max_depth: usize,
) -> Result<Vec<SourceLine>, String> {
    tokenize(registry, syntax, text, max_depth)
}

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
/// ```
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
    registry: &Registry,
    syntax: &Syntax,
    text: &str,
    max_depth: usize,
    deadline: Option<Instant>,
) -> Result<Vec<SourceLine>, HighlightError> {
    Tokenizer::new(registry, syntax, text, max_depth)
        .map_err(HighlightError::Failed)?
        .run_until(text, deadline)
}

/// The crate-internal entry point; see [`highlight`].
pub(crate) fn tokenize(
    registry: &Registry,
    syntax: &Syntax,
    text: &str,
    max_depth: usize,
) -> Result<Vec<SourceLine>, String> {
    Tokenizer::new(registry, syntax, text, max_depth)?.run(text)
}

/// The largest regular expression work of one line of `text`, in matcher
/// steps per byte of the line. The budget tests of the clean-room languages
/// use it, with the context stack limit of the writers (128).
#[cfg(test)]
pub(crate) fn worst_regex_steps_per_byte(
    registry: &Registry,
    syntax: &Syntax,
    text: &str,
) -> Result<usize, String> {
    let mut tk = Tokenizer::new(registry, syntax, text, 128)?;
    let mut worst = 0;
    for (i, l) in lines(text).enumerate() {
        let before = tk.regex_steps;
        tk.tokenize_line(l, i + 1)?;
        worst = worst.max((tk.regex_steps - before) / (l.len() + 1));
    }
    Ok(worst)
}

/// The lines of a text as `Data.ByteString.lines` gives them: a final
/// newline gives no extra empty line, and `\r` stays in the line.
fn lines(text: &str) -> impl Iterator<Item = &str> {
    let body = text.strip_suffix('\n').unwrap_or(text);
    let none = text.is_empty();
    body.split('\n').filter(move |_| !none)
}

/// `Data.Char.isSpace` on one byte of `Data.ByteString.Char8`.
fn is_space_byte(b: u8) -> bool {
    matches!(b, 9..=13 | 32 | 0xa0)
}

/// Haskell `lookupContext`: an empty name means the starting context.
pub(crate) fn lookup_context<'s>(syntax: &'s Syntax, name: &str) -> Option<&'s Context> {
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
/// index. A short context gains little from it.
const INDEXED_RULES: std::ops::RangeInclusive<usize> = 8..=64;

/// The index of `rules` by the next character, or `None` for a context
/// whose number of rules is not in [`INDEXED_RULES`].
fn rule_index(rules: &[Rule]) -> Option<Box<FirstCharIndex>> {
    if !INDEXED_RULES.contains(&rules.len()) {
        return None;
    }
    let mut index = Box::new(FirstCharIndex {
        ascii: [0; 128],
        other: 0,
    });
    for (i, rule) in rules.iter().enumerate() {
        let bit = 1u64 << i;
        for (b, mask) in (0u8..).zip(index.ascii.iter_mut()) {
            if may_start(rule, Some(char::from(b))) {
                *mask |= bit;
            }
        }
        if may_start(rule, None) {
            index.other |= bit;
        }
    }
    Some(index)
}

/// False when `rule` cannot match before the character `c`, as
/// [`Tokenizer::cannot_match`] decides it from that character alone.
/// `None` stands for each character that is not ASCII.
fn may_start(rule: &Rule, c: Option<char>) -> bool {
    let Some(c) = c else {
        return match &rule.matcher {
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
        };
    };
    let byte = u8::try_from(c).unwrap_or(0);
    let literal = |d: char| !(rule.dynamic && d.is_ascii_digit());
    match &rule.matcher {
        Matcher::DetectChar(d) | Matcher::Detect2Chars(d, _) => !literal(*d) || c == *d,
        Matcher::AnyChar(set) => set.contains(c),
        Matcher::StringDetect(s) => {
            rule.dynamic || !rule.case_sensitive || s.as_bytes().first() == Some(&byte)
        }
        Matcher::WordDetect(s) => !rule.case_sensitive || s.as_bytes().first() == Some(&byte),
        Matcher::RegExpr(re) => match &re.compiled {
            Ok(compiled) => rule.dynamic || compiled.can_start_with(c),
            Err(_) => true,
        },
        Matcher::Keyword(attr, KeywordList::Resolved(_)) => !attr.delims.contains(c),
        Matcher::Int | Matcher::HlCOct | Matcher::HlCHex => byte.is_ascii_digit(),
        Matcher::Float => byte.is_ascii_digit() || byte == b'.',
        Matcher::HlCStringChar => byte == b'\\',
        Matcher::HlCChar => byte == b'\'',
        Matcher::DetectSpaces => is_space_byte(byte),
        Matcher::DetectIdentifier => byte.is_ascii_alphabetic() || byte == b'_',
        Matcher::LineContinue(d) | Matcher::RangeDetect(d, _) => c == *d,
        Matcher::Keyword(_, KeywordList::Unresolved(_)) | Matcher::IncludeRules(_) => true,
    }
}

/// `normalizeHighlighting`: drops empty tokens and joins a token with the
/// directly following tokens of the same type.
fn normalize(tokens: Vec<Token>) -> Vec<Token> {
    let mut out: Vec<Token> = Vec::new();
    // True when the last token of `out` can take more text: the tokens
    // between it and the current one were all of its type.
    let mut open = false;
    for (tt, text) in tokens {
        match out.last_mut() {
            Some(last) if open && last.0 == tt => last.1.push_str(&text),
            _ if text.is_empty() => open = false,
            _ => {
                out.push((tt, text));
                open = true;
            }
        }
    }
    out
}

/// The captures of a regular expression match: ranges of one line, by
/// group number. The captures and the line are shared, so a copy of the
/// captures (each rule attempt makes one) does not allocate.
#[derive(Clone, Default)]
struct Captures(Option<Rc<CaptureSet>>);

struct CaptureSet {
    line: Rc<str>,
    /// The groups in ascending order.
    groups: Vec<(usize, Range<usize>)>,
}

impl Captures {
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

struct Frame<'s> {
    context: &'s Context,
    captures: Captures,
    /// The dynamic patterns of the context with these captures, by the
    /// address of the rule pattern. A here document substitutes its
    /// delimiter once, not once per line.
    dynamic: AddressMap<*const Re, Option<Rc<Dynamic>>>,
}

impl<'s> Frame<'s> {
    fn new(context: &'s Context) -> Frame<'s> {
        Frame {
            context,
            captures: Captures::default(),
            dynamic: AddressMap::default(),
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

struct Snapshot {
    cursor: Cursor,
    line_continuation: bool,
    captures: Captures,
}

struct Tokenizer<'s, 'l> {
    registry: &'s Registry,
    stack: Vec<Frame<'s>>,
    max_depth: usize,
    line: &'l str,
    cursor: Cursor,
    line_continuation: bool,
    /// A byte index, as skylighting computes it, compared with the
    /// character column.
    first_nonspace: Option<usize>,
    captures: Captures,
    rule_depth: usize,
    /// The contexts whose rules an `IncludeRules` is trying now, to stop a
    /// cycle of includes.
    including: Vec<&'s Context>,
    /// The contexts of the targets of includes and pushes, by the address
    /// of the target name in the rule or context.
    targets: AddressMap<*const ContextName, &'s Context>,
    /// The regular expression steps that the current line can still use.
    regex_budget: usize,
    /// The budget per byte of a line ([`REGEX_STEPS_PER_BYTE`]).
    regex_steps_per_byte: usize,
    /// The memory of the regular expression probe for the current line.
    dead_ends: regex::DeadEnds,
    /// All regular expression steps of the run, for the measurements.
    #[cfg(test)]
    regex_steps: usize,
    #[cfg(test)]
    regex_profile: HashMap<&'s str, (usize, usize)>,
    /// Runs the set search alone too for each call of a static pattern, and
    /// counts the calls where the two results differ.
    #[cfg(test)]
    compare_engines: Option<(usize, usize)>,
    /// The current line, shared by its captures; made at the first capture.
    shared_line: Option<Rc<str>>,
    attempts: usize,
    /// For `RangeDetect`: for each end character, the position of a search
    /// and its result in the current line.
    range_memo: AddressMap<char, (usize, Option<usize>)>,
    /// Work counter for the linear-time test.
    #[cfg(test)]
    steps: usize,
}

impl<'s, 'l> Tokenizer<'s, 'l> {
    fn new(
        registry: &'s Registry,
        syntax: &'s Syntax,
        text: &'l str,
        max_depth: usize,
    ) -> Result<Self, String> {
        let start = lookup_context(syntax, &syntax.starting_context)
            .ok_or_else(|| "No starting context specified".to_string())?;
        Ok(Tokenizer {
            registry,
            stack: vec![Frame::new(start)],
            max_depth: max_depth.max(1),
            line: "",
            cursor: Cursor::new(text.is_empty()),
            line_continuation: false,
            first_nonspace: None,
            captures: Captures::default(),
            rule_depth: 0,
            including: Vec::new(),
            targets: AddressMap::default(),
            shared_line: None,
            regex_budget: 0,
            regex_steps_per_byte: REGEX_STEPS_PER_BYTE,
            dead_ends: regex::DeadEnds::default(),
            #[cfg(test)]
            regex_steps: 0,
            #[cfg(test)]
            regex_profile: HashMap::new(),
            #[cfg(test)]
            compare_engines: None,
            attempts: 0,
            range_memo: AddressMap::default(),
            #[cfg(test)]
            steps: 0,
        })
    }

    fn charge(&mut self, n: usize) {
        #[cfg(test)]
        {
            self.steps += n;
        }
        let _ = n;
    }

    fn run(&mut self, text: &'l str) -> Result<Vec<SourceLine>, String> {
        self.run_until(text, None)
            .map_err(|error| error.to_string())
    }

    fn run_until(
        &mut self,
        text: &'l str,
        deadline: Option<Instant>,
    ) -> Result<Vec<SourceLine>, HighlightError> {
        lines(text)
            .enumerate()
            .map(|(i, line)| {
                if i % DEADLINE_LINES == 0 && deadline.is_some_and(|d| Instant::now() >= d) {
                    return Err(HighlightError::DeadlinePassed);
                }
                self.tokenize_line(line, i + 1)
                    .map_err(HighlightError::Failed)
            })
            .collect()
    }

    fn top(&self) -> Option<&Frame<'s>> {
        self.stack.last()
    }

    fn top_context(&self) -> Result<&'s Context, String> {
        self.top()
            .map(|f| f.context)
            .ok_or_else(|| "Empty context stack".to_string())
    }

    fn rest(&self) -> &'l str {
        self.line.get(self.cursor.byte_pos..).unwrap_or("")
    }

    fn snapshot(&self) -> Snapshot {
        Snapshot {
            cursor: self.cursor,
            line_continuation: self.line_continuation,
            captures: self.captures.clone(),
        }
    }

    fn restore(&mut self, s: Snapshot) {
        self.cursor = s.cursor;
        self.line_continuation = s.line_continuation;
        self.captures = s.captures;
    }

    fn tokenize_line(&mut self, line: &'l str, linenum: usize) -> Result<SourceLine, String> {
        self.line = line;
        self.cursor = Cursor::new(line.is_empty());
        self.line_continuation = false;
        self.first_nonspace = line.bytes().position(|b| !is_space_byte(b));
        self.range_memo.clear();
        self.dead_ends.clear();
        self.shared_line = None;
        self.regex_budget = self.regex_steps_per_byte.saturating_mul(line.len() + 1);
        if line.is_empty() {
            self.switch_until_stable(|c| &c.line_empty_context)?;
            return Ok(Vec::new());
        }
        let mut tokens = Vec::new();
        loop {
            let before = self.snapshot();
            match self.get_token()? {
                Some(Some(t)) => tokens.push(t),
                Some(None) => {}
                None => {
                    self.restore(before);
                    break;
                }
            }
        }
        let tokens = normalize(tokens);
        if self.cursor.endline {
            if !self.line_continuation {
                self.switch_until_stable(|c| &c.line_end_context)?;
            }
            Ok(tokens)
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
            let saved: Vec<&'s Context> = self
                .stack
                .get(len - pops..)
                .unwrap_or(&[])
                .iter()
                .map(|f| f.context)
                .collect();
            self.switch(switches)?;
            let same = self.stack.len() == len
                && self
                    .stack
                    .get(len - pops..)
                    .unwrap_or(&[])
                    .iter()
                    .zip(&saved)
                    .all(|(f, c)| std::ptr::eq(f.context, *c));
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
        if let Some(&context) = self.targets.get(&key) {
            return Some(context);
        }
        let (syn, name) = target;
        let context = self
            .registry
            .get(syn)
            .and_then(|s| lookup_context(s, name))?;
        self.targets.insert(key, context);
        Some(context)
    }

    fn add_captures(&mut self) {
        if !self.captures.is_empty() {
            let captures = self.captures.clone();
            if let Some(top) = self.stack.last_mut() {
                top.captures = captures;
                top.dynamic.clear();
            }
        }
    }

    fn get_capture(&self, n: usize) -> Option<&str> {
        self.top().and_then(|f| f.captures.get(n))
    }

    /// `getToken`. `Ok(None)` is a failure; `Ok(Some(None))` is a step
    /// without a token.
    fn get_token(&mut self) -> Attempt<Option<Token>> {
        if self.cursor.endline {
            return Ok(None);
        }
        let context = self.top_context()?;
        if self.cursor.loop_counter > LOOP_LIMIT {
            let rest = self.rest();
            if let Some(last) = rest.chars().next_back() {
                self.cursor.prev_char = last;
            }
            self.cursor.char_column += rest.chars().count();
            self.charge(rest.len());
            self.cursor.byte_pos = self.line.len();
            self.cursor.endline = true;
            return Ok(Some(Some((context.attribute, rest.to_string()))));
        }
        self.cursor.loop_counter += 1;
        self.attempts = 0;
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
            Ok(self.normal_chunk().map(|t| Some((context.attribute, t))))
        }
    }

    fn take_chars(&mut self, n: usize) -> Option<String> {
        if n == 0 {
            return None;
        }
        let rest = self.rest();
        let end = rest.char_indices().nth(n).map_or(rest.len(), |(i, _)| i);
        let taken = rest.get(..end)?;
        let last = taken.chars().next_back()?;
        self.charge(end);
        self.cursor.byte_pos += end;
        self.cursor.endline = self.cursor.byte_pos >= self.line.len();
        self.cursor.prev_char = last;
        self.cursor.char_column += n;
        self.cursor.loop_counter = 0;
        Some(taken.to_string())
    }

    /// Tries the rules of `context` in order and gives the result of the
    /// first rule that matches. The index of the context leaves out the
    /// rules that [`Tokenizer::cannot_match`] rejects for the next
    /// character; they count as attempts all the same.
    fn try_rules(&mut self, context: &'s Context) -> Attempt<Option<Token>> {
        let index = context.index.0.get_or_init(|| rule_index(&context.rules));
        let Some(index) = index else {
            for rule in &context.rules {
                if let Some(result) = self.try_rule(rule)? {
                    return Ok(Some(result));
                }
            }
            return Ok(None);
        };
        let mut candidates = match self.rest().chars().next() {
            None => 0,
            Some(c) => match u8::try_from(c) {
                // Each rule, should the index be shorter than ASCII.
                Ok(b) if b < 128 => index
                    .ascii
                    .get(usize::from(b))
                    .copied()
                    .unwrap_or(u64::MAX >> (64 - context.rules.len())),
                _ => index.other,
            },
        };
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
            return Err(format!(
                "More than {MAX_RULE_ATTEMPTS} rule attempts at one position"
            ));
        }
        let limit = MAX_RULE_DEPTH.min(self.max_depth);
        if self.rule_depth >= limit {
            return Err(format!(
                "Child rules or IncludeRules nest deeper than {limit}"
            ));
        }
        self.attempts += n - 1;
        if self.attempts > MAX_RULE_ATTEMPTS {
            return Err(format!(
                "More than {MAX_RULE_ATTEMPTS} rule attempts at one position"
            ));
        }
        Ok(())
    }

    /// `tryRule`. A failure restores the line state.
    fn try_rule(&mut self, rule: &'s Rule) -> Attempt<Option<Token>> {
        self.attempts += 1;
        self.charge(1);
        if self.attempts > MAX_RULE_ATTEMPTS {
            return Err(format!(
                "More than {MAX_RULE_ATTEMPTS} rule attempts at one position"
            ));
        }
        let limit = MAX_RULE_DEPTH.min(self.max_depth);
        if self.rule_depth >= limit {
            return Err(format!(
                "Child rules or IncludeRules nest deeper than {limit}"
            ));
        }
        if self.cannot_match(rule) {
            return Ok(None);
        }
        self.rule_depth += 1;
        let before = self.snapshot();
        let result = self.try_rule_inner(rule);
        self.rule_depth -= 1;
        if matches!(result, Ok(None)) {
            self.restore(before);
        }
        result
    }

    /// True when `rule` fails at the cursor for a reason that a test of the
    /// position and the next character shows. The full attempt then gives
    /// the same failure, after a snapshot and a restore.
    fn cannot_match(&self, rule: &Rule) -> bool {
        let rest = self.rest();
        let Some(first) = rest.chars().next() else {
            return true;
        };
        if rule.column.is_some_and(|n| n != self.cursor.char_column)
            || rule.first_non_space && self.first_nonspace != Some(self.cursor.char_column)
        {
            return true;
        }
        let byte = rest.as_bytes().first().copied().unwrap_or(0);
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
            Matcher::RegExpr(re) => match &re.compiled {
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
            Matcher::LineContinue(c) => rest.len() != c.len_utf8() || first != *c,
            Matcher::RangeDetect(c, _) => first != *c,
            Matcher::Keyword(_, KeywordList::Unresolved(_)) | Matcher::IncludeRules(_) => false,
        }
    }

    fn try_rule_inner(&mut self, rule: &'s Rule) -> Attempt<Option<Token>> {
        if self.cursor.byte_pos >= self.line.len() {
            return Ok(None);
        }
        if rule.column.is_some_and(|n| n != self.cursor.char_column) {
            return Ok(None);
        }
        if rule.first_non_space && self.first_nonspace != Some(self.cursor.char_column) {
            return Ok(None);
        }
        let cursor = self.cursor;
        self.captures.clear();
        let attr = rule.attribute;
        let token = match &rule.matcher {
            Matcher::IncludeRules(target) => {
                let include_attr = rule.include_attribute.then_some(attr);
                match self.include_rules(include_attr, target)? {
                    Some(t) => t,
                    None => return Ok(None),
                }
            }
            matcher => match self.match_text(rule, matcher)? {
                Some(text) => (!text.is_empty()).then_some((attr, text)),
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
            Some((tt, mut text)) => {
                if let Some((_, child_text)) = child_token {
                    text.push_str(&child_text);
                }
                Some((tt, text))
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
    ) -> Attempt<Option<Token>> {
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
        self.including.push(context);
        let found = self.try_rules(context);
        self.including.pop();
        let Some(token) = found? else {
            return Ok(None);
        };
        self.captures.clear();
        Ok(Some(match (token, include_attr) {
            (Some((TokenType::Normal, text)), Some(a)) => Some((a, text)),
            (t, _) => t,
        }))
    }
}

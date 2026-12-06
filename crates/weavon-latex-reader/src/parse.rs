//! The tree rules. Each rule was found with Pandoc 3.13 as a black box.

mod arguments;
mod conditionals;
mod definitions;
mod document_commands;
mod environments;
mod expansion;
mod inline_commands;
mod inline_content;
mod quantities;
mod raw_content;
mod references;
mod stream;
mod tables;

use arguments::{
    name_in, name_in_cow, parameter_count, skip_option_gap, tokens_text_in, unescape,
    unescape_owned, without_comments,
};
pub(crate) use definitions::is_definition;
use definitions::{dimension, is_def_word, iso_date, key_value_options};
use document_commands::{sectioning_level, trim_number};
#[cfg(test)]
#[cfg(test)]
pub(crate) use environments::ENVIRONMENTS;
pub(crate) use environments::{EnvironmentKind, environment_class, is_inline_environment};
pub(crate) use expansion::{
    BASE_COPIES, BASE_ROUNDS, COPIES_PER_TOKEN, MAX_EXPANSION_DEPTH, MacroState, ROUNDS_PER_TOKEN,
};
use expansion::{
    Delimiter, Delimiters, EnvironmentMacro, MAX_OPTION_TOKENS, Macro, substitute, token_cost,
};
use inline_commands::{
    babel_language, is_latex_block_only, is_latex_unknown_command, is_stream_noop, language_attr,
};
pub(crate) use inline_commands::{is_block_only, is_unknown_command};
use inline_content::{letter_symbol, push_extracting_spaces_from};
use raw_content::{code_attributes, code_inlines_into, listing_extension};
use references::{
    Star, citation_mode, citation_star, key_group, multi_citation_mode, section_reference,
};
use stream::{Rounds, after_document, match_environments, match_groups};
use tables::read_token_group;

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use weavon_ast::walk::{walk_blocks_mut, walk_inlines_mut};
use weavon_ast::{
    Alignment, Attr, Block, Caption, Cell, Citation, CitationMode, ColSpec, ColWidth, Format,
    Inline, ListAttributes, ListNumberDelim, ListNumberStyle, MathType, Meta, MetaValue, QuoteType,
    Row, Table, TableBody, TableHead, Target, Text,
};
use weavon_core::shared::{IdentifierSet, auto_identifier, nfc};
use weavon_core::{Context, Extension, Extensions, LogMessage, SourcePos};

use crate::FieldOptions;
use crate::inlines::Inlines;
use crate::scope::Scoped;
use crate::tokens::{
    Kind, KindTag, MAX_SPAN_BYTES, SpanLimit, TextPool, Tok, listings_language, tokenize,
    tokenize_for_include, tokenize_into_arena,
};

/// Why the parser stopped before the end of the input.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Stop {
    /// The input is nested deeper than the limit of the context.
    TooDeep,
    /// The input or cumulative included/pool text exceeds the size limit.
    InputLimit,
    /// A token that the grammar does not permit. The text is the message.
    Unexpected(Text),
    /// A nested document ends the enclosing list or table.
    NestedDocument,
    /// The table exceeds the configured cell limit.
    TableLimit,
    /// A macro expands without an end. The text is the macro name.
    Loop(Text),
    /// A parser loop made no progress, or the parser used its step budget.
    /// Both are defects of the reader. The text is the message.
    Stuck(Text),
}

impl From<SpanLimit> for Stop {
    fn from(_: SpanLimit) -> Self {
        Self::InputLimit
    }
}

type R<T> = Result<T, Stop>;

const FOOTNOTE_MARK: &str = "\0latex-footnote-mark";

mod eval;
mod theorem;
pub(crate) mod translations;
mod xparse;
use translations::caption_term;
use xparse::Signature;

#[cfg(test)]
thread_local! {
    /// In tests: true makes each cache and index give way to its plain
    /// scan, so that a test can compare both.
    pub(crate) static PLAIN_SCANS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// True when the caches must give way to the plain scans (tests only).
pub(crate) fn plain_scans() -> bool {
    #[cfg(test)]
    {
        PLAIN_SCANS.with(std::cell::Cell::get)
    }
    #[cfg(not(test))]
    {
        false
    }
}

/// Where a sequence of blocks ends.
#[derive(Debug, Clone, Copy, PartialEq)]
enum End<'a> {
    Input,
    Close,
    Environment(&'a str),
    Item(&'a str),
}

/// Where a sequence of inlines ends.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Until {
    /// At the `}` of the group.
    Close,
    /// At the end of a required inline argument.
    Argument,
    /// At a paragraph break or at the start of a block.
    Paragraph,
    /// At the closing quotation mark.
    Quote(QuoteType),
    /// At the `]` of an optional argument.
    Bracket,
}
/// The state of a figure or a table environment.
#[derive(Debug, Default)]
struct Float {
    caption: Option<(Option<Vec<Inline>>, Vec<Inline>)>,
    label: Option<Text>,
}

/// Lazy source origin for expanded or re-tokenized pending tokens.
#[derive(Clone, Copy)]
pub(super) enum Origin {
    Token(Tok),
    Pos(u32, u32),
}

pub(crate) struct Parser<'a, 'c> {
    tokens: Vec<Tok>,
    position: usize,
    /// Tokens of macro expansions, in reverse order: the last one is next.
    pending: Vec<Tok>,
    /// Call-site origins for slices of `pending`, stored as `(pending_floor, Origin)`
    /// so `Tok` carries no per-token line/column and valid runs never scan line offsets.
    pending_origins: Vec<(usize, Origin)>,
    /// Origin of the most recently popped `pending` token, if any.
    last_origin: Option<Origin>,
    /// Source token and origin for the first token of an active macro replacement.
    expansion_call: Option<(Tok, Origin)>,
    /// For the pending tokens from the bottom: the `\fi` count minus the
    /// count of words that start with `if` below each token, and the
    /// minimum of that count up to the token. With it, a conditional in
    /// `pending` finds in constant time that no `\fi` closes it.
    fi_profile: Vec<(i64, i64)>,
    /// The entries of `fi_profile` below this length are current.
    profile_valid: usize,
    macros: Scoped<Macro>,
    environments: Scoped<EnvironmentMacro>,
    /// The depth of TeX groups at the current position.
    group_level: u32,
    /// True after `\global`: the next definition is global.
    global: bool,
    /// The number of `\texttt` arguments around the current position:
    /// there, punctuation gives no dashes and no quotation marks.
    code_text: usize,
    math_mode: Option<bool>,
    extensions: Extensions,
    depth: usize,
    max_depth: usize,
    expanded: usize,
    /// The base token budget of the macro expansions, from
    /// `Limits::max_macro_expansions`.
    max_expanded: usize,
    /// True when the last macro loop stop was a stop at the token budget.
    pub(crate) budget_spent: std::cell::Cell<bool>,
    recorders: Vec<Text>,
    floats: Vec<Float>,
    level_offset: i64,
    identifiers: IdentifierSet,
    /// The counters of the numbered sections, from `\chapter` to
    /// `\subparagraph`, and the number of each section label.
    sections: [u64; 6],
    section_numbers: HashMap<Text, Text>,
    has_section_refs: bool,
    theorems: theorem::Theorems,
    float_counts: [u64; 2],
    note_count: u64,
    active_note: Option<u64>,
    footnote_marks: HashMap<Text, usize>,
    footnote_text: Vec<Option<Vec<Block>>>,
    pub(crate) meta: Meta,
    pub(crate) context: &'c mut Context,
    finished: bool,
    input: &'a str,
    /// The source spans, for `Context::track_source_spans`.
    pub(crate) spans: Option<weavon_core::SpanRecorder>,
    /// The end of the last input token that the parser consumed, while it
    /// records source spans.
    source_end: usize,
    pool: TextPool,
    max_input_bytes: usize,
    included_bytes: usize,
    line_offsets: std::cell::OnceCell<Vec<usize>>,
    input_is_ascii: bool,
    last_line_idx: std::cell::Cell<usize>,
    /// Incremental monotonic `(byte_offset, 1_based_line, line_start_byte)` cursor
    /// for O(delta) line/column lookups without scanning the whole file upfront.
    line_cursor: std::cell::Cell<(usize, u32, usize)>,
    /// Reusable stack of scratch `Vec<Inline>` buffers for paragraphs and inline arguments.
    inline_bufs: Vec<Vec<Inline>>,
    /// The number of tokens consumed, a measure of the work.
    bumps: usize,
    /// The number of consumed tokens that a rule put back into the input.
    /// `bumps - unread` grows in each round of a loop that makes progress.
    unread: usize,
    /// The rounds of all parser loops, for the step budget.
    rounds: usize,
    /// The number of tokens of the input.
    input_tokens: usize,
    /// True when `self.tokens` may contain compact `KindTag::TextRun` tokens.
    has_text_runs: bool,
    /// The name of the input file for error messages; empty for standard input.
    pub(crate) source_name: Text,
    /// The depth of `with_tokens`: rules that read a copy of tokens.
    copies: usize,
    /// The number of tokens in the live copies of `with_tokens`.
    copied: usize,
    /// The source positions of the tables that failed as tables.
    failed_tables: HashSet<(u32, u32)>,
    /// The input positions of the `\begin` tokens that have their `\end` (lazy).
    closed_begins: std::cell::OnceCell<HashSet<usize>>,
    /// For each `{` of the input: the position of its `}` (lazy).
    group_ends: std::cell::OnceCell<HashMap<usize, usize>>,
    /// The last failed search for the arguments of a macro in the input:
    /// its start, the position where the search stopped, and the count of
    /// arguments that it found. A later search between the two positions
    /// finds no more arguments.
    failed_arguments: Option<(usize, usize, usize)>,
    /// For each delimiter text: the last range in which a search for it
    /// failed at the end of the input.
    failed_delimiters: HashMap<(usize, bool), (usize, usize)>,
    next_delimiter_id: usize,
    restricted_inlines: bool,
    field: Option<FieldOptions>,
    /// The copy depth of the table cell that is read now, or 0. An
    /// environment that a cell ends inside is an error there.
    cell_copies: usize,
    /// The depth at which a `}` is a stray closer: 0, or the depth of the
    /// table cell that is read now.
    top_depth: usize,
    /// True in the preamble. Pandoc gives no parse error for a missing
    /// argument group there, but it does for a definition without a name.
    in_preamble: bool,
    file_contents: HashMap<Text, Text>,
    /// The flags of `\newif`, without the `if`.
    flags: Scoped<bool>,
    toggles: Scoped<bool>,
    /// For each word of the input that starts with `if`: the index of its
    /// `\else` and of its `\fi`, when it has a `\fi` (lazy).
    conditionals: std::cell::OnceCell<HashMap<usize, (Option<usize>, usize)>>,
    /// Jumps over the branches of conditionals that are not chosen: from a
    /// position of the input to the position after the `\fi`.
    skips: HashMap<usize, usize>,
    /// The kinds of the `\enquote` commands around the current position.
    quote_kinds: Vec<QuoteType>,
    titlecase_exclusions: HashSet<Text>,
    case_depth: usize,
    translation_tables: translations::Tables,
    /// The number of tokens that the lookahead rules examined.
    scanned: std::cell::Cell<usize>,
}

const NBSP: &str = "\u{a0}";

impl<'a, 'c> Parser<'a, 'c> {
    pub(crate) fn new(input: &'a str, extensions: Extensions, context: &'c mut Context) -> R<Self> {
        let max_input_bytes = usize::try_from(context.limits.max_input_size)
            .unwrap_or(usize::MAX)
            .min(MAX_SPAN_BYTES);
        if input.len() > max_input_bytes {
            return Err(Stop::InputLimit);
        }
        let mut pool = TextPool::with_max_bytes(max_input_bytes);
        let tokenized = tokenize(
            input,
            &mut pool,
            extensions.contains(Extension::LiterateHaskell),
        )?;
        let level_offset = if tokenized.has_part {
            2
        } else if tokenized.has_chapter {
            1
        } else {
            0
        };
        let tokens = tokenized.tokens;
        Ok(Parser {
            spans: context.span_recorder(),
            source_end: 0,
            input_tokens: tokenized.logical_tokens,
            has_text_runs: tokenized.has_text_runs,
            tokens,
            position: 0,
            pending: Vec::new(),
            pending_origins: Vec::new(),
            last_origin: None,
            expansion_call: None,
            fi_profile: Vec::new(),
            profile_valid: 0,
            macros: Scoped::default(),
            environments: Scoped::default(),
            group_level: 0,
            global: false,
            code_text: 0,
            math_mode: None,
            extensions,
            depth: 0,
            max_depth: context.limits.max_nesting_depth,
            expanded: 0,
            max_expanded: context.limits.max_macro_expansions,
            budget_spent: std::cell::Cell::new(false),
            recorders: Vec::new(),
            floats: Vec::new(),
            level_offset,
            identifiers: IdentifierSet::new(),
            sections: [0; 6],
            section_numbers: HashMap::new(),
            has_section_refs: false,
            theorems: theorem::Theorems::default(),
            float_counts: [0; 2],
            note_count: 0,
            active_note: None,
            footnote_marks: HashMap::new(),
            footnote_text: Vec::new(),
            meta: Meta::default(),
            context,
            finished: false,
            input,
            pool,
            max_input_bytes,
            included_bytes: 0,
            line_offsets: std::cell::OnceCell::new(),
            input_is_ascii: tokenized.input_is_ascii,
            last_line_idx: std::cell::Cell::new(0),
            line_cursor: std::cell::Cell::new((0, 1, 0)),
            inline_bufs: Vec::new(),
            bumps: 0,
            unread: 0,
            rounds: 0,
            source_name: Text::default(),
            copies: 0,
            copied: 0,
            failed_tables: HashSet::new(),
            closed_begins: std::cell::OnceCell::new(),
            group_ends: std::cell::OnceCell::new(),
            failed_arguments: None,
            failed_delimiters: HashMap::new(),
            next_delimiter_id: 0,
            restricted_inlines: false,
            field: None,
            cell_copies: 0,
            top_depth: 0,
            in_preamble: false,
            file_contents: HashMap::new(),
            scanned: std::cell::Cell::new(0),
            quote_kinds: Vec::new(),
            titlecase_exclusions: HashSet::new(),
            case_depth: 0,
            translation_tables: translations::Tables::new(),
            flags: Scoped::default(),
            toggles: Scoped::default(),
            skips: HashMap::new(),
            conditionals: std::cell::OnceCell::new(),
        })
    }

    #[cfg(test)]
    pub(crate) fn pool_arena_len(&self) -> usize {
        self.pool.arena_len()
    }

    #[inline]
    pub(super) fn take_inlines(&mut self) -> Inlines {
        Inlines(
            self.inline_bufs
                .pop()
                .unwrap_or_else(|| Vec::with_capacity(32)),
        )
    }

    #[inline]
    pub(super) fn recycle_inlines(&mut self, mut inlines: Inlines) {
        inlines.0.clear();
        if inlines.0.capacity() >= 16 && self.inline_bufs.len() < 32 {
            self.inline_bufs.push(inlines.0);
        }
    }

    #[inline]
    pub(super) fn finish_inlines(&mut self, mut inlines: Inlines) -> Vec<Inline> {
        let exact = inlines.drain_exact();
        self.recycle_inlines(inlines);
        exact
    }

    #[inline]
    pub(super) fn finish_inlines_trimmed(&mut self, mut inlines: Inlines) -> Vec<Inline> {
        let exact = inlines.drain_trimmed_exact();
        self.recycle_inlines(inlines);
        exact
    }

    /// Returns the input offset of the next token, when it is a token of
    /// the input and not of a macro expansion.
    pub(super) fn source_start(&self) -> Option<usize> {
        self.spans.as_ref()?;
        let tok = self.peek_raw()?;
        (tok.depth == 0 && tok.span.is_source()).then(|| tok.span.byte_start())
    }

    /// Records the span from `start` to the last consumed input token for
    /// a node of `kind`, without the white space at its end.
    pub(super) fn record_span(&mut self, kind: weavon_core::NodeKind, start: usize) {
        // The next input token starts where the consumed text ends. Some
        // rules skip tokens without `bump`, so the start of the next token
        // is a better end than the end of the last bumped token.
        let next = self
            .tokens
            .get(self.raw_position())
            .filter(|tok| tok.span.is_source() && tok.span.byte_start() >= start)
            .map_or(self.source_end.max(start), |tok| tok.span.byte_start());
        let end = if self.pending.is_empty() {
            next
        } else {
            self.source_end.max(start)
        };
        let Some(text) = self.input.get(start..end) else {
            return;
        };
        let end = start + text.trim_end().len();
        if let (Some(recorder), Some(span)) = (
            self.spans.as_mut(),
            weavon_core::SourceSpan::from_range(start..end),
        ) {
            recorder.record(kind, span);
        }
    }

    pub(crate) fn document(&mut self) -> R<Vec<Block>> {
        self.math_mode = Some(false);
        let mut blocks = self.blocks(End::Input)?;
        if !self.footnote_text.is_empty() {
            fn resolve_footnotes(
                inlines: &mut [Inline],
                footnote_text: &mut [Option<Vec<Block>>],
                depth: usize,
            ) {
                for inline in inlines {
                    if let Inline::RawInline(b) = inline
                        && b.0 == FOOTNOTE_MARK
                    {
                        let content = (depth < 64)
                            .then(|| b.1.parse::<usize>().ok())
                            .flatten()
                            .and_then(|index| footnote_text.get_mut(index))
                            .and_then(Option::take);
                        *inline = content.map_or_else(
                            || Inline::Str(Text::default()),
                            |mut content| {
                                resolve_blocks(&mut content, footnote_text, depth + 1);
                                Inline::Note(content)
                            },
                        );
                    }
                }
            }
            fn resolve_blocks(
                blocks: &mut Vec<Block>,
                footnote_text: &mut [Option<Vec<Block>>],
                depth: usize,
            ) {
                walk_inlines_mut(blocks, |inline| {
                    if let Inline::RawInline(b) = inline
                        && b.0 == FOOTNOTE_MARK
                    {
                        let mut single = [std::mem::replace(inline, Inline::Str(Text::default()))];
                        resolve_footnotes(&mut single, footnote_text, depth);
                        *inline = std::mem::replace(&mut single[0], Inline::Str(Text::default()));
                    }
                });
            }
            resolve_blocks(&mut blocks, &mut self.footnote_text, 0);
            for value in self.meta.0.values_mut() {
                walk_inlines_mut(value, |inline| {
                    if let Inline::RawInline(b) = inline
                        && b.0 == FOOTNOTE_MARK
                    {
                        let mut single = [std::mem::replace(inline, Inline::Str(Text::default()))];
                        resolve_footnotes(&mut single, &mut self.footnote_text, 0);
                        *inline = std::mem::replace(&mut single[0], Inline::Str(Text::default()));
                    }
                });
            }
        }
        if self.has_section_refs && !self.section_numbers.is_empty() {
            let numbers = &self.section_numbers;
            walk_inlines_mut(&mut blocks, |inline| {
                if let Inline::Link(b) = inline
                    && let Some(number) = section_reference(&b.0, numbers)
                {
                    b.1 = vec![Inline::Str(number)];
                }
            });
        }
        Ok(blocks)
    }
}

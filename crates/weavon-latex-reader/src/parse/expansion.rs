use super::*;

/// The expansion depth at which Weavon stops a macro as a loop.
pub(crate) const MAX_EXPANSION_DEPTH: u32 = 100;
/// The longest optional argument of `\cites` that the lookahead accepts.
pub(super) const MAX_OPTION_TOKENS: usize = 256;
/// The number of tokens that all macro expansions together can make is
/// `Limits::max_macro_expansions` and `EXPANDED_PER_INPUT_TOKEN` for each
/// token of the input, so that a long document with a common macro reads,
/// and a macro that doubles stops in time linear in the input.
pub(crate) const EXPANDED_PER_INPUT_TOKEN: usize = 20;
/// The step budget: the rounds of all parser loops together stay below
/// `ROUNDS_PER_TOKEN` rounds for each token of the input and of the
/// expansions, plus `BASE_ROUNDS`.
pub(crate) const ROUNDS_PER_TOKEN: usize = 64;
pub(crate) const BASE_ROUNDS: usize = 100_000;
/// The tokens that all live copies of rules that read a copy (a table
/// cell, an argument) hold together stay below `COPIES_PER_TOKEN` for each
/// token of the input and of the expansions, plus `BASE_COPIES`. A deeper
/// nesting of copies stops with the depth error, so that the memory stays
/// linear in the input.
pub(crate) const COPIES_PER_TOKEN: usize = 1;
pub(crate) const BASE_COPIES: usize = 50_000;

#[derive(Debug, Clone)]
pub(super) struct Macro {
    pub(super) parameters: usize,
    pub(super) default: Option<Vec<Tok>>,
    pub(super) signature: Option<Arc<Signature>>,
    pub(super) body: Arc<[Tok]>,
    /// The parameter text of a `\def` with delimiters: the tokens before
    /// the first parameter, then the delimiter after each parameter (empty
    /// for an undelimited one). Empty for a macro without delimiters.
    pub(super) delimiters: Option<Arc<Delimiters>>,
}

#[derive(Debug)]
pub(super) struct Delimiters {
    pub(super) id: usize,
    pub(super) chunks: Vec<Delimiter>,
}

#[derive(Debug)]
pub(super) struct Delimiter {
    pub(super) tokens: Vec<Tok>,
    pub(super) prefix: Vec<usize>,
}

impl Delimiter {
    pub(super) fn new(tokens: Vec<Tok>) -> Self {
        let mut prefix = vec![0; tokens.len()];
        let mut length = 0;
        for index in 1..tokens.len() {
            let kind = &tokens[index].kind;
            while length > 0 && tokens[length].kind != *kind {
                length = prefix[length - 1];
            }
            if tokens[length].kind == *kind {
                length += 1;
            }
            prefix[index] = length;
        }
        Self { tokens, prefix }
    }

    fn advance(&self, mut length: usize, kind: &Kind) -> usize {
        while length > 0 && self.tokens[length].kind != *kind {
            length = self.prefix[length - 1];
        }
        length + usize::from(self.tokens[length].kind == *kind)
    }
}

struct DelimitedMatch {
    pub(super) arguments: Vec<Vec<Tok>>,
    pub(super) consumed: usize,
    carry: Option<Tok>,
}

enum DelimiterMiss {
    Mismatch,
    End(usize),
    Paragraph,
}

/// The macros and the environment macros that definitions made, kept
/// between two parsers (`crate::raw::Macros`).
#[derive(Debug, Default)]
pub(crate) struct MacroState {
    pub(super) macros: Scoped<Macro>,
    pub(super) environments: Scoped<EnvironmentMacro>,
}

impl MacroState {
    pub(crate) fn is_empty(&self) -> bool {
        self.macros.is_empty() && self.environments.is_empty()
    }
}

#[derive(Debug, Clone)]
pub(super) struct EnvironmentMacro {
    pub(super) parameters: usize,
    pub(super) default: Option<Vec<Tok>>,
    pub(super) signature: Option<Arc<Signature>>,
    pub(super) begin: Vec<Tok>,
    pub(super) end: Vec<Tok>,
}

impl<'c> Parser<'c> {
    /// Gives the parser the macros of `state`.
    pub(crate) fn set_macro_state(&mut self, state: MacroState) {
        self.macros = state.macros;
        self.environments = state.environments;
    }

    /// Takes the macros of the parser, with the definitions that it read.
    pub(crate) fn take_macro_state(&mut self) -> MacroState {
        MacroState {
            macros: std::mem::take(&mut self.macros),
            environments: std::mem::take(&mut self.environments),
        }
    }

    /// The text of the whole input after macro expansion, as Pandoc expands
    /// the macros of TeX math in Markdown. The text keeps its spaces.
    pub(crate) fn expanded_input(&mut self) -> R<Text> {
        let mut text = Text::new();
        let mut word = false;
        let mut rounds = Rounds::default();
        loop {
            self.round(&mut rounds)?;
            self.expand()?;
            let Some(tok) = self.bump() else {
                break;
            };
            if word && tok.text.starts_with(char::is_alphabetic) {
                text.push(' ');
            }
            word = matches!(tok.kind, Kind::Word(_)) && tok.text.ends_with(char::is_alphabetic);
            text.push_str(&tok.text);
        }
        Ok(text)
    }

    /// Expands a Markdown raw block and keeps its definitions in the output.
    pub(crate) fn expanded_raw_block(&mut self) -> R<Text> {
        let mut text = Text::new();
        let mut rounds = Rounds::default();
        loop {
            self.round(&mut rounds)?;
            self.expand()?;
            if let Some(name) = self.peek_raw().and_then(|tok| match &tok.kind {
                Kind::Word(name) if is_definition(name) => Some(name.clone()),
                _ => None,
            }) {
                let position = self.position_of_next();
                self.start_record();
                self.bump();
                let result = self.definition(&name, position);
                text.push_str(&self.stop_record());
                result?;
            } else if let Some(tok) = self.bump() {
                text.push_str(&tok.text);
            } else {
                return Ok(text);
            }
        }
    }

    /// The number of tokens that the parser consumed, a measure of its work.
    #[cfg(test)]
    pub(crate) fn steps(&self) -> usize {
        self.bumps + self.scanned.get()
    }

    pub(crate) fn field_inlines(&mut self, options: FieldOptions) -> R<Vec<Inline>> {
        self.field = Some(options);
        self.skip_spaces();
        while let Some(name) = self.field_definition_name() {
            self.consume_field_definition(&name)?;
            self.skip_spaces();
        }
        let result = self.inlines(Until::Close)?.trimmed();
        if self.peek_raw().is_some() {
            return Err(self.unexpected());
        }
        Ok(result)
    }

    /// Expands macros until the next token is not a macro.
    pub(super) fn expand(&mut self) -> R<()> {
        let macros = self.extensions.contains(Extension::LatexMacros);
        let mut rounds = Rounds::default();
        loop {
            self.round(&mut rounds)?;
            let Some(tok) = self.peek_raw() else {
                return Ok(());
            };
            let depth = tok.depth;
            if tok.frozen {
                return Ok(());
            }
            let name = match &tok.kind {
                Kind::Word(name) => name.clone(),
                Kind::Symbol(c) if macros && self.macros.contains_key(&c.to_string()) => {
                    c.to_string()
                }
                _ => return Ok(()),
            };
            if matches!(name.as_str(), "bgroup" | "egroup") {
                let Some(mut token) = self.bump() else {
                    return Ok(());
                };
                self.skip_word_spaces();
                token.kind = if name == "bgroup" {
                    Kind::Open
                } else {
                    Kind::Close
                };
                self.unread(vec![token]);
                return Ok(());
            }
            if name == "expandafter" {
                self.bump();
                self.skip_word_spaces();
                if macros {
                    self.expand_after(depth)?;
                }
                continue;
            }
            if is_stream_noop(&name) {
                self.bump();
                self.skip_word_spaces();
                if name == "xspace"
                    && self.peek_raw().is_some_and(|tok| {
                        matches!(tok.kind, Kind::Letters(_)) || self.expands(tok)
                    })
                {
                    self.push_tokens(&name, depth, vec![self.synthetic(Kind::Space, " ")])?;
                }
                continue;
            }
            if let Some(value) = self.condition_value(&name, macros) {
                if !self.conditional(value, depth)? {
                    return Ok(());
                }
                continue;
            }
            if self.math_mode.is_some() && self.toggle_command(&name, depth)? {
                continue;
            }
            if !macros {
                return Ok(());
            }
            if self.flag_command(&name) {
                continue;
            }
            if matches!(name.as_str(), "begin" | "end") {
                if !self.expand_environment(name == "begin")? {
                    return Ok(());
                }
                continue;
            }
            if !self.macros.contains_key(&name) && self.expand_document_helper(&name, depth)? {
                continue;
            }
            let Some(definition) = self.macros.get(&name).cloned() else {
                return Ok(());
            };
            if let Some(signature) = &definition.signature {
                self.expand_document_command(&name, depth, &definition, signature)?;
                continue;
            }
            if let Some(delimiters) = &definition.delimiters {
                let Some(DelimitedMatch {
                    arguments,
                    consumed,
                    carry,
                }) = self.delimited_arguments(delimiters)?
                else {
                    return Ok(());
                };
                let recorded: Vec<usize> = self.recorders.iter().map(Text::len).collect();
                let origin = self.expansion_call.take();
                let token = self.bump();
                let call = origin.or(token);
                for _ in 0..consumed {
                    self.bump();
                }
                if let Some(tok) = carry {
                    self.pending.push(tok);
                }
                for (record, len) in self.recorders.iter_mut().zip(recorded) {
                    record.truncate(len);
                }
                self.push_macro(&name, depth, &definition.body, &arguments, call)?;
                continue;
            }
            let required = definition
                .parameters
                .saturating_sub(usize::from(definition.default.is_some()));
            if !self.arguments_ahead(required) {
                return Ok(());
            }
            let recorded: Vec<usize> = self.recorders.iter().map(Text::len).collect();
            let origin = self.expansion_call.take();
            let token = self.bump();
            if token
                .as_ref()
                .is_some_and(|tok| matches!(tok.kind, Kind::Word(_)))
            {
                self.skip_word_spaces();
            }
            let call = origin.or(token);
            let arguments =
                self.macro_arguments(definition.parameters, definition.default, true)?;
            for (record, len) in self.recorders.iter_mut().zip(recorded) {
                record.truncate(len);
            }
            self.push_macro(&name, depth, &definition.body, &arguments, call)?;
        }
    }

    /// Expands the token after the next token, then puts the next token back.
    fn expand_after(&mut self, depth: u32) -> R<()> {
        let Some(mut next) = self.bump() else {
            return Ok(());
        };
        let expands = self.peek_raw().is_some_and(|tok| {
            matches!(&tok.kind, Kind::Word(name) if self.macros.get(name).is_some_and(|definition|
                definition.parameters == 0 && definition.signature.is_none() && definition.delimiters.is_none()))
        });
        if !expands {
            self.unread(vec![next]);
            return Ok(());
        }
        let Some(second) = self.bump() else {
            return Ok(());
        };
        self.skip_word_spaces();
        let mut expanded = self.expand_tokens(vec![second])?;
        if let Kind::Word(name) = &mut next.kind
            && let Some(Tok {
                kind: Kind::Letters(letters),
                ..
            }) = expanded.first()
            && letters.chars().all(char::is_alphabetic)
        {
            name.push_str(letters);
            next.text.push_str(letters);
            expanded.remove(0);
        }
        expanded.insert(0, next);
        self.push_tokens("expandafter", depth, expanded)
    }

    /// The arguments of a macro with delimited parameters, as TeX matches
    /// its parameter text: the arguments, the number of tokens after the
    /// macro name that they take, and the rest of a letter run that the
    /// last undelimited argument split. `None` when the input does not
    /// match: Pandoc then reads the macro as an unknown command.
    fn delimited_arguments(&mut self, delimiters: &Delimiters) -> R<Option<DelimitedMatch>> {
        let in_input = self.pending.is_empty() && self.skips.is_empty() && !plain_scans();
        let start = self.raw_position();
        let key = (delimiters.id, self.restricted_inlines);
        if in_input
            && let Some(&(from, to)) = self.failed_delimiters.get(&key)
            && from <= start
            && start < to
        {
            return Ok(None);
        }
        match self.match_delimited(&delimiters.chunks) {
            Ok(found) => Ok(Some(found)),
            Err(DelimiterMiss::End(used)) => {
                self.remember_failed_delimiter(in_input, key, start, used);
                Ok(None)
            }
            Err(DelimiterMiss::Mismatch) => Ok(None),
            Err(DelimiterMiss::Paragraph) => {
                if let Some(tok) = self.peek_raw() {
                    return Err(self.error_at(tok, "unexpected ()"));
                }
                Ok(None)
            }
        }
    }

    /// The plain match of `delimited_arguments`. The error holds the
    /// number of tokens examined when the input ends before a delimiter.
    fn match_delimited(&self, delimiters: &[Delimiter]) -> Result<DelimitedMatch, DelimiterMiss> {
        let mut tokens = self.scan().skip(1).peekable();
        let mut used = 0usize;
        while tokens.next_if(|tok| tok.kind == Kind::Space).is_some() {
            used += 1;
        }
        let (prefix, rest) = delimiters.split_first().ok_or(DelimiterMiss::Mismatch)?;
        for want in &prefix.tokens {
            used += 1;
            if tokens.next().is_none_or(|tok| tok.kind != want.kind) {
                return Err(DelimiterMiss::Mismatch);
            }
        }
        let mut carry: Option<Tok> = None;
        let mut arguments = Vec::new();
        for delimiter in rest {
            let mut argument = Vec::new();
            if delimiter.tokens.is_empty() {
                if carry.is_none() {
                    while tokens.next_if(|tok| tok.kind == Kind::Space).is_some() {
                        used += 1;
                    }
                }
                let tok = match carry.take() {
                    Some(tok) => tok,
                    None => {
                        used += 1;
                        tokens.next().ok_or(DelimiterMiss::Mismatch)?.clone()
                    }
                };
                match &tok.kind {
                    Kind::Open => {
                        let mut nesting = 0usize;
                        loop {
                            used += 1;
                            let inner = tokens.next().ok_or(DelimiterMiss::Mismatch)?;
                            match inner.kind {
                                Kind::Open => nesting += 1,
                                Kind::Close if nesting == 0 => break,
                                Kind::Close => nesting -= 1,
                                _ => {}
                            }
                            argument.push(inner.clone());
                        }
                    }
                    Kind::Close => return Err(DelimiterMiss::Mismatch),
                    Kind::Letters(text) if text.chars().nth(1).is_some() => {
                        let mut chars = text.chars();
                        let first: Text = chars.next().map(String::from).unwrap_or_default();
                        let rest: Text = chars.collect();
                        argument.push(Tok {
                            kind: Kind::Letters(first.clone()),
                            text: first,
                            ..tok.clone()
                        });
                        carry = Some(Tok {
                            kind: Kind::Letters(rest.clone()),
                            text: rest,
                            column: tok.column + 1,
                            ..tok.clone()
                        });
                    }
                    _ => argument.push(tok),
                }
            } else {
                let mut nesting = 0usize;
                if let Some(tok) = carry.take() {
                    argument.push(tok);
                }
                let mut matched = 0;
                loop {
                    used += 1;
                    let Some(tok) = tokens.next() else {
                        return Err(DelimiterMiss::End(used));
                    };
                    if self.restricted_inlines && tok.kind == Kind::Par {
                        return Err(DelimiterMiss::Paragraph);
                    }
                    if nesting == 0 {
                        matched = delimiter.advance(matched, &tok.kind);
                    }
                    match tok.kind {
                        Kind::Open => nesting += 1,
                        Kind::Close if nesting == 0 => return Err(DelimiterMiss::Mismatch),
                        Kind::Close => nesting -= 1,
                        _ => {}
                    }
                    argument.push(tok.clone());
                    if matched == delimiter.tokens.len() {
                        argument.truncate(argument.len() - matched);
                        break;
                    }
                }
                // Pandoc drops the braces of the groups at the top of a
                // delimited argument.
                let mut depth = 0usize;
                argument.retain(|tok| match tok.kind {
                    Kind::Open => {
                        depth += 1;
                        depth > 1
                    }
                    Kind::Close => {
                        depth = depth.saturating_sub(1);
                        depth > 0
                    }
                    _ => true,
                });
            }
            arguments.push(argument);
        }
        Ok(DelimitedMatch {
            arguments,
            consumed: used,
            carry,
        })
    }

    /// Remembers that a delimiter does not follow `start` up to the end of
    /// the input, when no group is in that range: a later search from a
    /// position in it fails too.
    fn remember_failed_delimiter(
        &mut self,
        in_input: bool,
        key: (usize, bool),
        start: usize,
        used: usize,
    ) {
        let grouped = self
            .tokens
            .get(start..start + used)
            .is_none_or(|range| range.iter().any(|tok| tok.kind == Kind::Open));
        if in_input && !grouped {
            self.failed_delimiters.insert(key, (start, start + used));
        }
    }

    /// True when `count` required arguments follow the macro name. Pandoc
    /// reads a macro without them as an unknown command. An argument is a
    /// group or one token after blank space; a `}` or the end of the input
    /// is none.
    pub(super) fn arguments_ahead(&mut self, count: usize) -> bool {
        if plain_scans() {
            return self.count_arguments(count).0;
        }
        let in_input = self.pending.is_empty() && self.skips.is_empty();
        let start = self.raw_position();
        if in_input
            && let Some((from, to, found)) = self.failed_arguments
            && from < start
            && start < to
            && found < count
        {
            return false;
        }
        let (ahead, found, examined) = self.count_arguments(count);
        // Without a group in the range, a search from a later position in
        // it sees a part of the same tokens, so it finds fewer arguments.
        let grouped = self
            .tokens
            .get(start..start + examined)
            .is_none_or(|range| range.iter().any(|tok| tok.kind == Kind::Open));
        if !ahead && in_input && !grouped {
            self.failed_arguments = Some((start, start + examined, found));
        }
        ahead
    }

    /// The plain search of `arguments_ahead`: whether `count` arguments
    /// follow, the arguments found, and the number of tokens examined.
    fn count_arguments(&self, count: usize) -> (bool, usize, usize) {
        let examined = std::cell::Cell::new(1usize);
        let mut tokens = self
            .scan()
            .skip(1)
            .inspect(|_| examined.set(examined.get() + 1));
        let mut found = 0usize;
        while found < count {
            let Some(tok) = tokens.next() else {
                return (false, found, examined.get());
            };
            match &tok.kind {
                Kind::Space | Kind::Newline | Kind::Comment | Kind::Par => {}
                Kind::Close => return (false, found, examined.get()),
                Kind::Open => {
                    let mut nesting = 1usize;
                    while nesting > 0 {
                        match tokens.next().map(|tok| &tok.kind) {
                            None => return (false, found, examined.get()),
                            Some(Kind::Open) => nesting += 1,
                            Some(Kind::Close) => nesting -= 1,
                            Some(_) => {}
                        }
                    }
                    found += 1;
                }
                Kind::Letters(text) => found += text.chars().count(),
                _ => found += 1,
            }
        }
        (true, found, examined.get())
    }

    /// The arguments of a macro use. The option of an environment must
    /// follow its name directly; the option of a command can follow spaces.
    fn macro_arguments(
        &mut self,
        count: usize,
        default: Option<Vec<Tok>>,
        option_after_spaces: bool,
    ) -> R<Vec<Vec<Tok>>> {
        let mut arguments = Vec::new();
        if let Some(default) = default {
            let gap = self.bracket_gap().is_some_and(|(skip, _)| skip > 0);
            let option = if gap && !option_after_spaces {
                None
            } else {
                self.bracket_tokens_on_line()
            };
            arguments.push(option.unwrap_or(default));
        }
        while arguments.len() < count {
            self.skip_blank();
            let Some(argument) = self.argument_tokens() else {
                break;
            };
            arguments.push(argument);
        }
        Ok(arguments)
    }

    pub(super) fn push_macro(
        &mut self,
        name: &str,
        depth: u32,
        body: &[Tok],
        arguments: &[Vec<Tok>],
        call: Option<Tok>,
    ) -> R<()> {
        let limit = self.expansion_limit();
        let (mut replacement, missing) =
            substitute(body, arguments, limit).ok_or_else(|| self.budget_spent(name))?;
        if let Some(call) = call.as_ref().filter(|_| missing) {
            if replacement.is_empty() {
                return Err(self.macro_not_found(call, false));
            }
            let mut nesting = 0usize;
            for token in &replacement {
                match token.kind {
                    Kind::Open => nesting += 1,
                    Kind::Close => nesting = nesting.saturating_sub(1),
                    _ => {}
                }
            }
            if nesting != 0 {
                let width = u32::try_from(call.text.chars().count()).unwrap_or(1);
                return Err(self.error_at_position(
                    call.line,
                    call.column + width.saturating_sub(1),
                    "unexpected end of input",
                ));
            }
        }
        if missing {
            self.pending.clear();
            self.position = self.tokens.len();
            self.profile_valid = 0;
        }
        let has_tokens = !replacement.is_empty();
        if let Some(call) = &call {
            for token in &mut replacement {
                token.line = call.line;
                token.column = call.column;
            }
        }
        self.push_tokens(name, depth, replacement)?;
        if has_tokens {
            self.expansion_call = call;
        }
        Ok(())
    }

    pub(super) fn expansion_limit(&self) -> usize {
        self.max_expanded
            .saturating_add(EXPANDED_PER_INPUT_TOKEN.saturating_mul(self.input_tokens))
            .saturating_sub(self.expanded)
    }

    /// Records that the macro expansions used their token budget, and
    /// returns the error of a macro loop, as Pandoc gives for an endless
    /// macro.
    pub(super) fn budget_spent(&self, name: &str) -> Stop {
        self.budget_spent.set(true);
        Stop::Loop(name.into())
    }

    fn push_expansion(
        &mut self,
        name: &str,
        depth: u32,
        body: &[Tok],
        arguments: &[Vec<Tok>],
    ) -> R<()> {
        let (replacement, _) = substitute(body, arguments, self.expansion_limit())
            .ok_or_else(|| self.budget_spent(name))?;
        self.push_tokens(name, depth, replacement)
    }

    /// Puts the tokens of an expansion into the input.
    pub(super) fn push_tokens(&mut self, name: &str, depth: u32, mut out: Vec<Tok>) -> R<()> {
        if depth + 1 > MAX_EXPANSION_DEPTH {
            // This stop is not a budget stop, so the flag follows the last stop.
            self.budget_spent.set(false);
            return Err(Stop::Loop(name.to_owned()));
        }
        let cost = token_cost(&out);
        if cost > self.expansion_limit() {
            return Err(self.budget_spent(name));
        }
        self.expanded += cost;
        for tok in &mut out {
            tok.depth = depth + 1;
            if tok.is_word("bgroup") {
                tok.kind = Kind::Open;
            } else if tok.is_word("egroup") {
                tok.kind = Kind::Close;
            }
        }
        self.pending.extend(out.into_iter().rev());
        Ok(())
    }

    /// Expands the start or end of an environment that the input defines.
    /// Returns false when NAME is not such an environment.
    fn expand_environment(&mut self, begin: bool) -> R<bool> {
        let Some(name) = self.environment_name_ahead() else {
            return Ok(false);
        };
        let Some(definition) = self.environments.get(&name).cloned() else {
            return Ok(false);
        };
        let depth = self.peek_raw().map_or(0, |tok| tok.depth);
        self.bump();
        self.argument_tokens();
        if !begin {
            self.push_expansion(&name, depth, &definition.end, &[])?;
            return Ok(true);
        }
        let (arguments, body) = if let Some(signature) = &definition.signature {
            self.document_environment_arguments(signature, &name)?
        } else {
            let arguments =
                self.macro_arguments(definition.parameters, definition.default, false)?;
            let (body, _) = self.environment_body_tokens(&name);
            (arguments, body)
        };
        let limit = self
            .expansion_limit()
            .saturating_sub(token_cost(&body))
            .saturating_sub(2);
        let (begin, _) = substitute(&definition.begin, &arguments, limit)
            .ok_or_else(|| self.budget_spent(&name))?;
        let (end, _) = substitute(&definition.end, &arguments, limit - token_cost(&begin))
            .ok_or_else(|| self.budget_spent(&name))?;
        let mut all = begin;
        all.extend(body);
        all.extend(end);
        let mut groups = 0usize;
        let declaration = definition.signature.is_some()
            && all.iter().any(|token| {
                match &token.kind {
                    Kind::Open => groups += 1,
                    Kind::Close => groups = groups.saturating_sub(1),
                    Kind::Word(name) if groups == 0 => {
                        return matches!(
                            name.as_str(),
                            "em" | "it"
                                | "itshape"
                                | "sl"
                                | "slshape"
                                | "bf"
                                | "bfseries"
                                | "scshape"
                                | "tt"
                                | "ttfamily"
                        );
                    }
                    _ => {}
                }
                false
            });
        if !declaration {
            all.insert(0, self.synthetic(Kind::Open, "{"));
            all.push(self.synthetic(Kind::Close, "}"));
        }
        self.push_tokens(&name, depth, all)?;
        Ok(true)
    }

    /// The tokens after macro expansion, read in a copy. Tokens without a
    /// defined macro stay as they are.
    pub(super) fn expand_tokens(&mut self, tokens: Vec<Tok>) -> R<Vec<Tok>> {
        let defined = |tok: &Tok| match &tok.kind {
            Kind::Word(name) => self.macros.contains_key(name),
            Kind::Symbol(c) => self.macros.contains_key(&c.to_string()),
            _ => false,
        };
        if !tokens.iter().any(defined) {
            return Ok(tokens);
        }
        self.with_tokens(tokens, |parser| {
            let mut out = Vec::new();
            let mut rounds = Rounds::default();
            while parser.peek_kind()?.is_some() {
                parser.round(&mut rounds)?;
                if let Some(tok) = parser.bump() {
                    out.push(tok);
                }
            }
            Ok(out)
        })
    }

    /// The text of a verbatim argument after macro expansion, as Pandoc
    /// reads a URL.
    pub(super) fn expand_text(&mut self, text: Text) -> R<Text> {
        if !text.contains('\\') {
            return Ok(text);
        }
        let tokens = tokenize(&text, self.extensions.contains(Extension::LiterateHaskell));
        let expanded = self.expand_tokens(tokens.clone())?;
        if expanded.len() == tokens.len()
            && expanded.iter().zip(&tokens).all(|(a, b)| a.text == b.text)
        {
            return Ok(text);
        }
        Ok(tokens_text(&expanded))
    }
}

/// The tokens of a macro body with its parameters replaced by arguments.
pub(super) fn token_cost(tokens: &[Tok]) -> usize {
    // A long literal uses more memory than a one-character token.
    tokens.iter().map(|tok| 1 + tok.text.len() / 64).sum()
}

pub(super) fn substitute(
    body: &[Tok],
    arguments: &[Vec<Tok>],
    mut limit: usize,
) -> Option<(Vec<Tok>, bool)> {
    let mut tokens = body.iter().peekable();
    let mut out = Vec::new();
    while let Some(tok) = tokens.next() {
        let replacement = if tok.kind == Kind::Param(0)
            && tok.text == "#"
            && let Some(next) = tokens.next_if(|tok| matches!(tok.kind, Kind::Param(_)))
        {
            std::slice::from_ref(next)
        } else if let Kind::Param(n @ 1..) = tok.kind {
            let Some(argument) = arguments.get(usize::from(n) - 1) else {
                return Some((out, true));
            };
            argument
        } else {
            std::slice::from_ref(tok)
        };
        limit = limit.checked_sub(token_cost(replacement))?;
        out.extend(replacement.iter().cloned());
    }
    Some((out, false))
}

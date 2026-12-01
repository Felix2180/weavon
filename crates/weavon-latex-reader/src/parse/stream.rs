use super::*;

/// The state of the guard of one parser loop: the consumed count at the
/// start of its last round.
#[derive(Default)]
pub(super) struct Rounds(Option<usize>);

impl<'c> Parser<'c> {
    pub(super) fn peek_raw(&self) -> Option<&Tok> {
        if self.finished {
            return None;
        }
        self.pending
            .last()
            .or_else(|| self.tokens.get(self.raw_position()))
    }

    pub(super) fn bump(&mut self) -> Option<Tok> {
        if self.finished {
            return None;
        }
        let tok = match self.pending.pop() {
            Some(tok) => {
                self.profile_valid = self.profile_valid.min(self.pending.len());
                tok
            }
            None => {
                self.position = self.raw_position();
                let tok = self.tokens.get(self.position)?.clone();
                self.position += 1;
                tok
            }
        };
        self.expansion_call = None;
        self.bumps += 1;
        for record in &mut self.recorders {
            record.push_str(&tok.text);
        }
        Some(tok)
    }

    /// Puts consumed tokens back into the input: the first one is next.
    pub(super) fn unread(&mut self, tokens: Vec<Tok>) {
        self.unread += tokens.len();
        self.pending.extend(tokens.into_iter().rev());
    }

    /// The guard of each parser loop that calls other rules: call it at the
    /// start of each round. It stops the parser when the last round of the
    /// loop consumed no token, or when all rounds together pass the step
    /// budget, so that no loop can run without an end.
    pub(super) fn round(&mut self, rounds: &mut Rounds) -> R<()> {
        let consumed = self.bumps - self.unread;
        if rounds.0 == Some(consumed) {
            return Err(self.stuck("made no progress"));
        }
        rounds.0 = Some(consumed);
        self.rounds += 1;
        let budget = ROUNDS_PER_TOKEN * (self.input_tokens + self.expanded) + BASE_ROUNDS;
        if self.rounds > budget {
            return Err(self.stuck("used its step budget"));
        }
        Ok(())
    }

    /// Runs `count` rounds of one loop that consumes nothing.
    #[cfg(test)]
    pub(crate) fn rounds_of_one_loop(&mut self, count: usize) -> R<()> {
        let mut rounds = Rounds::default();
        (0..count).try_for_each(|_| self.round(&mut rounds))
    }

    /// Runs `count` loops of one round each.
    #[cfg(test)]
    pub(crate) fn loops_of_one_round(&mut self, count: usize) -> R<()> {
        (0..count).try_for_each(|_| self.round(&mut Rounds::default()))
    }

    pub(super) fn stuck(&self, what: &str) -> Stop {
        let SourcePos { line, column, .. } = self.position_of_next();
        Stop::Stuck(format!(
            "the latex reader {what} at line {line}, column {column}"
        ))
    }

    pub(super) fn synthetic(&self, kind: Kind, text: &str) -> Tok {
        Tok {
            kind,
            text: text.to_owned(),
            line: 0,
            column: 0,
            depth: 0,
            frozen: false,
        }
    }

    /// The tokens from the next one on, without macro expansion.
    pub(super) fn ahead(&self) -> impl Iterator<Item = &Tok> + Clone + '_ {
        let rest = self.tokens.get(self.raw_position()..).unwrap_or_default();
        self.pending.iter().rev().chain(rest)
    }

    /// The position of the next input token after the jumps of `skips`.
    pub(super) fn raw_position(&self) -> usize {
        let mut position = self.position;
        while let Some(&to) = self.skips.get(&position) {
            position = to;
        }
        position
    }

    /// The tokens from the next one on, counted as the work of a lookahead rule.
    pub(super) fn scan(&self) -> impl Iterator<Item = &Tok> + Clone + '_ {
        self.ahead()
            .inspect(|_| self.scanned.set(self.scanned.get() + 1))
    }

    /// Runs a nested rule in a TeX group.
    pub(super) fn group<T>(&mut self, run: impl FnOnce(&mut Self) -> R<T>) -> R<T> {
        self.scope(|parser| parser.nested(run))
    }

    /// Runs a rule in a TeX group: the local definitions of the rule end
    /// with it.
    pub(super) fn scope<T>(&mut self, run: impl FnOnce(&mut Self) -> R<T>) -> R<T> {
        let level = self.group_level;
        self.group_level += 1;
        let result = run(self);
        self.group_level = level;
        self.macros.end_groups(level);
        self.environments.end_groups(level);
        self.flags.end_groups(level);
        self.toggles.end_groups(level);
        result
    }

    pub(super) fn nested<T>(&mut self, run: impl FnOnce(&mut Self) -> R<T>) -> R<T> {
        if self.depth >= self.max_depth {
            return Err(Stop::TooDeep);
        }
        self.depth += 1;
        let result = run(self);
        self.depth -= 1;
        result
    }

    /// Runs a rule on a token list instead of the input.
    pub(super) fn with_tokens<T>(
        &mut self,
        tokens: Vec<Tok>,
        run: impl FnOnce(&mut Self) -> R<T>,
    ) -> R<T> {
        let size = tokens.len();
        if self.copied + size > COPIES_PER_TOKEN * (self.input_tokens + self.expanded) + BASE_COPIES
        {
            return Err(Stop::TooDeep);
        }
        self.copied += size;
        let result = self.with_copy(tokens, run);
        self.copied -= size;
        result
    }

    fn with_copy<T>(&mut self, tokens: Vec<Tok>, run: impl FnOnce(&mut Self) -> R<T>) -> R<T> {
        self.nested(|parser| {
            let saved_tokens = std::mem::replace(&mut parser.tokens, tokens);
            let saved_position = std::mem::replace(&mut parser.position, 0);
            let saved_pending = std::mem::take(&mut parser.pending);
            let saved_expansion_call = parser.expansion_call.take();
            let saved_profile = std::mem::take(&mut parser.fi_profile);
            let saved_valid = std::mem::replace(&mut parser.profile_valid, 0);
            let saved_finished = std::mem::replace(&mut parser.finished, false);
            let saved_conditionals =
                std::mem::replace(&mut parser.conditionals, match_conditionals(&parser.tokens));
            let saved_skips = std::mem::take(&mut parser.skips);
            let saved_begins = std::mem::replace(
                &mut parser.closed_begins,
                match_environments(&parser.tokens),
            );
            let saved_groups =
                std::mem::replace(&mut parser.group_ends, match_groups(&parser.tokens));
            let saved_failed = parser.failed_arguments.take();
            let saved_delimiters = std::mem::take(&mut parser.failed_delimiters);
            parser.copies += 1;
            let result = run(parser);
            parser.copies -= 1;
            parser.conditionals = saved_conditionals;
            parser.skips = saved_skips;
            parser.closed_begins = saved_begins;
            parser.group_ends = saved_groups;
            parser.failed_arguments = saved_failed;
            parser.failed_delimiters = saved_delimiters;
            parser.tokens = saved_tokens;
            parser.position = saved_position;
            parser.pending = saved_pending;
            parser.expansion_call = saved_expansion_call;
            parser.fi_profile = saved_profile;
            parser.profile_valid = saved_valid;
            parser.finished = saved_finished;
            result
        })
    }

    /// The position of the next token, or the end of the input.
    pub(super) fn position_of_next(&self) -> SourcePos {
        let (line, column) = match self.peek_raw() {
            Some(tok) => (tok.line, tok.column),
            None => self.tokens.last().map_or((1, 1), |tok| {
                let width = u32::try_from(tok.text.chars().count()).unwrap_or(0);
                (tok.line, tok.column + width)
            }),
        };
        SourcePos::new(self.source_name.as_str(), line, column)
    }
}

/// The position of the `}` of each `{` of the input, in one pass.
pub(super) fn match_groups(tokens: &[Tok]) -> HashMap<usize, usize> {
    let mut open = Vec::new();
    let mut ends = HashMap::new();
    for (index, tok) in tokens.iter().enumerate() {
        match tok.kind {
            Kind::Open => open.push(index),
            Kind::Close => {
                if let Some(start) = open.pop() {
                    ends.insert(start, index);
                }
            }
            _ => {}
        }
    }
    ends
}

/// The positions of the `\begin{NAME}` tokens that have their `\end{NAME}`.
pub(super) fn match_environments(tokens: &[Tok]) -> HashSet<usize> {
    let mut open: HashMap<Text, Vec<usize>> = HashMap::new();
    let mut closed = HashSet::new();
    for (index, tok) in tokens.iter().enumerate() {
        let begins = tok.is_word("begin");
        if !begins && !tok.is_word("end") {
            continue;
        }
        let Some(name) = name_in(tokens[index + 1..].iter().take(64)) else {
            continue;
        };
        let stack = open.entry(name).or_default();
        if begins {
            stack.push(index);
        } else if let Some(begin) = stack.pop() {
            closed.insert(begin);
        }
    }
    closed
}

pub(super) fn after_document(tokens: &[Tok]) -> Option<usize> {
    let first = tokens.iter().position(|tok| tok.kind != Kind::Space)?;
    match tokens.get(first..first + 3)? {
        [open, name, close]
            if open.kind == Kind::Open && name.text == "document" && close.kind == Kind::Close =>
        {
            Some(first + 3)
        }
        _ => None,
    }
}

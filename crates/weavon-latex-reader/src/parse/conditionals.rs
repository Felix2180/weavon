use super::*;

impl<'a, 'c> Cold<'_, 'a, 'c> {
    /// `\newif\ifNAME`, `\NAMEtrue` and `\NAMEfalse`. Returns false for
    /// other words.
    #[inline]
    pub(super) fn flag_command(&mut self, name: &str) -> bool {
        if name == "newif" {
            let flag = self
                .ahead()
                .skip(1)
                .find(|tok| tok.kind() != Kind::Space)
                .and_then(|tok| self.tok_word(tok))
                .and_then(|word| word.strip_prefix("if"))
                .map(Text::from);
            let Some(flag) = flag else {
                return false;
            };
            self.bump();
            self.skip_word_spaces();
            self.bump();
            self.skip_word_spaces();
            let level = self.group_level;
            self.flags.define(flag, false, level, false);
            return true;
        }
        if self.flags.is_empty() {
            return false;
        }
        match self.flag_setting(name) {
            Some((flag, value)) if self.flags.contains_key(flag) => {
                let global = std::mem::take(&mut self.global);
                let level = self.group_level;
                self.flags
                    .define(weavon_ast::Text::new(flag), value, level, global);
                self.bump();
                true
            }
            _ => false,
        }
    }

    #[inline]
    pub(super) fn toggle_command(&mut self, name: &str, depth: u32) -> R<bool> {
        let arguments = match name {
            "newtoggle" | "toggletrue" | "togglefalse" => 1,
            "iftoggle" => 3,
            _ => return Ok(false),
        };
        if !self.arguments_ahead(arguments) {
            return Ok(false);
        }
        self.bump();
        let flag = self.argument_source_text();
        let level = self.group_level;
        match name {
            "newtoggle" => self.toggles.define(flag, false, level, false),
            "toggletrue" | "togglefalse" => {
                if self.toggles.contains_key(&flag) {
                    self.toggles
                        .define(flag, name == "toggletrue", level, false);
                } else {
                    let pos = self.position_of_next();
                    self.context.report(LogMessage::UndefinedToggle(flag, pos));
                }
            }
            _ => {
                let yes = self.argument_tokens().unwrap_or_default();
                let no = self.argument_tokens().unwrap_or_default();
                match self.toggles.get(&flag) {
                    Some(true) => self.push_tokens(name, depth, yes)?,
                    Some(false) => self.push_tokens(name, depth, no)?,
                    None => {
                        let pos = self.position_of_next();
                        self.context.report(LogMessage::UndefinedToggle(flag, pos));
                    }
                }
            }
        }
        Ok(true)
    }

    /// The flag and the value of `\NAMEtrue` or `\NAMEfalse`.
    fn flag_setting<'n>(&self, name: &'n str) -> Option<(&'n str, bool)> {
        if let Some(flag) = name.strip_suffix("true") {
            Some((flag, true))
        } else if let Some(flag) = name.strip_suffix("false") {
            Some((flag, false))
        } else {
            None
        }
    }

    pub(super) fn is_flag_setter(&self, name: &str) -> bool {
        !self.flags.is_empty()
            && self
                .flag_setting(name)
                .is_some_and(|(flag, _)| self.flags.contains_key(flag))
    }

    /// Replaces the conditional at the next token with the branch that
    /// `value` selects. Returns false, and consumes nothing, when the
    /// conditional has no `\fi`: Pandoc then reads its words as unknown.
    /// The branch counts as an expansion: a conditional nested deeper than
    /// `MAX_EXPANSION_DEPTH` stops with the depth error.
    pub(super) fn conditional(&mut self, value: bool, depth: u32) -> R<bool> {
        if self.pending.is_empty() {
            return self.conditional_in_input(value);
        }
        if !self.fi_in_pending() {
            return Ok(false);
        }
        let Some((else_at, fi_at)) = self.branches_ahead() else {
            return Ok(false);
        };
        if depth + 1 > MAX_CONDITIONAL_DEPTH {
            return Err(Stop::TooDeep);
        }
        let origin = self.pending_origins.last().map(|&(_, pos)| pos);
        self.bump();
        let mut chosen = Vec::new();
        let mut after_word = true;
        for offset in 1..fi_at {
            let Some(tok) = self.bump() else {
                break;
            };
            let in_true = else_at.is_none_or(|at| offset < at);
            let in_false = else_at.is_some_and(|at| offset > at);
            let skipped = after_word && tok.kind() == Kind::Space;
            after_word = Some(offset) == else_at || skipped;
            if !skipped && ((value && in_true) || (!value && in_false)) {
                let mut next = tok;
                next.depth = (depth + 1) as u16;
                chosen.push(next);
            }
        }
        self.bump();
        self.skip_word_spaces();
        if !chosen.is_empty()
            && let Some(pos) = origin
        {
            let pending_len = self.pending.len();
            self.pending_origins.push((pending_len, pos));
        }
        self.unread(chosen);
        Ok(true)
    }

    /// A conditional of the input itself: the branches stay in place, and a
    /// jump in `skips` passes over the branch that is not chosen. So nested
    /// conditionals copy no tokens.
    fn conditional_in_input(&mut self, value: bool) -> R<bool> {
        let at = self.raw_position();
        let conditionals = self
            .conditionals
            .get_or_init(|| match_conditionals(&self.tokens, self.input, &self.pool));
        let Some(&(else_mark, fi_mark)) = conditionals.get(&at) else {
            return Ok(false);
        };
        let mut after_fi = fi_mark.index + 1;
        if fi_mark.verb_tail.is_none() {
            while self
                .tokens
                .get(after_fi)
                .is_some_and(|tok| tok.kind() == Kind::Space)
            {
                after_fi += 1;
            }
            self.mark_conditional_break(fi_mark.index);
        }
        self.mark_conditional_break(at);
        if let Some(else_mark) = else_mark
            && else_mark.verb_tail.is_none()
        {
            self.mark_conditional_break(else_mark.index);
        }
        self.bump();
        match (value, else_mark) {
            (true, _) => {
                let stop_at = else_mark.unwrap_or(fi_mark);
                self.skips.insert(stop_at.index, after_fi);
            }
            (false, Some(else_mark)) => {
                self.position = else_mark.index + 1;
                if let Some(tail_off) = else_mark.verb_tail {
                    self.push_verb_tail(else_mark.index, tail_off)?;
                }
                self.skips.insert(fi_mark.index, after_fi);
            }
            (false, None) => {
                self.position = after_fi;
                if let Some(tail_off) = fi_mark.verb_tail {
                    self.push_verb_tail(fi_mark.index, tail_off)?;
                }
            }
        }
        self.skip_word_spaces();
        Ok(true)
    }

    fn push_verb_tail(&mut self, index: usize, tail_off: usize) -> R<()> {
        let Some(&tok) = self.tokens.get(index) else {
            return Ok(());
        };
        let tail = self
            .tok_text(&tok)
            .get(tail_off..)
            .unwrap_or("")
            .trim_start_matches([' ', '\t'])
            .to_owned();
        if !tail.is_empty() {
            let lhs = self.extensions.contains(Extension::LiterateHaskell);
            let rest = tokenize_into_arena(&tail, &mut self.pool, lhs)?;
            self.unread(rest);
        }
        Ok(())
    }

    fn mark_conditional_break(&mut self, at: usize) {
        if self.tokens.get(at).is_none() {
            return;
        }
        let previous = self.tokens[..at]
            .iter()
            .rev()
            .find(|token| token.kind() != Kind::Space);
        if let Some(prev) = previous {
            let ends_line = match prev.kind() {
                Kind::Newline => true,
                Kind::Par | Kind::Verbatim => self.tok_text(prev).contains('\n'),
                _ => false,
            };
            if !ends_line {
                return;
            }
        }
        if let Some(next) = self.tokens[at + 1..]
            .iter_mut()
            .find(|token| token.kind() != Kind::Space)
            && next.kind() == Kind::Newline
        {
            next.set_kind(Kind::Par);
        }
    }

    /// The offsets of the `\else` and the `\fi` of the conditional at the
    /// next token, counted from it, inside the expanded tokens. Each word
    /// that starts with `if` nests.
    fn branches_ahead(&self) -> Option<(Option<usize>, usize)> {
        let mut nesting = 0usize;
        let mut else_at = None;
        let expanded = self.pending.len();
        for (offset, tok) in self.scan().enumerate().take(expanded).skip(1) {
            let Some(word) = self.tok_word(tok) else {
                continue;
            };
            match word {
                "fi" if nesting == 0 => return Some((else_at, offset)),
                "fi" => nesting -= 1,
                "else" if nesting == 0 && else_at.is_none() => else_at = Some(offset),
                _ if word.starts_with("if") => nesting += 1,
                _ => {}
            }
        }
        None
    }

    /// False when no `\fi` in `pending` closes the conditional on its top.
    /// It updates the profile of the tokens pushed since the last call, so
    /// that repeated conditionals without `\fi` take linear time.
    fn fi_in_pending(&mut self) -> bool {
        if plain_scans() {
            return true;
        }
        let p = &mut *self.0;
        let input = p.input;
        let pool = &p.pool;
        let weight = |tok: &Tok| match tok.word(input, pool) {
            Some("fi") => 1,
            Some(word) if word.starts_with("if") => -1,
            _ => 0,
        };
        let keep = p.profile_valid.min(p.pending.len());
        p.fi_profile.truncate(keep);
        for index in keep..p.pending.len() {
            let entry = match index
                .checked_sub(1)
                .and_then(|below| Some((p.fi_profile.get(below)?, p.pending.get(below)?)))
            {
                Some((&(count, minimum), tok)) => {
                    let count = count + weight(tok);
                    (count, minimum.min(count))
                }
                None => (0, 0),
            };
            p.fi_profile.push(entry);
        }
        p.profile_valid = p.pending.len();
        let Some(top) = self.pending.len().checked_sub(1) else {
            return false;
        };
        match (
            top.checked_sub(1)
                .and_then(|below| self.fi_profile.get(below)),
            self.fi_profile.get(top),
        ) {
            (Some(&(_, minimum)), Some(&(count, _))) => minimum < count,
            _ => false,
        }
    }
}

/// The `\else` and the `\fi` of each word that starts with `if`, in one
/// pass with a stack.
pub(super) fn match_conditionals(
    tokens: &[Tok],
    input: &str,
    pool: &TextPool,
) -> HashMap<usize, (Option<CondMark>, CondMark)> {
    let mut open: Vec<(usize, Option<CondMark>)> = Vec::new();
    let mut matches = HashMap::new();
    let mut in_verb_comment = false;
    for (index, tok) in tokens.iter().enumerate() {
        if in_verb_comment {
            if matches!(tok.kind(), Kind::Newline | Kind::Par) {
                in_verb_comment = false;
            }
            continue;
        }
        if !open.is_empty()
            && let Kind::Verb { trim_start, .. } = tok.kind()
            && trim_start > 0
        {
            let text = tok.text(input, pool);
            let bytes = text.as_bytes();
            let mut i = 0usize;
            while i < bytes.len() {
                match bytes[i] {
                    b'%' => {
                        in_verb_comment = true;
                        break;
                    }
                    b'\\' => {
                        i += 1;
                        let start = i;
                        while i < bytes.len() && bytes[i].is_ascii_alphabetic() {
                            i += 1;
                        }
                        if i == start {
                            if i < bytes.len() {
                                i += text[i..].chars().next().map_or(1, char::len_utf8);
                            }
                            continue;
                        }
                        let word = &text[start..i];
                        match word {
                            "fi" => {
                                if let Some((cond_start, else_at)) = open.pop()
                                    && cond_start != usize::MAX
                                {
                                    matches.insert(
                                        cond_start,
                                        (
                                            else_at,
                                            CondMark {
                                                index,
                                                verb_tail: Some(i),
                                            },
                                        ),
                                    );
                                }
                            }
                            "else" => {
                                if let Some((_, else_at @ None)) = open.last_mut() {
                                    *else_at = Some(CondMark {
                                        index,
                                        verb_tail: Some(i),
                                    });
                                }
                            }
                            _ if word.starts_with("if") => open.push((usize::MAX, None)),
                            _ => {}
                        }
                    }
                    _ => i += 1,
                }
            }
            continue;
        }
        let Some(word) = tok.word(input, pool) else {
            continue;
        };
        match word {
            "fi" => {
                if let Some((start, else_at)) = open.pop()
                    && start != usize::MAX
                {
                    matches.insert(
                        start,
                        (
                            else_at,
                            CondMark {
                                index,
                                verb_tail: None,
                            },
                        ),
                    );
                }
            }
            "else" => {
                if let Some((_, else_at @ None)) = open.last_mut() {
                    *else_at = Some(CondMark {
                        index,
                        verb_tail: None,
                    });
                }
            }
            _ if word.starts_with("if") => open.push((index, None)),
            _ => {}
        }
    }
    matches
}

impl<'a, 'c> ColdRef<'_, 'a, 'c> {
    /// The value of a TeX conditional: `\iftrue`, `\iffalse`, and with
    /// `latex_macros` a conditional of `\newif`. Other `\if` words are not
    /// conditionals for Pandoc.
    #[inline]
    pub(super) fn condition_value(&self, name: &str, macros: bool) -> Option<bool> {
        if !name.starts_with("if") {
            return None;
        }
        match name {
            "iftrue" => Some(true),
            "iffalse" => Some(false),
            "ifmmode" => self.math_mode,
            _ if macros && !self.flags.is_empty() => name
                .strip_prefix("if")
                .and_then(|flag| self.flags.get(flag).copied()),
            _ => None,
        }
    }
}

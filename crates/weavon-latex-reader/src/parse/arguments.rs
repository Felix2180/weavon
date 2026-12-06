use super::*;

impl<'a, 'c> Cold<'_, 'a, 'c> {
    fn blocks_of(&mut self, tokens: Vec<Tok>) -> R<Vec<Block>> {
        self.scope(|parser| parser.with_tokens(tokens, |parser| parser.blocks(End::Input)))
    }

    /// The blocks of a required argument, read in place.
    pub(super) fn argument_blocks(&mut self) -> R<Vec<Block>> {
        self.skip_spaces();
        if self.peek_raw().is_some_and(|tok| tok.kind() == Kind::Open) {
            let whole = self.whole_group_ahead();
            self.bump();
            let blocks = if whole {
                self.group(|parser| parser.argument_blocks())?
            } else {
                self.group(|parser| parser.blocks(End::Close))?
            };
            self.close_group()?;
            return Ok(blocks);
        }
        let tokens = self.argument_tokens().unwrap_or_default();
        self.blocks_of(tokens)
    }
}

impl<'a, 'c> ColdRef<'_, 'a, 'c> {
    pub(super) fn check_argument_slow(&self, name: &str, skip: usize) -> R<()> {
        if name == "label" && self.raw_tex() {
            return Ok(());
        }
        let Some(grammar) = argument_grammar(name) else {
            return Ok(());
        };
        if self.in_preamble && grammar.required == ArgumentRule::Group {
            return Ok(());
        }
        let mut tokens = self.scan().skip(skip).peekable();
        let blank = |tok: &&Tok| {
            matches!(tok.kind(), Kind::Space)
                || (!grammar.spaces_only && matches!(tok.kind(), Kind::Newline | Kind::Comment))
        };
        if grammar.star
            && tokens
                .peek()
                .is_some_and(|tok| tok.kind() == Kind::Other('*'))
        {
            tokens.next();
        }
        // Pandoc reads an option after one line end only, also when a
        // comment line follows it (matrix `errors/optcomment-*`).
        if !grammar.spaces_only && grammar.options != ArgumentOptions::None {
            skip_option_gap(&mut tokens, 1);
        } else {
            while tokens.next_if(blank).is_some() {}
        }
        if grammar.options == ArgumentOptions::MultiCitation {
            for _ in 0..2 {
                if tokens
                    .next_if(|tok| tok.kind() == Kind::Other('('))
                    .is_none()
                {
                    break;
                }
                if !tokens
                    .by_ref()
                    .take(MAX_OPTION_TOKENS)
                    .any(|tok| tok.kind() == Kind::Other(')'))
                {
                    return Ok(());
                }
                while tokens.next_if(blank).is_some() {}
            }
        }
        let mut options = 0;
        if grammar.options != ArgumentOptions::None {
            if grammar.options == ArgumentOptions::Hyperref
                && tokens
                    .peek()
                    .is_some_and(|tok| tok.kind() == Kind::Other('['))
            {
                return Ok(());
            }
            while let Some(open) = tokens.next_if(|tok| tok.kind() == Kind::Other('[')) {
                options += 1;
                if grammar.options == ArgumentOptions::Graphics && options > 1 {
                    return Err(self.error_at(open, "unexpected ["));
                }
                let mut nesting = 0usize;
                let closed = tokens
                    .by_ref()
                    .take(MAX_OPTION_TOKENS)
                    .any(|tok| match tok.kind() {
                        Kind::Open => {
                            nesting += 1;
                            false
                        }
                        Kind::Close => {
                            nesting = nesting.saturating_sub(1);
                            false
                        }
                        Kind::Other(']') => nesting == 0,
                        _ => false,
                    });
                if !closed {
                    return Ok(());
                }
                if grammar.spaces_only {
                    skip_option_gap(&mut tokens, 1);
                } else {
                    while tokens.next_if(blank).is_some() {}
                }
            }
        }
        let Some(mut tok) = tokens.next() else {
            if let Some((call, origin)) = &self.expansion_call {
                return Err(self.macro_not_found(call, *origin, false));
            }
            return self.ends_inside("unexpected ()");
        };
        if tok.kind() == Kind::Par
            && (!grammar.spaces_only
                || (grammar.options == ArgumentOptions::Graphics && options > 0))
        {
            if !self.tok_text(tok).contains("\n\n") && tokens.next().is_none() {
                return self.ends_inside("unexpected ()");
            }
            if let Some((call, origin)) = &self.expansion_call {
                return Err(self.macro_not_found(call, *origin, true));
            }
            // Pandoc stops at the line after the first blank line.
            let (line, _) = self.tok_position(tok);
            return self.stop_at(line + 2, 1, "unexpected ()");
        }
        let is_name = |tok: &Tok| matches!(tok.kind(), Kind::Word | Kind::Symbol(_));
        match grammar.required {
            ArgumentRule::Group if tok.kind() == Kind::Open => return Ok(()),
            ArgumentRule::Name if is_name(tok) => return Ok(()),
            ArgumentRule::NameOrGroup if is_name(tok) => return Ok(()),
            ArgumentRule::NameOrGroup if tok.kind() == Kind::Open => {
                while tokens.next_if(blank).is_some() {}
                let Some(inner) = tokens.next() else {
                    return Ok(());
                };
                tok = inner;
                // A name with `@` is one name after `\makeatletter`.
                if tok.kind() == Kind::Symbol('@') {
                    return Ok(());
                }
                if is_name(tok) {
                    while tokens.next_if(blank).is_some() {}
                    let Some(after) = tokens.next() else {
                        return Ok(());
                    };
                    if matches!(after.kind(), Kind::Close | Kind::Other('@')) {
                        return Ok(());
                    }
                    tok = after;
                }
            }
            _ => {}
        }
        if self.expands(tok) || (matches!(tok.kind(), Kind::Par) && !grammar.spaces_only) {
            return Ok(());
        }
        if let Some((call, origin)) = &self.expansion_call {
            return Err(self.macro_not_found(call, *origin, false));
        }
        let tok_text = self.tok_text(tok);
        let mut shown = match tok.kind() {
            Kind::Newline | Kind::Par => Text::from("\n"),
            Kind::Comment => tok_text.trim_end_matches('\n').into(),
            _ => weavon_ast::Text::new(tok_text),
        };
        if tok.kind() == Kind::Word
            && let Some(space) = tokens.next().filter(|next| next.kind() == Kind::Space)
        {
            shown.push_str(self.tok_text(space));
        }
        Err(self.error_at(tok, &format!("unexpected {shown}")))
    }

    /// True when `tok` is a macro or a conditional that the parser expands.
    pub(super) fn expands(&self, tok: &Tok) -> bool {
        let Some(word) = self.tok_word(tok) else {
            return false;
        };
        let macros = self.extensions.contains(Extension::LatexMacros);
        if macros && !self.macros.is_empty() && self.macros.contains_key(word) {
            return true;
        }
        let bytes = word.as_bytes();
        if bytes.len() < 2 {
            return false;
        }
        match (bytes[0], bytes[1]) {
            (b'e', b'x') => word == "expandafter",
            (b'n', b'e') => macros && word == "newif",
            (b'i', b'f') => self.condition_value(word, macros).is_some(),
            _ => false,
        }
    }

    pub(super) fn expands_raw_token(&self, tok: &Tok) -> bool {
        match tok.kind() {
            Kind::Symbol(c) => {
                if self.macros.is_empty() {
                    return false;
                }
                let mut buf = [0u8; 4];
                self.macros.contains_key(c.encode_utf8(&mut buf))
            }
            Kind::Word => self.expands(tok) || self.tok_word(tok).is_some_and(is_stream_noop),
            _ => false,
        }
    }
}

/// What must come after a command, after its star and options.
#[derive(Debug, Clone, Copy, PartialEq)]
enum ArgumentRule {
    /// A `{...}` group.
    Group,
    /// A control sequence.
    Name,
    /// A control sequence, alone or in a group.
    NameOrGroup,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ArgumentOptions {
    None,
    Brackets,
    Hyperref,
    Graphics,
    MultiCitation,
}

#[derive(Clone, Copy)]
struct ArgumentGrammar {
    required: ArgumentRule,
    spaces_only: bool,
    pub(super) star: bool,
    pub(super) options: ArgumentOptions,
}

#[inline]
fn argument_grammar(name: &str) -> Option<ArgumentGrammar> {
    let bytes = name.as_bytes();
    let &b0 = bytes.first()?;
    if b0.is_ascii_uppercase() && !matches!(b0, b'A' | b'C' | b'D' | b'G' | b'P' | b'S' | b'T') {
        return None;
    }
    if bytes.last() == Some(&b'k') {
        return None;
    }
    use ArgumentOptions as Options;
    let group = ArgumentGrammar {
        required: ArgumentRule::Group,
        spaces_only: false,
        star: true,
        options: Options::Brackets,
    };
    let no_options = ArgumentGrammar {
        options: Options::None,
        ..group
    };
    Some(match name {
        "def" | "gdef" | "edef" | "xdef" | "let" => ArgumentGrammar {
            required: ArgumentRule::Name,
            star: false,
            ..no_options
        },
        "newcommand" | "renewcommand" | "providecommand" | "DeclareMathOperator" => {
            ArgumentGrammar {
                required: ArgumentRule::NameOrGroup,
                ..no_options
            }
        }
        "begin" => ArgumentGrammar {
            star: false,
            ..no_options
        },
        "includegraphics" => ArgumentGrammar {
            spaces_only: true,
            options: Options::Graphics,
            ..group
        },
        "hyperref" => ArgumentGrammar {
            options: Options::Hyperref,
            ..group
        },
        "label" | "ref" | "eqref" | "autoref" | "cref" | "Cref" | "url" | "href" | "nolinkurl"
        | "hyperlink" | "hypertarget" | "foreignquote" | "ensuremath" => ArgumentGrammar {
            spaces_only: true,
            ..no_options
        },
        "newenvironment" | "newtheorem" | "theoremstyle" | "gls" | "Gls" | "glspl" | "ac"
        | "graphicspath" | "addtocounter" => no_options,
        "vref" | "nocite" | "usepackage" | "footnote" | "footnotetext" | "documentclass"
        | "title" | "author" | "thanks" | "bibliography" | "addbibresource" | "input"
        | "include" | "textcolor" | "colorbox" | "SI" | "SIrange" | "SIlist" | "si" | "num"
        | "numlist" | "numrange" | "qty" | "ang" | "parbox" | "footcite" | "part" | "chapter"
        | "section" | "subsection" | "subsubsection" | "paragraph" | "subparagraph" => group,
        _ if multi_citation_mode(name).is_some() => ArgumentGrammar {
            options: Options::MultiCitation,
            ..group
        },
        _ if citation_mode(name).is_some() => group,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use weavon_ast::{Block, Inline};
    use weavon_core::{Context, Extension, ReaderOptions, Sources};

    #[test]
    fn short_newif_conditionals_expand_in_lookahead() {
        let mut options = ReaderOptions::default();
        options.extensions.enable(Extension::LatexMacros);
        let mut ctx = Context::pure();
        let doc = crate::read(
            &Sources::from_text(r"\newif\ifa\atrue\def\foo{X\xspace}\foo\ifa A\else B\fi"),
            &options,
            &mut ctx,
        )
        .expect("short \\newif with \\xspace should parse");
        assert_eq!(
            doc.blocks,
            vec![Block::Para(vec![
                Inline::Str("X".into()),
                Inline::Space,
                Inline::Str("A".into()),
            ])]
        );

        let mut ctx = Context::pure();
        let short_heading = crate::read(
            &Sources::from_text(r"\newif\ifa\atrue\section\ifa{Title}\else{Other}\fi"),
            &options,
            &mut ctx,
        )
        .expect("short \\newif before section argument should expand");
        let mut ctx = Context::pure();
        let long_heading = crate::read(
            &Sources::from_text(r"\newif\ifabc\abctrue\section\ifabc{Title}\else{Other}\fi"),
            &options,
            &mut ctx,
        )
        .expect("long \\newif before section argument should expand");
        assert_eq!(short_heading.blocks, long_heading.blocks);
    }
}

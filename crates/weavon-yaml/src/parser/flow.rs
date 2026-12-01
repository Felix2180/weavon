use super::{
    FlowKind, Parsed, Parser, Props, Raw, RawKind, Result, Scalar, Segment, Stop, Style,
    empty_scalar, empty_scalar_at, scalar_raw, shown,
};

pub(super) fn is_flow_indicator(c: char) -> bool {
    matches!(c, ',' | '[' | ']' | '{' | '}')
}

pub(super) fn key_kind_message(open: char) -> &'static str {
    if open == '[' {
        "expected a scalar key, but got a list"
    } else {
        "expected a scalar key, but got a mapping"
    }
}

impl Parser<'_, '_> {
    fn skip_flow_space(&mut self) {
        loop {
            match self.peek() {
                Some(' ' | '\t') => self.pos += 1,
                Some('\n') => {
                    self.pos += 1;
                    self.check_flow_line();
                }
                Some('#') if self.after_space() => self.skip_to_eol(),
                _ => return,
            }
        }
    }

    fn check_flow_line(&mut self) {
        if self.flow.violation.is_none() {
            self.flow.violation = self.flow_line_error().err();
        }
    }

    fn flow_line_error(&self) -> Result<()> {
        let n = self.rest().bytes().take_while(|b| *b == b' ').count();
        if n >= self.flow.indent {
            return Ok(());
        }
        let at = self.pos + n;
        match self.rest().as_bytes().get(n) {
            None | Some(b'\n' | b'#') => Ok(()),
            Some(b'\t') => Err(self.error(at, "tabs cannot be used for indentation")),
            Some(&c) => {
                let (kind, close) = match self.flow.kinds.last() {
                    Some(FlowKind::Sequence) => ("sequence", b']'),
                    Some(FlowKind::Mapping) | None => ("mapping", b'}'),
                };
                let message = if c == close {
                    format!(
                        "'{}' is indented too little to end the flow {kind}",
                        char::from(c)
                    )
                } else {
                    format!("the line is indented too little to continue the flow {kind}")
                };
                Err(self.error(at, message))
            }
        }
    }

    pub(super) fn flow_collection(&mut self, depth: usize) -> Result<RawKind> {
        self.check_depth(depth)?;
        let open = if self.peek() == Some('{') {
            FlowKind::Mapping
        } else {
            FlowKind::Sequence
        };
        self.flow.kinds.push(open);
        let kind = match open {
            FlowKind::Sequence => self.flow_sequence(depth),
            FlowKind::Mapping => self.flow_mapping(depth),
        };
        self.flow.kinds.pop();
        let kind = kind?;
        if self.flow.kinds.is_empty()
            && let Some(error) = self.flow.violation.take()
        {
            return Err(error);
        }
        Ok(kind)
    }

    /// Reads a node in a flow collection. `next` is the error text for a
    /// token that cannot follow the node.
    fn flow_value(&mut self, depth: usize, next: &'static str) -> Result<Raw> {
        let (parsed, props, _) = self.flow_parsed(depth, next, false)?;
        Ok(self.finish_node(parsed, props))
    }

    /// Reads a node in a flow collection. The flag is `true` when a line
    /// break separates the properties from the content: then the content
    /// cannot be an alias, and in a flow sequence it cannot be a key. `key` is
    /// `true` in the place of a key.
    fn flow_parsed(
        &mut self,
        depth: usize,
        next: &'static str,
        key: bool,
    ) -> Result<(Parsed, Props, bool)> {
        self.check_depth(depth)?;
        let mut props = self.properties(Some(next))?;
        let mut broken = false;
        loop {
            let end = self.pos;
            self.skip_flow_space();
            broken |= !props.is_empty() && self.source_has_break(end);
            if props.is_empty() || !matches!(self.peek(), Some('&' | '!')) {
                break;
            }
            let at = self.pos;
            if !props.add(self.properties(Some(next))?) {
                return Err(self.error(at, next));
            }
        }
        if broken && self.peek() == Some('*') {
            return Err(self.error(self.pos, next));
        }
        let start = self.pos;
        let parsed = match self.peek() {
            None | Some(',' | ']' | '}') => empty_scalar(start),
            Some('[' | '{') => Parsed::Node(self.flow_collection(depth)?, start),
            Some(quote @ ('"' | '\'')) => Parsed::Scalar(Scalar {
                text: self.quoted(quote, self.flow.indent)?,
                style: if quote == '"' {
                    Style::DoubleQuoted
                } else {
                    Style::SingleQuoted
                },
                pos: start,
            }),
            Some('*') => {
                let alias = self.alias()?;
                let after = self.rest().trim_start_matches([' ', '\t']);
                let separate_colon = key
                    && after.strip_prefix(':').is_some_and(|rest| {
                        matches!(
                            rest.chars().next(),
                            None | Some(' ' | '\t' | '\n' | ',' | ']' | '}')
                        )
                    });
                if self.slice(start, self.pos).ends_with(':')
                    && !separate_colon
                    && !matches!(
                        after.chars().next(),
                        None | Some('\n' | '#' | ',' | ']' | '}')
                    )
                {
                    return Err(self.alias_colon_error(self.pos));
                }
                Parsed::Node(alias, start)
            }
            Some(c @ ('@' | '`' | '%')) => {
                return Err(self.error(
                    start,
                    format!(
                        "unexpected {}, a plain scalar cannot start with it, quote the value",
                        shown(c)
                    ),
                ));
            }
            Some('#') => {
                return Err(self.error(start, "unexpected '#', a comment needs a space before it"));
            }
            Some('-')
                if self.at_dash_item()
                    || self
                        .peek_second()
                        .is_some_and(|c| matches!(c, ',' | ']' | '}')) =>
            {
                return Err(self.error(
                    start,
                    "unexpected '-', a list item cannot be inside a flow collection, quote '-' if it is a string",
                ));
            }
            Some(c @ ('|' | '>')) => {
                return Err(self.error(
                    start,
                    format!(
                        "unexpected {}, a block scalar cannot be inside a flow collection",
                        shown(c)
                    ),
                ));
            }
            Some('?') if !self.plain_indicator() => return Err(self.unexpected_here()),
            Some(_) => Parsed::Scalar(self.flow_plain()?),
        };
        Ok((parsed, props, broken))
    }

    fn flow_plain(&mut self) -> Result<Scalar> {
        let start = self.pos;
        let mut text = String::new();
        loop {
            let line_start = self.pos;
            let (end, stop) = self.scan_plain(true);
            text.push_str(self.slice(line_start, end));
            self.pos = end;
            if stop != Stop::Eol {
                break;
            }
            let line_end = self.pos;
            self.skip_spaces();
            if self.peek() != Some('\n') {
                self.pos = line_end;
                break;
            }
            let mut empty_lines = 0;
            while self.peek() == Some('\n') {
                self.pos += 1;
                self.check_flow_line();
                self.skip_spaces();
                if self.peek() == Some('\n') {
                    empty_lines += 1;
                }
            }
            match self.peek() {
                None | Some(',' | '[' | ']' | '{' | '}' | '#' | ':') => {
                    self.pos = line_end;
                    break;
                }
                _ => {}
            }
            if empty_lines == 0 {
                text.push(' ');
            } else {
                text.push_str(&"\n".repeat(empty_lines));
            }
        }
        Ok(Scalar {
            text,
            style: Style::Plain,
            pos: start,
        })
    }

    fn flow_sequence(&mut self, depth: usize) -> Result<RawKind> {
        let start = self.pos;
        self.bump();
        let mut items = Vec::new();
        loop {
            self.skip_flow_space();
            match self.peek() {
                None => return Err(self.error(start, "unterminated flow sequence")),
                Some(']') => {
                    self.bump();
                    return Ok(RawKind::Sequence(items));
                }
                Some(',') => {
                    return Err(self.error(
                        self.pos,
                        "unexpected ',', a flow collection cannot have an empty entry",
                    ));
                }
                _ => {}
            }
            self.path.push(Segment::Index(items.len()));
            let entry = self.pos;
            if self.peek() == Some('?') && self.peek_second().is_some_and(is_flow_indicator) {
                return Err(self.error(self.pos, "expected ',' or ']'"));
            }
            let explicit = self.peek() == Some('?') && !self.plain_indicator();
            if explicit {
                self.bump();
                self.skip_flow_space();
                if self.peek() == Some('?') && !self.plain_indicator() {
                    return Err(self.error(self.pos, "expected ',' or ']'"));
                }
            }
            let key_pos = self.pos;
            let (parsed, props, broken) = self.flow_parsed(depth + 1, SEQUENCE_NEXT, true)?;
            self.skip_flow_space();
            if broken && !explicit && self.peek() == Some(':') {
                return Err(self.error(self.pos, SEQUENCE_NEXT));
            }
            if matches!(parsed, Parsed::Node(RawKind::Alias { .. }, _)) {
                self.check_alias_colon(SEQUENCE_NEXT, SEQUENCE_NEXT)?;
            }
            let item = if explicit || self.peek() == Some(':') {
                let key = self.flow_key(parsed, props, key_pos)?;
                let colon = self.peek() == Some(':');
                if colon {
                    self.bump();
                }
                self.skip_flow_space();
                let value = if !colon || matches!(self.peek(), Some(',' | ']')) {
                    scalar_raw(empty_scalar_at(self.pos))
                } else {
                    self.path
                        .push(Segment::Key(key.text().unwrap_or_default().to_string()));
                    let value = self.flow_value(depth + 2, SEQUENCE_NEXT)?;
                    self.path.pop();
                    value
                };
                Raw {
                    pos: entry,
                    tag: None,
                    anchors: Vec::new(),
                    kind: RawKind::Mapping(vec![(key, value)]),
                }
            } else {
                self.finish_node(parsed, props)
            };
            self.path.pop();
            items.push(item);
            self.skip_flow_space();
            match self.peek() {
                Some(',') => {
                    self.bump();
                }
                Some(']') => {}
                None => return Err(self.error(start, "unterminated flow sequence")),
                Some(_) => return Err(self.error(self.pos, SEQUENCE_NEXT)),
            }
        }
    }

    /// After an alias key in a flow collection, a `:` before a space, a line
    /// break or a flow indicator separates the value. A collection cannot
    /// start right after that `:`, and another `:` is not a separator.
    fn check_alias_colon(&self, key_message: &str, next_message: &str) -> Result<()> {
        if self.peek() != Some(':') {
            return Ok(());
        }
        match self.peek_second() {
            None | Some(' ' | '\t' | '\n' | ',' | ']' | '}') => Ok(()),
            Some('[' | '{') => Err(self.error(self.pos + 1, next_message)),
            Some(_) => Err(self.error(self.pos, key_message)),
        }
    }

    fn flow_mapping(&mut self, depth: usize) -> Result<RawKind> {
        let start = self.pos;
        self.bump();
        let mut entries = Vec::new();
        loop {
            self.skip_flow_space();
            match self.peek() {
                None => return Err(self.error(start, "unterminated flow mapping")),
                Some('}') => {
                    self.bump();
                    return Ok(RawKind::Mapping(entries));
                }
                Some(',') => {
                    return Err(self.error(
                        self.pos,
                        "unexpected ',', a flow collection cannot have an empty entry",
                    ));
                }
                Some(open @ ('[' | '{')) => {
                    return Err(self.path_error(self.pos, key_kind_message(open)));
                }
                _ => {}
            }
            if self.peek() == Some('?') && self.peek_second().is_some_and(is_flow_indicator) {
                return Err(self.error(self.pos, "expected ',' or '}'"));
            }
            if self.peek() == Some('?') && !self.plain_indicator() {
                self.bump();
                self.skip_flow_space();
            }
            let key_pos = self.pos;
            let (parsed, props, _) =
                self.flow_parsed(depth + 1, "expected ':', ',' or '}'", true)?;
            let key = self.flow_key(parsed, props, key_pos)?;
            self.skip_flow_space();
            if !matches!(self.peek(), None | Some(':' | ',' | '}')) {
                return Err(self.error(self.pos, "expected ':', ',' or '}'"));
            }
            if matches!(key.kind, RawKind::Alias { .. }) {
                self.check_alias_colon("expected ':', ',' or '}'", MAPPING_NEXT)?;
            }
            let value = if self.peek() == Some(':') {
                self.bump();
                let plain = matches!(
                    key.kind,
                    RawKind::Scalar {
                        style: Style::Plain,
                        ..
                    }
                );
                if plain && !matches!(self.peek(), None | Some(' ' | '\t' | '\n' | ',' | '}')) {
                    return Err(self.error(self.pos, "expected ',' or '}'"));
                }
                self.skip_flow_space();
                if matches!(self.peek(), Some(',' | '}')) {
                    scalar_raw(empty_scalar_at(self.pos))
                } else {
                    self.path
                        .push(Segment::Key(key.text().unwrap_or_default().to_string()));
                    let value = self.flow_value(depth + 1, MAPPING_NEXT)?;
                    self.path.pop();
                    value
                }
            } else {
                scalar_raw(empty_scalar_at(self.pos))
            };
            entries.push((key, value));
            self.skip_flow_space();
            match self.peek() {
                Some(',') => {
                    self.bump();
                }
                Some('}') => {}
                None => return Err(self.error(start, "unterminated flow mapping")),
                Some(_) => return Err(self.error(self.pos, MAPPING_NEXT)),
            }
        }
    }

    /// Returns a key in a flow collection. A key must be a scalar.
    fn flow_key(&mut self, parsed: Parsed, props: Props, pos: usize) -> Result<Raw> {
        match parsed {
            Parsed::Scalar(_) | Parsed::Node(RawKind::Alias { .. }, _) => {
                Ok(self.finish_node(parsed, props))
            }
            Parsed::Node(RawKind::Sequence(_), _) => {
                Err(self.path_error(pos, key_kind_message('[')))
            }
            Parsed::Node(RawKind::Mapping(_), _) => {
                Err(self.path_error(pos, key_kind_message('{')))
            }
            Parsed::Node(..) | Parsed::Below(_) => {
                Err(self.path_error(pos, "expected a scalar key"))
            }
        }
    }
}

const SEQUENCE_NEXT: &str = "expected ',' or ']'";
const MAPPING_NEXT: &str = "expected ',' or '}'";

pub(super) fn starts_item(text: &str) -> bool {
    matches!(text.as_bytes(), [b'-'] | [b'-', b' ' | b'\t', ..])
}

/// The block collections that a line opens before a block scalar header, each
/// as its column and `true` for a sequence: one for each `- `, a mapping for
/// each `? ` or `: `, and a mapping for a key.
pub(super) fn opened_collections(line: &str) -> Vec<(usize, bool)> {
    let mut out = Vec::new();
    let mut at = line.bytes().take_while(|b| *b == b' ').count();
    while let Some([c @ (b'-' | b'?' | b':'), b' ' | b'\t', ..]) = line.as_bytes().get(at..) {
        out.push((at, *c == b'-'));
        at += 1 + line[at + 1..]
            .bytes()
            .take_while(|b| matches!(b, b' ' | b'\t'))
            .count();
    }
    let rest = &line[at..];
    if rest.split_whitespace().any(|t| !t.starts_with(['&', '!'])) {
        out.push((at, false));
    }
    out
}

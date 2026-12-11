use std::ops::ControlFlow;

use super::*;

impl<'a> CompactLexer<'a> {
    pub(super) fn tag_after_name(
        &mut self,
        mark: usize,
        name_span: TextSpan,
        tag_type: TagType,
        is_close: bool,
    ) {
        let bytes = self.input.as_bytes();
        let attr_start = self.attrs.len();
        if !is_close
            && tag_type == TagType::Normal
            && self.byte < bytes.len()
            && (BYTE_FLAGS[usize::from(bytes[self.byte])] & FLAG_WHITE) != 0
            && self.fast_quoted_attrs(attr_start)
        {
            let attr_range = AttrRange {
                start: attr_start as u32,
                len: (self.attrs.len() - attr_start) as u32,
            };
            self.push_token(CompactKind::Open, name_span, attr_range, mark);
            if tag_type == TagType::Script {
                self.script_body();
            }
            return;
        }
        let end = self.attr_states(tag_type, is_close);
        if is_close {
            self.push_token(CompactKind::Close, name_span, AttrRange::default(), mark);
            return;
        }
        let len = self.attrs.len() - attr_start;
        let attributes = AttrRange {
            start: u32::try_from(attr_start).unwrap_or(u32::MAX),
            len: u32::try_from(len).unwrap_or(u32::MAX),
        };
        match end {
            TagEnd::SelfClose => {
                self.push_token(CompactKind::Open, name_span, attributes, mark);
                self.push_token(CompactKind::Close, name_span, AttrRange::default(), mark);
            }
            TagEnd::Plain => {
                self.push_token(CompactKind::Open, name_span, attributes, mark);
                if tag_type == TagType::Script {
                    self.script_body();
                }
            }
            TagEnd::Eof => {
                self.push_token(CompactKind::Open, name_span, attributes, mark);
            }
        }
    }

    /// Fast path for normal open tags with standard double-quoted attributes
    /// (lowercase ASCII keys, values free of `&` / `"`).
    ///
    /// Returns `false`, with the lexer and the attributes as before, on any
    /// unusual syntax, so the caller falls back to the full state machine.
    #[inline(always)]
    fn fast_quoted_attrs(&mut self, attr_start: usize) -> bool {
        let bytes = self.input.as_bytes();
        let saved_byte = self.byte;
        let mut p = saved_byte;
        let mut fast_ok = false;
        loop {
            while p < bytes.len() && (BYTE_FLAGS[usize::from(bytes[p])] & FLAG_WHITE) != 0 {
                p += 1;
            }
            if p >= bytes.len() {
                break;
            }
            if bytes[p] == b'>' {
                p += 1;
                fast_ok = true;
                break;
            }
            let key_start = p;
            while p < bytes.len() && (BYTE_FLAGS[usize::from(bytes[p])] & FLAG_ATTR_KEY_FAST) != 0 {
                p += 1;
            }
            if p == key_start || p + 1 >= bytes.len() || bytes[p] != b'=' || bytes[p + 1] != b'"' {
                break;
            }
            let key_end = p;
            let val_start = p + 2;
            let val_end = find_two_bytes(bytes, val_start, b'"', b'&');
            if val_end >= bytes.len() || bytes[val_end] != b'"' {
                break;
            }
            let key_span = encode_span(key_start, key_end - key_start, false, &mut self.wide_spans);
            let val_span = encode_span(val_start, val_end - val_start, false, &mut self.wide_spans);
            self.attrs.push(CompactAttr {
                key: key_span,
                value: val_span,
            });
            p = val_end + 1;
            if p >= bytes.len() {
                break;
            }
            if bytes[p] == b'>' {
                p += 1;
                fast_ok = true;
                break;
            }
            if (BYTE_FLAGS[usize::from(bytes[p])] & FLAG_WHITE) == 0 {
                break;
            }
        }
        if fast_ok {
            self.byte = p;
            return true;
        }
        self.attrs.truncate(attr_start);
        self.byte = saved_byte;
        false
    }

    /// Runs the attribute state machine up to the end of the tag.
    #[inline(always)]
    fn attr_states(&mut self, tag_type: TagType, is_close: bool) -> TagEnd {
        let xml = tag_type == TagType::Xml;
        let normal = tag_type == TagType::Normal;
        // Flush any buffered text before attribute values may write into `self.arena`.
        self.flush_text();
        let att_name_mask = if xml {
            FLAG_ATT_NAME_END | FLAG_XML_Q
        } else {
            FLAG_ATT_NAME_END
        };
        let unquoted_mask = if xml {
            FLAG_UNQUOTED_END | FLAG_XML_Q
        } else {
            FLAG_UNQUOTED_END
        };
        let mut open_name = false;
        let mut cur_val = TextBuf::Empty;
        let mut has_val = false;
        let mut state = TagState::Name;
        let end = loop {
            if self.eof() {
                break TagEnd::Eof;
            }
            let b = self.head_byte();
            match state {
                TagState::Name => {
                    self.advance();
                    match b {
                        _ if (BYTE_FLAGS[usize::from(b)] & FLAG_WHITE) != 0 => {
                            state = TagState::BeforeAttName;
                        }
                        b'/' => state = TagState::SelfClosing,
                        b'>' => break TagEnd::Plain,
                        b'?' if xml => state = TagState::XmlClose,
                        _ => state = TagState::BeforeAttName,
                    }
                }
                TagState::XmlClose => {
                    if b == b'>' {
                        self.byte += 1;
                        break TagEnd::Plain;
                    }
                    state = TagState::BeforeAttName;
                }
                TagState::BeforeAttName => match b {
                    _ if (BYTE_FLAGS[usize::from(b)] & FLAG_WHITE) != 0 => self.skip_white(),
                    b'/' => {
                        self.byte += 1;
                        state = TagState::SelfClosing;
                    }
                    b'>' => {
                        self.byte += 1;
                        break TagEnd::Plain;
                    }
                    b'?' if xml => {
                        self.byte += 1;
                        state = TagState::XmlClose;
                    }
                    b'\'' | b'"' if !normal => state = TagState::BeforeAttValue,
                    _ => state = self.att_name(b, att_name_mask, is_close, &mut open_name),
                },
                TagState::AttName => {
                    self.advance();
                    match b {
                        _ if (BYTE_FLAGS[usize::from(b)] & FLAG_WHITE) != 0 => {
                            state = TagState::AfterAttName;
                        }
                        b'/' => state = TagState::SelfClosing,
                        b'=' => state = TagState::BeforeAttValue,
                        b'>' => break TagEnd::Plain,
                        b'?' if xml => state = TagState::XmlClose,
                        _ => state = TagState::AfterAttName,
                    }
                }
                TagState::AfterAttName => match b {
                    _ if (BYTE_FLAGS[usize::from(b)] & FLAG_WHITE) != 0 => self.skip_white(),
                    b'/' => {
                        self.byte += 1;
                        state = TagState::SelfClosing;
                    }
                    b'=' => {
                        self.byte += 1;
                        state = TagState::BeforeAttValue;
                    }
                    b'>' => {
                        self.byte += 1;
                        break TagEnd::Plain;
                    }
                    b'?' if xml => {
                        self.byte += 1;
                        state = TagState::XmlClose;
                    }
                    b'\'' | b'"' if !normal => {
                        if !is_close {
                            if open_name {
                                open_name = false;
                            } else {
                                self.attrs.push(CompactAttr {
                                    key: TextSpan::EMPTY,
                                    value: TextSpan::EMPTY,
                                });
                            }
                        }
                        state = TagState::BeforeAttValue;
                    }
                    _ => state = self.att_name(b, att_name_mask, is_close, &mut open_name),
                },
                TagState::BeforeAttValue => {
                    match self.before_att_value(b, xml, &mut cur_val, &mut has_val) {
                        ControlFlow::Continue(next) => state = next,
                        ControlFlow::Break(end) => break end,
                    }
                }
                TagState::AttValueQuoted(quote) if b != quote as u8 && b != b'&' => {
                    let start = self.byte;
                    self.scan_until_two(quote as u8, b'&');
                    cur_val.push_range(self.input, &mut self.arena, start..self.byte);
                }
                TagState::AttValueQuoted(quote) => {
                    let amp_start = self.byte;
                    self.advance();
                    if b == quote as u8 {
                        self.finish_attr(&mut cur_val, &mut has_val, &mut open_name, is_close);
                        state = TagState::AfterAttValueQuoted;
                    } else if b == b'&' {
                        let decoded = self.char_ref(Some(quote), amp_start);
                        cur_val.push_char_ref(self.input, &mut self.arena, decoded);
                    } else {
                        cur_val.push_range(self.input, &mut self.arena, amp_start..self.byte);
                    }
                }
                TagState::AttValueUnquoted if !is_unquoted_end_byte(b, xml) => {
                    let start = self.byte;
                    self.scan_until_mask(unquoted_mask);
                    cur_val.push_range(self.input, &mut self.arena, start..self.byte);
                }
                TagState::AttValueUnquoted => {
                    match self.att_value_unquoted(
                        b,
                        xml,
                        is_close,
                        &mut cur_val,
                        &mut has_val,
                        &mut open_name,
                    ) {
                        ControlFlow::Continue(next) => state = next,
                        ControlFlow::Break(end) => break end,
                    }
                }
                TagState::AfterAttValueQuoted => match b {
                    _ if (BYTE_FLAGS[usize::from(b)] & FLAG_WHITE) != 0 => {
                        self.skip_white();
                        state = TagState::BeforeAttName;
                    }
                    b'/' => {
                        self.byte += 1;
                        state = TagState::SelfClosing;
                    }
                    b'>' => {
                        self.byte += 1;
                        break TagEnd::Plain;
                    }
                    b'?' if xml => {
                        self.byte += 1;
                        state = TagState::XmlClose;
                    }
                    _ => state = TagState::BeforeAttName,
                },
                TagState::SelfClosing => {
                    if b == b'>' && !xml {
                        self.byte += 1;
                        break TagEnd::SelfClose;
                    }
                    state = TagState::BeforeAttName;
                }
            }
        };
        self.finish_attr(&mut cur_val, &mut has_val, &mut open_name, is_close);
        end
    }

    /// Reads an attribute name that starts with `b` and returns the next state.
    ///
    /// A `key="plain"` or `key='plain'` value with no `&` entity is read at once.
    #[inline(always)]
    fn att_name(
        &mut self,
        b: u8,
        att_name_mask: u8,
        is_close: bool,
        open_name: &mut bool,
    ) -> TagState {
        let bytes = self.input.as_bytes();
        let start = self.byte;
        let start_or = BYTE_FLAGS[usize::from(b)];
        self.advance();
        let att_or = self.scan_until_mask_or(att_name_mask, start_or);
        if (att_or & FLAG_NON_CANONICAL) != 0 {
            self.all_canonical = false;
        }
        let key_span = encode_span(start, self.byte - start, false, &mut self.wide_spans);
        if self.byte + 1 < bytes.len() && bytes[self.byte] == b'=' {
            let q = bytes[self.byte + 1];
            if q == b'"' || q == b'\'' {
                let val_start = self.byte + 2;
                let val_end = find_two_bytes(bytes, val_start, q, b'&');
                if val_end < bytes.len() && bytes[val_end] == q {
                    if !is_close {
                        let value = encode_span(
                            val_start,
                            val_end - val_start,
                            false,
                            &mut self.wide_spans,
                        );
                        self.attrs.push(CompactAttr {
                            key: key_span,
                            value,
                        });
                    }
                    *open_name = false;
                    self.byte = val_end + 1;
                    return TagState::AfterAttValueQuoted;
                }
            }
        }
        if !is_close {
            self.attrs.push(CompactAttr {
                key: key_span,
                value: TextSpan::EMPTY,
            });
            *open_name = true;
        }
        TagState::AttName
    }

    /// Starts an attribute value at `b`.
    #[inline(always)]
    fn before_att_value(
        &mut self,
        b: u8,
        xml: bool,
        cur_val: &mut TextBuf,
        has_val: &mut bool,
    ) -> ControlFlow<TagEnd, TagState> {
        match b {
            _ if (BYTE_FLAGS[usize::from(b)] & FLAG_WHITE) != 0 => {
                self.skip_white();
                ControlFlow::Continue(TagState::BeforeAttValue)
            }
            b'"' | b'\'' => {
                self.byte += 1;
                *cur_val = TextBuf::Empty;
                *has_val = true;
                ControlFlow::Continue(TagState::AttValueQuoted(char::from(b)))
            }
            b'&' => {
                *cur_val = TextBuf::Empty;
                *has_val = true;
                ControlFlow::Continue(TagState::AttValueUnquoted)
            }
            b'>' => {
                self.byte += 1;
                ControlFlow::Break(TagEnd::Plain)
            }
            b'?' if xml => {
                self.byte += 1;
                ControlFlow::Continue(TagState::XmlClose)
            }
            _ => {
                let start = self.byte;
                self.advance();
                *cur_val = TextBuf::Slice(start, self.byte);
                *has_val = true;
                ControlFlow::Continue(TagState::AttValueUnquoted)
            }
        }
    }

    /// Reads one byte that ends or escapes an unquoted attribute value.
    #[inline(always)]
    fn att_value_unquoted(
        &mut self,
        b: u8,
        xml: bool,
        is_close: bool,
        cur_val: &mut TextBuf,
        has_val: &mut bool,
        open_name: &mut bool,
    ) -> ControlFlow<TagEnd, TagState> {
        let amp_start = self.byte;
        self.advance();
        match b {
            _ if (BYTE_FLAGS[usize::from(b)] & FLAG_WHITE) != 0 => {
                self.finish_attr(cur_val, has_val, open_name, is_close);
                ControlFlow::Continue(TagState::BeforeAttName)
            }
            b'>' => {
                self.finish_attr(cur_val, has_val, open_name, is_close);
                ControlFlow::Break(TagEnd::Plain)
            }
            b'?' if xml => {
                self.finish_attr(cur_val, has_val, open_name, is_close);
                ControlFlow::Continue(TagState::XmlClose)
            }
            b'&' => {
                let decoded = self.char_ref(None, amp_start);
                cur_val.push_char_ref(self.input, &mut self.arena, decoded);
                ControlFlow::Continue(TagState::AttValueUnquoted)
            }
            _ => {
                cur_val.push_range(self.input, &mut self.arena, amp_start..self.byte);
                ControlFlow::Continue(TagState::AttValueUnquoted)
            }
        }
    }

    /// Stores the pending attribute value, if any, in the attribute list.
    #[inline(always)]
    fn finish_attr(
        &mut self,
        cur_val: &mut TextBuf,
        has_val: &mut bool,
        open_name: &mut bool,
        is_close: bool,
    ) {
        if *has_val {
            let val_span = cur_val.take_span(&self.arena, &mut self.wide_spans);
            if !is_close {
                if *open_name {
                    if let Some(last) = self.attrs.last_mut() {
                        last.value = val_span;
                    }
                } else {
                    self.attrs.push(CompactAttr {
                        key: TextSpan::EMPTY,
                        value: val_span,
                    });
                }
            }
            *open_name = false;
            *has_val = false;
        }
    }
}

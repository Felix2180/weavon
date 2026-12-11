//! The validator of block lists, blocks, tables and metadata.

use std::borrow::Cow;

use super::{
    BLOCK_PARA, BLOCK_PLAIN, CELL_FAST_P1, CELL_FAST_P2, CELL_FAST_P3, CELL_PLAIN_OPEN,
    ROW_FAST_OPEN, TAG_CONTENT, TAG_OPEN, Validator,
};
use crate::json::swar::{
    starts_with_6, starts_with_10, starts_with_13, starts_with_16, starts_with_17, starts_with_18,
};

impl<'a> Validator<'a> {
    pub(super) fn blocks(&mut self) -> bool {
        if !self.open(b'[') {
            return false;
        }
        if self.eat(b']') {
            self.depth -= 1;
            return true;
        }
        let can_fast = self.depth < self.limit;
        loop {
            let matched = if can_fast {
                let tail = &self.bytes[self.pos..];
                if starts_with_16(tail, BLOCK_PARA) {
                    self.pos += 16;
                    true
                } else if starts_with_17(tail, BLOCK_PLAIN) {
                    self.pos += 17;
                    true
                } else {
                    false
                }
            } else {
                false
            };
            if matched {
                self.depth += 1;
                if !self.inlines() || !self.close(b'}') {
                    return false;
                }
            } else if !self.block() {
                return false;
            }
            match self.bytes.get(self.pos) {
                Some(b',') => self.pos += 1,
                Some(b']') => {
                    self.pos += 1;
                    self.depth -= 1;
                    return true;
                }
                _ => return false,
            }
        }
    }

    fn block(&mut self) -> bool {
        let Some(tail) = self.bytes.get(self.pos..) else {
            return false;
        };
        if self.depth >= self.limit || !starts_with_6(tail, TAG_OPEN) {
            return false;
        }
        let rest = &tail[6..];
        match rest.first().copied() {
            Some(b'H')
                if rest.len() >= 12
                    && starts_with_6(rest, b"Header")
                    && starts_with_6(&rest[6..], TAG_CONTENT) =>
            {
                self.pos += 18;
                self.depth += 1;
                let ok = self.open(b'[')
                    && self.skip_canonical_int()
                    && self.eat(b',')
                    && self.attr()
                    && self.eat(b',')
                    && self.inlines()
                    && self.close(b']');
                return ok && self.close(b'}');
            }
            Some(b'B') if starts_with_16(rest, br#"BulletList","c":"#) => {
                self.pos += 22;
                self.depth += 1;
                return self.list(Self::blocks) && self.close(b'}');
            }
            Some(b'D')
                if rest.len() >= 9
                    && &rest[..3] == b"Div"
                    && starts_with_6(&rest[3..], TAG_CONTENT) =>
            {
                self.pos += 15;
                self.depth += 1;
                return self.attr_blocks() && self.close(b'}');
            }
            Some(b'T')
                if rest.len() >= 11
                    && &rest[..5] == b"Table"
                    && starts_with_6(&rest[5..], TAG_CONTENT) =>
            {
                self.pos += 17;
                self.depth += 1;
                return self.table() && self.close(b'}');
            }
            Some(b'C')
                if rest.len() >= 15
                    && starts_with_10(rest, br#"CodeBlock""#)
                    && starts_with_6(&rest[9..], TAG_CONTENT) =>
            {
                self.pos += 21;
                self.depth += 1;
                return self.attr_text() && self.close(b'}');
            }
            _ => {}
        }
        let Some((name, content)) = self.read_tag() else {
            return false;
        };
        if !content {
            return name == b"HorizontalRule";
        }
        let ok = match name {
            b"Plain" | b"Para" => self.inlines(),
            b"LineBlock" => self.list(Self::inlines),
            b"CodeBlock" => self.attr_text(),
            b"RawBlock" => self.pair(),
            b"BlockQuote" => self.blocks(),
            b"OrderedList" => {
                self.open(b'[')
                    && self.list_attributes()
                    && self.eat(b',')
                    && self.list(Self::blocks)
                    && self.close(b']')
            }
            b"BulletList" => self.list(Self::blocks),
            b"DefinitionList" => self.list(Self::definition),
            b"Header" => {
                self.open(b'[')
                    && self.skip_canonical_int()
                    && self.eat(b',')
                    && self.attr()
                    && self.eat(b',')
                    && self.inlines()
                    && self.close(b']')
            }
            b"Table" => self.table(),
            b"Figure" => {
                self.open(b'[')
                    && self.attr()
                    && self.eat(b',')
                    && self.caption()
                    && self.eat(b',')
                    && self.blocks()
                    && self.close(b']')
            }
            b"Div" => self.attr_blocks(),
            _ => false,
        };
        ok && self.close(b'}')
    }

    fn definition(&mut self) -> bool {
        self.open(b'[')
            && self.inlines()
            && self.eat(b',')
            && self.list(Self::blocks)
            && self.close(b']')
    }

    fn list_attributes(&mut self) -> bool {
        self.open(b'[')
            && self.skip_canonical_int()
            && self.eat(b',')
            && matches!(
                self.bare_tag(),
                Some(
                    b"DefaultStyle"
                        | b"Example"
                        | b"Decimal"
                        | b"LowerRoman"
                        | b"UpperRoman"
                        | b"LowerAlpha"
                        | b"UpperAlpha"
                )
            )
            && self.eat(b',')
            && matches!(
                self.bare_tag(),
                Some(b"DefaultDelim" | b"Period" | b"OneParen" | b"TwoParens")
            )
            && self.close(b']')
    }

    fn caption(&mut self) -> bool {
        self.open(b'[')
            && (self.eat_bytes(b"null") || self.inlines())
            && self.eat(b',')
            && self.blocks()
            && self.close(b']')
    }

    fn alignment(&mut self) -> bool {
        let Some(tail) = self.bytes.get(self.pos..) else {
            return false;
        };
        if self.depth >= self.limit {
            return false;
        }
        if starts_with_16(tail, br#"{"t":"AlignDefau"#) && tail.get(16..20) == Some(b"lt\"}") {
            self.pos += 20;
            return true;
        }
        if starts_with_17(tail, br#"{"t":"AlignLeft"}"#) {
            self.pos += 17;
            return true;
        }
        if starts_with_18(tail, br#"{"t":"AlignRight"}"#) {
            self.pos += 18;
            return true;
        }
        if starts_with_16(tail, br#"{"t":"AlignCente"#) && tail.get(16..19) == Some(b"r\"}") {
            self.pos += 19;
            return true;
        }
        false
    }

    fn col_spec(&mut self) -> bool {
        if !self.open(b'[') || !self.alignment() || !self.eat(b',') {
            return false;
        }
        let width_ok = if let Some(tail) = self.bytes.get(self.pos..)
            && self.depth < self.limit
            && starts_with_16(tail, br#"{"t":"ColWidthDe"#)
            && tail.get(16..23) == Some(b"fault\"}")
        {
            self.pos += 23;
            true
        } else if let Some(tail) = self.bytes.get(self.pos..)
            && self.depth < self.limit
            && starts_with_16(tail, br#"{"t":"ColWidth","#)
            && tail.get(16..20) == Some(b"\"c\":")
        {
            self.pos += 20;
            self.depth += 1;
            self.skip_canonical_double() && self.close(b'}')
        } else {
            false
        };
        width_ok && self.close(b']')
    }

    fn table(&mut self) -> bool {
        self.open(b'[')
            && self.attr()
            && self.eat(b',')
            && self.caption()
            && self.eat(b',')
            && self.list(Self::col_spec)
            && self.eat(b',')
            && self.attr_rows()
            && self.eat(b',')
            && self.list(Self::table_body)
            && self.eat(b',')
            && self.attr_rows()
            && self.close(b']')
    }

    fn attr_rows(&mut self) -> bool {
        self.open(b'[') && self.attr() && self.eat(b',') && self.list(Self::row) && self.close(b']')
    }

    fn table_body(&mut self) -> bool {
        self.open(b'[')
            && self.attr()
            && self.eat(b',')
            && self.skip_canonical_int()
            && self.eat(b',')
            && self.list(Self::row)
            && self.eat(b',')
            && self.list(Self::row)
            && self.close(b']')
    }

    fn row(&mut self) -> bool {
        if self.depth + 3 <= self.limit
            && self
                .bytes
                .get(self.pos..)
                .is_some_and(|tail| starts_with_13(tail, ROW_FAST_OPEN))
        {
            self.pos += 13;
            self.depth += 2;
            if self.eat(b']') {
                self.depth -= 1;
                return self.close(b']');
            }
            loop {
                if !self.cell() {
                    return false;
                }
                match self.bytes.get(self.pos) {
                    Some(b',') => self.pos += 1,
                    Some(b']') => {
                        self.pos += 1;
                        self.depth -= 1;
                        return self.close(b']');
                    }
                    _ => return false,
                }
            }
        }
        self.open(b'[')
            && self.attr()
            && self.eat(b',')
            && self.list(Self::cell)
            && self.close(b']')
    }

    fn cell(&mut self) -> bool {
        if self.depth + 3 <= self.limit
            && let Some(tail) = self.bytes.get(self.pos..)
            && starts_with_16(tail, CELL_FAST_P1)
            && starts_with_16(&tail[16..], CELL_FAST_P2)
            && starts_with_6(&tail[31..], CELL_FAST_P3)
        {
            self.pos += 37;
            self.depth += 1;
            if self.depth + 2 <= self.limit
                && let Some(btail) = self.bytes.get(self.pos..)
                && starts_with_18(btail, CELL_PLAIN_OPEN)
            {
                self.pos += 18;
                self.depth += 2;
                if !self.inlines() {
                    return false;
                }
                if self.bytes.get(self.pos..self.pos + 3) == Some(b"}]]") {
                    self.pos += 3;
                    self.depth -= 3;
                    return true;
                }
                if !self.close(b'}') {
                    return false;
                }
                loop {
                    match self.bytes.get(self.pos) {
                        Some(b',') => {
                            self.pos += 1;
                            if !self.block() {
                                return false;
                            }
                        }
                        Some(b']') => {
                            self.pos += 1;
                            self.depth -= 1;
                            return self.close(b']');
                        }
                        _ => return false,
                    }
                }
            }
            return self.blocks() && self.close(b']');
        }
        self.open(b'[')
            && self.attr()
            && self.eat(b',')
            && self.alignment()
            && self.eat(b',')
            && self.skip_canonical_int()
            && self.eat(b',')
            && self.skip_canonical_int()
            && self.eat(b',')
            && self.blocks()
            && self.close(b']')
    }

    fn meta_value(&mut self) -> bool {
        let Some((name, true)) = self.read_tag() else {
            return false;
        };
        let ok = match name {
            b"MetaMap" => self.meta_map(),
            b"MetaList" => self.list(Self::meta_value),
            b"MetaBool" => self.eat_bytes(b"true") || self.eat_bytes(b"false"),
            b"MetaString" => self.skip_canonical_string(),
            b"MetaInlines" => self.inlines(),
            b"MetaBlocks" => self.blocks(),
            _ => false,
        };
        ok && self.close(b'}')
    }

    pub(super) fn meta_map(&mut self) -> bool {
        if !self.open(b'{') {
            return false;
        }
        if self.eat(b'}') {
            self.depth -= 1;
            return true;
        }
        let mut prev_key: Option<Cow<'a, str>> = None;
        loop {
            let Some(key) = self.read_canonical_key() else {
                return false;
            };
            if let Some(prev) = &prev_key
                && *prev >= key
            {
                return false;
            }
            prev_key = Some(key);
            if !self.eat(b':') || !self.meta_value() {
                return false;
            }
            match self.bytes.get(self.pos) {
                Some(b',') => self.pos += 1,
                Some(b'}') => {
                    self.pos += 1;
                    self.depth -= 1;
                    return true;
                }
                _ => return false,
            }
        }
    }
}

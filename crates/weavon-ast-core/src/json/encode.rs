//! The encoder from the document model to JSON text, with the bytes of `aeson`.

use std::collections::BTreeMap;

use super::haskell::show_double;
use crate::{
    API_VERSION, Alignment, Attr, Block, Caption, Cell, Citation, CitationMode, ColSpec, ColWidth,
    Format, Inline, ListAttributes, ListNumberDelim, ListNumberStyle, MathType, Meta, MetaValue,
    Pandoc, QuoteType, Row, Table, TableBody, TableFoot, TableHead, Target, Text,
};

/// A type that the encoder can write as JSON bytes (always valid UTF-8).
pub trait Encode {
    /// Appends the JSON bytes of the value.
    fn encode(&self, out: &mut Vec<u8>);
}

/// Appends a JSON string literal to a `String`. Only `"`, `\` and control characters get escapes.
pub fn write_string(out: &mut String, text: &str) {
    out.push('"');
    if !super::swar::has_special(text.as_bytes()) {
        out.push_str(text);
    } else {
        write_escaped_str_slow(out, text);
    }
    out.push('"');
}

/// Appends the escaped text straight to `out`, so that a long string has no
/// second copy.
#[cold]
#[inline(never)]
fn write_escaped_str_slow(out: &mut String, text: &str) {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let bytes = text.as_bytes();
    let mut start = 0;
    let mut next = super::swar::find_special(bytes, 0);
    while let Some(index) = next {
        // A special byte is ASCII, so each cut is at a character boundary.
        out.push_str(text.get(start..index).unwrap_or_default());
        let byte = bytes[index];
        match byte {
            b'"' => out.push_str("\\\""),
            b'\\' => out.push_str("\\\\"),
            b'\n' => out.push_str("\\n"),
            b'\r' => out.push_str("\\r"),
            b'\t' => out.push_str("\\t"),
            _ => {
                out.push_str("\\u00");
                out.push(char::from(HEX[usize::from(byte >> 4)]));
                out.push(char::from(HEX[usize::from(byte & 0xf)]));
            }
        }
        start = index + 1;
        next = super::swar::find_special(bytes, start);
    }
    out.push_str(text.get(start..).unwrap_or_default());
}

/// Appends a JSON string literal to a byte buffer.
#[inline(always)]
fn write_string_bytes(out: &mut Vec<u8>, text: &str) {
    out.push(b'"');
    write_escaped_bytes(out, text);
    out.push(b'"');
}

/// Appends the escaped characters of a JSON string literal, without the
/// quotes. Each escape belongs to one ASCII byte, so the text of two parts
/// is the text of the whole.
#[inline(always)]
fn write_escaped_bytes(out: &mut Vec<u8>, text: &str) {
    let bytes = text.as_bytes();
    if !super::swar::has_special(bytes) {
        out.extend_from_slice(bytes);
        return;
    }
    write_escaped_bytes_slow(out, text);
}

#[cold]
#[inline(never)]
fn write_escaped_bytes_slow(out: &mut Vec<u8>, text: &str) {
    let bytes = text.as_bytes();
    let Some(mut index) = super::swar::find_special(bytes, 0) else {
        out.extend_from_slice(bytes);
        return;
    };
    let mut start = 0;
    loop {
        let byte = bytes[index];
        let escape: &[u8] = match byte {
            b'"' => b"\\\"",
            b'\\' => b"\\\\",
            b'\n' => b"\\n",
            b'\r' => b"\\r",
            b'\t' => b"\\t",
            _ => b"",
        };
        out.extend_from_slice(&bytes[start..index]);
        if escape.is_empty() {
            const HEX: &[u8; 16] = b"0123456789abcdef";
            out.extend_from_slice(&[
                b'\\',
                b'u',
                b'0',
                b'0',
                HEX[usize::from(byte >> 4)],
                HEX[usize::from(byte & 0xf)],
            ]);
        } else {
            out.extend_from_slice(escape);
        }
        start = index + 1;
        match super::swar::find_special(bytes, start) {
            Some(next) => index = next,
            None => break,
        }
    }
    out.extend_from_slice(&bytes[start..]);
}

impl Encode for Text {
    fn encode(&self, out: &mut Vec<u8>) {
        write_string_bytes(out, self);
    }
}

impl Encode for i64 {
    fn encode(&self, out: &mut Vec<u8>) {
        if (0..=9).contains(self) {
            out.push(b'0' + *self as u8);
            return;
        }
        let mut buffer = [0u8; 20];
        let mut at = buffer.len();
        let mut rest = self.unsigned_abs();
        loop {
            at -= 1;
            buffer[at] = b'0' + (rest % 10) as u8;
            rest /= 10;
            if rest == 0 {
                break;
            }
        }
        if *self < 0 {
            out.push(b'-');
        }
        out.extend_from_slice(&buffer[at..]);
    }
}

impl Encode for f64 {
    fn encode(&self, out: &mut Vec<u8>) {
        if self.is_nan() {
            out.extend_from_slice(b"null");
        } else if self.is_infinite() {
            out.extend_from_slice(if *self > 0.0 {
                b"\"+inf\""
            } else {
                b"\"-inf\""
            });
        } else {
            out.extend_from_slice(show_double(*self).as_bytes());
        }
    }
}

impl Encode for bool {
    fn encode(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(if *self { b"true" } else { b"false" });
    }
}

impl<T: Encode> Encode for Vec<T> {
    fn encode(&self, out: &mut Vec<u8>) {
        self.as_slice().encode(out);
    }
}

impl<T: Encode> Encode for [T] {
    fn encode(&self, out: &mut Vec<u8>) {
        out.push(b'[');
        for (index, item) in self.iter().enumerate() {
            if index > 0 {
                out.push(b',');
            }
            item.encode(out);
        }
        out.push(b']');
    }
}

impl<T: Encode> Encode for Option<T> {
    fn encode(&self, out: &mut Vec<u8>) {
        match self {
            Some(value) => value.encode(out),
            None => out.extend_from_slice(b"null"),
        }
    }
}

impl<A: Encode, B: Encode> Encode for (A, B) {
    fn encode(&self, out: &mut Vec<u8>) {
        out.push(b'[');
        self.0.encode(out);
        out.push(b',');
        self.1.encode(out);
        out.push(b']');
    }
}

/// Appends the items of an array, separated by commas.
macro_rules! array {
    ($out:expr, $first:expr $(, $rest:expr)* $(,)?) => {{
        $out.push(b'[');
        $first.encode($out);
        $( $out.push(b','); $rest.encode($out); )*
        $out.push(b']');
    }};
}

/// Appends `{"t":"TAG"` and, when there is content, `,"c":` and the content.
#[inline]
fn open_tag(out: &mut Vec<u8>, tag: &str) {
    out.extend_from_slice(b"{\"t\":\"");
    out.extend_from_slice(tag.as_bytes());
    out.push(b'"');
}

#[inline]
fn tag_only(out: &mut Vec<u8>, tag: &str) {
    open_tag(out, tag);
    out.push(b'}');
}

#[inline]
fn tag_with<T: Encode + ?Sized>(out: &mut Vec<u8>, tag: &str, content: &T) {
    open_tag(out, tag);
    out.extend_from_slice(b",\"c\":");
    content.encode(out);
    out.push(b'}');
}

impl Encode for Attr {
    #[inline]
    fn encode(&self, out: &mut Vec<u8>) {
        if self.is_empty() {
            out.extend_from_slice(b"[\"\",[],[]]");
            return;
        }
        out.push(b'[');
        self.id.encode(out);
        out.push(b',');
        self.classes.encode(out);
        out.push(b',');
        out.push(b'[');
        for (index, (key, value)) in self.attributes.iter().enumerate() {
            if index > 0 {
                out.push(b',');
            }
            out.push(b'[');
            write_string_bytes(out, key);
            out.push(b',');
            write_string_bytes(out, value);
            out.push(b']');
        }
        out.extend_from_slice(b"]]");
    }
}

impl Encode for Target {
    fn encode(&self, out: &mut Vec<u8>) {
        array!(out, self.url, self.title);
    }
}

impl Encode for Format {
    fn encode(&self, out: &mut Vec<u8>) {
        write_string_bytes(out, &self.0);
    }
}

impl Encode for ListAttributes {
    fn encode(&self, out: &mut Vec<u8>) {
        array!(out, self.start, self.style, self.delim);
    }
}

/// Implements `Encode` for an enumeration that `aeson` writes as `{"t": NAME}`.
macro_rules! encode_enum {
    ($type:ident { $($variant:ident),+ $(,)? }) => {
        impl Encode for $type {
            #[inline]
            fn encode(&self, out: &mut Vec<u8>) {
                out.extend_from_slice(match self {
                    $($type::$variant => concat!("{\"t\":\"", stringify!($variant), "\"}").as_bytes(),)+
                });
            }
        }
    };
}

encode_enum!(ListNumberStyle {
    DefaultStyle,
    Example,
    Decimal,
    LowerRoman,
    UpperRoman,
    LowerAlpha,
    UpperAlpha
});
encode_enum!(ListNumberDelim {
    DefaultDelim,
    Period,
    OneParen,
    TwoParens
});
encode_enum!(QuoteType {
    SingleQuote,
    DoubleQuote
});
encode_enum!(MathType {
    DisplayMath,
    InlineMath
});
encode_enum!(CitationMode {
    AuthorInText,
    SuppressAuthor,
    NormalCitation
});
encode_enum!(Alignment {
    AlignLeft,
    AlignRight,
    AlignCenter,
    AlignDefault
});

impl Encode for ColWidth {
    #[inline]
    fn encode(&self, out: &mut Vec<u8>) {
        match self {
            ColWidth::ColWidth(width) => {
                out.extend_from_slice(b"{\"t\":\"ColWidth\",\"c\":");
                width.encode(out);
                out.push(b'}');
            }
            ColWidth::ColWidthDefault => out.extend_from_slice(b"{\"t\":\"ColWidthDefault\"}"),
        }
    }
}

impl Encode for ColSpec {
    fn encode(&self, out: &mut Vec<u8>) {
        array!(out, self.align, self.width);
    }
}

/// One step of the encoder for the types that can nest without a limit.
///
/// The encoder keeps the open steps in a vector instead of on the call
/// stack, so a deep tree that a caller builds cannot overflow the stack.
#[derive(Clone, Copy)]
enum Task<'a> {
    Lit(&'static [u8]),
    /// A single JSON string literal, chunked in [`STRING_PART`] steps when long.
    Str(&'a str),
    /// The escaped characters of a long string from a byte index, in parts
    /// of at most [`STRING_PART`] bytes, so that the streaming encoder can
    /// write each part before the next one.
    StrPart(&'a str, usize),
    Attr(&'a Attr),
    Target(&'a Target),
    PrefixedTarget(&'a Target),
    StrList(&'a [Text]),
    StrListFrom(&'a [Text], usize),
    KeyValues(&'a [(Text, Text)]),
    KeyValuesFrom(&'a [(Text, Text)], usize),
    KeyValue(&'a (Text, Text)),
    Leaf(&'a dyn Encode),
    Block(&'a Block),
    Inline(&'a Inline),
    Meta(&'a MetaValue),
    Blocks(&'a [Block]),
    Inlines(&'a [Inline]),
    /// The items of a list of blocks from an index, after the first item.
    BlocksFrom(&'a [Block], usize),
    /// The items of a list of inlines from an index, after the first item.
    InlinesFrom(&'a [Inline], usize),
    BlockLists(&'a [Vec<Block>]),
    BlockListsFrom(&'a [Vec<Block>], usize),
    InlineLists(&'a [Vec<Inline>]),
    Metas(&'a [MetaValue]),
    MetaMap(&'a BTreeMap<Text, MetaValue>),
    Citation(&'a Citation),
    Citations(&'a [Citation]),
    Definitions(&'a [(Vec<Inline>, Vec<Vec<Block>>)]),
    Definition(&'a (Vec<Inline>, Vec<Vec<Block>>)),
    Table(&'a Table),
    ColSpecs(&'a [ColSpec]),
    ColSpecsFrom(&'a [ColSpec], usize),
    Caption(&'a Caption),
    Head(&'a TableHead),
    Bodies(&'a [TableBody]),
    Body(&'a TableBody),
    Foot(&'a TableFoot),
    Rows(&'a [Row]),
    RowsFrom(&'a [Row], usize),
    Row(&'a Row),
    Cells(&'a [Cell]),
    CellsFrom(&'a [Cell], usize),
    Cell(&'a Cell),
}

/// Maximum direct call-stack recursion depth before falling back to the heap `Task` stack.
const DIRECT_DEPTH: usize = 4;

/// Pushes the steps of a JSON array or a constructor: `items` separated by
/// commas, then `close`. The caller writes the opening text.
fn push_seq<'a>(stack: &mut Vec<Task<'a>>, close: &'static [u8], items: &[Task<'a>]) {
    stack.push(Task::Lit(close));
    for (index, item) in items.iter().enumerate().rev() {
        stack.push(*item);
        if index > 0 {
            stack.push(Task::Lit(b","));
        }
    }
}

/// Pushes the steps of a JSON array with one step for each item.
fn push_list<'a, T>(
    stack: &mut Vec<Task<'a>>,
    out: &mut Vec<u8>,
    items: &'a [T],
    task: fn(&'a T) -> Task<'a>,
) {
    out.push(b'[');
    stack.push(Task::Lit(b"]"));
    for (index, item) in items.iter().enumerate().rev() {
        stack.push(task(item));
        if index > 0 {
            stack.push(Task::Lit(b","));
        }
    }
}

/// Writes `{"t":"TAG","c":[` and pushes the fields and the end `]}`.
fn constructor<'a>(stack: &mut Vec<Task<'a>>, out: &mut Vec<u8>, tag: &str, fields: &[Task<'a>]) {
    open_tag(out, tag);
    out.extend_from_slice(b",\"c\":[");
    push_seq(stack, b"]}", fields);
}

/// Writes `{"t":"TAG","c":` and pushes the content and the end `}`.
fn with_content<'a>(stack: &mut Vec<Task<'a>>, out: &mut Vec<u8>, tag: &str, content: Task<'a>) {
    open_tag(out, tag);
    out.extend_from_slice(b",\"c\":");
    stack.push(Task::Lit(b"}"));
    stack.push(content);
}

/// The largest part of a long string in one step: 8 KiB of text gives at
/// most 48 KiB of JSON text, also when each byte needs `\u00XX`.
const STRING_PART: usize = 8 << 10;

/// Writes the string literal `text`, then `close`. A string longer than
/// [`STRING_PART`] goes in parts on the stack. Returns `true` when the
/// steps of the string are on the stack.
fn text_then<'a>(
    stack: &mut Vec<Task<'a>>,
    out: &mut Vec<u8>,
    text: &'a str,
    close: &'static [u8],
) -> bool {
    if text.len() <= STRING_PART {
        write_string_bytes(out, text);
        out.extend_from_slice(close);
        return false;
    }
    out.push(b'"');
    stack.push(Task::Lit(close));
    stack.push(Task::Lit(b"\""));
    stack.push(Task::StrPart(text, 0));
    true
}

/// Returns `true` when `attr` holds long text or many entries so the streaming
/// encoder writes it incrementally instead of buffering the whole `Attr` in one
/// step.
#[inline]
fn attr_has_long_text(attr: &Attr) -> bool {
    if attr.is_empty() {
        return false;
    }
    if attr.classes.len().saturating_add(attr.attributes.len()) > 64 {
        return true;
    }
    let mut total = attr.id.len();
    if total > STRING_PART {
        return true;
    }
    for class in &attr.classes {
        total = total.saturating_add(class.len());
        if total > STRING_PART {
            return true;
        }
    }
    for (key, value) in &attr.attributes {
        total = total.saturating_add(key.len()).saturating_add(value.len());
        if total > STRING_PART {
            return true;
        }
    }
    false
}

/// Runs the encoder from one step until no step is left.
fn run(first: Task<'_>, out: &mut Vec<u8>) {
    let mut stack = vec![first];
    while let Some(task) = stack.pop() {
        step(task, &mut stack, out, usize::MAX, false);
    }
}

fn step<'a>(
    task: Task<'a>,
    stack: &mut Vec<Task<'a>>,
    out: &mut Vec<u8>,
    flush_limit: usize,
    legacy_1_22: bool,
) {
    use Task as T;
    match task {
        T::Lit(text) => out.extend_from_slice(text),
        T::Str(text) => {
            text_then(stack, out, text, b"");
        }
        T::StrPart(text, from) => {
            let mut end = from.saturating_add(STRING_PART).min(text.len());
            while !text.is_char_boundary(end) {
                end -= 1;
            }
            write_escaped_bytes(out, text.get(from..end).unwrap_or_default());
            if end < text.len() {
                stack.push(T::StrPart(text, end));
            }
        }
        T::Attr(attr) => {
            if !attr_has_long_text(attr) {
                attr.encode(out);
            } else {
                out.push(b'[');
                push_seq(
                    stack,
                    b"]",
                    &[
                        T::Str(&attr.id),
                        T::StrList(&attr.classes),
                        T::KeyValues(&attr.attributes),
                    ],
                );
            }
        }
        T::Target(target) => {
            if target.url.len() <= STRING_PART && target.title.len() <= STRING_PART {
                target.encode(out);
            } else {
                out.push(b'[');
                push_seq(stack, b"]", &[T::Str(&target.url), T::Str(&target.title)]);
            }
        }
        T::PrefixedTarget(target) => {
            out.push(b'[');
            write_string_bytes(out, &target.url);
            out.extend_from_slice(b",\"fig:");
            write_escaped_bytes(out, &target.title);
            out.extend_from_slice(b"\"]");
        }
        T::StrList(items) => {
            out.push(b'[');
            stack.push(T::Lit(b"]"));
            if !items.is_empty() {
                stack.push(T::StrListFrom(items, 0));
            }
        }
        T::StrListFrom(items, index) => {
            for (offset, item) in items.iter().enumerate().skip(index) {
                if offset > 0 {
                    out.push(b',');
                }
                if text_then(stack, out, item.as_str(), b"") {
                    if offset + 1 < items.len() {
                        // Emit remaining items after the chunked string completes.
                        // Insert below the string tasks that `text_then` pushed.
                        let split = stack.len().saturating_sub(3);
                        stack.insert(split, T::StrListFrom(items, offset + 1));
                    }
                    return;
                }
                if out.len() >= flush_limit && offset + 1 < items.len() {
                    stack.push(T::StrListFrom(items, offset + 1));
                    return;
                }
            }
        }
        T::KeyValues(items) => {
            out.push(b'[');
            stack.push(T::Lit(b"]"));
            if !items.is_empty() {
                stack.push(T::KeyValuesFrom(items, 0));
            }
        }
        T::KeyValuesFrom(items, index) => {
            for (offset, kv) in items.iter().enumerate().skip(index) {
                if offset > 0 {
                    out.push(b',');
                }
                if kv.0.len() <= STRING_PART && kv.1.len() <= STRING_PART {
                    out.push(b'[');
                    write_string_bytes(out, kv.0.as_str());
                    out.push(b',');
                    write_string_bytes(out, kv.1.as_str());
                    out.push(b']');
                } else {
                    if offset + 1 < items.len() {
                        stack.push(T::KeyValuesFrom(items, offset + 1));
                    }
                    stack.push(T::KeyValue(kv));
                    return;
                }
                if out.len() >= flush_limit && offset + 1 < items.len() {
                    stack.push(T::KeyValuesFrom(items, offset + 1));
                    return;
                }
            }
        }
        T::KeyValue(kv) => {
            out.push(b'[');
            push_seq(stack, b"]", &[T::Str(&kv.0), T::Str(&kv.1)]);
        }
        T::Leaf(value) => value.encode(out),
        T::Block(block) => block_step(block, stack, out, flush_limit, legacy_1_22),
        T::Inline(inline) => inline_step(inline, stack, out, flush_limit),
        T::Meta(meta) => match meta {
            MetaValue::MetaMap(map) => with_content(stack, out, "MetaMap", T::MetaMap(map)),
            MetaValue::MetaList(items) => with_content(stack, out, "MetaList", T::Metas(items)),
            MetaValue::MetaBool(flag) => tag_with(out, "MetaBool", flag),
            MetaValue::MetaString(text) => {
                open_tag(out, "MetaString");
                out.extend_from_slice(b",\"c\":");
                text_then(stack, out, text, b"}");
            }
            MetaValue::MetaInlines(inlines) => {
                with_content(stack, out, "MetaInlines", T::Inlines(inlines))
            }
            MetaValue::MetaBlocks(blocks) => {
                with_content(stack, out, "MetaBlocks", T::Blocks(blocks))
            }
        },
        T::Blocks(items) => {
            out.push(b'[');
            let base = stack.len();
            blocks_from(items, 0, stack, out, flush_limit, 0, legacy_1_22);
            if stack.len() == base {
                out.push(b']');
            } else {
                stack.insert(base, T::Lit(b"]"));
            }
        }
        T::Inlines(items) => {
            out.push(b'[');
            let base = stack.len();
            inlines_from(items, 0, stack, out, flush_limit, 0);
            if stack.len() == base {
                out.push(b']');
            } else {
                stack.insert(base, T::Lit(b"]"));
            }
        }
        T::BlocksFrom(items, index) => {
            blocks_from(items, index, stack, out, flush_limit, 0, legacy_1_22);
        }
        T::InlinesFrom(items, index) => inlines_from(items, index, stack, out, flush_limit, 0),
        T::BlockLists(items) => {
            out.push(b'[');
            let base = stack.len();
            block_lists_from(items, 0, stack, out, flush_limit, 0, legacy_1_22);
            if stack.len() == base {
                out.push(b']');
            } else {
                stack.insert(base, T::Lit(b"]"));
            }
        }
        T::BlockListsFrom(items, index) => {
            block_lists_from(items, index, stack, out, flush_limit, 0, legacy_1_22);
        }
        T::InlineLists(items) => push_list(stack, out, items, |item| T::Inlines(item)),
        T::Metas(items) => push_list(stack, out, items, T::Meta),
        T::Citations(items) => push_list(stack, out, items, T::Citation),
        T::Rows(rows) => {
            out.push(b'[');
            let base = stack.len();
            rows_from(rows, 0, stack, out, flush_limit);
            if stack.len() == base {
                out.push(b']');
            } else {
                stack.insert(base, T::Lit(b"]"));
            }
        }
        T::RowsFrom(rows, index) => rows_from(rows, index, stack, out, flush_limit),
        T::Row(row) => {
            out.push(b'[');
            push_seq(stack, b"]", &[T::Attr(&row.attr), T::Cells(&row.cells)]);
        }
        T::Cells(cells) => {
            out.push(b'[');
            let base = stack.len();
            cells_from(cells, 0, stack, out, flush_limit);
            if stack.len() == base {
                out.push(b']');
            } else {
                stack.insert(base, T::Lit(b"]"));
            }
        }
        T::CellsFrom(cells, index) => cells_from(cells, index, stack, out, flush_limit),
        T::Cell(cell) => {
            if (flush_limit == usize::MAX || cell.attr.is_empty())
                && !attr_has_long_text(&cell.attr)
            {
                out.push(b'[');
                cell.attr.encode(out);
                out.push(b',');
                cell.align.encode(out);
                out.push(b',');
                cell.row_span.encode(out);
                out.push(b',');
                cell.col_span.encode(out);
                out.extend_from_slice(b",[");
                if cell.content.is_empty() {
                    out.extend_from_slice(b"]]");
                } else if let [block @ (Block::Plain(inlines) | Block::Para(inlines))] =
                    cell.content.as_slice()
                {
                    out.extend_from_slice(if matches!(block, Block::Plain(_)) {
                        b"{\"t\":\"Plain\",\"c\":["
                    } else {
                        b"{\"t\":\"Para\",\"c\":["
                    });
                    if let Some(next) = inlines_fast(inlines, 0, out, flush_limit) {
                        stack.push(Task::Lit(b"]}]]"));
                        stack.push(Task::InlinesFrom(inlines, next));
                    } else {
                        out.extend_from_slice(b"]}]]");
                    }
                } else {
                    stack.push(Task::Lit(b"]]"));
                    stack.push(Task::BlocksFrom(&cell.content, 0));
                }
            } else {
                out.push(b'[');
                push_seq(
                    stack,
                    b"]",
                    &[
                        T::Attr(&cell.attr),
                        T::Leaf(&cell.align),
                        T::Leaf(&cell.row_span),
                        T::Leaf(&cell.col_span),
                        T::Blocks(&cell.content),
                    ],
                );
            }
        }
        T::MetaMap(map) => {
            out.push(b'{');
            stack.push(T::Lit(b"}"));
            let len = map.len();
            for (index, (key, value)) in map.iter().rev().enumerate() {
                stack.push(T::Meta(value));
                stack.push(T::Lit(b":"));
                stack.push(T::Str(key));
                if index + 1 < len {
                    stack.push(T::Lit(b","));
                }
            }
        }
        T::Citation(citation) => {
            out.extend_from_slice(b"{\"citationId\":");
            stack.push(T::Lit(b"}"));
            stack.push(T::Leaf(&citation.hash));
            stack.push(T::Lit(b",\"citationHash\":"));
            stack.push(T::Leaf(&citation.note_num));
            stack.push(T::Lit(b",\"citationNoteNum\":"));
            stack.push(T::Leaf(&citation.mode));
            stack.push(T::Lit(b",\"citationMode\":"));
            stack.push(T::Inlines(&citation.suffix));
            stack.push(T::Lit(b",\"citationSuffix\":"));
            stack.push(T::Inlines(&citation.prefix));
            stack.push(T::Lit(b",\"citationPrefix\":"));
            stack.push(T::Str(&citation.id));
        }
        T::Definitions(items) => push_list(stack, out, items, T::Definition),
        T::Definition((term, definitions)) => {
            out.push(b'[');
            push_seq(stack, b"]", &[T::Inlines(term), T::BlockLists(definitions)]);
        }
        T::Table(table) => {
            out.push(b'[');
            push_seq(
                stack,
                b"]",
                &[
                    T::Attr(&table.attr),
                    T::Caption(&table.caption),
                    T::ColSpecs(&table.col_specs),
                    T::Head(&table.head),
                    T::Bodies(&table.bodies),
                    T::Foot(&table.foot),
                ],
            );
        }
        T::ColSpecs(specs) => {
            out.push(b'[');
            stack.push(T::Lit(b"]"));
            if !specs.is_empty() {
                stack.push(T::ColSpecsFrom(specs, 0));
            }
        }
        T::ColSpecsFrom(specs, index) => {
            for (offset, spec) in specs.iter().enumerate().skip(index) {
                if offset > 0 {
                    out.push(b',');
                }
                spec.encode(out);
                if out.len() >= flush_limit && offset + 1 < specs.len() {
                    stack.push(T::ColSpecsFrom(specs, offset + 1));
                    return;
                }
            }
        }
        T::Caption(caption) => {
            out.push(b'[');
            let short = match &caption.short {
                Some(inlines) => T::Inlines(inlines),
                None => T::Lit(b"null"),
            };
            push_seq(stack, b"]", &[short, T::Blocks(&caption.long)]);
        }
        T::Head(head) => {
            out.push(b'[');
            push_seq(stack, b"]", &[T::Attr(&head.attr), T::Rows(&head.rows)]);
        }
        T::Foot(foot) => {
            out.push(b'[');
            push_seq(stack, b"]", &[T::Attr(&foot.attr), T::Rows(&foot.rows)]);
        }
        T::Bodies(bodies) => push_list(stack, out, bodies, T::Body),
        T::Body(body) => {
            out.push(b'[');
            push_seq(
                stack,
                b"]",
                &[
                    T::Attr(&body.attr),
                    T::Leaf(&body.row_head_columns),
                    T::Rows(&body.head),
                    T::Rows(&body.body),
                ],
            );
        }
    }
}

/// Writes a constructor with two fields that cannot nest. Only a long
/// string ([`text_then`]) puts steps on the stack.
fn leaf_pair<'a>(
    stack: &mut Vec<Task<'a>>,
    out: &mut Vec<u8>,
    tag: &str,
    first: &dyn Encode,
    text: &'a str,
) {
    open_tag(out, tag);
    out.extend_from_slice(b",\"c\":[");
    first.encode(out);
    out.push(b',');
    text_then(stack, out, text, b"]}");
}

/// Fast-encodes simple leaf inlines (`Str`, `Space`, `SoftBreak`, `LineBreak`,
/// and short empty-attr `Code`) starting at `offset` directly into `out`.
///
/// Returns `None` when the entire slice was written, or `Some(offset)` at the
/// first item that requires stack handling or flushing.
fn inlines_fast(
    items: &[Inline],
    mut offset: usize,
    out: &mut Vec<u8>,
    flush_limit: usize,
) -> Option<usize> {
    let len = items.len();
    if offset >= len {
        return None;
    }
    if flush_limit == usize::MAX {
        out.reserve((len - offset).saturating_mul(24));
    }
    while offset < len {
        let sep = offset > 0;
        match &items[offset] {
            Inline::Str(text) if text.len() <= STRING_PART => {
                if sep {
                    out.extend_from_slice(b",{\"t\":\"Str\",\"c\":\"");
                } else {
                    out.extend_from_slice(b"{\"t\":\"Str\",\"c\":\"");
                }
                write_escaped_bytes(out, text);
                match items.get(offset + 1) {
                    Some(Inline::Space) => {
                        out.extend_from_slice(b"\"},{\"t\":\"Space\"}");
                        offset += 2;
                    }
                    Some(Inline::SoftBreak) => {
                        out.extend_from_slice(b"\"},{\"t\":\"SoftBreak\"}");
                        offset += 2;
                    }
                    _ => {
                        out.extend_from_slice(b"\"}");
                        offset += 1;
                    }
                }
            }
            Inline::Space => {
                if sep {
                    out.extend_from_slice(b",{\"t\":\"Space\"}");
                } else {
                    out.extend_from_slice(b"{\"t\":\"Space\"}");
                }
                offset += 1;
            }
            Inline::SoftBreak => {
                if sep {
                    out.extend_from_slice(b",{\"t\":\"SoftBreak\"}");
                } else {
                    out.extend_from_slice(b"{\"t\":\"SoftBreak\"}");
                }
                offset += 1;
            }
            Inline::LineBreak => {
                if sep {
                    out.extend_from_slice(b",{\"t\":\"LineBreak\"}");
                } else {
                    out.extend_from_slice(b"{\"t\":\"LineBreak\"}");
                }
                offset += 1;
            }
            Inline::Code(b) if b.0.is_empty() && b.1.len() <= STRING_PART => {
                if sep {
                    out.extend_from_slice(b",{\"t\":\"Code\",\"c\":[[\"\",[],[]],\"");
                } else {
                    out.extend_from_slice(b"{\"t\":\"Code\",\"c\":[[\"\",[],[]],\"");
                }
                write_escaped_bytes(out, &b.1);
                out.extend_from_slice(b"\"]}");
                offset += 1;
            }
            _ => return Some(offset),
        }
        if out.len() >= flush_limit && offset < len {
            return Some(offset);
        }
    }
    None
}

/// Writes the items of an inline list from `offset`. Uses bounded direct
/// recursion for common wrappers (`Emph`, `Strong`, `Link`, `Span`, etc.) and
/// falls back to the explicit `stack` at `DIRECT_DEPTH` or when `out` reaches
/// `flush_limit`.
fn inlines_from<'a>(
    items: &'a [Inline],
    mut offset: usize,
    stack: &mut Vec<Task<'a>>,
    out: &mut Vec<u8>,
    flush_limit: usize,
    depth: usize,
) {
    let start_offset = offset;
    while let Some(next) = inlines_fast(items, offset, out, flush_limit) {
        offset = next;
        if out.len() >= flush_limit && offset > start_offset {
            stack.push(Task::InlinesFrom(items, offset));
            return;
        }
        let item = &items[offset];
        if offset > 0 {
            out.push(b',');
        }
        if depth < DIRECT_DEPTH {
            match item {
                Inline::Emph(children)
                | Inline::Strong(children)
                | Inline::Underline(children)
                | Inline::Strikeout(children)
                | Inline::Superscript(children)
                | Inline::Subscript(children)
                | Inline::SmallCaps(children) => {
                    let prefix: &[u8] = match item {
                        Inline::Emph(_) => b"{\"t\":\"Emph\",\"c\":[",
                        Inline::Strong(_) => b"{\"t\":\"Strong\",\"c\":[",
                        Inline::Underline(_) => b"{\"t\":\"Underline\",\"c\":[",
                        Inline::Strikeout(_) => b"{\"t\":\"Strikeout\",\"c\":[",
                        Inline::Superscript(_) => b"{\"t\":\"Superscript\",\"c\":[",
                        Inline::Subscript(_) => b"{\"t\":\"Subscript\",\"c\":[",
                        Inline::SmallCaps(_) => b"{\"t\":\"SmallCaps\",\"c\":[",
                        _ => unreachable!(),
                    };
                    out.extend_from_slice(prefix);
                    let base = stack.len();
                    inlines_from(children, 0, stack, out, flush_limit, depth + 1);
                    if stack.len() == base {
                        out.extend_from_slice(b"]}");
                        offset += 1;
                        if out.len() >= flush_limit && offset < items.len() {
                            stack.push(Task::InlinesFrom(items, offset));
                            return;
                        }
                        continue;
                    }
                    if offset + 1 < items.len() {
                        stack.splice(
                            base..base,
                            [Task::InlinesFrom(items, offset + 1), Task::Lit(b"]}")],
                        );
                    } else {
                        stack.insert(base, Task::Lit(b"]}"));
                    }
                    return;
                }
                Inline::Quoted(kind, children) => {
                    out.extend_from_slice(match kind {
                        QuoteType::SingleQuote => {
                            b"{\"t\":\"Quoted\",\"c\":[{\"t\":\"SingleQuote\"},["
                        }
                        QuoteType::DoubleQuote => {
                            b"{\"t\":\"Quoted\",\"c\":[{\"t\":\"DoubleQuote\"},["
                        }
                    });
                    let base = stack.len();
                    inlines_from(children, 0, stack, out, flush_limit, depth + 1);
                    if stack.len() == base {
                        out.extend_from_slice(b"]]}");
                        offset += 1;
                        if out.len() >= flush_limit && offset < items.len() {
                            stack.push(Task::InlinesFrom(items, offset));
                            return;
                        }
                        continue;
                    }
                    if offset + 1 < items.len() {
                        stack.splice(
                            base..base,
                            [Task::InlinesFrom(items, offset + 1), Task::Lit(b"]]}")],
                        );
                    } else {
                        stack.insert(base, Task::Lit(b"]]}"));
                    }
                    return;
                }
                Inline::Link(b) | Inline::Image(b)
                    if flush_limit == usize::MAX
                        && !attr_has_long_text(&b.0)
                        && b.2.url.len() <= STRING_PART
                        && b.2.title.len() <= STRING_PART =>
                {
                    out.extend_from_slice(if matches!(item, Inline::Link(_)) {
                        b"{\"t\":\"Link\",\"c\":["
                    } else {
                        b"{\"t\":\"Image\",\"c\":["
                    });
                    b.0.encode(out);
                    out.extend_from_slice(b",[");
                    let base = stack.len();
                    inlines_from(&b.1, 0, stack, out, flush_limit, depth + 1);
                    if stack.len() == base {
                        out.extend_from_slice(b"],");
                        b.2.encode(out);
                        out.extend_from_slice(b"]}");
                        offset += 1;
                        if out.len() >= flush_limit && offset < items.len() {
                            stack.push(Task::InlinesFrom(items, offset));
                            return;
                        }
                        continue;
                    }
                    if offset + 1 < items.len() {
                        stack.splice(
                            base..base,
                            [
                                Task::InlinesFrom(items, offset + 1),
                                Task::Lit(b"]}"),
                                Task::Target(&b.2),
                                Task::Lit(b"],"),
                            ],
                        );
                    } else {
                        stack.splice(
                            base..base,
                            [Task::Lit(b"]}"), Task::Target(&b.2), Task::Lit(b"],")],
                        );
                    }
                    return;
                }
                Inline::Span(b)
                    if (flush_limit == usize::MAX || b.0.is_empty())
                        && !attr_has_long_text(&b.0) =>
                {
                    out.extend_from_slice(b"{\"t\":\"Span\",\"c\":[");
                    b.0.encode(out);
                    out.extend_from_slice(b",[");
                    let base = stack.len();
                    inlines_from(&b.1, 0, stack, out, flush_limit, depth + 1);
                    if stack.len() == base {
                        out.extend_from_slice(b"]]}");
                        offset += 1;
                        if out.len() >= flush_limit && offset < items.len() {
                            stack.push(Task::InlinesFrom(items, offset));
                            return;
                        }
                        continue;
                    }
                    if offset + 1 < items.len() {
                        stack.splice(
                            base..base,
                            [Task::InlinesFrom(items, offset + 1), Task::Lit(b"]]}")],
                        );
                    } else {
                        stack.insert(base, Task::Lit(b"]]}"));
                    }
                    return;
                }
                Inline::Math(kind, text) if text.len() <= STRING_PART => {
                    out.extend_from_slice(match kind {
                        MathType::InlineMath => b"{\"t\":\"Math\",\"c\":[{\"t\":\"InlineMath\"},\"",
                        MathType::DisplayMath => {
                            b"{\"t\":\"Math\",\"c\":[{\"t\":\"DisplayMath\"},\""
                        }
                    });
                    write_escaped_bytes(out, text);
                    out.extend_from_slice(b"\"]}");
                    offset += 1;
                    if out.len() >= flush_limit && offset < items.len() {
                        stack.push(Task::InlinesFrom(items, offset));
                        return;
                    }
                    continue;
                }
                Inline::RawInline(b)
                    if b.0.0.len() <= STRING_PART
                        && b.1.len() <= STRING_PART
                        && (flush_limit == usize::MAX
                            || b.0.0.len().saturating_add(b.1.len()) <= STRING_PART) =>
                {
                    out.extend_from_slice(b"{\"t\":\"RawInline\",\"c\":[");
                    write_string_bytes(out, &b.0.0);
                    out.push(b',');
                    write_string_bytes(out, &b.1);
                    out.extend_from_slice(b"]}");
                    offset += 1;
                    if out.len() >= flush_limit && offset < items.len() {
                        stack.push(Task::InlinesFrom(items, offset));
                        return;
                    }
                    continue;
                }
                Inline::Cite(b)
                    if flush_limit == usize::MAX
                        && b.0.iter().all(|c| {
                            c.id.len() <= STRING_PART && c.prefix.is_empty() && c.suffix.is_empty()
                        }) =>
                {
                    out.extend_from_slice(b"{\"t\":\"Cite\",\"c\":[[");
                    for (ci, cit) in b.0.iter().enumerate() {
                        if ci > 0 {
                            out.push(b',');
                        }
                        out.extend_from_slice(b"{\"citationId\":");
                        write_string_bytes(out, &cit.id);
                        out.extend_from_slice(
                            b",\"citationPrefix\":[],\"citationSuffix\":[],\"citationMode\":",
                        );
                        cit.mode.encode(out);
                        out.extend_from_slice(b",\"citationNoteNum\":");
                        cit.note_num.encode(out);
                        out.extend_from_slice(b",\"citationHash\":");
                        cit.hash.encode(out);
                        out.push(b'}');
                    }
                    out.extend_from_slice(b"],[");
                    let base = stack.len();
                    inlines_from(&b.1, 0, stack, out, flush_limit, depth + 1);
                    if stack.len() == base {
                        out.extend_from_slice(b"]]}");
                        offset += 1;
                        if out.len() >= flush_limit && offset < items.len() {
                            stack.push(Task::InlinesFrom(items, offset));
                            return;
                        }
                        continue;
                    }
                    if offset + 1 < items.len() {
                        stack.splice(
                            base..base,
                            [Task::InlinesFrom(items, offset + 1), Task::Lit(b"]]}")],
                        );
                    } else {
                        stack.insert(base, Task::Lit(b"]]}"));
                    }
                    return;
                }
                Inline::Note(blocks) if depth <= 1 => {
                    if let [block @ (Block::Para(xs) | Block::Plain(xs))] = blocks.as_slice() {
                        out.extend_from_slice(if matches!(block, Block::Para(_)) {
                            b"{\"t\":\"Note\",\"c\":[{\"t\":\"Para\",\"c\":["
                        } else {
                            b"{\"t\":\"Note\",\"c\":[{\"t\":\"Plain\",\"c\":["
                        });
                        if let Some(next) = inlines_fast(xs, 0, out, flush_limit) {
                            if offset + 1 < items.len() {
                                stack.push(Task::InlinesFrom(items, offset + 1));
                            }
                            stack.push(Task::Lit(b"]}]}"));
                            stack.push(Task::InlinesFrom(xs, next));
                            return;
                        }
                        out.extend_from_slice(b"]}]}");
                        offset += 1;
                        if out.len() >= flush_limit && offset < items.len() {
                            stack.push(Task::InlinesFrom(items, offset));
                            return;
                        }
                        continue;
                    }
                }
                _ => {}
            }
        }
        let leaf = match item {
            Inline::Str(text) | Inline::Math(_, text) => text.len() <= STRING_PART,
            Inline::Code(b) => {
                (flush_limit == usize::MAX || b.0.is_empty())
                    && !attr_has_long_text(&b.0)
                    && b.1.len() <= STRING_PART
            }
            Inline::RawInline(b) => {
                b.0.0.len() <= STRING_PART
                    && b.1.len() <= STRING_PART
                    && (flush_limit == usize::MAX
                        || b.0.0.len().saturating_add(b.1.len()) <= STRING_PART)
            }
            _ => false,
        };
        if !leaf && offset + 1 < items.len() {
            stack.push(Task::InlinesFrom(items, offset + 1));
        }
        inline_step(item, stack, out, flush_limit);
        if !leaf {
            return;
        }
        offset += 1;
        if out.len() >= flush_limit && offset < items.len() {
            stack.push(Task::InlinesFrom(items, offset));
            return;
        }
    }
}

fn cells_from<'a>(
    cells: &'a [Cell],
    index: usize,
    stack: &mut Vec<Task<'a>>,
    out: &mut Vec<u8>,
    flush_limit: usize,
) {
    for (offset, cell) in cells.iter().enumerate().skip(index) {
        if offset > 0 {
            out.push(b',');
        }
        if (flush_limit != usize::MAX && !cell.attr.is_empty()) || attr_has_long_text(&cell.attr) {
            if offset + 1 < cells.len() {
                stack.push(Task::CellsFrom(cells, offset + 1));
            }
            stack.push(Task::Cell(cell));
            return;
        }
        if cell.attr.is_empty()
            && cell.align == Alignment::AlignDefault
            && cell.row_span == 1
            && cell.col_span == 1
        {
            out.extend_from_slice(b"[[\"\",[],[]],{\"t\":\"AlignDefault\"},1,1,[");
        } else {
            out.push(b'[');
            cell.attr.encode(out);
            out.push(b',');
            cell.align.encode(out);
            out.push(b',');
            cell.row_span.encode(out);
            out.push(b',');
            cell.col_span.encode(out);
            out.extend_from_slice(b",[");
        }
        if cell.content.is_empty() {
            out.extend_from_slice(b"]]");
            if out.len() >= flush_limit && offset + 1 < cells.len() {
                stack.push(Task::CellsFrom(cells, offset + 1));
                return;
            }
            continue;
        }
        if let [block @ (Block::Plain(inlines) | Block::Para(inlines))] = cell.content.as_slice() {
            out.extend_from_slice(if matches!(block, Block::Plain(_)) {
                b"{\"t\":\"Plain\",\"c\":["
            } else {
                b"{\"t\":\"Para\",\"c\":["
            });
            if let Some(next) = inlines_fast(inlines, 0, out, flush_limit) {
                if offset + 1 < cells.len() {
                    stack.push(Task::CellsFrom(cells, offset + 1));
                }
                stack.push(Task::Lit(b"]}]]"));
                stack.push(Task::InlinesFrom(inlines, next));
                return;
            }
            out.extend_from_slice(b"]}]]");
            if out.len() >= flush_limit && offset + 1 < cells.len() {
                stack.push(Task::CellsFrom(cells, offset + 1));
                return;
            }
            continue;
        }
        if offset + 1 < cells.len() {
            stack.push(Task::CellsFrom(cells, offset + 1));
        }
        stack.push(Task::Lit(b"]]"));
        stack.push(Task::BlocksFrom(&cell.content, 0));
        return;
    }
}

fn rows_from<'a>(
    rows: &'a [Row],
    index: usize,
    stack: &mut Vec<Task<'a>>,
    out: &mut Vec<u8>,
    flush_limit: usize,
) {
    for (offset, row) in rows.iter().enumerate().skip(index) {
        if offset > 0 {
            out.push(b',');
        }
        if (flush_limit != usize::MAX && !row.attr.is_empty()) || attr_has_long_text(&row.attr) {
            if offset + 1 < rows.len() {
                stack.push(Task::RowsFrom(rows, offset + 1));
            }
            stack.push(Task::Row(row));
            return;
        }
        if row.attr.is_empty() {
            out.extend_from_slice(b"[[\"\",[],[]],[");
        } else {
            out.push(b'[');
            row.attr.encode(out);
            out.extend_from_slice(b",[");
        }
        let base = stack.len();
        cells_from(&row.cells, 0, stack, out, flush_limit);
        if stack.len() == base {
            out.extend_from_slice(b"]]");
            if out.len() >= flush_limit && offset + 1 < rows.len() {
                stack.push(Task::RowsFrom(rows, offset + 1));
                return;
            }
        } else {
            if offset + 1 < rows.len() {
                stack.splice(
                    base..base,
                    [Task::RowsFrom(rows, offset + 1), Task::Lit(b"]]")],
                );
            } else {
                stack.insert(base, Task::Lit(b"]]"));
            }
            return;
        }
    }
}

fn block_lists_from<'a>(
    items: &'a [Vec<Block>],
    index: usize,
    stack: &mut Vec<Task<'a>>,
    out: &mut Vec<u8>,
    flush_limit: usize,
    depth: usize,
    legacy_1_22: bool,
) {
    for (offset, blocks) in items.iter().enumerate().skip(index) {
        if offset > 0 {
            out.push(b',');
        }
        out.push(b'[');
        let base = stack.len();
        blocks_from(blocks, 0, stack, out, flush_limit, depth + 1, legacy_1_22);
        if stack.len() == base {
            out.push(b']');
            if out.len() >= flush_limit && offset + 1 < items.len() {
                stack.push(Task::BlockListsFrom(items, offset + 1));
                return;
            }
        } else {
            if offset + 1 < items.len() {
                stack.splice(
                    base..base,
                    [Task::BlockListsFrom(items, offset + 1), Task::Lit(b"]")],
                );
            } else {
                stack.insert(base, Task::Lit(b"]"));
            }
            return;
        }
    }
}

fn blocks_from<'a>(
    items: &'a [Block],
    index: usize,
    stack: &mut Vec<Task<'a>>,
    out: &mut Vec<u8>,
    flush_limit: usize,
    depth: usize,
    legacy_1_22: bool,
) {
    for (offset, item) in items.iter().enumerate().skip(index) {
        let sep = offset > 0;
        match item {
            Block::Para(inlines) | Block::Plain(inlines) => {
                if sep {
                    out.push(b',');
                }
                if matches!(item, Block::Para(_)) {
                    out.extend_from_slice(b"{\"t\":\"Para\",\"c\":[");
                } else {
                    out.extend_from_slice(b"{\"t\":\"Plain\",\"c\":[");
                }
                if depth < DIRECT_DEPTH {
                    let base = stack.len();
                    inlines_from(inlines, 0, stack, out, flush_limit, depth + 1);
                    if stack.len() == base {
                        out.extend_from_slice(b"]}");
                        if out.len() >= flush_limit && offset + 1 < items.len() {
                            stack.push(Task::BlocksFrom(items, offset + 1));
                            return;
                        }
                        continue;
                    }
                    if offset + 1 < items.len() {
                        stack.splice(
                            base..base,
                            [Task::BlocksFrom(items, offset + 1), Task::Lit(b"]}")],
                        );
                    } else {
                        stack.insert(base, Task::Lit(b"]}"));
                    }
                    return;
                }
                if let Some(next) = inlines_fast(inlines, 0, out, flush_limit) {
                    if offset + 1 < items.len() {
                        stack.push(Task::BlocksFrom(items, offset + 1));
                    }
                    stack.push(Task::Lit(b"]}"));
                    stack.push(Task::InlinesFrom(inlines, next));
                    return;
                }
                out.extend_from_slice(b"]}");
                if out.len() >= flush_limit && offset + 1 < items.len() {
                    stack.push(Task::BlocksFrom(items, offset + 1));
                    return;
                }
                continue;
            }
            Block::Header(b)
                if (flush_limit == usize::MAX || b.1.is_empty()) && !attr_has_long_text(&b.1) =>
            {
                if sep {
                    out.extend_from_slice(b",{\"t\":\"Header\",\"c\":[");
                } else {
                    out.extend_from_slice(b"{\"t\":\"Header\",\"c\":[");
                }
                b.0.encode(out);
                out.push(b',');
                b.1.encode(out);
                out.extend_from_slice(b",[");
                if depth < DIRECT_DEPTH {
                    let base = stack.len();
                    inlines_from(&b.2, 0, stack, out, flush_limit, depth + 1);
                    if stack.len() == base {
                        out.extend_from_slice(b"]]}");
                        if out.len() >= flush_limit && offset + 1 < items.len() {
                            stack.push(Task::BlocksFrom(items, offset + 1));
                            return;
                        }
                        continue;
                    }
                    if offset + 1 < items.len() {
                        stack.splice(
                            base..base,
                            [Task::BlocksFrom(items, offset + 1), Task::Lit(b"]]}")],
                        );
                    } else {
                        stack.insert(base, Task::Lit(b"]]}"));
                    }
                    return;
                }
                if let Some(next) = inlines_fast(&b.2, 0, out, flush_limit) {
                    if offset + 1 < items.len() {
                        stack.push(Task::BlocksFrom(items, offset + 1));
                    }
                    stack.push(Task::Lit(b"]]}"));
                    stack.push(Task::InlinesFrom(&b.2, next));
                    return;
                }
                out.extend_from_slice(b"]]}");
                if out.len() >= flush_limit && offset + 1 < items.len() {
                    stack.push(Task::BlocksFrom(items, offset + 1));
                    return;
                }
                continue;
            }
            Block::BulletList(list_items) if depth < DIRECT_DEPTH => {
                if sep {
                    out.extend_from_slice(b",{\"t\":\"BulletList\",\"c\":[");
                } else {
                    out.extend_from_slice(b"{\"t\":\"BulletList\",\"c\":[");
                }
                let base = stack.len();
                block_lists_from(
                    list_items,
                    0,
                    stack,
                    out,
                    flush_limit,
                    depth + 1,
                    legacy_1_22,
                );
                if stack.len() == base {
                    out.extend_from_slice(b"]}");
                    if out.len() >= flush_limit && offset + 1 < items.len() {
                        stack.push(Task::BlocksFrom(items, offset + 1));
                        return;
                    }
                    continue;
                }
                if offset + 1 < items.len() {
                    stack.splice(
                        base..base,
                        [Task::BlocksFrom(items, offset + 1), Task::Lit(b"]}")],
                    );
                } else {
                    stack.insert(base, Task::Lit(b"]}"));
                }
                return;
            }
            Block::OrderedList(b) if depth < DIRECT_DEPTH => {
                if sep {
                    out.extend_from_slice(b",{\"t\":\"OrderedList\",\"c\":[");
                } else {
                    out.extend_from_slice(b"{\"t\":\"OrderedList\",\"c\":[");
                }
                b.0.encode(out);
                out.extend_from_slice(b",[");
                let base = stack.len();
                block_lists_from(&b.1, 0, stack, out, flush_limit, depth + 1, legacy_1_22);
                if stack.len() == base {
                    out.extend_from_slice(b"]]}");
                    if out.len() >= flush_limit && offset + 1 < items.len() {
                        stack.push(Task::BlocksFrom(items, offset + 1));
                        return;
                    }
                    continue;
                }
                if offset + 1 < items.len() {
                    stack.splice(
                        base..base,
                        [Task::BlocksFrom(items, offset + 1), Task::Lit(b"]]}")],
                    );
                } else {
                    stack.insert(base, Task::Lit(b"]]}"));
                }
                return;
            }
            Block::BlockQuote(inner) if depth < DIRECT_DEPTH => {
                if sep {
                    out.extend_from_slice(b",{\"t\":\"BlockQuote\",\"c\":[");
                } else {
                    out.extend_from_slice(b"{\"t\":\"BlockQuote\",\"c\":[");
                }
                let base = stack.len();
                blocks_from(inner, 0, stack, out, flush_limit, depth + 1, legacy_1_22);
                if stack.len() == base {
                    out.extend_from_slice(b"]}");
                    if out.len() >= flush_limit && offset + 1 < items.len() {
                        stack.push(Task::BlocksFrom(items, offset + 1));
                        return;
                    }
                    continue;
                }
                if offset + 1 < items.len() {
                    stack.splice(
                        base..base,
                        [Task::BlocksFrom(items, offset + 1), Task::Lit(b"]}")],
                    );
                } else {
                    stack.insert(base, Task::Lit(b"]}"));
                }
                return;
            }
            Block::Div(b)
                if depth < DIRECT_DEPTH
                    && (flush_limit == usize::MAX || b.0.is_empty())
                    && !attr_has_long_text(&b.0) =>
            {
                if sep {
                    out.extend_from_slice(b",{\"t\":\"Div\",\"c\":[");
                } else {
                    out.extend_from_slice(b"{\"t\":\"Div\",\"c\":[");
                }
                b.0.encode(out);
                out.extend_from_slice(b",[");
                let base = stack.len();
                blocks_from(&b.1, 0, stack, out, flush_limit, depth + 1, legacy_1_22);
                if stack.len() == base {
                    out.extend_from_slice(b"]]}");
                    if out.len() >= flush_limit && offset + 1 < items.len() {
                        stack.push(Task::BlocksFrom(items, offset + 1));
                        return;
                    }
                    continue;
                }
                if offset + 1 < items.len() {
                    stack.splice(
                        base..base,
                        [Task::BlocksFrom(items, offset + 1), Task::Lit(b"]]}")],
                    );
                } else {
                    stack.insert(base, Task::Lit(b"]]}"));
                }
                return;
            }
            Block::CodeBlock(b)
                if (flush_limit == usize::MAX || b.0.is_empty())
                    && b.1.len() <= STRING_PART
                    && !attr_has_long_text(&b.0) =>
            {
                if sep {
                    out.extend_from_slice(b",{\"t\":\"CodeBlock\",\"c\":[");
                } else {
                    out.extend_from_slice(b"{\"t\":\"CodeBlock\",\"c\":[");
                }
                b.0.encode(out);
                out.push(b',');
                write_string_bytes(out, &b.1);
                out.extend_from_slice(b"]}");
                if out.len() >= flush_limit && offset + 1 < items.len() {
                    stack.push(Task::BlocksFrom(items, offset + 1));
                    return;
                }
                continue;
            }
            Block::RawBlock(b)
                if b.0.0.len() <= STRING_PART
                    && b.1.len() <= STRING_PART
                    && (flush_limit == usize::MAX
                        || b.0.0.len().saturating_add(b.1.len()) <= STRING_PART) =>
            {
                if sep {
                    out.extend_from_slice(b",{\"t\":\"RawBlock\",\"c\":[");
                } else {
                    out.extend_from_slice(b"{\"t\":\"RawBlock\",\"c\":[");
                }
                write_string_bytes(out, &b.0.0);
                out.push(b',');
                write_string_bytes(out, &b.1);
                out.extend_from_slice(b"]}");
                if out.len() >= flush_limit && offset + 1 < items.len() {
                    stack.push(Task::BlocksFrom(items, offset + 1));
                    return;
                }
                continue;
            }
            Block::HorizontalRule => {
                if sep {
                    out.extend_from_slice(b",{\"t\":\"HorizontalRule\"}");
                } else {
                    out.extend_from_slice(b"{\"t\":\"HorizontalRule\"}");
                }
                if out.len() >= flush_limit && offset + 1 < items.len() {
                    stack.push(Task::BlocksFrom(items, offset + 1));
                    return;
                }
                continue;
            }
            Block::Table(table)
                if depth == 0
                    && !attr_has_long_text(&table.attr)
                    && table.caption.short.is_none()
                    && table.caption.long.is_empty()
                    && !attr_has_long_text(&table.head.attr)
                    && table.bodies.len() == 1
                    && !attr_has_long_text(&table.bodies[0].attr)
                    && table.bodies[0].head.is_empty()
                    && !attr_has_long_text(&table.foot.attr)
                    && table.foot.rows.is_empty()
                    && (flush_limit == usize::MAX
                        || (table.col_specs.len() <= 256
                            && table.attr.is_empty()
                            && table.head.attr.is_empty()
                            && table.bodies[0].attr.is_empty()
                            && table.foot.attr.is_empty())) =>
            {
                let body = &table.bodies[0];
                if sep {
                    out.extend_from_slice(b",{\"t\":\"Table\",\"c\":[");
                } else {
                    out.extend_from_slice(b"{\"t\":\"Table\",\"c\":[");
                }
                table.attr.encode(out);
                out.extend_from_slice(b",[null,[]],");
                table.col_specs.encode(out);
                out.extend_from_slice(b",[");
                table.head.attr.encode(out);
                out.extend_from_slice(b",[");
                let base = stack.len();
                rows_from(&table.head.rows, 0, stack, out, flush_limit);
                if stack.len() != base {
                    if offset + 1 < items.len() {
                        stack.splice(
                            base..base,
                            [
                                Task::BlocksFrom(items, offset + 1),
                                Task::Lit(b"]}"),
                                Task::Foot(&table.foot),
                                Task::Lit(b","),
                                Task::Bodies(&table.bodies),
                                Task::Lit(b"]],"),
                            ],
                        );
                    } else {
                        stack.splice(
                            base..base,
                            [
                                Task::Lit(b"]}"),
                                Task::Foot(&table.foot),
                                Task::Lit(b","),
                                Task::Bodies(&table.bodies),
                                Task::Lit(b"]],"),
                            ],
                        );
                    }
                    return;
                }
                out.extend_from_slice(b"]],[[");
                body.attr.encode(out);
                out.push(b',');
                body.row_head_columns.encode(out);
                out.extend_from_slice(b",[],[");
                rows_from(&body.body, 0, stack, out, flush_limit);
                if stack.len() != base {
                    if offset + 1 < items.len() {
                        stack.splice(
                            base..base,
                            [
                                Task::BlocksFrom(items, offset + 1),
                                Task::Lit(b"]}"),
                                Task::Foot(&table.foot),
                                Task::Lit(b"]]],"),
                            ],
                        );
                    } else {
                        stack.splice(
                            base..base,
                            [
                                Task::Lit(b"]}"),
                                Task::Foot(&table.foot),
                                Task::Lit(b"]]],"),
                            ],
                        );
                    }
                    return;
                }
                out.extend_from_slice(b"]]],[");
                table.foot.attr.encode(out);
                out.extend_from_slice(b",[]]]}");
                if out.len() >= flush_limit && offset + 1 < items.len() {
                    stack.push(Task::BlocksFrom(items, offset + 1));
                    return;
                }
                continue;
            }
            _ => {}
        }
        if sep {
            out.push(b',');
        }
        let leaf = match item {
            Block::HorizontalRule => true,
            Block::CodeBlock(b) => {
                (flush_limit == usize::MAX || b.0.is_empty())
                    && !attr_has_long_text(&b.0)
                    && b.1.len() <= STRING_PART
            }
            Block::RawBlock(b) => {
                b.0.0.len() <= STRING_PART
                    && b.1.len() <= STRING_PART
                    && (flush_limit == usize::MAX
                        || b.0.0.len().saturating_add(b.1.len()) <= STRING_PART)
            }
            _ => false,
        };
        if !leaf && offset + 1 < items.len() {
            stack.push(Task::BlocksFrom(items, offset + 1));
        }
        block_step(item, stack, out, flush_limit, legacy_1_22);
        if !leaf {
            return;
        }
        if out.len() >= flush_limit && offset + 1 < items.len() {
            stack.push(Task::BlocksFrom(items, offset + 1));
            return;
        }
    }
}

const FIGURE_BLOCKS_ATTR: &str = "weavon-figure-blocks";

enum AltMode {
    Omit,
    Empty,
    Text(String),
}

struct SimpleFigure<'a> {
    img_attr: &'a Attr,
    target: &'a Target,
    caption: &'a [Inline],
    alt: AltMode,
    blocks_mode: Option<&'static str>,
}

/// Converts `inlines` to a plain `alt` string only when `words(&alt)` in the
/// 1.22 compat upgrader reconstructs `inlines` losslessly.
fn lossless_alt_text(inlines: &[Inline]) -> Option<String> {
    let mut out = String::new();
    let mut prev_was_space = false;
    let mut prev_was_str = false;
    for inline in inlines {
        match inline {
            Inline::Space => {
                if prev_was_space {
                    return None;
                }
                out.push(' ');
                prev_was_space = true;
                prev_was_str = false;
            }
            Inline::Str(text) => {
                if prev_was_str || text.is_empty() || text.contains([' ', '\t', '\n', '\r']) {
                    return None;
                }
                out.push_str(text);
                prev_was_space = false;
                prev_was_str = true;
            }
            _ => return None,
        }
    }
    Some(out)
}

/// Checks whether a `Block::Figure` qualifies for a 100% lossless Pandoc 2
/// implicit-figure downgrade.
fn simple_figure_v1_22<'a>(
    fig_attr: &'a Attr,
    caption: &'a Caption,
    body: &'a [Block],
) -> Option<SimpleFigure<'a>> {
    if !fig_attr.classes.is_empty() {
        return None;
    }
    match fig_attr.attributes.as_slice() {
        [] => {}
        [(k, _)] if k == "latex-placement" => {}
        _ => return None,
    }
    if caption.short.is_some() {
        return None;
    }
    let (cap_inlines, cap_is_para): (&'a [Inline], bool) = match caption.long.as_slice() {
        [] => (&[], false),
        [Block::Plain(inlines)] if !inlines.is_empty() => (inlines.as_slice(), false),
        [Block::Para(inlines)] if !inlines.is_empty() => (inlines.as_slice(), true),
        _ => return None,
    };
    let (inlines, body_is_para) = match body {
        [Block::Plain(inlines)] => (inlines, false),
        [Block::Para(inlines)] => (inlines, true),
        _ => return None,
    };
    let [Inline::Image(image)] = inlines.as_slice() else {
        return None;
    };
    let img_attr = &image.0;
    if !img_attr.id.is_empty()
        || img_attr
            .attributes
            .iter()
            .any(|(k, _)| k == "alt" || k == "latex-placement" || k == FIGURE_BLOCKS_ATTR)
    {
        return None;
    }
    let description = image.1.as_slice();
    let alt = if description == cap_inlines {
        AltMode::Omit
    } else if description.is_empty() {
        AltMode::Empty
    } else {
        AltMode::Text(lossless_alt_text(description)?)
    };
    let blocks_mode = match (cap_is_para, body_is_para) {
        (false, false) => None,
        (true, true) => Some("para,para"),
        (true, false) => Some("para,plain"),
        (false, true) => Some("plain,para"),
    };
    Some(SimpleFigure {
        img_attr,
        target: &image.2,
        caption: cap_inlines,
        alt,
        blocks_mode,
    })
}

/// Encodes a `Block::Figure` as Pandoc 1.22 JSON (either a lossless implicit
/// figure `Para([Image(...)])` or a `Div` with class `figure`).
fn encode_figure_v1_22<'a>(
    fig_attr: &'a Attr,
    caption: &'a Caption,
    body: &'a [Block],
    stack: &mut Vec<Task<'a>>,
    out: &mut Vec<u8>,
) {
    if let Some(simple) = simple_figure_v1_22(fig_attr, caption, body) {
        out.extend_from_slice(b"{\"t\":\"Para\",\"c\":[{\"t\":\"Image\",\"c\":[[");
        write_string_bytes(out, &fig_attr.id);
        out.push(b',');
        simple.img_attr.classes.encode(out);
        out.extend_from_slice(b",[");
        let mut first_kv = true;
        for (k, v) in &simple.img_attr.attributes {
            if !first_kv {
                out.push(b',');
            }
            first_kv = false;
            out.push(b'[');
            write_string_bytes(out, k);
            out.push(b',');
            write_string_bytes(out, v);
            out.push(b']');
        }
        if let Some((_, placement)) = fig_attr.attributes.first() {
            if !first_kv {
                out.push(b',');
            }
            first_kv = false;
            out.extend_from_slice(b"[\"latex-placement\",");
            write_string_bytes(out, placement);
            out.push(b']');
        }
        match &simple.alt {
            AltMode::Omit => {}
            AltMode::Empty => {
                if !first_kv {
                    out.push(b',');
                }
                first_kv = false;
                out.extend_from_slice(b"[\"alt\",\"\"]");
            }
            AltMode::Text(alt) => {
                if !first_kv {
                    out.push(b',');
                }
                first_kv = false;
                out.extend_from_slice(b"[\"alt\",");
                write_string_bytes(out, alt);
                out.push(b']');
            }
        }
        if let Some(blocks_mode) = simple.blocks_mode {
            if !first_kv {
                out.push(b',');
            }
            out.extend_from_slice(b"[\"weavon-figure-blocks\",\"");
            out.extend_from_slice(blocks_mode.as_bytes());
            out.extend_from_slice(b"\"]");
        }
        out.extend_from_slice(b"]],");
        stack.push(Task::Lit(b"]}]}"));
        stack.push(Task::PrefixedTarget(simple.target));
        stack.push(Task::Lit(b","));
        stack.push(Task::Inlines(simple.caption));
    } else {
        out.extend_from_slice(b"{\"t\":\"Div\",\"c\":[[");
        write_string_bytes(out, &fig_attr.id);
        out.extend_from_slice(b",[");
        let mut has_figure_class = false;
        for (i, class) in fig_attr.classes.iter().enumerate() {
            if i > 0 {
                out.push(b',');
            }
            if class == "figure" {
                has_figure_class = true;
            }
            write_string_bytes(out, class);
        }
        if !has_figure_class {
            if !fig_attr.classes.is_empty() {
                out.push(b',');
            }
            out.extend_from_slice(b"\"figure\"");
        }
        out.extend_from_slice(b"],");
        fig_attr.attributes.encode(out);
        out.extend_from_slice(b"],[");
        let has_body = !body.is_empty();
        let has_long = !caption.long.is_empty();
        stack.push(Task::Lit(b"]]}"));
        if has_long {
            stack.push(Task::BlocksFrom(&caption.long, 0));
            if has_body {
                stack.push(Task::Lit(b","));
            }
        }
        if has_body {
            stack.push(Task::BlocksFrom(body, 0));
        }
    }
}

fn block_step<'a>(
    block: &'a Block,
    stack: &mut Vec<Task<'a>>,
    out: &mut Vec<u8>,
    flush_limit: usize,
    legacy_1_22: bool,
) {
    use Task as T;
    match block {
        Block::Plain(inlines) => with_content(stack, out, "Plain", T::Inlines(inlines)),
        Block::Para(inlines) => with_content(stack, out, "Para", T::Inlines(inlines)),
        Block::LineBlock(lines) => with_content(stack, out, "LineBlock", T::InlineLists(lines)),
        Block::CodeBlock(b) => {
            if (flush_limit == usize::MAX || b.0.is_empty()) && !attr_has_long_text(&b.0) {
                leaf_pair(stack, out, "CodeBlock", &b.0, &b.1);
            } else {
                constructor(stack, out, "CodeBlock", &[T::Attr(&b.0), T::Str(&b.1)]);
            }
        }
        Block::RawBlock(b) => {
            if b.0.0.len() <= STRING_PART
                && (flush_limit == usize::MAX
                    || b.0.0.len().saturating_add(b.1.len()) <= STRING_PART)
            {
                leaf_pair(stack, out, "RawBlock", &b.0, &b.1);
            } else {
                constructor(stack, out, "RawBlock", &[T::Str(&b.0.0), T::Str(&b.1)]);
            }
        }
        Block::BlockQuote(blocks) => with_content(stack, out, "BlockQuote", T::Blocks(blocks)),
        Block::OrderedList(b) => constructor(
            stack,
            out,
            "OrderedList",
            &[T::Leaf(&b.0), T::BlockLists(&b.1)],
        ),
        Block::BulletList(items) => with_content(stack, out, "BulletList", T::BlockLists(items)),
        Block::DefinitionList(items) => {
            with_content(stack, out, "DefinitionList", T::Definitions(items))
        }
        Block::Header(b) => constructor(
            stack,
            out,
            "Header",
            &[T::Leaf(&b.0), T::Attr(&b.1), T::Inlines(&b.2)],
        ),
        Block::HorizontalRule => tag_only(out, "HorizontalRule"),
        Block::Table(table) => with_content(stack, out, "Table", T::Table(table)),
        Block::Figure(b) => {
            if legacy_1_22 {
                encode_figure_v1_22(&b.0, &b.1, &b.2, stack, out);
            } else {
                constructor(
                    stack,
                    out,
                    "Figure",
                    &[T::Attr(&b.0), T::Caption(&b.1), T::Blocks(&b.2)],
                );
            }
        }
        Block::Div(b) => constructor(stack, out, "Div", &[T::Attr(&b.0), T::Blocks(&b.1)]),
    }
}

fn inline_step<'a>(
    inline: &'a Inline,
    stack: &mut Vec<Task<'a>>,
    out: &mut Vec<u8>,
    flush_limit: usize,
) {
    use Task as T;
    match inline {
        Inline::Str(text) => {
            out.extend_from_slice(b"{\"t\":\"Str\",\"c\":");
            text_then(stack, out, text, b"}");
        }
        Inline::Emph(inlines) => with_content(stack, out, "Emph", T::Inlines(inlines)),
        Inline::Underline(inlines) => with_content(stack, out, "Underline", T::Inlines(inlines)),
        Inline::Strong(inlines) => with_content(stack, out, "Strong", T::Inlines(inlines)),
        Inline::Strikeout(inlines) => with_content(stack, out, "Strikeout", T::Inlines(inlines)),
        Inline::Superscript(inlines) => {
            with_content(stack, out, "Superscript", T::Inlines(inlines))
        }
        Inline::Subscript(inlines) => with_content(stack, out, "Subscript", T::Inlines(inlines)),
        Inline::SmallCaps(inlines) => with_content(stack, out, "SmallCaps", T::Inlines(inlines)),
        Inline::Quoted(kind, inlines) => {
            constructor(stack, out, "Quoted", &[T::Leaf(kind), T::Inlines(inlines)])
        }
        Inline::Cite(b) => constructor(stack, out, "Cite", &[T::Citations(&b.0), T::Inlines(&b.1)]),
        Inline::Code(b) => {
            if (flush_limit == usize::MAX || b.0.is_empty()) && !attr_has_long_text(&b.0) {
                leaf_pair(stack, out, "Code", &b.0, &b.1);
            } else {
                constructor(stack, out, "Code", &[T::Attr(&b.0), T::Str(&b.1)]);
            }
        }
        Inline::Space => out.extend_from_slice(b"{\"t\":\"Space\"}"),
        Inline::SoftBreak => out.extend_from_slice(b"{\"t\":\"SoftBreak\"}"),
        Inline::LineBreak => out.extend_from_slice(b"{\"t\":\"LineBreak\"}"),
        Inline::Math(kind, text) => leaf_pair(stack, out, "Math", kind, text),
        Inline::RawInline(b) => {
            if b.0.0.len() <= STRING_PART
                && (flush_limit == usize::MAX
                    || b.0.0.len().saturating_add(b.1.len()) <= STRING_PART)
            {
                leaf_pair(stack, out, "RawInline", &b.0, &b.1);
            } else {
                constructor(stack, out, "RawInline", &[T::Str(&b.0.0), T::Str(&b.1)]);
            }
        }
        Inline::Link(b) => constructor(
            stack,
            out,
            "Link",
            &[T::Attr(&b.0), T::Inlines(&b.1), T::Target(&b.2)],
        ),
        Inline::Image(b) => constructor(
            stack,
            out,
            "Image",
            &[T::Attr(&b.0), T::Inlines(&b.1), T::Target(&b.2)],
        ),
        Inline::Note(blocks) => with_content(stack, out, "Note", T::Blocks(blocks)),
        Inline::Span(b) => constructor(stack, out, "Span", &[T::Attr(&b.0), T::Inlines(&b.1)]),
    }
}

/// Implements `Encode` with the explicit stack for a type that can nest.
macro_rules! encode_with_stack {
    ($($type:ty => $task:expr;)+) => {
        $(
            impl Encode for $type {
                fn encode(&self, out: &mut Vec<u8>) {
                    run(($task)(self), out);
                }
            }
        )+
    };
}

encode_with_stack! {
    Block => Task::Block;
    Inline => Task::Inline;
    MetaValue => Task::Meta;
    Citation => Task::Citation;
    Table => Task::Table;
    Caption => Task::Caption;
    TableHead => Task::Head;
    TableFoot => Task::Foot;
    BTreeMap<Text, MetaValue> => Task::MetaMap;
    Row => Task::Row;
    Cell => Task::Cell;
    TableBody => Task::Body;
}

impl Encode for Meta {
    fn encode(&self, out: &mut Vec<u8>) {
        run(Task::MetaMap(&self.0), out);
    }
}

impl Encode for Pandoc {
    fn encode(&self, out: &mut Vec<u8>) {
        // The callback never fails, so the result is always `Ok`.
        let _ = encode_pandoc(self, out, usize::MAX, false, |_| Ok(()));
    }
}

/// Appends the Pandoc 1.22.2.1 JSON bytes of `doc` to `out`, downgrading every
/// `Block::Figure` across the entire document tree.
pub fn encode_pandoc_v1_22(doc: &Pandoc, out: &mut Vec<u8>) {
    let _ = encode_pandoc(doc, out, usize::MAX, true, |_| Ok(()));
}

/// The buffer size from which [`encode_pandoc_to`] writes to its sink.
const FLUSH_SIZE: usize = 64 << 10;

/// Writes the JSON text of `doc` to `writer` in pieces of about 64 KiB, so
/// that the whole text is never in memory. The bytes are those of
/// [`Encode::encode`].
pub fn encode_pandoc_to<W: std::io::Write + ?Sized>(
    doc: &Pandoc,
    writer: &mut W,
) -> std::io::Result<()> {
    let mut out = Vec::with_capacity(FLUSH_SIZE + STRING_PART + 1024);
    encode_pandoc(doc, &mut out, FLUSH_SIZE, false, |out| {
        if out.len() >= FLUSH_SIZE {
            writer.write_all(out)?;
            out.clear();
        }
        Ok(())
    })?;
    writer.write_all(&out)
}

const _: () = assert!(
    API_VERSION[0] == 1 && API_VERSION[1] == 23 && API_VERSION[2] == 1 && API_VERSION[3] == 2
);

/// Appends the JSON bytes of `doc` to `out`, and calls `flush` after each
/// step of the encoder.
fn encode_pandoc(
    doc: &Pandoc,
    out: &mut Vec<u8>,
    flush_limit: usize,
    legacy_1_22: bool,
    mut flush: impl FnMut(&mut Vec<u8>) -> std::io::Result<()>,
) -> std::io::Result<()> {
    let mut stack = if doc.meta.0.is_empty() {
        if legacy_1_22 {
            out.extend_from_slice(b"{\"pandoc-api-version\":[1,22,2,1],\"meta\":{},\"blocks\":");
        } else {
            out.extend_from_slice(b"{\"pandoc-api-version\":[1,23,1,2],\"meta\":{},\"blocks\":");
        }
        vec![Task::Lit(b"}"), Task::Blocks(&doc.blocks)]
    } else {
        if legacy_1_22 {
            out.extend_from_slice(b"{\"pandoc-api-version\":[1,22,2,1],\"meta\":");
        } else {
            out.extend_from_slice(b"{\"pandoc-api-version\":[1,23,1,2],\"meta\":");
        }
        vec![
            Task::Lit(b"}"),
            Task::Blocks(&doc.blocks),
            Task::Lit(b",\"blocks\":"),
            Task::MetaMap(&doc.meta.0),
        ]
    };
    while let Some(task) = stack.pop() {
        step(task, &mut stack, out, flush_limit, legacy_1_22);
        flush(out)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn json<T: Encode + ?Sized>(value: &T) -> String {
        let mut out = Vec::new();
        value.encode(&mut out);
        String::from_utf8(out).unwrap()
    }

    #[test]
    fn numbers_use_the_aeson_forms() {
        assert_eq!(json(&i64::MIN), "-9223372036854775808");
        assert_eq!(json(&0i64), "0");
        assert_eq!(json(&f64::NAN), "null");
        assert_eq!(json(&f64::INFINITY), "\"+inf\"");
        assert_eq!(json(&f64::NEG_INFINITY), "\"-inf\"");
        assert_eq!(json(&-0.0f64), "-0.0");
        assert_eq!(json(&1e23f64), "9.999999999999999e22");
    }

    /// A writer that keeps the size of the largest write.
    #[derive(Default)]
    struct Sizes {
        bytes: Vec<u8>,
        largest: usize,
    }

    impl std::io::Write for Sizes {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.largest = self.largest.max(buf.len());
            self.bytes.extend_from_slice(buf);
            Ok(buf.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn the_streaming_encoder_writes_long_strings_in_parts() {
        // 256 KiB strings with escapes, a control character on each part
        // boundary and characters of 2, 3 and 4 bytes.
        let unit = "ab\"c\\\n\u{1}\u{e9}\u{20ac}\u{1f600}xyz";
        let long: String = unit.repeat((256 << 10) / unit.len() + 1);
        let controls: String = "\u{1}".repeat(256 << 10);
        let text = |value: &str| Text::from(value);
        let mut meta = BTreeMap::new();
        meta.insert(text("big"), MetaValue::MetaString(text(&long)));
        let many_words: Vec<Inline> = (0..40_000)
            .flat_map(|index| [Inline::Str(text(&format!("w{index}"))), Inline::Space])
            .collect();
        let many_classes: Vec<Text> = (0..100_000).map(|i| text(&format!("c{i}"))).collect();
        let many_attrs: Vec<(Text, Text)> = (0..5_000)
            .map(|i| (text(&format!("k{i}")), text(&format!("v{i}"))))
            .collect();
        let doc = Pandoc {
            meta: Meta(meta),
            blocks: vec![
                Block::CodeBlock(Box::new((Attr::default(), text(&long)))),
                Block::RawBlock(Box::new((Format(text("html")), text(&controls)))),
                Block::Div(Box::new((
                    Attr {
                        id: text("many"),
                        classes: many_classes,
                        attributes: many_attrs,
                    },
                    vec![],
                ))),
                Block::Para(vec![
                    Inline::Str(text(&long)),
                    Inline::Code(Box::new((Attr::default(), text(&controls)))),
                    Inline::Math(MathType::InlineMath, text(&long)),
                    Inline::RawInline(Box::new((Format(text("tex")), text(&long)))),
                ]),
                Block::Para(many_words),
                Block::CodeBlock(Box::new((Attr::default(), text("short")))),
            ],
        };
        let mut sizes = Sizes::default();
        encode_pandoc_to(&doc, &mut sizes).unwrap();
        assert_eq!(sizes.bytes, json(&doc).into_bytes());
        // The buffer holds less than one flush and one part of `\u00XX`.
        assert!(
            sizes.largest < FLUSH_SIZE + 6 * STRING_PART + 64,
            "{}",
            sizes.largest
        );
    }

    #[test]
    fn strings_escape_only_quotes_backslashes_and_controls() {
        let text = "a\u{1}\u{1f}\u{7f}\u{8}\u{c}\n\t<>&\u{e9}/\\\"\r";
        let escaped = "\"a\\u0001\\u001f\u{7f}\\u0008\\u000c\\n\\t<>&\u{e9}/\\\\\\\"\\r\"";
        assert_eq!(json(&Text::from(text)), escaped);
        let mut out = String::from("[");
        write_string(&mut out, text);
        assert_eq!(out, format!("[{escaped}"));
    }

    #[test]
    fn streaming_table_with_four_escaped_8k_attrs_respects_buffer_bound() {
        let escaped_8k = Text::from("\u{1}".repeat(STRING_PART));
        let big_attr = || Attr::new(escaped_8k.clone(), Vec::new(), Vec::new());
        let doc = Pandoc {
            meta: Meta::default(),
            blocks: vec![Block::Table(Box::new(Table {
                attr: big_attr(),
                caption: Caption::default(),
                col_specs: vec![],
                head: TableHead {
                    attr: big_attr(),
                    rows: vec![Row {
                        attr: big_attr(),
                        cells: vec![Cell {
                            attr: big_attr(),
                            content: vec![Block::Plain(vec![Inline::Str(escaped_8k.clone())])],
                            ..Default::default()
                        }],
                    }],
                },
                bodies: vec![TableBody {
                    attr: big_attr(),
                    row_head_columns: 0,
                    head: vec![],
                    body: vec![Row {
                        attr: big_attr(),
                        cells: vec![Cell {
                            attr: big_attr(),
                            content: vec![Block::Plain(vec![Inline::Str(escaped_8k.clone())])],
                            ..Default::default()
                        }],
                    }],
                }],
                foot: TableFoot {
                    attr: big_attr(),
                    rows: vec![],
                },
            }))],
        };
        let mut sizes = Sizes::default();
        encode_pandoc_to(&doc, &mut sizes).unwrap();
        assert_eq!(sizes.bytes, json(&doc).into_bytes());
        assert!(
            sizes.largest < FLUSH_SIZE + 6 * STRING_PART + 64,
            "streaming write {} exceeded bound {}",
            sizes.largest,
            FLUSH_SIZE + 6 * STRING_PART + 64
        );
    }

    #[test]
    fn nested_tables_and_notes_encode_on_64kib_stack() {
        // Unoptimized Windows MSVC debug frames carry x64 shadow space and
        // larger locals; keep the strict 64 KiB cap on Unix and release builds.
        let stack_size = if cfg!(all(windows, debug_assertions)) {
            256 * 1024
        } else {
            64 * 1024
        };
        let handle = std::thread::Builder::new()
            .stack_size(stack_size)
            .spawn(|| {
                // 10 nested tables.
                let mut block = Block::Plain(vec![Inline::Str(Text::from("leaf"))]);
                for _ in 0..10 {
                    block = Block::Table(Box::new(Table {
                        attr: Attr::default(),
                        caption: Caption::default(),
                        col_specs: vec![],
                        head: TableHead::default(),
                        bodies: vec![TableBody {
                            attr: Attr::default(),
                            row_head_columns: 0,
                            head: vec![],
                            body: vec![Row {
                                attr: Attr::default(),
                                cells: vec![Cell {
                                    content: vec![block],
                                    ..Default::default()
                                }],
                            }],
                        }],
                        foot: TableFoot::default(),
                    }));
                }
                let table_doc = Pandoc {
                    meta: Meta::default(),
                    blocks: vec![block],
                };
                let table_json = json(&table_doc);
                assert!(table_json.contains("\"leaf\""));

                // 10 nested notes.
                let mut note_block = Block::Para(vec![Inline::Str(Text::from("deep"))]);
                for _ in 0..10 {
                    note_block = Block::Para(vec![Inline::Note(vec![note_block])]);
                }
                let note_doc = Pandoc {
                    meta: Meta::default(),
                    blocks: vec![note_block],
                };
                let note_json = json(&note_doc);
                assert!(note_json.contains("\"deep\""));

                // Also verify deep BlockQuote / BulletList / Emph nesting on 64 KiB stack.
                let mut bq = Block::Para(vec![Inline::Str(Text::from("q"))]);
                for _ in 0..32 {
                    bq = Block::BlockQuote(vec![bq]);
                }
                let mut list = Block::Para(vec![Inline::Str(Text::from("l"))]);
                for _ in 0..32 {
                    list = Block::BulletList(vec![vec![list]]);
                }
                let mut emph = Inline::Str(Text::from("e"));
                for _ in 0..32 {
                    emph = Inline::Emph(vec![emph]);
                }
                let misc_doc = Pandoc {
                    meta: Meta::default(),
                    blocks: vec![bq, list, Block::Para(vec![emph])],
                };
                let misc_json = json(&misc_doc);
                assert!(misc_json.contains("\"q\""));
                assert!(misc_json.contains("\"l\""));
                assert!(misc_json.contains("\"e\""));
            })
            .expect("spawn 64 KiB stack thread");
        handle.join().expect("64 KiB stack encoding succeeded");
    }
}

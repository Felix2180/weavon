//! The encoder from the document model to JSON text, with the bytes of `aeson`.

use std::collections::BTreeMap;

use super::haskell::show_double;
use crate::{
    API_VERSION, Alignment, Attr, Block, Caption, Cell, Citation, CitationMode, ColSpec, ColWidth,
    Format, Inline, ListAttributes, ListNumberDelim, ListNumberStyle, MathType, Meta, MetaValue,
    Pandoc, QuoteType, Row, Table, TableBody, TableFoot, TableHead, Target, Text,
};

/// A type that the encoder can write as JSON.
pub trait Encode {
    /// Appends the JSON text of the value.
    fn encode(&self, out: &mut String);
}

/// Appends a JSON string literal. Only `"`, `\` and control characters get escapes.
pub fn write_string(out: &mut String, text: &str) {
    out.push('"');
    write_escaped(out, text);
    out.push('"');
}

/// Appends the escaped characters of a JSON string literal, without the
/// quotes. Each escape belongs to one ASCII byte, so the text of two parts
/// is the text of the whole.
#[inline]
fn write_escaped(out: &mut String, text: &str) {
    if !super::swar::has_special(text.as_bytes()) {
        out.push_str(text);
        return;
    }
    write_escaped_slow(out, text);
}

#[cold]
#[inline(never)]
fn write_escaped_slow(out: &mut String, text: &str) {
    let bytes = text.as_bytes();
    let Some(mut index) = super::swar::find_special(bytes, 0) else {
        out.push_str(text);
        return;
    };
    let mut start = 0;
    loop {
        let byte = bytes[index];
        let escape = match byte {
            b'"' => "\\\"",
            b'\\' => "\\\\",
            b'\n' => "\\n",
            b'\r' => "\\r",
            b'\t' => "\\t",
            _ => "",
        };
        out.push_str(&text[start..index]);
        if escape.is_empty() {
            const HEX: &[u8; 16] = b"0123456789abcdef";
            out.push_str("\\u00");
            out.push(char::from(HEX[usize::from(byte >> 4)]));
            out.push(char::from(HEX[usize::from(byte & 0xf)]));
        } else {
            out.push_str(escape);
        }
        start = index + 1;
        match super::swar::find_special(bytes, start) {
            Some(next) => index = next,
            None => break,
        }
    }
    out.push_str(&text[start..]);
}

impl Encode for Text {
    fn encode(&self, out: &mut String) {
        write_string(out, self);
    }
}

impl Encode for i64 {
    fn encode(&self, out: &mut String) {
        if (0..=9).contains(self) {
            out.push(char::from(b'0' + *self as u8));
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
            out.push('-');
        }
        if let Ok(digits) = std::str::from_utf8(&buffer[at..]) {
            out.push_str(digits);
        }
    }
}

impl Encode for f64 {
    fn encode(&self, out: &mut String) {
        if self.is_nan() {
            out.push_str("null");
        } else if self.is_infinite() {
            out.push_str(if *self > 0.0 { "\"+inf\"" } else { "\"-inf\"" });
        } else {
            out.push_str(&show_double(*self));
        }
    }
}

impl Encode for bool {
    fn encode(&self, out: &mut String) {
        out.push_str(if *self { "true" } else { "false" });
    }
}

impl<T: Encode> Encode for Vec<T> {
    fn encode(&self, out: &mut String) {
        self.as_slice().encode(out);
    }
}

impl<T: Encode> Encode for [T] {
    fn encode(&self, out: &mut String) {
        out.push('[');
        for (index, item) in self.iter().enumerate() {
            if index > 0 {
                out.push(',');
            }
            item.encode(out);
        }
        out.push(']');
    }
}

impl<T: Encode> Encode for Option<T> {
    fn encode(&self, out: &mut String) {
        match self {
            Some(value) => value.encode(out),
            None => out.push_str("null"),
        }
    }
}

impl<A: Encode, B: Encode> Encode for (A, B) {
    fn encode(&self, out: &mut String) {
        out.push('[');
        self.0.encode(out);
        out.push(',');
        self.1.encode(out);
        out.push(']');
    }
}

/// Appends the items of an array, separated by commas.
macro_rules! array {
    ($out:expr, $first:expr $(, $rest:expr)* $(,)?) => {{
        $out.push('[');
        $first.encode($out);
        $( $out.push(','); $rest.encode($out); )*
        $out.push(']');
    }};
}

/// Appends `{"t":"TAG"` and, when there is content, `,"c":` and the content.
fn open_tag(out: &mut String, tag: &str) {
    out.push_str("{\"t\":\"");
    out.push_str(tag);
    out.push('"');
}

fn tag_only(out: &mut String, tag: &str) {
    open_tag(out, tag);
    out.push('}');
}

fn tag_with<T: Encode + ?Sized>(out: &mut String, tag: &str, content: &T) {
    open_tag(out, tag);
    out.push_str(",\"c\":");
    content.encode(out);
    out.push('}');
}

impl Encode for Attr {
    fn encode(&self, out: &mut String) {
        if self.is_empty() {
            out.push_str("[\"\",[],[]]");
            return;
        }
        out.push('[');
        self.id.encode(out);
        out.push(',');
        self.classes.encode(out);
        out.push(',');
        out.push('[');
        for (index, (key, value)) in self.attributes.iter().enumerate() {
            if index > 0 {
                out.push(',');
            }
            out.push('[');
            write_string(out, key);
            out.push(',');
            write_string(out, value);
            out.push(']');
        }
        out.push(']');
        out.push(']');
    }
}

impl Encode for Target {
    fn encode(&self, out: &mut String) {
        array!(out, self.url, self.title);
    }
}

impl Encode for Format {
    fn encode(&self, out: &mut String) {
        write_string(out, &self.0);
    }
}

impl Encode for ListAttributes {
    fn encode(&self, out: &mut String) {
        array!(out, self.start, self.style, self.delim);
    }
}

/// Implements `Encode` for an enumeration that `aeson` writes as `{"t": NAME}`.
macro_rules! encode_enum {
    ($type:ident { $($variant:ident),+ $(,)? }) => {
        impl Encode for $type {
            fn encode(&self, out: &mut String) {
                tag_only(out, match self {
                    $($type::$variant => stringify!($variant),)+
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
    fn encode(&self, out: &mut String) {
        match self {
            ColWidth::ColWidth(width) => tag_with(out, "ColWidth", width),
            ColWidth::ColWidthDefault => tag_only(out, "ColWidthDefault"),
        }
    }
}

impl Encode for ColSpec {
    fn encode(&self, out: &mut String) {
        array!(out, self.align, self.width);
    }
}

/// One step of the encoder for the types that can nest without a limit.
///
/// The encoder keeps the open steps in a vector instead of on the call
/// stack, so a deep tree that a caller builds cannot overflow the stack.
#[derive(Clone, Copy)]
enum Task<'a> {
    Lit(&'static str),
    /// A single JSON string literal, chunked in [`STRING_PART`] steps when long.
    Str(&'a str),
    /// The escaped characters of a long string from a byte index, in parts
    /// of at most [`STRING_PART`] bytes, so that the streaming encoder can
    /// write each part before the next one.
    StrPart(&'a str, usize),
    Attr(&'a Attr),
    Target(&'a Target),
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
    InlineLists(&'a [Vec<Inline>]),
    Metas(&'a [MetaValue]),
    MetaMap(&'a BTreeMap<Text, MetaValue>),
    Citation(&'a Citation),
    Citations(&'a [Citation]),
    Definitions(&'a [(Vec<Inline>, Vec<Vec<Block>>)]),
    Definition(&'a (Vec<Inline>, Vec<Vec<Block>>)),
    Table(&'a Table),
    Caption(&'a Caption),
    Head(&'a TableHead),
    Bodies(&'a [TableBody]),
    Body(&'a TableBody),
    Foot(&'a TableFoot),
    Rows(&'a [Row]),
    Row(&'a Row),
    Cells(&'a [Cell]),
    Cell(&'a Cell),
}

/// Pushes the steps of a JSON array or a constructor: `items` separated by
/// commas, then `close`. The caller writes the opening text.
fn push_seq<'a>(stack: &mut Vec<Task<'a>>, close: &'static str, items: &[Task<'a>]) {
    stack.push(Task::Lit(close));
    for (index, item) in items.iter().enumerate().rev() {
        stack.push(*item);
        if index > 0 {
            stack.push(Task::Lit(","));
        }
    }
}

/// Pushes the steps of a JSON array with one step for each item.
fn push_list<'a, T>(
    stack: &mut Vec<Task<'a>>,
    out: &mut String,
    items: &'a [T],
    task: fn(&'a T) -> Task<'a>,
) {
    out.push('[');
    stack.push(Task::Lit("]"));
    for (index, item) in items.iter().enumerate().rev() {
        stack.push(task(item));
        if index > 0 {
            stack.push(Task::Lit(","));
        }
    }
}

/// Writes `{"t":"TAG","c":[` and pushes the fields and the end `]}`.
fn constructor<'a>(stack: &mut Vec<Task<'a>>, out: &mut String, tag: &str, fields: &[Task<'a>]) {
    open_tag(out, tag);
    out.push_str(",\"c\":[");
    push_seq(stack, "]}", fields);
}

/// Writes `{"t":"TAG","c":` and pushes the content and the end `}`.
fn with_content<'a>(stack: &mut Vec<Task<'a>>, out: &mut String, tag: &str, content: Task<'a>) {
    open_tag(out, tag);
    out.push_str(",\"c\":");
    stack.push(Task::Lit("}"));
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
    out: &mut String,
    text: &'a str,
    close: &'static str,
) -> bool {
    if text.len() <= STRING_PART {
        write_string(out, text);
        out.push_str(close);
        return false;
    }
    out.push('"');
    stack.push(Task::Lit(close));
    stack.push(Task::Lit("\""));
    stack.push(Task::StrPart(text, 0));
    true
}

/// Returns `true` when `attr` holds long text or many entries so the streaming
/// encoder writes it incrementally instead of buffering the whole `Attr` in one
/// step.
fn attr_has_long_text(attr: &Attr) -> bool {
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

/// Returns `true` for an inline whose string goes in parts.
fn has_long_text(inline: &Inline) -> bool {
    match inline {
        Inline::Str(text) | Inline::Math(_, text) => text.len() > STRING_PART,
        Inline::Code(b) => b.1.len() > STRING_PART || attr_has_long_text(&b.0),
        Inline::RawInline(b) => b.0.0.len() > STRING_PART || b.1.len() > STRING_PART,
        _ => false,
    }
}

/// Runs the encoder from one step until no step is left.
fn run(first: Task<'_>, out: &mut String) {
    let mut stack = vec![first];
    while let Some(task) = stack.pop() {
        step(task, &mut stack, out, usize::MAX);
    }
}

fn step<'a>(task: Task<'a>, stack: &mut Vec<Task<'a>>, out: &mut String, flush_limit: usize) {
    use Task as T;
    match task {
        T::Lit(text) => out.push_str(text),
        T::Str(text) => {
            text_then(stack, out, text, "");
        }
        T::StrPart(text, from) => {
            let mut end = from.saturating_add(STRING_PART).min(text.len());
            while !text.is_char_boundary(end) {
                end -= 1;
            }
            write_escaped(out, text.get(from..end).unwrap_or_default());
            if end < text.len() {
                stack.push(T::StrPart(text, end));
            }
        }
        T::Attr(attr) => {
            if !attr_has_long_text(attr) {
                attr.encode(out);
            } else {
                out.push('[');
                push_seq(
                    stack,
                    "]",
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
                out.push('[');
                push_seq(stack, "]", &[T::Str(&target.url), T::Str(&target.title)]);
            }
        }
        T::StrList(items) => {
            out.push('[');
            stack.push(T::Lit("]"));
            if !items.is_empty() {
                stack.push(T::StrListFrom(items, 0));
            }
        }
        T::StrListFrom(items, index) => {
            for (offset, item) in items.iter().enumerate().skip(index) {
                if offset > 0 {
                    out.push(',');
                }
                if text_then(stack, out, item.as_str(), "") {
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
            out.push('[');
            stack.push(T::Lit("]"));
            if !items.is_empty() {
                stack.push(T::KeyValuesFrom(items, 0));
            }
        }
        T::KeyValuesFrom(items, index) => {
            for (offset, kv) in items.iter().enumerate().skip(index) {
                if offset > 0 {
                    out.push(',');
                }
                if kv.0.len() <= STRING_PART && kv.1.len() <= STRING_PART {
                    out.push('[');
                    write_string(out, kv.0.as_str());
                    out.push(',');
                    write_string(out, kv.1.as_str());
                    out.push(']');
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
            out.push('[');
            push_seq(stack, "]", &[T::Str(&kv.0), T::Str(&kv.1)]);
        }
        T::Leaf(value) => value.encode(out),
        T::Block(block) => block_step(block, stack, out),
        T::Inline(inline) => inline_step(inline, stack, out),
        T::Meta(meta) => match meta {
            MetaValue::MetaMap(map) => with_content(stack, out, "MetaMap", T::MetaMap(map)),
            MetaValue::MetaList(items) => with_content(stack, out, "MetaList", T::Metas(items)),
            MetaValue::MetaBool(flag) => tag_with(out, "MetaBool", flag),
            MetaValue::MetaString(text) => {
                open_tag(out, "MetaString");
                out.push_str(",\"c\":");
                text_then(stack, out, text, "}");
            }
            MetaValue::MetaInlines(inlines) => {
                with_content(stack, out, "MetaInlines", T::Inlines(inlines))
            }
            MetaValue::MetaBlocks(blocks) => {
                with_content(stack, out, "MetaBlocks", T::Blocks(blocks))
            }
        },
        T::Blocks(items) => {
            out.push('[');
            stack.push(T::Lit("]"));
            blocks_from(items, 0, stack, out, flush_limit);
        }
        T::Inlines(items) => {
            out.push('[');
            stack.push(T::Lit("]"));
            inlines_from(items, 0, stack, out, flush_limit);
        }
        T::BlocksFrom(items, index) => blocks_from(items, index, stack, out, flush_limit),
        T::InlinesFrom(items, index) => inlines_from(items, index, stack, out, flush_limit),
        T::BlockLists(items) => push_list(stack, out, items, |item| T::Blocks(item)),
        T::InlineLists(items) => push_list(stack, out, items, |item| T::Inlines(item)),
        T::Metas(items) => push_list(stack, out, items, T::Meta),
        T::Citations(items) => push_list(stack, out, items, T::Citation),
        T::Rows(rows) => push_list(stack, out, rows, T::Row),
        T::Row(row) => {
            out.push('[');
            push_seq(stack, "]", &[T::Attr(&row.attr), T::Cells(&row.cells)]);
        }
        T::Cells(cells) => push_list(stack, out, cells, T::Cell),
        T::Cell(cell) => {
            out.push('[');
            push_seq(
                stack,
                "]",
                &[
                    T::Attr(&cell.attr),
                    T::Leaf(&cell.align),
                    T::Leaf(&cell.row_span),
                    T::Leaf(&cell.col_span),
                    T::Blocks(&cell.content),
                ],
            );
        }
        T::MetaMap(map) => {
            out.push('{');
            stack.push(T::Lit("}"));
            let len = map.len();
            for (index, (key, value)) in map.iter().rev().enumerate() {
                stack.push(T::Meta(value));
                stack.push(T::Lit(":"));
                stack.push(T::Str(key));
                if index + 1 < len {
                    stack.push(T::Lit(","));
                }
            }
        }
        T::Citation(citation) => {
            out.push_str("{\"citationId\":");
            stack.push(T::Lit("}"));
            stack.push(T::Leaf(&citation.hash));
            stack.push(T::Lit(",\"citationHash\":"));
            stack.push(T::Leaf(&citation.note_num));
            stack.push(T::Lit(",\"citationNoteNum\":"));
            stack.push(T::Leaf(&citation.mode));
            stack.push(T::Lit(",\"citationMode\":"));
            stack.push(T::Inlines(&citation.suffix));
            stack.push(T::Lit(",\"citationSuffix\":"));
            stack.push(T::Inlines(&citation.prefix));
            stack.push(T::Lit(",\"citationPrefix\":"));
            stack.push(T::Str(&citation.id));
        }
        T::Definitions(items) => push_list(stack, out, items, T::Definition),
        T::Definition((term, definitions)) => {
            out.push('[');
            push_seq(stack, "]", &[T::Inlines(term), T::BlockLists(definitions)]);
        }
        T::Table(table) => {
            out.push('[');
            push_seq(
                stack,
                "]",
                &[
                    T::Attr(&table.attr),
                    T::Caption(&table.caption),
                    T::Leaf(&table.col_specs),
                    T::Head(&table.head),
                    T::Bodies(&table.bodies),
                    T::Foot(&table.foot),
                ],
            );
        }
        T::Caption(caption) => {
            out.push('[');
            let short = match &caption.short {
                Some(inlines) => T::Inlines(inlines),
                None => T::Lit("null"),
            };
            push_seq(stack, "]", &[short, T::Blocks(&caption.long)]);
        }
        T::Head(head) => {
            out.push('[');
            push_seq(stack, "]", &[T::Attr(&head.attr), T::Rows(&head.rows)]);
        }
        T::Foot(foot) => {
            out.push('[');
            push_seq(stack, "]", &[T::Attr(&foot.attr), T::Rows(&foot.rows)]);
        }
        T::Bodies(bodies) => push_list(stack, out, bodies, T::Body),
        T::Body(body) => {
            out.push('[');
            push_seq(
                stack,
                "]",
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
    out: &mut String,
    tag: &str,
    first: &dyn Encode,
    text: &'a str,
) {
    open_tag(out, tag);
    out.push_str(",\"c\":[");
    first.encode(out);
    out.push(',');
    text_then(stack, out, text, "]}");
}

/// Fast-encodes simple leaf inlines (`Str`, `Space`, `SoftBreak`, `LineBreak`,
/// and short empty-attr `Code`) starting at `offset`. Returns `None` when the
/// entire slice was written, or `Some(offset)` at the first item that requires
/// stack handling or flushing.
fn inlines_fast(
    items: &[Inline],
    mut offset: usize,
    out: &mut String,
    flush_limit: usize,
) -> Option<usize> {
    let len = items.len();
    if flush_limit == usize::MAX && len > offset {
        out.reserve((len - offset).saturating_mul(24));
    }
    while offset < len {
        let sep = offset > 0;
        match &items[offset] {
            Inline::Str(text) if text.len() <= STRING_PART => {
                out.push_str(if sep {
                    ",{\"t\":\"Str\",\"c\":\""
                } else {
                    "{\"t\":\"Str\",\"c\":\""
                });
                write_escaped(out, text);
                match items.get(offset + 1) {
                    Some(Inline::Space) => {
                        out.push_str("\"},{\"t\":\"Space\"}");
                        offset += 2;
                    }
                    Some(Inline::SoftBreak) => {
                        out.push_str("\"},{\"t\":\"SoftBreak\"}");
                        offset += 2;
                    }
                    _ => {
                        out.push_str("\"}");
                        offset += 1;
                    }
                }
            }
            Inline::Space => {
                out.push_str(if sep {
                    ",{\"t\":\"Space\"}"
                } else {
                    "{\"t\":\"Space\"}"
                });
                offset += 1;
            }
            Inline::SoftBreak => {
                out.push_str(if sep {
                    ",{\"t\":\"SoftBreak\"}"
                } else {
                    "{\"t\":\"SoftBreak\"}"
                });
                offset += 1;
            }
            Inline::LineBreak => {
                out.push_str(if sep {
                    ",{\"t\":\"LineBreak\"}"
                } else {
                    "{\"t\":\"LineBreak\"}"
                });
                offset += 1;
            }
            Inline::Code(b) if b.0.is_empty() && b.1.len() <= STRING_PART => {
                out.push_str(if sep {
                    ",{\"t\":\"Code\",\"c\":[[\"\",[],[]],\""
                } else {
                    "{\"t\":\"Code\",\"c\":[[\"\",[],[]],\""
                });
                write_escaped(out, &b.1);
                out.push_str("\"]}");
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

/// Writes the items of a list from `index`. A leaf item is written at once.
/// For an item with content or a long string, and after the buffer reaches
/// `flush_limit`, the rest of the list waits on the stack, so that the
/// streaming encoder can write the buffer.
fn inlines_from<'a>(
    items: &'a [Inline],
    mut offset: usize,
    stack: &mut Vec<Task<'a>>,
    out: &mut String,
    flush_limit: usize,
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
            out.push(',');
        }
        let leaf = matches!(
            item,
            Inline::Str(_) | Inline::Code(..) | Inline::Math(..) | Inline::RawInline(..)
        ) && !has_long_text(item);
        if !leaf {
            stack.push(Task::InlinesFrom(items, offset + 1));
        }
        inline_step(item, stack, out);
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

fn blocks_from<'a>(
    items: &'a [Block],
    index: usize,
    stack: &mut Vec<Task<'a>>,
    out: &mut String,
    flush_limit: usize,
) {
    for (offset, item) in items.iter().enumerate().skip(index) {
        let sep = offset > 0;
        match item {
            Block::Para(inlines) | Block::Plain(inlines) => {
                let is_para = matches!(item, Block::Para(_));
                out.push_str(match (sep, is_para) {
                    (true, true) => ",{\"t\":\"Para\",\"c\":[",
                    (false, true) => "{\"t\":\"Para\",\"c\":[",
                    (true, false) => ",{\"t\":\"Plain\",\"c\":[",
                    (false, false) => "{\"t\":\"Plain\",\"c\":[",
                });
                if let Some(next) = inlines_fast(inlines, 0, out, flush_limit) {
                    if offset + 1 < items.len() {
                        stack.push(Task::BlocksFrom(items, offset + 1));
                    }
                    stack.push(Task::Lit("]}"));
                    stack.push(Task::InlinesFrom(inlines, next));
                    return;
                }
                out.push_str("]}");
                if out.len() >= flush_limit && offset + 1 < items.len() {
                    stack.push(Task::BlocksFrom(items, offset + 1));
                    return;
                }
                continue;
            }
            Block::Header(b) if !attr_has_long_text(&b.1) => {
                out.push_str(if sep {
                    ",{\"t\":\"Header\",\"c\":["
                } else {
                    "{\"t\":\"Header\",\"c\":["
                });
                b.0.encode(out);
                out.push(',');
                b.1.encode(out);
                out.push_str(",[");
                if let Some(next) = inlines_fast(&b.2, 0, out, flush_limit) {
                    if offset + 1 < items.len() {
                        stack.push(Task::BlocksFrom(items, offset + 1));
                    }
                    stack.push(Task::Lit("]]}"));
                    stack.push(Task::InlinesFrom(&b.2, next));
                    return;
                }
                out.push_str("]]}");
                if out.len() >= flush_limit && offset + 1 < items.len() {
                    stack.push(Task::BlocksFrom(items, offset + 1));
                    return;
                }
                continue;
            }
            _ => {}
        }
        if sep {
            out.push(',');
        }
        let leaf = match item {
            Block::HorizontalRule => true,
            Block::CodeBlock(b) => b.1.len() <= STRING_PART && !attr_has_long_text(&b.0),
            Block::RawBlock(b) => b.0.0.len() <= STRING_PART && b.1.len() <= STRING_PART,
            _ => false,
        };
        if !leaf {
            stack.push(Task::BlocksFrom(items, offset + 1));
        }
        block_step(item, stack, out);
        if !leaf {
            return;
        }
        if out.len() >= flush_limit && offset + 1 < items.len() {
            stack.push(Task::BlocksFrom(items, offset + 1));
            return;
        }
    }
}

fn block_step<'a>(block: &'a Block, stack: &mut Vec<Task<'a>>, out: &mut String) {
    use Task as T;
    match block {
        Block::Plain(inlines) => with_content(stack, out, "Plain", T::Inlines(inlines)),
        Block::Para(inlines) => with_content(stack, out, "Para", T::Inlines(inlines)),
        Block::LineBlock(lines) => with_content(stack, out, "LineBlock", T::InlineLists(lines)),
        Block::CodeBlock(b) => {
            if !attr_has_long_text(&b.0) {
                leaf_pair(stack, out, "CodeBlock", &b.0, &b.1);
            } else {
                constructor(stack, out, "CodeBlock", &[T::Attr(&b.0), T::Str(&b.1)]);
            }
        }
        Block::RawBlock(b) => {
            if b.0.0.len() <= STRING_PART {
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
        Block::Figure(b) => constructor(
            stack,
            out,
            "Figure",
            &[T::Attr(&b.0), T::Caption(&b.1), T::Blocks(&b.2)],
        ),
        Block::Div(b) => constructor(stack, out, "Div", &[T::Attr(&b.0), T::Blocks(&b.1)]),
    }
}

fn inline_step<'a>(inline: &'a Inline, stack: &mut Vec<Task<'a>>, out: &mut String) {
    use Task as T;
    match inline {
        Inline::Str(text) => {
            out.push_str("{\"t\":\"Str\",\"c\":");
            text_then(stack, out, text, "}");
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
            if !attr_has_long_text(&b.0) {
                leaf_pair(stack, out, "Code", &b.0, &b.1);
            } else {
                constructor(stack, out, "Code", &[T::Attr(&b.0), T::Str(&b.1)]);
            }
        }
        Inline::Space => out.push_str("{\"t\":\"Space\"}"),
        Inline::SoftBreak => out.push_str("{\"t\":\"SoftBreak\"}"),
        Inline::LineBreak => out.push_str("{\"t\":\"LineBreak\"}"),
        Inline::Math(kind, text) => leaf_pair(stack, out, "Math", kind, text),
        Inline::RawInline(b) => {
            if b.0.0.len() <= STRING_PART {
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
                fn encode(&self, out: &mut String) {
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
    fn encode(&self, out: &mut String) {
        run(Task::MetaMap(&self.0), out);
    }
}

impl Encode for Pandoc {
    fn encode(&self, out: &mut String) {
        // The callback never fails, so the result is always `Ok`.
        let _ = encode_pandoc(self, out, usize::MAX, |_| Ok(()));
    }
}

/// The buffer size from which [`encode_pandoc_to`] writes to its sink.
const FLUSH_SIZE: usize = 64 << 10;

/// Writes the JSON text of `doc` to `writer` in pieces of about 64 KiB, so
/// that the whole text is never in memory. The bytes are those of
/// [`Encode::encode`].
pub(super) fn encode_pandoc_to<W: std::io::Write + ?Sized>(
    doc: &Pandoc,
    writer: &mut W,
) -> std::io::Result<()> {
    let mut out = String::with_capacity(FLUSH_SIZE + STRING_PART + 1024);
    encode_pandoc(doc, &mut out, FLUSH_SIZE, |out| {
        if out.len() >= FLUSH_SIZE {
            writer.write_all(out.as_bytes())?;
            out.clear();
        }
        Ok(())
    })?;
    writer.write_all(out.as_bytes())
}

const _: () = assert!(
    API_VERSION[0] == 1 && API_VERSION[1] == 23 && API_VERSION[2] == 1 && API_VERSION[3] == 2
);

/// Appends the JSON text of `doc` to `out`, and calls `flush` after each
/// step of the encoder.
fn encode_pandoc(
    doc: &Pandoc,
    out: &mut String,
    flush_limit: usize,
    mut flush: impl FnMut(&mut String) -> std::io::Result<()>,
) -> std::io::Result<()> {
    let mut stack = if doc.meta.0.is_empty() {
        out.push_str("{\"pandoc-api-version\":[1,23,1,2],\"meta\":{},\"blocks\":");
        vec![Task::Lit("}"), Task::Blocks(&doc.blocks)]
    } else {
        out.push_str("{\"pandoc-api-version\":[1,23,1,2],\"meta\":");
        vec![
            Task::Lit("}"),
            Task::Blocks(&doc.blocks),
            Task::Lit(",\"blocks\":"),
            Task::MetaMap(&doc.meta.0),
        ]
    };
    while let Some(task) = stack.pop() {
        step(task, &mut stack, out, flush_limit);
        flush(out)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn json<T: Encode + ?Sized>(value: &T) -> String {
        let mut out = String::new();
        value.encode(&mut out);
        out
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
        assert_eq!(
            json(&Text::from(
                "a\u{1}\u{1f}\u{7f}\u{8}\u{c}\n\t<>&\u{e9}/\\\"\r"
            )),
            "\"a\\u0001\\u001f\u{7f}\\u0008\\u000c\\n\\t<>&\u{e9}/\\\\\\\"\\r\""
        );
    }
}

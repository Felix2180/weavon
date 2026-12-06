//! The PDF file structure: the cross-reference sections, the indirect
//! objects, the object streams and the page tree.
//!
//! The reader supports classic `xref` tables and PDF 1.5 cross-reference
//! streams. It follows `/Prev` chains with cycle detection. When the
//! cross-reference data is broken, it scans the file for objects one
//! time. Fixed limits bound the work and the memory for hostile input,
//! also when the caller sets no deadline. The object cache keeps each
//! object and each failure, so a lookup does each parse one time only.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use weavon_ast::SortCold as _;

use weavon_core::Context;

use crate::PdfResult as Result;

use super::budget::{MAX_CMAP_TEXT, MAX_FONT_WORK, Steps};
use super::filters::{self, FilterError};
use super::parser::{Dict, Object, Parser, Stream, Token, find, parse_error, rfind};

/// The largest input that the reader accepts, also when the context limit
/// is higher.
pub(crate) const MAX_INPUT: usize = 256 << 20;
/// The largest decoded size of one stream.
pub(crate) const MAX_STREAM: usize = 16 << 20;
/// The largest decoded size of all streams of one document.
pub(crate) const MAX_DECODED: usize = 64 << 20;
/// The largest number of sections in a `/Prev` chain.
const MAX_XREF_SECTIONS: usize = 64;
/// The largest number of cross-reference entries.
const MAX_ENTRIES: usize = 1 << 20;
/// The largest number of indirect objects that the reader loads.
const MAX_OBJECTS: usize = 1 << 20;
/// The largest number of pages.
pub(crate) const MAX_PAGES: usize = 10_000;
/// The largest number of page tree nodes.
const MAX_PAGE_NODES: usize = 100_000;
/// The largest depth of the page tree.
const MAX_PAGE_DEPTH: usize = 64;
/// The object parser can lex each byte of the file and of the decoded
/// streams this number of times. A valid file parses each object one
/// time. Hostile input with objects that do not end cannot make the work
/// quadratic.
const LEX_FACTOR: usize = 4;
/// The bytes that the object parser can lex in addition.
const LEX_BASE: usize = 1 << 20;

#[derive(Clone, Copy, Debug)]
enum Entry {
    /// An object at a byte offset.
    Offset(usize),
    /// An object in an object stream: the stream number and the index.
    Packed { stream: u32, index: usize },
}

/// A decoded object stream.
struct ObjectStream {
    data: Vec<u8>,
    first: usize,
    /// The object number and the offset after `/First` of each object.
    objects: Vec<(u32, usize)>,
    /// The index in `objects` of each object number.
    index: HashMap<u32, usize>,
}

/// One page of the page tree with its inherited attributes.
pub(crate) struct Page {
    /// The object number of the page dictionary.
    pub(crate) id: Option<u32>,
    pub(crate) dict: Rc<Dict>,
    pub(crate) resources: Rc<Dict>,
    /// The media box: lower-left x, lower-left y, upper-right x and
    /// upper-right y.
    pub(crate) media_box: [f64; 4],
}

/// An open PDF file.
pub(crate) struct Document<'a> {
    bytes: &'a [u8],
    context: &'a Context,
    max_depth: usize,
    header_offset: usize,
    entries: crate::U32Map<Entry>,
    pub(crate) trailer: Dict,
    /// Each loaded object, or the error of its parse.
    cache: crate::U32Map<Result<Object>>,
    object_streams: crate::U32Map<Rc<ObjectStream>>,
    resolving: Vec<u32>,
    loaded: usize,
    /// The bytes that all streams can still decode to.
    decode_budget: usize,
    /// The bytes that the object parser lexed.
    lexed: usize,
    /// The known `endstream` positions, sorted by key: the first `endstream` at or
    /// after each key, or `None` when the file has no `endstream` there.
    endstreams: Vec<(usize, Option<usize>)>,
    /// The CMap and width entries that all fonts can still process.
    pub(crate) font_work: usize,
    /// The bytes of text that all `/ToUnicode` CMaps can still keep.
    pub(crate) cmap_text: usize,
}

fn empty_dict() -> Rc<Dict> {
    Rc::new(Dict::new())
}

/// One cross-reference section.
struct Section {
    trailer: Dict,
    prev: Option<usize>,
    xref_stream: Option<usize>,
}

impl<'a> Document<'a> {
    /// Opens a file. Returns an error for input that is not PDF, for
    /// encrypted files and for files above the size limits.
    pub(crate) fn open(bytes: &'a [u8], context: &'a Context) -> Result<Self> {
        let document = Self::open_raw(bytes, context)?;
        if document.is_encrypted() {
            return Err(parse_error("encrypted PDF files are not supported"));
        }
        Ok(document)
    }

    /// Opens a file without rejecting `/Encrypt`, so compliance checkers can
    /// inspect the trailer and report encryption as a structured failure.
    pub(crate) fn open_raw(bytes: &'a [u8], context: &'a Context) -> Result<Self> {
        if bytes.len() as u64 > context.limits.max_input_size || bytes.len() > MAX_INPUT {
            return Err(parse_error(format!(
                "the input exceeds {} bytes",
                context.limits.max_input_size.min(MAX_INPUT as u64)
            )));
        }
        let head = &bytes[..bytes.len().min(1024)];
        let Some(header_offset) = find(head, b"%PDF-", 0) else {
            return Err(parse_error("the input is not a PDF file: no %PDF- header"));
        };
        let mut document = Document {
            bytes,
            context,
            max_depth: context.limits.max_nesting_depth.clamp(1, 64),
            header_offset,
            entries: crate::U32Map::new(),
            trailer: Dict::new(),
            cache: crate::U32Map::new(),
            object_streams: crate::U32Map::new(),
            resolving: Vec::new(),
            loaded: 0,
            decode_budget: MAX_DECODED,
            lexed: 0,
            endstreams: Vec::new(),
            font_work: MAX_FONT_WORK,
            cmap_text: MAX_CMAP_TEXT,
        };
        if !document.read_xref()? || !document.trailer.contains_key("Root") {
            document.reconstruct()?;
        }
        if !document.trailer.contains_key("Root") {
            return Err(parse_error("the file has no document catalog"));
        }
        Ok(document)
    }

    /// Returns `true` when the trailer contains a non-null `/Encrypt` entry.
    pub(crate) fn is_encrypted(&self) -> bool {
        self.trailer
            .get("Encrypt")
            .is_some_and(|encrypt| !encrypt.is_null())
    }

    /// Returns the raw byte slice of a stream object in the file.
    pub(crate) fn raw_stream_bytes(&self, stream: &Stream) -> &'a [u8] {
        self.bytes.get(stream.data.clone()).unwrap_or_default()
    }

    pub(crate) fn max_depth(&self) -> usize {
        self.max_depth
    }

    pub(crate) fn check_deadline(&self) -> Result<()> {
        Ok(self.context.check_deadline()?)
    }

    /// Returns a step count for the work of one font: at most `max` steps,
    /// and at most the font work that the document has left.
    pub(crate) fn font_steps(&self, max: usize) -> Steps<'a> {
        Steps::new(self.font_work.min(max), Some(self.context))
    }

    /// Takes the steps of `steps` from the font work of the document.
    pub(crate) fn spend_font_steps(&mut self, steps: &Steps<'_>) {
        self.font_work = self.font_work.saturating_sub(steps.done());
    }

    /// Returns the number of source bytes so far: the file and the
    /// decoded streams.
    pub(crate) fn source_bytes(&self) -> usize {
        let decoded = MAX_DECODED - self.decode_budget;
        self.bytes.len().saturating_add(decoded)
    }

    fn lex_limit(&self) -> usize {
        LEX_FACTOR
            .saturating_mul(self.source_bytes())
            .saturating_add(LEX_BASE)
    }

    /// Returns an error when the object parser has used its work.
    fn check_lexed(&self) -> Result<()> {
        if self.lexed > self.lex_limit() {
            return Err(parse_error(format!(
                "the objects need more parse work than {} times the file size",
                LEX_FACTOR
            )));
        }
        Ok(())
    }

    /// Adds the bytes from `from` to `to` to the parse work.
    fn charge_lexed(&mut self, from: usize, to: usize) -> Result<()> {
        self.lexed = self.lexed.saturating_add(to.saturating_sub(from));
        self.check_lexed()
    }

    /// Returns the first `endstream` at or after `start`. Each byte of
    /// the file is searched at most one time, also for many streams with
    /// a wrong `/Length`.
    fn endstream_after(&mut self, start: usize) -> Option<usize> {
        let pos = self.endstreams.partition_point(|&(k, _)| k <= start);
        if let Some(&(_, found)) = pos.checked_sub(1).and_then(|i| self.endstreams.get(i))
            && found.is_none_or(|found| start <= found)
        {
            return found;
        }
        let bytes = self.bytes;
        let later = self.endstreams.get(pos).copied();
        let found = match later {
            // No `endstream` starts in `from..found`, so the search stops
            // before `from`.
            Some((from, found)) => {
                let end = from.saturating_add(b"endstream".len() - 1).min(bytes.len());
                find(bytes.get(..end).unwrap_or(bytes), b"endstream", start).or(found)
            }
            None => find(bytes, b"endstream", start),
        };
        if let Some(prev) = pos.checked_sub(1).and_then(|i| self.endstreams.get_mut(i))
            && prev.0 == start
        {
            prev.1 = found;
        } else {
            self.endstreams.insert(pos, (start, found));
        }
        found
    }

    // Cross-reference data.

    /// Reads the cross-reference chain. Returns `false` when the data is
    /// broken, so the caller scans the file instead. A cycle and a chain
    /// that is too long are errors.
    fn read_xref(&mut self) -> Result<bool> {
        let tail_start = self.bytes.len().saturating_sub(1024);
        let Some(position) = rfind(
            self.bytes.get(tail_start..).unwrap_or_default(),
            b"startxref",
        ) else {
            return Ok(false);
        };
        let mut parser = Parser::new(self.bytes, tail_start + position + 9, 1);
        let Ok(Some(Token::Int(start))) = parser.lexer.next() else {
            return Ok(false);
        };
        let Ok(mut offset) = usize::try_from(start) else {
            return Ok(false);
        };
        let mut visited = HashSet::new();
        let mut streams_seen = HashSet::new();
        let mut first = true;
        loop {
            self.check_deadline()?;
            if !visited.insert(offset) {
                return Err(parse_error("the cross-reference /Prev chain has a cycle"));
            }
            if visited.len() > MAX_XREF_SECTIONS {
                return Err(parse_error(format!(
                    "the cross-reference /Prev chain has more than {MAX_XREF_SECTIONS} sections"
                )));
            }
            let section = match self.read_section_at(offset) {
                Some(section) => section,
                None if first => return Ok(false),
                None => break,
            };
            first = false;
            if let Some(stream) = section.xref_stream
                && streams_seen.insert(stream)
            {
                let _ = self.read_section_at(stream);
            }
            for (key, value) in section.trailer {
                self.trailer.insert_if_absent(key, value);
            }
            match section.prev {
                Some(prev) => offset = prev,
                None => break,
            }
        }
        Ok(true)
    }

    fn read_section_at(&mut self, offset: usize) -> Option<Section> {
        if let Some(section) = self.read_section(offset) {
            return Some(section);
        }
        if self.header_offset > 0 {
            return self.read_section(offset.checked_add(self.header_offset)?);
        }
        None
    }

    fn read_section(&mut self, offset: usize) -> Option<Section> {
        let mut parser = Parser::new(self.bytes, offset, self.max_depth);
        parser.lexer.skip_white();
        if self.bytes.get(parser.lexer.pos..)?.starts_with(b"xref") {
            parser.lexer.pos += 4;
            return self.read_table(parser);
        }
        let Object::Stream(stream) = self.parse_indirect_at(offset, None).ok()? else {
            return None;
        };
        if stream.dict.get("Type").and_then(Object::as_name) != Some("XRef") {
            return None;
        }
        self.read_xref_stream(&stream).ok()?;
        Some(section_of((*stream.dict).clone()))
    }

    fn insert_entry(&mut self, id: u32, entry: Entry) -> Option<()> {
        if self.entries.len() >= MAX_ENTRIES {
            return None;
        }
        self.entries.insert_if_absent(id, entry);
        Some(())
    }

    fn read_table(&mut self, mut parser: Parser<'a>) -> Option<Section> {
        let start = parser.lexer.pos;
        let section = self.read_table_body(&mut parser);
        self.charge_lexed(start, parser.lexer.pos).ok()?;
        section
    }

    fn read_table_body(&mut self, parser: &mut Parser<'a>) -> Option<Section> {
        loop {
            match parser.lexer.next().ok()?? {
                Token::Keyword(b"trailer") => {
                    let Object::Dict(trailer) = parser.object().ok()? else {
                        return None;
                    };
                    return Some(section_of(Rc::unwrap_or_clone(trailer)));
                }
                Token::Int(start) => {
                    let Some(Token::Int(count)) = parser.lexer.next().ok()? else {
                        return None;
                    };
                    let start = u32::try_from(start).ok()?;
                    let count = usize::try_from(count).ok()?;
                    // Each entry has at least six bytes.
                    if count > self.bytes.len() / 6 {
                        return None;
                    }
                    for index in 0..count {
                        if index % 4096 == 4095 {
                            self.check_deadline().ok()?;
                        }
                        let Some(Token::Int(offset)) = parser.lexer.next().ok()? else {
                            return None;
                        };
                        let Some(Token::Int(_)) = parser.lexer.next().ok()? else {
                            return None;
                        };
                        let Some(Token::Keyword(kind)) = parser.lexer.next().ok()? else {
                            return None;
                        };
                        let id = start.checked_add(u32::try_from(index).ok()?)?;
                        if kind == b"n"
                            && let Ok(offset) = usize::try_from(offset)
                            && offset > 0
                        {
                            self.insert_entry(id, Entry::Offset(offset))?;
                        }
                    }
                }
                _ => return None,
            }
        }
    }

    fn read_xref_stream(&mut self, stream: &Stream) -> Result<()> {
        let data = self.decode_strict(stream)?;
        let widths: Vec<usize> = stream
            .dict
            .get("W")
            .and_then(Object::as_array)
            .unwrap_or_default()
            .iter()
            .map(|width| width.as_i64().and_then(|w| usize::try_from(w).ok()))
            .collect::<Option<_>>()
            .ok_or_else(|| parse_error("the cross-reference stream /W is not valid"))?;
        if widths.len() != 3 || widths.iter().any(|&width| width > 8) {
            return Err(parse_error("the cross-reference stream /W is not valid"));
        }
        let row = widths.iter().sum::<usize>();
        if row == 0 {
            return Err(parse_error("the cross-reference stream /W is empty"));
        }
        let size = stream
            .dict
            .get("Size")
            .and_then(Object::as_i64)
            .unwrap_or(0);
        let index = match stream.dict.get("Index").and_then(Object::as_array) {
            Some(index) => index.iter().filter_map(Object::as_i64).collect(),
            None => vec![0, size],
        };
        let mut position = 0usize;
        for pair in index.chunks(2) {
            let [start, count] = pair else { break };
            let (Ok(start), Ok(count)) = (u32::try_from(*start), usize::try_from(*count)) else {
                break;
            };
            for offset in 0..count {
                let Some(fields) = data.get(position..position + row) else {
                    return Ok(());
                };
                position += row;
                let Some((kind, rest)) = fields.split_at_checked(widths[0]) else {
                    return Ok(());
                };
                let Some((second, third)) = rest.split_at_checked(widths[1]) else {
                    return Ok(());
                };
                let kind = if widths[0] == 0 { 1 } else { be(kind) };
                let Some(id) = u32::try_from(offset)
                    .ok()
                    .and_then(|o| start.checked_add(o))
                else {
                    break;
                };
                let entry = match kind {
                    1 => usize::try_from(be(second)).ok().map(Entry::Offset),
                    2 => u32::try_from(be(second)).ok().map(|stream| Entry::Packed {
                        stream,
                        index: usize::try_from(be(third)).unwrap_or(usize::MAX),
                    }),
                    _ => None,
                };
                if let Some(entry) = entry
                    && self.insert_entry(id, entry).is_none()
                {
                    return Ok(());
                }
            }
        }
        Ok(())
    }

    /// Scans the whole file for `n g obj` and `trailer`, for files with
    /// broken cross-reference data. Each scan reads each byte one time.
    fn reconstruct(&mut self) -> Result<()> {
        self.entries.clear();
        self.cache.clear();
        let mut found: HashMap<u32, usize> = HashMap::new();
        let mut trailer = Dict::new();
        let bytes = self.bytes;
        let mut position = 0usize;
        let mut scans = 0usize;
        while let Some(at) = find(bytes, b"obj", position) {
            position = at + 3;
            scans += 1;
            if scans.is_multiple_of(1024) {
                self.check_deadline()?;
            }
            if bytes
                .get(at + 3)
                .is_some_and(|&b| !super::parser::is_white(b) && !super::parser::is_delimiter(b))
            {
                continue;
            }
            if let Some((id, start)) = object_header_before(bytes, at)
                && found.len() < MAX_ENTRIES
            {
                found.insert(id, start);
            }
        }
        let mut position = 0usize;
        let mut scans = 0usize;
        while let Some(at) = find(bytes, b"trailer", position) {
            scans += 1;
            if scans.is_multiple_of(1024) {
                self.check_deadline()?;
            }
            position = at + 7;
            let mut parser = Parser::new(bytes, position, self.max_depth);
            parser.lexer.skip_white();
            // The scan goes on after the bytes that the parser read, also
            // after white space, a comment or a dictionary that is not
            // valid. So no byte is read two times.
            position = position.max(parser.lexer.pos);
            if !bytes
                .get(parser.lexer.pos..)
                .is_some_and(|s| s.starts_with(b"<<"))
            {
                continue;
            }
            let result = parser.object();
            position = position.max(parser.lexer.pos);
            if let Ok(Object::Dict(dict)) = result {
                trailer.extend(Rc::unwrap_or_clone(dict));
            }
        }
        for (id, offset) in found {
            self.entries.insert(id, Entry::Offset(offset));
        }
        let mut ids: Vec<u32> = self.entries.keys().collect();
        ids.sort_cold();
        for (count, &id) in ids.iter().enumerate() {
            if count % 256 == 255 {
                self.check_deadline()?;
            }
            let Ok(object) = self.get(id) else { continue };
            let Some(dict) = object.as_dict() else {
                continue;
            };
            match dict.get("Type").and_then(Object::as_name) {
                Some("ObjStm") => {
                    if let Ok(stream) = self.object_stream(id) {
                        for (index, &(packed, _)) in stream.objects.iter().enumerate() {
                            self.entries
                                .insert_if_absent(packed, Entry::Packed { stream: id, index });
                        }
                    }
                }
                Some("XRef") => {
                    for key in ["Root", "Info", "Encrypt"] {
                        if let Some(value) = dict.get(key) {
                            trailer.insert_if_absent(key.to_owned(), value.clone());
                        }
                    }
                }
                _ => {}
            }
        }
        if !trailer.contains_key("Root") {
            let mut ids: Vec<u32> = self.entries.keys().collect();
            ids.sort_cold();
            for (count, id) in ids.into_iter().enumerate() {
                if count % 256 == 255 {
                    self.check_deadline()?;
                }
                let Ok(object) = self.get(id) else { continue };
                if object
                    .as_dict()
                    .and_then(|dict| dict.get("Type"))
                    .and_then(Object::as_name)
                    == Some("Catalog")
                {
                    trailer.insert("Root".into(), Object::Ref(id, 0));
                    break;
                }
            }
        }
        self.trailer = trailer;
        Ok(())
    }

    // Objects.

    /// Returns indirect object `id`. A missing object is `null`. The cache
    /// keeps each result, an error too, so the next lookup of the same
    /// object does no work.
    pub(crate) fn get(&mut self, id: u32) -> Result<Object> {
        if let Some(cached) = self.cache.get(&id) {
            return cached.clone();
        }
        if self.resolving.contains(&id) {
            return Err(parse_error(format!("object {id} refers to itself")));
        }
        let Some(entry) = self.entries.get(&id).copied() else {
            return Ok(Object::Null);
        };
        self.loaded += 1;
        if self.loaded > MAX_OBJECTS {
            return Err(parse_error(format!(
                "the file has more than {MAX_OBJECTS} indirect objects"
            )));
        }
        if self.resolving.len() >= 32 {
            return Err(parse_error("indirect objects nest too deeply"));
        }
        self.resolving.push(id);
        let result = match entry {
            Entry::Offset(offset) => self.parse_indirect_at(offset, Some(id)).or_else(|error| {
                match offset.checked_add(self.header_offset) {
                    Some(moved) if self.header_offset > 0 => {
                        self.parse_indirect_at(moved, Some(id))
                    }
                    _ => Err(error),
                }
            }),
            Entry::Packed { stream, index } => self.packed(stream, index, id),
        };
        self.resolving.pop();
        self.cache.insert(id, result.clone());
        result
    }

    /// Returns the object that `object` refers to, or a copy of `object`.
    pub(crate) fn resolve(&mut self, object: &Object) -> Result<Object> {
        let mut current = object.clone();
        for _ in 0..8 {
            match current {
                Object::Ref(id, _) => current = self.get(id)?,
                other => return Ok(other),
            }
        }
        Ok(Object::Null)
    }

    /// Returns the resolved value of `key` in `dict`, or `null`.
    pub(crate) fn lookup(&mut self, dict: &Dict, key: &str) -> Result<Object> {
        match dict.get(key) {
            Some(value) => self.resolve(value),
            None => Ok(Object::Null),
        }
    }

    /// Returns the resolved dictionary of `key` in `dict`, or an empty
    /// dictionary.
    pub(crate) fn lookup_dict(&mut self, dict: &Dict, key: &str) -> Result<Rc<Dict>> {
        Ok(self
            .lookup(dict, key)?
            .shared_dict()
            .cloned()
            .unwrap_or_else(empty_dict))
    }

    fn parse_indirect_at(&mut self, offset: usize, expect: Option<u32>) -> Result<Object> {
        if offset >= self.bytes.len() {
            return Err(parse_error("an object offset is outside the file"));
        }
        self.check_lexed()?;
        let bytes = self.bytes;
        let mut parser = Parser::new(bytes, offset, self.max_depth);
        let header = (
            parser.lexer.next(),
            parser.lexer.next(),
            parser.lexer.next(),
        );
        let object = match header {
            (
                Ok(Some(Token::Int(id))),
                Ok(Some(Token::Int(_))),
                Ok(Some(Token::Keyword(b"obj"))),
            ) => {
                if expect.is_some_and(|expect| i64::from(expect) != id) {
                    Err(parse_error("an object number does not match"))
                } else {
                    parser.object()
                }
            }
            _ => Err(parse_error("an object header is not valid")),
        };
        self.charge_lexed(offset, parser.lexer.pos)?;
        let object = object?;
        let Object::Dict(dict) = object else {
            return Ok(object);
        };
        let mut position = parser.lexer.pos;
        while bytes
            .get(position)
            .is_some_and(|&b| super::parser::is_white(b))
        {
            position += 1;
        }
        if !bytes
            .get(position..)
            .is_some_and(|s| s.starts_with(b"stream"))
        {
            return Ok(Object::Dict(dict));
        }
        position += 6;
        if bytes.get(position) == Some(&b'\r') {
            position += 1;
        }
        if bytes.get(position) == Some(&b'\n') {
            position += 1;
        }
        let start = position;
        let length = match dict.get("Length") {
            Some(Object::Ref(id, _)) => {
                let id = *id;
                self.get(id).ok().and_then(|length| length.as_i64())
            }
            Some(length) => length.as_i64(),
            None => None,
        };
        let declared = length
            .and_then(|length| usize::try_from(length).ok())
            .and_then(|length| start.checked_add(length))
            .filter(|&end| end <= bytes.len())
            .filter(|&end| {
                let mut after = end;
                while bytes
                    .get(after)
                    .is_some_and(|&b| super::parser::is_white(b))
                {
                    after += 1;
                }
                bytes
                    .get(after..)
                    .is_some_and(|s| s.starts_with(b"endstream"))
            });
        let end = match declared {
            Some(end) => end,
            None => {
                let Some(mut end) = self.endstream_after(start) else {
                    return Err(parse_error("a stream has no endstream"));
                };
                if end > start && bytes.get(end - 1) == Some(&b'\n') {
                    end -= 1;
                }
                if end > start && bytes.get(end - 1) == Some(&b'\r') {
                    end -= 1;
                }
                end
            }
        };
        Ok(Object::Stream(Rc::new(Stream {
            dict,
            data: start..end,
        })))
    }

    fn object_stream(&mut self, id: u32) -> Result<Rc<ObjectStream>> {
        if let Some(stream) = self.object_streams.get(&id) {
            return Ok(Rc::clone(stream));
        }
        let Object::Stream(stream) = self.get(id)? else {
            return Err(parse_error("an object stream is not a stream"));
        };
        let count = stream.dict.get("N").and_then(Object::as_i64).unwrap_or(0);
        let first = stream
            .dict
            .get("First")
            .and_then(Object::as_i64)
            .unwrap_or(0);
        let data = self.decode_strict(&stream)?;
        let (Ok(count), Ok(first)) = (usize::try_from(count), usize::try_from(first)) else {
            return Err(parse_error("an object stream header is not valid"));
        };
        if first > data.len() || count > data.len() / 2 + 1 {
            return Err(parse_error("an object stream header is not valid"));
        }
        let Some(head) = data.get(..first) else {
            return Err(parse_error("an object stream header is not valid"));
        };
        let mut parser = Parser::new(head, 0, 1);
        let mut objects = Vec::new();
        let mut index = HashMap::new();
        for _ in 0..count {
            let (Ok(Some(Token::Int(packed))), Ok(Some(Token::Int(offset)))) =
                (parser.lexer.next(), parser.lexer.next())
            else {
                break;
            };
            let (Ok(packed), Ok(offset)) = (u32::try_from(packed), usize::try_from(offset)) else {
                break;
            };
            index.entry(packed).or_insert(objects.len());
            objects.push((packed, offset));
        }
        let stream = Rc::new(ObjectStream {
            data,
            first,
            objects,
            index,
        });
        self.object_streams.insert(id, Rc::clone(&stream));
        Ok(stream)
    }

    fn packed(&mut self, stream: u32, index: usize, id: u32) -> Result<Object> {
        let stream = self.object_stream(stream)?;
        let offset = match stream.objects.get(index) {
            Some(&(packed, offset)) if packed == id => offset,
            _ => match stream.index.get(&id).and_then(|&f| stream.objects.get(f)) {
                Some(&(_, offset)) => offset,
                None => return Ok(Object::Null),
            },
        };
        let start = stream.first.saturating_add(offset);
        if start >= stream.data.len() {
            return Err(parse_error("an object stream offset is not valid"));
        }
        self.check_lexed()?;
        let mut parser = Parser::new(&stream.data, start, self.max_depth);
        let object = parser.object();
        self.charge_lexed(start, parser.lexer.pos)?;
        object
    }

    // Streams.

    /// Decodes a stream. The outer error is a limit or the deadline. The
    /// inner error is a filter that is not supported or data that is not
    /// valid: the caller can skip the stream.
    pub(crate) fn decode_stream(
        &mut self,
        stream: &Stream,
    ) -> Result<std::result::Result<Vec<u8>, String>> {
        self.check_deadline()?;
        let raw = self.bytes.get(stream.data.clone()).unwrap_or_default();
        let mut filters = Vec::new();
        match self.lookup(&stream.dict, "Filter")? {
            Object::Name(name) => filters.push(name),
            Object::Array(items) => {
                for item in items.iter().take(filters::MAX_FILTERS + 1) {
                    if let Object::Name(name) = self.resolve(item)? {
                        filters.push(name);
                    }
                }
            }
            _ => {}
        }
        let mut parms = Vec::new();
        let parms_object = match stream.dict.get("DecodeParms") {
            Some(_) => self.lookup(&stream.dict, "DecodeParms")?,
            None => self.lookup(&stream.dict, "DP")?,
        };
        match parms_object {
            Object::Dict(dict) => parms.push(Some(self.resolve_values(&dict)?)),
            Object::Array(items) => {
                for item in items.iter().take(filters::MAX_FILTERS) {
                    parms.push(match self.resolve(item)? {
                        Object::Dict(dict) => Some(self.resolve_values(&dict)?),
                        _ => None,
                    });
                }
            }
            _ => {}
        }
        match filters::decode(raw, &filters, &parms, MAX_STREAM, &mut self.decode_budget) {
            Ok(data) => Ok(Ok(data)),
            Err(FilterError::Limit) => Err(parse_error(format!(
                "a stream decodes to more than {} bytes, or all streams to more than {} bytes",
                MAX_STREAM, MAX_DECODED
            ))),
            Err(FilterError::Other(message)) => Ok(Err(message)),
        }
    }

    /// Decodes a stream. Each failure is an error.
    pub(crate) fn decode_strict(&mut self, stream: &Stream) -> Result<Vec<u8>> {
        self.decode_stream(stream)?.map_err(parse_error)
    }

    fn resolve_values(&mut self, dict: &Dict) -> Result<Dict> {
        let mut out = Dict::new();
        for (key, value) in dict {
            let value = self.resolve(value)?;
            out.insert(key.clone(), value);
        }
        Ok(out)
    }

    // Document parts.

    /// Returns the document catalog.
    pub(crate) fn catalog(&mut self) -> Result<Rc<Dict>> {
        let root = self.trailer.get("Root").cloned().unwrap_or(Object::Null);
        match self.resolve(&root)? {
            Object::Dict(dict) => Ok(dict),
            _ => Err(parse_error("the document catalog is not a dictionary")),
        }
    }

    /// Returns the document information dictionary, if any.
    pub(crate) fn info(&mut self) -> Result<Option<Rc<Dict>>> {
        let info = self.trailer.get("Info").cloned().unwrap_or(Object::Null);
        Ok(match self.resolve(&info) {
            Ok(Object::Dict(dict)) => Some(dict),
            _ => None,
        })
    }

    /// Returns the pages in order. A cycle in the page tree is an error.
    ///
    /// Each node of the tree is one entry on the stack. The node limit
    /// applies before the kids of a node go on the stack. The inherited
    /// attributes are shared objects, so a node with many kids copies
    /// pointers only.
    pub(crate) fn pages(&mut self) -> Result<Vec<Page>> {
        #[derive(Clone, Default)]
        struct Inherited {
            resources: Option<Object>,
            media_box: Option<Object>,
        }
        let catalog = self.catalog()?;
        let Some(root) = catalog.get("Pages").cloned() else {
            return Err(parse_error("the document catalog has no /Pages tree"));
        };
        let mut pages = Vec::new();
        let mut visited = HashSet::new();
        let mut stack = vec![(root, Rc::new(Inherited::default()), 0usize)];
        let mut nodes = 0usize;
        let mut saw_valid_root = false;
        let mut declared_count: i64 = 0;
        while let Some((node, inherited, depth)) = stack.pop() {
            self.check_deadline()?;
            nodes += 1;
            if depth > MAX_PAGE_DEPTH {
                return Err(parse_error(format!(
                    "the page tree is deeper than {MAX_PAGE_DEPTH} levels"
                )));
            }
            let id = node.ref_id();
            if let Some(id) = id
                && !visited.insert(id)
            {
                return Err(parse_error("the /Pages tree has a cycle"));
            }
            let Some(dict) = self.resolve(&node)?.shared_dict().cloned() else {
                if depth == 0 {
                    return Err(parse_error(
                        "the /Pages root object is missing or not a dictionary",
                    ));
                }
                continue;
            };
            let mut inherited = inherited;
            if let Some(resources) = dict.get("Resources") {
                Rc::make_mut(&mut inherited).resources = Some(resources.clone());
            }
            if let Some(media_box) = dict.get("MediaBox") {
                Rc::make_mut(&mut inherited).media_box = Some(media_box.clone());
            }
            let kind = dict.get("Type").and_then(Object::as_name);
            let kids = dict.get("Kids").cloned();
            if depth == 0 {
                if kind != Some("Pages") && kind != Some("Page") && kids.is_none() {
                    return Err(parse_error(
                        "the /Pages root is not a valid page tree dictionary",
                    ));
                }
                saw_valid_root = true;
                declared_count = dict.get("Count").and_then(Object::as_i64).unwrap_or(0);
            }
            if kind == Some("Pages") || (kind != Some("Page") && kids.is_some()) {
                let kids = match kids {
                    Some(kids) => self.resolve(&kids)?,
                    None => {
                        if depth == 0 && declared_count > 0 {
                            return Err(parse_error(
                                "the /Pages root declares pages but has no /Kids array",
                            ));
                        }
                        Object::Null
                    }
                };
                let kids = match kids.as_array() {
                    Some(arr) => arr,
                    None if kids.is_null() => &[],
                    None => {
                        return Err(parse_error("the /Pages /Kids entry is not an array"));
                    }
                };
                if nodes + stack.len() + kids.len() > MAX_PAGE_NODES {
                    return Err(parse_error(format!(
                        "the page tree has more than {MAX_PAGE_NODES} nodes"
                    )));
                }
                for kid in kids.iter().rev() {
                    stack.push((kid.clone(), Rc::clone(&inherited), depth + 1));
                }
                continue;
            }
            if pages.len() >= MAX_PAGES {
                return Err(parse_error(format!(
                    "the document has more than {MAX_PAGES} pages"
                )));
            }
            let resources = match &inherited.resources {
                Some(resources) => match self.resolve(resources)? {
                    Object::Dict(dict) => dict,
                    _ => empty_dict(),
                },
                None => empty_dict(),
            };
            let media_box = match &inherited.media_box {
                Some(media_box) => self.rectangle(media_box)?,
                None => None,
            }
            .unwrap_or([0.0, 0.0, 612.0, 792.0]);
            pages.push(Page {
                id,
                dict,
                resources,
                media_box,
            });
        }
        if !saw_valid_root {
            return Err(parse_error("the /Pages tree is missing or invalid"));
        }
        Ok(pages)
    }

    fn rectangle(&mut self, object: &Object) -> Result<Option<[f64; 4]>> {
        let object = self.resolve(object)?;
        let Some(items) = object.as_array() else {
            return Ok(None);
        };
        if items.len() != 4 {
            return Ok(None);
        }
        let mut out = [0.0; 4];
        for (slot, item) in out.iter_mut().zip(items) {
            match self.resolve(item)?.as_f64() {
                Some(value) => *slot = value,
                None => return Ok(None),
            }
        }
        Ok(Some(out))
    }
}

fn section_of(trailer: Dict) -> Section {
    let offset = |key: &str| {
        trailer
            .get(key)
            .and_then(Object::as_i64)
            .and_then(|value| usize::try_from(value).ok())
    };
    Section {
        prev: offset("Prev"),
        xref_stream: offset("XRefStm"),
        trailer,
    }
}

/// Returns a big-endian unsigned number.
fn be(bytes: &[u8]) -> u64 {
    bytes
        .iter()
        .fold(0u64, |value, &byte| value << 8 | u64::from(byte))
}

/// Reads `n g` before the `obj` keyword at `at`. Returns the object
/// number and the offset of `n`.
fn object_header_before(bytes: &[u8], at: usize) -> Option<(u32, usize)> {
    let is_white = super::parser::is_white;
    let mut position = at;
    let skip_white = |position: &mut usize| {
        while let Some(&b) = position.checked_sub(1).and_then(|i| bytes.get(i)) {
            if !is_white(b) {
                break;
            }
            *position -= 1;
        }
    };
    let digits = |position: &mut usize| {
        let end = *position;
        while end - *position < 10
            && let Some(&b) = position.checked_sub(1).and_then(|i| bytes.get(i))
            && b.is_ascii_digit()
        {
            *position -= 1;
        }
        (*position < end).then_some((*position, end))
    };
    skip_white(&mut position);
    digits(&mut position)?;
    let before = position;
    skip_white(&mut position);
    if position == before {
        return None;
    }
    let (start, end) = digits(&mut position)?;
    if position
        .checked_sub(1)
        .and_then(|i| bytes.get(i))
        .is_some_and(|&b| !is_white(b))
    {
        return None;
    }
    let id = std::str::from_utf8(bytes.get(start..end)?)
        .ok()?
        .parse()
        .ok()?;
    Some((id, start))
}

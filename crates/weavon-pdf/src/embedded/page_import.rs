//! Imports the first page of a PDF file as a form XObject.
//!
//! The importer finds each object through the cross-reference table or
//! stream that `startxref` names, with the `/Prev` chain and the trailer,
//! and it reads object streams (`/ObjStm`). It walks
//! the page tree to the first page, decodes the page content, and copies
//! the objects that the page resources reach. Each copied reference gets a
//! new local number; the writer gives each local number an object number.
//! All work is bounded: the object count, the stream bytes and the nesting.

use std::collections::{HashMap, HashSet, VecDeque};
use std::fmt::Write as _;
use std::io::Read as _;

use flate2::read::ZlibDecoder;

/// The deepest nesting of arrays and dictionaries.
const MAX_DEPTH: usize = 64;

/// A PDF object. In an imported page, a reference holds a local number.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Obj {
    Null,
    Bool(bool),
    /// A number as the source wrote it.
    Num(String),
    /// A name without the slash, as raw bytes.
    Name(Vec<u8>),
    Str(Vec<u8>),
    Array(Vec<Obj>),
    Dict(Vec<(Vec<u8>, Obj)>),
    Ref(u32),
}

impl Obj {
    fn get(&self, key: &str) -> Option<&Obj> {
        match self {
            Obj::Dict(entries) => entries
                .iter()
                .find(|(name, _)| name == key.as_bytes())
                .map(|(_, value)| value),
            _ => None,
        }
    }

    fn is_name(&self, name: &str) -> bool {
        matches!(self, Obj::Name(bytes) if bytes == name.as_bytes())
    }

    fn number(&self) -> Option<f64> {
        match self {
            Obj::Num(text) => text.parse().ok(),
            _ => None,
        }
    }
}

/// A copied object: its value and, for a stream, its raw data.
#[derive(Debug)]
pub(super) struct Copied {
    pub(super) value: Obj,
    pub(super) stream: Option<Vec<u8>>,
}

/// The first page of a PDF file, ready for a form XObject.
#[derive(Debug)]
pub(super) struct ImportedPage {
    /// The crop box or the media box: x1, y1, x2, y2.
    pub(super) bbox: [f64; 4],
    /// The decoded page content.
    pub(super) content: Vec<u8>,
    /// The resource dictionary, with local references.
    pub(super) resources: Obj,
    /// The copied objects, by local number.
    pub(super) objects: Vec<Copied>,
}

impl ImportedPage {
    /// Writes an object as PDF syntax. `ids` has the object number of each
    /// local number.
    pub(super) fn serialize(&self, obj: &Obj, ids: &[u32]) -> String {
        let mut out = String::new();
        write_obj(&mut out, obj, ids);
        out
    }

    /// Writes a stream dictionary with a new `/Length`.
    pub(super) fn serialize_dict(&self, obj: &Obj, ids: &[u32], length: Option<usize>) -> String {
        let mut out = String::from("<<");
        if let Some(length) = length {
            let _ = write!(out, " /Length {length}");
        }
        if let Obj::Dict(entries) = obj {
            for (key, value) in entries {
                if length.is_some() && key == b"Length" {
                    continue;
                }
                out.push(' ');
                write_name(&mut out, key);
                out.push(' ');
                write_obj(&mut out, value, ids);
            }
        }
        out.push_str(" >>");
        out
    }
}

fn write_name(out: &mut String, name: &[u8]) {
    out.push('/');
    for &byte in name {
        if (0x21..=0x7E).contains(&byte) && !b"()<>[]{}/%#".contains(&byte) {
            out.push(char::from(byte));
        } else {
            let _ = write!(out, "#{byte:02X}");
        }
    }
}

fn write_obj(out: &mut String, obj: &Obj, ids: &[u32]) {
    match obj {
        Obj::Null => out.push_str("null"),
        Obj::Bool(value) => out.push_str(if *value { "true" } else { "false" }),
        Obj::Num(text) => out.push_str(text),
        Obj::Name(name) => write_name(out, name),
        Obj::Str(bytes) => {
            out.push('<');
            for byte in bytes {
                let _ = write!(out, "{byte:02X}");
            }
            out.push('>');
        }
        Obj::Array(items) => {
            out.push('[');
            for (index, item) in items.iter().enumerate() {
                if index > 0 {
                    out.push(' ');
                }
                write_obj(out, item, ids);
            }
            out.push(']');
        }
        Obj::Dict(entries) => {
            out.push_str("<<");
            for (key, value) in entries {
                out.push(' ');
                write_name(out, key);
                out.push(' ');
                write_obj(out, value, ids);
            }
            out.push_str(" >>");
        }
        Obj::Ref(local) => match ids.get(*local as usize) {
            Some(id) => {
                let _ = write!(out, "{id} 0 R");
            }
            None => out.push_str("null"),
        },
    }
}

/// The parser over the file bytes.
struct Parser<'a> {
    data: &'a [u8],
    pos: usize,
}

fn is_white(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t' | b'\n' | b'\r' | b'\x0C' | b'\0')
}

fn is_delimiter(byte: u8) -> bool {
    b"()<>[]{}/%".contains(&byte)
}

impl<'a> Parser<'a> {
    fn new(data: &'a [u8], pos: usize) -> Self {
        Parser { data, pos }
    }

    fn skip_white(&mut self) {
        while let Some(&byte) = self.data.get(self.pos) {
            if is_white(byte) {
                self.pos += 1;
            } else if byte == b'%' {
                while self
                    .data
                    .get(self.pos)
                    .is_some_and(|b| *b != b'\n' && *b != b'\r')
                {
                    self.pos += 1;
                }
            } else {
                break;
            }
        }
    }

    fn word(&mut self) -> &'a [u8] {
        let start = self.pos;
        while self
            .data
            .get(self.pos)
            .is_some_and(|b| !is_white(*b) && !is_delimiter(*b))
        {
            self.pos += 1;
        }
        &self.data[start..self.pos]
    }

    /// Reads an unsigned integer at the current position without moving
    /// past anything else.
    fn integer_ahead(&self, at: usize) -> Option<(u32, usize)> {
        let mut end = at;
        while self.data.get(end).is_some_and(u8::is_ascii_digit) {
            end += 1;
        }
        let text = std::str::from_utf8(self.data.get(at..end)?).ok()?;
        Some((text.parse().ok()?, end))
    }

    fn object(&mut self, depth: usize) -> Result<Obj, String> {
        if depth > MAX_DEPTH {
            return Err("the objects nest too deeply".into());
        }
        self.skip_white();
        let Some(&byte) = self.data.get(self.pos) else {
            return Err("the file ends in an object".into());
        };
        match byte {
            b'/' => {
                self.pos += 1;
                let raw = self.word();
                Ok(Obj::Name(unescape_name(raw)))
            }
            b'(' => self.literal().map(Obj::Str),
            b'<' if self.data.get(self.pos + 1) == Some(&b'<') => {
                self.pos += 2;
                let mut entries = Vec::new();
                loop {
                    self.skip_white();
                    match self.data.get(self.pos) {
                        Some(b'>') => {
                            self.pos += 2;
                            return Ok(Obj::Dict(entries));
                        }
                        Some(b'/') => {
                            self.pos += 1;
                            let key = unescape_name(self.word());
                            let value = self.object(depth + 1)?;
                            entries.push((key, value));
                        }
                        _ => return Err("a dictionary key is not a name".into()),
                    }
                }
            }
            b'<' => {
                self.pos += 1;
                let mut digits = Vec::new();
                while let Some(&b) = self.data.get(self.pos) {
                    self.pos += 1;
                    if b == b'>' {
                        break;
                    }
                    if let Some(value) = char::from(b).to_digit(16) {
                        digits.push(value as u8);
                    }
                }
                if digits.len() % 2 == 1 {
                    digits.push(0);
                }
                Ok(Obj::Str(
                    digits.chunks(2).map(|p| p[0] << 4 | p[1]).collect(),
                ))
            }
            b'[' => {
                self.pos += 1;
                let mut items = Vec::new();
                loop {
                    self.skip_white();
                    match self.data.get(self.pos) {
                        Some(b']') => {
                            self.pos += 1;
                            return Ok(Obj::Array(items));
                        }
                        None => return Err("the file ends in an array".into()),
                        _ => items.push(self.object(depth + 1)?),
                    }
                }
            }
            b'0'..=b'9' | b'+' | b'-' | b'.' => {
                let start = self.pos;
                let word = self.word();
                let text = std::str::from_utf8(word).map_err(|_| "a bad number")?;
                if text.parse::<f64>().is_err() {
                    return Err(format!("a bad number at byte {start}"));
                }
                // An integer pair before `R` is a reference.
                if let Ok(number) = text.parse::<u32>() {
                    let mut ahead = Parser::new(self.data, self.pos);
                    ahead.skip_white();
                    if let Some((_, end)) = ahead.integer_ahead(ahead.pos) {
                        ahead.pos = end;
                        ahead.skip_white();
                        if ahead.data.get(ahead.pos) == Some(&b'R')
                            && ahead
                                .data
                                .get(ahead.pos + 1)
                                .is_none_or(|b| is_white(*b) || is_delimiter(*b))
                        {
                            self.pos = ahead.pos + 1;
                            return Ok(Obj::Ref(number));
                        }
                    }
                }
                Ok(Obj::Num(text.to_owned()))
            }
            _ => match self.word() {
                b"true" => Ok(Obj::Bool(true)),
                b"false" => Ok(Obj::Bool(false)),
                b"null" => Ok(Obj::Null),
                _ => Err(format!("an unexpected token at byte {}", self.pos)),
            },
        }
    }

    fn literal(&mut self) -> Result<Vec<u8>, String> {
        self.pos += 1;
        let mut out = Vec::new();
        let mut depth = 1usize;
        while let Some(&byte) = self.data.get(self.pos) {
            self.pos += 1;
            match byte {
                b'(' => {
                    depth += 1;
                    out.push(byte);
                }
                b')' => {
                    depth -= 1;
                    if depth == 0 {
                        return Ok(out);
                    }
                    out.push(byte);
                }
                b'\\' => {
                    let Some(&next) = self.data.get(self.pos) else {
                        break;
                    };
                    self.pos += 1;
                    match next {
                        b'n' => out.push(b'\n'),
                        b'r' => out.push(b'\r'),
                        b't' => out.push(b'\t'),
                        b'b' => out.push(8),
                        b'f' => out.push(12),
                        b'0'..=b'7' => {
                            let mut value = u32::from(next - b'0');
                            for _ in 0..2 {
                                match self.data.get(self.pos) {
                                    Some(&d @ b'0'..=b'7') => {
                                        value = value * 8 + u32::from(d - b'0');
                                        self.pos += 1;
                                    }
                                    _ => break,
                                }
                            }
                            out.push((value & 0xFF) as u8);
                        }
                        b'\r' => {
                            if self.data.get(self.pos) == Some(&b'\n') {
                                self.pos += 1;
                            }
                        }
                        b'\n' => {}
                        other => out.push(other),
                    }
                }
                _ => out.push(byte),
            }
        }
        Err("the file ends in a string".into())
    }
}

fn unescape_name(raw: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(raw.len());
    let mut index = 0;
    while index < raw.len() {
        if raw[index] == b'#'
            && let Some(hex) = raw.get(index + 1..index + 3)
            && let Ok(value) = u8::from_str_radix(&String::from_utf8_lossy(hex), 16)
        {
            out.push(value);
            index += 3;
            continue;
        }
        out.push(raw[index]);
        index += 1;
    }
    out
}

/// Where an object is.
#[derive(Clone, Copy)]
enum Location {
    /// The byte offset of the `N G obj` header in the file.
    File(usize),
    /// The object with this index in the object stream with this number.
    Compressed { stream: u32, index: usize },
}

/// A decoded object stream: its bytes and the number and the byte offset
/// of each object in it.
struct ObjectStream {
    bytes: Vec<u8>,
    objects: Vec<(u32, usize)>,
}

/// The largest number of cross-reference sections that the importer reads
/// through the `/Prev` chain.
const MAX_XREF_SECTIONS: usize = 64;

/// The objects of a file, found through the cross-reference data.
struct Source<'a> {
    data: &'a [u8],
    /// The location of each object that is in use.
    index: HashMap<u32, Location>,
    /// The decoded object streams, by object number.
    streams: HashMap<u32, ObjectStream>,
    /// The `/Root` entry of the newest trailer.
    root: Obj,
    /// The decoded and copied bytes that the importer can still make.
    budget: usize,
}

impl<'a> Source<'a> {
    /// Reads the cross-reference sections from `startxref` through the
    /// `/Prev` chain, and the trailer. A damaged cross-reference section or
    /// trailer is an error: the importer never scans the bytes for object
    /// headers, which a stream can contain.
    fn open(data: &'a [u8], budget: usize) -> Result<Self, String> {
        let base = find(&data[..data.len().min(1024)], b"%PDF-", 0)
            .ok_or("the output is not a PDF file")?;
        let tail_start = data.len().saturating_sub(1024);
        let startxref = data[tail_start..]
            .windows(9)
            .rposition(|window| window == b"startxref")
            .map(|at| tail_start + at + 9)
            .ok_or("the file has no startxref")?;
        let mut parser = Parser::new(data, startxref);
        parser.skip_white();
        let (offset, _) = parser
            .integer_ahead(parser.pos)
            .ok_or("the startxref offset is not a number")?;
        let mut source = Source {
            data,
            index: HashMap::new(),
            streams: HashMap::new(),
            root: Obj::Null,
            budget,
        };
        let mut decided: HashSet<u32> = HashSet::new();
        let mut visited: HashSet<usize> = HashSet::new();
        let mut next = Some(base.saturating_add(offset as usize));
        while let Some(at) = next.take() {
            if !visited.insert(at) {
                break;
            }
            if visited.len() > MAX_XREF_SECTIONS {
                return Err("the file has too many cross-reference sections".into());
            }
            let trailer = source.read_section(at, base, &mut decided)?;
            if trailer.get("Encrypt").is_some() {
                return Err("the file is encrypted".into());
            }
            if matches!(source.root, Obj::Null)
                && let Some(root) = trailer.get("Root")
            {
                source.root = root.clone();
            }
            next = match trailer.get("Prev") {
                Some(prev) => Some(
                    base.saturating_add(
                        prev.number()
                            .filter(|value| *value >= 0.0 && value.fract() == 0.0)
                            .ok_or("the trailer /Prev entry is not an offset")?
                            as usize,
                    ),
                ),
                None => None,
            };
        }
        if !matches!(source.root, Obj::Ref(_)) {
            return Err("the trailer has no /Root reference".into());
        }
        Ok(source)
    }

    /// Reads one cross-reference table or stream at `at` and returns its
    /// trailer dictionary. An entry of an object that a newer section
    /// already has does not count.
    fn read_section(
        &mut self,
        at: usize,
        base: usize,
        decided: &mut HashSet<u32>,
    ) -> Result<Obj, String> {
        let data = self.data;
        let mut parser = Parser::new(data, at);
        parser.skip_white();
        if !data
            .get(parser.pos..)
            .is_some_and(|rest| rest.starts_with(b"xref"))
        {
            let (dict, raw) = self.parse_at(Location::File(at), None, true)?;
            if !dict.get("Type").is_some_and(|kind| kind.is_name("XRef")) {
                return Err("the startxref offset has no cross-reference data".into());
            }
            let raw = raw.ok_or("the cross-reference stream has no data")?;
            self.read_xref_stream(&dict, raw, base, decided)?;
            return Ok(dict);
        }
        parser.pos += 4;
        let mut entries = Vec::new();
        loop {
            parser.skip_white();
            if data
                .get(parser.pos..)
                .is_some_and(|rest| rest.starts_with(b"trailer"))
            {
                parser.pos += 7;
                break;
            }
            let damaged = || "the cross-reference table is damaged".to_owned();
            let (first, end) = parser.integer_ahead(parser.pos).ok_or_else(damaged)?;
            parser.pos = end;
            parser.skip_white();
            let (count, end) = parser.integer_ahead(parser.pos).ok_or_else(damaged)?;
            parser.pos = end;
            // Each entry has at least 18 bytes.
            if count as usize > (data.len() - parser.pos) / 18 {
                return Err(damaged());
            }
            for k in 0..count {
                parser.skip_white();
                let (offset, end) = parser.integer_ahead(parser.pos).ok_or_else(damaged)?;
                parser.pos = end;
                parser.skip_white();
                let (_, end) = parser.integer_ahead(parser.pos).ok_or_else(damaged)?;
                parser.pos = end;
                parser.skip_white();
                let kind = *data.get(parser.pos).ok_or_else(damaged)?;
                parser.pos += 1;
                let number = first.checked_add(k).ok_or_else(damaged)?;
                match kind {
                    b'n' => entries.push((
                        number,
                        Some(Location::File(base.saturating_add(offset as usize))),
                    )),
                    b'f' => entries.push((number, None)),
                    _ => return Err(damaged()),
                }
            }
        }
        let trailer = parser.object(0)?;
        if !matches!(trailer, Obj::Dict(_)) {
            return Err("the trailer is not a dictionary".into());
        }
        // A hybrid file: the stream has the objects that the table hides.
        if let Some(stream_at) = trailer.get("XRefStm").and_then(Obj::number) {
            let at = base.saturating_add(stream_at.max(0.0) as usize);
            let (dict, raw) = self.parse_at(Location::File(at), None, true)?;
            let raw = raw.ok_or("the cross-reference stream has no data")?;
            self.read_xref_stream(&dict, raw, base, decided)?;
        }
        for (number, location) in entries {
            self.decide(decided, number, location);
        }
        Ok(trailer)
    }

    fn decide(&mut self, decided: &mut HashSet<u32>, number: u32, location: Option<Location>) {
        if decided.insert(number)
            && let Some(location) = location
        {
            self.index.insert(number, location);
        }
    }

    /// Reads the entries of a cross-reference stream.
    fn read_xref_stream(
        &mut self,
        dict: &Obj,
        raw: &[u8],
        base: usize,
        decided: &mut HashSet<u32>,
    ) -> Result<(), String> {
        let damaged = || "the cross-reference stream is damaged".to_owned();
        let widths: Vec<usize> = match dict.get("W") {
            Some(Obj::Array(items)) if items.len() == 3 => items
                .iter()
                .map(|item| {
                    item.number()
                        .filter(|w| (0.0..=8.0).contains(w) && w.fract() == 0.0)
                        .map(|w| w as usize)
                })
                .collect::<Option<_>>()
                .ok_or_else(damaged)?,
            _ => return Err(damaged()),
        };
        let row: usize = widths.iter().sum();
        if row == 0 {
            return Err(damaged());
        }
        let size = dict.get("Size").and_then(Obj::number).ok_or_else(damaged)?;
        let ranges: Vec<f64> = match dict.get("Index") {
            Some(Obj::Array(items)) => items
                .iter()
                .map(Obj::number)
                .collect::<Option<_>>()
                .ok_or_else(damaged)?,
            None => vec![0.0, size],
            Some(_) => return Err(damaged()),
        };
        if !ranges.len().is_multiple_of(2) {
            return Err(damaged());
        }
        let decoded = self.decode_with_predictor(dict, raw, row)?;
        let mut rows = decoded.chunks_exact(row);
        let field = |bytes: &[u8]| bytes.iter().fold(0u64, |acc, b| (acc << 8) | u64::from(*b));
        for pair in ranges.chunks(2) {
            let (first, count) = (pair[0], pair[1]);
            if first < 0.0 || count < 0.0 || count > (decoded.len() / row) as f64 {
                return Err(damaged());
            }
            for k in 0..count as u64 {
                let entry = rows.next().ok_or_else(damaged)?;
                let (a, rest) = entry.split_at(widths[0]);
                let (b, c) = rest.split_at(widths[1]);
                let kind = if widths[0] == 0 { 1 } else { field(a) };
                let number = u32::try_from(first as u64 + k).map_err(|_| damaged())?;
                let location = match kind {
                    1 => Some(Location::File(base.saturating_add(
                        usize::try_from(field(b)).map_err(|_| damaged())?,
                    ))),
                    2 => Some(Location::Compressed {
                        stream: u32::try_from(field(b)).map_err(|_| damaged())?,
                        index: usize::try_from(field(c)).map_err(|_| damaged())?,
                    }),
                    _ => None,
                };
                self.decide(decided, number, location);
            }
        }
        Ok(())
    }

    /// Takes `bytes` from the budget.
    fn charge(&mut self, bytes: usize) -> Result<(), String> {
        if bytes > self.budget {
            return Err("the streams of the page need too many bytes".into());
        }
        self.budget -= bytes;
        Ok(())
    }

    /// Decodes and indexes the object stream `number`, if it is not done.
    fn load_object_stream(&mut self, number: u32) -> Result<(), String> {
        if self.streams.contains_key(&number) {
            return Ok(());
        }
        let Some(&Location::File(at)) = self.index.get(&number) else {
            return Err(format!("the object stream {number} is missing"));
        };
        let (dict, raw) = self.parse_at(Location::File(at), Some(number), true)?;
        if !dict.get("Type").is_some_and(|kind| kind.is_name("ObjStm")) {
            return Err(format!("the object {number} is not an object stream"));
        }
        let raw = raw.ok_or("an object stream has no data")?;
        let decoded = self.decode(&dict, raw)?;
        let count = dict.get("N").and_then(Obj::number).unwrap_or(0.0) as usize;
        let first = dict.get("First").and_then(Obj::number).unwrap_or(0.0) as usize;
        let mut header = Parser::new(&decoded, 0);
        let mut objects = Vec::new();
        for _ in 0..count.min(decoded.len() / 2) {
            header.skip_white();
            let Some((object, end)) = header.integer_ahead(header.pos) else {
                break;
            };
            header.pos = end;
            header.skip_white();
            let Some((relative, end)) = header.integer_ahead(header.pos) else {
                break;
            };
            header.pos = end;
            objects.push((object, first.saturating_add(relative as usize)));
        }
        self.streams.insert(
            number,
            ObjectStream {
                bytes: decoded,
                objects,
            },
        );
        Ok(())
    }

    /// Parses the object at `location` and, for a stream in the file,
    /// returns its raw data without a copy. `number` is the object number
    /// that the `N G obj` header must have; `None` takes any number. Without
    /// `with_stream`, the stream data is not read.
    fn parse_at(
        &mut self,
        location: Location,
        number: Option<u32>,
        with_stream: bool,
    ) -> Result<(Obj, Option<&'a [u8]>), String> {
        let offset = match location {
            Location::File(offset) => offset,
            Location::Compressed { stream, index } => {
                self.load_object_stream(stream)?;
                let ObjectStream { bytes, objects } = &self.streams[&stream];
                let &(object, offset) = objects
                    .get(index)
                    .ok_or_else(|| format!("the object stream {stream} has no object {index}"))?;
                if number.is_some_and(|number| number != object) {
                    return Err(format!(
                        "the object stream {stream} does not have the object"
                    ));
                }
                let value = Parser::new(bytes, offset).object(0)?;
                return Ok((value, None));
            }
        };
        let data = self.data;
        let mut parser = Parser::new(data, offset);
        parser.skip_white();
        let bad_header = || format!("the cross-reference offset {offset} has no object header");
        let (found, end) = parser.integer_ahead(parser.pos).ok_or_else(bad_header)?;
        if number.is_some_and(|number| number != found) {
            return Err(bad_header());
        }
        parser.pos = end;
        parser.skip_white();
        let (_, end) = parser.integer_ahead(parser.pos).ok_or_else(bad_header)?;
        parser.pos = end;
        parser.skip_white();
        if !data
            .get(parser.pos..)
            .is_some_and(|rest| rest.starts_with(b"obj"))
        {
            return Err(bad_header());
        }
        parser.pos += 3;
        let value = parser.object(0)?;
        parser.skip_white();
        if !with_stream
            || !data
                .get(parser.pos..)
                .is_some_and(|rest| rest.starts_with(b"stream"))
        {
            return Ok((value, None));
        }
        let mut start = parser.pos + 6;
        if data.get(start) == Some(&b'\r') {
            start += 1;
        }
        if data.get(start) == Some(&b'\n') {
            start += 1;
        }
        let length = match value.get("Length") {
            Some(Obj::Ref(target)) => {
                // A length in the file only, so an object stream never
                // needs itself or another object stream for its length.
                let Some(&Location::File(at)) = self.index.get(target) else {
                    return Err("the stream length object is missing or compressed".into());
                };
                self.parse_at(Location::File(at), Some(*target), false)?
                    .0
                    .number()
            }
            Some(other) => other.number(),
            None => None,
        };
        let length = length
            .filter(|length| *length >= 0.0 && length.fract() == 0.0)
            .ok_or("a stream has no valid /Length")? as usize;
        let end = start
            .checked_add(length)
            .filter(|end| *end <= data.len())
            .ok_or("a stream runs past the end of the file")?;
        let ends = data[end..]
            .iter()
            .position(|b| !is_white(*b))
            .is_some_and(|skip| data[end + skip..].starts_with(b"endstream"));
        if !ends {
            return Err("a stream /Length does not end at endstream".into());
        }
        Ok((value, Some(&data[start..end])))
    }

    fn get(&mut self, number: u32) -> Result<(Obj, Option<&'a [u8]>), String> {
        let location = self
            .index
            .get(&number)
            .copied()
            .ok_or_else(|| format!("the object {number} is missing"))?;
        self.parse_at(location, Some(number), true)
    }

    fn resolve(&mut self, obj: &Obj) -> Result<Obj, String> {
        match obj {
            Obj::Ref(number) => self.get(*number).map(|(value, _)| value),
            other => Ok(other.clone()),
        }
    }

    /// Decodes stream data with no filter or `/FlateDecode`. The budget
    /// pays for each output byte before the copy, also for a stream
    /// without a filter.
    fn decode(&mut self, dict: &Obj, raw: &[u8]) -> Result<Vec<u8>, String> {
        if dict
            .get("DecodeParms")
            .is_some_and(|parms| !matches!(parms, Obj::Null))
            && dict.get("Filter").is_some()
        {
            return Err("a stream uses decode parameters".into());
        }
        self.inflate(dict, raw)
    }

    fn inflate(&mut self, dict: &Obj, raw: &[u8]) -> Result<Vec<u8>, String> {
        let filters: Vec<Obj> = match dict.get("Filter") {
            None | Some(Obj::Null) => Vec::new(),
            Some(Obj::Array(items)) => items.clone(),
            Some(other) => vec![other.clone()],
        };
        if filters.is_empty() {
            self.charge(raw.len())?;
            return Ok(raw.to_vec());
        }
        let mut data = raw.to_vec();
        for filter in filters {
            if !(filter.is_name("FlateDecode") || filter.is_name("Fl")) {
                return Err("a stream uses a filter other than FlateDecode".into());
            }
            let mut out = Vec::new();
            let limit = self.budget as u64 + 1;
            ZlibDecoder::new(data.as_slice())
                .take(limit)
                .read_to_end(&mut out)
                .map_err(|error| format!("a stream does not decompress: {error}"))?;
            self.charge(out.len())?;
            data = out;
        }
        Ok(data)
    }

    /// Decodes a cross-reference stream, with the PNG predictors that
    /// `/DecodeParms` can give for rows of `row` bytes.
    fn decode_with_predictor(
        &mut self,
        dict: &Obj,
        raw: &[u8],
        row: usize,
    ) -> Result<Vec<u8>, String> {
        let data = self.inflate(dict, raw)?;
        let parms = match dict.get("DecodeParms") {
            Some(Obj::Array(items)) => items.first().cloned().unwrap_or(Obj::Null),
            Some(other) => other.clone(),
            None => Obj::Null,
        };
        let number =
            |key: &str, default: f64| parms.get(key).and_then(Obj::number).unwrap_or(default);
        let predictor = number("Predictor", 1.0);
        if predictor < 10.0 {
            return if predictor <= 1.0 {
                Ok(data)
            } else {
                Err("the cross-reference stream uses a TIFF predictor".into())
            };
        }
        if number("Colors", 1.0) != 1.0 || number("BitsPerComponent", 8.0) != 8.0 {
            return Err("the cross-reference stream predictor is not supported".into());
        }
        let columns = number("Columns", 1.0);
        if columns != row as f64 {
            return Err("the cross-reference stream predictor has the wrong columns".into());
        }
        let mut out = Vec::with_capacity(data.len());
        let mut previous = vec![0u8; row];
        for line in data.chunks(row + 1) {
            let (&kind, bytes) = line.split_first().ok_or("an empty predictor row")?;
            if bytes.len() != row {
                return Err("the cross-reference stream is damaged".into());
            }
            let mut current = vec![0u8; row];
            for i in 0..row {
                let left = if i > 0 { current[i - 1] } else { 0 };
                let up = previous[i];
                let up_left = if i > 0 { previous[i - 1] } else { 0 };
                let guess = match kind {
                    0 => 0,
                    1 => left,
                    2 => up,
                    3 => ((u16::from(left) + u16::from(up)) / 2) as u8,
                    4 => {
                        let p = i16::from(left) + i16::from(up) - i16::from(up_left);
                        let (pa, pb, pc) = (
                            (p - i16::from(left)).abs(),
                            (p - i16::from(up)).abs(),
                            (p - i16::from(up_left)).abs(),
                        );
                        if pa <= pb && pa <= pc {
                            left
                        } else if pb <= pc {
                            up
                        } else {
                            up_left
                        }
                    }
                    _ => return Err("the cross-reference stream is damaged".into()),
                };
                current[i] = bytes[i].wrapping_add(guess);
            }
            out.extend_from_slice(&current);
            previous = current;
        }
        Ok(out)
    }
}

fn find(haystack: &[u8], needle: &[u8], from: usize) -> Option<usize> {
    haystack
        .get(from..)?
        .windows(needle.len())
        .position(|window| window == needle)
        .map(|index| index + from)
}

/// The keys that point back into the page tree or to data that a form
/// does not need.
const SKIPPED: [&[u8]; 7] = [
    b"Parent",
    b"P",
    b"StructParent",
    b"StructParents",
    b"PieceInfo",
    b"Metadata",
    b"Annots",
];

/// Imports the first page of `data`. `max_objects` limits the copied
/// objects. `max_bytes` limits all stream bytes that the import makes: the
/// decoded cross-reference and object streams, each content part (also a
/// part without a filter, each time that `/Contents` names it) with its
/// separator, and the copied resource streams.
pub(super) fn import_first_page(
    data: &[u8],
    max_objects: usize,
    max_bytes: usize,
) -> Result<ImportedPage, String> {
    let mut source = Source::open(data, max_bytes)?;
    let root = source.root.clone();
    let root = source.resolve(&root)?;
    let pages = root
        .get("Pages")
        .ok_or("the catalog has no /Pages entry")?
        .clone();
    let mut node = source.resolve(&pages)?;
    let mut resources = None;
    let mut media_box = None;
    let mut crop_box = None;
    for _ in 0..MAX_DEPTH {
        if let Some(value) = node.get("Resources") {
            resources = Some(source.resolve(value)?);
        }
        if let Some(value) = node.get("MediaBox") {
            media_box = Some(source.resolve(value)?);
        }
        if let Some(value) = node.get("CropBox") {
            crop_box = Some(source.resolve(value)?);
        }
        let kids = match node.get("Kids") {
            Some(kids) => source.resolve(kids)?,
            None => break,
        };
        let Some(first) = (match &kids {
            Obj::Array(items) => items.first().cloned(),
            _ => None,
        }) else {
            return Err("the page tree has no pages".into());
        };
        node = source.resolve(&first)?;
    }
    if node.get("Kids").is_some() {
        return Err("the page tree nests too deeply".into());
    }
    let numbers = |obj: Option<Obj>| -> Option<[f64; 4]> {
        let Some(Obj::Array(items)) = obj else {
            return None;
        };
        let values: Vec<f64> = items.iter().filter_map(Obj::number).collect();
        let [a, b, c, d] = values[..] else {
            return None;
        };
        Some([a.min(c), b.min(d), a.max(c), b.max(d)])
    };
    let bbox = numbers(crop_box)
        .or_else(|| numbers(media_box))
        .filter(|[x1, y1, x2, y2]| x2 - x1 > 0.0 && y2 - y1 > 0.0)
        .ok_or("the page has no valid media box")?;

    let mut content = Vec::new();
    let parts: Vec<Obj> = match node.get("Contents") {
        Some(Obj::Array(items)) => items.clone(),
        Some(Obj::Ref(number)) => match source.get(*number)? {
            (Obj::Array(items), None) => items,
            _ => vec![Obj::Ref(*number)],
        },
        _ => Vec::new(),
    };
    for part in parts {
        let Obj::Ref(number) = part else {
            continue;
        };
        let (dict, raw) = source.get(number)?;
        let Some(raw) = raw else {
            continue;
        };
        // The budget pays for each part and its separator before the
        // copy, so a part that `/Contents` repeats pays each time.
        let decoded = source.decode(&dict, raw)?;
        source.charge(1)?;
        content.extend_from_slice(&decoded);
        content.push(b'\n');
    }

    let mut copier = Copier {
        source: &mut source,
        locals: HashMap::new(),
        queue: VecDeque::new(),
        objects: Vec::new(),
        max_objects,
    };
    let resources = match resources {
        Some(value) => copier.copy(&value, 0)?,
        None => Obj::Dict(Vec::new()),
    };
    copier.drain()?;
    Ok(ImportedPage {
        bbox,
        content,
        resources,
        objects: copier.objects,
    })
}

/// Copies an object graph with local reference numbers.
struct Copier<'s, 'a> {
    source: &'s mut Source<'a>,
    locals: HashMap<u32, u32>,
    queue: VecDeque<u32>,
    objects: Vec<Copied>,
    max_objects: usize,
}

impl Copier<'_, '_> {
    fn copy(&mut self, obj: &Obj, depth: usize) -> Result<Obj, String> {
        if depth > MAX_DEPTH {
            return Err("the objects nest too deeply".into());
        }
        Ok(match obj {
            Obj::Ref(number) => {
                if let Some(&local) = self.locals.get(number) {
                    return Ok(Obj::Ref(local));
                }
                if self.locals.len() >= self.max_objects {
                    return Err("the page uses too many objects".into());
                }
                let local = self.locals.len() as u32;
                self.locals.insert(*number, local);
                self.queue.push_back(*number);
                Obj::Ref(local)
            }
            Obj::Array(items) => Obj::Array(
                items
                    .iter()
                    .map(|item| self.copy(item, depth + 1))
                    .collect::<Result<_, _>>()?,
            ),
            Obj::Dict(entries) => {
                let mut out = Vec::with_capacity(entries.len());
                for (key, value) in entries {
                    if SKIPPED.contains(&key.as_slice()) {
                        continue;
                    }
                    out.push((key.clone(), self.copy(value, depth + 1)?));
                }
                Obj::Dict(out)
            }
            other => other.clone(),
        })
    }

    fn drain(&mut self) -> Result<(), String> {
        while let Some(number) = self.queue.pop_front() {
            let (value, raw) = self.source.get(number).unwrap_or((Obj::Null, None));
            let stream = match raw {
                Some(raw) => {
                    self.source.charge(raw.len())?;
                    Some(raw.to_vec())
                }
                None => None,
            };
            let value = self.copy(&value, 0)?;
            self.objects.push(Copied { value, stream });
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write as _;

    fn deflate(bytes: &[u8]) -> Vec<u8> {
        let mut encoder =
            flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
        let _ = encoder.write_all(bytes);
        encoder.finish().unwrap_or_default()
    }

    /// A PDF with the page tree and the font in an object stream, and a
    /// cross-reference stream. With `predictor`, the cross-reference
    /// stream has the PNG Up predictor and `/FlateDecode`.
    fn object_stream_pdf_with(predictor: bool) -> Vec<u8> {
        let objects = [
            (1, "<< /Type /Catalog /Pages 2 0 R >>"),
            (
                2,
                "<< /Type /Pages /Kids [3 0 R] /Count 1 /MediaBox [0 0 200 100] >>",
            ),
            (
                3,
                "<< /Type /Page /Parent 2 0 R /Resources << /Font << /F1 4 0 R >> >> /Contents 6 0 R >>",
            ),
            (
                4,
                "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Note (a\\)b) >>",
            ),
        ];
        let mut header = String::new();
        let mut body = String::new();
        for (number, text) in objects {
            let _ = write!(header, "{number} {} ", body.len());
            body.push_str(text);
            body.push('\n');
        }
        let stream = deflate(format!("{header}{body}").as_bytes());
        let content = deflate(b"BT /F1 12 Tf 10 10 Td (Hi) Tj ET");
        let mut pdf = b"%PDF-1.5\n".to_vec();
        let at5 = pdf.len();
        pdf.extend(format!("5 0 obj\n<< /Type /ObjStm /N 4 /First {} /Filter /FlateDecode /Length {} >>\nstream\n", header.len(), stream.len()).bytes());
        pdf.extend(&stream);
        pdf.extend(b"\nendstream\nendobj\n");
        let at6 = pdf.len();
        pdf.extend(
            format!(
                "6 0 obj\n<< /Length {} /Filter /FlateDecode >>\nstream\n",
                content.len()
            )
            .bytes(),
        );
        pdf.extend(&content);
        pdf.extend(b"\nendstream\nendobj\n");
        let at7 = pdf.len();
        let mut rows: Vec<[u8; 6]> = vec![[0, 0, 0, 0, 0xFF, 0xFF]];
        for index in 0..4u8 {
            rows.push([2, 0, 0, 0, 5, index]);
        }
        for offset in [at5, at6, at7] {
            let [.., a, b, c, d] = (offset as u64).to_be_bytes();
            rows.push([1, a, b, c, d, 0]);
        }
        let (data, extra) = if predictor {
            let mut previous = [0u8; 6];
            let mut out = Vec::new();
            for row in &rows {
                out.push(2);
                out.extend(row.iter().zip(previous).map(|(x, up)| x.wrapping_sub(up)));
                previous = *row;
            }
            (
                deflate(&out),
                " /Filter /FlateDecode /DecodeParms << /Predictor 12 /Columns 6 >>",
            )
        } else {
            (rows.concat(), "")
        };
        pdf.extend(
            format!(
                "7 0 obj\n<< /Type /XRef /Root 1 0 R /Size 8 /W [1 4 1]{extra} /Length {} >>\nstream\n",
                data.len()
            )
            .bytes(),
        );
        pdf.extend(&data);
        pdf.extend(format!("\nendstream\nendobj\nstartxref\n{at7}\n%%EOF\n").bytes());
        pdf
    }

    fn object_stream_pdf() -> Vec<u8> {
        object_stream_pdf_with(false)
    }

    /// A PDF with a classic cross-reference table. Each object is text;
    /// `None` is a free entry.
    fn table_pdf(objects: &[Option<String>]) -> Vec<u8> {
        let mut pdf = b"%PDF-1.4\n".to_vec();
        let mut offsets = Vec::new();
        for (index, object) in objects.iter().enumerate() {
            offsets.push(object.as_ref().map(|text| {
                let at = pdf.len();
                pdf.extend(format!("{} 0 obj\n{text}\nendobj\n", index + 1).bytes());
                at
            }));
        }
        let xref = pdf.len();
        pdf.extend(format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).bytes());
        for offset in offsets {
            match offset {
                Some(at) => pdf.extend(format!("{at:010} 00000 n \n").bytes()),
                None => pdf.extend(b"0000000000 00000 f \n"),
            }
        }
        pdf.extend(
            format!(
                "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
                objects.len() + 1
            )
            .bytes(),
        );
        pdf
    }

    fn stream(dict: &str, data: &str) -> String {
        format!(
            "<< {dict} /Length {} >>\nstream\n{data}\nendstream",
            data.len()
        )
    }

    #[test]
    fn imports_a_page_from_object_streams() {
        let page = import_first_page(&object_stream_pdf(), 100, 1 << 20).unwrap();
        assert_eq!(page.bbox, [0.0, 0.0, 200.0, 100.0]);
        assert_eq!(page.content, b"BT /F1 12 Tf 10 10 Td (Hi) Tj ET\n");
        assert_eq!(page.objects.len(), 1);
        let ids = [42];
        assert_eq!(
            page.serialize(&page.resources, &ids),
            "<< /Font << /F1 42 0 R >> >>"
        );
        assert!(
            page.serialize(&page.objects[0].value, &ids)
                .contains("/BaseFont /Helvetica /Note <612962>")
        );
    }

    #[test]
    fn reads_predicted_cross_reference_streams() {
        let page = import_first_page(&object_stream_pdf_with(true), 100, 1 << 20).unwrap();
        assert_eq!(page.content, b"BT /F1 12 Tf 10 10 Td (Hi) Tj ET\n");
        assert_eq!(page.objects.len(), 1);
    }

    #[test]
    fn object_headers_and_root_inside_a_stream_do_not_count() {
        // The content stream holds text that looks like a catalog and a
        // trailer; only the cross-reference table finds objects.
        let fake = "9 0 obj << /Type /Catalog /Pages 9 0 R >> endobj trailer << /Root 9 0 R >>";
        let pdf = table_pdf(&[
            Some("<< /Type /Catalog /Pages 2 0 R >>".into()),
            Some("<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into()),
            Some("<< /Type /Page /MediaBox [0 0 50 40] /Contents 4 0 R >>".into()),
            Some(stream("", fake)),
        ]);
        let page = import_first_page(&pdf, 100, 1 << 20).unwrap();
        assert_eq!(page.bbox, [0.0, 0.0, 50.0, 40.0]);
        assert_eq!(page.content, format!("{fake}\n").as_bytes());
    }

    #[test]
    fn repeated_unfiltered_contents_pay_each_time() {
        let data = "0 0 m 10 10 l S ".repeat(64);
        let page = |count: usize| {
            let parts = vec!["4 0 R"; count].join(" ");
            table_pdf(&[
                Some("<< /Type /Catalog /Pages 2 0 R >>".into()),
                Some("<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into()),
                Some(format!(
                    "<< /Type /Page /MediaBox [0 0 50 40] /Contents [{parts}] >>"
                )),
                Some(stream("", &data)),
            ])
        };
        let part = data.len() + 1;
        let imported = import_first_page(&page(3), 100, 3 * part).unwrap();
        assert_eq!(imported.content.len(), 3 * part);
        assert!(import_first_page(&page(3), 100, 3 * part - 1).is_err());
        let error = import_first_page(&page(5000), 100, 1 << 20).unwrap_err();
        assert!(error.contains("too many bytes"), "{error}");
    }

    #[test]
    fn damaged_cross_reference_data_is_an_error() {
        let good = table_pdf(&[
            Some("<< /Type /Catalog /Pages 2 0 R >>".into()),
            Some("<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into()),
            Some("<< /Type /Page /MediaBox [0 0 50 40] >>".into()),
        ]);
        assert!(import_first_page(&good, 100, 1 << 20).is_ok());
        let text = String::from_utf8(good.clone()).unwrap();
        let xref = text.find("xref\n").unwrap();

        let no_startxref = text.replace("startxref", "startxrex");
        let wrong_offset = text.replace(&format!("startxref\n{xref}"), "startxref\n12");
        let bad_entry = text.replacen("00000 n ", "00000 x ", 1);
        let shifted = text.replacen("0000000009 00000 n", "0000000010 00000 n", 1);
        let no_root = text.replace("/Root 1 0 R", "/Rot 1 0 R");
        let encrypted = text.replace("/Root 1 0 R", "/Root 1 0 R /Encrypt 9 0 R");
        let looped = text.replace(" /Root 1 0 R", &format!(" /Root 1 0 R /Prev {xref}"));
        for (name, pdf, expected) in [
            ("no startxref", no_startxref, "startxref"),
            ("wrong offset", wrong_offset, "cross-reference"),
            ("bad entry", bad_entry, "cross-reference table is damaged"),
            ("shifted offset", shifted, "object header"),
            ("no root", no_root, "/Root"),
            ("encrypted", encrypted, "encrypted"),
        ] {
            let error = import_first_page(pdf.as_bytes(), 100, 1 << 20).unwrap_err();
            assert!(error.contains(expected), "{name}: {error}");
        }
        // A /Prev chain that points back to itself ends.
        assert!(import_first_page(looped.as_bytes(), 100, 1 << 20).is_ok());
    }

    #[test]
    fn refuses_damaged_and_unbounded_input() {
        assert!(import_first_page(b"not a pdf", 10, 1000).is_err());
        let pdf = object_stream_pdf();
        assert!(
            import_first_page(&pdf, 0, 1 << 20).is_err(),
            "the object limit"
        );
        assert!(import_first_page(&pdf, 100, 10).is_err(), "the byte limit");
        for end in (0..pdf.len()).step_by(7) {
            let _ = import_first_page(&pdf[..end], 100, 1 << 20);
        }
    }
}

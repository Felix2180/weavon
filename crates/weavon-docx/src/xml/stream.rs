use super::*;

/// Result of inspecting the root of a streamed DOCX `document.xml`.
pub enum StreamError<E> {
    Xml(XmlError),
    App(E),
}

/// The receiver of a streamed DOCX `word/document.xml` body.
pub(crate) trait BodySink {
    /// The error that a method of the sink returns to stop the stream.
    type Error;

    /// Checks the `<w:document>` root and returns the interned URI of its `w`
    /// namespace. The stream calls the other methods only after this one.
    fn root(&mut self, root: ElemRef<'_>, arena: &Arena) -> Result<SymId, Self::Error>;

    /// Takes the first direct `<w:sectPr>` child of `<w:body>`. The stream
    /// looks ahead for it before the first table, or before the first body
    /// child when the notes or comments have tables.
    fn sect_pr(&mut self, sect: ElemRef<'_>);

    /// Takes a direct `<w:p>` child that the stream scanned without arena
    /// nodes. Returns `false` to get the paragraph again through `body_child`.
    fn fast_para(&mut self, view: FastParaView<'_>) -> Result<bool, Self::Error>;

    /// Takes a direct `<w:tbl>` child that the stream scanned without arena
    /// nodes. Returns `false` to get the table again through `body_child`.
    fn fast_table(&mut self, view: FastTableView<'_>) -> Result<bool, Self::Error>;

    /// Takes each other direct child element of `<w:body>`.
    fn body_child(&mut self, child: ElemRef<'_>) -> Result<(), Self::Error>;
}

/// Streams a DOCX `word/document.xml` part into `sink` with a single reused
/// compact arena. The arena holds one direct child of `<w:body>` at a time,
/// and eligible `<w:p>` and `<w:tbl>` children skip the arena.
///
/// Falls back to full [`CompactDoc::parse_bytes`] only when the input contains
/// an internal `<!DOCTYPE`.
pub(crate) fn stream_docx_body<S: BodySink>(
    bytes: Vec<u8>,
    limits: &XmlLimits,
    has_external_tables: bool,
    sink: &mut S,
) -> Result<bool, StreamError<S::Error>> {
    let (source, start_offset) = decode_owned_utf8(bytes).map_err(StreamError::Xml)?;
    if source.len() > MAX_INDEX {
        return Err(StreamError::Xml(XmlError::DomBudget));
    }
    let content = &source[start_offset..];
    if let Some((idx, ch)) = first_invalid_xml_char(content) {
        return Err(StreamError::Xml(syntax_at(
            content,
            idx,
            idx + ch.len_utf8(),
            "invalid XML 1.0 character",
        )));
    }

    if prolog_has_doctype(content) {
        let doc =
            CompactDoc::parse_owned(source, start_offset, limits).map_err(StreamError::Xml)?;
        let root = doc.root();
        let w_uri = sink.root(root, doc.arena()).map_err(StreamError::App)?;
        let body = root
            .elements()
            .find(|&c| w_uri != 0 && c.ns_id() == w_uri && c.local() == "body");
        let Some(body) = body else {
            return Ok(false);
        };
        if let Some(sect) = body
            .elements()
            .find(|&c| c.ns_id() == w_uri && c.known_tag() == KnownTag::SectPr)
        {
            sink.sect_pr(sect);
        }
        for child in body.elements() {
            sink.body_child(child).map_err(StreamError::App)?;
        }
        return Ok(true);
    }

    let mut arena = Arena::with_capacity(256, 256, 128);
    let mut state = ParserState::new(start_offset, limits.clone());
    state
        .charge_dom(0, source.len())
        .map_err(StreamError::Xml)?;
    let mut stream = StreamState::new(has_external_tables);
    let streamed = state.stream_body(&source, &mut arena, &mut stream, sink)?;
    limits.commit(state.dom.used());
    Ok(streamed)
}

/// The state of one streamed `word/document.xml` body.
struct StreamState {
    /// The notes or comments have tables, so the first direct `<w:sectPr>`
    /// is looked up before the first body child.
    has_external_tables: bool,
    /// The interned URI of the `w` namespace of the root.
    w_uri: SymId,
    /// The sink accepted the root, so it takes the body children.
    root_seen: bool,
    found_body: bool,
    in_body: bool,
    /// The `w`, `r` and `m` prefixes of `<w:body>` are bound to their namespaces.
    w_bound: bool,
    r_bound: bool,
    m_bound: bool,
    sect_pr_resolved: bool,
    buffers: FastBuffers,
}

impl StreamState {
    pub(super) fn new(has_external_tables: bool) -> Self {
        Self {
            has_external_tables,
            w_uri: 0,
            root_seen: false,
            found_body: false,
            in_body: false,
            w_bound: false,
            r_bound: false,
            m_bound: false,
            sect_pr_resolved: false,
            buffers: FastBuffers::new(),
        }
    }

    fn fast_scan<'s>(&self, source: &'s str, max_attr_bytes: usize) -> FastScan<'s> {
        FastScan {
            source,
            r_bound: self.r_bound,
            m_bound: self.m_bound,
            max_attr_bytes,
        }
    }
}

impl ParserState {
    fn stream_body<S: BodySink>(
        &mut self,
        source: &str,
        arena: &mut Arena,
        st: &mut StreamState,
        sink: &mut S,
    ) -> Result<bool, StreamError<S::Error>> {
        let bytes = source.as_bytes();
        let len = bytes.len();
        while self.pos < len {
            if bytes[self.pos] != b'<' {
                let materialize = st.in_body && self.stack.len() >= 3;
                self.parse_text(source, arena, materialize)
                    .map_err(StreamError::Xml)?;
                continue;
            }
            let tag_start = self.pos;
            self.pos += 1;
            if self.pos >= len {
                return Err(StreamError::Xml(self.syntax(
                    source,
                    tag_start,
                    len,
                    "unexpected EOF after '<'",
                )));
            }
            match bytes[self.pos] {
                b'/' => self.stream_end_tag(source, arena, tag_start, st, sink)?,
                b'?' => self.parse_pi(source, tag_start).map_err(StreamError::Xml)?,
                b'!' => {
                    let materialize = st.in_body && self.stack.len() >= 3;
                    if self
                        .parse_bang(source, arena, tag_start, materialize)
                        .map_err(StreamError::Xml)?
                        .is_some()
                    {
                        return Err(StreamError::Xml(self.syntax(
                            source,
                            tag_start,
                            self.pos,
                            "unexpected DOCTYPE",
                        )));
                    }
                }
                _ => {
                    let depth_before = self.stack.len();
                    if depth_before == 0 {
                        self.stream_root_start(source, arena, tag_start, st, sink)?;
                    } else if depth_before == 1 {
                        self.stream_document_child(source, arena, tag_start, st, sink)?;
                    } else if st.in_body {
                        if depth_before == 2
                            && (self.try_stream_fast_para(source, tag_start, st, sink)?
                                || self
                                    .try_stream_fast_table(source, arena, tag_start, st, sink)?)
                        {
                            continue;
                        }
                        // Inside `<w:body>` (depth >= 2): materialize this child subtree.
                        let (elem_id, empty) = self
                            .parse_start_tag(source, arena, tag_start, true)
                            .map_err(StreamError::Xml)?;
                        if empty && depth_before == 2 && elem_id != NONE && st.root_seen {
                            self.emit_body_child(source, arena, elem_id, st, sink)?;
                        }
                    } else {
                        // Outside `<w:body>`: validate XML well-formedness & limits without storing nodes.
                        self.parse_start_tag(source, arena, tag_start, false)
                            .map_err(StreamError::Xml)?;
                    }
                }
            }
        }

        if let Some(open) = self.stack.last() {
            let raw = &source[open.raw_start..open.raw_end];
            return Err(StreamError::Xml(self.syntax(
                source,
                len,
                len,
                format!("unclosed element <{raw}>"),
            )));
        }
        if !self.seen_root {
            return Err(StreamError::Xml(self.syntax(
                source,
                len,
                len,
                "missing root element",
            )));
        }
        Ok(st.found_body)
    }

    /// Parses an end tag. When it closes a direct child of `<w:body>`, gives
    /// the child to the sink and resets the arena.
    fn stream_end_tag<S: BodySink>(
        &mut self,
        source: &str,
        arena: &mut Arena,
        tag_start: usize,
        st: &mut StreamState,
        sink: &mut S,
    ) -> Result<(), StreamError<S::Error>> {
        let closed_depth = self.stack.len();
        let closed_elem = self
            .parse_end_tag(source, arena, tag_start)
            .map_err(StreamError::Xml)?;
        if st.in_body && closed_depth == 3 {
            if closed_elem != NONE && st.root_seen {
                self.emit_body_child(source, arena, closed_elem, st, sink)?;
            }
        } else if st.in_body && closed_depth == 2 {
            st.in_body = false;
        }
        Ok(())
    }

    /// Gives the direct `<w:body>` child `id` to the sink, after the first
    /// direct `<w:sectPr>` when the stream has not given that yet, and resets
    /// the arena.
    fn emit_body_child<S: BodySink>(
        &mut self,
        source: &str,
        arena: &mut Arena,
        id: ElemId,
        st: &mut StreamState,
        sink: &mut S,
    ) -> Result<(), StreamError<S::Error>> {
        let el = ElemRef { source, arena, id };
        if !st.sect_pr_resolved {
            if el.ns_id() == st.w_uri && el.known_tag() == KnownTag::SectPr {
                sink.sect_pr(el);
                st.sect_pr_resolved = true;
            } else if self.saw_tbl {
                self.resolve_first_direct_sect_pr(source, arena, st.w_uri, sink);
                st.sect_pr_resolved = true;
            }
        }
        sink.body_child(el).map_err(StreamError::App)?;
        arena.clear_nodes();
        self.saw_tbl = false;
        Ok(())
    }

    /// Parses the root element `<w:document>`: materializes it temporarily so
    /// the sink can check it.
    fn stream_root_start<S: BodySink>(
        &mut self,
        source: &str,
        arena: &mut Arena,
        tag_start: usize,
        st: &mut StreamState,
        sink: &mut S,
    ) -> Result<(), StreamError<S::Error>> {
        let (elem_id, empty) = self
            .parse_start_tag(source, arena, tag_start, true)
            .map_err(StreamError::Xml)?;
        if !st.root_seen {
            let root_ref = ElemRef {
                source,
                arena,
                id: elem_id,
            };
            st.w_uri = sink.root(root_ref, arena).map_err(StreamError::App)?;
            st.root_seen = true;
        }
        arena.clear_nodes();
        if !empty && let Some(top) = self.stack.last_mut() {
            top.elem_id = NONE;
            top.last_child = NONE;
        }
        Ok(())
    }

    /// Parses a direct child of `<w:document>` and finds the first `<w:body>`.
    fn stream_document_child<S: BodySink>(
        &mut self,
        source: &str,
        arena: &mut Arena,
        tag_start: usize,
        st: &mut StreamState,
        sink: &mut S,
    ) -> Result<(), StreamError<S::Error>> {
        let (elem_id, empty) = self
            .parse_start_tag(source, arena, tag_start, !st.found_body)
            .map_err(StreamError::Xml)?;
        if st.found_body || elem_id == NONE {
            return Ok(());
        }
        let el = ElemRef {
            source,
            arena,
            id: elem_id,
        };
        if st.w_uri != 0 && el.ns_id() == st.w_uri && el.local() == "body" {
            st.found_body = true;
            if !empty {
                st.in_body = true;
                let w_uri = st.w_uri;
                st.w_bound = self.prefix_bound(arena, "w", |u| u == w_uri);
                st.r_bound = self.prefix_bound(arena, "r", |u| u == R_TRANS_ID || u == R_STRICT_ID);
                st.m_bound = self.prefix_bound(arena, "m", |u| u == M_TRANS_ID || u == M_STRICT_ID);
            }
        }
        arena.clear_nodes();
        if !empty && let Some(top) = self.stack.last_mut() {
            top.elem_id = NONE;
            top.last_child = NONE;
        }
        if st.in_body && st.has_external_tables && !st.sect_pr_resolved && st.root_seen {
            self.resolve_first_direct_sect_pr(source, arena, st.w_uri, sink);
            st.sect_pr_resolved = true;
        }
        Ok(())
    }

    /// Whether the innermost binding of `prefix` names a namespace that `is_ns` accepts.
    fn prefix_bound(&self, arena: &Arena, prefix: &str, is_ns: impl Fn(SymId) -> bool) -> bool {
        self.ns_bindings
            .iter()
            .rev()
            .find(|&&(p, _)| arena.pool.get(p) == prefix)
            .is_some_and(|&(_, u)| is_ns(u))
    }

    /// The fast budget of one direct body child: what the DOM charge has left.
    fn fast_budget(&self) -> FastBudget {
        FastBudget::new(self.dom.left() / NODE_RECORD_BYTES, self.dom.left())
    }

    /// Gives a common direct `<w:p>` child to the sink without arena nodes.
    /// Returns `false` when the general path must parse it.
    fn try_stream_fast_para<S: BodySink>(
        &mut self,
        source: &str,
        tag_start: usize,
        st: &mut StreamState,
        sink: &mut S,
    ) -> Result<bool, StreamError<S::Error>> {
        if !(st.w_bound
            && self.stack.len() + 6 < self.limits.max_depth
            && self.limits.max_attr_bytes >= 8
            && eq5(source.as_bytes(), tag_start, b"<w:p>")
            && st.root_seen)
        {
            return Ok(false);
        }
        let scan = st.fast_scan(source, self.limits.max_attr_bytes);
        let Some(para) = scan_fast_para(scan, tag_start, self.fast_budget(), &mut st.buffers)
            .map_err(StreamError::Xml)?
        else {
            return Ok(false);
        };
        let view = FastParaView {
            para: &para,
            runs: &st.buffers.runs,
            text: st.buffers.text(source),
        };
        if !sink.fast_para(view).map_err(StreamError::App)? {
            return Ok(false);
        }
        self.dom.add(node_bytes(para.add_nodes, para.add_bytes));
        self.pos = para.raw_end;
        Ok(true)
    }

    /// Gives a simple direct `<w:tbl>` child to the sink without arena nodes.
    /// Returns `false` when the general path must parse it.
    fn try_stream_fast_table<S: BodySink>(
        &mut self,
        source: &str,
        arena: &Arena,
        tag_start: usize,
        st: &mut StreamState,
        sink: &mut S,
    ) -> Result<bool, StreamError<S::Error>> {
        if !(st.w_bound
            && self.stack.len() + 8 < self.limits.max_depth
            && self.limits.max_attr_bytes >= 8
            && eq7(source.as_bytes(), tag_start, b"<w:tbl>")
            && st.root_seen)
        {
            return Ok(false);
        }
        let scan = st.fast_scan(source, self.limits.max_attr_bytes);
        let Some(table) = scan_fast_table(scan, tag_start, self.fast_budget(), &mut st.buffers)
            .map_err(StreamError::Xml)?
        else {
            return Ok(false);
        };
        if !st.sect_pr_resolved {
            let saved_pos = self.pos;
            self.pos = table.raw_end;
            self.resolve_first_direct_sect_pr(source, arena, st.w_uri, sink);
            self.pos = saved_pos;
            st.sect_pr_resolved = true;
        }
        let buffers = &st.buffers;
        let view = FastTableView {
            table: &table,
            grid_widths: &buffers.grid_widths,
            rows: &buffers.rows,
            cells: &buffers.cells,
            runs: &buffers.runs,
            text: buffers.text(source),
        };
        if !sink.fast_table(view).map_err(StreamError::App)? {
            return Ok(false);
        }
        self.dom.add(node_bytes(table.add_nodes, table.add_bytes));
        self.pos = table.raw_end;
        Ok(true)
    }

    /// Cold lookahead inside `<w:body>` to locate and materialize only the first
    /// direct `<w:sectPr>` child when a table (or external note/comment table)
    /// needs page width before `<w:sectPr>` is reached by streaming.
    #[cold]
    #[inline(never)]
    fn resolve_first_direct_sect_pr<S: BodySink>(
        &self,
        source: &str,
        arena: &Arena,
        w_uri: SymId,
        sink: &mut S,
    ) {
        if w_uri == 0 || self.stack.len() < 2 {
            return;
        }
        // Fast path: locate the very first `"sectPr"` substring in the remaining
        // document. If none exists, `<w:body>` has no `<w:sectPr>`. If it opens
        // a `<...sectPr>` element whose closing tag is followed immediately by
        // `</w:body></w:document>` (with only optional XML whitespace to EOF),
        // it is guaranteed to be the first direct `<w:sectPr>` child of `<w:body>`
        // with the exact same active namespace bindings as `self`.
        let rest = &source[self.pos..];
        let Some(rel) = rest.find("sectPr") else {
            return;
        };
        if self.try_resolve_tail_sect_pr(source, arena, w_uri, self.pos + rel, sink) {
            return;
        }
        self.resolve_first_direct_sect_pr_slow(source, arena, w_uri, sink);
    }

    fn try_resolve_tail_sect_pr<S: BodySink>(
        &self,
        source: &str,
        arena: &Arena,
        w_uri: SymId,
        sect_name_pos: usize,
        sink: &mut S,
    ) -> bool {
        let bytes = source.as_bytes();
        // Walk back from `sectPr` to find `<` (at most 64 bytes for prefix).
        let search_start = sect_name_pos.saturating_sub(64).max(self.pos);
        let mut tag_start = sect_name_pos;
        while tag_start > search_start {
            tag_start -= 1;
            let b = bytes[tag_start];
            if b == b'<' {
                break;
            }
            if matches!(b, b' ' | b'\t' | b'\r' | b'\n' | b'>' | b'/') {
                return false;
            }
        }
        if bytes.get(tag_start) != Some(&b'<') {
            return false;
        }
        // Ensure `sectPr` is the entire local name (preceded by `<` or `:`, followed by ws, `/`, or `>`).
        if sect_name_pos > tag_start + 1 && bytes[sect_name_pos - 1] != b':' {
            return false;
        }
        let after_name = sect_name_pos + 6;
        if !matches!(
            bytes.get(after_name),
            Some(b' ' | b'\t' | b'\r' | b'\n' | b'/' | b'>')
        ) {
            return false;
        }

        // Parse just this `<...sectPr>...</...sectPr>` element using a tiny scratch arena.
        let mut scratch = Arena {
            decoded: String::new(),
            pool: arena.pool.clone(),
            elems: Vec::with_capacity(16),
            attrs: Vec::with_capacity(16),
            texts: Vec::new(),
            root_ns_decls: Vec::new(),
        };
        let mut look = ParserState::new(self.content_start, self.limits.clone());
        look.pos = tag_start + 1;
        look.ns_bindings = self.ns_bindings.clone();
        look.w_binding = self.w_binding;
        look.seen_root = true;
        for frame in &self.stack[..2] {
            look.stack.push(OpenFrame {
                elem_id: NONE,
                raw_start: frame.raw_start,
                raw_end: frame.raw_end,
                last_child: NONE,
                last_is_text: false,
                ns_decl_count: 0,
            });
        }
        let Ok((elem_id, empty)) = look.parse_start_tag(source, &mut scratch, tag_start, true)
        else {
            return false;
        };
        if !empty {
            let len = bytes.len();
            while look.pos < len && look.stack.len() > 2 {
                if bytes[look.pos] == b'<' {
                    let ts = look.pos;
                    look.pos += 1;
                    if look.pos >= len {
                        return false;
                    }
                    match bytes[look.pos] {
                        b'/' => {
                            if look.parse_end_tag(source, &mut scratch, ts).is_err() {
                                return false;
                            }
                        }
                        b'?' => {
                            if look.parse_pi(source, ts).is_err() {
                                return false;
                            }
                        }
                        b'!' => {
                            if look
                                .parse_bang(source, &mut scratch, ts, true)
                                .ok()
                                .flatten()
                                .is_some()
                            {
                                return false;
                            }
                        }
                        _ => {
                            if look
                                .parse_start_tag(source, &mut scratch, ts, true)
                                .is_err()
                            {
                                return false;
                            }
                        }
                    }
                } else if look.parse_text(source, &mut scratch, true).is_err() {
                    return false;
                }
            }
            if look.stack.len() != 2 {
                return false;
            }
        }

        // Verify that only closing `</body_raw>` and `</root_raw>` (with optional XML whitespace)
        // remain to EOF — proving this `<sectPr>` sits directly inside `<w:body>`.
        let body_raw = &bytes[self.stack[1].raw_start..self.stack[1].raw_end];
        let root_raw = &bytes[self.stack[0].raw_start..self.stack[0].raw_end];
        let mut tail_pos = look.pos;
        let len = bytes.len();
        for expected in [body_raw, root_raw] {
            while tail_pos < len && is_xml_ws_byte(bytes[tail_pos]) {
                tail_pos += 1;
            }
            if bytes.get(tail_pos..tail_pos + 2) != Some(b"</") {
                return false;
            }
            tail_pos += 2;
            if bytes.get(tail_pos..tail_pos + expected.len()) != Some(expected) {
                return false;
            }
            tail_pos += expected.len();
            while tail_pos < len && is_xml_ws_byte(bytes[tail_pos]) {
                tail_pos += 1;
            }
            if bytes.get(tail_pos) != Some(&b'>') {
                return false;
            }
            tail_pos += 1;
        }
        while tail_pos < len && is_xml_ws_byte(bytes[tail_pos]) {
            tail_pos += 1;
        }
        if tail_pos != len {
            return false;
        }

        if elem_id != NONE {
            let el = ElemRef {
                source,
                arena: &scratch,
                id: elem_id,
            };
            if el.ns_id() == w_uri && el.known_tag() == KnownTag::SectPr {
                sink.sect_pr(el);
            }
        }
        true
    }

    #[cold]
    #[inline(never)]
    fn resolve_first_direct_sect_pr_slow<S: BodySink>(
        &self,
        source: &str,
        arena: &Arena,
        w_uri: SymId,
        sink: &mut S,
    ) {
        let mut scratch = Arena {
            decoded: String::new(),
            pool: arena.pool.clone(),
            elems: Vec::with_capacity(16),
            attrs: Vec::with_capacity(16),
            texts: Vec::new(),
            root_ns_decls: Vec::new(),
        };
        let mut look = ParserState::new(self.content_start, self.limits.clone());
        look.pos = self.pos;
        look.ns_bindings = self.ns_bindings.clone();
        look.w_binding = self.w_binding;
        look.seen_root = true;
        for frame in &self.stack[..2] {
            look.stack.push(OpenFrame {
                elem_id: NONE,
                raw_start: frame.raw_start,
                raw_end: frame.raw_end,
                last_child: NONE,
                last_is_text: false,
                ns_decl_count: 0,
            });
        }
        let bytes = source.as_bytes();
        let len = bytes.len();
        while look.pos < len {
            if bytes[look.pos] == b'<' {
                let tag_start = look.pos;
                look.pos += 1;
                if look.pos >= len {
                    return;
                }
                match bytes[look.pos] {
                    b'/' => {
                        let closed_depth = look.stack.len();
                        let Ok(closed_elem) = look.parse_end_tag(source, &mut scratch, tag_start)
                        else {
                            return;
                        };
                        if closed_depth == 2 {
                            return;
                        }
                        if closed_depth == 3 && closed_elem != NONE {
                            let el = ElemRef {
                                source,
                                arena: &scratch,
                                id: closed_elem,
                            };
                            if el.ns_id() == w_uri && el.known_tag() == KnownTag::SectPr {
                                sink.sect_pr(el);
                                return;
                            }
                            scratch.clear_nodes();
                        }
                    }
                    b'?' => {
                        if look.parse_pi(source, tag_start).is_err() {
                            return;
                        }
                    }
                    b'!' => {
                        let mat = look.stack.len() >= 3 && look.stack[2].elem_id != NONE;
                        if look
                            .parse_bang(source, &mut scratch, tag_start, mat)
                            .ok()
                            .flatten()
                            .is_some()
                        {
                            return;
                        }
                    }
                    _ => {
                        let depth_before = look.stack.len();
                        let materialize = if depth_before == 2 {
                            tag_name_ends_with_sect_pr(bytes, look.pos)
                        } else {
                            depth_before > 2 && look.stack[2].elem_id != NONE
                        };
                        let Ok((elem_id, empty)) =
                            look.parse_start_tag(source, &mut scratch, tag_start, materialize)
                        else {
                            return;
                        };
                        if depth_before == 2 && materialize && elem_id != NONE {
                            let el = ElemRef {
                                source,
                                arena: &scratch,
                                id: elem_id,
                            };
                            let is_match =
                                el.ns_id() == w_uri && el.known_tag() == KnownTag::SectPr;
                            if empty {
                                if is_match {
                                    sink.sect_pr(el);
                                    return;
                                }
                                scratch.clear_nodes();
                            } else if !is_match {
                                scratch.clear_nodes();
                                if let Some(top) = look.stack.last_mut() {
                                    top.elem_id = NONE;
                                    top.last_child = NONE;
                                }
                            }
                        }
                    }
                }
            } else {
                let mat = look.stack.len() >= 3 && look.stack[2].elem_id != NONE;
                if look.parse_text(source, &mut scratch, mat).is_err() {
                    return;
                }
            }
        }
    }
}

#[cold]
#[inline(never)]
fn tag_name_ends_with_sect_pr(bytes: &[u8], start: usize) -> bool {
    let mut pos = start;
    let len = bytes.len();
    while pos < len
        && !matches!(
            bytes[pos],
            b' ' | b'\t' | b'\r' | b'\n' | b'/' | b'>' | b'<'
        )
    {
        pos += 1;
    }
    bytes[start..pos].ends_with(b"sectPr")
}

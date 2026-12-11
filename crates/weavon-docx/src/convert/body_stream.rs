use super::*;

/// The sink of the streamed main document part. It turns each direct child
/// of `<w:body>` into body items, or into blocks when the reader does not
/// replay the package.
pub(super) struct BodyStream<'c, 'a, 'b> {
    pub(super) conv: &'c mut Converter<'a, 'b>,
    pub(super) ns: DocxNs,
    pub(super) page_width: f64,
    pub(super) raw_items: Vec<BodyItem>,
    pub(super) streamed_blocks: Vec<Block>,
    pub(super) list_counters: ListCounters,
    /// The source XML of each body item, when the reader replays the package.
    pub(super) raw_xml: Option<Vec<Option<Arc<str>>>>,
    pub(super) doc_rels: &'c parts::RelsIndex,
    pub(super) rels_part: &'c str,
}

impl BodySink for BodyStream<'_, '_, '_> {
    type Error = Error;

    fn root(&mut self, root: ElemRef<'_>, arena: &Arena) -> Result<SymId> {
        let main_ns = DocxNs::from_arena(arena);
        if main_ns.w_uri == 0 || !main_ns.is_w(root, "document") || root.prefix() != Some("w") {
            return Err(Error::Some(DOC_ERROR.into()));
        }
        self.ns = main_ns;
        Ok(main_ns.w_uri)
    }

    fn sect_pr(&mut self, sect: ElemRef<'_>) {
        self.page_width = extract_page_width_from_sect(sect, &self.ns);
    }

    fn fast_para(&mut self, view: FastParaView<'_>) -> Result<bool> {
        self.conv.page_width = self.page_width;
        self.conv.depth = 1;
        let direct = if self.raw_xml.is_none() {
            Some((&mut self.streamed_blocks, &mut self.list_counters))
        } else {
            None
        };
        let res = self
            .conv
            .try_fast_paragraph(view, self.doc_rels, &mut self.raw_items, direct);
        self.conv.depth = 0;
        let handled = res?;
        if handled && let Some(raw) = self.raw_xml.as_mut() {
            let para = view.para;
            raw.push(Some(Arc::<str>::from(
                &view.text.source[para.raw_start..para.raw_end],
            )));
        }
        Ok(handled)
    }

    fn fast_table(&mut self, view: FastTableView<'_>) -> Result<bool> {
        if self.raw_xml.is_some() {
            return Ok(false);
        }
        self.conv.page_width = self.page_width;
        self.conv.depth = 1;
        let res = self
            .conv
            .try_fast_table(view, self.doc_rels, &mut self.raw_items);
        self.conv.depth = 0;
        res
    }

    fn body_child(&mut self, child: ElemRef<'_>) -> Result<()> {
        let ns = &self.ns;
        let raw_items = &mut self.raw_items;
        let empty = self.raw_xml.is_none()
            && ns.is_w(child, "p")
            && !child.has_element_children()
            && self.conv.drops_empty_paragraph();
        if empty && raw_items.is_empty() {
            return Ok(());
        }
        self.conv.page_width = self.page_width;
        self.conv.depth = 1;
        let start = raw_items.len();
        let res = self.conv.parse_body_element(
            child,
            ns,
            self.rels_part,
            PartRels::Loaded(self.doc_rels),
            raw_items,
        );
        self.conv.depth = 0;
        if empty
            && let [.., before, last] = raw_items.as_slice()
            && raw_items.len() == start + 1
            && repeats_empty_paragraph(before, last)
        {
            raw_items.pop();
        }
        if let Some(raw) = self.raw_xml.as_mut() {
            if raw_items.len() == start + 1 && (ns.is_w(child, "p") || ns.is_w(child, "tbl")) {
                raw.push(child.raw_xml().map(Arc::<str>::from));
            } else {
                raw.resize(raw_items.len(), None);
            }
        }
        res
    }
}

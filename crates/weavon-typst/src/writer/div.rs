use super::*;

impl Renderer<'_> {
    /// Writes a div as a Typst block.
    pub(super) fn div(&mut self, attr: &Attr, blocks: &[Block], depth: usize) -> Result<Doc> {
        if attr.id == "refs"
            && (attr.has_class("hanging-indent") || attr.get("entry-spacing").is_some())
        {
            self.csl = attr.clone();
        }
        let (params, settings) = properties(attr, attr.get("lang"), self.native);
        let head = if params.is_empty() {
            "#block[\n".into()
        } else {
            weavon_data::concat3("#block(", &(params.join(", ")), ")[\n")
        };
        let tail = block_label(attr);
        let body = self.blocks(blocks, depth)?;
        let separator = if blocks.is_empty() {
            ""
        } else if !body.is_empty()
            && !matches!(
                blocks.last(),
                Some(Block::Plain(_) | Block::Header(..) | Block::RawBlock(..) | Block::Div(..))
            )
        {
            "\n\n"
        } else {
            "\n"
        };
        Ok(surround(
            if settings.is_empty() {
                head
            } else {
                weavon_data::concat3(&head, &settings, "\n")
            },
            body,
            if tail.is_empty() {
                weavon_data::concat2(separator, "]")
            } else {
                weavon_data::concat3(separator, "] ", &tail)
            },
        ))
    }
}

use weavon_ast::{Pandoc, Row, Table};
use weavon_core::shared::chunks::inspect_tree;
use weavon_core::{Error, Result};

/// Bounds the document before rendering or extracting plain text.
pub(super) fn validate_depth(doc: &Pandoc, limit: usize) -> Result<()> {
    inspect_tree(&doc.blocks, doc.meta.0.values(), limit, |_| {})
        .map_err(|_| Error::Parse("DOCX content is nested too deeply.".into()))
}

pub(super) fn rows(table: &Table) -> impl Iterator<Item = &Row> {
    table
        .head
        .rows
        .iter()
        .chain(
            table
                .bodies
                .iter()
                .flat_map(|body| body.head.iter().chain(&body.body)),
        )
        .chain(&table.foot.rows)
}

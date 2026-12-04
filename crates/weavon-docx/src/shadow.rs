use weavon_ast::{Attr, Block, Pandoc};
use weavon_core::{BlockHash, hash_block};

/// Identifies the complete document, including metadata stored outside the body blocks.
pub(crate) fn document_hash(doc: &Pandoc) -> BlockHash {
    hash_block(&Block::raw_block(
        weavon_ast::Format::new("weavon-docx-document"),
        weavon_ast::json::to_json(doc).into(),
    ))
}

/// Identifies a native field in the document and in the side table.
pub(crate) fn field_attr(key: &str, instruction: &str) -> Attr {
    Attr::new(
        "",
        vec!["word-field".into()],
        vec![
            ("field-key".into(), key.into()),
            ("instruction".into(), instruction.into()),
        ],
    )
}

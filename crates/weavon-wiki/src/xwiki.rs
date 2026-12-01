use weavon_ast::Pandoc;
use weavon_core::{Context, Result, WriterOptions};

use crate::dialect_writer::{self, Dialect};

pub(crate) fn write(
    doc: &Pandoc,
    options: &WriterOptions,
    context: &mut Context,
) -> Result<String> {
    dialect_writer::write(Dialect::XWiki, doc, options, context)
}

use crate::CrateResult as Result;
use weavon_ast::{Pandoc, Text};
use weavon_core::{Context, WriterOptions};

use crate::dialect_writer::{self, Dialect};

pub(crate) fn write(doc: &Pandoc, options: &WriterOptions, context: &mut Context) -> Result<Text> {
    dialect_writer::write(Dialect::XWiki, doc, options, context)
}

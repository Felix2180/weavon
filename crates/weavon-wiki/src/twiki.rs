use crate::CrateResult as Result;
use weavon_ast::Pandoc;
use weavon_core::{Context, ReaderOptions, Sources};

use crate::dialect_reader::{self, Dialect};

pub(crate) fn read(
    sources: &Sources,
    options: &ReaderOptions,
    context: &mut Context,
) -> Result<Pandoc> {
    dialect_reader::read(Dialect::TWiki, sources, options, context)
}

//! Review findings as tests, with oracle output from `tools/regressions.py`.
//! The generator writes one file. The tests are in one child module for each
//! subject, so put the new output of the generator in the same modules.

#![allow(
    clippy::unwrap_used,
    reason = "the test helpers stop the test with a panic on a failure"
)]

use weavon_ast::json::from_json;
use weavon_core::{
    CaptionPosition, CiteMethod, Context, FormatSpec, TopLevelDivision, WriterOptions,
};

fn render(input: &str, format: &str, set: impl FnOnce(&mut WriterOptions)) -> String {
    let doc = from_json(input).unwrap();
    let spec = FormatSpec::parse(format);
    let mut options = WriterOptions::default();
    options.extensions = spec.extensions().unwrap();
    set(&mut options);
    let mut context = Context::pure();
    let text = if spec.name == "beamer" {
        weavon_latex::write_beamer(&doc, &options, &mut context)
    } else {
        weavon_latex::write_latex(&doc, &options, &mut context)
    };
    let mut text = text.unwrap();
    if text.ends_with('\n') {
        text.pop();
    }
    text.into_string()
}

#[path = "regressions/beamer.rs"]
mod beamer;
#[path = "regressions/bibliography.rs"]
mod bibliography;
#[path = "regressions/blocks_and_inlines.rs"]
mod blocks_and_inlines;
#[path = "regressions/tables.rs"]
mod tables;

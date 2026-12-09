//! The layout model of a source document, kept beside the document tree.
//!
//! A reader of a page format (DOCX, PPTX, XLSX) fills a [`SceneDoc`] with
//! the page setup, paragraph styles, runs, tables and floats of the source.
//! The document tree stays as Pandoc gives it, so `-t native`, `-t json` and
//! Lua filters see no layout property. [`link`] connects the two again after
//! the filters ran: it tells a page writer which source nodes style each
//! tree block.

#![forbid(unsafe_code)]
#![cfg_attr(not(test), deny(clippy::disallowed_methods))]

mod link;
mod model;

pub use link::{Placement, link};
pub use model::*;
pub use weavon_core::BlockHash;

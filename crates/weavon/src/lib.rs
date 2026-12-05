//! Weavon: a document converter that is compatible with Pandoc 3.13.
//!
//! ```
//! use weavon::{Context, ReaderOptions, Sources, WriterOptions};
//!
//! let reader = weavon::formats::text_reader("json").unwrap();
//! let writer = weavon::formats::writer("json").unwrap();
//! let mut context = Context::pure();
//! let input = r#"{"pandoc-api-version":[1,23,1,2],"meta":{},"blocks":[]}"#;
//! let doc = reader.read(&Sources::from_text(input), &ReaderOptions::default(), &mut context).unwrap();
//! let output = writer.write(&doc, &WriterOptions::default(), &mut context).unwrap();
//! assert_eq!(output.into_bytes(), input.as_bytes());
//! ```
//!
//! The native engines of ADR 34 run only in [`CompatMode::Native`]:
//! [`pipeline`] (one conversion path), [`include`](mod@include) (`x_include`),
//! [`crossref`] (`x_crossref`), [`diagrams`] (`x_diagrams`),
//! [`charts`] (`x_charts`),
//! [`citations_lock`] (`--resolve-citations`), [`rag`] (clean Markdown,
//! chunks and `llms.txt`), [`lint`], `fmt` and `config` (`weavon.yaml`).
//! [`cache`] shares parsed files across the workers of a batch build.
//!
//! # Cargo features
//!
//! The default feature `all-formats` turns on each format family. An
//! embedder can select fewer families, for example
//! `default-features = false, features = ["format-markdown", "format-html"]`.
//! With no feature, only the `json` reader and writer exist.
//!
//! | Feature | Formats and modules |
//! | --- | --- |
//! | `format-markdown` | Markdown, CommonMark, the native Markdown dialects, `fmt` and `config` |
//! | `format-html` | HTML reader and writer, `--main-content` |
//! | `format-latex` | LaTeX reader and writer |
//! | `format-office` | DOCX, ODT, PPTX, XLSX, RTF, CSV and TSV |
//! | `format-epub` | EPUB (turns on `format-html`) |
//! | `format-xml` | DocBook, JATS and the other XML formats, `ipynb` |
//! | `format-academic` | BibTeX, BibLaTeX, RIS, Typst, Org and reStructuredText |
//! | `format-wiki` | The wiki formats |
//! | `format-markup` | `native`, roff, POD, AsciiDoc, Djot and the other markup formats |
//! | `citeproc` | The CSL citation processor and the bibliography readers |
//! | `reader-pdf` | The native-only `pdf` reader for born-digital PDF, `read_pdf` and the `PdfPageFallback` hook (opt-in, not in `all-formats`) |

#![forbid(unsafe_code)]

pub mod audit;
pub mod cache;
pub mod charts;
pub mod citations_lock;
#[cfg(feature = "format-markdown")]
pub mod config;
pub mod crossref;
pub mod diagrams;
#[cfg(feature = "format-markdown")]
pub mod fmt;
pub mod formats;
#[cfg(feature = "format-html")]
pub mod importers;
pub mod include;
pub mod json_format;
pub mod lint;
pub mod pipeline;
pub mod rag;
pub mod redact;
mod util;

pub use weavon_ast as ast;
#[cfg(feature = "citeproc")]
/// Reads BibTeX, BibLaTeX or RIS bibliography references for the citation filter.
pub use weavon_bibtex::references as bibliography_references;
/// CSL citation filter and processor.
#[cfg(feature = "citeproc")]
pub use weavon_citeproc as citeproc;
pub use weavon_core::*;
/// The born-digital PDF reader (ADR 34 item 6). Give a [`PdfPageFallback`]
/// to [`read_pdf_with_fallback`] to extract pages that have no text, for
/// example with OCR.
#[cfg(feature = "reader-pdf")]
pub use weavon_pdf::{
    PAGE_TRUNCATED_DIAGNOSTIC_CODE, PdfPageFallback, PdfPageInfo, SCANNED_PAGE_DIAGNOSTIC_CODE,
    STREAM_SKIPPED_DIAGNOSTIC_CODE, STRUCTURE_TREE_DIAGNOSTIC_CODE, read_pdf,
    read_pdf_with_fallback,
};

/// The version of Weavon.
pub const WEAVON_VERSION: &str = env!("CARGO_PKG_VERSION");

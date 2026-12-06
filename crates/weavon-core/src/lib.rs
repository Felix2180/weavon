//! Shared contracts for Weavon readers and writers.
//!
//! A reader turns input into a [`weavon_ast::Pandoc`] document. A writer turns
//! a document into output. Both get their options from this crate and do all
//! input, output and logging through a [`Context`].
//!
//! The coordinator of the project owns this crate. A reader or a writer must
//! not change the types here. See `docs/ARCHITECTURE.md`.

#![forbid(unsafe_code)]

pub mod compat;
mod context;
pub mod control;
pub mod diagnostics;
pub mod error;
mod extensions;
#[rustfmt::skip]
mod extensions_data;
mod format;
mod logging;
pub mod office_shadow;
pub mod options;
pub mod shared;
pub mod sniff;
pub mod spans;

pub use compat::CompatMode;
pub use context::{
    AddressPolicy, CapabilityPolicy, CommonState, ConfiguredNativeHost, Context, DependencyLog,
    FetchRequest, FetchResponse, Host, Limits, MediaBag, MediaItem, NativeHost, NetworkPolicy,
    PathKind, PathTimes, PolicyHost, ProcessOutput, ProcessRequest, PureHost, ReadDigest,
    RecordingHost, ScopedNativeHost, Term, Timestamp, TranslationLoader, check_address,
    follow_redirects, is_safe_media_segment, read_real_file_limited, resolve_redirect,
    write_real_media_file,
};
pub use control::{CancelToken, ProgressEvent, ProgressSink, Stage};
pub use diagnostics::{
    Diagnostic, DiagnosticFormat, LabeledSpan, Severity, did_you_mean, render_human, render_json,
    render_sarif,
};
pub use error::{DEADLINE_MESSAGE, Error, Result};
pub use extensions::{
    Extension, Extensions, FormatSpec, NATIVE_EXTENSIONS, default_extensions, format_extensions,
    supported_extensions, supported_extensions_for_mode,
};
pub use extensions_data::{ALL_EXTENSIONS, FORMAT_EXTENSIONS, FormatExtensions};
pub use format::{
    BinaryReader, BinaryWriter, Output, Reader, Source, Sources, TemplateWriter, TextReader,
    TextWriter, TextWriterFn, Writer,
};
pub use logging::{LogMessage, SourcePos, Verbosity};
pub use office_shadow::{
    BlockHash, OfficeFamily, OfficeShadow, SlideShadow, SourcePackage, hash_block,
};
pub use options::{
    CaptionPosition, CiteMethod, HighlightMethod, HtmlMathMethod, IpynbOutput, LoadedFile,
    ObfuscationMethod, ReaderOptions, ReferenceLocation, TopLevelDivision, TrackChanges,
    WrapOption, WriterOptions,
};
pub use sniff::{SniffConfidence, SniffedFormat, sniff_format};
pub use spans::{
    ByteSpan, FileId, IncludeOrigin, LineCol, LineIndex, NodeKind, NodePath, SourceMap,
    SourceRange, SourceSpan, SpanRecorder, SpanTable,
};
pub use weavon_ast::Text;
/// Template parser, compiler and renderer.
pub use weavon_templates as templates;

/// The Pandoc version that Weavon is compatible with.
pub const PANDOC_VERSION: &str = "3.14";

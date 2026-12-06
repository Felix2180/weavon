//! The native subcommands (ADR 34 items 5 to 9).
//!
//! Only native mode dispatches them. In compat mode, a word such as `lint`
//! is an input file name, as in Pandoc 3.13.

mod args;
mod assets;
mod audit;
pub mod batch;
mod chunk;
mod completions;
mod diff;
mod doctor;
mod document;
mod extract;
mod fmt;
mod git_setup;
mod init;
mod inspect;
mod lint;
mod lsp;
mod mcp;
mod merge;
mod preview;
pub mod redact;
mod setup;
mod watch;

use weavon::Result;

/// A native subcommand.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Subcommand {
    /// `weavon init`: a starter `weavon.yaml`.
    Init,
    /// `weavon build`: a parallel batch conversion.
    Build,
    /// `weavon watch`: a conversion again after each change of a dependency.
    Watch,
    /// `weavon chunk`: JSON Lines chunks for retrieval.
    Chunk,
    /// `weavon diff`: a semantic diff of two documents.
    Diff,
    /// `weavon lint`: document checks.
    Lint,
    /// `weavon fmt`: the Markdown formatter.
    Fmt,
    /// `weavon inspect`: the format, the extensions and the tree of a document.
    Inspect,
    /// `weavon doctor`: the environment checks.
    Doctor,
    /// `weavon setup`: the drop-in `pandoc` link.
    Setup,
    /// `weavon completions`: the shell completion scripts.
    Completions,
    /// `weavon mcp`: Model Context Protocol server (stdio and Streamable HTTP).
    Mcp,
    /// `weavon lsp`: Language Server Protocol server over stdio.
    Lsp,
    /// `weavon preview`: live browser preview with hot reload.
    Preview,
    /// `weavon extract`: extract documents and URLs into Markdown, JSON or chunks.
    Extract,
    /// `weavon redact`: deterministic PII, secret and metadata redaction.
    Redact,
    /// `weavon git-setup`: configure Git textconv diffs for binary documents.
    GitSetup,
    /// `weavon merge`: data-driven batch document generation and mail merge.
    Merge,
    /// `weavon audit`: the conversion loss and fidelity report.
    Audit,
}

/// The `server` command. The program dispatches it before the other
/// subcommands, so it is not a [`Subcommand`].
pub(crate) const SERVER: (&str, &str) = ("server", "Run the HTTP conversion server");

impl Subcommand {
    /// Each subcommand.
    pub const ALL: [Subcommand; 19] = [
        Subcommand::Init,
        Subcommand::Build,
        Subcommand::Watch,
        Subcommand::Chunk,
        Subcommand::Diff,
        Subcommand::Lint,
        Subcommand::Fmt,
        Subcommand::Inspect,
        Subcommand::Doctor,
        Subcommand::Setup,
        Subcommand::Completions,
        Subcommand::Mcp,
        Subcommand::Lsp,
        Subcommand::Preview,
        Subcommand::Extract,
        Subcommand::Redact,
        Subcommand::GitSetup,
        Subcommand::Merge,
        Subcommand::Audit,
    ];

    /// Returns the word of the subcommand.
    pub fn name(self) -> &'static str {
        match self {
            Subcommand::Init => "init",
            Subcommand::Setup => "setup",
            Subcommand::Chunk => "chunk",
            Subcommand::Diff => "diff",
            Subcommand::Lint => "lint",
            Subcommand::Fmt => "fmt",
            Subcommand::Inspect => "inspect",
            Subcommand::Doctor => "doctor",
            Subcommand::Build => "build",
            Subcommand::Watch => "watch",
            Subcommand::Completions => "completions",
            Subcommand::Mcp => "mcp",
            Subcommand::Lsp => "lsp",
            Subcommand::Preview => "preview",
            Subcommand::Extract => "extract",
            Subcommand::Redact => "redact",
            Subcommand::GitSetup => "git-setup",
            Subcommand::Merge => "merge",
            Subcommand::Audit => "audit",
        }
    }

    /// Returns the one-line summary of the subcommand for `--help` and the
    /// completion scripts.
    pub fn summary(self) -> &'static str {
        match self {
            Subcommand::Init => "Write a starter weavon.yaml or project template",
            Subcommand::Setup => "Set up drop-in mode (weavon as pandoc) or fonts",
            Subcommand::Build => "Convert many files or multi-target books in parallel",
            Subcommand::Watch => "Convert again after each change of a dependency",
            Subcommand::Chunk => "Split a document into JSON Lines chunks for retrieval",
            Subcommand::Diff => "Show a semantic diff of two documents",
            Subcommand::Lint => "Check a document for problems",
            Subcommand::Fmt => "Format Markdown",
            Subcommand::Inspect => "Show the format, extensions and tree of a document",
            Subcommand::Doctor => "Check the environment",
            Subcommand::Completions => "Print a shell completion script",
            Subcommand::Mcp => "Run the Model Context Protocol (MCP) server",
            Subcommand::Lsp => "Run the Language Server Protocol (LSP) server",
            Subcommand::Preview => "Start a live preview server with hot reload",
            Subcommand::Extract => "Extract documents or URLs to Markdown, JSON or chunks",
            Subcommand::Redact => "Redact PII, secrets and metadata deterministically",
            Subcommand::GitSetup => "Configure Git textconv diffs for Office and PDF files",
            Subcommand::Merge => "Generate documents in parallel from a template and dataset",
            Subcommand::Audit => "Report what a conversion drops, degrades or flattens",
        }
    }

    /// Returns the subcommand for a word.
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|command| command.name() == name)
    }

    pub(crate) fn usage(self) -> &'static str {
        match self {
            Subcommand::Init => init::USAGE,
            Subcommand::Setup => setup::USAGE,
            Subcommand::Chunk => chunk::USAGE,
            Subcommand::Diff => diff::USAGE,
            Subcommand::Lint => lint::USAGE,
            Subcommand::Fmt => fmt::USAGE,
            Subcommand::Inspect => inspect::USAGE,
            Subcommand::Doctor => doctor::USAGE,
            Subcommand::Build => batch::USAGE,
            Subcommand::Watch => watch::USAGE,
            Subcommand::Completions => completions::USAGE,
            Subcommand::Mcp => mcp::USAGE,
            Subcommand::Lsp => lsp::USAGE,
            Subcommand::Preview => preview::USAGE,
            Subcommand::Extract => extract::USAGE,
            Subcommand::Redact => redact::USAGE,
            Subcommand::GitSetup => git_setup::USAGE,
            Subcommand::Merge => merge::USAGE,
            Subcommand::Audit => audit::USAGE,
        }
    }
}

/// Runs a subcommand with the arguments after its word and returns the
/// exit code.
///
/// # Errors
///
/// A bad option gives [`weavon::Error::Option`]. A read, conversion or
/// write error stops the subcommand.
pub fn run(command: Subcommand, arguments: &[String]) -> Result<i32> {
    let help = arguments
        .iter()
        .take_while(|arg| *arg != "--")
        .any(|arg| arg == "-h" || arg == "--help");
    if help {
        crate::write_stdout(command.usage().as_bytes())?;
        return Ok(0);
    }
    match command {
        Subcommand::Init => init::run(arguments),
        Subcommand::Setup => setup::run(arguments),
        Subcommand::Chunk => chunk::run(arguments),
        Subcommand::Diff => diff::run(arguments),
        Subcommand::Lint => lint::run(arguments),
        Subcommand::Fmt => fmt::run(arguments),
        Subcommand::Inspect => inspect::run(arguments),
        Subcommand::Doctor => doctor::run(arguments),
        Subcommand::Build => batch::run(arguments),
        Subcommand::Watch => watch::run(arguments),
        Subcommand::Completions => completions::run(arguments),
        Subcommand::Mcp => mcp::run(arguments),
        Subcommand::Lsp => lsp::run(arguments),
        Subcommand::Preview => preview::run(arguments),
        Subcommand::Extract => extract::run(arguments),
        Subcommand::Redact => redact::run(arguments),
        Subcommand::GitSetup => git_setup::run(arguments),
        Subcommand::Merge => merge::run(arguments),
        Subcommand::Audit => audit::run(arguments),
    }
}

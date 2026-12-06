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
        crate::cold_text::get(crate::cold_text::SUBCOMMAND_SUMMARIES)
            .lines()
            .nth(self as usize)
            .unwrap_or_default()
    }

    /// Returns the subcommand for a word.
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|command| command.name() == name)
    }

    pub(crate) fn usage(self) -> &'static str {
        use crate::cold_text as ct;
        match self {
            Subcommand::Build => USAGE_BATCH_TEXT,
            Subcommand::Merge => USAGE_MERGE_TEXT,
            Subcommand::Diff => USAGE_DIFF_TEXT,
            Subcommand::Init => ct::get(ct::USAGE_INIT),
            Subcommand::Setup => ct::get(ct::USAGE_SETUP),
            Subcommand::Chunk => ct::get(ct::USAGE_CHUNK),
            Subcommand::Lint => ct::get(ct::USAGE_LINT),
            Subcommand::Fmt => ct::get(ct::USAGE_FMT),
            Subcommand::Inspect => ct::get(ct::USAGE_INSPECT),
            Subcommand::Doctor => ct::get(ct::USAGE_DOCTOR),
            Subcommand::Watch => ct::get(ct::USAGE_WATCH),
            Subcommand::Completions => ct::get(ct::USAGE_COMPLETIONS),
            Subcommand::Mcp => ct::get(ct::USAGE_MCP),
            Subcommand::Lsp => ct::get(ct::USAGE_LSP),
            Subcommand::Preview => ct::get(ct::USAGE_PREVIEW),
            Subcommand::Extract => ct::get(ct::USAGE_EXTRACT),
            Subcommand::Redact => ct::get(ct::USAGE_REDACT),
            Subcommand::GitSetup => ct::get(ct::USAGE_GIT_SETUP),
            Subcommand::Audit => ct::get(ct::USAGE_AUDIT),
        }
    }
}

const USAGE_BATCH_TEXT: &str = "\
Usage: weavon build [INPUTS...] [--output-dir DIR] [OPTIONS]
       weavon build [--target all|pdf,epub,docx,html] [--output-dir DIR] [OPTIONS]

Converts files, folders and glob patterns (*, ?, **) in parallel, or builds a
multi-target book/project from weavon.yaml (`chapters` and `targets`). The
output folder mirrors the input tree for file batches, or receives each target
output (PDF, EPUB, DOCX, HTML + search.json) for multi-target projects.

Options:
      --output-dir DIR     The output folder (default: output-dir in weavon.yaml or dist).
      --target TARGETS     Targets to build for a weavon.yaml project (all or comma list).
      --config PATH        Use a specific weavon.yaml project file.
      --trust-config       Trust paths, styles, templates and filters of weavon.yaml.
  -f, --from FORMAT        The input format. The default comes from each
                           file extension.
  -t, --to FORMAT          The output format. The default is html.
  -j, --jobs N             The number of threads. The default is the number
                           of processors, up to 8.
      --keep-going         Convert the other files after a failure.
      --emit-llms-txt      Write llms.txt and llms-full.txt in DIR.
      --optimize-assets    Deduplicate and optimize images into DIR/assets/.
      --max-image-width N  Max width in pixels for image downscaling (default: 1600).
      --profile NAME       Use a profile of weavon.yaml.
      --clean-output       Remove previously planned output files before building.
      --clean-markup       Clean markup for LLM and retrieval output (batch mode).
      --clean              Legacy alias: --clean-output in book mode, --clean-markup in batch mode.
      --main-content       Keep only the main article of HTML input.
      --base-url URL       Resolve relative links and images against URL.
      --cache-dir DIR      Persistent build cache folder (default: .weavon-cache).
      --no-cache           Disable reading and writing the persistent build cache.
  -s, --standalone         Write complete documents.
      --verbose            Print cache hit/miss statistics and build details.
  -h, --help               Show this text.
";

const USAGE_MERGE_TEXT: &str = "\
Usage: weavon merge TEMPLATE --data DATA_FILE --output-dir DIR [OPTIONS]

Generates one output document per row of DATA_FILE (CSV, TSV, JSON, YAML or
XLSX) by rendering Mustache-style placeholders ({{field}}, {{customer.name}},
{{#if ...}}...{{else}}...{{/if}}, {{#unless ...}}...{{/unless}},
{{#each items}}...{{/each}}) in TEMPLATE and converting each row in parallel.

Options:
  -d, --data FILE          Dataset file (.csv, .tsv, .json, .yaml, .yml, .xlsx).
      --data-format FMT    Override data format (csv, tsv, json, yaml, xlsx).
      --sheet NAME         XLSX worksheet name or 1-based sheet index.
      --range A1:Z99       XLSX cell range (for example A1:D50).
      --output-dir DIR     Directory to write generated files into.
      --filename PATTERN   Output filename template (default: row-{{@index}}.EXT).
  -f, --from FORMAT        Input format of TEMPLATE (default: extension or sniff).
  -t, --to FORMAT          Output format (default: inferred from filename or html).
      --pdf-engine ENGINE  PDF engine for .pdf output (default: embedded).
      --pdf-preset PRESET  Embedded PDF preset (article|report|book|letter|resume|slides).
      --pdf-standard STD   Embedded PDF standard (none|a-2b|a-2u|ua-1).
      --template PATH      Custom Pandoc/Weavon output layout template.
      --css PATH           Stylesheet for HTML or embedded PDF output.
  -s, --standalone         Write complete standalone documents.
      --strict             Fail when a {{placeholder}} field is undefined.
  -j, --jobs N             Worker threads (default: CPUs up to 8).
      --keep-going         Continue rendering remaining rows after a row error.
      --dry-run            Validate data, template and paths without writing files.
      --sandbox            Disable external processes, network and filesystem reads.
      --json               Write a machine-readable JSON summary to standard output.
  -h, --help               Show this text.
";

const USAGE_DIFF_TEXT: &str = "\
Usage: weavon diff OLD NEW [OPTIONS]

Compares two documents block by block and word by word. The inputs can
have any input format.

Options:
  -f, --from FORMAT       The input format of both documents.
      --from-old FORMAT   The input format of OLD.
      --from-new FORMAT   The input format of NEW.
  -t, --to FORMAT         criticmarkup, html, markdown, docx, json or pdf.
                          The default comes from the extension of -o, else
                          criticmarkup. The built-in engine writes the PDF.
      --author NAME       The author of each change.
      --date ISO          The date of each change.
      --no-word-level     Compare whole blocks only.
      --stats             Write the counts of the changes to standard error.
      --exit-code         Exit with status 1 when documents differ, 0 when identical.
  -s, --standalone        Write a complete HTML page.
  -o, --output FILE       Write to FILE instead of standard output.
  -h, --help              Show this text.
";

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

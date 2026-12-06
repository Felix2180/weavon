//! `weavon build` and `--output-dir`: a parallel batch conversion (ADR 34
//! items 5 and 6).
//!
//! The inputs are files, folders and glob patterns (`*`, `?` and `**`). A
//! folder gives each document file in it and in its subfolders. The batch
//! mirrors the tree of each input under the output folder, gives each output
//! the file extension of the output format, and converts the files on
//! `--jobs` threads. Each file has the full conversion of the command line.
//!
//! The workers share one [`BatchCache`], so a template, a CSL style or a
//! bibliography that each file uses is read from the disk one time.
//!
//! The folder walk does not follow a link to a folder, so a link loop
//! cannot stop it. Two inputs with one output path stop the batch before
//! any conversion starts.

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::ffi::OsString;
use std::fmt::Write as _;
use std::io::Write as _;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;
use weavon::ast::SortCold as _;

use weavon::ast::json::JsonWriter;
use weavon::ast::{Block, Inline, MetaValue, Pandoc};
use weavon::cache::{
    BatchCache, CacheKeyBuilder, CachedHost, DEFAULT_CACHE_DIR, DepDigest, PersistentCache,
    hash_file_content,
};
use weavon::charts::{ChartOptions, expand_charts};
use weavon::config::{ResolvedConfig, TargetConfig};
use weavon::crossref::{CrossrefOptions, chapters_from_meta, resolve_crossrefs_with_cache};
use weavon::diagrams::{DiagramOptions, DiagramOutput, expand_diagrams_with_cache};
use weavon::include::{IncludeOptions, expand_includes};
use weavon::rag::{LlmsEntry, clean_ast_for_llm, render_llms_txt};
use weavon::{
    CompatMode, Context, DiagnosticFormat, Error, Extension, Extensions, FormatSpec, Output,
    Reader, ReaderOptions, Result, ScopedNativeHost, Source, Sources, Verbosity, WriterOptions,
    default_extensions, formats,
    shared::{stringify, stringify_blocks, stringify_meta},
};
use weavon_yaml::{
    Entrance, Kind as YamlKind, Limits as YamlLimits, Node as YamlNode, ResolveOptions,
    Value as YamlValue,
};

use super::assets::{self, AssetOptimizer, AssetReadPolicy};
use super::document::{native_context, note};
use crate::node::NodeExt;
use crate::settings::Settings;

pub(super) const USAGE: &str = "\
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
      --clean              Clean previous outputs (book mode) or clean Markdown (batch).
      --main-content       Keep only the main article of HTML input.
      --base-url URL       Resolve relative links and images against URL.
      --cache-dir DIR      Persistent build cache folder (default: .weavon-cache).
      --no-cache           Disable reading and writing the persistent build cache.
  -s, --standalone         Write complete documents.
      --verbose            Print cache hit/miss statistics and build details.
  -h, --help               Show this text.
";

/// The largest default number of threads.
const MAX_DEFAULT_JOBS: usize = 8;

/// Returns `true` for file extensions that a folder walk takes as documents.
fn is_document_extension(ext: &str) -> bool {
    matches!(
        ext,
        "adoc"
            | "asciidoc"
            | "dj"
            | "docx"
            | "dokuwiki"
            | "epub"
            | "fb2"
            | "htm"
            | "html"
            | "ipynb"
            | "latex"
            | "ltx"
            | "markdown"
            | "md"
            | "mdown"
            | "mdwn"
            | "mkd"
            | "mkdn"
            | "muse"
            | "odt"
            | "opml"
            | "org"
            | "rst"
            | "rtf"
            | "t2t"
            | "tex"
            | "textile"
            | "typ"
            | "wiki"
            | "xhtml"
    )
}

/// One file of the batch.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Job {
    /// The input path.
    input: String,
    /// The path of the input below its root, with `/` separators.
    relative: String,
}

/// The result of one file.
struct Done {
    error: Option<String>,
    llms: Option<LlmsEntry>,
}

/// Options extracted for multi-target project / book builds.
#[derive(Default)]
struct BookCli {
    targets: Vec<String>,
    config: Option<String>,
    profile: Option<String>,
    output_dir: Option<String>,
    jobs: Option<usize>,
    keep_going: bool,
    no_config: bool,
    trust_config: bool,
    clean: bool,
    sandbox: bool,
    offline: bool,
    pdf_preset: Option<String>,
    pdf_standard: Option<String>,
    optimize_assets: bool,
    max_image_width: Option<u32>,
    cache_dir: Option<String>,
    no_cache: bool,
    verbose: bool,
    json_summary: bool,
    from: Option<String>,
    metadata: Vec<(String, String)>,
    variables: Vec<(String, String)>,
    template: Option<String>,
    csl: Option<String>,
    bibliography: Vec<String>,
    reference_doc: Option<String>,
    css: Vec<String>,
    toc: Option<bool>,
    number_sections: Option<bool>,
    positionals: Vec<String>,
    has_legacy_flags: bool,
    unsupported_book_option: Option<String>,
    unknown_option: Option<String>,
}

/// Resolved destination paths for one book target, pre-validated for
/// containment and zero collisions before any worker starts.
struct TargetPlan {
    target: TargetConfig,
    output_path: PathBuf,
    search_path: Option<PathBuf>,
    search_fetch_name: Option<String>,
}

static ATOMIC_TMP_COUNTER: AtomicU64 = AtomicU64::new(0);

fn parse_key_value_arg(raw: &str) -> (String, String) {
    if let Some((k, v)) = raw.split_once('=') {
        (k.to_owned(), v.to_owned())
    } else if let Some((k, v)) = raw.split_once(':') {
        (k.to_owned(), v.to_owned())
    } else {
        (raw.to_owned(), "true".to_owned())
    }
}

fn scan_build_args(arguments: &[String]) -> Result<BookCli> {
    let mut cli = BookCli::default();
    let mut iter = arguments.iter();
    let mut only_pos = false;
    while let Some(arg) = iter.next() {
        if only_pos || arg == "-" || !arg.starts_with('-') {
            cli.positionals.push(arg.clone());
            continue;
        }
        if arg == "--" {
            only_pos = true;
            continue;
        }
        let next_val = |name: &str,
                        inline: Option<&str>,
                        it: &mut std::slice::Iter<'_, String>|
         -> Result<String> {
            match inline {
                Some(v) => Ok(v.to_owned()),
                None => it.next().cloned().ok_or_else(|| {
                    Error::Option(
                        format!("weavon build: option `{name}' requires an argument").into(),
                    )
                }),
            }
        };
        if let Some(long) = arg.strip_prefix("--") {
            let (name, inline) = match long.split_once('=') {
                Some((k, v)) => (k, Some(v)),
                None => (long, None),
            };
            match name {
                "target" => cli.targets.push(next_val("--target", inline, &mut iter)?),
                "config" => cli.config = Some(next_val("--config", inline, &mut iter)?),
                "profile" => cli.profile = Some(next_val("--profile", inline, &mut iter)?),
                "output-dir" => cli.output_dir = Some(next_val("--output-dir", inline, &mut iter)?),
                "jobs" => {
                    let raw = next_val("--jobs", inline, &mut iter)?;
                    cli.jobs = Some(crate::native::parse_jobs(&raw)?);
                }
                "keep-going" => cli.keep_going = true,
                "no-config" => cli.no_config = true,
                "trust-config" => cli.trust_config = true,
                "clean" => cli.clean = true,
                "sandbox" => {
                    cli.sandbox = !inline.is_some_and(|v| v.eq_ignore_ascii_case("false"));
                }
                "offline" => cli.offline = true,
                "pdf-preset" => {
                    let raw = next_val("--pdf-preset", inline, &mut iter)?;
                    cli.pdf_preset = Some(crate::native::parse_pdf_preset(&raw)?);
                }
                "pdf-standard" => {
                    let raw = next_val("--pdf-standard", inline, &mut iter)?;
                    cli.pdf_standard = Some(crate::native::parse_pdf_standard(&raw)?);
                }
                "optimize-assets" => cli.optimize_assets = true,
                "max-image-width" => {
                    let raw = next_val("--max-image-width", inline, &mut iter)?;
                    cli.max_image_width = Some(crate::native::parse_max_image_width(&raw)?);
                }
                "cache-dir" => cli.cache_dir = Some(next_val("--cache-dir", inline, &mut iter)?),
                "no-cache" => cli.no_cache = true,
                "verbose" => cli.verbose = true,
                "diagnostics" => {
                    let raw = next_val("--diagnostics", inline, &mut iter)?;
                    if raw.eq_ignore_ascii_case("json") {
                        cli.json_summary = true;
                    }
                }
                "from" | "read" => {
                    cli.has_legacy_flags = true;
                    cli.from = Some(next_val(&format!("--{name}"), inline, &mut iter)?);
                }
                "metadata" => {
                    cli.has_legacy_flags = true;
                    let raw = next_val("--metadata", inline, &mut iter)?;
                    cli.metadata.push(parse_key_value_arg(&raw));
                }
                "variable" => {
                    cli.has_legacy_flags = true;
                    let raw = next_val("--variable", inline, &mut iter)?;
                    cli.variables.push(parse_key_value_arg(&raw));
                }
                "template" => {
                    cli.has_legacy_flags = true;
                    cli.template = Some(next_val("--template", inline, &mut iter)?);
                }
                "csl" => {
                    cli.has_legacy_flags = true;
                    cli.csl = Some(next_val("--csl", inline, &mut iter)?);
                }
                "bibliography" => {
                    cli.has_legacy_flags = true;
                    cli.bibliography
                        .push(next_val("--bibliography", inline, &mut iter)?);
                }
                "reference-doc" => {
                    cli.has_legacy_flags = true;
                    cli.reference_doc = Some(next_val("--reference-doc", inline, &mut iter)?);
                }
                "css" => {
                    cli.has_legacy_flags = true;
                    cli.css.push(next_val("--css", inline, &mut iter)?);
                }
                "toc" | "table-of-contents" => {
                    cli.has_legacy_flags = true;
                    cli.toc = Some(parse_inline_bool(&format!("--{name}"), inline)?);
                }
                "no-toc" => {
                    cli.has_legacy_flags = true;
                    cli.toc = Some(false);
                }
                "number-sections" => {
                    cli.has_legacy_flags = true;
                    cli.number_sections = Some(parse_inline_bool("--number-sections", inline)?);
                }
                "to" | "write" | "output" | "base-url" | "include-root" | "diagram-cache"
                | "citations-lockfile" | "resolve-citations" | "pdf-fallback" => {
                    cli.has_legacy_flags = true;
                    if cli.unsupported_book_option.is_none() {
                        cli.unsupported_book_option = Some(format!("--{name}"));
                    }
                    if inline.is_none() {
                        let _ = iter.next();
                    }
                }
                "standalone"
                | "main-content"
                | "emit-llms-txt"
                | "math-svg"
                | "docx-live-fields"
                | "allow-include-outside"
                | "print-config" => {
                    cli.has_legacy_flags = true;
                    if cli.unsupported_book_option.is_none() {
                        cli.unsupported_book_option = Some(format!("--{name}"));
                    }
                }
                _ => {
                    cli.has_legacy_flags = true;
                    if cli.unknown_option.is_none() {
                        cli.unknown_option = Some(format!("--{name}"));
                    }
                }
            }
            continue;
        }
        // Short option (supports attached values like `-j4`, `-fgfm`, `-Mtitle=Draft`)
        let short = &arg[1..];
        let mut chars = short.chars();
        let Some(first) = chars.next() else {
            continue;
        };
        let rest = chars.as_str();
        let take_short_val =
            |flag: &str, rest: &str, it: &mut std::slice::Iter<'_, String>| -> Result<String> {
                if !rest.is_empty() {
                    Ok(rest.to_owned())
                } else {
                    next_val(flag, None, it)
                }
            };
        match first {
            'j' => {
                let raw = take_short_val("-j", rest, &mut iter)?;
                cli.jobs = Some(crate::native::parse_jobs(&raw)?);
            }
            'f' | 'r' => {
                cli.has_legacy_flags = true;
                cli.from = Some(take_short_val(&format!("-{first}"), rest, &mut iter)?);
            }
            'M' => {
                cli.has_legacy_flags = true;
                let raw = take_short_val("-M", rest, &mut iter)?;
                cli.metadata.push(parse_key_value_arg(&raw));
            }
            'V' => {
                cli.has_legacy_flags = true;
                let raw = take_short_val("-V", rest, &mut iter)?;
                cli.variables.push(parse_key_value_arg(&raw));
            }
            'c' => {
                cli.has_legacy_flags = true;
                cli.css.push(take_short_val("-c", rest, &mut iter)?);
            }
            'N' if rest.is_empty() => {
                cli.has_legacy_flags = true;
                cli.number_sections = Some(true);
            }
            't' | 'w' | 'o' | 'd' => {
                cli.has_legacy_flags = true;
                if cli.unsupported_book_option.is_none() {
                    cli.unsupported_book_option = Some(format!("-{first}"));
                }
                if rest.is_empty() {
                    let _ = iter.next();
                }
            }
            's' if rest.is_empty() => {
                cli.has_legacy_flags = true;
                if cli.unsupported_book_option.is_none() {
                    cli.unsupported_book_option = Some("-s".to_owned());
                }
            }
            _ => {
                cli.has_legacy_flags = true;
                if cli.unknown_option.is_none() {
                    cli.unknown_option = Some(arg.clone());
                }
            }
        }
    }
    Ok(cli)
}

fn load_raw_book_config(
    cli: &BookCli,
    host: &mut dyn weavon::Host,
) -> Result<Option<(ResolvedConfig, bool)>> {
    let native = crate::native::NativeSettings {
        config: cli.config.clone(),
        profile: cli.profile.clone(),
        no_config: cli.no_config,
        trust_config: cli.trust_config,
        ..Default::default()
    };
    crate::native::config::load(&native, cli.sandbox, &cli.positionals, host)
}

/// Unconditionally removes `pdf-css` from both `metadata` and `variables`
/// (and their origin records), returning `true` when either map contained it.
fn strip_untrusted_book_pdf_css(config: &mut ResolvedConfig) -> bool {
    let removed_meta = config.metadata.remove("pdf-css").is_some();
    let removed_var = config.variables.remove("pdf-css").is_some();
    if removed_meta || removed_var {
        config.origins.remove("metadata.pdf-css");
        config.origins.remove("variables.pdf-css");
        true
    } else {
        false
    }
}

fn parse_inline_bool(flag: &str, inline: Option<&str>) -> Result<bool> {
    match inline {
        None => Ok(true),
        Some(v) if v.eq_ignore_ascii_case("true") || v.eq_ignore_ascii_case("yes") || v == "1" => {
            Ok(true)
        }
        Some(v) if v.eq_ignore_ascii_case("false") || v.eq_ignore_ascii_case("no") || v == "0" => {
            Ok(false)
        }
        Some(v) => Err(Error::Option(
            format!("weavon build: invalid value '{v}' for {flag} (use true or false).").into(),
        )),
    }
}

fn resolve_book_pdf_css_paths(config: &mut ResolvedConfig) {
    let project_dir = config
        .config_path
        .as_deref()
        .map(crate::native::config::parent_folder)
        .unwrap_or_else(|| ".".to_owned());
    for map in [&mut config.metadata, &mut config.variables] {
        if let Some(value) = map.get_mut("pdf-css") {
            let trimmed = value.trim();
            if !trimmed.contains('{')
                && trimmed.to_ascii_lowercase().ends_with(".css")
                && !Path::new(trimmed).is_absolute()
            {
                *value = join(&project_dir, trimmed);
            }
        }
    }
}

fn apply_book_trust_policy(config: ResolvedConfig, trusted: bool) -> ResolvedConfig {
    if trusted {
        return config;
    }
    let name = config
        .config_path
        .as_deref()
        .and_then(|path| path.rsplit(['/', '\\']).next())
        .unwrap_or("weavon.yaml")
        .to_owned();
    let had_skipped = !config.unsafe_keys_present().is_empty()
        || config.variables.contains_key("pdf-max-pages")
        || config
            .metadata
            .get("pdf-fallback")
            .is_some_and(|v| v.eq_ignore_ascii_case("fragment"))
        || config
            .targets
            .iter()
            .any(|t| t.template.is_some() || t.reference_doc.is_some() || !t.css.is_empty());
    let mut restricted = crate::native::config::restrict(config);
    restricted.restrict_book_targets();
    let skipped_pdf_css = strip_untrusted_book_pdf_css(&mut restricted);
    if skipped_pdf_css {
        let _ = writeln!(
            std::io::stderr(),
            "[WARNING] {name}: 'pdf-css' needs --trust-config and was skipped"
        );
    }
    if had_skipped || skipped_pdf_css {
        let _ = writeln!(
            std::io::stderr(),
            "hint: rerun with 'weavon build --trust-config' to apply skipped settings from {name}"
        );
    }
    restricted
}

fn apply_book_cli_overrides(config: &mut ResolvedConfig, cli: &BookCli) {
    if let Some(from) = &cli.from {
        config.from = Some(from.clone());
    }
    for (k, v) in &cli.metadata {
        if k == "title" {
            config.title = Some(v.clone());
        }
        config.metadata.insert(k.clone(), v.clone());
    }
    for (k, v) in &cli.variables {
        config.variables.insert(k.clone(), v.clone());
    }
    if let Some(tpl) = &cli.template {
        config.template = Some(tpl.clone());
        for target in &mut config.targets {
            target.template = None;
        }
    }
    if let Some(csl) = &cli.csl {
        config.csl = Some(csl.clone());
    }
    if !cli.bibliography.is_empty() {
        config.bibliography.extend(cli.bibliography.iter().cloned());
    }
    if let Some(ref_doc) = &cli.reference_doc {
        config.reference_doc = Some(ref_doc.clone());
        for target in &mut config.targets {
            target.reference_doc = None;
        }
    }
    if !cli.css.is_empty() {
        config.css.extend(cli.css.iter().cloned());
        for target in &mut config.targets {
            if !target.css.is_empty() {
                target.css.extend(cli.css.iter().cloned());
            }
        }
    }
    if let Some(toc) = cli.toc {
        config.toc = Some(toc);
        for target in &mut config.targets {
            target.toc = Some(toc);
        }
    }
    if let Some(number_sections) = cli.number_sections {
        config.number_sections = Some(number_sections);
        for target in &mut config.targets {
            target.number_sections = Some(number_sections);
        }
    }
}

pub(super) fn run(arguments: &[String]) -> Result<i32> {
    let cli = scan_build_args(arguments)?;
    let wants_target = !cli.targets.is_empty();
    if wants_target {
        if let Some(unknown) = &cli.unknown_option {
            return Err(Error::Option(
                format!(
                    "weavon build: unknown option {unknown}.\nTry weavon build --help for more information."
                )
                .into(),
            ));
        }
        if let Some(unsupported) = &cli.unsupported_book_option {
            return Err(Error::Option(
                format!(
                    "weavon build: option {unsupported} cannot be used with --target.\nTry omitting --target for batch conversion, or set the option in weavon.yaml."
                )
                .into(),
            ));
        }
        return run_project_build(&cli);
    }
    if cli.positionals.is_empty() && !cli.no_config && !cli.sandbox && !cli.has_legacy_flags {
        let mut host = weavon::NativeHost;
        if let Some((cfg, trusted)) = load_raw_book_config(&cli, &mut host)?
            && cfg.is_multi_target()
        {
            let mut cfg = apply_book_trust_policy(cfg, trusted);
            resolve_book_pdf_css_paths(&mut cfg);
            return run_multi_target_book(&cli, cfg, trusted);
        }
    }
    match crate::native_settings("weavon", arguments, &mut weavon::NativeHost)? {
        crate::NativeRun::Exit(code) => Ok(code),
        crate::NativeRun::Convert(mut settings, positional) => {
            if settings.native.output_dir.is_none() {
                settings.native.output_dir = Some("dist".to_owned());
            }
            let output_dir = settings.native.output_dir.as_deref().unwrap_or("dist");
            if cli.output_dir.is_none() {
                let mut host = weavon::NativeHost;
                let project_dir = load_raw_book_config(&cli, &mut host)?
                    .and_then(|(cfg, _)| cfg.config_path)
                    .map(|path| crate::native::config::parent_folder(&path))
                    .unwrap_or_else(|| ".".to_owned());
                let canonical_project_root =
                    resolve_real_path(Path::new(&project_dir)).map_err(|error| {
                        weavon::error::io_error(&project_dir, "canonicalize", &error)
                    })?;
                ensure_within_root(
                    &canonical_project_root,
                    Path::new(output_dir),
                    "output-dir",
                    output_dir,
                )?;
            }
            run_conversion_batch(*settings, positional)
        }
    }
}

fn run_project_build(cli: &BookCli) -> Result<i32> {
    let mut host = weavon::NativeHost;
    let (mut config, trusted) = match load_raw_book_config(cli, &mut host)? {
        Some((cfg, trusted)) => {
            let mut cfg = apply_book_trust_policy(cfg, trusted);
            resolve_book_pdf_css_paths(&mut cfg);
            (cfg, trusted)
        }
        None => {
            if let Some(profile) = &cli.profile {
                return Err(Error::Option(
                    format!("--profile {profile} needs a weavon.yaml file.").into(),
                ));
            }
            (ResolvedConfig::default(), true)
        }
    };
    apply_book_cli_overrides(&mut config, cli);
    run_multi_target_book(cli, config, trusted)
}

fn run_multi_target_book(cli: &BookCli, config: ResolvedConfig, trusted: bool) -> Result<i32> {
    let started = Instant::now();
    let project_dir = config
        .config_path
        .as_deref()
        .map(crate::native::config::parent_folder)
        .unwrap_or_else(|| ".".to_owned());
    let canonical_project_root = resolve_real_path(Path::new(&project_dir))
        .map_err(|error| weavon::error::io_error(&project_dir, "canonicalize", &error))?;

    let chapters: Vec<String> = if !config.chapters.is_empty() {
        if !cli.positionals.is_empty() {
            return Err(Error::Option(
                format!(
                    "weavon build: unexpected input '{}' when 'chapters' is already set in weavon.yaml.\nhint: edit 'chapters' in weavon.yaml, or pass --no-config to build explicit files.",
                    cli.positionals[0]
                )
                .into(),
            ));
        }
        config.chapters.clone()
    } else if !cli.positionals.is_empty() {
        cli.positionals.clone()
    } else {
        return Err(Error::Option(
            "weavon build: no chapters or input files declared in weavon.yaml.".into(),
        ));
    };
    let targets = resolve_targets(cli, &config)?;

    // Enforce canonical path containment on ALL project input/resource paths before any read.
    let input_paths =
        validate_book_input_paths(&canonical_project_root, &config, &chapters, &targets)?;

    // Resolve and validate output directory before any directory creation, clean, or write.
    let (output_dir, approved_output_root) = match &cli.output_dir {
        Some(dir) => {
            let root = resolve_real_path(Path::new(dir))
                .map_err(|error| weavon::error::io_error(dir, "canonicalize", &error))?;
            (dir.clone(), root)
        }
        None => {
            let raw = config
                .output_dir
                .clone()
                .unwrap_or_else(|| join(&project_dir, "dist"));
            let root =
                ensure_within_root(&canonical_project_root, Path::new(&raw), "output-dir", &raw)?;
            (raw, root)
        }
    };

    // Pre-compute and validate ALL destination paths (targets + search indices) for containment
    // and zero collisions (including against input files) BEFORE assembling or spawning workers.
    let plans = plan_target_outputs(
        &output_dir,
        &approved_output_root,
        &config,
        &targets,
        &chapters,
        &input_paths,
    )?;

    let offline = cli.offline
        || crate::native::offline_env_enabled(
            std::env::var(crate::native::OFFLINE_VARIABLE)
                .ok()
                .as_deref(),
        );
    let persistent_cache = if cli.sandbox || cli.no_cache {
        None
    } else {
        let dir = cli
            .cache_dir
            .clone()
            .unwrap_or_else(|| join(&project_dir, DEFAULT_CACHE_DIR));
        PersistentCache::open(&dir).map(Arc::new)
    };
    let book_dep_hash = if persistent_cache.is_some() {
        build_dep_hash_for_book(&config, &project_dir, &targets, trusted, cli)
    } else {
        String::new()
    };
    let cache = BatchCache::new();
    let sandboxed = cli.sandbox || !trusted;
    let (mut assembled, book_extensions, mut book_media) = assemble_book(
        &config,
        &project_dir,
        &canonical_project_root,
        &chapters,
        trusted,
        sandboxed,
        offline,
        &cache,
        persistent_cache.as_deref(),
        &book_dep_hash,
    )?;

    if cli.clean {
        clean_book_outputs(&input_paths, &plans)?;
    }

    std::fs::create_dir_all(&approved_output_root).map_err(|error| {
        weavon::error::io_error(
            &approved_output_root.to_string_lossy(),
            "createDirectory",
            &error,
        )
    })?;

    let optimize_assets = cli.optimize_assets || config.optimize_assets.unwrap_or(false);
    let mut emitted_asset_urls = HashSet::new();
    let mut asset_summary: Option<String> = None;
    if optimize_assets {
        let max_w = cli
            .max_image_width
            .or(config.max_image_width)
            .unwrap_or(assets::DEFAULT_MAX_IMAGE_WIDTH);
        let read_policy = if cli.sandbox {
            AssetReadPolicy::MediaOnly
        } else {
            AssetReadPolicy::ConfinedRoots(vec![canonical_project_root.clone()])
        };
        let optimizer = AssetOptimizer::new(
            approved_output_root.join("assets"),
            approved_output_root.clone(),
            read_policy,
            max_w,
        );
        let mut opt_ctx = book_context(
            &project_dir,
            &canonical_project_root,
            sandboxed,
            offline,
            &cache,
        );
        opt_ctx.media = std::mem::take(&mut book_media);
        optimizer.optimize_document(
            &mut assembled,
            Path::new(&project_dir),
            &approved_output_root,
            &mut opt_ctx,
        )?;
        book_media = opt_ctx.media;
        emitted_asset_urls = optimizer.emitted_root_urls();
        asset_summary = optimizer.stats().summary_line();
    }

    let threads = cli
        .jobs
        .or(config.jobs)
        .unwrap_or_else(|| {
            std::thread::available_parallelism()
                .map_or(1, std::num::NonZeroUsize::get)
                .min(MAX_DEFAULT_JOBS)
        })
        .clamp(1, plans.len());

    let next = AtomicUsize::new(0);
    let stop = AtomicBool::new(false);
    let keep_going = cli.keep_going || config.keep_going.unwrap_or(false);
    let results: Vec<Mutex<Option<std::result::Result<String, String>>>> =
        plans.iter().map(|_| Mutex::new(None)).collect();

    let worker = || {
        loop {
            if stop.load(Ordering::Relaxed) {
                return;
            }
            let index = next.fetch_add(1, Ordering::Relaxed);
            let Some(plan) = plans.get(index) else {
                return;
            };
            let outcome = emit_book_target(
                &assembled,
                book_extensions,
                &config,
                plan,
                &approved_output_root,
                &chapters,
                &project_dir,
                &canonical_project_root,
                sandboxed,
                offline,
                &cache,
                &book_media,
                &emitted_asset_urls,
                persistent_cache.as_deref(),
            )
            .map_err(|err| err.to_string());
            if outcome.is_err() && !keep_going {
                stop.store(true, Ordering::Relaxed);
            }
            if let Ok(mut slot) = results[index].lock() {
                *slot = Some(outcome);
            }
        }
    };

    std::thread::scope(|scope| {
        let handles: Vec<_> = (0..threads)
            .filter_map(|_| {
                std::thread::Builder::new()
                    .stack_size(crate::CONVERSION_STACK_BYTES)
                    .spawn_scoped(scope, worker)
                    .ok()
            })
            .collect();
        for handle in handles {
            let _ = handle.join();
        }
    });

    let mut built = 0usize;
    let mut failed = 0usize;
    for (plan, slot) in plans.iter().zip(results) {
        match slot.into_inner().ok().flatten() {
            Some(Ok(_out_path)) => {
                built += 1;
            }
            Some(Err(err)) => {
                failed += 1;
                note(&format!(
                    "target {}: {}",
                    plan.target.format,
                    err.trim_end()
                ));
            }
            None => {}
        }
    }
    if built > 0 {
        mark_weavon_output_dir(&approved_output_root, Some(&canonical_project_root));
    }
    if let Some(summary) = asset_summary {
        note(&summary);
    }
    let elapsed_ms = started.elapsed().as_millis();
    note(&format!(
        "Built {built}/{} targets ({failed} failed) into {output_dir} in {elapsed_ms} ms",
        plans.len(),
    ));
    if cli.verbose
        && let Some(pc) = &persistent_cache
    {
        note(&pc.stats().summary_line());
    }
    if cli.json_summary {
        let json = build_summary_json(
            "book",
            built,
            plans.len(),
            failed,
            elapsed_ms,
            &output_dir,
            persistent_cache.as_deref(),
        );
        crate::write_stdout(format!("{json}\n").as_bytes())?;
    }
    Ok(i32::from(failed > 0 || built < plans.len()))
}

fn hash_dep_path(builder: CacheKeyBuilder, label: &str, path: &str) -> CacheKeyBuilder {
    let builder = builder.field_str(label, path);
    match hash_file_content(Path::new(path)) {
        Some(digest) => builder.field_str(&format!("{label}_sha256"), &digest),
        None => builder.field_str(&format!("{label}_sha256"), "<missing>"),
    }
}

fn build_dep_hash_for_book(
    config: &ResolvedConfig,
    project_dir: &str,
    targets: &[TargetConfig],
    trusted: bool,
    cli: &BookCli,
) -> String {
    let mut builder = CacheKeyBuilder::new("book-deps")
        .field_bool("trusted", trusted)
        .field_str("profile", cli.profile.as_deref().unwrap_or(""))
        .field_str("from", config.from.as_deref().unwrap_or(""))
        .field_str("title", config.title.as_deref().unwrap_or(""))
        .field_bool("number_sections", config.number_sections.unwrap_or(false))
        .field_bool("toc", config.toc.unwrap_or(false))
        .field_bool("citeproc", config.citeproc.unwrap_or(false));
    if let Some(cfg) = &config.config_path {
        builder = hash_dep_path(builder, "config", cfg);
    }
    let toml_path = join(project_dir, "weavon.toml");
    if Path::new(&toml_path).is_file() {
        builder = hash_dep_path(builder, "weavon_toml", &toml_path);
    }
    for author in &config.author {
        builder = builder.field_str("author", author);
    }
    for (k, v) in &config.metadata {
        builder = builder.field_str("meta_k", k).field_str("meta_v", v);
        if k == "pdf-css" && !v.contains('{') && v.trim().to_ascii_lowercase().ends_with(".css") {
            builder = hash_dep_path(builder, "meta_pdf_css", v.trim());
        }
    }
    for (k, v) in &config.variables {
        builder = builder.field_str("var_k", k).field_str("var_v", v);
        if k == "pdf-css" && !v.contains('{') && v.trim().to_ascii_lowercase().ends_with(".css") {
            builder = hash_dep_path(builder, "var_pdf_css", v.trim());
        }
    }
    for bib in &config.bibliography {
        builder = hash_dep_path(builder, "bib", bib);
    }
    if let Some(csl) = &config.csl {
        builder = hash_dep_path(builder, "csl", csl);
    }
    if let Some(tpl) = &config.template {
        builder = hash_dep_path(builder, "template", tpl);
    }
    if let Some(ref_doc) = &config.reference_doc {
        builder = hash_dep_path(builder, "reference_doc", ref_doc);
    }
    for css in &config.css {
        builder = if css.contains('{') {
            builder.field_str("inline_css", css)
        } else {
            hash_dep_path(builder, "css", css)
        };
    }
    for target in targets {
        builder = builder.field_str("target_fmt", &target.format);
        if let Some(tpl) = &target.template {
            builder = hash_dep_path(builder, "target_template", tpl);
        }
        if let Some(ref_doc) = &target.reference_doc {
            builder = hash_dep_path(builder, "target_reference_doc", ref_doc);
        }
        for css in &target.css {
            builder = if css.contains('{') {
                builder.field_str("target_inline_css", css)
            } else {
                hash_dep_path(builder, "target_css", css)
            };
        }
    }
    builder.finish()
}

fn build_dep_hash_for_batch(settings: &Settings) -> String {
    let mut builder = CacheKeyBuilder::new("batch-deps")
        .field_bool("standalone", settings.standalone)
        .field_bool("number_sections", settings.number_sections)
        .field_bool("toc", settings.toc)
        .field_str("profile", settings.native.profile.as_deref().unwrap_or(""))
        .field_str(
            "base_url",
            settings.native.base_url.as_deref().unwrap_or(""),
        )
        .field_bool("clean", settings.native.clean);
    if let Some(cfg) = &settings.native.config {
        builder = hash_dep_path(builder, "config", cfg);
    } else if !settings.native.no_config {
        for candidate in ["weavon.yaml", ".weavon.yaml", "weavon.toml"] {
            if Path::new(candidate).is_file() {
                builder = hash_dep_path(builder, "discovered_config", candidate);
            }
        }
    }
    for bib in &settings.bibliography {
        builder = hash_dep_path(builder, "bib", bib);
    }
    if let Some(csl) = &settings.csl {
        builder = hash_dep_path(builder, "csl", csl);
    }
    if let Some(tpl) = &settings.template {
        builder = hash_dep_path(builder, "template", tpl);
    }
    if let Some(ref_doc) = &settings.reference_doc {
        builder = hash_dep_path(builder, "reference_doc", ref_doc);
    }
    for css in &settings.css {
        builder = hash_dep_path(builder, "css", css);
    }
    for meta_file in &settings.metadata_files {
        builder = hash_dep_path(builder, "metadata_file", meta_file);
    }
    for path in settings
        .include_in_header
        .iter()
        .chain(&settings.include_before_body)
        .chain(&settings.include_after_body)
    {
        builder = hash_dep_path(builder, "include_fragment", path);
    }
    for (k, v) in &settings.metadata {
        builder = builder
            .field_str("meta_k", k)
            .field_str("meta_v", &format!("{v:?}"));
    }
    for (k, v) in &settings.variables {
        builder = builder
            .field_str("var_k", k)
            .field_str("var_v", &format!("{v:?}"));
    }
    builder.finish()
}

fn build_summary_json(
    mode: &str,
    succeeded: usize,
    total: usize,
    failed: usize,
    elapsed_ms: u128,
    output_dir: &str,
    persistent_cache: Option<&PersistentCache>,
) -> String {
    let mut writer = JsonWriter::new();
    writer.object(|w| {
        w.field_str("mode", mode)
            .field_u64("succeeded", succeeded as u64)
            .field_u64("total", total as u64)
            .field_u64("failed", failed as u64)
            .field_u64("elapsed_ms", u64::try_from(elapsed_ms).unwrap_or(u64::MAX))
            .field_str("output_dir", output_dir)
            .field_bool("cache_enabled", persistent_cache.is_some());
        if let Some(pc) = persistent_cache {
            let stats = pc.stats();
            w.field("cache", |w| stats.write_json(w));
        }
    });
    writer.into_string()
}

fn resolve_targets(cli: &BookCli, config: &ResolvedConfig) -> Result<Vec<TargetConfig>> {
    let mut requested: Vec<String> = Vec::new();
    for raw in &cli.targets {
        for part in raw.split(',') {
            let token = part.trim().to_ascii_lowercase();
            if token.is_empty() {
                return Err(Error::Option(
                    "weavon build: empty target in --target.".into(),
                ));
            }
            requested.push(token);
        }
    }
    let mut selected: Vec<TargetConfig> = Vec::new();
    let normalize_target = |mut target: TargetConfig| -> Result<TargetConfig> {
        let norm = target.format.trim().to_ascii_lowercase();
        if norm != "pdf" && formats::writer_with_mode(&norm, CompatMode::Native).is_none() {
            return Err(Error::Option(
                format!("weavon build: unknown target format '{norm}'.").into(),
            ));
        }
        target.format = norm.clone();
        if norm == "pdf" {
            if let Some(preset) = &cli.pdf_preset {
                target.preset = Some(preset.clone());
            }
            if let Some(std_val) = &cli.pdf_standard {
                target.standard = Some(std_val.clone());
            }
        }
        Ok(target)
    };

    if requested.is_empty() {
        if config.targets.is_empty() {
            let fallback = config.to.clone().unwrap_or_else(|| "html".to_owned());
            selected.push(normalize_target(TargetConfig {
                format: fallback,
                ..TargetConfig::default()
            })?);
        } else {
            for target in &config.targets {
                selected.push(normalize_target(target.clone())?);
            }
        }
    } else {
        let mut used_config: HashSet<usize> = HashSet::new();
        let mut seen_cli_ad_hoc: HashSet<String> = HashSet::new();
        for req in requested {
            if req == "all" {
                if config.targets.is_empty() {
                    let fallback = config.to.clone().unwrap_or_else(|| "html".to_owned());
                    if seen_cli_ad_hoc.insert(fallback.to_ascii_lowercase()) {
                        selected.push(normalize_target(TargetConfig {
                            format: fallback,
                            ..TargetConfig::default()
                        })?);
                    }
                } else {
                    for (idx, target) in config.targets.iter().enumerate() {
                        if used_config.insert(idx) {
                            selected.push(normalize_target(target.clone())?);
                        }
                    }
                }
                continue;
            }
            let mut matched_any = false;
            for (idx, target) in config.targets.iter().enumerate() {
                if target.format.eq_ignore_ascii_case(&req) {
                    matched_any = true;
                    if used_config.insert(idx) {
                        selected.push(normalize_target(target.clone())?);
                    }
                }
            }
            if !matched_any && seen_cli_ad_hoc.insert(req.clone()) {
                selected.push(normalize_target(TargetConfig {
                    format: req,
                    ..TargetConfig::default()
                })?);
            }
        }
    }
    if selected.is_empty() {
        return Err(Error::Option("weavon build: no targets selected.".into()));
    }
    Ok(selected)
}

/// Resolves `path` to a real canonical path even when trailing directories or
/// files do not exist yet, expanding symlinks (including dangling symlinks and
/// symlinked parent directories) left-to-right with a loop limit.
pub(super) fn resolve_real_path(path: &Path) -> std::io::Result<PathBuf> {
    const MAX_SYMLINKS: usize = 40;
    enum OwnedComp {
        Root,
        Prefix(OsString),
        Parent,
        Normal(OsString),
    }

    fn push_components_front(path: &Path, queue: &mut VecDeque<OwnedComp>) {
        let mut items = Vec::new();
        for comp in path.components() {
            match comp {
                Component::Prefix(p) => items.push(OwnedComp::Prefix(p.as_os_str().to_os_string())),
                Component::RootDir => items.push(OwnedComp::Root),
                Component::CurDir => {}
                Component::ParentDir => items.push(OwnedComp::Parent),
                Component::Normal(seg) => items.push(OwnedComp::Normal(seg.to_os_string())),
            }
        }
        for item in items.into_iter().rev() {
            queue.push_front(item);
        }
    }

    let abs = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()?.join(path)
    };
    let mut queue = VecDeque::new();
    push_components_front(&abs, &mut queue);

    let mut resolved = PathBuf::new();
    let mut symlinks = 0usize;
    while let Some(comp) = queue.pop_front() {
        match comp {
            OwnedComp::Prefix(p) => resolved.push(p),
            OwnedComp::Root => resolved.push(std::path::MAIN_SEPARATOR_STR),
            OwnedComp::Parent => {
                resolved.pop();
            }
            OwnedComp::Normal(seg) => {
                resolved.push(&seg);
                match std::fs::symlink_metadata(&resolved) {
                    Ok(meta) if meta.file_type().is_symlink() => {
                        symlinks += 1;
                        if symlinks > MAX_SYMLINKS {
                            return Err(std::io::Error::new(
                                std::io::ErrorKind::InvalidInput,
                                format!("{}: too many levels of symbolic links", path.display()),
                            ));
                        }
                        let target = std::fs::read_link(&resolved)?;
                        resolved.pop();
                        if target.is_absolute() {
                            resolved.clear();
                        }
                        push_components_front(&target, &mut queue);
                    }
                    Ok(_) => {}
                    Err(err)
                        if matches!(
                            err.kind(),
                            std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory
                        ) => {}
                    Err(err) => return Err(err),
                }
            }
        }
    }

    // Canonicalize the deepest existing ancestor so platform-specific path
    // normalization (e.g. case-insensitive filesystems) matches `canonicalize`.
    let mut tail = Vec::new();
    let mut ancestor = resolved.as_path();
    while !ancestor.as_os_str().is_empty() {
        if let Ok(canonical) = std::fs::canonicalize(ancestor) {
            let mut full = canonical;
            for part in tail.into_iter().rev() {
                full.push(part);
            }
            return Ok(full);
        }
        match (ancestor.file_name(), ancestor.parent()) {
            (Some(name), Some(parent)) if parent != ancestor => {
                tail.push(name.to_os_string());
                ancestor = parent;
            }
            _ => break,
        }
    }
    Ok(resolved)
}

pub(super) fn resolve_real_path_pub(path: &Path) -> std::io::Result<PathBuf> {
    resolve_real_path(path)
}

pub(super) fn ensure_within_root_pub(
    canonical_root: &Path,
    candidate: &Path,
    label: &str,
    display: &str,
) -> Result<PathBuf> {
    ensure_within_root(canonical_root, candidate, label, display)
}

fn ensure_within_root(
    canonical_root: &Path,
    candidate: &Path,
    label: &str,
    display: &str,
) -> Result<PathBuf> {
    if candidate.as_os_str().is_empty() {
        return Err(Error::Option(
            format!("weavon build: empty path for {label}.").into(),
        ));
    }
    let resolved = resolve_real_path(candidate)
        .map_err(|error| weavon::error::io_error(display, "canonicalize", &error))?;
    if !resolved.starts_with(canonical_root) {
        return Err(Error::Option(
            format!(
                "weavon build: {label} '{display}' resolves outside allowed root '{}'",
                canonical_root.display()
            )
            .into(),
        ));
    }
    Ok(resolved)
}

fn is_url_like(value: &str) -> bool {
    value.split_once("://").is_some_and(|(scheme, _)| {
        scheme.len() > 1
            && scheme
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
    })
}

/// Validates canonical project-root containment on all book inputs and resource
/// paths before any file read or write. Returns the canonical paths of all
/// inputs so `--clean` never removes source files.
fn validate_book_input_paths(
    canonical_project_root: &Path,
    config: &ResolvedConfig,
    chapters: &[String],
    targets: &[TargetConfig],
) -> Result<Vec<PathBuf>> {
    let mut canonical_inputs = Vec::new();
    if let Some(cfg_path) = &config.config_path
        && let Ok(real) = resolve_real_path(Path::new(cfg_path))
    {
        canonical_inputs.push(real);
    }
    for ch in chapters {
        canonical_inputs.push(ensure_within_root(
            canonical_project_root,
            Path::new(ch),
            "chapter",
            ch,
        )?);
    }
    for bib in &config.bibliography {
        if !is_url_like(bib) {
            canonical_inputs.push(ensure_within_root(
                canonical_project_root,
                Path::new(bib),
                "bibliography",
                bib,
            )?);
        }
    }
    if let Some(csl) = &config.csl
        && !is_url_like(csl)
    {
        canonical_inputs.push(ensure_within_root(
            canonical_project_root,
            Path::new(csl),
            "csl",
            csl,
        )?);
    }
    if let Some(tpl) = &config.template {
        canonical_inputs.push(ensure_within_root(
            canonical_project_root,
            Path::new(tpl),
            "template",
            tpl,
        )?);
    }
    if let Some(ref_doc) = &config.reference_doc {
        canonical_inputs.push(ensure_within_root(
            canonical_project_root,
            Path::new(ref_doc),
            "reference-doc",
            ref_doc,
        )?);
    }
    for css in &config.css {
        if !css.contains('{') && !is_url_like(css) {
            canonical_inputs.push(ensure_within_root(
                canonical_project_root,
                Path::new(css),
                "css",
                css,
            )?);
        }
    }
    for (src_label, value) in [
        ("metadata.pdf-css", config.metadata.get("pdf-css")),
        ("variables.pdf-css", config.variables.get("pdf-css")),
    ] {
        if let Some(css) = value {
            let trimmed = css.trim();
            if !trimmed.contains('{') && trimmed.to_ascii_lowercase().ends_with(".css") {
                canonical_inputs.push(ensure_within_root(
                    canonical_project_root,
                    Path::new(trimmed),
                    src_label,
                    trimmed,
                )?);
            }
        }
    }
    if let Some(out) = &config.output_file {
        ensure_within_root(canonical_project_root, Path::new(out), "output-file", out)?;
    }
    for target in targets {
        if let Some(tpl) = &target.template {
            canonical_inputs.push(ensure_within_root(
                canonical_project_root,
                Path::new(tpl),
                &format!("targets.{}.template", target.format),
                tpl,
            )?);
        }
        if let Some(ref_doc) = &target.reference_doc {
            canonical_inputs.push(ensure_within_root(
                canonical_project_root,
                Path::new(ref_doc),
                &format!("targets.{}.reference-doc", target.format),
                ref_doc,
            )?);
        }
        for css in &target.css {
            if !css.contains('{') && !is_url_like(css) {
                canonical_inputs.push(ensure_within_root(
                    canonical_project_root,
                    Path::new(css),
                    &format!("targets.{}.css", target.format),
                    css,
                )?);
            }
        }
    }
    Ok(canonical_inputs)
}

fn is_html_target(format: &str) -> bool {
    matches!(format, "html" | "html5" | "html4")
}

#[cfg(unix)]
type FileIdentity = (u64, u64);

#[cfg(not(unix))]
type FileIdentity = ();

#[cfg(unix)]
fn file_identity(path: &Path) -> Option<FileIdentity> {
    use std::os::unix::fs::MetadataExt;
    std::fs::metadata(path).ok().map(|m| (m.dev(), m.ino()))
}

#[cfg(not(unix))]
fn file_identity(_path: &Path) -> Option<FileIdentity> {
    None
}

/// Shared build output planner that reserves all inputs, document outputs,
/// and generated index files (`search.json`, `llms.txt`, `llms-full.txt`)
/// before any worker starts or any file is written.
#[derive(Default)]
struct OutputPlanner {
    inputs_by_path: HashMap<String, (String, PathBuf)>,
    inputs_by_id: HashMap<FileIdentity, (String, PathBuf)>,
    outputs_by_path: HashMap<String, String>,
    outputs_by_id: HashMap<FileIdentity, String>,
}

impl OutputPlanner {
    fn register_input(&mut self, role: String, path: &Path) {
        let resolved = resolve_real_path(path).unwrap_or_else(|_| path.to_path_buf());
        let key = resolved.to_string_lossy().to_lowercase();
        self.inputs_by_path
            .entry(key)
            .or_insert_with(|| (role.clone(), resolved.clone()));
        if let Some(id) = file_identity(&resolved).or_else(|| file_identity(path)) {
            self.inputs_by_id.entry(id).or_insert((role, resolved));
        }
    }

    fn register_output(
        &mut self,
        role: String,
        path: &Path,
        approved_root: &Path,
        label: &str,
    ) -> Result<PathBuf> {
        let resolved = ensure_within_root(approved_root, path, label, &path.to_string_lossy())?;
        if resolved == approved_root {
            return Err(Error::Option(
                format!(
                    "weavon build: {role} '{}' cannot overwrite output-dir itself",
                    path.display()
                )
                .into(),
            ));
        }
        let key = resolved.to_string_lossy().to_lowercase();
        let id = file_identity(&resolved).or_else(|| file_identity(path));
        if let Some((in_role, in_path)) = self
            .inputs_by_path
            .get(&key)
            .or_else(|| id.and_then(|fid| self.inputs_by_id.get(&fid)))
        {
            return Err(Error::Option(
                format!(
                    "weavon build: {role} '{}' would overwrite {in_role} '{}'",
                    resolved.display(),
                    in_path.display()
                )
                .into(),
            ));
        }
        if let Some(prev) = self
            .outputs_by_path
            .get(&key)
            .or_else(|| id.and_then(|fid| self.outputs_by_id.get(&fid)))
        {
            return Err(Error::Option(
                format!(
                    "weavon build: colliding outputs — {prev} and {role} both write to '{}'. Rename an input or set distinct `output-file` values.",
                    resolved.display()
                )
                .into(),
            ));
        }
        self.outputs_by_path.insert(key, role.clone());
        if let Some(fid) = id {
            self.outputs_by_id.insert(fid, role);
        }
        Ok(resolved)
    }
}

/// Computes and validates all target output paths and HTML search index paths
/// for containment inside `approved_output_root` and zero collisions BEFORE
/// any worker spawns.
fn plan_target_outputs(
    output_dir: &str,
    approved_output_root: &Path,
    config: &ResolvedConfig,
    targets: &[TargetConfig],
    chapters: &[String],
    input_paths: &[PathBuf],
) -> Result<Vec<TargetPlan>> {
    let is_multi_chapter = chapters.len() > 1;
    let html_search_count = targets
        .iter()
        .filter(|t| {
            is_html_target(&t.format) && t.search.or(config.search).unwrap_or(is_multi_chapter)
        })
        .count();

    let mut plans = Vec::with_capacity(targets.len());
    let mut planner = OutputPlanner::default();
    for path in input_paths {
        planner.register_input("an input file".to_owned(), path);
    }

    for target in targets {
        let dest = if let Some(custom) = &target.output_file {
            if custom.is_empty()
                || Path::new(custom).is_absolute()
                || custom.starts_with('/')
                || custom.starts_with('\\')
            {
                return Err(Error::Option(
                    format!(
                        "weavon build: target '{}' output-file '{custom}' must be a relative path inside output-dir",
                        target.format
                    )
                    .into(),
                ));
            }
            Path::new(output_dir).join(custom)
        } else {
            PathBuf::from(target_output_path(output_dir, config, target, chapters))
        };

        let resolved_out = planner.register_output(
            format!("target '{}' output", target.format),
            &dest,
            approved_output_root,
            &format!("target '{}' output-file", target.format),
        )?;

        let enable_search = is_html_target(&target.format)
            && target.search.or(config.search).unwrap_or(is_multi_chapter);
        let (search_path, search_fetch_name) = if enable_search {
            let fetch_name = if html_search_count <= 1 {
                "search.json".to_owned()
            } else {
                let stem = resolved_out
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .filter(|s| !s.is_empty())
                    .unwrap_or("index");
                format!("{stem}.search.json")
            };
            let search_dest = dest
                .parent()
                .filter(|p| !p.as_os_str().is_empty())
                .unwrap_or_else(|| Path::new(output_dir))
                .join(&fetch_name);
            let resolved_search = planner.register_output(
                format!("target '{}' search index", target.format),
                &search_dest,
                approved_output_root,
                &format!("target '{}' search index", target.format),
            )?;
            (Some(resolved_search), Some(fetch_name))
        } else {
            (None, None)
        };

        plans.push(TargetPlan {
            target: target.clone(),
            output_path: resolved_out,
            search_path,
            search_fetch_name,
        });
    }
    Ok(plans)
}

/// Cleans previous planned target outputs when `--clean` is passed in book mode.
///
/// Only removes planned target output files and search indexes (never wiping
/// unrelated user files, symlinks, or source images that live in `output-dir`).
fn clean_book_outputs(input_paths: &[PathBuf], plans: &[TargetPlan]) -> Result<()> {
    let input_set: HashSet<String> = input_paths
        .iter()
        .map(|p| p.to_string_lossy().to_lowercase())
        .collect();
    for plan in plans {
        for path in std::iter::once(&plan.output_path).chain(plan.search_path.iter()) {
            if input_set.contains(&path.to_string_lossy().to_lowercase()) {
                continue;
            }
            match std::fs::symlink_metadata(path) {
                Ok(meta) if !meta.is_dir() => {
                    if let Err(error) = std::fs::remove_file(path)
                        && error.kind() != std::io::ErrorKind::NotFound
                    {
                        return Err(weavon::error::io_error(
                            &path.to_string_lossy(),
                            "removeFile",
                            &error,
                        ));
                    }
                }
                _ => {}
            }
        }
    }
    Ok(())
}

fn book_context(
    project_dir: &str,
    canonical_project_root: &Path,
    sandboxed: bool,
    offline: bool,
    cache: &Arc<BatchCache>,
) -> Context {
    let network = weavon::NetworkPolicy::for_mode(CompatMode::Native, offline);
    let user_data_dir = crate::default_user_data_dir();
    let mut policy = weavon::CapabilityPolicy::deny_all()
        .allow_read_root(canonical_project_root.to_string_lossy().as_ref());
    policy.sandboxed = sandboxed;
    if Path::new(&user_data_dir).is_dir() {
        policy = policy.allow_read_root(user_data_dir.as_str());
    }
    let jailed = weavon::PolicyHost::new(weavon::ConfiguredNativeHost::new(network), policy);
    let mut ctx = Context::new(Box::new(CachedHost::new(jailed, Arc::clone(cache))));
    ctx.set_compat_mode(CompatMode::Native);
    ctx.limits.max_nesting_depth = crate::CLI_MAX_NESTING_DEPTH;
    ctx.state.user_data_dir = Some(user_data_dir.into());
    ctx.state.resource_path = vec![project_dir.into(), ".".into()];
    ctx
}

#[expect(
    clippy::too_many_arguments,
    reason = "book assembly takes config, roots, chapter list, trust/sandbox/offline flags, and caches"
)]
fn assemble_book(
    config: &ResolvedConfig,
    project_dir: &str,
    canonical_project_root: &Path,
    chapters: &[String],
    trusted: bool,
    sandboxed: bool,
    offline: bool,
    cache: &Arc<BatchCache>,
    persistent_cache: Option<&PersistentCache>,
    book_dep_hash: &str,
) -> Result<(Pandoc, Extensions, weavon::MediaBag)> {
    let mut context = book_context(
        project_dir,
        canonical_project_root,
        sandboxed,
        offline,
        cache,
    );
    let default_from = if trusted {
        "markdown+x_include+x_crossref+x_diagrams+x_charts"
    } else {
        "markdown+x_crossref+x_diagrams"
    };
    let from_spec_str = config.from.as_deref().unwrap_or(default_from);
    let from_spec = formats::format_spec_with_mode(from_spec_str, CompatMode::Native);
    let mut extensions = from_spec.extensions_with_mode(CompatMode::Native)?;
    // Enable native book extensions unless explicitly disabled in `from:`.
    // Never auto-enable `x_include` or `x_charts` when `weavon.yaml` is untrusted.
    let explicitly_disabled = |ext: Extension| {
        from_spec
            .changes
            .iter()
            .rev()
            .find(|(_, name)| Extension::from_name_with_mode(name, CompatMode::Native) == Some(ext))
            .is_some_and(|(enable, _)| !*enable)
    };
    for ext in [Extension::XCrossref, Extension::XDiagrams] {
        if !explicitly_disabled(ext) {
            extensions.enable(ext);
        }
    }
    for ext in [Extension::XInclude, Extension::XCharts] {
        if trusted && !explicitly_disabled(ext) {
            extensions.enable(ext);
        } else if !trusted {
            extensions.disable(ext);
        }
    }

    let mut assembled = Pandoc::default();
    let max_bytes = usize::try_from(context.limits.max_input_size).unwrap_or(usize::MAX);
    let mut all_include_deps: Vec<DepDigest> = Vec::new();

    for chapter_path in chapters {
        let bytes = context
            .host()
            .read_file_limited(chapter_path, max_bytes)
            .map_err(|error| crate::native::hints::native_io_error(chapter_path, &error))?;
        let fmt = if config.from.is_some() {
            from_spec.name.to_string()
        } else {
            crate::convert::format_from_extension(chapter_path)
                .unwrap_or("markdown")
                .to_owned()
        };
        let reader = formats::reader_with_mode(&fmt, CompatMode::Native)
            .ok_or_else(|| Error::UnknownReader(fmt.as_str().into()))?;
        let mut reader_opts = ReaderOptions::default();
        reader_opts.extensions = if fmt == from_spec.name.as_str() {
            extensions
        } else {
            default_extensions(&fmt)
        };
        reader_opts.native_features = true;

        let chapter_key = persistent_cache.map(|_| {
            CacheKeyBuilder::new("ast")
                .field_str("mode", "book-chapter")
                .field_str("chapter_path", chapter_path)
                .field_str("from", &fmt)
                .field_str("extensions", &format!("{:?}", reader_opts.extensions))
                .field_bool("x_include", extensions.contains(Extension::XInclude))
                .field_str("book_deps", book_dep_hash)
                .field("bytes", &bytes)
                .finish()
        });

        let ch_doc = if let (Some(pc), Some(key)) = (persistent_cache, chapter_key.as_deref())
            && let Some(cached) = pc.get_ast(key)
        {
            all_include_deps.extend(cached.deps);
            cached.document
        } else {
            let parse_chapter = |ctx: &mut Context| -> Result<(Pandoc, Vec<String>)> {
                let mut ch_doc = match reader {
                    Reader::Binary(r) => r.read(&bytes, &reader_opts, ctx)?,
                    Reader::Text(r) => {
                        let text = crate::convert::decode(chapter_path, &bytes, ctx);
                        let sources = Sources(vec![Source {
                            name: chapter_path.as_str().into(),
                            text: text.into(),
                        }]);
                        r.read(&sources, &reader_opts, ctx)?
                    }
                };
                let mut included_files = Vec::new();
                if extensions.contains(Extension::XInclude) {
                    let include = IncludeOptions {
                        source_file: Some(chapter_path.clone()),
                        base_dir: Some(crate::native::config::parent_folder(chapter_path)),
                        root: Some(canonical_project_root.to_string_lossy().into_owned()),
                        allow_outside_root: false,
                        reader_options: reader_opts.clone(),
                        ..IncludeOptions::default()
                    };
                    included_files = expand_includes(&mut ch_doc, &include, ctx)?;
                }
                Ok((ch_doc, included_files))
            };
            if let (Some(pc), Some(key)) = (persistent_cache, chapter_key.as_deref()) {
                let saved_media = std::mem::take(&mut context.media);
                let log_len_before = context.log().len();
                let diag_len_before = context.diagnostics().len();
                let (parsed_res, recorded) =
                    crate::convert::record_host_reads(&mut context, parse_chapter);
                let chapter_media = std::mem::replace(&mut context.media, saved_media);
                let chapter_wrote_media = !chapter_media.is_empty();
                for (path, item) in chapter_media.iter() {
                    context.media.insert(path.clone(), item.clone());
                }
                let (ch_doc, included_files) = parsed_res?;
                let has_media_or_shadow = chapter_wrote_media || context.office_shadow.is_some();
                let has_warning_or_error = context.log()[log_len_before..]
                    .iter()
                    .any(|message| message.level() <= weavon::Verbosity::Warning)
                    || context.diagnostics()[diag_len_before..].iter().any(|d| {
                        matches!(
                            d.severity,
                            weavon::Severity::Warning | weavon::Severity::Error
                        )
                    });
                if let Some(ch_deps) =
                    crate::convert::finalize_recorded_deps(&recorded, &included_files)
                {
                    if !has_media_or_shadow && !has_warning_or_error {
                        let _ = pc.put_ast_borrowed(key, &ch_doc, &included_files, &ch_deps);
                    }
                    all_include_deps.extend(ch_deps);
                }
                ch_doc
            } else {
                let (ch_doc, _included_files) = parse_chapter(&mut context)?;
                ch_doc
            }
        };
        for (k, v) in ch_doc.meta.0 {
            assembled.meta.0.entry(k).or_insert(v);
        }
        assembled.blocks.extend(ch_doc.blocks);
    }

    // Apply project-level metadata from weavon.yaml.
    if let Some(title) = &config.title {
        assembled
            .meta
            .insert("title", MetaValue::MetaInlines(text_words(title)));
    }
    if !config.author.is_empty() {
        let items = config
            .author
            .iter()
            .map(|a| MetaValue::MetaInlines(text_words(a)))
            .collect();
        assembled.meta.insert("author", MetaValue::MetaList(items));
    }
    for (k, v) in &config.metadata {
        assembled
            .meta
            .insert(k.as_str(), MetaValue::MetaString(v.as_str().into()));
    }
    if !config.bibliography.is_empty() {
        let items = config
            .bibliography
            .iter()
            .map(|b| MetaValue::MetaString(b.as_str().into()))
            .collect();
        assembled
            .meta
            .insert("bibliography", MetaValue::MetaList(items));
    }
    if let Some(csl) = &config.csl {
        assembled
            .meta
            .insert("csl", MetaValue::MetaString(csl.as_str().into()));
    }
    if assembled.meta.get("lang").is_none() {
        assembled
            .meta
            .insert("lang", MetaValue::MetaString("en".into()));
    }

    // Shared cross-chapter x_crossref numbering across all chapters and targets.
    if extensions.contains(Extension::XCrossref) {
        let crossref = CrossrefOptions {
            chapters: chapters_from_meta(&assembled.meta),
            number_sections: config.number_sections.unwrap_or(false),
        };
        resolve_crossrefs_with_cache(
            &mut assembled,
            &crossref,
            persistent_cache,
            Some(book_dep_hash),
            &all_include_deps,
            &mut context,
        )?;
    }

    // Shared citation processing using BatchCache for .bib/.yaml/.csl files.
    let run_cites = config.citeproc.unwrap_or(false)
        || !config.bibliography.is_empty()
        || assembled.meta.get("bibliography").is_some()
        || assembled.meta.get("references").is_some();
    if run_cites {
        run_cached_citeproc(
            &mut assembled,
            project_dir,
            canonical_project_root,
            cache,
            &mut context,
        )?;
    }

    Ok((assembled, extensions, context.media))
}

fn run_cached_citeproc(
    doc: &mut Pandoc,
    project_dir: &str,
    canonical_project_root: &Path,
    cache: &Arc<BatchCache>,
    context: &mut Context,
) -> Result<()> {
    let resource_dirs = VecDeque::from([project_dir.to_owned(), ".".to_owned()]);
    let mut find = |ctx: &mut Context, name: &str| {
        crate::convert::resource_candidates(name, &resource_dirs)
            .into_iter()
            .find(|candidate| {
                resolve_real_path(Path::new(candidate))
                    .is_ok_and(|real| real.starts_with(canonical_project_root))
                    && ctx.host().file_exists(candidate)
            })
    };
    let mut md_opts = ReaderOptions::default();
    md_opts.extensions = default_extensions("markdown");
    md_opts.extensions.enable(Extension::YamlMetadataBlock);
    let mut yaml = |ctx: &mut Context, text: &str, path: &str| {
        let settings = format!(
            "yaml-bib:compat={:?}:depth={}",
            ctx.compat_mode(),
            ctx.limits.max_nesting_depth
        );
        if Path::new(path).is_file() {
            cache
                .get_or_parse_keyed_with_context(path, &settings, ctx, |bytes, ctx| {
                    let decoded = crate::node::decode_text(bytes).map_err(|error| {
                        Error::Parse(error.report(Entrance::MetadataFile { name: path }).into())
                    })?;
                    parse_csl_yaml_references(&decoded, path, &md_opts, ctx)
                })
                .map(|arc| (*arc).clone())
        } else {
            parse_csl_yaml_references(text, path, &md_opts, ctx)
        }
    };
    let mut bib =
        |ctx: &mut Context, text: &str, path: &str, format: weavon_citeproc::filter::BibFormat| {
            if Path::new(path).is_file() {
                cache
                    .get_or_parse_references(path, format, ctx)
                    .map(|arc| (*arc).clone())
            } else {
                weavon_bibtex::references(ctx, text, path, format)
            }
        };
    let hooks = weavon_citeproc::filter::Hooks {
        find_resource: &mut find,
        yaml_references: &mut yaml,
        bib_references: Some(&mut bib),
    };
    weavon_citeproc::filter::process_citations(context, doc, hooks)
}

/// Reads the `references` list of a CSL YAML bibliography, parsing string
/// scalars as Markdown identically to `convert::metadata::yaml_references`.
fn parse_csl_yaml_references(
    text: &str,
    path: &str,
    options: &ReaderOptions,
    context: &mut Context,
) -> Result<Vec<MetaValue>> {
    let limits = YamlLimits {
        max_depth: context.limits.max_nesting_depth,
        ..YamlLimits::default()
    };
    let entrance = Entrance::MetadataFile { name: path };
    let root = weavon_yaml::parse(text, limits)
        .map_err(|error| Error::Parse(error.report(entrance).into()))?;
    if let YamlKind::Mapping(entries) = &root.kind {
        for (key, value) in entries {
            if key.as_str() == Some("references")
                && let MetaValue::MetaList(items) = yaml_node_to_meta(value, options, context)?
            {
                return Ok(items);
            }
        }
    }
    Ok(Vec::new())
}

fn yaml_node_to_meta(
    node: &YamlNode,
    options: &ReaderOptions,
    context: &mut Context,
) -> Result<MetaValue> {
    Ok(match node.resolve() {
        YamlValue::Sequence(items) => MetaValue::MetaList(
            items
                .iter()
                .map(|item| yaml_node_to_meta(item, options, context))
                .collect::<Result<_>>()?,
        ),
        YamlValue::Mapping(entries) => {
            let mut map = BTreeMap::new();
            for (key, value) in entries {
                map.insert(
                    key.as_str().unwrap_or_default().into(),
                    yaml_node_to_meta(value, options, context)?,
                );
            }
            MetaValue::MetaMap(map)
        }
        YamlValue::Bool(b) => MetaValue::MetaBool(b),
        YamlValue::Null => MetaValue::MetaString(Default::default()),
        _ => {
            let preserve = ResolveOptions {
                preserve_scalar_lexemes: true,
            };
            let text = match node.value_with(preserve) {
                Ok(YamlValue::String(text)) if options.preserve_yaml_types => text.to_owned(),
                _ => node.text_form().unwrap_or_default(),
            };
            markdown_yaml_meta(&text, options, context)?
        }
    })
}

fn markdown_yaml_meta(
    text: &str,
    options: &ReaderOptions,
    context: &mut Context,
) -> Result<MetaValue> {
    if let Some(reader) = formats::text_reader("markdown") {
        let mut quoted = String::with_capacity(text.len() + 2);
        quoted.push('"');
        for c in text.chars() {
            match c {
                '"' => quoted.push_str("\\\""),
                '\\' => quoted.push_str("\\\\"),
                '\n' => quoted.push_str("\\n"),
                '\r' => quoted.push_str("\\r"),
                '\t' => quoted.push_str("\\t"),
                c if c.is_control() || matches!(c, '\u{2028}' | '\u{2029}' | '\u{feff}') => {
                    let _ = write!(quoted, "\\u{:04x}", u32::from(c));
                }
                c => quoted.push(c),
            }
        }
        quoted.push('"');
        let source = format!("---\nx: {quoted}\n---\n");
        let mut doc = reader.read(&Sources::from_text(&source), options, context)?;
        return Ok(doc
            .meta
            .0
            .remove("x")
            .unwrap_or(MetaValue::MetaInlines(Vec::new())));
    }
    Ok(MetaValue::MetaInlines(text_words(text)))
}

/// Removes speaker notes divs (`::: {.notes}`) recursively from a slide deck
/// before rendering to embedded PDF.
fn strip_speaker_notes(blocks: &mut Vec<Block>) {
    blocks.retain(|block| !matches!(block, Block::Div(b) if b.0.has_class("notes")));
    for block in blocks {
        match block {
            Block::Div(b) => strip_speaker_notes(&mut b.1),
            Block::BlockQuote(children) => strip_speaker_notes(children),
            Block::BulletList(items) => {
                for item in items {
                    strip_speaker_notes(item);
                }
            }
            Block::OrderedList(b) => {
                for item in &mut b.1 {
                    strip_speaker_notes(item);
                }
            }
            Block::Figure(b) => strip_speaker_notes(&mut b.2),
            _ => {}
        }
    }
}

fn is_self_contained_binary_target(format: &str) -> bool {
    matches!(
        format,
        "pdf" | "epub" | "epub2" | "epub3" | "docx" | "odt" | "pptx"
    )
}

#[expect(
    clippy::too_many_arguments,
    reason = "target emission takes the assembled document, config, plan, roots, media, and shared caches"
)]
fn emit_book_target(
    assembled: &Pandoc,
    extensions: Extensions,
    config: &ResolvedConfig,
    plan: &TargetPlan,
    approved_output_root: &Path,
    chapters: &[String],
    project_dir: &str,
    canonical_project_root: &Path,
    sandboxed: bool,
    offline: bool,
    cache: &Arc<BatchCache>,
    book_media: &weavon::MediaBag,
    emitted_asset_urls: &HashSet<String>,
    persistent_cache: Option<&PersistentCache>,
) -> Result<String> {
    let target = &plan.target;
    let out_path = &plan.output_path;
    let mut ctx = book_context(
        project_dir,
        canonical_project_root,
        sandboxed,
        offline,
        cache,
    );
    for (k, v) in book_media.iter() {
        ctx.media.insert(k.clone(), v.clone());
    }
    let mut doc = assembled.clone();
    let format = target.format.as_str();

    if !is_self_contained_binary_target(format)
        && let Some(parent) = out_path.parent().filter(|p| !p.as_os_str().is_empty())
    {
        assets::rebase_asset_urls(&mut doc, approved_output_root, parent, emitted_asset_urls);
    }

    if let Some(diag_out) = DiagramOutput::for_writer(format) {
        if extensions.contains(Extension::XDiagrams) {
            let diag_opts = DiagramOptions {
                output: diag_out,
                ..DiagramOptions::default()
            };
            expand_diagrams_with_cache(&mut doc, &diag_opts, persistent_cache, &mut ctx)?;
        }
        if extensions.contains(Extension::XCharts) {
            let root_str = canonical_project_root.to_string_lossy().into_owned();
            let chart_opts = ChartOptions {
                output: diag_out,
                base_dir: Some(root_str.clone()),
                root: Some(root_str),
                allow_outside_root: false,
                ..ChartOptions::default()
            };
            expand_charts(&mut doc, &chart_opts, &mut ctx)?;
        }
    }

    if let Some(parent) = out_path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent).map_err(|error| {
            weavon::error::io_error(&parent.to_string_lossy(), "createDirectory", &error)
        })?;
    }

    match format {
        "pdf" => {
            let mut opts = WriterOptions::default();
            opts.native_features = true;
            opts.extensions = default_extensions("latex");
            opts.number_sections = target
                .number_sections
                .or(config.number_sections)
                .unwrap_or(false);
            opts.table_of_contents = target.toc.or(config.toc).unwrap_or(false);
            for (k, v) in &config.variables {
                opts.variables
                    .insert(k.as_str(), weavon_templates::Val::text(v.as_str()));
            }
            let preset = target
                .preset
                .as_deref()
                .or_else(|| config.metadata.get("pdf-preset").map(String::as_str))
                .or((chapters.len() > 1).then_some("book"));
            if let Some(p) = preset {
                opts.variables
                    .insert("pdf-preset", weavon_templates::Val::text(p));
                if p.eq_ignore_ascii_case("slides") || p.eq_ignore_ascii_case("beamer") {
                    strip_speaker_notes(&mut doc.blocks);
                }
            }
            let standard = target
                .standard
                .as_deref()
                .or_else(|| config.metadata.get("pdf-standard").map(String::as_str));
            if let Some(s) = standard {
                opts.variables
                    .insert("pdf-standard", weavon_templates::Val::text(s));
            }
            let css_sources: &[String] = if !target.css.is_empty() {
                &target.css
            } else {
                &config.css
            };
            if let Some(first_css) = css_sources.first() {
                opts.variables
                    .insert("pdf-css", weavon_templates::Val::text(first_css.as_str()));
            }
            let bytes = weavon_pdf::write_embedded_pdf_from_writer_options(&doc, &opts, &mut ctx)?;
            if !ctx.diagnostics().is_empty() {
                note(weavon::render_human(ctx.diagnostics(), ctx.source_map(), false).trim_end());
            }
            write_bytes_atomic(out_path, &bytes)?;
        }
        "html" | "html5" | "html4" => {
            render_html_book(&mut doc, config, plan, cache, &mut ctx)?;
        }
        "epub" | "epub3" | "epub2" => {
            let epub_fmt = if format == "epub2" { "epub2" } else { "epub3" };
            let writer = formats::writer_with_mode(epub_fmt, CompatMode::Native)
                .ok_or_else(|| Error::UnknownWriter(epub_fmt.into()))?;
            let mut opts = WriterOptions::default();
            opts.native_features = true;
            opts.extensions = default_extensions(epub_fmt);
            opts.table_of_contents = target.toc.or(config.toc).unwrap_or(true);
            opts.number_sections = target
                .number_sections
                .or(config.number_sections)
                .unwrap_or(false);
            let tpl_path = target.template.as_deref().or(config.template.as_deref());
            opts.template = Some(load_cached_template(
                tpl_path,
                epub_fmt,
                cache,
                ctx.limits.max_nesting_depth,
            )?);
            apply_writer_css(&mut opts, target, config);
            let bytes = writer.write(&doc, &opts, &mut ctx)?.into_bytes();
            write_bytes_atomic(out_path, &bytes)?;
        }
        other => {
            let writer = formats::writer_with_mode(other, CompatMode::Native)
                .ok_or_else(|| Error::UnknownWriter(other.into()))?;
            let mut opts = WriterOptions::default();
            opts.native_features = true;
            opts.extensions = default_extensions(other);
            opts.table_of_contents = target.toc.or(config.toc).unwrap_or(false);
            opts.number_sections = target
                .number_sections
                .or(config.number_sections)
                .unwrap_or(false);
            opts.reference_doc = target
                .reference_doc
                .as_deref()
                .or(config.reference_doc.as_deref())
                .map(Into::into);
            if let Some(tpl_path) = target.template.as_deref().or(config.template.as_deref()) {
                opts.template = Some(load_cached_template(
                    Some(tpl_path),
                    other,
                    cache,
                    ctx.limits.max_nesting_depth,
                )?);
            }
            apply_writer_css(&mut opts, target, config);
            let bytes = writer.write(&doc, &opts, &mut ctx)?.into_bytes();
            write_bytes_atomic(out_path, &bytes)?;
        }
    }
    Ok(out_path.to_string_lossy().into_owned())
}

fn target_output_path(
    output_dir: &str,
    config: &ResolvedConfig,
    target: &TargetConfig,
    chapters: &[String],
) -> String {
    if let Some(custom) = &target.output_file {
        return join(output_dir, custom);
    }
    if matches!(target.format.as_str(), "html" | "html5" | "html4") {
        return join(output_dir, "index.html");
    }
    let stem = if let Some(out) = &config.output_file {
        file_stem(out)
    } else if chapters.len() == 1 {
        file_stem(&chapters[0])
    } else {
        "book"
    };
    let ext = output_extension(&target.format);
    join(output_dir, &format!("{stem}.{ext}"))
}

fn load_cached_template(
    custom_path: Option<&str>,
    format: &str,
    cache: &Arc<BatchCache>,
    max_depth: usize,
) -> Result<weavon_templates::Template> {
    let mut no_partials = |name: &str| -> Result<String> {
        let data_key = format!("templates/{}", name.rsplit('/').next().unwrap_or(name));
        weavon_data::data_file(&data_key)
            .map(|b| String::from_utf8_lossy(b).into_owned())
            .ok_or_else(|| Error::CouldNotFindDataFile(data_key.into()))
    };
    if let Some(path) = custom_path {
        let arc = cache.get_or_compile_template(path, max_depth, &mut no_partials)?;
        return Ok((*arc).clone());
    }
    let name = crate::info::template_name(format);
    let source = weavon_data::data_file(&name)
        .map(|b| String::from_utf8_lossy(b).into_owned())
        .unwrap_or_default();
    let digest = weavon::shared::sha256_hex(source.as_bytes());
    let arc = cache.get_or_compile_template_by_digest(
        &name,
        &digest,
        &source,
        max_depth,
        &mut no_partials,
    )?;
    Ok((*arc).clone())
}

fn apply_writer_css(opts: &mut WriterOptions, target: &TargetConfig, config: &ResolvedConfig) {
    let css = if !target.css.is_empty() {
        &target.css
    } else {
        &config.css
    };
    if !css.is_empty() {
        let vals = css
            .iter()
            .map(|c| weavon_templates::Val::text(c.as_str()))
            .collect();
        opts.variables
            .insert("css", weavon_templates::Val::List(vals));
    }
}

/// Compact responsive HTML book shell with sidebar TOC and inline vanilla JS
/// search filter (`< 35` lines JS, zero external dependencies).
const HTML_BOOK_TEMPLATE: &str = r##"<!DOCTYPE html>
<html lang="$lang$">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width,initial-scale=1">
<title>$title$</title>
<style>
:root{--bg:#fff;--fg:#1a1a1a;--muted:#5c6370;--line:#e2e8f0;--accent:#2563eb;--side:#f8fafc}
@media(prefers-color-scheme:dark){:root{--bg:#0f172a;--fg:#e2e8f0;--muted:#94a3b8;--line:#1e293b;--accent:#60a5fa;--side:#111827}}
*{box-sizing:border-box}
body{margin:0;background:var(--bg);color:var(--fg);font:16px/1.65 system-ui,-apple-system,sans-serif;display:grid;grid-template-columns:260px minmax(0,1fr);min-height:100vh}
aside.sidebar{position:sticky;top:0;height:100vh;overflow-y:auto;padding:1.25rem 1rem;background:var(--side);border-right:1px solid var(--line)}
.book-title{font-size:1.05rem;font-weight:700;margin:0 0 .25rem}
.book-author{font-size:.85rem;color:var(--muted);margin:0 0 1rem}
#book-search{width:100%;padding:.45rem .6rem;border:1px solid var(--line);border-radius:6px;background:var(--bg);color:var(--fg);font:inherit;font-size:.9rem}
#search-results{margin:.5rem 0 1rem;border:1px solid var(--line);border-radius:6px;max-height:240px;overflow-y:auto;background:var(--bg)}
#search-results a{display:block;padding:.45rem .6rem;text-decoration:none;color:var(--fg);border-bottom:1px solid var(--line);font-size:.85rem}
#search-results a:hover{background:var(--side)}
#search-results span{display:block;color:var(--muted);font-size:.78rem}
#search-results .empty{margin:0;padding:.5rem .6rem;color:var(--muted);font-size:.85rem}
nav#book-toc ul{list-style:none;margin:.75rem 0 0;padding:0}
nav#book-toc li{margin:.2rem 0}
nav#book-toc li.lvl-2{padding-left:.85rem;font-size:.92rem}
nav#book-toc li.lvl-3{padding-left:1.7rem;font-size:.86rem}
nav#book-toc a{color:var(--fg);text-decoration:none}
nav#book-toc a:hover{color:var(--accent)}
main.content{max-width:74ch;width:100%;margin:0 auto;padding:2rem 1.75rem 4rem}
section.chapter{margin-bottom:3rem}
table{border-collapse:collapse;width:100%;margin:1.25rem 0;font-size:.94rem}
th,td{border:1px solid var(--line);padding:.45rem .65rem;text-align:left}
th{background:var(--side);font-weight:600}
pre{background:var(--side);border:1px solid var(--line);border-radius:6px;padding:.85rem;overflow-x:auto}
.callout{border-left:4px solid var(--accent);background:var(--side);padding:.75rem 1rem;margin:1rem 0;border-radius:4px}
.callout-title{font-weight:700;margin:0 0 .35rem}
a{color:var(--accent)}
@media(max-width:800px){body{grid-template-columns:1fr}aside.sidebar{position:static;height:auto;border-right:none;border-bottom:1px solid var(--line)}}
$custom-css$
</style>
</head>
<body>
<aside class="sidebar">
  <p class="book-title">$title$</p>
$if(author)$  <p class="book-author">$author$</p>$endif$
$if(search)$  <input id="book-search" type="search" placeholder="Search..." aria-label="Search book">
  <div id="search-results" hidden></div>$endif$
$if(toc)$  <nav id="book-toc" aria-label="Table of contents">$toc$</nav>$endif$
</aside>
<main class="content">
$body$
</main>
$if(search)$<script>
(function(){
  var q=document.getElementById('book-search'),res=document.getElementById('search-results');
  if(!q||!res)return;
  var idx=null;
  function domIndex(){
    return Array.from(document.querySelectorAll('section.chapter')).map(function(s){
      var h=s.querySelector('h1,h2,h3');
      return {id:(h&&h.id)||s.id,title:(h&&h.textContent)||s.id,body:s.textContent||''};
    });
  }
  function load(){
    if(idx)return Promise.resolve(idx);
    return fetch('$search-index$').then(function(r){if(!r.ok)throw 0;return r.json();})
      .catch(domIndex).then(function(d){idx=d;return d;});
  }
  function esc(s){return s.replace(/[&<>"]/g,function(c){return{'&':'&amp;','<':'&lt;','>':'&gt;','"':'&quot;'}[c];});}
  q.addEventListener('input',function(){
    var term=q.value.trim().toLowerCase();
    if(!term){res.innerHTML='';res.hidden=true;return;}
    load().then(function(items){
      var hits=items.filter(function(x){
        return (x.title+' '+(x.chapter||'')+' '+x.body).toLowerCase().indexOf(term)!==-1;
      }).slice(0,12);
      res.hidden=false;
      res.innerHTML=hits.length?hits.map(function(x){
        return '<a href="#'+esc(x.id)+'"><strong>'+esc(x.title)+'</strong><span>'+esc((x.body||'').slice(0,120))+'</span></a>';
      }).join(''):'<p class="empty">No matches</p>';
    });
  });
})();
</script>$endif$
</body>
</html>
"##;

fn render_html_book(
    doc: &mut Pandoc,
    config: &ResolvedConfig,
    plan: &TargetPlan,
    cache: &Arc<BatchCache>,
    ctx: &mut Context,
) -> Result<()> {
    let target = &plan.target;
    // Ensure every heading has a unique non-empty anchor id.
    let mut used_ids: HashSet<String> = HashSet::new();
    let mut toc_entries: Vec<(i64, String, String)> = Vec::new();
    for block in &mut doc.blocks {
        if let Block::Header(h) = block {
            let (level, attr, inlines) = &mut **h;
            let text = stringify(inlines).into_string();
            let base = if attr.id.is_empty() {
                slugify(&text)
            } else {
                attr.id.to_string()
            };
            let mut id = base.clone();
            let mut suffix = 1usize;
            while !used_ids.insert(id.clone()) {
                id = format!("{base}-{suffix}");
                suffix += 1;
            }
            attr.id = id.as_str().into();
            if *level <= 3 {
                toc_entries.push((*level, id, text));
            }
        }
    }

    let search_json = plan.search_path.as_ref().map(|_| build_search_index(doc));
    let enable_search = search_json.is_some();

    let html_format = if target.format == "html4" {
        "html4"
    } else {
        "html5"
    };
    let writer = formats::writer_with_mode(html_format, CompatMode::Native)
        .ok_or_else(|| Error::UnknownWriter(html_format.into()))?;
    let mut opts = WriterOptions::default();
    opts.native_features = true;
    opts.extensions = default_extensions(html_format);
    opts.extensions.enable(Extension::RawHtml);
    opts.number_sections = target
        .number_sections
        .or(config.number_sections)
        .unwrap_or(false);

    // Wrap each chapter slice in `<section class="chapter" id="chapter-N">`
    // raw HTML boundaries and render the entire assembled book in ONE writer
    // pass so footnote IDs (`fn1`, `fn2`, `fnref1`, `fnref2`, ...) and
    // section numbering stay globally continuous across chapters.
    let chapter_slices = split_chapters(&doc.blocks);
    let mut book_blocks = Vec::with_capacity(doc.blocks.len() + chapter_slices.len() * 2);
    for (idx, slice) in chapter_slices.iter().enumerate() {
        book_blocks.push(Block::RawBlock(Box::new((
            weavon::ast::Format("html".into()),
            format!("<section class=\"chapter\" id=\"chapter-{}\">", idx + 1).into(),
        ))));
        book_blocks.extend(slice.iter().cloned());
        book_blocks.push(Block::RawBlock(Box::new((
            weavon::ast::Format("html".into()),
            "</section>".into(),
        ))));
    }
    let assembled_book = Pandoc {
        meta: doc.meta.clone(),
        blocks: book_blocks,
    };
    let body_html = match writer.write(&assembled_book, &opts, ctx)? {
        Output::Text(t) => t.into_string(),
        Output::Binary(b) => String::from_utf8_lossy(&b).into_owned(),
    };
    if body_html.len() as u64 > ctx.limits.max_output_size {
        return Err(Error::App(
            "The HTML book body exceeds the output limit.".into(),
        ));
    }

    let include_toc = target.toc.or(config.toc).unwrap_or(true);
    let toc_html = if include_toc {
        let mut html = String::from("<ul>\n");
        for (level, id, text) in &toc_entries {
            let _ = writeln!(
                html,
                "  <li class=\"lvl-{level}\"><a href=\"#{}\">{}</a></li>",
                escape_html(id),
                escape_html(text)
            );
        }
        html.push_str("</ul>");
        Some(html)
    } else {
        None
    };

    let custom_css = escape_css_for_style_tag(&load_inline_css(target, config, ctx));
    let title = doc
        .meta
        .get("title")
        .map(|v| stringify_meta(v).into_string())
        .or_else(|| config.title.clone())
        .unwrap_or_else(|| "Book".to_owned());
    let author = doc
        .meta
        .get("author")
        .map(|v| match v {
            MetaValue::MetaList(items) => items
                .iter()
                .map(|item| stringify_meta(item).into_string())
                .collect::<Vec<_>>()
                .join(", "),
            other => stringify_meta(other).into_string(),
        })
        .unwrap_or_default();
    let lang = doc
        .meta
        .get("lang")
        .map(|v| stringify_meta(v).into_string())
        .unwrap_or_else(|| "en".to_owned());

    let tpl = if let Some(custom_path) = target.template.as_deref().or(config.template.as_deref()) {
        load_cached_template(
            Some(custom_path),
            html_format,
            cache,
            ctx.limits.max_nesting_depth,
        )?
    } else {
        let mut no_partials =
            |name: &str| -> Result<String> { Err(Error::CouldNotFindDataFile(name.into())) };
        let arc = cache.get_or_compile_template_source(
            "weavon-book.html",
            HTML_BOOK_TEMPLATE,
            ctx.limits.max_nesting_depth,
            &mut no_partials,
        )?;
        (*arc).clone()
    };

    let mut vars = weavon_templates::Context::new();
    vars.insert("title", weavon_templates::Val::text(escape_html(&title)));
    if !author.is_empty() {
        vars.insert("author", weavon_templates::Val::text(escape_html(&author)));
    }
    vars.insert("lang", weavon_templates::Val::text(escape_html(&lang)));
    if let Some(toc) = toc_html {
        vars.insert("toc", weavon_templates::Val::text(toc));
    }
    vars.insert("body", weavon_templates::Val::text(body_html));
    vars.insert("search", weavon_templates::Val::Bool(enable_search));
    if let Some(fetch_name) = &plan.search_fetch_name {
        vars.insert(
            "search-index",
            weavon_templates::Val::text(escape_js_single_quoted(fetch_name)),
        );
    }
    vars.insert("custom-css", weavon_templates::Val::text(custom_css));

    let rendered = ctx.render_template(&tpl, &vars, None)?;
    if let (Some(search_path), Some(json)) = (&plan.search_path, &search_json) {
        write_bytes_atomic(search_path, json.as_bytes())?;
    }
    write_bytes_atomic(&plan.output_path, rendered.as_bytes())
}

/// Escapes every case-insensitive `</style` sequence so inline CSS injected
/// inside `<style>...</style>` can never break out into HTML/script context.
fn escape_css_for_style_tag(css: &str) -> String {
    let bytes = css.as_bytes();
    let mut out = String::with_capacity(css.len());
    let mut i = 0usize;
    let mut copied = 0usize;
    while i + 7 <= bytes.len() {
        if &bytes[i..i + 2] == b"</" && bytes[i + 2..i + 7].eq_ignore_ascii_case(b"style") {
            out.push_str(&css[copied..i]);
            out.push_str("<\\/");
            i += 2;
            copied = i;
        } else {
            i += 1;
        }
    }
    out.push_str(&css[copied..]);
    out
}

/// Escapes a filename placed inside a single-quoted JS string inside `<script>`.
fn escape_js_single_quoted(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for ch in value.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '\'' => out.push_str("\\'"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '<' => out.push_str("\\u003c"),
            '>' => out.push_str("\\u003e"),
            _ => out.push(ch),
        }
    }
    out
}

fn load_inline_css(target: &TargetConfig, config: &ResolvedConfig, ctx: &mut Context) -> String {
    let sources = if !target.css.is_empty() {
        &target.css
    } else {
        &config.css
    };
    let mut out = String::new();
    for src in sources {
        if src.contains('{') {
            out.push_str(src);
            out.push('\n');
        } else if let Ok(bytes) = ctx.host().read_file_limited(src, 1 << 20) {
            out.push_str(&String::from_utf8_lossy(&bytes));
            out.push('\n');
        }
    }
    out
}

fn split_chapters(blocks: &[Block]) -> Vec<&[Block]> {
    let starts: Vec<usize> = blocks
        .iter()
        .enumerate()
        .filter_map(|(idx, block)| matches!(block, Block::Header(h) if h.0 == 1).then_some(idx))
        .collect();
    if starts.len() <= 1 {
        return vec![blocks];
    }
    let mut slices = Vec::with_capacity(starts.len());
    let mut prev = 0usize;
    for &start in &starts[1..] {
        slices.push(&blocks[prev..start]);
        prev = start;
    }
    slices.push(&blocks[prev..]);
    slices
}

/// Generates a compact JSON search index (`search.json`) via [`JsonWriter`].
fn build_search_index(doc: &Pandoc) -> String {
    struct Entry {
        id: String,
        title: String,
        chapter: String,
        body: String,
    }
    let mut entries: Vec<Entry> = Vec::new();
    let mut current_chapter = doc
        .meta
        .get("title")
        .map(|v| stringify_meta(v).into_string())
        .unwrap_or_else(|| "Document".to_owned());
    let mut current: Option<Entry> = None;

    for block in &doc.blocks {
        if let Block::Header(h) = block {
            let (level, attr, inlines) = &**h;
            if let Some(prev) = current.take() {
                entries.push(prev);
            }
            let title = stringify(inlines).into_string();
            if *level == 1 {
                current_chapter = title.clone();
            }
            current = Some(Entry {
                id: attr.id.to_string(),
                title,
                chapter: current_chapter.clone(),
                body: String::new(),
            });
            continue;
        }
        let text = block_search_text(block);
        if text.is_empty() {
            continue;
        }
        let entry = current.get_or_insert_with(|| Entry {
            id: "chapter-1".to_owned(),
            title: current_chapter.clone(),
            chapter: current_chapter.clone(),
            body: String::new(),
        });
        if entry.body.len() < 400 {
            if !entry.body.is_empty() {
                entry.body.push(' ');
            }
            let remaining = 400 - entry.body.len();
            let snippet: String = text.chars().take(remaining).collect();
            entry.body.push_str(&snippet);
        }
    }
    if let Some(last) = current {
        entries.push(last);
    }

    let mut writer = JsonWriter::new();
    writer.array(|w| {
        for entry in &entries {
            w.item(|w| {
                w.object(|w| {
                    w.field_str("id", &entry.id)
                        .field_str("title", &entry.title)
                        .field_str("chapter", &entry.chapter)
                        .field_str("body", &entry.body);
                });
            });
        }
    });
    writer.into_string()
}

fn block_search_text(block: &Block) -> String {
    match block {
        Block::Table(table) => {
            let mut parts = Vec::new();
            let cap = stringify_blocks(&table.caption.long);
            if !cap.is_empty() {
                parts.push(cap.into_string());
            }
            for row in table
                .head
                .rows
                .iter()
                .chain(table.bodies.iter().flat_map(|b| b.body.iter()))
            {
                for cell in &row.cells {
                    let t = stringify_blocks(&cell.content);
                    if !t.is_empty() {
                        parts.push(t.into_string());
                    }
                }
            }
            parts.join(" ")
        }
        other => stringify_blocks(std::slice::from_ref(other)).into_string(),
    }
}

fn text_words(text: &str) -> Vec<Inline> {
    let mut out = Vec::new();
    for word in text.split_whitespace() {
        if !out.is_empty() {
            out.push(Inline::Space);
        }
        out.push(Inline::Str(word.into()));
    }
    out
}

fn slugify(text: &str) -> String {
    let mut out = String::new();
    let mut dash = false;
    for ch in text.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            dash = false;
        } else if !dash && !out.is_empty() {
            out.push('-');
            dash = true;
        }
    }
    let trimmed = out.trim_end_matches('-');
    if trimmed.is_empty() {
        "section".to_owned()
    } else {
        trimmed.to_owned()
    }
}

fn escape_html(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            _ => out.push(ch),
        }
    }
    out
}

pub(super) fn write_bytes_atomic_pub(path: &Path, bytes: &[u8]) -> Result<()> {
    write_bytes_atomic(path, bytes)
}

/// Writes `bytes` atomically via a unique sibling temp file and rename so a
/// failed or cancelled write never leaves a truncated output behind.
pub(super) fn write_bytes_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    std::fs::create_dir_all(parent).map_err(|error| {
        weavon::error::io_error(&parent.to_string_lossy(), "createDirectory", &error)
    })?;
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("weavon-out");
    let seq = ATOMIC_TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let tmp = parent.join(format!(".{name}.weavon-tmp-{}-{seq}", std::process::id()));
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&tmp)
        .map_err(|error| weavon::error::io_error(&tmp.to_string_lossy(), "withFile", &error))?;
    if let Err(error) = file.write_all(bytes).and_then(|()| file.flush()) {
        drop(file);
        let _ = std::fs::remove_file(&tmp);
        return Err(weavon::error::io_error(
            &path.to_string_lossy(),
            "withFile",
            &error,
        ));
    }
    drop(file);
    if let Err(error) = std::fs::rename(&tmp, path) {
        #[cfg(windows)]
        {
            if path.exists()
                && std::fs::remove_file(path).is_ok()
                && std::fs::rename(&tmp, path).is_ok()
            {
                return Ok(());
            }
        }
        let _ = std::fs::remove_file(&tmp);
        return Err(weavon::error::io_error(
            &path.to_string_lossy(),
            "renameFile",
            &error,
        ));
    }
    Ok(())
}

/// Converts each input of a batch with the settings of the command line.
/// `settings.native.output_dir` is the output folder.
///
/// # Errors
///
/// An input that does not exist, or no input, gives [`Error::Option`]. A
/// failed file does not give an error: it gives exit code 1.
pub fn run_conversion_batch(settings: Settings, inputs: Vec<String>) -> Result<i32> {
    // The workers run at the same time, so each would overwrite the one
    // report file of the others.
    if settings.native.loss_report_file.is_some() {
        return Err(Error::Option(
            "weavon: --loss-report-file needs one output file, not --output-dir. Use --loss-report to write the report of each file to standard error."
                .into(),
        ));
    }
    let started = Instant::now();
    let output_dir = settings.native.output_dir.clone().unwrap_or_default();
    let approved_output_root = resolve_real_path(Path::new(&output_dir))
        .map_err(|error| weavon::error::io_error(&output_dir, "canonicalize", &error))?;
    let mut inputs = inputs;
    if let Some(files) = &settings.input_files {
        inputs.splice(0..0, files.iter().cloned());
    }
    let jobs = expand_inputs(&inputs, Path::new(&output_dir))?;
    if jobs.is_empty() {
        return Err(Error::Option(
            "weavon: the batch has no input files.\nhint: pass a file, folder, or glob, for example: weavon build .".into(),
        ));
    }
    let to = settings.to.clone().unwrap_or_else(|| "html".to_owned());
    let format = crate::convert::native_format_spec(&to)
        .unwrap_or_else(|| FormatSpec::parse(&to))
        .name;
    let extension = output_extension(&format);
    let outputs: Vec<String> = jobs
        .iter()
        .map(|job| output_path(&output_dir, &job.relative, extension))
        .collect();
    let mut planner = OutputPlanner::default();
    for job in &jobs {
        planner.register_input(format!("input '{}'", job.input), Path::new(&job.input));
    }
    for (job, out) in jobs.iter().zip(&outputs) {
        planner.register_output(
            format!("output for '{}'", job.input),
            Path::new(out),
            &approved_output_root,
            "output",
        )?;
    }
    if settings.native.emit_llms_txt {
        for index_name in ["llms.txt", "llms-full.txt"] {
            let index_path = Path::new(&output_dir).join(index_name);
            planner.register_output(
                format!("generated index '{index_name}'"),
                &index_path,
                &approved_output_root,
                index_name,
            )?;
        }
    }
    let threads = settings
        .native
        .jobs
        .unwrap_or_else(|| {
            std::thread::available_parallelism()
                .map_or(1, std::num::NonZeroUsize::get)
                .min(MAX_DEFAULT_JOBS)
        })
        .clamp(1, jobs.len());
    // The workers share each file that more than one conversion reads,
    // such as a template, a CSL style or a bibliography (ADR 32).
    let cache = BatchCache::new();
    let optimizer: Option<Arc<AssetOptimizer>> = settings.native.optimize_assets.then(|| {
        let max_w = settings
            .native
            .max_image_width
            .unwrap_or(assets::DEFAULT_MAX_IMAGE_WIDTH);
        let read_policy = batch_asset_read_policy(&settings, &inputs);
        Arc::new(AssetOptimizer::new(
            approved_output_root.join("assets"),
            approved_output_root.clone(),
            read_policy,
            max_w,
        ))
    });
    let persistent_cache = if settings.sandbox || settings.native.no_cache {
        None
    } else {
        let cache_dir = settings
            .native
            .cache_dir
            .clone()
            .unwrap_or_else(|| DEFAULT_CACHE_DIR.to_owned());
        PersistentCache::open(&cache_dir).map(Arc::new)
    };
    let build_dep_hash = persistent_cache
        .as_ref()
        .map(|_| build_dep_hash_for_batch(&settings));
    let next = AtomicUsize::new(0);
    let stop = AtomicBool::new(false);
    let results: Vec<Mutex<Option<Done>>> = jobs.iter().map(|_| Mutex::new(None)).collect();
    let worker = || {
        loop {
            if stop.load(Ordering::Relaxed) {
                return;
            }
            let index = next.fetch_add(1, Ordering::Relaxed);
            let Some(job) = jobs.get(index) else {
                return;
            };
            let done = convert_one(
                &settings,
                job,
                &to,
                &outputs[index],
                &approved_output_root,
                &cache,
                optimizer.as_deref(),
                persistent_cache.as_ref(),
                build_dep_hash.as_deref(),
            );
            if done.error.is_some() && !settings.native.keep_going {
                stop.store(true, Ordering::Relaxed);
            }
            if let Ok(mut slot) = results[index].lock() {
                *slot = Some(done);
            }
        }
    };
    std::thread::scope(|scope| {
        let handles: Vec<_> = (0..threads)
            .filter_map(|_| {
                std::thread::Builder::new()
                    .stack_size(crate::CONVERSION_STACK_BYTES)
                    .spawn_scoped(scope, worker)
                    .ok()
            })
            .collect();
        for handle in handles {
            let _ = handle.join();
        }
    });
    let mut converted = 0;
    let mut failed = 0;
    let mut entries = Vec::new();
    for (job, slot) in jobs.iter().zip(results) {
        match slot.into_inner().ok().flatten() {
            Some(Done { error: None, llms }) => {
                converted += 1;
                entries.extend(llms);
            }
            Some(Done {
                error: Some(error), ..
            }) => {
                failed += 1;
                note(&format!("{}: {}", job.input, error.trim_end()));
            }
            None => {}
        }
    }
    if converted > 0 {
        mark_weavon_output_dir(&approved_output_root, None);
    }
    if settings.native.emit_llms_txt {
        write_llms_txt(&output_dir, &entries)?;
    }
    if let Some(summary) = optimizer.as_deref().and_then(|o| o.stats().summary_line()) {
        note(&summary);
    }
    let elapsed_ms = started.elapsed().as_millis();
    note(&format!(
        "Converted {converted}/{} files ({failed} failed) in {elapsed_ms} ms",
        jobs.len(),
    ));
    if settings.verbosity == Verbosity::Info
        && let Some(pc) = &persistent_cache
    {
        note(&pc.stats().summary_line());
    }
    if settings.native.diagnostics == Some(DiagnosticFormat::Json) {
        let json = build_summary_json(
            "batch",
            converted,
            jobs.len(),
            failed,
            elapsed_ms,
            &output_dir,
            persistent_cache.as_deref(),
        );
        crate::write_stdout(format!("{json}\n").as_bytes())?;
    }
    Ok(i32::from(failed > 0 || converted < jobs.len()))
}

fn batch_asset_read_policy(settings: &Settings, inputs: &[String]) -> AssetReadPolicy {
    if settings.sandbox {
        return AssetReadPolicy::MediaOnly;
    }
    let mut roots: Vec<PathBuf> = Vec::new();
    let mut push_root = |path: &Path| {
        if let Ok(canonical) = std::fs::canonicalize(path)
            && !roots.contains(&canonical)
        {
            roots.push(canonical);
        }
    };
    for input in inputs {
        if input.contains(['*', '?']) {
            let (base, _) = split_glob(input);
            push_root(Path::new(&base));
        } else {
            let path = Path::new(input);
            if path.is_dir() {
                push_root(path);
            } else {
                let parent = path
                    .parent()
                    .filter(|p| !p.as_os_str().is_empty())
                    .unwrap_or_else(|| Path::new("."));
                push_root(parent);
            }
        }
    }
    for dir in &settings.resource_path {
        if !dir.is_empty() {
            push_root(Path::new(dir));
        }
    }
    AssetReadPolicy::ConfinedRoots(roots)
}

#[expect(
    clippy::too_many_arguments,
    reason = "batch worker receives settings, job paths, asset optimizer, and caches"
)]
fn convert_one(
    settings: &Settings,
    job: &Job,
    to: &str,
    output: &str,
    approved_output_root: &Path,
    cache: &Arc<BatchCache>,
    optimizer: Option<&AssetOptimizer>,
    persistent_cache: Option<&Arc<PersistentCache>>,
    build_dep_hash: Option<&str>,
) -> Done {
    let mut file_settings = settings.clone();
    file_settings.input_files = None;
    file_settings.output_file = Some(output.to_owned());
    file_settings.to = Some(to.to_owned());
    file_settings.native.output_dir = None;
    let mut document = None;
    let capture = settings.native.emit_llms_txt.then_some(&mut document);
    let source_dir = Path::new(&job.input)
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."))
        .to_path_buf();
    let out_dir = Path::new(output)
        .parent()
        .and_then(|p| resolve_real_path(p).ok())
        .unwrap_or_else(|| approved_output_root.to_path_buf());
    let mut optimize_hook = |doc: &mut Pandoc, ctx: &mut Context| -> Result<()> {
        if let Some(opt) = optimizer {
            opt.optimize_document(doc, &source_dir, &out_dir, ctx)?;
        }
        Ok(())
    };
    let post_process: Option<crate::convert::PostProcessHook<'_>> = if optimizer.is_some() {
        Some(&mut optimize_hook)
    } else {
        None
    };
    let hooks = crate::convert::RunHooks {
        capture,
        post_process,
        output: None,
        // Each worker has its own working directory and environment, so a
        // filter of one worker does not change the paths of another worker.
        host: Some(Box::new(CachedHost::new(
            ScopedNativeHost::new(),
            Arc::clone(cache),
        ))),
        process_exits: false,
        loss_report: None,
        persistent_cache: persistent_cache.cloned(),
        build_dep_hash: build_dep_hash.map(str::to_owned),
    };
    if let Err(error) = crate::convert::run_with(file_settings, vec![job.input.clone()], hooks) {
        return Done {
            error: Some(error.to_string()),
            llms: None,
        };
    }
    let llms = match document {
        Some(document) => match llms_entry(settings, job, output, document) {
            Ok(entry) => Some(entry),
            Err(error) => {
                return Done {
                    error: Some(error.to_string()),
                    llms: None,
                };
            }
        },
        None => None,
    };
    Done { error: None, llms }
}

/// Writes the document of the conversion again as clean Markdown for
/// `llms-full.txt`. The file is not read a second time.
fn llms_entry(
    settings: &Settings,
    job: &Job,
    output: &str,
    mut document: Pandoc,
) -> Result<LlmsEntry> {
    clean_ast_for_llm(&mut document, settings.native.base_url.as_deref());
    let writer = formats::writer_with_mode("llm-markdown", CompatMode::Native)
        .ok_or_else(|| Error::UnknownWriter("llm-markdown".into()))?;
    let mut options = WriterOptions::default();
    options.extensions = default_extensions("llm-markdown");
    options.native_features = true;
    let markdown = match writer.write(&document, &options, &mut native_context())? {
        Output::Text(text) => text.into_string(),
        Output::Binary(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
    };
    let title = match document.meta.0.get("title") {
        Some(MetaValue::MetaInlines(inlines)) => stringify(inlines).into_string(),
        Some(MetaValue::MetaString(text)) => text.to_string(),
        _ => document
            .blocks
            .iter()
            .find_map(|block| match block {
                Block::Header(b) => {
                    let (_, _, inlines) = &**b;
                    Some(stringify(inlines).into_string())
                }
                _ => None,
            })
            .unwrap_or_else(|| file_stem(&job.relative).to_owned()),
    };
    let url = Path::new(output)
        .strip_prefix(settings.native.output_dir.as_deref().unwrap_or_default())
        .map_or_else(|_| output.to_owned(), slash_path);
    Ok(LlmsEntry {
        title,
        url,
        description: None,
        markdown,
    })
}

fn write_llms_txt(output_dir: &str, entries: &[LlmsEntry]) -> Result<()> {
    let site = Path::new(output_dir).file_name().map_or_else(
        || "Documentation".to_owned(),
        |name| name.to_string_lossy().into_owned(),
    );
    let (index, full) = render_llms_txt(&site, None, entries);
    for (name, text) in [("llms.txt", index), ("llms-full.txt", full)] {
        let path = Path::new(output_dir).join(name);
        write_bytes_atomic(&path, text.as_bytes())?;
    }
    Ok(())
}

fn file_stem(relative: &str) -> &str {
    let name = relative.rsplit('/').next().unwrap_or(relative);
    name.rsplit_once('.').map_or(name, |(stem, _)| stem)
}

fn slash_path(path: &Path) -> String {
    path.components()
        .map(|part| part.as_os_str().to_string_lossy())
        .collect::<Vec<_>>()
        .join("/")
}

/// Returns the output path of a file: the output folder, the relative path,
/// and the extension of the output format in place of the input extension.
/// The path uses `/` on every platform, as the relative paths do.
fn output_path(output_dir: &str, relative: &str, extension: &str) -> String {
    let stem = match relative.rsplit_once('.') {
        Some((stem, _)) if !stem.ends_with('/') && !stem.is_empty() => stem,
        _ => relative,
    };
    join(output_dir, &format!("{stem}.{extension}"))
}

/// Returns the file extension for an output format.
pub(super) fn output_extension(format: &str) -> &str {
    match format {
        "html" | "html4" | "html5" | "revealjs" | "s5" | "slidy" | "slideous" | "dzslides"
        | "chunkedhtml" => "html",
        "markdown" | "markdown_strict" | "markdown_phpextra" | "markdown_github"
        | "markdown_mmd" | "gfm" | "commonmark" | "commonmark_x" | "llm-markdown" | "mkdocs-md"
        | "hugo-md" | "starlight-md" | "myst-md" | "markua" => "md",
        "docusaurus-mdx" => "mdx",
        "latex" | "beamer" | "context" => "tex",
        "plain" | "ansi" => "txt",
        "epub" | "epub2" | "epub3" => "epub",
        "typst" => "typ",
        "asciidoc" | "asciidoctor" | "asciidoc_legacy" => "adoc",
        "mediawiki" => "wiki",
        "man" => "1",
        "texinfo" => "texi",
        "docbook"
        | "docbook4"
        | "docbook5"
        | "jats"
        | "jats_archiving"
        | "jats_articleauthoring"
        | "jats_publishing"
        | "tei" => "xml",
        other => other,
    }
}

/// Expands the inputs to files. A folder gives its document files; a glob
/// pattern gives the files that match it.
fn expand_inputs(inputs: &[String], output_dir: &Path) -> Result<Vec<Job>> {
    let skip = std::fs::canonicalize(output_dir).ok();
    let mut jobs = Vec::new();
    // The file inputs, by job index. They keep their path below the
    // longest common folder of all file inputs.
    let mut files: Vec<(usize, String)> = Vec::new();
    for input in inputs {
        if input.contains(['*', '?']) {
            let (base, pattern) = split_glob(input);
            let mut found = Vec::new();
            walk(Path::new(&base), "", skip.as_deref(), &mut found);
            let pattern: Vec<&str> = pattern.split('/').filter(|part| !part.is_empty()).collect();
            for relative in found {
                let parts: Vec<&str> = relative.split('/').collect();
                if glob_match(&pattern, &parts) {
                    jobs.push(Job {
                        input: join(&base, &relative),
                        relative,
                    });
                }
            }
            continue;
        }
        let path = Path::new(input);
        if path.is_dir() {
            let mut found = Vec::new();
            walk(path, "", skip.as_deref(), &mut found);
            for relative in found {
                if has_document_extension(&relative) {
                    jobs.push(Job {
                        input: join(input, &relative),
                        relative,
                    });
                }
            }
        } else if path.is_file() {
            files.push((jobs.len(), input.clone()));
            jobs.push(Job {
                input: input.clone(),
                relative: String::new(),
            });
        } else {
            return Err(Error::Option(format!(
                "weavon: the input '{input}' is not a file, a folder or a glob pattern that matches files."
            ).into()));
        }
    }
    for ((index, _), relative) in files.iter().zip(relative_paths(&files)) {
        jobs[*index].relative = relative;
    }
    let mut unique = std::collections::HashSet::new();
    jobs.retain(|job| unique.insert(lexical_path(&job.input)));
    Ok(jobs)
}

/// Returns an absolute path with no `.` or `..` parts and `/` separators.
fn lexical_path(path: &str) -> Vec<String> {
    let path = Path::new(path);
    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir().unwrap_or_default().join(path)
    };
    let mut parts: Vec<String> = Vec::new();
    for component in absolute.components() {
        match component {
            std::path::Component::ParentDir => {
                parts.pop();
            }
            std::path::Component::Normal(part) => parts.push(part.to_string_lossy().into_owned()),
            _ => {}
        }
    }
    parts
}

/// Returns the path of each file below the longest common folder of the
/// files, for example `sub1/x.md` and `sub2/x.md` for the inputs
/// `docs/sub1/x.md` and `docs/sub2/x.md`.
fn relative_paths(files: &[(usize, String)]) -> Vec<String> {
    let paths: Vec<Vec<String>> = files.iter().map(|(_, input)| lexical_path(input)).collect();
    let common = paths.first().map_or(0, |first| {
        let folder = &first[..first.len().saturating_sub(1)];
        paths.iter().fold(folder.len(), |count, path| {
            folder
                .iter()
                .zip(path.iter().take(path.len().saturating_sub(1)))
                .take(count)
                .take_while(|(a, b)| a == b)
                .count()
        })
    });
    paths
        .iter()
        .map(|path| path.get(common..).unwrap_or_default().join("/"))
        .collect()
}

fn join(base: &str, relative: &str) -> String {
    if base.is_empty() || base == "." {
        relative.to_owned()
    } else {
        format!("{}/{relative}", base.trim_end_matches('/'))
    }
}

fn has_document_extension(relative: &str) -> bool {
    file_extension(relative)
        .is_some_and(|extension| is_document_extension(&extension.to_ascii_lowercase()))
}

fn file_extension(relative: &str) -> Option<&str> {
    let name = relative.rsplit('/').next().unwrap_or(relative);
    name.rsplit_once('.').map(|(_, extension)| extension)
}

/// Splits a glob pattern into the folder before the first wildcard and the
/// pattern after it.
fn split_glob(input: &str) -> (String, String) {
    let parts: Vec<&str> = input.split('/').collect();
    let first = parts
        .iter()
        .position(|part| part.contains(['*', '?']))
        .unwrap_or(parts.len());
    let base = parts[..first].join("/");
    let base = if base.is_empty() && input.starts_with('/') {
        "/".to_owned()
    } else if base.is_empty() {
        ".".to_owned()
    } else {
        base
    };
    (base, parts[first..].join("/"))
}

const OUTPUT_MARKER: &str = ".weavon-output";

/// Marks a generated output directory so subsequent `weavon build .` walks
/// skip it instead of re-converting generated outputs. Never marks the
/// current working directory or project root.
fn mark_weavon_output_dir(output_root: &Path, project_root: Option<&Path>) {
    let cwd_real = std::env::current_dir()
        .ok()
        .and_then(|cwd| resolve_real_path(&cwd).ok());
    if cwd_real.as_deref() == Some(output_root) || project_root == Some(output_root) {
        return;
    }
    if output_root.is_dir() {
        let _ = std::fs::write(output_root.join(OUTPUT_MARKER), b"weavon-output\n");
    }
}

/// Adds the relative path of each file below `dir`, sorted, to `found`.
/// Hidden entries, the output folder, common build folders (`dist`, `target`,
/// `node_modules`), folders marked as earlier Weavon output directories, and
/// links to folders are skipped.
fn walk(dir: &Path, prefix: &str, skip: Option<&Path>, found: &mut Vec<String>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<(String, PathBuf, std::fs::FileType)> = entries
        .filter_map(std::result::Result::ok)
        .filter_map(|entry| {
            // `file_type` does not follow a symbolic link.
            let kind = entry.file_type().ok()?;
            Some((
                entry.file_name().to_string_lossy().into_owned(),
                entry.path(),
                kind,
            ))
        })
        .filter(|(name, _, _)| !name.starts_with('.'))
        .collect();
    entries.sort_cold_by(|a, b| a.0.cmp(&b.0));
    for (name, path, kind) in entries {
        let is_default_build_dir = matches!(name.as_str(), "dist" | "target" | "node_modules");
        let relative = if prefix.is_empty() {
            name
        } else {
            format!("{prefix}/{name}")
        };
        if kind.is_symlink() {
            // A link to a file counts. A link to a folder is skipped, so a
            // loop such as `sub/up -> ..` cannot stop the walk.
            if path.is_file() {
                found.push(relative);
            }
        } else if kind.is_dir() {
            let is_output = is_default_build_dir
                || path.join(OUTPUT_MARKER).is_file()
                || skip.is_some_and(|skip| {
                    std::fs::canonicalize(&path).is_ok_and(|path| path == skip)
                });
            if !is_output {
                walk(&path, &relative, skip, found);
            }
        } else if kind.is_file() {
            found.push(relative);
        }
    }
}

/// Matches path segments against pattern segments. `**` matches zero or
/// more segments.
fn glob_match(pattern: &[&str], path: &[&str]) -> bool {
    match pattern.split_first() {
        None => path.is_empty(),
        Some((&"**", rest)) => (0..=path.len()).any(|skip| glob_match(rest, &path[skip..])),
        Some((first, rest)) => path
            .split_first()
            .is_some_and(|(segment, tail)| segment_match(first, segment) && glob_match(rest, tail)),
    }
}

/// Matches one segment: `*` matches any characters and `?` one character.
fn segment_match(pattern: &str, text: &str) -> bool {
    let pattern: Vec<char> = pattern.chars().collect();
    let text: Vec<char> = text.chars().collect();
    let (mut p, mut t) = (0, 0);
    let mut star: Option<(usize, usize)> = None;
    while t < text.len() {
        if p < pattern.len() && (pattern[p] == '?' || pattern[p] == text[t]) {
            p += 1;
            t += 1;
        } else if p < pattern.len() && pattern[p] == '*' {
            star = Some((p, t));
            p += 1;
        } else if let Some((star_p, star_t)) = star {
            p = star_p + 1;
            t = star_t + 1;
            star = Some((star_p, star_t + 1));
        } else {
            return false;
        }
    }
    pattern[p..].iter().all(|c| *c == '*')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn globs_match_segments_and_double_stars() {
        let matches = |pattern: &str, path: &str| {
            let pattern: Vec<&str> = pattern.split('/').collect();
            let path: Vec<&str> = path.split('/').collect();
            glob_match(&pattern, &path)
        };
        assert!(matches("*.md", "a.md"));
        assert!(!matches("*.md", "sub/a.md"));
        assert!(matches("**/*.md", "a.md"));
        assert!(matches("**/*.md", "x/y/a.md"));
        assert!(matches("x/**", "x/y/z"));
        assert!(matches("a?c.md", "abc.md"));
        assert!(!matches("a?c.md", "ac.md"));
        assert!(!matches("*.md", "a.html"));
        assert!(segment_match("*a*b*", "xaybz"));
        assert!(!segment_match("*a*b", "xaybz"));
    }

    #[test]
    fn globs_split_at_the_first_wildcard() {
        assert_eq!(
            split_glob("docs/**/*.md"),
            ("docs".to_owned(), "**/*.md".to_owned())
        );
        assert_eq!(split_glob("*.md"), (".".to_owned(), "*.md".to_owned()));
        assert_eq!(split_glob("/a/*"), ("/a".to_owned(), "*".to_owned()));
    }

    #[test]
    fn outputs_mirror_the_tree_with_the_format_extension() {
        assert_eq!(output_path("out", "sub/a.md", "html"), "out/sub/a.html");
        assert_eq!(output_path("out", "README", "md"), "out/README.md");
        assert_eq!(output_extension("docusaurus-mdx"), "mdx");
        assert_eq!(output_extension("latex"), "tex");
        assert_eq!(output_extension("docx"), "docx");
        assert_eq!(output_extension("gfm"), "md");
    }

    #[test]
    fn style_and_js_escapers_prevent_tag_breakout() {
        let evil = "body{color:red}</style><script>alert(1)</script></STYLE></StYlE >";
        let escaped = escape_css_for_style_tag(evil);
        assert!(
            !escaped.to_ascii_lowercase().contains("</style"),
            "{escaped}"
        );
        assert!(escaped.contains("<\\/style><script>"), "{escaped}");
        assert!(escaped.contains("<\\/STYLE>"), "{escaped}");
        assert!(escaped.contains("<\\/StYlE >"), "{escaped}");

        let js = escape_js_single_quoted("a'b</script>\\c");
        assert!(!js.contains("</script>"), "{js}");
        assert!(js.contains("\\'") && js.contains("\\u003c"), "{js}");
    }

    #[test]
    fn strip_speaker_notes_removes_notes_divs_recursively() {
        let mut blocks = vec![
            Block::Para(vec![Inline::Str("Slide".into())]),
            Block::div(
                weavon::ast::Attr::new("", vec!["notes".into()], vec![]),
                vec![Block::Para(vec![Inline::Str("Secret note".into())])],
            ),
            Block::div(
                weavon::ast::Attr::new("", vec!["columns".into()], vec![]),
                vec![
                    Block::Para(vec![Inline::Str("Visible".into())]),
                    Block::div(
                        weavon::ast::Attr::new("", vec!["notes".into()], vec![]),
                        vec![Block::Para(vec![Inline::Str("Nested note".into())])],
                    ),
                ],
            ),
        ];
        strip_speaker_notes(&mut blocks);
        let text = stringify_blocks(&blocks).into_string();
        assert!(text.contains("Slide") && text.contains("Visible"), "{text}");
        assert!(
            !text.contains("Secret note") && !text.contains("Nested note"),
            "{text}"
        );
    }

    #[test]
    fn strip_untrusted_book_pdf_css_covers_all_four_combinations() {
        let make = |has_meta: bool, has_var: bool| {
            let mut cfg = ResolvedConfig::default();
            if has_meta {
                cfg.metadata.insert("pdf-css".into(), "evil.css".into());
                cfg.origins.insert(
                    "metadata.pdf-css".into(),
                    weavon::config::ConfigOrigin::ProjectFile("weavon.yaml".into()),
                );
            }
            if has_var {
                cfg.variables.insert("pdf-css".into(), "evil2.css".into());
                cfg.origins.insert(
                    "variables.pdf-css".into(),
                    weavon::config::ConfigOrigin::ProjectFile("weavon.yaml".into()),
                );
            }
            cfg
        };
        for (has_meta, has_var, expect_removed) in [
            (false, false, false),
            (true, false, true),
            (false, true, true),
            (true, true, true),
        ] {
            let mut cfg = make(has_meta, has_var);
            let removed = strip_untrusted_book_pdf_css(&mut cfg);
            assert_eq!(removed, expect_removed, "case ({has_meta}, {has_var})");
            assert!(
                !cfg.metadata.contains_key("pdf-css"),
                "metadata retained for ({has_meta}, {has_var})"
            );
            assert!(
                !cfg.variables.contains_key("pdf-css"),
                "variables retained for ({has_meta}, {has_var})"
            );
            assert!(!cfg.origins.contains_key("metadata.pdf-css"));
            assert!(!cfg.origins.contains_key("variables.pdf-css"));
        }
    }

    #[test]
    fn batch_collision_planner_rejects_input_and_llms_txt_overwrites_before_writing() {
        let dir =
            std::env::temp_dir().join(format!("weavon-batch-collision-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        // Case 1: explicit input `guide.md` with `--output-dir <same dir> -t markdown`
        let guide = dir.join("guide.md");
        std::fs::write(&guide, b"ORIGINAL BYTES\n").unwrap();
        let mut settings = Settings {
            to: Some("markdown".into()),
            ..Settings::default()
        };
        settings.native.output_dir = Some(dir.to_string_lossy().into_owned());
        let err =
            run_conversion_batch(settings, vec![guide.to_string_lossy().into_owned()]).unwrap_err();
        assert!(
            err.to_string().contains("would overwrite"),
            "expected overwrite error, got: {err}"
        );
        assert_eq!(std::fs::read(&guide).unwrap(), b"ORIGINAL BYTES\n");

        // Case 2: `llms.md` -> `-t plain --emit-llms-txt` collides with generated `llms.txt`
        let src_dir = dir.join("src");
        let out_dir = dir.join("out");
        std::fs::create_dir_all(&src_dir).unwrap();
        std::fs::write(src_dir.join("llms.md"), "# Index\n").unwrap();
        std::fs::write(src_dir.join("other.md"), "# Other\n").unwrap();
        let mut settings = Settings {
            to: Some("plain".into()),
            ..Settings::default()
        };
        settings.native.output_dir = Some(out_dir.to_string_lossy().into_owned());
        settings.native.emit_llms_txt = true;
        let err = run_conversion_batch(settings, vec![src_dir.to_string_lossy().into_owned()])
            .unwrap_err();
        assert!(
            err.to_string().contains("colliding outputs") && err.to_string().contains("llms.txt"),
            "expected llms.txt collision error, got: {err}"
        );
        assert!(
            !out_dir.exists(),
            "no files or output dir should be written on collision"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn html_book_keeps_unique_footnotes_honors_html4_toc_false_and_output_limits() {
        let dir = std::env::temp_dir().join(format!("weavon-html-book-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let out_html5 = dir.join("book5.html");
        let out_html4 = dir.join("book4.html");

        let md = "# Chapter One\n\nBody one.[^a]\n\n[^a]: First note.\n\n# Preface {.unnumbered}\n\nUnnumbered body.\n\n# Chapter Two\n\nBody two.[^b]\n\n[^b]: Second note.\n";
        let mut ctx = native_context();
        let reader = formats::reader_with_mode("markdown", CompatMode::Native).unwrap();
        let mut r_opts = ReaderOptions::default();
        r_opts.extensions = default_extensions("markdown");
        r_opts.native_features = true;
        let mut doc = match reader {
            Reader::Text(r) => r
                .read(
                    &Sources(vec![Source {
                        name: "book.md".into(),
                        text: md.into(),
                    }]),
                    &r_opts,
                    &mut ctx,
                )
                .unwrap(),
            Reader::Binary(_) => unreachable!(),
        };

        let cfg = ResolvedConfig {
            number_sections: Some(true),
            ..ResolvedConfig::default()
        };
        let cache = BatchCache::new();

        // HTML5 with `toc: false`
        let target5 = TargetConfig {
            format: "html5".into(),
            toc: Some(false),
            ..TargetConfig::default()
        };
        let plan5 = TargetPlan {
            target: target5,
            output_path: out_html5.clone(),
            search_path: None,
            search_fetch_name: None,
        };
        render_html_book(&mut doc, &cfg, &plan5, &cache, &mut ctx).unwrap();
        let html5 = std::fs::read_to_string(&out_html5).unwrap();
        assert_eq!(html5.matches("id=\"fnref1\"").count(), 1, "{html5}");
        assert_eq!(html5.matches("id=\"fnref2\"").count(), 1, "{html5}");
        assert_eq!(html5.matches("id=\"fn1\"").count(), 1, "{html5}");
        assert_eq!(html5.matches("id=\"fn2\"").count(), 1, "{html5}");
        assert!(
            !html5.contains("<nav id=\"book-toc\""),
            "explicit toc: false must omit book TOC: {html5}"
        );

        // HTML4 honors html4 writer (uses <div class="footnotes"> rather than <section id="footnotes">)
        let target4 = TargetConfig {
            format: "html4".into(),
            toc: Some(true),
            ..TargetConfig::default()
        };
        let plan4 = TargetPlan {
            target: target4,
            output_path: out_html4.clone(),
            search_path: None,
            search_fetch_name: None,
        };
        render_html_book(&mut doc, &cfg, &plan4, &cache, &mut ctx).unwrap();
        let html4 = std::fs::read_to_string(&out_html4).unwrap();
        assert!(
            html4.contains("<div class=\"footnotes"),
            "html4 target must use html4 writer: {html4}"
        );
        assert!(html4.contains("<nav id=\"book-toc\""));

        // Small max_output_size rejects oversized HTML book template rendering
        let mut small_ctx = native_context();
        small_ctx.limits.max_output_size = 64;
        let err = render_html_book(&mut doc, &cfg, &plan5, &cache, &mut small_ctx).unwrap_err();
        assert!(
            err.to_string().contains("output limit") || err.to_string().contains("limit"),
            "expected output limit error, got: {err}"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn book_target_cli_options_are_applied_or_explicitly_diagnosed() {
        let args: Vec<String> = [
            "--target",
            "html",
            "--metadata",
            "title=Draft",
            "--from",
            "gfm",
            "--template",
            "custom.html",
            "--toc",
        ]
        .iter()
        .map(|s| (*s).to_owned())
        .collect();
        let cli = scan_build_args(&args).unwrap();
        assert_eq!(cli.from.as_deref(), Some("gfm"));
        assert_eq!(cli.template.as_deref(), Some("custom.html"));
        assert_eq!(cli.toc, Some(true));
        assert!(cli.unknown_option.is_none());
        assert!(cli.unsupported_book_option.is_none());

        let mut cfg = ResolvedConfig {
            title: Some("Original".into()),
            ..ResolvedConfig::default()
        };
        apply_book_cli_overrides(&mut cfg, &cli);
        assert_eq!(cfg.title.as_deref(), Some("Draft"));
        assert_eq!(cfg.metadata.get("title").map(String::as_str), Some("Draft"));
        assert_eq!(cfg.from.as_deref(), Some("gfm"));
        assert_eq!(cfg.template.as_deref(), Some("custom.html"));

        // Unsupported option with --target must produce a diagnostic naming the option
        let bad_args: Vec<String> = ["--target", "html", "--to", "latex"]
            .iter()
            .map(|s| (*s).to_owned())
            .collect();
        let err = run(&bad_args).unwrap_err();
        assert!(
            err.to_string().contains("--to"),
            "expected error naming --to, got: {err}"
        );

        // Unknown short option with --target must produce a diagnostic naming the option
        let unknown_short: Vec<String> = ["--target", "html", "-z"]
            .iter()
            .map(|s| (*s).to_owned())
            .collect();
        let err = run(&unknown_short).unwrap_err();
        assert!(
            err.to_string().contains("-z"),
            "expected error naming -z, got: {err}"
        );
    }
}

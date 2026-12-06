//! The conversion mode and the native options of the command line (ADR 28
//! and ADR 34).
//!
//! The program resolves the [`CompatMode`] one time, before `--version`,
//! `--help`, a subcommand or a defaults file ([`resolve_mode`]). Compat mode
//! keeps each message, exit code and output of Pandoc 3.13. Native mode
//! adds the options of [`NATIVE_OPTIONS`], `weavon.yaml` ([`config`]) and
//! "did you mean?" hints ([`hints`]).

pub mod config;
pub mod hints;

use weavon::citations_lock::ResolveCitationsMode;
use weavon::{CompatMode, DiagnosticFormat, Error, Result};

use crate::opts::{NativeAction, NativeDef};

/// The environment variable that selects the mode when the command line
/// has no `--compat`.
pub const COMPAT_VARIABLE: &str = "WEAVON_COMPAT";

/// The environment variable that turns off outbound HTTP/HTTPS access in
/// native mode (`1`, `true`, `yes` or `on`, case-insensitive).
pub const OFFLINE_VARIABLE: &str = "WEAVON_OFFLINE";

/// Returns `true` when an environment value requests offline mode.
pub fn offline_env_enabled(value: Option<&str>) -> bool {
    value.is_some_and(|raw| {
        matches!(
            raw.trim().to_ascii_lowercase().as_str(),
            "1" | "true" | "yes" | "on"
        )
    })
}

/// The native settings of one run. The default is compat mode with no
/// native option, so a caller that does not resolve the mode gets the
/// behaviour of Pandoc.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct NativeSettings {
    /// The conversion mode.
    pub mode: CompatMode,
    /// True when `--compat` or `WEAVON_COMPAT` was explicitly provided.
    pub compat_explicit: bool,
    /// `--help-all`: print full native and Pandoc option tables.
    pub help_all: bool,
    /// `--diagnostics=human|json|sarif`.
    pub diagnostics: Option<DiagnosticFormat>,
    /// `--loss-report[=human|json|sarif]`: the form of the conversion loss
    /// report. `--loss-report-file` alone also sets it.
    pub loss_report: Option<DiagnosticFormat>,
    /// `--loss-report-file=PATH`: the file of the loss report. `None`
    /// writes the report to standard error.
    pub loss_report_file: Option<String>,
    /// `--clean`.
    pub clean: bool,
    /// `--main-content`.
    pub main_content: bool,
    /// `--base-url=URL`.
    pub base_url: Option<String>,
    /// `--profile=NAME`.
    pub profile: Option<String>,
    /// `--print-config`.
    pub print_config: bool,
    /// `--no-config`.
    pub no_config: bool,
    /// `--output-dir=DIR`.
    pub output_dir: Option<String>,
    /// `--jobs=N` or `-j N`.
    pub jobs: Option<usize>,
    /// `--keep-going`.
    pub keep_going: bool,
    /// `--emit-llms-txt`.
    pub emit_llms_txt: bool,
    /// `--config=PATH` names a project file, which the user trusts.
    pub config: Option<String>,
    /// `--trust-config` lets the found project file set the keys that run
    /// programs or read and write files.
    pub trust_config: bool,
    /// `--include-root=DIR` names the folder that `x_include` files must be in.
    pub include_root: Option<String>,
    /// `--allow-include-outside` lets `x_include` read each file.
    pub allow_include_outside: bool,
    /// `--preserve-yaml-types` keeps the text of each plain YAML scalar in
    /// metadata, so `version: 3.10` stays `3.10`.
    pub preserve_yaml_types: bool,
    /// `--resolve-citations=off|lockfile|update` resolves the citation keys
    /// `doi:`, `arxiv:`, `pmid:` and `isbn:`.
    pub resolve_citations: ResolveCitationsMode,
    /// `--citations-lockfile=PATH`. `None` uses `weavon-citations.lock.json`.
    pub citations_lockfile: Option<String>,
    /// `--diagram-cache=DIR` names the folder of the `x_diagrams` cache.
    pub diagram_cache: Option<String>,
    /// `--cache-dir=DIR` overrides the persistent incremental build cache
    /// folder (default `.weavon-cache`).
    pub cache_dir: Option<String>,
    /// `--no-cache` disables reading and writing the persistent build cache.
    pub no_cache: bool,
    /// `--math-svg` converts TeX math to SVG during HTML conversion (ADR 31).
    /// It has priority over the other math options.
    pub math_svg: bool,
    /// `--offline` (or `WEAVON_OFFLINE=1`) disables all outbound HTTP/HTTPS
    /// requests in native mode. Compat mode always keeps network access off.
    pub offline: bool,
    /// `--docx-live-fields` emits live Word `REF`/`SEQ` and Zotero citation
    /// fields in DOCX output.
    pub docx_live_fields: bool,
    /// `--pdf-preset=PRESET` selects a PDF layout preset
    /// (`article|report|book|letter|resume|slides`).
    pub pdf_preset: Option<String>,
    /// `--pdf-standard=STANDARD` selects PDF archival/accessibility standards
    /// (for example `a-2u`, `a-2b`, `ua-1`, `a-2u,ua-1`, or `none`).
    pub pdf_standard: Option<String>,
    /// `--pdf-fallback=MODE` selects external PDF fallback behavior
    /// (`off|fragment|document`).
    pub pdf_fallback: Option<String>,
    /// `--optimize-assets` enables content-hash deduplication and oversized
    /// raster downscaling during `weavon build`.
    pub optimize_assets: bool,
    /// `--max-image-width=PX` sets the maximum pixel width for raster image
    /// downscaling during `--optimize-assets` (default `1600`).
    pub max_image_width: Option<u32>,
    /// `--pdf-prepend=FILE` (repeatable) prepends external PDF pages before body pages.
    pub pdf_prepend: Vec<String>,
    /// `--pdf-append=FILE` (repeatable) appends external PDF pages after body pages.
    pub pdf_append: Vec<String>,
    /// `--pdf-watermark=TEXT` stamps a translucent diagonal watermark on every page.
    pub pdf_watermark: Option<String>,
    /// `--pdf-bates=SPEC` stamps sequential Bates numbers (e.g. `CASE-000001`) on every page.
    pub pdf_bates: Option<String>,
    /// `--pdf-check[=pdfa-2u|pdfua-1|all]` runs built-in PDF/A-2u & PDF/UA-1 compliance checks.
    pub pdf_check: Option<weavon_pdf::ComplianceStandard>,
    /// True when `--pdf-check=<STANDARD>` was passed explicitly (rather than bare `--pdf-check`).
    pub pdf_check_explicit: bool,
}

/// The native options of a conversion. Compat mode does not know them.
pub const NATIVE_OPTIONS: &[NativeDef] = &[
    NativeDef {
        long: "help-all",
        short: None,
        value: None,
        optional: false,
    },
    NativeDef {
        long: "diagnostics",
        short: None,
        value: Some("human|json|sarif"),
        optional: false,
    },
    NativeDef {
        long: "loss-report",
        short: None,
        value: Some("human|json|sarif"),
        optional: true,
    },
    NativeDef {
        long: "loss-report-file",
        short: None,
        value: Some("PATH"),
        optional: false,
    },
    NativeDef {
        long: "clean",
        short: None,
        value: None,
        optional: false,
    },
    NativeDef {
        long: "main-content",
        short: None,
        value: None,
        optional: false,
    },
    NativeDef {
        long: "base-url",
        short: None,
        value: Some("URL"),
        optional: false,
    },
    NativeDef {
        long: "profile",
        short: None,
        value: Some("NAME"),
        optional: false,
    },
    NativeDef {
        long: "print-config",
        short: None,
        value: None,
        optional: false,
    },
    NativeDef {
        long: "no-config",
        short: None,
        value: None,
        optional: false,
    },
    NativeDef {
        long: "output-dir",
        short: None,
        value: Some("DIR"),
        optional: false,
    },
    NativeDef {
        long: "jobs",
        short: Some('j'),
        value: Some("N"),
        optional: false,
    },
    NativeDef {
        long: "keep-going",
        short: None,
        value: None,
        optional: false,
    },
    NativeDef {
        long: "emit-llms-txt",
        short: None,
        value: None,
        optional: false,
    },
    NativeDef {
        long: "config",
        short: None,
        value: Some("PATH"),
        optional: false,
    },
    NativeDef {
        long: "trust-config",
        short: None,
        value: None,
        optional: false,
    },
    NativeDef {
        long: "include-root",
        short: None,
        value: Some("DIR"),
        optional: false,
    },
    NativeDef {
        long: "allow-include-outside",
        short: None,
        value: None,
        optional: false,
    },
    NativeDef {
        long: "preserve-yaml-types",
        short: None,
        value: None,
        optional: false,
    },
    NativeDef {
        long: "resolve-citations",
        short: None,
        value: Some("off|lockfile|update"),
        optional: false,
    },
    NativeDef {
        long: "citations-lockfile",
        short: None,
        value: Some("PATH"),
        optional: false,
    },
    NativeDef {
        long: "diagram-cache",
        short: None,
        value: Some("DIR"),
        optional: false,
    },
    NativeDef {
        long: "cache-dir",
        short: None,
        value: Some("DIR"),
        optional: false,
    },
    NativeDef {
        long: "no-cache",
        short: None,
        value: None,
        optional: false,
    },
    NativeDef {
        long: "math-svg",
        short: None,
        value: None,
        optional: false,
    },
    NativeDef {
        long: "offline",
        short: None,
        value: None,
        optional: false,
    },
    NativeDef {
        long: "docx-live-fields",
        short: None,
        value: None,
        optional: false,
    },
    NativeDef {
        long: "pdf-preset",
        short: None,
        value: Some("PRESET"),
        optional: false,
    },
    NativeDef {
        long: "pdf-standard",
        short: None,
        value: Some("STANDARD"),
        optional: false,
    },
    NativeDef {
        long: "pdf-fallback",
        short: None,
        value: Some("MODE"),
        optional: false,
    },
    NativeDef {
        long: "optimize-assets",
        short: None,
        value: None,
        optional: false,
    },
    NativeDef {
        long: "max-image-width",
        short: None,
        value: Some("PX"),
        optional: false,
    },
    NativeDef {
        long: "pdf-prepend",
        short: None,
        value: Some("FILE"),
        optional: false,
    },
    NativeDef {
        long: "pdf-append",
        short: None,
        value: Some("FILE"),
        optional: false,
    },
    NativeDef {
        long: "pdf-watermark",
        short: None,
        value: Some("TEXT"),
        optional: false,
    },
    NativeDef {
        long: "pdf-bates",
        short: None,
        value: Some("SPEC"),
        optional: false,
    },
    NativeDef {
        long: "pdf-check",
        short: None,
        value: Some("pdfa-2u|pdfua-1|all"),
        optional: true,
    },
];

/// Removes each `--compat` option before `--` and returns the mode with the
/// other arguments.
///
/// The order is: the last `--compat` value of the command line, else the
/// value of `WEAVON_COMPAT` (`env_value`), else the default of the program
/// name ([`CompatMode::for_program_name`]).
///
/// # Errors
///
/// An unknown value or a `--compat` with no value gives [`Error::Option`].
/// Resolves the conversion mode and reports whether `--compat` or
/// `WEAVON_COMPAT` was explicitly provided.
pub fn resolve_mode_with_origin(
    args: &[String],
    env_value: Option<&str>,
    program: &str,
) -> Result<(CompatMode, Vec<String>, bool)> {
    let mut rest = Vec::with_capacity(args.len());
    let mut explicit = None;
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        if arg == "--" {
            rest.push(arg.clone());
            rest.extend(iter.by_ref().cloned());
            break;
        }
        let value = if let Some(value) = arg.strip_prefix("--compat=") {
            value.to_owned()
        } else if arg == "--compat" {
            iter.next().cloned().ok_or_else(|| {
                Error::Option("option `--compat' requires an argument MODE".into())
            })?
        } else {
            rest.push(arg.clone());
            continue;
        };
        explicit = Some(parse_mode(&value, "--compat")?);
    }
    let env_non_empty = env_value.filter(|value| !value.is_empty());
    let from_explicit = explicit.is_some() || env_non_empty.is_some();
    let mode = match (explicit, env_non_empty) {
        (Some(mode), _) => mode,
        (None, Some(value)) => parse_mode(value, COMPAT_VARIABLE)?,
        (None, None) => CompatMode::for_program_name(program),
    };
    Ok((mode, rest, from_explicit))
}

/// Removes each `--compat` option before `--` and returns the mode with the
/// other arguments.
pub fn resolve_mode(
    args: &[String],
    env_value: Option<&str>,
    program: &str,
) -> Result<(CompatMode, Vec<String>)> {
    let (mode, rest, _) = resolve_mode_with_origin(args, env_value, program)?;
    Ok((mode, rest))
}

fn parse_mode(value: &str, origin: &str) -> Result<CompatMode> {
    CompatMode::parse(value).ok_or_else(|| {
        Error::Option(format!(
            "Unknown {origin} value '{value}'. The values are pandoc-3.14, pandoc-3.13, pandoc, native and weavon."
        ).into())
    })
}

/// Returns the form of the last `--diagnostics` option of a conversion
/// command line when it is `json` or `sarif`. A subcommand, which has its
/// own output, gives `None`.
pub fn machine_diagnostics(args: &[String]) -> Option<DiagnosticFormat> {
    if args
        .first()
        .is_some_and(|first| crate::subcommands::Subcommand::from_name(first).is_some())
    {
        return None;
    }
    let mut format = None;
    let mut args = args.iter().take_while(|arg| *arg != "--");
    while let Some(arg) = args.next() {
        let value = match arg.strip_prefix("--diagnostics") {
            Some("") => args.next().map(String::as_str),
            Some(value) => value.strip_prefix('='),
            None => continue,
        };
        format = value.and_then(DiagnosticFormat::parse);
    }
    format.filter(|format| *format != DiagnosticFormat::Human)
}

/// Applies one native option to the settings.
///
/// # Errors
///
/// A value of the wrong form gives [`Error::Option`].
pub fn apply(native: &mut NativeSettings, action: &NativeAction) -> Result<()> {
    let value = action.value.clone().unwrap_or_default();
    match action.name {
        "help-all" => native.help_all = true,
        "diagnostics" => {
            native.diagnostics = Some(DiagnosticFormat::parse(&value).ok_or_else(|| {
                Error::Option(format!(
                    "Unknown --diagnostics value '{value}'. The values are human, json and sarif."
                ).into())
            })?);
        }
        "loss-report" => {
            native.loss_report = Some(match action.value.as_deref() {
                None => DiagnosticFormat::Human,
                Some(value) => DiagnosticFormat::parse(value).ok_or_else(|| {
                    Error::Option(format!(
                        "Unknown --loss-report value '{value}'. The values are human, json and sarif."
                    ).into())
                })?,
            });
        }
        "loss-report-file" => {
            // The file name gives the form when `--loss-report` gives none:
            // `.json` gives JSON and `.sarif` gives SARIF.
            let lower = value.to_ascii_lowercase();
            let format = if lower.ends_with(".sarif") || lower.ends_with(".sarif.json") {
                DiagnosticFormat::Sarif
            } else if lower.ends_with(".json") {
                DiagnosticFormat::Json
            } else {
                DiagnosticFormat::Human
            };
            native.loss_report.get_or_insert(format);
            native.loss_report_file = Some(value);
        }
        "clean" => native.clean = true,
        "main-content" => native.main_content = true,
        "base-url" => native.base_url = Some(value),
        "profile" => native.profile = Some(value),
        "print-config" => native.print_config = true,
        "no-config" => native.no_config = true,
        "output-dir" => native.output_dir = Some(value),
        "jobs" => native.jobs = Some(parse_jobs(&value)?),
        "keep-going" => native.keep_going = true,
        "emit-llms-txt" => native.emit_llms_txt = true,
        "config" => native.config = Some(value),
        "trust-config" => native.trust_config = true,
        "include-root" => native.include_root = Some(value),
        "allow-include-outside" => native.allow_include_outside = true,
        "preserve-yaml-types" => native.preserve_yaml_types = true,
        "resolve-citations" => {
            native.resolve_citations = ResolveCitationsMode::parse(&value).ok_or_else(|| {
                Error::Option(format!(
                    "Unknown --resolve-citations value '{value}'. The values are off, lockfile and update."
                ).into())
            })?;
        }
        "citations-lockfile" => native.citations_lockfile = Some(value),
        "diagram-cache" => native.diagram_cache = Some(value),
        "cache-dir" => native.cache_dir = Some(value),
        "no-cache" => native.no_cache = true,
        "math-svg" => native.math_svg = true,
        "offline" => native.offline = true,
        "docx-live-fields" => native.docx_live_fields = true,
        "pdf-preset" => native.pdf_preset = Some(parse_pdf_preset(&value)?),
        "pdf-standard" => native.pdf_standard = Some(parse_pdf_standard(&value)?),
        "pdf-fallback" => native.pdf_fallback = Some(parse_pdf_fallback(&value)?),
        "optimize-assets" => native.optimize_assets = true,
        "max-image-width" => native.max_image_width = Some(parse_max_image_width(&value)?),
        "pdf-prepend" => {
            if value.trim().is_empty() {
                return Err(Error::Option("--pdf-prepend requires a file path.".into()));
            }
            native.pdf_prepend.push(value);
        }
        "pdf-append" => {
            if value.trim().is_empty() {
                return Err(Error::Option("--pdf-append requires a file path.".into()));
            }
            native.pdf_append.push(value);
        }
        "pdf-watermark" => {
            let trimmed = value.trim();
            if trimmed.is_empty() {
                return Err(Error::Option(
                    "--pdf-watermark requires non-empty watermark text.".into(),
                ));
            }
            native.pdf_watermark = Some(trimmed.to_owned());
        }
        "pdf-bates" => {
            if weavon_pdf::BatesSpec::parse(&value).is_none() {
                return Err(Error::Option(
                    format!(
                        "Invalid --pdf-bates value '{value}'. Expected a trailing integer such as CASE-000001."
                    )
                    .into(),
                ));
            }
            native.pdf_bates = Some(value.trim().to_owned());
        }
        "pdf-check" => {
            let (standard, explicit) = match action.value.as_deref() {
                None => (weavon_pdf::ComplianceStandard::All, false),
                Some(raw) => (
                    weavon_pdf::ComplianceStandard::parse(raw).ok_or_else(|| {
                        Error::Option(
                            format!(
                                "Unknown --pdf-check value '{raw}'. The values are pdfa-2u, pdfua-1 and all."
                            )
                            .into(),
                        )
                    })?,
                    true,
                ),
            };
            native.pdf_check = Some(standard);
            native.pdf_check_explicit = explicit;
        }
        _ => {}
    }
    Ok(())
}

/// Valid preset names accepted by `--pdf-preset`.
pub const PDF_PRESETS: &[&str] = &["article", "report", "book", "letter", "resume", "slides"];

/// Valid fallback modes accepted by `--pdf-fallback`.
pub const PDF_FALLBACK_MODES: &[&str] = &["off", "fragment", "document"];

/// Valid PDF standard tokens accepted by `--pdf-standard` (in addition to `none`).
const PDF_STANDARD_TOKENS: &[&str] = &["a-2b", "a-2u", "ua-1"];

/// Validates `--pdf-preset` and returns its canonical lowercase name.
pub(crate) fn parse_pdf_preset(value: &str) -> Result<String> {
    let normalized = value.trim().to_ascii_lowercase();
    if PDF_PRESETS.contains(&normalized.as_str()) {
        Ok(normalized)
    } else {
        Err(Error::Option(
            format!(
                "Unknown --pdf-preset value '{value}'. The values are article, report, book, letter, resume and slides."
            )
            .into(),
        ))
    }
}

/// Validates `--pdf-standard` (`none` or comma-separated supported PDF standard
/// tokens: `a-2b`, `a-2u`, `ua-1`).
pub(crate) fn parse_pdf_standard(value: &str) -> Result<String> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Err(Error::Option(
            "Unknown --pdf-standard value ''. Expected one of: none, a-2b, a-2u, ua-1.".into(),
        ));
    }
    let mut tokens = Vec::new();
    for raw in trimmed.split(',') {
        let token = raw.trim().to_ascii_lowercase();
        if token.is_empty() {
            return Err(Error::Option(
                format!("Invalid --pdf-standard value '{value}': empty standard token.").into(),
            ));
        }
        tokens.push(token);
    }
    if tokens.len() == 1 && tokens[0] == "none" {
        return Ok("none".to_owned());
    }
    for token in &tokens {
        if token == "none" {
            return Err(Error::Option(
                format!(
                    "Invalid --pdf-standard value '{value}': 'none' cannot be combined with other standards."
                )
                .into(),
            ));
        }
        if !PDF_STANDARD_TOKENS.contains(&token.as_str()) {
            return Err(Error::Option(
                format!(
                    "Unknown --pdf-standard value '{token}'. Expected one of: none, a-2b, a-2u, ua-1."
                )
                .into(),
            ));
        }
    }
    Ok(tokens.join(","))
}

/// Validates `--pdf-fallback` and returns its canonical lowercase mode.
pub(crate) fn parse_pdf_fallback(value: &str) -> Result<String> {
    let normalized = value.trim().to_ascii_lowercase();
    if PDF_FALLBACK_MODES.contains(&normalized.as_str()) {
        Ok(normalized)
    } else {
        Err(Error::Option(
            format!(
                "Unknown --pdf-fallback value '{value}'. The values are off, fragment and document."
            )
            .into(),
        ))
    }
}

/// Reads the value of `--jobs`: a whole number from 1.
pub(crate) fn parse_jobs(value: &str) -> Result<usize> {
    value
        .parse::<usize>()
        .ok()
        .filter(|jobs| *jobs > 0)
        .ok_or_else(|| {
            Error::Option(format!("--jobs must be a whole number from 1, not '{value}'").into())
        })
}

/// Reads the value of `--max-image-width`: a whole pixel width in `1..=16384`.
pub(crate) fn parse_max_image_width(value: &str) -> Result<u32> {
    value
        .parse::<u32>()
        .ok()
        .filter(|&px| (1..=16_384).contains(&px))
        .ok_or_else(|| {
            Error::Option(
                format!(
                    "--max-image-width must be a whole number between 1 and 16384, not '{value}'"
                )
                .into(),
            )
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn machine_diagnostics_reads_the_last_option_of_a_conversion() {
        let format = |list: &[&str]| machine_diagnostics(&args(list));
        assert_eq!(
            format(&["--diagnostics=json", "a.md"]),
            Some(DiagnosticFormat::Json)
        );
        assert_eq!(
            format(&["--diagnostics", "sarif"]),
            Some(DiagnosticFormat::Sarif)
        );
        assert_eq!(format(&["--diagnostics=json", "--diagnostics=human"]), None);
        assert_eq!(format(&["--", "--diagnostics=json"]), None);
        assert_eq!(format(&["lint", "--diagnostics=json"]), None);
        assert_eq!(format(&["a.md"]), None);
    }

    #[test]
    fn the_command_line_wins_over_the_variable_and_the_program_name() {
        let (mode, rest) = resolve_mode(
            &args(&["--compat=native", "a.md", "--compat", "pandoc-3.13", "-s"]),
            Some("native"),
            "weavon",
        )
        .unwrap();
        assert_eq!(mode, CompatMode::Pandoc3_14);
        assert_eq!(rest, args(&["a.md", "-s"]));
        let (mode, _) = resolve_mode(&[], Some("pandoc-3.13"), "weavon").unwrap();
        assert_eq!(mode, CompatMode::Pandoc3_14);
        let (mode, _) = resolve_mode(&[], Some(""), "pandoc").unwrap();
        assert_eq!(mode, CompatMode::Pandoc3_14);
        let (mode, _) = resolve_mode(&[], None, "weavon").unwrap();
        assert_eq!(mode, CompatMode::Native);
    }

    #[test]
    fn a_compat_option_after_the_separator_is_a_file() {
        let (mode, rest) = resolve_mode(&args(&["--", "--compat=native"]), None, "pandoc").unwrap();
        assert_eq!(mode, CompatMode::Pandoc3_14);
        assert_eq!(rest, args(&["--", "--compat=native"]));
    }

    #[test]
    fn bad_values_are_option_errors() {
        for list in [&["--compat=pandoc-3.12"][..], &["--compat"]] {
            let error = resolve_mode(&args(list), None, "weavon").unwrap_err();
            assert_eq!(error.exit_code(), 6, "{list:?}");
        }
        assert!(resolve_mode(&[], Some("x"), "weavon").is_err());
    }

    #[test]
    fn native_options_fill_the_settings() {
        let mut native = NativeSettings::default();
        let parsed = crate::opts::parse_with_native(
            &args(&[
                "--clean",
                "--diagnostics=sarif",
                "-j3",
                "--output-dir",
                "out",
                "--base-url=https://x.test/",
                "--resolve-citations=lockfile",
                "--citations-lockfile",
                "refs.lock.json",
                "--diagram-cache=.cache/diagrams",
                "--docx-live-fields",
                "--pdf-preset=report",
                "--pdf-standard=a-2u,ua-1",
                "--pdf-fallback=fragment",
                "--pdf-prepend=cover.pdf",
                "--pdf-append",
                "exhibit1.pdf",
                "--pdf-append=exhibit2.pdf",
                "--pdf-watermark=CONFIDENTIAL",
                "--pdf-bates=CASE-000001",
                "--pdf-check=pdfa-2u",
            ]),
            NATIVE_OPTIONS,
        );
        for action in &parsed.native {
            apply(&mut native, action).unwrap();
        }
        assert!(native.clean);
        assert_eq!(native.diagnostics, Some(DiagnosticFormat::Sarif));
        assert_eq!(native.jobs, Some(3));
        assert_eq!(native.output_dir.as_deref(), Some("out"));
        assert_eq!(native.base_url.as_deref(), Some("https://x.test/"));
        assert_eq!(native.resolve_citations, ResolveCitationsMode::Lockfile);
        assert_eq!(native.citations_lockfile.as_deref(), Some("refs.lock.json"));
        assert_eq!(native.diagram_cache.as_deref(), Some(".cache/diagrams"));
        assert!(native.docx_live_fields);
        assert_eq!(native.pdf_preset.as_deref(), Some("report"));
        assert_eq!(native.pdf_standard.as_deref(), Some("a-2u,ua-1"));
        assert_eq!(native.pdf_fallback.as_deref(), Some("fragment"));
        assert_eq!(native.pdf_prepend, ["cover.pdf"]);
        assert_eq!(native.pdf_append, ["exhibit1.pdf", "exhibit2.pdf"]);
        assert_eq!(native.pdf_watermark.as_deref(), Some("CONFIDENTIAL"));
        assert_eq!(native.pdf_bates.as_deref(), Some("CASE-000001"));
        assert_eq!(
            native.pdf_check,
            Some(weavon_pdf::ComplianceStandard::PdfA2u)
        );
        assert!(parsed.unknown.is_empty() && parsed.errors.is_empty());

        // Bare `--pdf-check` defaults to `all` and does not consume positional args.
        let bare =
            crate::opts::parse_with_native(&args(&["--pdf-check", "doc.md"]), NATIVE_OPTIONS);
        assert_eq!(bare.positional, ["doc.md"]);
        let mut bare_native = NativeSettings::default();
        for action in &bare.native {
            apply(&mut bare_native, action).unwrap();
        }
        assert_eq!(
            bare_native.pdf_check,
            Some(weavon_pdf::ComplianceStandard::All)
        );

        for (name, val) in [
            ("resolve-citations", "always"),
            ("jobs", "0"),
            ("pdf-preset", "magazine"),
            ("pdf-standard", "invalid-std"),
            ("pdf-standard", "x-4"),
            ("pdf-standard", "a-1b"),
            ("pdf-standard", "a-4"),
            ("pdf-standard", "ua-2"),
            ("pdf-standard", "none,a-2u"),
            ("pdf-standard", "a-2u,"),
            ("pdf-fallback", "always"),
            ("pdf-bates", "NODIGITS"),
            ("pdf-watermark", "   "),
            ("pdf-check", "bogus"),
        ] {
            let bad = NativeAction {
                name,
                value: Some(val.to_owned()),
            };
            assert!(apply(&mut native, &bad).is_err(), "{name}={val}");
        }
        let err = parse_pdf_standard("x-4").unwrap_err().to_string();
        assert!(err.contains("none, a-2b, a-2u, ua-1"), "{err}");
        assert_eq!(parse_pdf_standard("none").unwrap(), "none");
        assert_eq!(parse_pdf_standard("a-2b").unwrap(), "a-2b");
        assert_eq!(parse_pdf_standard("a-2u").unwrap(), "a-2u");
        assert_eq!(parse_pdf_standard("ua-1").unwrap(), "ua-1");
    }

    #[test]
    fn loss_report_takes_an_optional_form_and_a_file() {
        let native_of = |list: &[&str]| {
            let parsed = crate::opts::parse_with_native(&args(list), NATIVE_OPTIONS);
            assert!(parsed.errors.is_empty(), "{:?}", parsed.errors);
            let mut native = NativeSettings::default();
            for action in &parsed.native {
                apply(&mut native, action).unwrap();
            }
            (native, parsed.positional)
        };
        // Without `=`, the next word is an input, not the form.
        let (native, positional) = native_of(&["--loss-report", "json"]);
        assert_eq!(native.loss_report, Some(DiagnosticFormat::Human));
        assert_eq!(positional, ["json"]);
        let (native, _) = native_of(&["--loss-report=sarif"]);
        assert_eq!(native.loss_report, Some(DiagnosticFormat::Sarif));
        let (native, _) = native_of(&["--loss-report-file", "out/loss.json"]);
        assert_eq!(native.loss_report, Some(DiagnosticFormat::Json));
        assert_eq!(native.loss_report_file.as_deref(), Some("out/loss.json"));
        let (native, _) = native_of(&["--loss-report=human", "--loss-report-file=a.sarif"]);
        assert_eq!(native.loss_report, Some(DiagnosticFormat::Human));
        let parsed = crate::opts::parse_with_native(&args(&["--loss-report=xml"]), NATIVE_OPTIONS);
        let mut native = NativeSettings::default();
        assert!(apply(&mut native, &parsed.native[0]).is_err());
    }

    #[test]
    fn compat_parsing_does_not_know_native_options() {
        let parsed = crate::opts::parse(&args(&[
            "--clean",
            "-j",
            "2",
            "--resolve-citations=update",
            "--diagram-cache=x",
            "--citations-lockfile=y",
            "--docx-live-fields",
            "--pdf-preset=article",
            "--pdf-standard=a-2u",
            "--pdf-fallback=fragment",
            "--loss-report=json",
            "--loss-report-file=x.json",
            "--pdf-prepend=cover.pdf",
            "--pdf-append=exhibit.pdf",
            "--pdf-watermark=DRAFT",
            "--pdf-bates=CASE-0001",
            "--pdf-check",
        ]));
        assert_eq!(
            parsed.unknown,
            [
                "--clean",
                "-j",
                "--resolve-citations",
                "--diagram-cache",
                "--citations-lockfile",
                "--docx-live-fields",
                "--pdf-preset",
                "--pdf-standard",
                "--pdf-fallback",
                "--loss-report",
                "--loss-report-file",
                "--pdf-prepend",
                "--pdf-append",
                "--pdf-watermark",
                "--pdf-bates",
                "--pdf-check",
            ]
        );
        assert!(parsed.native.is_empty());
    }
}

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
    /// `--diagnostics=human|json|sarif`.
    pub diagnostics: Option<DiagnosticFormat>,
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
    /// `--math-svg` converts TeX math to SVG during HTML conversion (ADR 31).
    /// It has priority over the other math options.
    pub math_svg: bool,
    /// `--offline` (or `WEAVON_OFFLINE=1`) disables all outbound HTTP/HTTPS
    /// requests in native mode. Compat mode always keeps network access off.
    pub offline: bool,
}

/// The native options of a conversion. Compat mode does not know them.
pub const NATIVE_OPTIONS: &[NativeDef] = &[
    NativeDef {
        long: "diagnostics",
        short: None,
        value: Some("human|json|sarif"),
    },
    NativeDef {
        long: "clean",
        short: None,
        value: None,
    },
    NativeDef {
        long: "main-content",
        short: None,
        value: None,
    },
    NativeDef {
        long: "base-url",
        short: None,
        value: Some("URL"),
    },
    NativeDef {
        long: "profile",
        short: None,
        value: Some("NAME"),
    },
    NativeDef {
        long: "print-config",
        short: None,
        value: None,
    },
    NativeDef {
        long: "no-config",
        short: None,
        value: None,
    },
    NativeDef {
        long: "output-dir",
        short: None,
        value: Some("DIR"),
    },
    NativeDef {
        long: "jobs",
        short: Some('j'),
        value: Some("N"),
    },
    NativeDef {
        long: "keep-going",
        short: None,
        value: None,
    },
    NativeDef {
        long: "emit-llms-txt",
        short: None,
        value: None,
    },
    NativeDef {
        long: "config",
        short: None,
        value: Some("PATH"),
    },
    NativeDef {
        long: "trust-config",
        short: None,
        value: None,
    },
    NativeDef {
        long: "include-root",
        short: None,
        value: Some("DIR"),
    },
    NativeDef {
        long: "allow-include-outside",
        short: None,
        value: None,
    },
    NativeDef {
        long: "preserve-yaml-types",
        short: None,
        value: None,
    },
    NativeDef {
        long: "resolve-citations",
        short: None,
        value: Some("off|lockfile|update"),
    },
    NativeDef {
        long: "citations-lockfile",
        short: None,
        value: Some("PATH"),
    },
    NativeDef {
        long: "diagram-cache",
        short: None,
        value: Some("DIR"),
    },
    NativeDef {
        long: "math-svg",
        short: None,
        value: None,
    },
    NativeDef {
        long: "offline",
        short: None,
        value: None,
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
pub fn resolve_mode(
    args: &[String],
    env_value: Option<&str>,
    program: &str,
) -> Result<(CompatMode, Vec<String>)> {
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
    let mode = match (explicit, env_value.filter(|value| !value.is_empty())) {
        (Some(mode), _) => mode,
        (None, Some(value)) => parse_mode(value, COMPAT_VARIABLE)?,
        (None, None) => CompatMode::for_program_name(program),
    };
    Ok((mode, rest))
}

fn parse_mode(value: &str, origin: &str) -> Result<CompatMode> {
    CompatMode::parse(value).ok_or_else(|| {
        Error::Option(format!(
            "Unknown {origin} value '{value}'. The values are pandoc-3.13, pandoc, native and weavon."
        ).into())
    })
}

/// Applies one native option to the settings.
///
/// # Errors
///
/// A value of the wrong form gives [`Error::Option`].
pub fn apply(native: &mut NativeSettings, action: &NativeAction) -> Result<()> {
    let value = action.value.clone().unwrap_or_default();
    match action.name {
        "diagnostics" => {
            native.diagnostics = Some(DiagnosticFormat::parse(&value).ok_or_else(|| {
                Error::Option(format!(
                    "Unknown --diagnostics value '{value}'. The values are human, json and sarif."
                ).into())
            })?);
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
        "math-svg" => native.math_svg = true,
        "offline" => native.offline = true,
        _ => {}
    }
    Ok(())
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

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn the_command_line_wins_over_the_variable_and_the_program_name() {
        let (mode, rest) = resolve_mode(
            &args(&["--compat=native", "a.md", "--compat", "pandoc-3.13", "-s"]),
            Some("native"),
            "weavon",
        )
        .unwrap();
        assert_eq!(mode, CompatMode::Pandoc3_13);
        assert_eq!(rest, args(&["a.md", "-s"]));
        let (mode, _) = resolve_mode(&[], Some("pandoc-3.13"), "weavon").unwrap();
        assert_eq!(mode, CompatMode::Pandoc3_13);
        let (mode, _) = resolve_mode(&[], Some(""), "pandoc").unwrap();
        assert_eq!(mode, CompatMode::Pandoc3_13);
        let (mode, _) = resolve_mode(&[], None, "weavon").unwrap();
        assert_eq!(mode, CompatMode::Native);
    }

    #[test]
    fn a_compat_option_after_the_separator_is_a_file() {
        let (mode, rest) = resolve_mode(&args(&["--", "--compat=native"]), None, "pandoc").unwrap();
        assert_eq!(mode, CompatMode::Pandoc3_13);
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
        assert!(parsed.unknown.is_empty() && parsed.errors.is_empty());
        let bad = NativeAction {
            name: "resolve-citations",
            value: Some("always".to_owned()),
        };
        assert!(apply(&mut native, &bad).is_err());
        let bad = NativeAction {
            name: "jobs",
            value: Some("0".to_owned()),
        };
        assert!(apply(&mut native, &bad).is_err());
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
        ]));
        assert_eq!(
            parsed.unknown,
            [
                "--clean",
                "-j",
                "--resolve-citations",
                "--diagram-cache",
                "--citations-lockfile"
            ]
        );
        assert!(parsed.native.is_empty());
    }
}

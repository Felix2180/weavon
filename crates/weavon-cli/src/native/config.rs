//! `weavon.yaml` on the command line (ADR 34 item 5).
//!
//! The settings of the project file go first, the settings of a profile
//! replace them, and the command line replaces both. Compat mode never
//! reads a project file, and `--sandbox` turns it off.
//!
//! A found file is not trusted: it cannot set the keys that run programs
//! or read and write files ([`weavon::config::UNSAFE_KEYS`]). `--config
//! PATH` and `--trust-config` trust the file.

use std::collections::BTreeSet;
use std::io::Write;

use weavon::config::{
    ConfigOrigin, ResolvedConfig, UNSAFE_KEYS, discover_config_path, format_resolved_config,
    load_project_config, strip_include,
};
use weavon::{DiagnosticFormat, Error, Host, Result, WrapOption};

use crate::cli::{filter_for, metadata_value};
use crate::opts::{Opt, Parsed};
use crate::settings::{Filter, Settings, VarValue};

use super::NativeSettings;

/// Finds and reads the project file for the inputs.
///
/// `--config PATH` names the file. Else the search starts in the folder of
/// the first input file, or in the working folder for standard input.
/// `--no-config` and `--sandbox` turn the file off. A found file in a
/// folder that each user can write, or a file of another user, is skipped
/// with a warning.
///
/// The second value is `true` when the user trusts the file: `--config
/// PATH` or `--trust-config`. [`restrict`] removes the unsafe keys of a
/// file that is not trusted.
///
/// # Errors
///
/// A project file that cannot be read gives [`Error::Option`]. So does
/// `--profile` with no project file.
pub fn load(
    native: &NativeSettings,
    sandbox: bool,
    inputs: &[String],
    host: &mut dyn Host,
) -> Result<Option<(ResolvedConfig, bool)>> {
    if native.no_config || sandbox {
        return Ok(None);
    }
    if let Some(path) = &native.config {
        let config = load_project_config(path, native.profile.as_deref(), host)?;
        warn_unknown_keys(&config);
        return Ok(Some((config, true)));
    }
    let start = inputs
        .iter()
        .find(|input| {
            *input != "-" && !input.contains(['*', '?']) && !crate::convert::is_http_url(input)
        })
        .map_or(".", |input| {
            if host
                .path_kind(input, true)
                .is_ok_and(|kind| matches!(kind, weavon::PathKind::Directory))
            {
                input.as_str()
            } else {
                match input.rfind(['/', '\\']) {
                    Some(0) => "/",
                    Some(end) => &input[..end],
                    None => ".",
                }
            }
        });
    let found = discover_config_path(start, host).filter(|path| match unsafe_location(path) {
        Some(reason) => {
            warn(&format!("{path}: {reason}, so the file is skipped."));
            false
        }
        None => true,
    });
    let Some(path) = found else {
        if let Some(profile) = &native.profile {
            return Err(Error::Option(format!(
                "--profile {profile} needs a weavon.yaml file, and none was found from '{start}' up to the folder with .git."
            ).into()));
        }
        return Ok(None);
    };
    let config = load_project_config(&path, native.profile.as_deref(), host)?;
    warn_unknown_keys(&config);
    Ok(Some((config, native.trust_config)))
}

/// Returns the folder of a path, for example `docs` for
/// `docs/weavon.yaml` and `.` for `weavon.yaml`.
pub fn parent_folder(path: &str) -> String {
    match path.rfind(['/', '\\']) {
        Some(0) => "/".to_owned(),
        Some(end) => path[..end].to_owned(),
        None => ".".to_owned(),
    }
}

fn warn(text: &str) {
    let _ = writeln!(std::io::stderr(), "[WARNING] {text}");
}

fn warn_unknown_keys(config: &ResolvedConfig) {
    for warning in &config.unknown_key_warnings {
        warn(warning);
    }
}

/// Removes the keys that run programs or read and write files from a
/// project file that the user did not trust, and writes a warning for each
/// key. `from` stays without its `+x_include` change.
pub fn restrict(mut config: ResolvedConfig) -> ResolvedConfig {
    let name = config
        .config_path
        .as_deref()
        .and_then(|path| path.rsplit(['/', '\\']).next())
        .unwrap_or("weavon.yaml")
        .to_owned();
    for key in config.unsafe_keys_present() {
        warn(&format!(
            "{name}: '{key}' needs --trust-config and was skipped"
        ));
    }
    config.filters.clear();
    config.lua_filters.clear();
    config.output_file = None;
    config.output_dir = None;
    config.reference_doc = None;
    config.csl = None;
    config.bibliography.clear();
    config.from = config.from.as_deref().map(strip_include);
    for key in UNSAFE_KEYS {
        config.origins.remove(*key);
    }
    config
}

/// Returns why a found project file is not safe to read. The reasons are a
/// file or a folder that each user can write, and a file of another user.
#[cfg(unix)]
fn unsafe_location(path: &str) -> Option<&'static str> {
    use std::os::unix::fs::MetadataExt;
    let file = std::fs::metadata(path).ok()?;
    if file.mode() & 0o002 != 0 {
        return Some("each user can write the file");
    }
    let parent = std::path::Path::new(path)
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or(std::path::Path::new("."));
    if std::fs::metadata(parent).is_ok_and(|dir| dir.mode() & 0o002 != 0) {
        return Some("each user can write its folder");
    }
    if effective_uid().is_some_and(|uid| uid != file.uid()) {
        return Some("another user owns the file");
    }
    None
}

#[cfg(not(unix))]
fn unsafe_location(_path: &str) -> Option<&'static str> {
    None
}

/// Returns the user ID of the program, which owns each new temporary file.
/// The standard library has no safe call for it.
#[cfg(unix)]
fn effective_uid() -> Option<u32> {
    use std::os::unix::fs::MetadataExt;
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |time| time.subsec_nanos());
    let path = std::env::temp_dir().join(format!(".weavon-uid-{}-{nanos}", std::process::id()));
    let file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)
        .ok()?;
    let uid = file.metadata().ok().map(|metadata| metadata.uid());
    drop(file);
    let _ = std::fs::remove_file(&path);
    uid
}

/// Applies the values of a project file to the settings.
pub fn apply(config: &ResolvedConfig, settings: &mut Settings) {
    let set = |target: &mut Option<String>, value: &Option<String>| {
        if value.is_some() {
            target.clone_from(value);
        }
    };
    set(&mut settings.from, &config.from);
    set(&mut settings.to, &config.to);
    set(&mut settings.output_file, &config.output_file);
    set(&mut settings.csl, &config.csl);
    set(&mut settings.reference_doc, &config.reference_doc);
    if let Some(standalone) = config.standalone {
        settings.standalone = standalone;
    }
    if let Some(columns) = config.columns {
        settings.columns = i64::try_from(columns).unwrap_or(i64::MAX);
    }
    if let Some(wrap) = config.wrap.as_deref().and_then(parse_wrap) {
        settings.wrap = wrap;
    }
    settings
        .bibliography
        .extend(config.bibliography.iter().cloned());
    settings
        .filters
        .extend(config.filters.iter().map(|path| filter_for(path)));
    settings
        .filters
        .extend(config.lua_filters.iter().cloned().map(Filter::Lua));
    for (key, value) in &config.metadata {
        settings
            .metadata
            .push((key.clone(), metadata_value(Some(value))));
    }
    for (key, value) in &config.variables {
        settings
            .variables
            .push((key.clone(), VarValue::Text(value.clone())));
    }
    let native = &mut settings.native;
    native.clean |= config.clean.unwrap_or(false);
    native.main_content |= config.main_content.unwrap_or(false);
    native.keep_going |= config.keep_going.unwrap_or(false);
    native.emit_llms_txt |= config.emit_llms_txt.unwrap_or(false);
    set(&mut native.base_url, &config.base_url);
    set(&mut native.output_dir, &config.output_dir);
    if let Some(jobs) = config.jobs.filter(|jobs| *jobs > 0) {
        native.jobs = Some(jobs);
    }
    if let Some(format) = config
        .diagnostics
        .as_deref()
        .and_then(DiagnosticFormat::parse)
    {
        native.diagnostics = Some(format);
    }
}

fn parse_wrap(value: &str) -> Option<WrapOption> {
    match value {
        "auto" => Some(WrapOption::WrapAuto),
        "none" => Some(WrapOption::WrapNone),
        "preserve" => Some(WrapOption::WrapPreserve),
        _ => None,
    }
}

/// Returns the text of `--print-config`: the project settings with the
/// values of the command line and the origin of each value.
pub fn print(config: Option<ResolvedConfig>, parsed: &Parsed, settings: &Settings) -> String {
    let mut config = config.unwrap_or_default();
    let typed: Vec<Opt> = parsed.actions.iter().map(|action| action.opt).collect();
    let native: BTreeSet<&str> = parsed.native.iter().map(|action| action.name).collect();
    let mut cli = |key: &str| {
        config.origins.insert(key.to_owned(), ConfigOrigin::Cli);
    };
    let mut changed = Vec::new();
    let pandoc_keys = [
        (Opt::From, "from"),
        (Opt::To, "to"),
        (Opt::Output, "output-file"),
        (Opt::Standalone, "standalone"),
        (Opt::Columns, "columns"),
        (Opt::Wrap, "wrap"),
        (Opt::Csl, "csl"),
        (Opt::ReferenceDoc, "reference-doc"),
    ];
    for (opt, key) in pandoc_keys {
        if typed.contains(&opt) {
            changed.push(key);
        }
    }
    for key in [
        "clean",
        "main-content",
        "base-url",
        "diagnostics",
        "output-dir",
        "jobs",
        "keep-going",
        "emit-llms-txt",
    ] {
        if native.contains(key) {
            changed.push(key);
        }
    }
    for key in &changed {
        cli(key);
    }
    let native = &settings.native;
    config.from.clone_from(&settings.from);
    config.to.clone_from(&settings.to);
    config.output_file.clone_from(&settings.output_file);
    config.csl.clone_from(&settings.csl);
    config.reference_doc.clone_from(&settings.reference_doc);
    config.base_url.clone_from(&native.base_url);
    config.output_dir.clone_from(&native.output_dir);
    if changed.contains(&"standalone") || config.standalone.is_some() {
        config.standalone = Some(settings.standalone);
    }
    if changed.contains(&"columns") {
        config.columns = usize::try_from(settings.columns).ok();
    }
    if changed.contains(&"wrap") {
        config.wrap = Some(
            match settings.wrap {
                WrapOption::WrapAuto => "auto",
                WrapOption::WrapNone => "none",
                WrapOption::WrapPreserve => "preserve",
            }
            .to_owned(),
        );
    }
    let flag = |value: bool, old: Option<bool>| (value || old.is_some()).then_some(value);
    config.clean = flag(native.clean, config.clean);
    config.main_content = flag(native.main_content, config.main_content);
    config.keep_going = flag(native.keep_going, config.keep_going);
    config.emit_llms_txt = flag(native.emit_llms_txt, config.emit_llms_txt);
    config.jobs = native.jobs;
    config.diagnostics = native.diagnostics.map(|format| {
        match format {
            DiagnosticFormat::Human => "human",
            DiagnosticFormat::Json => "json",
            DiagnosticFormat::Sarif => "sarif",
        }
        .to_owned()
    });
    config.compat = Some(native.mode.as_str().to_owned());
    config
        .origins
        .insert("compat".to_owned(), ConfigOrigin::Cli);
    format_resolved_config(&config)
}

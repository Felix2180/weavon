//! `weavon.yaml` on the command line (ADR 34 item 5).
//!
//! The settings of the project file go first, the settings of a profile
//! replace them, and the command line replaces both. Compat mode never
//! reads a project file, and `--sandbox` turns it off.
//!
//! A found file is not trusted: it cannot set the keys that run programs
//! or read and write files ([`weavon::config::UNSAFE_KEYS`]). `--config
//! PATH` and `--trust-config` trust the file.

use std::io::Write;

use weavon::config::{
    ConfigOrigin, EMBEDDED_PDF_ENGINE, RAW_TEMPLATE_KEYS, ResolvedConfig, UNSAFE_KEYS,
    discover_config_path, format_resolved_config, load_project_config, strip_charts, strip_include,
};
use weavon::{DiagnosticFormat, Host, Result, WrapOption};
use weavon_yaml::{Kind, Limits, Node, Value};

use crate::cli::{filter_for, metadata_value};
use crate::node::NodeExt;
use crate::opts::{Opt, Parsed};
use crate::settings::{Filter, Settings, VarValue};

use super::NativeSettings;

const EXTRA_NATIVE_KEYS: &[&str] = &[
    "docx-live-fields",
    "pdf-preset",
    "pdf-standard",
    "pdf-fallback",
];

const MAX_CONFIG_BYTES: usize = 4 << 20;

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
/// A project file that cannot be read gives [`weavon::Error::Option`]. So does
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
        let mut config = load_project_config(path, native.profile.as_deref(), host)?;
        load_extra_native_keys(&mut config, path, native.profile.as_deref(), host)?;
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
            return Err(crate::opt_err_fmt(format_args!(
                "--profile {profile} needs a weavon.yaml file, and none was found from '{start}' up to the folder with .git."
            )));
        }
        return Ok(None);
    };
    let mut config = load_project_config(&path, native.profile.as_deref(), host)?;
    load_extra_native_keys(&mut config, &path, native.profile.as_deref(), host)?;
    warn_unknown_keys(&config);
    Ok(Some((config, native.trust_config)))
}

fn load_extra_native_keys(
    config: &mut ResolvedConfig,
    path: &str,
    profile: Option<&str>,
    host: &mut dyn Host,
) -> Result<()> {
    config.unknown_key_warnings.retain(|warning| {
        !EXTRA_NATIVE_KEYS.iter().any(|key| {
            warning.contains(&weavon_data::concat3("unknown key `", key, "`"))
                || warning.contains(&weavon_data::concat3("unknown key '", key, "'"))
        })
    });
    let Ok(bytes) = host.read_file_limited(path, MAX_CONFIG_BYTES) else {
        return Ok(());
    };
    let Ok(text) = std::str::from_utf8(&bytes) else {
        return Ok(());
    };
    let Ok(root) = weavon_yaml::parse_single(text, Limits::default()) else {
        return Ok(());
    };
    let Kind::Mapping(entries) = &root.kind else {
        return Ok(());
    };
    let file_origin = ConfigOrigin::ProjectFile(path.to_owned());
    let mut profile_body: Option<&Node> = None;
    for (key_node, value) in entries {
        let key = key_node.as_str().unwrap_or_default();
        if key == "profiles" {
            if let Some(target_profile) = profile
                && let Kind::Mapping(items) = &value.kind
            {
                for (name, body) in items {
                    if name.as_str() == Some(target_profile) {
                        profile_body = Some(body);
                    }
                }
            }
            continue;
        }
        apply_extra_native_key(config, path, key, value, &file_origin)?;
    }
    if let (Some(profile_name), Some(body)) = (profile, profile_body)
        && let Kind::Mapping(items) = &body.kind
    {
        let origin = ConfigOrigin::Profile {
            file: path.to_owned(),
            name: profile_name.to_owned(),
        };
        for (key_node, value) in items {
            let key = key_node.as_str().unwrap_or_default();
            apply_extra_native_key(config, path, key, value, &origin)?;
        }
    }
    Ok(())
}

fn apply_extra_native_key(
    config: &mut ResolvedConfig,
    path: &str,
    key: &str,
    value: &Node,
    origin: &ConfigOrigin,
) -> Result<()> {
    match key {
        "docx-live-fields" => {
            let flag = value.as_bool().ok_or_else(|| {
                crate::opt_err_fmt(format_args!("{path}: '{key}' must be true or false"))
            })?;
            config.metadata.insert(
                key.to_owned(),
                if flag { "true" } else { "false" }.to_owned(),
            );
            config
                .origins
                .insert(weavon_data::concat2("metadata.", key), origin.clone());
        }
        "pdf-preset" => {
            let raw = yaml_string_value(path, key, value)?;
            let normalized = super::parse_pdf_preset(&raw)?;
            config.metadata.insert(key.to_owned(), normalized);
            config
                .origins
                .insert(weavon_data::concat2("metadata.", key), origin.clone());
        }
        "pdf-standard" => {
            let raw = match value.resolve() {
                Value::Sequence(items) => {
                    let mut parts = Vec::with_capacity(items.len());
                    for item in items {
                        parts.push(yaml_string_value(path, key, item)?);
                    }
                    parts.join(",")
                }
                _ => yaml_string_value(path, key, value)?,
            };
            let normalized = super::parse_pdf_standard(&raw)?;
            config.metadata.insert(key.to_owned(), normalized);
            config
                .origins
                .insert(weavon_data::concat2("metadata.", key), origin.clone());
        }
        "pdf-fallback" => {
            let raw = yaml_string_value(path, key, value)?;
            let normalized = super::parse_pdf_fallback(&raw)?;
            config.metadata.insert(key.to_owned(), normalized);
            config
                .origins
                .insert(weavon_data::concat2("metadata.", key), origin.clone());
        }
        _ => {}
    }
    Ok(())
}

fn yaml_string_value(path: &str, key: &str, value: &Node) -> Result<String> {
    match value.resolve() {
        Value::String(text) => Ok(text.to_owned()),
        _ => Err(crate::opt_err_fmt(format_args!(
            "{path}: '{key}' must be a string"
        ))),
    }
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
/// key. `from` stays without its `+x_include` change. The keys of
/// [`RAW_TEMPLATE_KEYS`] in `variables` put raw text in the output, so
/// they go too. Only `pdf-engine: embedded` stays, because that
/// engine runs no program.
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
    config.include_in_header.clear();
    config.syntax_definitions.clear();
    if config
        .pdf_engine
        .as_deref()
        .is_some_and(|engine| engine != EMBEDDED_PDF_ENGINE)
    {
        config.pdf_engine = None;
        config.origins.remove("pdf-engine");
    }
    for key in RAW_TEMPLATE_KEYS {
        if config.variables.remove(*key).is_some() {
            config
                .origins
                .remove(&weavon_data::concat2("variables.", key));
        }
    }
    if config.variables.remove("pdf-max-pages").is_some() {
        warn(&format!(
            "{name}: 'pdf-max-pages' needs --trust-config and was skipped"
        ));
        config.origins.remove("variables.pdf-max-pages");
    }
    config.from = config
        .from
        .as_deref()
        .map(strip_include)
        .as_deref()
        .map(strip_charts);
    for key in UNSAFE_KEYS {
        config.origins.remove(*key);
    }
    if config
        .metadata
        .get("pdf-fallback")
        .is_some_and(|value| value.eq_ignore_ascii_case("fragment"))
    {
        warn(&format!(
            "{name}: 'pdf-fallback' needs --trust-config and was skipped"
        ));
        config.metadata.remove("pdf-fallback");
        config.origins.remove("metadata.pdf-fallback");
    }
    config
}

/// Returns why a found project file is not safe to read. The reasons are a
/// file or a folder that each user can write, a file of another user, or
/// metadata that cannot be verified.
#[cfg(unix)]
fn unsafe_location(path: &str) -> Option<&'static str> {
    use std::os::unix::fs::MetadataExt;
    let Ok(file) = std::fs::metadata(path) else {
        return Some("its permissions cannot be verified");
    };
    if file.mode() & 0o002 != 0 {
        return Some("each user can write the file");
    }
    let parent = std::path::Path::new(path)
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or(std::path::Path::new("."));
    let Ok(dir) = std::fs::metadata(parent) else {
        return Some("its folder permissions cannot be verified");
    };
    if dir.mode() & 0o002 != 0 {
        return Some("each user can write its folder");
    }
    if nix::unistd::geteuid().as_raw() != file.uid() {
        return Some("another user owns the file");
    }
    None
}

#[cfg(not(unix))]
fn unsafe_location(_path: &str) -> Option<&'static str> {
    None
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
    if let Some(toc) = config.toc {
        settings.toc = toc;
    }
    if let Some(number_sections) = config.number_sections {
        settings.number_sections = number_sections;
    }
    set(&mut settings.pdf_engine, &config.pdf_engine);
    settings
        .include_in_header
        .extend(config.include_in_header.iter().cloned());
    settings
        .syntax_definitions
        .extend(config.syntax_definitions.iter().cloned());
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
    native.optimize_assets |= config.optimize_assets.unwrap_or(false);
    if let Some(max_w) = config.max_image_width {
        native.max_image_width = Some(max_w);
    }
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
    if let Some(api) = config
        .filter_api
        .as_deref()
        .and_then(super::FilterApiVersion::parse)
    {
        native.filter_api = Some(api);
    }
    if let Some(flag) = config.metadata.get("docx-live-fields")
        && flag.trim().eq_ignore_ascii_case("true")
    {
        native.docx_live_fields = true;
    }
    if let Some(raw) = config.metadata.get("pdf-preset")
        && let Ok(preset) = super::parse_pdf_preset(raw)
    {
        native.pdf_preset = Some(preset);
    }
    if let Some(raw) = config.metadata.get("pdf-standard")
        && let Ok(standard) = super::parse_pdf_standard(raw)
    {
        native.pdf_standard = Some(standard);
    }
    if let Some(raw) = config.metadata.get("pdf-fallback")
        && let Ok(fallback) = super::parse_pdf_fallback(raw)
    {
        native.pdf_fallback = Some(fallback);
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
    let native: Vec<&str> = parsed.native.iter().map(|action| action.name).collect();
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
        (Opt::Toc, "toc"),
        (Opt::NumberSections, "number-sections"),
        (Opt::PdfEngine, "pdf-engine"),
        (Opt::IncludeInHeader, "include-in-header"),
        (Opt::SyntaxDefinition, "syntax-definitions"),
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
        "filter-api",
        "output-dir",
        "jobs",
        "keep-going",
        "emit-llms-txt",
        "optimize-assets",
        "max-image-width",
    ] {
        if native.contains(&key) {
            changed.push(key);
        }
    }
    for key in &changed {
        cli(key);
    }
    let native_opts = native;
    let native = &settings.native;
    if native_opts.contains(&"docx-live-fields") {
        config
            .metadata
            .insert("docx-live-fields".to_owned(), "true".to_owned());
        config
            .origins
            .insert("metadata.docx-live-fields".to_owned(), ConfigOrigin::Cli);
    }
    if native_opts.contains(&"pdf-preset")
        && let Some(preset) = &native.pdf_preset
    {
        config
            .metadata
            .insert("pdf-preset".to_owned(), preset.clone());
        config
            .origins
            .insert("metadata.pdf-preset".to_owned(), ConfigOrigin::Cli);
    }
    if native_opts.contains(&"pdf-standard")
        && let Some(standard) = &native.pdf_standard
    {
        config
            .metadata
            .insert("pdf-standard".to_owned(), standard.clone());
        config
            .origins
            .insert("metadata.pdf-standard".to_owned(), ConfigOrigin::Cli);
    }
    if native_opts.contains(&"pdf-fallback")
        && let Some(fallback) = &native.pdf_fallback
    {
        config
            .metadata
            .insert("pdf-fallback".to_owned(), fallback.clone());
        config
            .origins
            .insert("metadata.pdf-fallback".to_owned(), ConfigOrigin::Cli);
    }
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
    if changed.contains(&"toc") || config.toc.is_some() {
        config.toc = Some(settings.toc);
    }
    if changed.contains(&"number-sections") || config.number_sections.is_some() {
        config.number_sections = Some(settings.number_sections);
    }
    config.pdf_engine.clone_from(&settings.pdf_engine);
    config
        .include_in_header
        .clone_from(&settings.include_in_header);
    config.syntax_definitions = settings.syntax_definitions.iter().cloned().collect();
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
    config.optimize_assets = flag(native.optimize_assets, config.optimize_assets);
    config.max_image_width = native.max_image_width;
    config.jobs = native.jobs;
    config.diagnostics = native.diagnostics.map(|format| {
        match format {
            DiagnosticFormat::Human => "human",
            DiagnosticFormat::Json => "json",
            DiagnosticFormat::Sarif => "sarif",
        }
        .to_owned()
    });
    config.filter_api = native.filter_api.map(|api| api.as_str().to_owned());
    config.compat = Some(native.mode.as_str().to_owned());
    config.origins.insert(
        "compat".to_owned(),
        if native.compat_explicit {
            ConfigOrigin::Cli
        } else {
            ConfigOrigin::BuiltIn
        },
    );
    shorten_config_paths(&mut config);
    format_resolved_config(&config)
}

/// Shortens config file paths in `config` relative to the current working
/// directory when they reside inside it, keeping `--print-config` readable.
fn shorten_config_paths(config: &mut ResolvedConfig) {
    let cwd = std::env::current_dir().ok();
    let canonical_cwd = cwd.as_deref().and_then(|d| std::fs::canonicalize(d).ok());
    let shorten = |raw: &str| -> String {
        let path = std::path::Path::new(raw);
        for base in [cwd.as_deref(), canonical_cwd.as_deref()]
            .into_iter()
            .flatten()
        {
            if let Ok(rel) = path.strip_prefix(base) {
                let s = rel.to_string_lossy();
                if !s.is_empty() {
                    return s.into_owned();
                }
            }
        }
        raw.to_owned()
    };
    if let Some(path) = &mut config.config_path {
        *path = shorten(path);
    }
    for origin in config.origins.values_mut() {
        match origin {
            ConfigOrigin::ProjectFile(file) => *file = shorten(file),
            ConfigOrigin::Profile { file, .. } => *file = shorten(file),
            ConfigOrigin::BuiltIn | ConfigOrigin::Cli => {}
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt as _;

    #[test]
    fn unsafe_location_uses_geteuid_and_fails_closed_on_metadata_error() {
        let base = std::env::temp_dir().join(format!("weavon-cfg-uid-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();
        std::fs::set_permissions(&base, std::fs::Permissions::from_mode(0o755)).unwrap();

        // Missing file fails closed rather than returning None.
        let missing = base.join("missing.yaml");
        assert!(
            unsafe_location(&missing.to_string_lossy()).is_some(),
            "unverifiable metadata must fail closed"
        );

        // User-owned 0o644 file in 0o755 folder is accepted.
        let safe = base.join("weavon.yaml");
        std::fs::write(&safe, "to: html\n").unwrap();
        std::fs::set_permissions(&safe, std::fs::Permissions::from_mode(0o644)).unwrap();
        assert_eq!(unsafe_location(&safe.to_string_lossy()), None);

        // World-writable file is rejected.
        std::fs::set_permissions(&safe, std::fs::Permissions::from_mode(0o666)).unwrap();
        assert!(unsafe_location(&safe.to_string_lossy()).is_some());

        let _ = std::fs::remove_dir_all(&base);
    }
}

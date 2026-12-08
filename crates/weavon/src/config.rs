//! Project settings in `weavon.yaml` (ADR 34 item 5).
//!
//! Native mode finds `weavon.yaml` (or `.weavon.yaml`) in the input folder
//! or in a parent folder, up to the folder that holds `.git` or the home
//! folder. A relative path in the file starts at the folder of the file.
//! The keys of [`UNSAFE_KEYS`] run programs or read and write files, so the
//! command line applies them only from a trusted file. The file uses
//! the keys of a Pandoc defaults file and some native keys. A `profiles`
//! map holds named sets of settings, which `--profile NAME` selects:
//!
//! ```yaml
//! from: markdown
//! to: html
//! metadata:
//!   lang: en
//! profiles:
//!   pdf:
//!     to: pdf
//!     output-file: book.pdf
//! ```
//!
//! [`format_resolved_config`] writes the settings with the origin of each
//! value, for `--print-config`.

use std::collections::BTreeMap;

use weavon_core::{Error, Host, PathKind, did_you_mean};

use crate::{BoxError, WeavonResult as Result};
use weavon_yaml::{Kind, Node, Value};

use crate::util::{is_absolute_path, join_path, parent_dir};

/// The file names of a project file, in search order.
pub const CONFIG_FILE_NAMES: &[&str] = &["weavon.yaml", ".weavon.yaml"];

/// The largest size of a project file, in bytes.
const MAX_CONFIG_BYTES: usize = 4 << 20;

/// The keys that run a program, read a file or write a file. The command
/// line applies them only from a trusted project file (`--config PATH` or
/// `--trust-config`), see [`ResolvedConfig::unsafe_keys_present`].
pub const UNSAFE_KEYS: &[&str] = &[
    "filters",
    "lua-filters",
    "output-file",
    "output-dir",
    "reference-doc",
    "csl",
    "bibliography",
    "template",
    "css",
    "include-in-header",
    "syntax-definitions",
];

/// The template variables that put raw text in the output, for example a
/// `<script>` element in the HTML head. The command line applies them from
/// `variables` only from a trusted project file. A `metadata` value is
/// text, which the writer escapes, so it stays.
pub const RAW_TEMPLATE_KEYS: &[&str] = &["header-includes", "include-before", "include-after"];

/// The `variables.NAME` key of each name of [`RAW_TEMPLATE_KEYS`].
const RAW_VARIABLE_KEYS: &[&str] = &[
    "variables.header-includes",
    "variables.include-before",
    "variables.include-after",
];

/// The PDF engine that runs no program. A project file that is not trusted
/// can select only this engine.
pub const EMBEDDED_PDF_ENGINE: &str = "embedded";

/// The top-level keys of a project file for the "did you mean?" warning.
/// The list has the native keys and the keys of a Pandoc defaults file.
const KNOWN_KEYS: &str = "from reader to writer standalone output-file output-dir title author chapters targets search pdf-preset pdf-standard pdf-fallback docx-live-fields columns wrap clean main-content base-url diagnostics filter-api jobs keep-going emit-llms-txt optimize-assets optimize_assets max-image-width max_image_width csl reference-doc bibliography filters lua-filters metadata variables profiles input-file input-files template toc table-of-contents toc-depth number-sections number-offset citeproc cite-method data-dir metadata-file metadata-files file-scope sandbox shift-heading-level-by indented-code-classes default-image-extension preserve-tabs tab-stop track-changes extract-media resource-path abbreviations include-in-header include-before-body include-after-body highlight-style syntax-highlighting syntax-definition syntax-definitions syntax_definitions html-math-method top-level-division eol dpi ascii self-contained embed-resources pdf-engine pdf-engine-opts verbosity log-file fail-if-warnings reference-links reference-location markdown-headings list-tables epub-cover-image epub-metadata epub-fonts epub-chapter-level epub-subdirectory ipynb-output request-headers no-check-certificate strip-comments split-level chunk-template email-obfuscation identifier-prefix title-prefix section-divs html-q-tags css incremental slide-level";

/// The source of one setting.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConfigOrigin {
    /// The built-in default.
    BuiltIn,
    /// The top level of a project file.
    ProjectFile(String),
    /// A profile of a project file.
    Profile {
        /// The project file.
        file: String,
        /// The profile name.
        name: String,
    },
    /// The command line.
    Cli,
}

impl std::fmt::Display for ConfigOrigin {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ConfigOrigin::BuiltIn => f.write_str("default"),
            ConfigOrigin::ProjectFile(file) => f.write_str(file),
            ConfigOrigin::Profile { file, name } => write!(f, "profile {name} in {file}"),
            ConfigOrigin::Cli => f.write_str("command line"),
        }
    }
}

/// Settings for one output target of a multi-target project (`targets` in `weavon.yaml`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TargetConfig {
    /// The output format name (for example `pdf`, `epub`, `docx`, or `html`).
    pub format: String,
    /// Optional explicit output file name relative to `output-dir`.
    pub output_file: Option<String>,
    /// Embedded PDF layout preset (`article`, `report`, `book`, `letter`, `resume`, `slides`).
    pub preset: Option<String>,
    /// Embedded PDF archival/accessibility standards (for example `a-2u,ua-1` or `none`).
    pub standard: Option<String>,
    /// Style sheet paths or inline CSS for this target.
    pub css: Vec<String>,
    /// Enables or disables the static HTML search index (`search.json`) for this target.
    pub search: Option<bool>,
    /// Optional custom template path for this target.
    pub template: Option<String>,
    /// Optional reference document path (for DOCX/ODT/PPTX).
    pub reference_doc: Option<String>,
    /// Optional table of contents toggle for this target.
    pub toc: Option<bool>,
    /// Optional section numbering toggle for this target.
    pub number_sections: Option<bool>,
    /// Custom KDE XML syntax definition files for this target (`syntax-definitions`).
    pub syntax_definitions: Vec<String>,
}

/// The effective settings of a project file and a profile.
///
/// A field that is `None` or empty has no value in the file. The command
/// line can set each field later and record [`ConfigOrigin::Cli`] in
/// `origins`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ResolvedConfig {
    /// The input format (`from` or `reader`).
    pub from: Option<String>,
    /// The output format (`to` or `writer`).
    pub to: Option<String>,
    /// Standalone output (`standalone`).
    pub standalone: Option<bool>,
    /// The output file (`output-file`).
    pub output_file: Option<String>,
    /// The output folder of a batch (`output-dir`).
    pub output_dir: Option<String>,
    /// The book or document title (`title`).
    pub title: Option<String>,
    /// The book or document authors (`author`, a string or list of strings).
    pub author: Vec<String>,
    /// Ordered chapter source files of a multi-chapter book or project (`chapters`).
    pub chapters: Vec<String>,
    /// Output targets of a multi-target project (`targets`), in declaration order.
    pub targets: Vec<TargetConfig>,
    /// Enables the static HTML book search index (`search`).
    pub search: Option<bool>,
    /// Enables citation processing (`citeproc`).
    pub citeproc: Option<bool>,
    /// Enables table of contents (`toc` or `table-of-contents`).
    pub toc: Option<bool>,
    /// Enables numbered sections (`number-sections`).
    pub number_sections: Option<bool>,
    /// The PDF engine (`pdf-engine`).
    pub pdf_engine: Option<String>,
    /// The files to put in the document head (`include-in-header`).
    pub include_in_header: Vec<String>,
    /// Project-level style sheets (`css`).
    pub css: Vec<String>,
    /// Project-level custom template (`template`).
    pub template: Option<String>,
    /// Custom KDE XML syntax definition files (`syntax-definitions` / `syntax_definitions`).
    pub syntax_definitions: Vec<String>,
    /// The line width (`columns`).
    pub columns: Option<usize>,
    /// The line wrapping: `auto`, `none` or `preserve` (`wrap`).
    pub wrap: Option<String>,
    /// Clean Markdown output (`clean`).
    pub clean: Option<bool>,
    /// Main content extraction for HTML input (`main-content`).
    pub main_content: Option<bool>,
    /// The base URL for relative links (`base-url`).
    pub base_url: Option<String>,
    /// The diagnostics form: `human`, `json` or `sarif` (`diagnostics`).
    pub diagnostics: Option<String>,
    /// The JSON filter API version: `1.22` or `1.23` (`filter-api`).
    pub filter_api: Option<String>,
    /// The conversion mode: `native` or `pandoc-<!-- fact:pandoc_version_num -->3.14<!-- /fact -->` (`compat`).
    pub compat: Option<String>,
    /// The number of batch workers (`jobs`).
    pub jobs: Option<usize>,
    /// A batch continues after a failed file (`keep-going`).
    pub keep_going: Option<bool>,
    /// A batch writes `llms.txt` (`emit-llms-txt`).
    pub emit_llms_txt: Option<bool>,
    /// Enables opt-in asset optimization in `weavon build` (`optimize-assets` / `optimize_assets`).
    pub optimize_assets: Option<bool>,
    /// Maximum pixel width for downscaling raster images during asset optimization
    /// (`max-image-width` / `max_image_width`, default `1600`).
    pub max_image_width: Option<u32>,
    /// The CSL style (`csl`).
    pub csl: Option<String>,
    /// The reference document (`reference-doc`).
    pub reference_doc: Option<String>,
    /// The bibliography files (`bibliography`).
    pub bibliography: Vec<String>,
    /// The JSON filters (`filters` entries that are not Lua).
    pub filters: Vec<String>,
    /// The Lua filters (`filters` entries that end with `.lua`, and
    /// `lua-filters`).
    pub lua_filters: Vec<String>,
    /// The metadata values (`metadata`).
    pub metadata: BTreeMap<String, String>,
    /// The template variables (`variables`).
    pub variables: BTreeMap<String, String>,
    /// The origin of each setting, by key. A map entry has the key
    /// `metadata.NAME` or `variables.NAME`.
    pub origins: BTreeMap<String, ConfigOrigin>,
    /// The project file.
    pub config_path: Option<String>,
    /// The profile names of the project file, in name order.
    pub available_profiles: Vec<String>,
    /// A warning for each unknown key, with a "did you mean?" hint when a
    /// known key is near.
    pub unknown_key_warnings: Vec<String>,
}

impl ResolvedConfig {
    /// Returns `true` when the project file declares multi-chapter or
    /// multi-target build settings (`chapters` or `targets`).
    pub fn is_multi_target(&self) -> bool {
        !self.chapters.is_empty() || !self.targets.is_empty()
    }

    /// Returns each key with a value that the command line applies only
    /// from a trusted file. These are the keys of [`UNSAFE_KEYS`], and
    /// `from (x_include)` when `from` turns on the `x_include` extension.
    pub fn unsafe_keys_present(&self) -> Vec<&'static str> {
        let mut keys = Vec::new();
        let has_filters = !self.filters.is_empty()
            || (!self.lua_filters.is_empty() && self.origins.contains_key("filters"));
        let has_lua_filters = !self.lua_filters.is_empty()
            && (self.origins.contains_key("lua-filters") || !self.origins.contains_key("filters"));
        let present = [
            ("filters", has_filters),
            ("lua-filters", has_lua_filters),
            (
                "output-file",
                self.output_file.is_some()
                    || self
                        .targets
                        .iter()
                        .any(|target| target.output_file.is_some()),
            ),
            ("output-dir", self.output_dir.is_some()),
            (
                "reference-doc",
                self.reference_doc.is_some()
                    || self
                        .targets
                        .iter()
                        .any(|target| target.reference_doc.is_some()),
            ),
            ("csl", self.csl.is_some()),
            ("bibliography", !self.bibliography.is_empty()),
            (
                "template",
                self.template.is_some()
                    || self.targets.iter().any(|target| target.template.is_some()),
            ),
            (
                "css",
                !self.css.is_empty() || self.targets.iter().any(|target| !target.css.is_empty()),
            ),
            ("include-in-header", !self.include_in_header.is_empty()),
            (
                "syntax-definitions",
                !self.syntax_definitions.is_empty()
                    || self
                        .targets
                        .iter()
                        .any(|target| !target.syntax_definitions.is_empty()),
            ),
            (
                "pdf-engine",
                self.pdf_engine
                    .as_deref()
                    .is_some_and(|engine| engine != EMBEDDED_PDF_ENGINE),
            ),
            (
                "from (x_include)",
                self.from.as_deref().is_some_and(enables_include),
            ),
            (
                "from (x_charts)",
                self.from.as_deref().is_some_and(enables_charts),
            ),
        ];
        for (key, is_present) in present {
            if is_present {
                keys.push(key);
            }
        }
        for (name, key) in RAW_TEMPLATE_KEYS.iter().zip(RAW_VARIABLE_KEYS) {
            if self.variables.contains_key(*name) {
                keys.push(*key);
            }
        }
        keys
    }

    /// Removes untrusted book/target file and style settings (`template`, `css`,
    /// and per-target `output-file`, `css`, `template`, `reference-doc`).
    pub fn restrict_book_targets(&mut self) {
        self.template = None;
        self.css.clear();
        self.syntax_definitions.clear();
        let mut origins = BTreeMap::new();
        for (k, v) in std::mem::take(&mut self.origins) {
            if k != "template" && k != "css" && k != "syntax-definitions" {
                origins.insert(k, v);
            }
        }
        self.origins = origins;
        for target in &mut self.targets {
            target.output_file = None;
            target.css.clear();
            target.template = None;
            target.reference_doc = None;
            target.syntax_definitions.clear();
        }
    }
}

/// Returns `true` when a format specification turns on `x_include`, for
/// example `markdown+x_include`. The last change of the extension wins.
pub fn enables_include(spec: &str) -> bool {
    extension_changes(spec)
        .filter(|(_, name)| name.eq_ignore_ascii_case("x_include"))
        .last()
        .is_some_and(|(enable, _)| enable)
}

fn strip_ext(spec: &str, target: &str) -> String {
    let start = spec.find(['+', '-']).unwrap_or(spec.len());
    let mut out = spec.get(..start).unwrap_or(spec).to_owned();
    for (enable, name) in extension_changes(spec) {
        if !(enable && name.eq_ignore_ascii_case(target)) {
            out.push(if enable { '+' } else { '-' });
            out.push_str(name);
        }
    }
    out
}

/// Removes each `+x_include` change from a format specification, for
/// example `markdown+x_include+smart` gives `markdown+smart`.
pub fn strip_include(spec: &str) -> String {
    strip_ext(spec, "x_include")
}

/// Returns `true` when a format specification turns on `x_charts`, for
/// example `markdown+x_charts`. The last change of the extension wins.
pub fn enables_charts(spec: &str) -> bool {
    extension_changes(spec)
        .filter(|(_, name)| name.eq_ignore_ascii_case("x_charts"))
        .last()
        .is_some_and(|(enable, _)| enable)
}

/// Removes each `+x_charts` change from a format specification, for
/// example `markdown+x_charts+smart` gives `markdown+smart`.
pub fn strip_charts(spec: &str) -> String {
    strip_ext(spec, "x_charts")
}

/// Returns the extension changes of a format specification in order, with
/// `true` for `+NAME` and `false` for `-NAME`.
fn extension_changes(spec: &str) -> impl Iterator<Item = (bool, &str)> {
    let start = spec.find(['+', '-']).unwrap_or(spec.len());
    let mut rest = spec.get(start..).unwrap_or("");
    std::iter::from_fn(move || {
        let sign = rest.chars().next()?;
        let tail = rest.get(1..)?;
        let end = tail.find(['+', '-']).unwrap_or(tail.len());
        let (name, next) = tail.split_at_checked(end)?;
        rest = next;
        Some((sign == '+', name))
    })
}

/// Finds the project file for a folder.
///
/// The function checks `weavon.yaml` and then `.weavon.yaml` in
/// `start_dir` and in each parent folder. It stops after the folder that
/// holds `.git`, after the home folder (`HOME` or `USERPROFILE`), or at the
/// root. A relative `start_dir` starts at the working folder of the host
/// when the host knows it. Each check goes through [`Host::path_kind`], so
/// the sandbox applies. The caller checks the owner and the permissions of
/// the file that it gets.
pub fn discover_config_path(start_dir: &str, host: &mut dyn Host) -> Option<String> {
    let mut dir = if is_absolute_path(start_dir) {
        start_dir.to_owned()
    } else {
        match host.working_directory() {
            Ok(cwd) => join_path(&cwd, start_dir),
            Err(_) => join_path("", start_dir),
        }
    };
    let home = ["HOME", "USERPROFILE"]
        .into_iter()
        .filter_map(|name| host.environment_variable(name))
        .find(|value| !value.is_empty())
        .map(|value| join_path("", &value))
        .filter(|value| value != "/");
    loop {
        for name in CONFIG_FILE_NAMES {
            let path = join_path(&dir, name);
            if matches!(host.path_kind(&path, true), Ok(PathKind::File)) {
                return Some(path);
            }
        }
        let git = join_path(&dir, ".git");
        if matches!(
            host.path_kind(&git, false),
            Ok(PathKind::Directory | PathKind::File | PathKind::SymbolicLink)
        ) {
            return None;
        }
        if home.as_deref() == Some(join_path("", &dir).as_str()) {
            return None;
        }
        if matches!(dir.as_str(), "/" | "" | "." | "..") || dir.ends_with("/..") {
            return None;
        }
        let parent = match parent_dir(&dir) {
            parent if parent.is_empty() => ".".to_owned(),
            parent => parent,
        };
        if parent == dir {
            return None;
        }
        dir = parent;
    }
}

/// Reads a project file and applies a profile.
///
/// The settings of the profile replace the settings of the top level. Its
/// `metadata` and `variables` entries replace single entries.
///
/// # Errors
///
/// A file that cannot be read, a YAML error, a value of the wrong type, a
/// `compat` key and an unknown profile give [`Error::Option`]. An unknown
/// profile name gets a "did you mean?" hint. An unknown key gives a warning
/// in [`ResolvedConfig::unknown_key_warnings`].
///
/// A relative path of `filters`, `lua-filters`, `csl`, `reference-doc`,
/// `bibliography`, `include-in-header`, `output-file` and `output-dir`
/// starts at the folder of the project file. A JSON filter with no folder part (for example
/// `pandoc-crossref`) stays as it is, so the program search path finds it.
pub fn load_project_config(
    path: &str,
    profile: Option<&str>,
    host: &mut dyn Host,
) -> weavon_core::Result<ResolvedConfig> {
    let bytes = host
        .read_file_limited(path, MAX_CONFIG_BYTES)
        .map_err(|error| Error::Option(format!("{path}: {error}").into()))?;
    let text = String::from_utf8(bytes)
        .map_err(|_| Error::Option(format!("{path}: the file is not valid UTF-8").into()))?;
    let root = weavon_yaml::parse_single(&text, weavon_yaml::Limits::default())
        .map_err(|error| Error::Option(format!("{path}: {error}").into()))?;
    let mut config = ResolvedConfig {
        config_path: Some(path.to_owned()),
        ..ResolvedConfig::default()
    };
    let entries: &[(Node, Node)] = match &root.kind {
        Kind::Mapping(entries) => entries,
        Kind::Scalar { text, .. } if text.trim().is_empty() => &[],
        _ => {
            return Err(Error::Option(
                format!("{path}: the project file must be a YAML mapping").into(),
            ));
        }
    };
    let origin = ConfigOrigin::ProjectFile(path.to_owned());
    let mut profiles: Vec<(String, &Node)> = Vec::new();
    for (key, value) in entries {
        let key = key.scalar_text().unwrap_or_default();
        if key == "profiles" {
            let Kind::Mapping(items) = &value.kind else {
                return Err(type_error(path, "profiles", value, "a mapping").into());
            };
            for (name, body) in items {
                let name = name.scalar_text().unwrap_or_default().to_owned();
                match profiles.binary_search_by(|(k, _)| k.cmp(&name)) {
                    Ok(idx) => profiles[idx].1 = body,
                    Err(idx) => profiles.insert(idx, (name, body)),
                }
            }
            continue;
        }
        apply(&mut config, key, value, &origin, path)?;
    }
    config.available_profiles = profiles.iter().map(|(k, _)| k.clone()).collect();
    if let Some(name) = profile {
        let Some((_, body)) = profiles
            .binary_search_by(|(k, _)| k.as_str().cmp(name))
            .ok()
            .map(|idx| &profiles[idx])
        else {
            let mut message = format!("{path}: unknown profile '{name}'");
            if let Some(near) = did_you_mean(name, profiles.iter().map(|(k, _)| k.as_str())) {
                message.push_str(&format!(". Did you mean '{near}'?"));
            } else if !profiles.is_empty() {
                message.push_str(&format!(
                    ". The profiles are: {}",
                    config.available_profiles.join(", ")
                ));
            }
            return Err(Error::Option(message.into()));
        };
        let origin = ConfigOrigin::Profile {
            file: path.to_owned(),
            name: name.to_owned(),
        };
        match &body.kind {
            Kind::Mapping(items) => {
                for (key, value) in items {
                    apply(
                        &mut config,
                        key.scalar_text().unwrap_or_default(),
                        value,
                        &origin,
                        path,
                    )?;
                }
            }
            Kind::Scalar { text, .. } if text.trim().is_empty() => {}
            _ => {
                return Err(
                    type_error(path, &format!("profiles.{name}"), body, "a mapping").into(),
                );
            }
        }
    }
    resolve_paths(&mut config, &parent_dir(path));
    Ok(config)
}

/// Makes each relative path of the file start at the folder of the file.
fn resolve_paths(config: &mut ResolvedConfig, dir: &str) {
    let resolve = |value: &mut String| {
        if !value.is_empty() && value != "-" && !is_absolute_path(value) && !is_url(value) {
            *value = join_path(dir, value);
        }
    };
    let resolve_css = |value: &mut String| {
        if !value.contains('{') {
            resolve(value);
        }
    };
    for value in [
        &mut config.output_file,
        &mut config.output_dir,
        &mut config.csl,
        &mut config.reference_doc,
        &mut config.template,
    ]
    .into_iter()
    .flatten()
    {
        resolve(value);
    }
    config
        .bibliography
        .iter_mut()
        .chain(config.include_in_header.iter_mut())
        .chain(config.syntax_definitions.iter_mut())
        .chain(config.lua_filters.iter_mut())
        .chain(config.chapters.iter_mut())
        .for_each(resolve);
    config.css.iter_mut().for_each(resolve_css);
    for target in &mut config.targets {
        if let Some(tpl) = &mut target.template {
            resolve(tpl);
        }
        if let Some(ref_doc) = &mut target.reference_doc {
            resolve(ref_doc);
        }
        target.css.iter_mut().for_each(resolve_css);
        target.syntax_definitions.iter_mut().for_each(resolve);
    }
    config
        .filters
        .iter_mut()
        .filter(|filter| filter.contains(['/', '\\']))
        .for_each(resolve);
}

/// Returns `true` for a URL with a scheme, for example `https://x.test/a.csl`.
fn is_url(value: &str) -> bool {
    value.split_once("://").is_some_and(|(scheme, _)| {
        scheme.len() > 1
            && scheme
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
    })
}

#[cold]
#[inline(never)]
fn type_error(path: &str, key: &str, node: &Node, expected: &str) -> BoxError {
    BoxError(Box::new(Error::Option(
        format!(
            "{path}: line {}: `{key}` must be {expected}",
            node.mark.line
        )
        .into(),
    )))
}

fn text(path: &str, key: &str, node: &Node) -> Result<String> {
    node.scalar_text()
        .map(str::to_owned)
        .ok_or_else(|| type_error(path, key, node, "a text value"))
}

fn flag(path: &str, key: &str, node: &Node) -> Result<bool> {
    match node.value() {
        Ok(Value::Bool(value)) => Ok(value),
        _ => Err(type_error(path, key, node, "true or false")),
    }
}

fn count(path: &str, key: &str, node: &Node) -> Result<usize> {
    match node.value() {
        Ok(Value::Integer(value)) => {
            usize::try_from(value).map_err(|_| type_error(path, key, node, "a whole number"))
        }
        _ => Err(type_error(path, key, node, "a whole number")),
    }
}

/// Returns a text value or the items of a list of text values.
fn texts(path: &str, key: &str, node: &Node) -> Result<Vec<String>> {
    match &node.kind {
        Kind::Sequence(items) => {
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                out.push(text(path, key, item)?);
            }
            Ok(out)
        }
        Kind::Scalar { text: value, .. } if value.is_empty() => Ok(Vec::new()),
        _ => Ok(vec![text(path, key, node)?]),
    }
}

/// Returns the entries of a map of text values. A list value gives its
/// items joined with `, `.
fn text_map(path: &str, key: &str, node: &Node) -> Result<Vec<(String, String)>> {
    let Kind::Mapping(entries) = &node.kind else {
        return Err(type_error(path, key, node, "a mapping"));
    };
    entries
        .iter()
        .map(|(name, value)| {
            let name = name.scalar_text().unwrap_or_default().to_owned();
            let entry_key = format!("{key}.{name}");
            let value = match &value.kind {
                Kind::Sequence(_) => texts(path, &entry_key, value)?.join(", "),
                _ => text(path, &entry_key, value)?,
            };
            Ok((name, value))
        })
        .collect()
}

/// Returns the JSON and Lua filter paths of a `filters` value. An entry is
/// a path or a map with `path` and `type`.
fn filter_paths(path: &str, node: &Node) -> Result<(Vec<String>, Vec<String>)> {
    let items: Vec<&Node> = match &node.kind {
        Kind::Sequence(items) => items.iter().collect(),
        _ => vec![node],
    };
    let (mut json, mut lua) = (Vec::new(), Vec::new());
    for item in items {
        let (file, kind) = match &item.kind {
            Kind::Mapping(_) => {
                let file = item.get("path").ok_or_else(|| {
                    type_error(path, "filters", item, "a path or a map with `path`")
                })?;
                let file = text(path, "filters", file)?;
                let kind = item
                    .get("type")
                    .and_then(Node::scalar_text)
                    .map(str::to_owned);
                (file, kind)
            }
            _ => (text(path, "filters", item)?, None),
        };
        let is_lua = match kind.as_deref() {
            Some("lua") => true,
            Some(_) => false,
            None => file.ends_with(".lua"),
        };
        if is_lua {
            lua.push(file);
        } else {
            json.push(file);
        }
    }
    Ok((json, lua))
}

/// Known keys inside a `targets.<format>` mapping.
const TARGET_KEYS: &[&str] = &[
    "output-file",
    "preset",
    "standard",
    "css",
    "search",
    "template",
    "reference-doc",
    "toc",
    "number-sections",
    "syntax-definitions",
];

/// Parses `targets` as either a list (`[pdf, epub, docx, html]`) or a map
/// (`pdf: { preset: book, standard: "a-2u,ua-1" }`).
fn parse_targets(path: &str, node: &Node, warnings: &mut Vec<String>) -> Result<Vec<TargetConfig>> {
    match &node.kind {
        Kind::Sequence(items) => {
            let mut targets = Vec::with_capacity(items.len());
            for item in items {
                match &item.kind {
                    Kind::Mapping(entries) if entries.len() == 1 => {
                        let (name, body) = &entries[0];
                        let format = text(path, "targets", name)?;
                        targets.push(parse_target_body(path, format, body, warnings)?);
                    }
                    Kind::Mapping(_) => {
                        let fmt_node = item.get("format").ok_or_else(|| {
                            type_error(
                                path,
                                "targets",
                                item,
                                "a target format name or a map with `format`",
                            )
                        })?;
                        let format = text(path, "targets.format", fmt_node)?;
                        targets.push(parse_target_body(path, format, item, warnings)?);
                    }
                    _ => {
                        let format = text(path, "targets", item)?;
                        targets.push(TargetConfig {
                            format,
                            ..TargetConfig::default()
                        });
                    }
                }
            }
            Ok(targets)
        }
        Kind::Mapping(entries) => {
            let mut targets = Vec::with_capacity(entries.len());
            for (name, body) in entries {
                let format = text(path, "targets", name)?;
                targets.push(parse_target_body(path, format, body, warnings)?);
            }
            Ok(targets)
        }
        Kind::Scalar { text: value, .. } if value.trim().is_empty() => Ok(Vec::new()),
        _ => Err(type_error(
            path,
            "targets",
            node,
            "a list of target names or a mapping",
        )),
    }
}

fn parse_target_body(
    path: &str,
    format: String,
    node: &Node,
    warnings: &mut Vec<String>,
) -> Result<TargetConfig> {
    let mut cfg = TargetConfig {
        format: format.clone(),
        ..TargetConfig::default()
    };
    let entries = match &node.kind {
        Kind::Mapping(entries) => entries,
        Kind::Scalar { text: value, .. } if value.trim().is_empty() || value.trim() == "null" => {
            return Ok(cfg);
        }
        _ => {
            return Err(type_error(
                path,
                &format!("targets.{format}"),
                node,
                "a mapping",
            ));
        }
    };
    for (k_node, v_node) in entries {
        let key = k_node.scalar_text().unwrap_or_default();
        let full_key = format!("targets.{format}.{key}");
        match key {
            "format" => {}
            "output-file" => cfg.output_file = Some(text(path, &full_key, v_node)?),
            "preset" | "pdf-preset" => cfg.preset = Some(text(path, &full_key, v_node)?),
            "standard" | "pdf-standard" => {
                let items = texts(path, &full_key, v_node)?;
                cfg.standard = Some(items.join(","));
            }
            "css" => cfg.css = texts(path, &full_key, v_node)?,
            "search" => cfg.search = Some(flag(path, &full_key, v_node)?),
            "template" => cfg.template = Some(text(path, &full_key, v_node)?),
            "reference-doc" => cfg.reference_doc = Some(text(path, &full_key, v_node)?),
            "toc" | "table-of-contents" => cfg.toc = Some(flag(path, &full_key, v_node)?),
            "number-sections" => cfg.number_sections = Some(flag(path, &full_key, v_node)?),
            "syntax-definitions" | "syntax_definitions" | "syntax-definition" => {
                cfg.syntax_definitions = texts(path, &full_key, v_node)?;
            }
            _ => {
                let mut warning = format!(
                    "{path}: line {}: unknown key `{full_key}`",
                    v_node.mark.line
                );
                if let Some(near) = did_you_mean(key, TARGET_KEYS.iter().copied()) {
                    warning.push_str(&format!(". Did you mean `{near}`?"));
                }
                warnings.push(warning);
            }
        }
    }
    Ok(cfg)
}

/// Applies one key. A key that this type does not hold, for example a
/// Pandoc defaults key such as `toc`, has no effect here.
fn apply(
    config: &mut ResolvedConfig,
    key: &str,
    node: &Node,
    origin: &ConfigOrigin,
    path: &str,
) -> Result<()> {
    let name = match key {
        "from" | "reader" => {
            config.from = Some(text(path, key, node)?);
            "from"
        }
        "to" | "writer" => {
            config.to = Some(text(path, key, node)?);
            "to"
        }
        "standalone" => {
            config.standalone = Some(flag(path, key, node)?);
            key
        }
        "output-file" => {
            config.output_file = Some(text(path, key, node)?);
            key
        }
        "output-dir" => {
            config.output_dir = Some(text(path, key, node)?);
            key
        }
        "title" => {
            config.title = Some(text(path, key, node)?);
            key
        }
        "author" => {
            config.author = texts(path, key, node)?;
            key
        }
        "chapters" => {
            config.chapters = texts(path, key, node)?;
            key
        }
        "targets" => {
            config.targets = parse_targets(path, node, &mut config.unknown_key_warnings)?;
            key
        }
        "search" => {
            config.search = Some(flag(path, key, node)?);
            key
        }
        "citeproc" => {
            config.citeproc = Some(flag(path, key, node)?);
            key
        }
        "toc" | "table-of-contents" => {
            config.toc = Some(flag(path, key, node)?);
            "toc"
        }
        "number-sections" => {
            config.number_sections = Some(flag(path, key, node)?);
            key
        }
        "pdf-engine" => {
            config.pdf_engine = Some(text(path, key, node)?);
            key
        }
        "include-in-header" => {
            config.include_in_header = texts(path, key, node)?;
            key
        }
        "css" => {
            config.css = texts(path, key, node)?;
            key
        }
        "template" => {
            config.template = Some(text(path, key, node)?);
            key
        }
        "syntax-definitions" | "syntax_definitions" | "syntax-definition" => {
            config.syntax_definitions = texts(path, key, node)?;
            "syntax-definitions"
        }
        "columns" => {
            config.columns = Some(count(path, key, node)?);
            key
        }
        "wrap" => {
            config.wrap = Some(text(path, key, node)?);
            key
        }
        "clean" => {
            config.clean = Some(flag(path, key, node)?);
            key
        }
        "main-content" => {
            config.main_content = Some(flag(path, key, node)?);
            key
        }
        "base-url" => {
            config.base_url = Some(text(path, key, node)?);
            key
        }
        "diagnostics" => {
            config.diagnostics = Some(text(path, key, node)?);
            key
        }
        "filter-api" => {
            let value = text(path, key, node)?;
            let normalized = value.trim();
            if !matches!(normalized, "1.22" | "1.23") {
                return Err(Error::Option(
                    format!(
                        "{path}: line {}: unknown `filter-api` value '{value}'. The values are 1.22 and 1.23.",
                        node.mark.line
                    )
                    .into(),
                )
                .into());
            }
            config.filter_api = Some(normalized.to_owned());
            key
        }
        "compat" => {
            return Err(Error::Option(format!(
                "{path}: line {}: `compat` is not permitted in a project file. The program selects the mode before it reads the file, so use --compat or WEAVON_COMPAT.",
                node.mark.line
            ).into()).into());
        }
        "jobs" => {
            config.jobs = Some(count(path, key, node)?);
            key
        }
        "keep-going" => {
            config.keep_going = Some(flag(path, key, node)?);
            key
        }
        "emit-llms-txt" => {
            config.emit_llms_txt = Some(flag(path, key, node)?);
            key
        }
        "optimize-assets" | "optimize_assets" => {
            config.optimize_assets = Some(flag(path, key, node)?);
            "optimize-assets"
        }
        "max-image-width" | "max_image_width" => {
            let px = count(path, key, node)?;
            let px_u32 = u32::try_from(px)
                .ok()
                .filter(|&w| (1..=16_384).contains(&w))
                .ok_or_else(|| type_error(path, key, node, "a whole number between 1 and 16384"))?;
            config.max_image_width = Some(px_u32);
            "max-image-width"
        }
        "csl" => {
            config.csl = Some(text(path, key, node)?);
            key
        }
        "reference-doc" => {
            config.reference_doc = Some(text(path, key, node)?);
            key
        }
        "bibliography" => {
            config.bibliography = texts(path, key, node)?;
            key
        }
        "filters" => {
            let (json, lua) = filter_paths(path, node)?;
            config.filters = json;
            config.lua_filters = lua;
            config.origins.remove("lua-filters");
            if config.filters.is_empty() && config.lua_filters.is_empty() {
                config.origins.remove("filters");
                return Ok(());
            }
            key
        }
        "lua-filters" => {
            config.lua_filters = texts(path, key, node)?;
            if config.filters.is_empty() {
                config.origins.remove("filters");
            }
            if config.lua_filters.is_empty() {
                config.origins.remove("lua-filters");
                return Ok(());
            }
            key
        }
        "metadata" | "variables" => {
            for (name, value) in text_map(path, key, node)? {
                config
                    .origins
                    .insert(format!("{key}.{name}"), origin.clone());
                let map = if key == "metadata" {
                    &mut config.metadata
                } else {
                    &mut config.variables
                };
                map.insert(name, value);
            }
            return Ok(());
        }
        _ => {
            if !KNOWN_KEYS.split(' ').any(|k| k == key) {
                let mut warning = format!("{path}: line {}: unknown key `{key}`", node.mark.line);
                if let Some(near) = did_you_mean(key, KNOWN_KEYS.split(' ')) {
                    warning.push_str(&format!(". Did you mean `{near}`?"));
                }
                config.unknown_key_warnings.push(warning);
            }
            return Ok(());
        }
    };
    config.origins.insert(name.to_owned(), origin.clone());
    Ok(())
}

/// Writes the effective settings with the origin of each value, for
/// `--print-config`. The output is YAML with a comment after each value.
pub fn format_resolved_config(cfg: &ResolvedConfig) -> String {
    let mut out = String::new();
    match &cfg.config_path {
        Some(path) => out.push_str(&format!("# project file: {path}\n")),
        None => out.push_str("# project file: none\n"),
    }
    if !cfg.available_profiles.is_empty() {
        out.push_str(&format!(
            "# profiles: {}\n",
            cfg.available_profiles.join(", ")
        ));
    }
    let origin = |key: &str| {
        cfg.origins
            .get(key)
            .or_else(|| {
                (key == "lua-filters")
                    .then(|| cfg.origins.get("filters"))
                    .flatten()
            })
            .map_or_else(|| ConfigOrigin::BuiltIn.to_string(), ToString::to_string)
    };
    // A typed value (a flag or a number) is written as it is. A text
    // value gets quotes when YAML would read it as another type.
    let scalar = |out: &mut String, key: &str, value: Option<String>, typed: bool| {
        if let Some(value) = value {
            let value = if typed { value } else { yaml_text(&value) };
            out.push_str(&format!("{key}: {value}  # {}\n", origin(key)));
        }
    };
    let flag = |value: Option<bool>| value.map(|v| v.to_string());
    let number = |value: Option<usize>| value.map(|v| v.to_string());
    scalar(&mut out, "from", cfg.from.clone(), false);
    scalar(&mut out, "to", cfg.to.clone(), false);
    scalar(&mut out, "standalone", flag(cfg.standalone), true);
    scalar(&mut out, "output-file", cfg.output_file.clone(), false);
    scalar(&mut out, "output-dir", cfg.output_dir.clone(), false);
    scalar(&mut out, "title", cfg.title.clone(), false);
    scalar(&mut out, "search", flag(cfg.search), true);
    scalar(&mut out, "toc", flag(cfg.toc), true);
    scalar(&mut out, "number-sections", flag(cfg.number_sections), true);
    scalar(&mut out, "pdf-engine", cfg.pdf_engine.clone(), false);
    scalar(&mut out, "columns", number(cfg.columns), true);
    scalar(&mut out, "wrap", cfg.wrap.clone(), false);
    scalar(&mut out, "clean", flag(cfg.clean), true);
    scalar(&mut out, "main-content", flag(cfg.main_content), true);
    scalar(&mut out, "base-url", cfg.base_url.clone(), false);
    scalar(&mut out, "diagnostics", cfg.diagnostics.clone(), false);
    scalar(&mut out, "filter-api", cfg.filter_api.clone(), false);
    scalar(&mut out, "compat", cfg.compat.clone(), false);
    scalar(&mut out, "jobs", number(cfg.jobs), true);
    scalar(&mut out, "keep-going", flag(cfg.keep_going), true);
    scalar(&mut out, "emit-llms-txt", flag(cfg.emit_llms_txt), true);
    scalar(&mut out, "optimize-assets", flag(cfg.optimize_assets), true);
    scalar(
        &mut out,
        "max-image-width",
        cfg.max_image_width.map(|v| v.to_string()),
        true,
    );
    scalar(&mut out, "csl", cfg.csl.clone(), false);
    scalar(&mut out, "reference-doc", cfg.reference_doc.clone(), false);
    for (key, items) in [
        ("author", &cfg.author),
        ("chapters", &cfg.chapters),
        ("bibliography", &cfg.bibliography),
        ("include-in-header", &cfg.include_in_header),
        ("syntax-definitions", &cfg.syntax_definitions),
        ("filters", &cfg.filters),
        ("lua-filters", &cfg.lua_filters),
    ] {
        if !items.is_empty() {
            out.push_str(&format!("{key}:  # {}\n", origin(key)));
            for item in items {
                out.push_str(&format!("  - {}\n", yaml_text(item)));
            }
        }
    }
    if !cfg.targets.is_empty() {
        out.push_str(&format!("targets:  # {}\n", origin("targets")));
        for target in &cfg.targets {
            out.push_str(&format!("  - {}\n", yaml_text(&target.format)));
        }
    }
    for (key, map) in [("metadata", &cfg.metadata), ("variables", &cfg.variables)] {
        if !map.is_empty() {
            out.push_str(&format!("{key}:\n"));
            for (name, value) in map {
                out.push_str(&format!(
                    "  {}: {}  # {}\n",
                    yaml_text(name),
                    yaml_text(value),
                    origin(&format!("{key}.{name}"))
                ));
            }
        }
    }
    out
}

/// Returns a text as a YAML scalar: plain when YAML reads it back as the
/// same text, else in double quotes. For example, `3.10` gets quotes.
fn yaml_text(value: &str) -> String {
    let is_text = || {
        weavon_yaml::parse_single(value, weavon_yaml::Limits::default())
            .ok()
            .is_some_and(|node| {
                node.value() == Ok(Value::String(value)) && node.scalar_text() == Some(value)
            })
    };
    let plain = !value.is_empty()
        && !value.starts_with(|c: char| c.is_whitespace() || "-?:,[]{}#&*!|>'\"%@`".contains(c))
        && !value.ends_with(char::is_whitespace)
        && !value.contains(": ")
        && !value.contains(" #")
        && !value.contains(char::is_control)
        && is_text();
    if plain {
        return value.to_owned();
    }
    let mut out = String::from("\"");
    for c in value.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\r"),
            c if c < '\u{20}' || c == '\u{7f}' => {
                out.push_str(&format!("\\x{:02X}", u32::from(c)));
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

#[cfg(test)]
mod tests;

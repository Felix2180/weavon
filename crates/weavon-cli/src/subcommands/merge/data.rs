//! Data-source loaders for `weavon merge` (CSV, TSV, JSON, YAML, XLSX).
//!
//! All loaders reuse existing workspace parsers (`weavon-tabular`,
//! `weavon::ast::json`, `weavon-yaml`, `weavon-office`) and enforce strict
//! row, cell, nesting, and file-size budgets.

use std::collections::BTreeMap;
use std::ops::ControlFlow;

use weavon::ast::json::{JsonKind, JsonTape, JsonValue};
use weavon::shared::stringify_blocks;
use weavon::{Context, Error, Result};
use weavon_yaml::{
    Entrance, Limits as YamlLimits, Node as YamlNode, ResolveOptions, Value as YamlValue,
};

use crate::node::NodeExt;

/// Maximum number of merge records accepted from a single dataset.
pub(super) const MAX_MERGE_ROWS: usize = 50_000;
/// Maximum number of cells / value nodes materialized across a dataset.
pub(super) const MAX_MERGE_CELLS: usize = 1_000_000;
/// Maximum number of columns in a single CSV/TSV/XLSX record.
const MAX_FIELDS_PER_ROW: usize = 4_096;
/// Maximum nesting depth for JSON and YAML values.
const MAX_VALUE_DEPTH: usize = 64;
/// Maximum number of JSON tape values accepted before failing cleanly.
const MAX_JSON_VALUES: usize = 2_000_000;
/// Maximum byte length of a single data file (64 MiB).
pub(super) const MAX_DATA_FILE_BYTES: usize = 64 << 20;

/// Supported dataset formats for `weavon merge --data`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum DataFormat {
    /// Comma-separated values (`.csv`).
    Csv,
    /// Tab-separated values (`.tsv`).
    Tsv,
    /// JSON array of objects or wrapper object (`.json`).
    Json,
    /// YAML sequence of mappings or wrapper mapping (`.yaml`, `.yml`).
    Yaml,
    /// Excel workbook (`.xlsx`).
    Xlsx,
}

impl DataFormat {
    /// Parses an explicit `--data-format` value.
    pub(super) fn parse(name: &str) -> Result<Self> {
        match name.trim().to_ascii_lowercase().as_str() {
            "csv" => Ok(Self::Csv),
            "tsv" => Ok(Self::Tsv),
            "json" => Ok(Self::Json),
            "yaml" | "yml" => Ok(Self::Yaml),
            "xlsx" => Ok(Self::Xlsx),
            other => Err(Error::Option(
                format!(
                    "weavon merge: unsupported data format '{other}'. Use csv, tsv, json, yaml or xlsx."
                )
                .into(),
            )),
        }
    }

    /// Detects the dataset format from an explicit option or file extension.
    pub(super) fn detect(path: &str, explicit: Option<&str>) -> Result<Self> {
        if let Some(name) = explicit {
            return Self::parse(name);
        }
        let filename = path.rsplit(['/', '\\']).next().unwrap_or(path);
        let ext = filename
            .rsplit_once('.')
            .map(|(_, ext)| ext.to_ascii_lowercase())
            .unwrap_or_default();
        match ext.as_str() {
            "csv" => Ok(Self::Csv),
            "tsv" => Ok(Self::Tsv),
            "json" => Ok(Self::Json),
            "yaml" | "yml" => Ok(Self::Yaml),
            "xlsx" => Ok(Self::Xlsx),
            "" => Err(Error::Option(
                format!(
                    "weavon merge: cannot infer data format from '{path}'. Specify --data-format csv|tsv|json|yaml|xlsx."
                )
                .into(),
            )),
            other => Err(Error::Option(
                format!(
                    "weavon merge: unsupported data file extension '.{other}' for '{path}'. Use .csv, .tsv, .json, .yaml, .yml or .xlsx (or pass --data-format)."
                )
                .into(),
            )),
        }
    }
}

/// Options controlling dataset loading.
#[derive(Debug, Clone, Default)]
pub(super) struct DataLoadOptions<'a> {
    /// Explicit `--data-format` override.
    pub(super) format: Option<&'a str>,
    /// Optional XLSX worksheet name or 1-based sheet index (`--sheet`).
    pub(super) sheet: Option<&'a str>,
    /// Optional XLSX A1 cell range (`--range`).
    pub(super) range: Option<&'a str>,
}

/// A dynamically typed field value inside a merge record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum MergeValue {
    /// Explicit null or missing value.
    Null,
    /// Boolean scalar.
    Bool(bool),
    /// Exact numeric lexeme preserved as text.
    Number(String),
    /// String scalar.
    String(String),
    /// Ordered sequence of nested values.
    List(Vec<MergeValue>),
    /// Keyed mapping of nested fields.
    Map(BTreeMap<String, MergeValue>),
}

impl MergeValue {
    /// Returns whether this value is considered truthy in `{{#if ...}}` and
    /// `{{#unless ...}}` conditionals.
    pub(super) fn is_truthy(&self) -> bool {
        match self {
            Self::Null => false,
            Self::Bool(b) => *b,
            Self::Number(raw) => {
                let trimmed = raw.trim();
                !trimmed.is_empty() && trimmed.parse::<f64>().ok() != Some(0.0)
            }
            Self::String(s) => !s.is_empty(),
            Self::List(items) => !items.is_empty(),
            Self::Map(entries) => !entries.is_empty(),
        }
    }

    /// Formats a scalar value as plain text for interpolation.
    pub(super) fn to_display_string(&self) -> String {
        match self {
            Self::Null => String::new(),
            Self::Bool(true) => "true".to_owned(),
            Self::Bool(false) => "false".to_owned(),
            Self::Number(n) | Self::String(n) => n.clone(),
            Self::List(items) => items
                .iter()
                .map(Self::to_display_string)
                .collect::<Vec<_>>()
                .join(", "),
            Self::Map(_) => String::new(),
        }
    }

    /// Returns a scalar string representation if this value is a scalar
    /// (`String`, `Number`, or `Bool`).
    pub(super) fn as_scalar_text(&self) -> Option<String> {
        match self {
            Self::Bool(true) => Some("true".to_owned()),
            Self::Bool(false) => Some("false".to_owned()),
            Self::Number(n) | Self::String(n) => Some(n.clone()),
            Self::Null | Self::List(_) | Self::Map(_) => None,
        }
    }

    /// Looks up a child segment in a map or list (numeric index).
    pub(super) fn get(&self, segment: &str) -> Option<&Self> {
        match self {
            Self::Map(entries) => entries.get(segment),
            Self::List(items) => segment.parse::<usize>().ok().and_then(|idx| items.get(idx)),
            _ => None,
        }
    }
}

/// One record of the dataset.
pub(super) type MergeRow = BTreeMap<String, MergeValue>;

/// Loads dataset rows from raw bytes according to `path` and `options`.
///
/// # Errors
///
/// Returns an error if the format is unknown, the file is malformed or empty,
/// or any row/cell/depth budget is exceeded.
pub(super) fn load_rows(
    bytes: &[u8],
    path: &str,
    options: &DataLoadOptions<'_>,
    context: &mut Context,
) -> Result<Vec<MergeRow>> {
    let format = DataFormat::detect(path, options.format)?;
    if format != DataFormat::Xlsx && (options.sheet.is_some() || options.range.is_some()) {
        return Err(Error::Option(
            "weavon merge: --sheet and --range can only be used with XLSX data files.".into(),
        ));
    }
    if bytes.is_empty() {
        return Err(Error::Parse(
            format!("weavon merge: data file '{path}' is empty.").into(),
        ));
    }
    let rows = match format {
        DataFormat::Csv => load_delimited(bytes, b',', Some(b'"'), path)?,
        DataFormat::Tsv => load_delimited(bytes, b'\t', None, path)?,
        DataFormat::Json => load_json(bytes, path)?,
        DataFormat::Yaml => load_yaml(bytes, path)?,
        DataFormat::Xlsx => load_xlsx(bytes, path, options.sheet, options.range, context)?,
    };
    if rows.is_empty() {
        return Err(Error::Parse(
            format!("weavon merge: data file '{path}' contains no data rows.").into(),
        ));
    }
    Ok(rows)
}

/// Decodes text bytes for CSV/TSV/YAML, stripping a UTF-8 BOM and rejecting
/// embedded NUL bytes or non-UTF-8 binary data cleanly.
fn decode_utf8_text<'a>(bytes: &'a [u8], path: &str) -> Result<&'a str> {
    let rest = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
    if rest.contains(&0) {
        return Err(Error::Parse(
            format!("weavon merge: data file '{path}' contains NUL bytes and is not valid text.")
                .into(),
        ));
    }
    std::str::from_utf8(rest).map_err(|err| {
        Error::Parse(format!("weavon merge: data file '{path}' is not valid UTF-8: {err}").into())
    })
}

/// Converts a plain spreadsheet / CSV cell string into a `MergeValue`.
fn cell_to_value(text: &str) -> MergeValue {
    match text {
        "true" => MergeValue::Bool(true),
        "false" => MergeValue::Bool(false),
        other => MergeValue::String(other.to_owned()),
    }
}

/// Normalizes header column names from a tabular dataset.
fn normalize_headers(raw_headers: &[String], path: &str) -> Result<Vec<String>> {
    if raw_headers.is_empty() {
        return Err(Error::Parse(
            format!("weavon merge: data file '{path}' has an empty header row.").into(),
        ));
    }
    let mut headers = Vec::with_capacity(raw_headers.len());
    let mut any_named = false;
    for (idx, raw) in raw_headers.iter().enumerate() {
        let name = raw.trim();
        if name.is_empty() {
            headers.push(format!("col_{}", idx + 1));
        } else {
            any_named = true;
            headers.push(name.to_owned());
        }
    }
    if !any_named {
        return Err(Error::Parse(
            format!("weavon merge: data file '{path}' has no non-empty column headers.").into(),
        ));
    }
    Ok(headers)
}

/// Loads CSV or TSV records with incremental row and cell budgets.
fn load_delimited(
    bytes: &[u8],
    delimiter: u8,
    quote: Option<u8>,
    path: &str,
) -> Result<Vec<MergeRow>> {
    let text = decode_utf8_text(bytes, path)?;
    if text.trim().is_empty() {
        return Err(Error::Parse(
            format!("weavon merge: data file '{path}' is empty.").into(),
        ));
    }
    let options = weavon_tabular::CsvOptions {
        delimiter,
        quote,
        keep_space: false,
    };
    let mut headers: Option<Vec<String>> = None;
    let mut rows: Vec<MergeRow> = Vec::new();
    let mut total_cells: usize = 0;

    weavon_tabular::scan_records(text, options, MAX_FIELDS_PER_ROW, |fields| {
        if headers.is_none() {
            let raw: Vec<String> = fields.iter().map(|f| f.as_ref().to_owned()).collect();
            headers = Some(normalize_headers(&raw, path)?);
            return Ok(ControlFlow::Continue(()));
        }
        let Some(cols) = headers.as_ref() else {
            return Ok(ControlFlow::Break(()));
        };
        if rows.len() >= MAX_MERGE_ROWS {
            return Err(Error::App(
                format!(
                    "weavon merge: data file '{path}' exceeds the maximum of {MAX_MERGE_ROWS} rows."
                )
                .into(),
            ));
        }
        let width = cols.len().max(fields.len());
        total_cells = total_cells.saturating_add(width);
        if total_cells > MAX_MERGE_CELLS {
            return Err(Error::App(
                format!(
                    "weavon merge: data file '{path}' exceeds the maximum of {MAX_MERGE_CELLS} cells."
                )
                .into(),
            ));
        }
        let mut row = MergeRow::new();
        for (idx, key) in cols.iter().enumerate() {
            let cell = fields.get(idx).map_or("", |c| c.as_ref());
            row.insert(key.clone(), cell_to_value(cell));
        }
        for (extra_idx, cell) in fields.iter().enumerate().skip(cols.len()) {
            row.insert(format!("col_{}", extra_idx + 1), cell_to_value(cell));
        }
        rows.push(row);
        Ok(ControlFlow::Continue(()))
    })
    .map_err(|err| Error::Parse(format!("weavon merge: failed to parse '{path}': {err}").into()))?;

    Ok(rows)
}

/// Well-known wrapper keys inspected when a JSON or YAML root is a mapping.
const WRAPPER_KEYS: &[&str] = &["rows", "records", "items", "data"];

/// Loads records from a JSON array of objects or a wrapper JSON object.
fn load_json(bytes: &[u8], path: &str) -> Result<Vec<MergeRow>> {
    let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
    let tape = JsonTape::parse_with_max_values(bytes, MAX_JSON_VALUES).map_err(|err| {
        Error::Parse(format!("weavon merge: invalid JSON in '{path}': {err}").into())
    })?;
    let root = tape.root();
    let mut node_budget = MAX_MERGE_CELLS;

    match root.kind() {
        JsonKind::Array => {
            let mut rows = Vec::new();
            for (idx, item) in root.items().enumerate() {
                if rows.len() >= MAX_MERGE_ROWS {
                    return Err(Error::App(
                        format!(
                            "weavon merge: data file '{path}' exceeds the maximum of {MAX_MERGE_ROWS} rows."
                        )
                        .into(),
                    ));
                }
                rows.push(json_object_to_row(item, path, idx, &mut node_budget)?);
            }
            Ok(rows)
        }
        JsonKind::Object => {
            let wrapper_key = select_json_wrapper_key(root, path)?;
            let mut defaults = MergeRow::new();
            for (k, v) in root.entries() {
                if k != wrapper_key {
                    defaults.insert(
                        k.to_owned(),
                        json_to_value(v, path, 0, &mut node_budget)?,
                    );
                }
            }
            let Some(array) = root.lookup(wrapper_key) else {
                return Ok(Vec::new());
            };
            let mut rows = Vec::new();
            for (idx, item) in array.items().enumerate() {
                if rows.len() >= MAX_MERGE_ROWS {
                    return Err(Error::App(
                        format!(
                            "weavon merge: data file '{path}' exceeds the maximum of {MAX_MERGE_ROWS} rows."
                        )
                        .into(),
                    ));
                }
                let mut row = defaults.clone();
                for (k, v) in json_object_to_row(item, path, idx, &mut node_budget)? {
                    row.insert(k, v);
                }
                rows.push(row);
            }
            Ok(rows)
        }
        _ => Err(Error::Parse(
            format!(
                "weavon merge: '{path}' must be a JSON array of objects or an object containing a record array, found {}.",
                root.type_name()
            )
            .into(),
        )),
    }
}

fn select_json_wrapper_key<'t>(root: JsonValue<'t>, path: &str) -> Result<&'t str> {
    for &key in WRAPPER_KEYS {
        if let Some(val) = root.lookup(key) {
            if val.is_array() {
                return Ok(key);
            }
            return Err(Error::Parse(
                format!(
                    "weavon merge: '{path}': field '{key}' must be an array of objects, found {}.",
                    val.type_name()
                )
                .into(),
            ));
        }
    }
    let mut array_keys = Vec::new();
    for (k, v) in root.entries() {
        if v.is_array() {
            array_keys.push(k);
        }
    }
    if array_keys.len() == 1 {
        return Ok(array_keys[0]);
    }
    Err(Error::Parse(
        format!(
            "weavon merge: '{path}': expected a JSON array of objects or a top-level object with a 'rows' / 'records' array."
        )
        .into(),
    ))
}

fn json_object_to_row(
    val: JsonValue<'_>,
    path: &str,
    row_index: usize,
    budget: &mut usize,
) -> Result<MergeRow> {
    if !val.is_object() {
        return Err(Error::Parse(
            format!(
                "weavon merge: '{path}': row {} must be a JSON object, found {}.",
                row_index + 1,
                val.type_name()
            )
            .into(),
        ));
    }
    let mut row = MergeRow::new();
    for (k, v) in val.entries() {
        row.insert(k.to_owned(), json_to_value(v, path, 1, budget)?);
    }
    Ok(row)
}

fn json_to_value(
    val: JsonValue<'_>,
    path: &str,
    depth: usize,
    budget: &mut usize,
) -> Result<MergeValue> {
    if depth > MAX_VALUE_DEPTH {
        return Err(Error::App(
            format!("weavon merge: '{path}' exceeds maximum nesting depth of {MAX_VALUE_DEPTH}.")
                .into(),
        ));
    }
    *budget = budget.checked_sub(1).ok_or_else(|| {
        Error::App(
            format!("weavon merge: '{path}' exceeds the maximum of {MAX_MERGE_CELLS} data values.")
                .into(),
        )
    })?;
    Ok(match val.kind() {
        JsonKind::Null => MergeValue::Null,
        JsonKind::Bool(b) => MergeValue::Bool(b),
        JsonKind::Number(n) => MergeValue::Number(n.to_owned()),
        JsonKind::String(s) => MergeValue::String(s.to_owned()),
        JsonKind::Array => {
            let mut items = Vec::with_capacity(val.len());
            for item in val.items() {
                items.push(json_to_value(item, path, depth + 1, budget)?);
            }
            MergeValue::List(items)
        }
        JsonKind::Object => {
            let mut map = BTreeMap::new();
            for (k, v) in val.entries() {
                map.insert(k.to_owned(), json_to_value(v, path, depth + 1, budget)?);
            }
            MergeValue::Map(map)
        }
    })
}

/// Loads records from a YAML sequence of mappings or wrapper mapping.
fn load_yaml(bytes: &[u8], path: &str) -> Result<Vec<MergeRow>> {
    let text = decode_utf8_text(bytes, path)?;
    if text.trim().is_empty() {
        return Err(Error::Parse(
            format!("weavon merge: data file '{path}' is empty.").into(),
        ));
    }
    let limits = YamlLimits {
        max_depth: MAX_VALUE_DEPTH,
        alias_budget: 100_000,
    };
    let root = weavon_yaml::parse(text, limits)
        .map_err(|err| Error::Parse(err.report(Entrance::MetadataFile { name: path }).into()))?;
    let mut node_budget = MAX_MERGE_CELLS;

    match root.resolve() {
        YamlValue::Sequence(items) => {
            let mut rows = Vec::with_capacity(items.len().min(MAX_MERGE_ROWS));
            for (idx, item) in items.iter().enumerate() {
                if rows.len() >= MAX_MERGE_ROWS {
                    return Err(Error::App(
                        format!(
                            "weavon merge: data file '{path}' exceeds the maximum of {MAX_MERGE_ROWS} rows."
                        )
                        .into(),
                    ));
                }
                rows.push(yaml_mapping_to_row(item, path, idx, &mut node_budget)?);
            }
            Ok(rows)
        }
        YamlValue::Mapping(entries) => {
            let (wrapper_key, items) = select_yaml_wrapper_sequence(entries, path)?;
            let mut defaults = MergeRow::new();
            for (k, v) in entries {
                let key = yaml_key_name(k);
                if key != wrapper_key {
                    defaults.insert(key, yaml_to_value(v, path, 0, &mut node_budget)?);
                }
            }
            let mut rows = Vec::with_capacity(items.len().min(MAX_MERGE_ROWS));
            for (idx, item) in items.iter().enumerate() {
                if rows.len() >= MAX_MERGE_ROWS {
                    return Err(Error::App(
                        format!(
                            "weavon merge: data file '{path}' exceeds the maximum of {MAX_MERGE_ROWS} rows."
                        )
                        .into(),
                    ));
                }
                let mut row = defaults.clone();
                for (k, v) in yaml_mapping_to_row(item, path, idx, &mut node_budget)? {
                    row.insert(k, v);
                }
                rows.push(row);
            }
            Ok(rows)
        }
        _ => Err(Error::Parse(
            format!(
                "weavon merge: '{path}' must be a YAML sequence of mappings or a mapping containing a record sequence."
            )
            .into(),
        )),
    }
}

fn yaml_key_name(node: &YamlNode) -> String {
    node.as_str()
        .map(str::to_owned)
        .or_else(|| node.text_form())
        .unwrap_or_default()
}

fn select_yaml_wrapper_sequence<'a>(
    entries: &'a [(YamlNode, YamlNode)],
    path: &str,
) -> Result<(String, &'a [YamlNode])> {
    for &wanted in WRAPPER_KEYS {
        for (k, v) in entries {
            let key = yaml_key_name(k);
            if key == wanted {
                return match v.resolve() {
                    YamlValue::Sequence(items) => Ok((key, items)),
                    _ => Err(Error::Parse(
                        format!(
                            "weavon merge: '{path}': field '{wanted}' must be a YAML sequence of mappings."
                        )
                        .into(),
                    )),
                };
            }
        }
    }
    let mut seqs: Vec<(String, &[YamlNode])> = Vec::new();
    for (k, v) in entries {
        if let YamlValue::Sequence(items) = v.resolve() {
            seqs.push((yaml_key_name(k), items));
        }
    }
    if seqs.len() == 1
        && let Some(only) = seqs.pop()
    {
        return Ok(only);
    }
    Err(Error::Parse(
        format!(
            "weavon merge: '{path}': expected a YAML sequence of mappings or a mapping with a 'rows' / 'records' sequence."
        )
        .into(),
    ))
}

fn yaml_mapping_to_row(
    node: &YamlNode,
    path: &str,
    row_index: usize,
    budget: &mut usize,
) -> Result<MergeRow> {
    let YamlValue::Mapping(entries) = node.resolve() else {
        return Err(Error::Parse(
            format!(
                "weavon merge: '{path}': row {} must be a YAML mapping.",
                row_index + 1
            )
            .into(),
        ));
    };
    let mut row = MergeRow::new();
    for (k, v) in entries {
        row.insert(yaml_key_name(k), yaml_to_value(v, path, 1, budget)?);
    }
    Ok(row)
}

fn yaml_to_value(
    node: &YamlNode,
    path: &str,
    depth: usize,
    budget: &mut usize,
) -> Result<MergeValue> {
    if depth > MAX_VALUE_DEPTH {
        return Err(Error::App(
            format!("weavon merge: '{path}' exceeds maximum nesting depth of {MAX_VALUE_DEPTH}.")
                .into(),
        ));
    }
    *budget = budget.checked_sub(1).ok_or_else(|| {
        Error::App(
            format!("weavon merge: '{path}' exceeds the maximum of {MAX_MERGE_CELLS} data values.")
                .into(),
        )
    })?;
    let preserve = ResolveOptions {
        preserve_scalar_lexemes: true,
    };
    let resolved = node.value_with(preserve).unwrap_or_else(|_| node.resolve());
    Ok(match resolved {
        YamlValue::Null => MergeValue::Null,
        YamlValue::Bool(b) => MergeValue::Bool(b),
        YamlValue::Integer(i) => MergeValue::Number(i.to_string()),
        YamlValue::Float(text) => MergeValue::Number(text),
        YamlValue::String(s) => MergeValue::String(s.to_owned()),
        YamlValue::Sequence(items) => {
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                out.push(yaml_to_value(item, path, depth + 1, budget)?);
            }
            MergeValue::List(out)
        }
        YamlValue::Mapping(entries) => {
            let mut map = BTreeMap::new();
            for (k, v) in entries {
                map.insert(yaml_key_name(k), yaml_to_value(v, path, depth + 1, budget)?);
            }
            MergeValue::Map(map)
        }
    })
}

/// Loads records from an `.xlsx` worksheet using `weavon-office`.
fn load_xlsx(
    bytes: &[u8],
    path: &str,
    sheet: Option<&str>,
    range: Option<&str>,
    context: &mut Context,
) -> Result<Vec<MergeRow>> {
    let parsed_range = match range {
        Some(raw) => Some(parse_a1_range(raw).ok_or_else(|| {
            Error::Option(
                format!(
                    "weavon merge: invalid Excel range '{raw}'. Use A1 notation such as 'A1:D20' or 'B2'."
                )
                .into(),
            )
        })?),
        None => None,
    };

    let prev_cells = context.limits.max_table_cells;
    context.limits.max_table_cells = context.limits.max_table_cells.min(MAX_MERGE_CELLS);
    let extracted = weavon_office::extract_sheet_rows(
        bytes,
        sheet,
        parsed_range,
        Some(MAX_MERGE_ROWS.saturating_add(2)),
        context,
        |first_row| {
            if first_row.len() > MAX_FIELDS_PER_ROW {
                return Err(Error::App(
                    format!("worksheet exceeds the maximum column limit of {MAX_FIELDS_PER_ROW}")
                        .into(),
                ));
            }
            Ok((0..first_row.len()).collect())
        },
    );
    context.limits.max_table_cells = prev_cells;

    let sheet_rows = extracted.map_err(|err| {
        Error::Parse(format!("weavon merge: failed to read '{path}': {err}").into())
    })?;
    let Some((header_row, data_rows)) = sheet_rows.split_first() else {
        return Ok(Vec::new());
    };
    if data_rows.len() > MAX_MERGE_ROWS {
        return Err(Error::App(
            format!(
                "weavon merge: data file '{path}' exceeds the maximum of {MAX_MERGE_ROWS} rows."
            )
            .into(),
        ));
    }
    let raw_headers: Vec<String> = header_row
        .cells
        .iter()
        .map(|cell| stringify_blocks(&cell.content).into_string())
        .collect();
    let headers = normalize_headers(&raw_headers, path)?;

    let mut rows = Vec::with_capacity(data_rows.len());
    for sheet_row in data_rows {
        let mut row = MergeRow::new();
        for (idx, key) in headers.iter().enumerate() {
            let text = sheet_row
                .cells
                .get(idx)
                .map(|cell| stringify_blocks(&cell.content).into_string())
                .unwrap_or_default();
            row.insert(key.clone(), cell_to_value(&text));
        }
        rows.push(row);
    }
    Ok(rows)
}

/// Parses an Excel A1 cell range (`"A1:D20"` or `"B2"`) into 1-based inclusive
/// `(start_row, start_col, end_row, end_col)`.
pub(super) fn parse_a1_range(range: &str) -> Option<(usize, usize, usize, usize)> {
    let trimmed = range.trim();
    let (start_str, end_str) = match trimmed.split_once(':') {
        Some((a, b)) => (a.trim(), b.trim()),
        None => (trimmed, trimmed),
    };
    let (r1, c1) = parse_a1_cell(start_str)?;
    let (r2, c2) = parse_a1_cell(end_str)?;
    (r1 <= r2 && c1 <= c2).then_some((r1, c1, r2, c2))
}

fn parse_a1_cell(cell: &str) -> Option<(usize, usize)> {
    let split = cell.bytes().position(|b| !b.is_ascii_alphabetic())?;
    let (letters, digits) = cell.split_at(split);
    if letters.is_empty() || digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let col = letters.bytes().try_fold(0usize, |acc, byte| {
        let upper = byte.to_ascii_uppercase();
        acc.checked_mul(26)?
            .checked_add(usize::from(upper - b'A' + 1))
    })?;
    let row = digits.parse::<usize>().ok()?;
    (row > 0 && col > 0).then_some((row, col))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_csv_and_tsv_with_bom_and_booleans() {
        let mut ctx = Context::pure();
        let csv = b"\xEF\xBB\xBFid,name,vip\r\n1,\"Alice, Jr.\",true\r\n2,Bob,false\r\n";
        let rows =
            load_rows(csv, "people.csv", &DataLoadOptions::default(), &mut ctx).unwrap_or_default();
        assert_eq!(rows.len(), 2);
        assert_eq!(
            rows[0].get("name"),
            Some(&MergeValue::String("Alice, Jr.".into()))
        );
        assert_eq!(rows[0].get("vip"), Some(&MergeValue::Bool(true)));
        assert_eq!(rows[1].get("vip"), Some(&MergeValue::Bool(false)));

        let tsv = b"id\tname\n10\tCarol\n";
        let rows =
            load_rows(tsv, "people.tsv", &DataLoadOptions::default(), &mut ctx).unwrap_or_default();
        assert_eq!(rows.len(), 1);
        assert_eq!(
            rows[0].get("name"),
            Some(&MergeValue::String("Carol".into()))
        );
    }

    #[test]
    fn parses_json_array_and_wrapper_object_with_defaults() {
        let mut ctx = Context::pure();
        let raw = br#"{"company":"Acme","rows":[{"id":1,"customer":{"name":"Ada"}},{"id":2,"company":"Beta","customer":{"name":"Linus"}}]}"#;
        let rows = load_rows(raw, "orders.json", &DataLoadOptions::default(), &mut ctx)
            .unwrap_or_default();
        assert_eq!(rows.len(), 2);
        assert_eq!(
            rows[0].get("company"),
            Some(&MergeValue::String("Acme".into()))
        );
        assert_eq!(
            rows[1].get("company"),
            Some(&MergeValue::String("Beta".into()))
        );
        assert_eq!(
            rows[0].get("customer").and_then(|v| v.get("name")),
            Some(&MergeValue::String("Ada".into()))
        );
    }

    #[test]
    fn parses_yaml_sequence_and_preserves_lexemes() {
        let mut ctx = Context::pure();
        let raw = b"- id: 001\n  version: 3.10\n  vip: true\n- id: 002\n  vip: false\n";
        let rows = load_rows(raw, "records.yaml", &DataLoadOptions::default(), &mut ctx)
            .unwrap_or_default();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].get("id"), Some(&MergeValue::String("001".into())));
        assert_eq!(
            rows[0].get("version"),
            Some(&MergeValue::String("3.10".into()))
        );
        assert_eq!(rows[0].get("vip"), Some(&MergeValue::Bool(true)));
        assert_eq!(rows[1].get("vip"), Some(&MergeValue::Bool(false)));
    }

    #[test]
    fn rejects_empty_and_malformed_datasets() {
        let mut ctx = Context::pure();
        assert!(load_rows(b"", "empty.csv", &DataLoadOptions::default(), &mut ctx).is_err());
        assert!(
            load_rows(
                b"id,name\n",
                "header_only.csv",
                &DataLoadOptions::default(),
                &mut ctx
            )
            .is_err()
        );
        assert!(load_rows(b"[]", "empty.json", &DataLoadOptions::default(), &mut ctx).is_err());
        assert!(load_rows(b"[1, 2]", "bad.json", &DataLoadOptions::default(), &mut ctx).is_err());
        assert!(
            load_rows(
                b"{not valid",
                "bad.json",
                &DataLoadOptions::default(),
                &mut ctx
            )
            .is_err()
        );
        assert!(parse_a1_range("A1:D20") == Some((1, 1, 20, 4)));
        assert!(parse_a1_range("B2") == Some((2, 2, 2, 2)));
        assert!(parse_a1_range("D5:A1").is_none());
        assert!(parse_a1_range("0A:B2").is_none());
    }
}

//! External tabular data loading for `x_charts` (`.csv`, `.tsv`, `.xlsx`, `.json`).
//!
//! Enforces sandbox restrictions (`context.host().is_sandboxed()`) and root
//! containment (`include::is_within` + `canonical_path`), then reuses the
//! existing tabular parsers (`weavon-tabular`, `weavon-office`, `weavon-ast::json`).

use weavon_ast::json::{JsonKind, JsonTape};
use weavon_core::Context;

use super::parse::{MAX_TEXT_CHARS, SourceSpec};
use super::{ChartKind, ChartOptions, Series};
use crate::include::data::format_json_cell;
use crate::include::is_within;
use crate::util::{is_absolute_path, join_path, parent_dir};

/// Maximum external data file size in bytes (4 MiB).
const MAX_DATA_FILE_BYTES: usize = 4 << 20;

/// Loads an external CSV, TSV, XLSX, or JSON file referenced by `spec` and
/// converts it into `(labels, series)`.
pub(crate) fn load_external_source(
    spec: &SourceSpec,
    kind: ChartKind,
    options: &ChartOptions,
    context: &mut Context,
) -> std::result::Result<(Vec<String>, Vec<Series>), String> {
    if context.host().is_sandboxed() {
        return Err(format!(
            "external chart data source '{}' is blocked in sandbox mode",
            spec.path
        ));
    }

    let base_dir = options.base_dir.clone().unwrap_or_else(|| {
        options
            .source_file
            .as_deref()
            .map(parent_dir)
            .unwrap_or_default()
    });
    let resolved = join_path(&base_dir, &spec.path);

    if !options.allow_outside_root {
        check_within_root(&spec.path, &resolved, &base_dir, options, context)?;
    }

    let limit = MAX_DATA_FILE_BYTES
        .min(usize::try_from(context.limits.max_input_size).unwrap_or(usize::MAX));
    let bytes = context
        .host()
        .read_file_limited(&resolved, limit)
        .map_err(|err| format!("cannot read chart data source '{}': {err}", spec.path))?;

    let fmt = detect_format(&spec.path, spec.format.as_deref())
        .ok_or_else(|| format!("unsupported chart data format for '{}'", spec.path))?;

    let max_rows = spec
        .limit
        .map_or(options.max_rows, |n| n.min(options.max_rows));
    let (headers, rows) = match fmt {
        ExternalFormat::Csv => {
            parse_delimited_rows(&bytes, b',', Some(b'"'), spec, max_rows, context)?
        }
        ExternalFormat::Tsv => parse_delimited_rows(&bytes, b'\t', None, spec, max_rows, context)?,
        ExternalFormat::Xlsx => parse_xlsx_rows(&bytes, spec, max_rows, context)?,
        ExternalFormat::Json => parse_json_rows(&bytes, spec, max_rows)?,
    };

    if rows.is_empty() {
        return Err(format!(
            "chart data source '{}' has no data rows",
            spec.path
        ));
    }
    build_series_from_table(&headers, &rows, spec, kind, options)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ExternalFormat {
    Csv,
    Tsv,
    Xlsx,
    Json,
}

fn detect_format(path: &str, explicit: Option<&str>) -> Option<ExternalFormat> {
    let ext = match explicit {
        Some(f) => f.trim().to_ascii_lowercase(),
        None => path
            .rsplit_once('.')
            .map(|(_, e)| e.to_ascii_lowercase())
            .unwrap_or_default(),
    };
    match ext.as_str() {
        "csv" => Some(ExternalFormat::Csv),
        "tsv" => Some(ExternalFormat::Tsv),
        "xlsx" => Some(ExternalFormat::Xlsx),
        "json" => Some(ExternalFormat::Json),
        _ => None,
    }
}

fn check_within_root(
    raw_file: &str,
    resolved: &str,
    base_dir: &str,
    options: &ChartOptions,
    context: &mut Context,
) -> std::result::Result<(), String> {
    let root = options.root.clone().unwrap_or_else(|| base_dir.to_owned());
    let cwd = context
        .host()
        .working_directory()
        .ok()
        .map(weavon_ast::Text::into_string);
    let make_abs = |path: &str| match &cwd {
        Some(c) if !is_absolute_path(path) => join_path(c, path),
        _ => join_path("", path),
    };
    let abs_root = make_abs(&root);
    let abs_target = make_abs(resolved);
    let mut inside = !is_absolute_path(raw_file) && is_within(&abs_target, &abs_root);
    if inside && let Ok(canon_root) = context.host().canonical_path(&abs_root) {
        match context.host().canonical_path(&abs_target) {
            Ok(canon_target) => inside = is_within(&canon_target, &canon_root),
            Err(err) => inside = err.kind() != std::io::ErrorKind::PermissionDenied,
        }
    }
    if inside {
        Ok(())
    } else {
        Err(format!(
            "chart data source '{raw_file}' is outside the allowed root '{abs_root}'"
        ))
    }
}

fn parse_delimited_rows(
    bytes: &[u8],
    delimiter: u8,
    quote: Option<u8>,
    spec: &SourceSpec,
    max_rows: usize,
    context: &mut Context,
) -> std::result::Result<(Vec<String>, Vec<Vec<String>>), String> {
    #[cfg(feature = "format-office")]
    {
        use std::ops::ControlFlow;
        let decoded = crate::include::data::decode_delimited_bytes(bytes, &spec.path, context)
            .map_err(|e| e.to_string())?;
        let csv_opts = weavon_tabular::CsvOptions {
            delimiter,
            quote,
            keep_space: false,
        };
        let row_cap = if spec.header {
            max_rows.saturating_add(1)
        } else {
            max_rows
        };
        let mut all_rows: Vec<Vec<String>> = Vec::new();
        weavon_tabular::scan_records(&decoded, csv_opts, 256, |fields| {
            all_rows.push(fields.iter().map(|f| f.trim().to_owned()).collect());
            if all_rows.len() >= row_cap {
                Ok(ControlFlow::Break(()))
            } else {
                Ok(ControlFlow::Continue(()))
            }
        })
        .map_err(|e| format!("cannot parse '{}': {e}", spec.path))?;
        split_header(all_rows, spec.header)
    }
    #[cfg(not(feature = "format-office"))]
    {
        let _ = (bytes, delimiter, quote, spec, max_rows, context);
        Err("CSV/TSV chart sources require the `format-office` feature".to_owned())
    }
}

fn parse_xlsx_rows(
    bytes: &[u8],
    spec: &SourceSpec,
    max_rows: usize,
    context: &mut Context,
) -> std::result::Result<(Vec<String>, Vec<Vec<String>>), String> {
    #[cfg(feature = "format-office")]
    {
        let range = match spec.range.as_deref() {
            Some(r) => Some(
                crate::include::data::parse_a1_range(r)
                    .ok_or_else(|| format!("invalid Excel range '{r}'"))?,
            ),
            None => None,
        };
        let row_cap = Some(if spec.header {
            max_rows.saturating_add(1)
        } else {
            max_rows
        });
        let raw_rows = weavon_office::extract_sheet_rows(
            bytes,
            spec.sheet.as_deref(),
            range,
            row_cap,
            context,
            |first| Ok((0..first.len()).collect()),
        )
        .map_err(|e| format!("cannot parse Excel file '{}': {e}", spec.path))?;
        let text_rows: Vec<Vec<String>> = raw_rows
            .into_iter()
            .map(|row| {
                row.cells
                    .iter()
                    .map(|c| crate::util::stringify_blocks(&c.content).trim().to_owned())
                    .collect()
            })
            .collect();
        split_header(text_rows, spec.header)
    }
    #[cfg(not(feature = "format-office"))]
    {
        let _ = (bytes, spec, max_rows, context);
        Err("XLSX chart sources require the `format-office` feature".to_owned())
    }
}

fn parse_json_rows(
    bytes: &[u8],
    spec: &SourceSpec,
    max_rows: usize,
) -> std::result::Result<(Vec<String>, Vec<Vec<String>>), String> {
    let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
    let tape = JsonTape::parse_with_max_values(bytes, 500_000)
        .map_err(|e| format!("invalid JSON in '{}': {e}", spec.path))?;
    let root = tape.root();
    let Some(items) = root.as_array() else {
        return Err(format!("'{}': expected a JSON array", spec.path));
    };
    let slice: Vec<_> = items.take(max_rows.saturating_add(1)).collect();
    let Some(first) = slice.first() else {
        return Ok((Vec::new(), Vec::new()));
    };
    match first.kind() {
        JsonKind::Object => {
            let mut headers = Vec::new();
            for item in slice.iter().take(max_rows) {
                for (k, _) in item.entries() {
                    if !headers.iter().any(|h: &String| h == k) {
                        headers.push(k.to_owned());
                    }
                }
            }
            let mut rows = Vec::with_capacity(slice.len().min(max_rows));
            for item in slice.iter().take(max_rows) {
                let mut row = vec![String::new(); headers.len()];
                for (k, v) in item.entries() {
                    if let Some(pos) = headers.iter().position(|h| h == k) {
                        row[pos] = format_json_cell(v);
                    }
                }
                rows.push(row);
            }
            Ok((headers, rows))
        }
        JsonKind::Array => {
            let text_rows: Vec<Vec<String>> = slice
                .iter()
                .map(|item| item.items().map(format_json_cell).collect())
                .collect();
            split_header(text_rows, spec.header)
        }
        _ => Err(format!(
            "'{}': JSON array items must be objects or arrays",
            spec.path
        )),
    }
}

fn split_header(
    mut rows: Vec<Vec<String>>,
    has_header: bool,
) -> std::result::Result<(Vec<String>, Vec<Vec<String>>), String> {
    if rows.is_empty() {
        return Ok((Vec::new(), Vec::new()));
    }
    let width = rows.iter().map(Vec::len).max().unwrap_or(0);
    if has_header {
        let mut header = rows.remove(0);
        header.resize_with(width, String::new);
        Ok((header, rows))
    } else {
        let header = (1..=width).map(|i| format!("Column {i}")).collect();
        Ok((header, rows))
    }
}

fn resolve_col_index(headers: &[String], spec_col: &str) -> Option<usize> {
    if let Some(idx) = headers.iter().position(|h| h == spec_col) {
        return Some(idx);
    }
    if let Ok(one_based) = spec_col.parse::<usize>()
        && one_based >= 1
        && one_based <= headers.len()
    {
        return Some(one_based - 1);
    }
    None
}

fn build_series_from_table(
    headers: &[String],
    rows: &[Vec<String>],
    spec: &SourceSpec,
    kind: ChartKind,
    options: &ChartOptions,
) -> std::result::Result<(Vec<String>, Vec<Series>), String> {
    if headers.len() < 2 {
        return Err(format!(
            "chart data source '{}' needs at least 2 columns",
            spec.path
        ));
    }
    let x_idx = match spec.x_col.as_deref() {
        Some(col) => resolve_col_index(headers, col)
            .ok_or_else(|| format!("unknown x column '{col}' in '{}'", spec.path))?,
        None => 0,
    };
    let y_indices: Vec<usize> = if spec.y_cols.is_empty() {
        (0..headers.len()).filter(|&i| i != x_idx).collect()
    } else {
        let mut out = Vec::with_capacity(spec.y_cols.len());
        for col in &spec.y_cols {
            let idx = resolve_col_index(headers, col)
                .ok_or_else(|| format!("unknown y column '{col}' in '{}'", spec.path))?;
            out.push(idx);
        }
        out
    };
    if y_indices.len() > options.max_series {
        return Err(format!(
            "chart data source '{}' selects more than {} series (the series limit)",
            spec.path, options.max_series
        ));
    }

    let mut labels = Vec::new();
    let mut series: Vec<Series> = y_indices
        .iter()
        .map(|&idx| {
            let name = headers
                .get(idx)
                .filter(|h| !h.is_empty())
                .cloned()
                .unwrap_or_else(|| format!("Series {}", idx + 1));
            Series {
                name,
                color: None,
                points: Vec::with_capacity(rows.len()),
            }
        })
        .collect();

    for (row_idx, row) in rows.iter().enumerate() {
        let x_cell = row.get(x_idx).map_or("", String::as_str).trim();
        let x_val = if kind == ChartKind::Scatter {
            x_cell.parse::<f64>().map_err(|_| {
                format!(
                    "row {} in '{}' has non-numeric scatter x value '{x_cell}'",
                    row_idx + 1,
                    spec.path
                )
            })?
        } else {
            if x_cell.chars().count() > MAX_TEXT_CHARS {
                return Err(format!(
                    "a label in '{}' exceeds {MAX_TEXT_CHARS} characters",
                    spec.path
                ));
            }
            labels.push(x_cell.to_owned());
            row_idx as f64
        };
        for (s_pos, &col_idx) in y_indices.iter().enumerate() {
            let cell = row.get(col_idx).map_or("", String::as_str).trim();
            if cell.is_empty() {
                continue;
            }
            let y: f64 = cell.parse().map_err(|_| {
                format!(
                    "row {} column '{}' in '{}' has non-numeric value '{cell}'",
                    row_idx + 1,
                    headers.get(col_idx).map_or("", String::as_str),
                    spec.path
                )
            })?;
            if y.is_finite() {
                series[s_pos].points.push((x_val, y));
            }
        }
    }

    if series.iter().all(|s| s.points.is_empty()) {
        return Err(format!(
            "chart data source '{}' produced no numeric data points",
            spec.path
        ));
    }
    Ok((labels, series))
}

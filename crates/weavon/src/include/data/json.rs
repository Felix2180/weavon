//! Reads the table of an included JSON file.

use std::collections::HashMap;

use weavon_ast::json::{JsonKind, JsonTape, JsonValue};
use weavon_ast::{Cell, Row};
use weavon_core::Context;

use crate::WeavonResult as Result;
use crate::include::fail;

use super::{
    JsonOutcome, TableSpec, build_table, check_cell_limit, parse_bool_attr, parse_usize_attr,
    select_column_indices, text_cell,
};

/// Parses JSON bytes via [`JsonTape::parse_with_max_values`] into a bounded
/// Pandoc `Block::Table`, or signals fallback to the Pandoc AST JSON reader.
pub(in crate::include) fn parse_json(
    bytes: &[u8],
    spec: &TableSpec<'_>,
    path: &str,
    context: &mut Context,
) -> Result<JsonOutcome> {
    let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
    let max_values = context
        .limits
        .max_table_cells
        .saturating_mul(8)
        .clamp(1_024, 2_000_000);
    let tape = JsonTape::parse_with_max_values(bytes, max_values).map_err(|err| {
        let code = if err.is_too_many_values() || err.is_too_deep() {
            "E_INCLUDE_BUDGET"
        } else {
            "E_INCLUDE_DIRECTIVE"
        };
        fail(
            context,
            code,
            format!("{path}: invalid JSON: {err}"),
            "check that the JSON file is well-formed and within size limits",
        )
    })?;
    let root = tape.root();
    if !spec.has_table_attrs()
        && root.is_object()
        && root.lookup("pandoc-api-version").is_some()
        && root.lookup("blocks").is_some()
    {
        return Ok(JsonOutcome::PandocAst);
    }
    let target = match spec.pointer {
        Some(ptr) => resolve_json_pointer(root, ptr, path, context)?,
        None => root,
    };
    let Some(mut items) = target.as_array() else {
        return Err(fail(
            context,
            "E_INCLUDE_DIRECTIVE",
            format!(
                "{path}: expected a JSON array for table data, found {}",
                target.type_name()
            ),
            "point `pointer` to a JSON array of objects or array of arrays",
        ));
    };
    let has_header = parse_bool_attr(spec.header, true, path, "header", context)?;
    let limit = parse_usize_attr(spec.limit, path, "limit", context)?;

    let Some(first) = items.next() else {
        return Ok(JsonOutcome::Blocks(Vec::new()));
    };

    match first.kind() {
        JsonKind::Object => {
            if limit == Some(0) {
                return Ok(JsonOutcome::Blocks(Vec::new()));
            }
            let cap = limit.unwrap_or(usize::MAX);
            let mut slice = Vec::new();
            slice.push(first);
            for item in items.take(cap.saturating_sub(1)) {
                slice.push(item);
            }
            json_object_table(&slice, has_header, spec, path, context)
        }
        JsonKind::Array => {
            let max_rows = match limit {
                Some(n) if has_header => n.saturating_add(1),
                Some(n) => n,
                None => usize::MAX,
            };
            if max_rows == 0 {
                return Ok(JsonOutcome::Blocks(Vec::new()));
            }
            let mut slice = Vec::new();
            slice.push(first);
            for item in items.take(max_rows.saturating_sub(1)) {
                slice.push(item);
            }
            json_array_table(&slice, has_header, spec, path, context)
        }
        _ => Err(fail(
            context,
            "E_INCLUDE_DIRECTIVE",
            format!(
                "{path}: JSON array elements must be objects or arrays, found {}",
                first.type_name()
            ),
            "use an array of objects or an array of arrays",
        )),
    }
}

fn json_object_table(
    slice: &[JsonValue<'_>],
    has_header: bool,
    spec: &TableSpec<'_>,
    path: &str,
    context: &mut Context,
) -> Result<JsonOutcome> {
    let max_cells = context.limits.max_table_cells;
    let mut keys: Vec<String> = Vec::new();
    let mut key_index: HashMap<&str, usize> = HashMap::new();
    for item in slice {
        if !item.is_object() {
            return Err(fail(
                context,
                "E_INCLUDE_DIRECTIVE",
                format!(
                    "{path}: JSON table array mixes Object and {}",
                    item.type_name()
                ),
                "ensure all elements in the JSON array are objects",
            ));
        }
        for (k, _) in item.entries() {
            if !key_index.contains_key(k) {
                key_index.insert(k, keys.len());
                keys.push(k.to_owned());
            }
        }
    }
    if keys.is_empty() {
        return Ok(JsonOutcome::Blocks(Vec::new()));
    }
    let selected = select_column_indices(&keys, true, spec.columns, path, context)?;
    let total_rows = slice.len() + usize::from(has_header);
    check_cell_limit(total_rows, selected.len(), max_cells, path, context)?;

    // Map only selected key names to their projected slot positions.
    let mut selected_slots: Vec<(&str, Vec<usize>)> = Vec::with_capacity(selected.len());
    for (slot, &key_idx) in selected.iter().enumerate() {
        let Some(key) = keys.get(key_idx).map(String::as_str) else {
            continue;
        };
        match selected_slots.binary_search_by(|(k, _)| (*k).cmp(key)) {
            Ok(i) => {
                if let Some((_, slots)) = selected_slots.get_mut(i) {
                    slots.push(slot);
                }
            }
            Err(i) => selected_slots.insert(i, (key, vec![slot])),
        }
    }

    let mut rows = Vec::with_capacity(total_rows);
    if has_header {
        let cells = selected
            .iter()
            .map(|&idx| text_cell(keys.get(idx).map_or("", String::as_str)))
            .collect();
        rows.push(Row {
            cells,
            ..Row::default()
        });
    }
    for item in slice {
        let mut cells = vec![Cell::default(); selected.len()];
        for (k, v) in item.entries() {
            if let Ok(i) = selected_slots.binary_search_by(|(key, _)| (*key).cmp(k))
                && let Some((_, slots)) = selected_slots.get(i)
            {
                let rendered = text_cell(&format_json_cell(v));
                for &slot in slots {
                    if let Some(cell) = cells.get_mut(slot) {
                        *cell = rendered.clone();
                    }
                }
            }
        }
        rows.push(Row {
            cells,
            ..Row::default()
        });
    }
    let table = build_table(rows, selected.len(), has_header, spec);
    Ok(JsonOutcome::Blocks(vec![table]))
}

fn json_array_table(
    slice: &[JsonValue<'_>],
    has_header: bool,
    spec: &TableSpec<'_>,
    path: &str,
    context: &mut Context,
) -> Result<JsonOutcome> {
    let max_cells = context.limits.max_table_cells;
    let mut width = 0usize;
    for item in slice {
        if !item.is_array() {
            return Err(fail(
                context,
                "E_INCLUDE_DIRECTIVE",
                format!(
                    "{path}: JSON table array mixes Array and {}",
                    item.type_name()
                ),
                "ensure all elements in the JSON array are arrays",
            ));
        }
        width = width.max(item.len());
    }
    if width == 0 {
        return Ok(JsonOutcome::Blocks(Vec::new()));
    }
    // Resolve selected columns BEFORE allocating any row slots.
    let mut header_names = if has_header && let Some(first_row) = slice.first() {
        first_row
            .items()
            .map(|val| format_json_cell(val).trim().to_owned())
            .collect::<Vec<_>>()
    } else {
        Vec::new()
    };
    header_names.resize(width, String::new());
    let selected = select_column_indices(&header_names, has_header, spec.columns, path, context)?;
    check_cell_limit(slice.len(), selected.len(), max_cells, path, context)?;

    let mut col_slots: Vec<Vec<usize>> = vec![Vec::new(); width];
    for (slot, &col_idx) in selected.iter().enumerate() {
        if let Some(slots) = col_slots.get_mut(col_idx) {
            slots.push(slot);
        }
    }

    let mut rows = Vec::with_capacity(slice.len());
    for item in slice {
        let mut cells = vec![Cell::default(); selected.len()];
        for (col_idx, val) in item.items().enumerate() {
            if let Some(slots) = col_slots.get(col_idx)
                && !slots.is_empty()
            {
                let rendered = text_cell(&format_json_cell(val));
                for &slot in slots {
                    if let Some(cell) = cells.get_mut(slot) {
                        *cell = rendered.clone();
                    }
                }
            }
        }
        rows.push(Row {
            cells,
            ..Row::default()
        });
    }
    let table = build_table(rows, selected.len(), has_header, spec);
    Ok(JsonOutcome::Blocks(vec![table]))
}

/// Resolves an RFC 6901 JSON Pointer (`""` or `"/a/0/b~1c~0d"`) on `root`.
fn resolve_json_pointer<'t>(
    root: JsonValue<'t>,
    pointer: &str,
    path: &str,
    context: &mut Context,
) -> Result<JsonValue<'t>> {
    if pointer.is_empty() {
        return Ok(root);
    }
    let Some(rest) = pointer.strip_prefix('/') else {
        return Err(fail(
            context,
            "E_INCLUDE_DIRECTIVE",
            format!("{path}: invalid JSON Pointer `{pointer}`: must be empty or start with `/`"),
            "use RFC 6901 syntax such as `/rows` or `/data/0`",
        ));
    };
    let mut current = root;
    for raw_token in rest.split('/') {
        let token = unescape_pointer_token(raw_token).ok_or_else(|| {
            fail(
                context,
                "E_INCLUDE_DIRECTIVE",
                format!("{path}: invalid escape in JSON Pointer `{pointer}`"),
                "use `~1` for `/` and `~0` for `~`",
            )
        })?;
        match current.kind() {
            JsonKind::Object => {
                current = current.lookup(&token).ok_or_else(|| {
                    fail(
                        context,
                        "E_INCLUDE_DIRECTIVE",
                        format!("{path}: JSON Pointer `{pointer}`: key `{token}` not found"),
                        "check the object keys in the JSON file",
                    )
                })?;
            }
            JsonKind::Array => {
                let idx = parse_rfc6901_index(&token).ok_or_else(|| {
                    fail(
                        context,
                        "E_INCLUDE_DIRECTIVE",
                        format!("{path}: JSON Pointer `{pointer}`: invalid array index `{token}`"),
                        "use a non-negative integer without leading zeros",
                    )
                })?;
                current = current.items().nth(idx).ok_or_else(|| {
                    fail(
                        context,
                        "E_INCLUDE_DIRECTIVE",
                        format!("{path}: JSON Pointer `{pointer}`: index {idx} out of bounds"),
                        "check the array length in the JSON file",
                    )
                })?;
            }
            _ => {
                return Err(fail(
                    context,
                    "E_INCLUDE_DIRECTIVE",
                    format!(
                        "{path}: JSON Pointer `{pointer}` cannot traverse into {}",
                        current.type_name()
                    ),
                    "check the JSON Pointer path",
                ));
            }
        }
    }
    Ok(current)
}

/// Unescapes one RFC 6901 reference token (`~1` -> `/`, `~0` -> `~`).
/// Rejects malformed `~` sequences.
fn unescape_pointer_token(token: &str) -> Option<String> {
    if !token.contains('~') {
        return Some(token.to_owned());
    }
    let mut out = String::with_capacity(token.len());
    let mut chars = token.chars();
    while let Some(ch) = chars.next() {
        if ch == '~' {
            match chars.next()? {
                '0' => out.push('~'),
                '1' => out.push('/'),
                _ => return None,
            }
        } else {
            out.push(ch);
        }
    }
    Some(out)
}

/// Parses an RFC 6901 array index (`"0"` or `[1-9][0-9]*`).
fn parse_rfc6901_index(token: &str) -> Option<usize> {
    if token == "0" {
        return Some(0);
    }
    let bytes = token.as_bytes();
    if bytes.is_empty() || bytes[0] == b'0' || !bytes.iter().all(u8::is_ascii_digit) {
        return None;
    }
    token.parse().ok()
}

/// Formats a [`JsonValue`] cleanly as cell text.
pub(crate) fn format_json_cell(value: JsonValue<'_>) -> String {
    match value.kind() {
        JsonKind::Null => String::new(),
        JsonKind::Bool(true) => "true".to_owned(),
        JsonKind::Bool(false) => "false".to_owned(),
        JsonKind::Number(n) => n.to_owned(),
        JsonKind::String(s) => s.to_owned(),
        JsonKind::Array | JsonKind::Object => value.to_compact_json(),
    }
}

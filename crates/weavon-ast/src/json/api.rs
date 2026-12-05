//! The `pandoc-api-version` of a JSON document, and the read of documents
//! that older versions of `pandoc-types` wrote.
//!
//! [`from_json`](super::from_json) accepts each version with the same major
//! and minor number as [`API_VERSION`] (1.23), as Pandoc does. A JSON filter
//! that uses an older library can write version 1.22. That version has no
//! `Figure` block, and it has a `Null` block. [`from_json_compat`] reads it.

use super::{JsonError, JsonValue, from_json_with_limit, parse_value, write_escaped_str};
use crate::{API_VERSION, Block, Caption, Inline, Pandoc};

/// The relation of a `pandoc-api-version` to the version of this crate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ApiCompatibility {
    /// The same major and minor version: 1.23.
    Current,
    /// Version 1.22, which [`from_json_compat`] reads.
    Legacy,
    /// Another version. The list is the version of the document.
    Unsupported(Vec<i64>),
    /// The document has no version, or the version is not a list of
    /// integers.
    Missing,
}

/// Returns the version of a JSON document: the `pandoc-api-version` list of
/// the top-level object. `None` means no version or a JSON error.
pub fn api_version(text: &str, max_depth: usize) -> Option<Vec<i64>> {
    let tape = parse_value(text, max_depth).ok()?;
    let version = tape.root().lookup("pandoc-api-version")?;
    version
        .items()
        .map(|item| item.as_number_str()?.parse::<i64>().ok())
        .collect()
}

/// Returns the relation of a version to [`API_VERSION`].
pub fn api_compatibility(version: Option<&[i64]>) -> ApiCompatibility {
    match version {
        None => ApiCompatibility::Missing,
        Some(version) if version.len() >= 2 && version[..2] == API_VERSION[..2] => {
            ApiCompatibility::Current
        }
        Some([1, 22, ..]) => ApiCompatibility::Legacy,
        Some(version) => ApiCompatibility::Unsupported(version.to_vec()),
    }
}

/// Returns a version as dotted text, for example `1.23.1.2`.
pub fn show_version(version: &[i64]) -> String {
    let parts: Vec<String> = version.iter().map(i64::to_string).collect();
    parts.join(".")
}

/// Reads a document of version 1.23 or 1.22.
///
/// A document of version 1.22 changes to the form of version 1.23:
///
/// - A `Null` block goes away; version 1.23 has no `Null` block.
/// - A paragraph with only an image whose title starts with `fig:` (an
///   implicit figure of Pandoc 2) becomes a `Figure` block, as Pandoc 3
///   reads the same Markdown. The identifier of the image moves to the
///   figure, the description becomes the caption, and the title loses the
///   `fig:` prefix.
///
/// A document of another version gives the error of [`from_json`](super::from_json).
pub fn from_json_compat(text: &str, max_depth: usize) -> Result<Pandoc, JsonError> {
    if api_compatibility(api_version(text, max_depth).as_deref()) != ApiCompatibility::Legacy {
        return from_json_with_limit(text, max_depth);
    }
    let tape = parse_value(text, max_depth)?;
    let mut out = String::with_capacity(text.len());
    upgrade(tape.root(), true, &mut out);
    let mut doc = from_json_with_limit(&out, max_depth)?;
    crate::walk::walk_blocks_mut(&mut doc, upgrade_figure);
    Ok(doc)
}

/// Writes a value as compact JSON without `Null` blocks. At the top level,
/// the version becomes [`API_VERSION`].
fn upgrade(value: JsonValue<'_>, top: bool, out: &mut String) {
    if value.is_object() {
        out.push('{');
        for (index, (key, item)) in value.entries().enumerate() {
            if index > 0 {
                out.push(',');
            }
            write_escaped_str(out, key);
            out.push(':');
            if top && key == "pandoc-api-version" {
                let parts: Vec<String> = API_VERSION.iter().map(i64::to_string).collect();
                out.push('[');
                out.push_str(&parts.join(","));
                out.push(']');
            } else {
                upgrade(item, false, out);
            }
        }
        out.push('}');
    } else if value.is_array() {
        out.push('[');
        let mut first = true;
        for item in value.items() {
            if is_null_block(item) {
                continue;
            }
            if !first {
                out.push(',');
            }
            first = false;
            upgrade(item, false, out);
        }
        out.push(']');
    } else {
        out.push_str(&value.to_compact_json());
    }
}

/// Returns `true` for `{"t":"Null"}`, the empty block of version 1.22.
fn is_null_block(value: JsonValue<'_>) -> bool {
    value.is_object()
        && value.lookup("t").and_then(|tag| tag.as_str()) == Some("Null")
        && value.lookup("c").is_none()
}

/// Makes an implicit figure of Pandoc 2 a `Figure` block.
fn upgrade_figure(block: &mut Block) {
    let Block::Para(inlines) = block else {
        return;
    };
    let [Inline::Image(image)] = inlines.as_mut_slice() else {
        return;
    };
    let Some(title) = image.2.title.strip_prefix("fig:") else {
        return;
    };
    let title = crate::Text::new(title);
    let (mut attr, alt, mut target) = (**image).clone();
    target.title = title;
    let id = std::mem::take(&mut attr.id);
    let caption = Caption {
        short: None,
        long: if alt.is_empty() {
            Vec::new()
        } else {
            vec![Block::Plain(alt.clone())]
        },
    };
    let figure_attr = crate::Attr::new(id, Vec::new(), Vec::new());
    *block = Block::Figure(Box::new((
        figure_attr,
        caption,
        vec![Block::Plain(vec![Inline::image(attr, alt, target)])],
    )));
}

#[cfg(test)]
mod tests {
    use super::*;

    const BODY: &str = r#""meta":{},"blocks":[{"t":"Null"},{"t":"Para","c":[{"t":"Image","c":[["i",["c"],[]],[{"t":"Str","c":"cap"}],["a.png","fig:tt"]]}]},{"t":"Para","c":[{"t":"Str","c":"x"}]}]"#;

    #[test]
    fn versions_have_a_compatibility() {
        let check = |v: &[i64]| api_compatibility(Some(v));
        assert_eq!(check(&[1, 23, 1, 2]), ApiCompatibility::Current);
        assert_eq!(check(&[1, 23]), ApiCompatibility::Current);
        assert_eq!(check(&[1, 22, 2]), ApiCompatibility::Legacy);
        assert_eq!(check(&[1, 20]), ApiCompatibility::Unsupported(vec![1, 20]));
        assert_eq!(check(&[2, 0]), ApiCompatibility::Unsupported(vec![2, 0]));
        assert_eq!(check(&[1]), ApiCompatibility::Unsupported(vec![1]));
        assert_eq!(api_compatibility(None), ApiCompatibility::Missing);
        assert_eq!(show_version(&API_VERSION), "1.23.1.2");
        let text = r#"{"pandoc-api-version":[1,22,1],"meta":{},"blocks":[]}"#;
        assert_eq!(api_version(text, 64), Some(vec![1, 22, 1]));
        assert_eq!(api_version("{}", 64), None);
        assert_eq!(api_version("[", 64), None);
    }

    #[test]
    fn a_legacy_document_loses_null_blocks_and_gets_figures() {
        let text = format!(r#"{{"pandoc-api-version":[1,22],{BODY}}}"#);
        assert!(super::super::from_json(&text).is_err());
        let doc = from_json_compat(&text, 64).unwrap_or_default();
        let expected = r#"{"pandoc-api-version":[1,23,1,2],"meta":{},"blocks":[{"t":"Figure","c":[["i",[],[]],[null,[{"t":"Plain","c":[{"t":"Str","c":"cap"}]}]],[{"t":"Plain","c":[{"t":"Image","c":[["",["c"],[]],[{"t":"Str","c":"cap"}],["a.png","tt"]]}]}]]},{"t":"Para","c":[{"t":"Str","c":"x"}]}]}"#;
        assert_eq!(super::super::to_json(&doc), expected);
    }

    #[test]
    fn a_current_document_stays_as_it_is() {
        // A `Null` block is an error in version 1.23, as in Pandoc.
        let text = format!(r#"{{"pandoc-api-version":[1,23],{BODY}}}"#);
        assert_eq!(
            from_json_compat(&text, 64).map_err(|e| e.to_string()),
            super::super::from_json(&text).map_err(|e| e.to_string())
        );
        let text = r#"{"pandoc-api-version":[1,23,1],"meta":{},"blocks":[{"t":"Para","c":[{"t":"Image","c":[["",[],[]],[],["a.png","fig:"]]}]}]}"#;
        let doc = from_json_compat(text, 64).unwrap_or_default();
        assert!(matches!(doc.blocks.as_slice(), [Block::Para(_)]));
    }

    #[test]
    fn an_unsupported_version_gives_the_pandoc_error() {
        let text = r#"{"pandoc-api-version":[1,20],"meta":{},"blocks":[]}"#;
        let error = from_json_compat(text, 64)
            .map(|_| ())
            .map_err(|e| e.to_string());
        assert_eq!(
            error,
            Err("Error in $: Incompatible API versions: encoded with [1,20] but attempted to decode with [1,23,1,2].".to_owned())
        );
    }
}

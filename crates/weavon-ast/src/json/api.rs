//! The `pandoc-api-version` of a JSON document, and the read of documents
//! that older versions of `pandoc-types` wrote.
//!
//! [`from_json`](super::from_json) accepts each version with the same major
//! and minor number as [`API_VERSION`] (1.23), as Pandoc does. A JSON filter
//! that uses an older library can write version 1.22. That version has no
//! `Figure` block, and it has a `Null` block. [`from_json_compat`] reads it.

use super::{JsonError, JsonValue, from_json_with_limit, parse_value, write_escaped_str};
use crate::{API_VERSION, Attr, Block, Caption, Inline, Pandoc};

/// The relation of a `pandoc-api-version` to the version of this crate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ApiCompatibility {
    /// The same major and minor version: 1.23.
    Current,
    /// Version 1.22, which [`from_json_compat`] reads. The list is the
    /// version of the document.
    Legacy(Vec<i64>),
    /// Another version. The list is the version of the document.
    Unsupported(Vec<i64>),
    /// The version is not a non-empty list of integers, for example `null`
    /// or `"1.22"`. The text is the value as compact JSON.
    Malformed(String),
    /// The document has no version, or the text is not a JSON object.
    Missing,
}

/// Returns the relation of the `pandoc-api-version` of a JSON document to
/// [`API_VERSION`].
pub fn api_compatibility(text: &str, max_depth: usize) -> ApiCompatibility {
    let Ok(tape) = parse_value(text, max_depth) else {
        return ApiCompatibility::Missing;
    };
    let Some(value) = tape.root().lookup("pandoc-api-version") else {
        return ApiCompatibility::Missing;
    };
    let version: Option<Vec<i64>> = value
        .is_array()
        .then(|| {
            value
                .items()
                .map(|item| item.as_number_str()?.parse::<i64>().ok())
                .collect()
        })
        .flatten();
    match version {
        None => ApiCompatibility::Malformed(value.to_compact_json()),
        Some(version) if version.is_empty() => ApiCompatibility::Malformed(value.to_compact_json()),
        Some(version) if version.len() >= 2 && version[..2] == API_VERSION[..2] => {
            ApiCompatibility::Current
        }
        Some(version) if version.starts_with(&[1, 22]) => ApiCompatibility::Legacy(version),
        Some(version) => ApiCompatibility::Unsupported(version),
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
///   reads the same Markdown. The identifier of the image and its
///   `latex-placement` attribute move to the figure, the description
///   becomes the caption, and the title loses the `fig:` prefix. An `alt`
///   attribute becomes the description of the image.
///
/// The image keeps a copy of the caption, so an image in a note in the
/// caption of an image doubles at each level. The copies can add at most
/// one node for each byte of `text`; more copies give an error.
///
/// A document of another version gives the error of [`from_json`](super::from_json).
pub fn from_json_compat(text: &str, max_depth: usize) -> Result<Pandoc, JsonError> {
    if !matches!(
        api_compatibility(text, max_depth),
        ApiCompatibility::Legacy(_)
    ) {
        return from_json_with_limit(text, max_depth);
    }
    let tape = parse_value(text, max_depth)?;
    let mut out = String::with_capacity(text.len());
    upgrade(tape.root(), true, &mut out);
    let mut doc = from_json_with_limit(&out, max_depth)?;
    let mut budget = Some(text.len());
    crate::walk::walk_blocks_mut(&mut doc, |block| upgrade_figure(block, &mut budget));
    if budget.is_none() {
        return Err(JsonError::syntax(
            "The change of implicit figures to version 1.23 makes too many copies of \
             image captions."
                .to_owned(),
        ));
    }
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

/// Makes an implicit figure of Pandoc 2 a `Figure` block. A copy of the
/// caption uses its node count from `budget`; `None` means that the budget
/// is used up, and then no block changes.
fn upgrade_figure(block: &mut Block, budget: &mut Option<usize>) {
    let Block::Para(inlines) = block else {
        return;
    };
    let [Inline::Image(image)] = inlines.as_mut_slice() else {
        return;
    };
    let Some(remaining) = *budget else {
        return;
    };
    let Some(title) = image.2.title.strip_prefix("fig:") else {
        return;
    };
    let title = crate::Text::new(title);
    // The first `alt` value is the description of the image and the first
    // `latex-placement` value moves to the figure. Each copy of the two
    // keys leaves the image, as in the Markdown reader of Pandoc 3.13.
    let first = |attr: &Attr, key: &str| {
        attr.attributes
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.clone())
    };
    let alt = first(&image.0, "alt");
    if alt.is_none() {
        // The image gets a copy of the caption.
        match remaining.checked_sub(node_count(&image.1)) {
            Some(left) => *budget = Some(left),
            None => {
                *budget = None;
                return;
            }
        }
    }
    let (mut attr, caption, mut target) = std::mem::take(&mut **image);
    target.title = title;
    let id = std::mem::take(&mut attr.id);
    let description = alt.map_or_else(|| caption.clone(), |alt| words(&alt));
    let placement = first(&attr, "latex-placement").map(|v| ("latex-placement".into(), v));
    attr.attributes
        .retain(|(k, _)| k != "alt" && k != "latex-placement");
    let caption = Caption {
        short: None,
        long: if caption.is_empty() {
            Vec::new()
        } else {
            vec![Block::Plain(caption)]
        },
    };
    *block = Block::Figure(Box::new((
        Attr::new(id, Vec::new(), placement.into_iter().collect()),
        caption,
        vec![Block::Plain(vec![Inline::image(attr, description, target)])],
    )));
}

/// Returns the number of blocks and inlines in `inlines`.
fn node_count(inlines: &Vec<Inline>) -> usize {
    struct Count(usize);
    impl crate::walk::Visitor for Count {
        fn inline(&mut self, _inline: &Inline) {
            self.0 += 1;
        }
        fn block(&mut self, _block: &Block) {
            self.0 += 1;
        }
    }
    let mut count = Count(0);
    crate::walk::query(inlines, &mut count);
    count.0
}

/// Splits `text` into words, with one space for each run of white space.
fn words(text: &str) -> Vec<Inline> {
    let mut out = Vec::new();
    for (k, word) in text.split([' ', '\t', '\n', '\r']).enumerate() {
        if k > 0 && out.last() != Some(&Inline::Space) {
            out.push(Inline::Space);
        }
        if !word.is_empty() {
            out.push(Inline::Str(word.into()));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const BODY: &str = r#""meta":{},"blocks":[{"t":"Null"},{"t":"Para","c":[{"t":"Image","c":[["i",["c"],[]],[{"t":"Str","c":"cap"}],["a.png","fig:tt"]]}]},{"t":"Para","c":[{"t":"Str","c":"x"}]}]"#;

    fn check(version: &str) -> ApiCompatibility {
        let text = format!(r#"{{"pandoc-api-version":{version},"meta":{{}},"blocks":[]}}"#);
        api_compatibility(&text, 64)
    }

    #[test]
    fn versions_have_a_compatibility() {
        use ApiCompatibility::*;
        assert_eq!(check("[1,23,1,2]"), Current);
        assert_eq!(check("[1,23]"), Current);
        assert_eq!(check("[1,22,2]"), Legacy(vec![1, 22, 2]));
        assert_eq!(check("[1,20]"), Unsupported(vec![1, 20]));
        assert_eq!(check("[2,0]"), Unsupported(vec![2, 0]));
        assert_eq!(check("[1]"), Unsupported(vec![1]));
        assert_eq!(api_compatibility("{}", 64), Missing);
        assert_eq!(api_compatibility("[", 64), Missing);
        assert_eq!(show_version(&API_VERSION), "1.23.1.2");
    }

    #[test]
    fn a_malformed_version_keeps_its_json_text() {
        use ApiCompatibility::Malformed;
        assert_eq!(check("null"), Malformed("null".to_owned()));
        assert_eq!(check(r#""1.22""#), Malformed(r#""1.22""#.to_owned()));
        assert_eq!(check("[]"), Malformed("[]".to_owned()));
        assert_eq!(check(r#"[1,"x"]"#), Malformed(r#"[1,"x"]"#.to_owned()));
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

    #[test]
    fn a_legacy_figure_moves_alt_and_latex_placement_as_pandoc_does() {
        let text = r#"{"pandoc-api-version":[1,22],"meta":{},"blocks":[{"t":"Para","c":[{"t":"Image","c":[["i",[],[["alt","the  alt"],["latex-placement","ht"],["k","v"],["alt","2"]]],[{"t":"Str","c":"cap"}],["a.png","fig:"]]}]}]}"#;
        let doc = from_json_compat(text, 64).unwrap_or_default();
        let expected = r#"{"pandoc-api-version":[1,23,1,2],"meta":{},"blocks":[{"t":"Figure","c":[["i",[],[["latex-placement","ht"]]],[null,[{"t":"Plain","c":[{"t":"Str","c":"cap"}]}]],[{"t":"Plain","c":[{"t":"Image","c":[["",[],[["k","v"]]],[{"t":"Str","c":"the"},{"t":"Space"},{"t":"Str","c":"alt"}],["a.png",""]]}]}]]}]}"#;
        assert_eq!(super::super::to_json(&doc), expected);
    }

    /// An image in a note in the caption of an image, `levels` deep.
    fn nested_figures(levels: usize) -> String {
        let mut inlines = r#"{"t":"Str","c":"x"}"#.to_owned();
        for _ in 0..levels {
            let image = format!(
                r#"{{"t":"Image","c":[["",[],[]],[{{"t":"Str","c":"a"}},{inlines}],["a.png","fig:"]]}}"#
            );
            inlines = format!(r#"{{"t":"Note","c":[{{"t":"Para","c":[{image}]}}]}}"#);
        }
        format!(
            r#"{{"pandoc-api-version":[1,22],"meta":{{}},"blocks":[{{"t":"Para","c":[{{"t":"Str","c":"y"}},{inlines}]}}]}}"#
        )
    }

    #[test]
    fn nested_legacy_figures_have_a_copy_budget() {
        // A few levels fit in the budget: each level doubles the tree.
        let text = nested_figures(4);
        let doc = from_json_compat(&text, 256).unwrap_or_default();
        let mut figures = 0;
        crate::walk::query_blocks(&doc, |block| {
            figures += usize::from(matches!(block, Block::Figure(_)))
        });
        assert_eq!(figures, (1 << 4) - 1);
        // 40 levels would give 2^40 nodes. The budget stops the copies early.
        let text = nested_figures(40);
        let error = from_json_compat(&text, 512)
            .map(|_| ())
            .map_err(|e| e.to_string());
        assert_eq!(
            error,
            Err("The change of implicit figures to version 1.23 makes too many copies of image captions.".to_owned())
        );
    }
}

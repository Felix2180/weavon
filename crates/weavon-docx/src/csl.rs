//! Live citation fields of Zotero and Mendeley.
//!
//! Zotero writes each citation as a Word field with the instruction
//! `ADDIN ZOTERO_ITEM CSL_CITATION {…}`. Mendeley writes
//! `ADDIN CSL_CITATION {…}`. The JSON object has a `citationItems` array.
//! Each item has an `id`, and can have `prefix`, `suffix`, `locator`,
//! `label`, `suppress-author`, `author-only` and `itemData` (a CSL JSON
//! reference).
//!
//! The reader uses [`parse`]. The writer uses [`encode`].

use std::collections::HashMap;
use std::fmt::Write;

use weavon_ast::json::{JsonKind, JsonValue, JsonWriter, parse_value, parse_value_prefix};
use weavon_ast::{Citation, CitationMode, Meta, Pandoc, Text};
use weavon_core::{Context, Writer, WriterOptions};

/// The largest field instruction, in bytes, that native mode reads as a
/// citation. A larger field keeps only its visible result text.
pub(crate) const MAX_INSTRUCTION_BYTES: usize = 4 << 20;

/// The URL of the CSL citation schema that Zotero writes.
const SCHEMA: &str =
    "https://github.com/citation-style-language/schema/raw/master/csl-citation.json";

/// The rules that the reader applies to a citation field.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Rules {
    /// The rules of Pandoc 3.13. The keywords are case-sensitive. A value
    /// of the wrong JSON type makes the field plain text.
    Pandoc,
    /// The rules of native mode. The keywords are not case-sensitive, a
    /// Boolean can be the number 0 or 1, and an item with no `id` takes the
    /// `id` of its `itemData`.
    Native,
}

/// One item of a citation field.
#[derive(Debug, PartialEq)]
pub(crate) struct Item {
    pub(crate) id: Text,
    pub(crate) prefix: Option<String>,
    pub(crate) suffix: Option<String>,
    pub(crate) locator: Option<String>,
    pub(crate) label: Option<String>,
    pub(crate) mode: CitationMode,
    /// The `itemData` object as compact JSON.
    pub(crate) item_data: Option<String>,
}

/// Returns the JSON text of a citation field instruction, or `None` when
/// the instruction is not a Zotero or Mendeley citation.
pub(crate) fn payload(instruction: &str, rules: Rules) -> Option<&str> {
    let rest = keyword(instruction.trim_start(), "ADDIN", rules)?;
    let rest = rest.trim_start();
    let rest = keyword(rest, "ZOTERO_ITEM", rules).map_or(rest, str::trim_start);
    let rest = keyword_prefix(rest, "CSL_CITATION", rules)?;
    Some(rest.trim_start())
}

/// Strips `word` and the white space after it from the start of `text`.
fn keyword<'a>(text: &'a str, word: &str, rules: Rules) -> Option<&'a str> {
    let rest = keyword_prefix(text, word, rules)?;
    rest.starts_with(char::is_whitespace).then_some(rest)
}

/// Strips `word` from the start of `text`.
fn keyword_prefix<'a>(text: &'a str, word: &str, rules: Rules) -> Option<&'a str> {
    let head = text.get(..word.len())?;
    let same = match rules {
        Rules::Pandoc => head == word,
        Rules::Native => head.eq_ignore_ascii_case(word),
    };
    same.then(|| &text[word.len()..])
}

/// Parses the items of a citation field instruction. Returns `None` when
/// the instruction is not a citation, when the JSON is not valid, when the
/// rules reject a value, or, in native mode, when no item has an `id`. The
/// caller then keeps the visible text.
pub(crate) fn parse(instruction: &str, max_depth: usize, rules: Rules) -> Option<Vec<Item>> {
    let json = payload(instruction, rules)?;
    let tape = match rules {
        Rules::Pandoc => parse_value(json, max_depth).ok()?,
        Rules::Native => {
            if json.len() > MAX_INSTRUCTION_BYTES {
                return None;
            }
            parse_value_prefix(json, max_depth).ok()?.0
        }
    };
    let root = tape.root();
    let items = match root.kind() {
        JsonKind::Array => root,
        JsonKind::Object => {
            match root.lookup("citationID").map(|id| id.kind()) {
                None | Some(JsonKind::Null | JsonKind::String(_)) => {}
                Some(_) if rules == Rules::Native => {}
                Some(_) => return None,
            }
            root.lookup("citationItems").filter(JsonValue::is_array)?
        }
        _ => return None,
    };
    let mut out = Vec::with_capacity(items.len());
    for value in items.items() {
        match item(value, max_depth, rules) {
            Some(item) if rules == Rules::Native && item.id.is_empty() => {}
            Some(item) => out.push(item),
            None if rules == Rules::Native => {}
            None => return None,
        }
    }
    // Pandoc 3.13 gives a `Cite` with no citations for an empty list.
    // Native mode keeps the field text.
    (rules == Rules::Pandoc || !out.is_empty()).then_some(out)
}

/// Parses one item of `citationItems`.
fn item(value: JsonValue<'_>, max_depth: usize, rules: Rules) -> Option<Item> {
    if !value.is_object() {
        return None;
    }
    let item_data = match value.lookup("itemData") {
        None => None,
        Some(data) if matches!(data.kind(), JsonKind::Null) => None,
        Some(data) if data.is_object() => {
            let json = data.to_compact_json();
            if rules == Rules::Pandoc
                && weavon_citeproc::csljson::read_references(&format!("[{json}]"), max_depth)
                    .is_err()
            {
                return None;
            }
            Some(json)
        }
        Some(_) if rules == Rules::Native => None,
        Some(_) => return None,
    };
    let id = match value.lookup("id").map(|id| id.kind()) {
        Some(JsonKind::String(text)) => Text::new(text),
        Some(JsonKind::Number(number)) => number_text(number)?,
        _ if rules == Rules::Native => item_data
            .as_deref()
            .and_then(|json| {
                let tape = parse_value(json, max_depth).ok()?;
                let id = tape.root().lookup("id")?;
                match id.kind() {
                    JsonKind::String(text) => Some(Text::new(text)),
                    JsonKind::Number(number) => number_text(number),
                    _ => None,
                }
            })
            .unwrap_or_default(),
        _ => return None,
    };
    let suppress = flag(value.lookup("suppress-author"), rules)?;
    let author_only = flag(value.lookup("author-only"), rules)?;
    let mode = if suppress {
        CitationMode::SuppressAuthor
    } else if author_only {
        CitationMode::AuthorInText
    } else {
        CitationMode::NormalCitation
    };
    let locator = value
        .lookup("locator")
        .and_then(|locator| match locator.kind() {
            JsonKind::String(text) => Some(text.to_owned()),
            JsonKind::Number(number) => number_text(number).map(Text::into_string),
            _ => None,
        });
    Some(Item {
        id,
        prefix: string(value.lookup("prefix"), rules)?,
        suffix: string(value.lookup("suffix"), rules)?,
        locator,
        label: string(value.lookup("label"), rules)?,
        mode,
        item_data,
    })
}

/// Reads an optional string. The outer `None` rejects the field.
fn string(value: Option<JsonValue<'_>>, rules: Rules) -> Option<Option<String>> {
    match value.map(|value| value.kind()) {
        None | Some(JsonKind::Null) => Some(None),
        Some(JsonKind::String(text)) => Some(Some(text.to_owned())),
        Some(_) if rules == Rules::Native => Some(None),
        Some(_) => None,
    }
}

/// Reads an optional Boolean. The outer `None` rejects the field.
fn flag(value: Option<JsonValue<'_>>, rules: Rules) -> Option<bool> {
    match value.map(|value| value.kind()) {
        None | Some(JsonKind::Null) => Some(false),
        Some(JsonKind::Bool(flag)) => Some(flag),
        Some(JsonKind::Number(number)) if rules == Rules::Native => Some(number != "0"),
        Some(_) if rules == Rules::Native => Some(false),
        Some(_) => None,
    }
}

/// Shows a JSON number as text, as Pandoc 3.13 shows an `id` or a
/// `locator` number: `5.0` and `1e3` as integers (`5`, `1000`) and other
/// numbers as Haskell shows a `Double` (`0.1`, `1.5`).
fn number_text(number: &str) -> Option<Text> {
    let value = number
        .parse::<f64>()
        .ok()
        .filter(|value| value.is_finite())?;
    if value.fract() == 0.0 && value.abs() < 9.0e15 {
        let mut out = Text::default();
        // The value is an integer below 2^53, so the conversion is exact.
        #[allow(clippy::cast_possible_truncation)]
        let _ = write!(out, "{}", value as i64);
        Some(out)
    } else {
        Some(Text::new(weavon_ast::json::show_double(value)))
    }
}

/// A CSL locator label: the term name, the short singular form and the
/// short plural form, in English.
const LABELS: &[(&str, &str, &str)] = &[
    ("book", "bk.", "bks."),
    ("chapter", "chap.", "chaps."),
    ("column", "col.", "cols."),
    ("figure", "fig.", "figs."),
    ("folio", "fol.", "fols."),
    ("line", "l.", "ll."),
    ("note", "n.", "nn."),
    ("number", "no.", "nos."),
    ("opus", "op.", "opp."),
    ("page", "p.", "pp."),
    ("paragraph", "para.", "paras."),
    ("part", "pt.", "pts."),
    ("section", "sec.", "secs."),
    ("verse", "v.", "vv."),
    ("volume", "vol.", "vols."),
];

/// Returns the CSL label of a locator term, for example `page` for `p.`,
/// `pp.`, `page` or `pages`.
fn label_of(word: &str) -> Option<&'static str> {
    match word {
        "\u{a7}" | "\u{a7}\u{a7}" => return Some("section"),
        "\u{b6}" | "\u{b6}\u{b6}" => return Some("paragraph"),
        _ => {}
    }
    let lower = word.to_lowercase();
    LABELS.iter().find_map(|&(name, short, plural)| {
        let plural_name = lower.strip_suffix('s');
        (lower == name || lower == short || lower == plural || plural_name == Some(name))
            .then_some(name)
    })
}

/// Returns the short form of a CSL label for a locator: `p. 4` and
/// `pp. 4-6`. An unknown label stays as it is.
pub(crate) fn short_label<'a>(label: &'a str, locator: &str) -> &'a str {
    let plural = locator.contains(['-', '\u{2013}', ',', '&']);
    LABELS
        .iter()
        .find(|(name, ..)| *name == label)
        .map_or(label, |&(_, short, many)| if plural { many } else { short })
}

/// The locator of a citation suffix, split as Zotero stores it.
#[derive(Debug, PartialEq)]
pub(crate) struct Locator<'a> {
    pub(crate) label: Option<&'static str>,
    pub(crate) locator: Option<&'a str>,
    /// The rest of the suffix, after the locator.
    pub(crate) suffix: &'a str,
}

/// Splits the locator from the text of a citation suffix. For example,
/// `, p. 42, and more` gives the label `page`, the locator `42` and the
/// suffix `, and more`. A suffix with no locator stays as it is.
pub(crate) fn split_locator(suffix: &str) -> Locator<'_> {
    let none = Locator {
        label: None,
        locator: None,
        suffix,
    };
    let trimmed = suffix.trim_start();
    let (comma, text) = match trimmed.strip_prefix(',') {
        Some(rest) => (true, rest.trim_start()),
        None => (false, trimmed),
    };
    let (first, after_first) = split_word(text);
    let (label, token, after) = match label_of(first) {
        Some(label) => {
            let (token, after) = split_word(after_first.trim_start());
            (Some(label), token, after)
        }
        None if comma && first.starts_with(|ch: char| ch.is_ascii_digit()) => {
            (None, first, after_first)
        }
        None => return none,
    };
    let locator = token.trim_end_matches([',', ';']);
    if locator.is_empty() {
        return none;
    }
    // The punctuation after the locator starts the rest of the suffix.
    let end = token.len() - locator.len();
    let rest_start = suffix.len() - after.len() - end;
    Locator {
        label,
        locator: Some(locator),
        suffix: &suffix[rest_start..],
    }
}

/// Splits the first word, up to white space, from `text`.
fn split_word(text: &str) -> (&str, &str) {
    let end = text.find(char::is_whitespace).unwrap_or(text.len());
    text.split_at(end)
}

/// The text of one citation that the writer puts in a field.
pub(crate) struct CitationText<'a> {
    pub(crate) citation: &'a Citation,
    pub(crate) prefix: String,
    pub(crate) suffix: String,
}

/// Returns the CSL JSON of each reference in the `references` metadata
/// field, by `id`, as compact JSON. The writer puts it in the `itemData` of
/// a citation item, so that Zotero and the DOCX reader get the reference.
pub(crate) fn item_data(meta: &Meta, context: &mut Context) -> HashMap<String, String> {
    let mut out = HashMap::new();
    let Some(references) = meta.get("references") else {
        return out;
    };
    let mut doc = Pandoc::default();
    doc.meta.insert("references", references.clone());
    let Some(Writer::Text(writer)) = weavon_citeproc::csljson::writer("csljson") else {
        return out;
    };
    let Ok(json) = writer.write(&doc, &WriterOptions::default(), context) else {
        return out;
    };
    let Ok(tape) = parse_value(&json, context.limits.max_nesting_depth) else {
        return out;
    };
    for item in tape.root().items() {
        if let Some(id) = item.lookup("id").and_then(|id| id.as_str()) {
            out.entry(id.to_owned())
                .or_insert_with(|| item.to_compact_json());
        }
    }
    out
}

/// Returns the instruction of a Zotero citation field:
/// `ADDIN ZOTERO_ITEM CSL_CITATION {…}`. `item_data` gives the CSL JSON of
/// a reference, when the document has it. `display` is the visible text of
/// the citation.
pub(crate) fn encode(
    citation_id: &str,
    citations: &[CitationText<'_>],
    display: &str,
    item_data: &dyn Fn(&str) -> Option<String>,
) -> String {
    let mut writer = JsonWriter::new();
    writer.object(|w| {
        w.field_str("citationID", citation_id);
        w.field("properties", |w| {
            w.object(|w| {
                w.field_str("formattedCitation", display)
                    .field_str("plainCitation", display)
                    .field("noteIndex", |w| {
                        w.i64(0);
                    });
            });
        });
        w.field("citationItems", |w| {
            w.array(|w| {
                for text in citations {
                    w.item(|w| {
                        w.object(|w| citation_item(w, text, item_data));
                    });
                }
            });
        });
        w.field_str("schema", SCHEMA);
    });
    format!("ADDIN ZOTERO_ITEM CSL_CITATION {}", writer.into_string())
}

/// Writes the fields of one item of `citationItems`.
fn citation_item(
    w: &mut JsonWriter,
    text: &CitationText<'_>,
    item_data: &dyn Fn(&str) -> Option<String>,
) {
    let id = text.citation.id.as_str();
    w.field_str("id", id);
    if let Some(data) = item_data(id) {
        w.field("itemData", |w| {
            w.raw(&data);
        });
    }
    let split = split_locator(&text.suffix);
    if let Some(locator) = split.locator {
        w.field_str("locator", locator);
        if let Some(label) = split.label {
            w.field_str("label", label);
        }
    }
    if !text.prefix.is_empty() {
        w.field_str("prefix", &text.prefix);
    }
    if !split.suffix.is_empty() {
        w.field_str("suffix", split.suffix);
    }
    match text.citation.mode {
        CitationMode::SuppressAuthor => {
            w.field("suppress-author", |w| {
                w.bool(true);
            });
        }
        CitationMode::AuthorInText => {
            w.field("author-only", |w| {
                w.bool(true);
            });
        }
        CitationMode::NormalCitation => {}
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn locators_split_from_the_suffix() {
        let cases = [
            (", p. 42", Some("page"), Some("42"), ""),
            (
                ", pp. 42-45, and more",
                Some("page"),
                Some("42-45"),
                ", and more",
            ),
            (
                ", chap. 3 and more",
                Some("chapter"),
                Some("3"),
                " and more",
            ),
            (" sec. 2", Some("section"), Some("2"), ""),
            (", 42", None, Some("42"), ""),
            (", and more", None, None, ", and more"),
            (" 42", None, None, " 42"),
            (", p.", None, None, ", p."),
            ("", None, None, ""),
        ];
        for (suffix, label, locator, rest) in cases {
            assert_eq!(
                split_locator(suffix),
                Locator {
                    label,
                    locator,
                    suffix: rest
                },
                "{suffix:?}"
            );
        }
    }

    #[test]
    fn short_labels_follow_the_locator_count() {
        assert_eq!(short_label("page", "4"), "p.");
        assert_eq!(short_label("page", "4-6"), "pp.");
        assert_eq!(short_label("chapter", "3"), "chap.");
        assert_eq!(short_label("custom", "3"), "custom");
    }

    #[test]
    fn pandoc_rules_are_strict_and_case_sensitive() {
        let parse_pandoc = |json: &str| parse(json, 64, Rules::Pandoc);
        assert!(
            parse_pandoc(r#"addin ZOTERO_ITEM CSL_CITATION {"citationItems":[{"id":"a"}]}"#)
                .is_none()
        );
        assert!(parse_pandoc(r#"ADDIN ZOTERO_ITEM CSL_CITATION {"citationItems":[{"id":"a","suppress-author":1}]}"#).is_none());
        assert!(
            parse_pandoc(r#"ADDIN ZOTERO_ITEM CSL_CITATION {"citationItems":[{"id":"a"}]} x"#)
                .is_none()
        );
        assert!(
            parse_pandoc(
                r#"ADDIN ZOTERO_ITEM CSL_CITATION {"citationID":5,"citationItems":[{"id":"a"}]}"#
            )
            .is_none()
        );
        let items =
            parse_pandoc(r#" ADDIN  CSL_CITATION [{"id":1e3,"locator":0.1,"author-only":true}] "#)
                .unwrap();
        assert_eq!(items[0].id.as_str(), "1000");
        assert_eq!(items[0].locator.as_deref(), Some("0.1"));
        assert_eq!(items[0].mode, CitationMode::AuthorInText);
    }

    #[test]
    fn native_rules_accept_what_word_add_ins_write() {
        let items = parse(
            r#"addin csl_citation {"citationItems":[{"itemData":{"id":"b","type":"book"},"suppress-author":1}]} junk"#,
            64,
            Rules::Native,
        )
        .unwrap();
        assert_eq!(items[0].id.as_str(), "b");
        assert_eq!(items[0].mode, CitationMode::SuppressAuthor);
        assert!(
            parse(
                "ADDIN CSL_CITATION {\"citationItems\":[{\"id\":",
                64,
                Rules::Native
            )
            .is_none()
        );
        let deep = format!("ADDIN CSL_CITATION {}", "[".repeat(100) + &"]".repeat(100));
        assert!(parse(&deep, 64, Rules::Native).is_none());
        let large = format!(
            "ADDIN CSL_CITATION {{\"citationItems\":[{{\"id\":\"{}\"}}]}}",
            "a".repeat(MAX_INSTRUCTION_BYTES)
        );
        assert!(parse(&large, 64, Rules::Native).is_none());
    }
}

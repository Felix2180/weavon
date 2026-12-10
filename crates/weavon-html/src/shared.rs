//! Utilities that other writers can also use: HTML escaping and image
//! dimensions.

use std::borrow::Cow;

use weavon_layout::{Doc, Sink, literal, literal_static, space};

pub use weavon_core::shared::{Dimension, Unit, show_fixed};

/// Makes a document from text. Each newline in the text is a forced line break.
pub fn lit(text: &str) -> Doc {
    literal(text)
}

/// Makes a document from static text without an allocation.
pub fn lit_static(text: &'static str) -> Doc {
    literal_static(text)
}

/// Makes a document from text in which a single space is a breakable space
/// and each newline is a forced line break. A run of two or more spaces stays
/// literal text, as in Pandoc.
pub fn words(text: &str) -> Doc {
    let mut doc = Doc::default();
    for (line_index, line) in text.split('\n').enumerate() {
        if line_index > 0 {
            doc += literal_static("\n");
        }
        let mut rest = line;
        while !rest.is_empty() {
            let run = rest.len() - rest.trim_start_matches(' ').len();
            let end = match run {
                0 => rest.find(' ').unwrap_or(rest.len()),
                1 => 0,
                _ => run,
            };
            if end == 0 {
                doc += space();
                rest = &rest[1..];
            } else {
                doc += literal(&rest[..end]);
                rest = &rest[end..];
            }
        }
    }
    doc
}

/// Writes text as [`words`] makes it, into a layout sink.
pub(crate) fn write_words(out: &mut Sink, text: &str) {
    for (line_index, line) in text.split('\n').enumerate() {
        if line_index > 0 {
            out.newline();
        }
        let mut rest = line;
        while !rest.is_empty() {
            let run = rest.len() - rest.trim_start_matches(' ').len();
            let end = match run {
                0 => rest.find(' ').unwrap_or(rest.len()),
                1 => 0,
                _ => run,
            };
            if end == 0 {
                out.space();
                rest = &rest[1..];
            } else {
                out.text(&rest[..end]);
                rest = &rest[end..];
            }
        }
    }
}

/// Escapes `&`, `<` and `>` for HTML text content.
pub fn escape_text(text: &str, ascii: bool) -> String {
    escape(text, ascii, false)
}

/// Escapes `&`, `<`, `>`, `"` and `'` for an HTML attribute value.
pub fn escape_attribute(text: &str, ascii: bool) -> String {
    escape(text, ascii, true)
}

/// Returns `true` when HTML5 writes `name` without a `data-` prefix.
pub fn is_html5_attribute_name(name: &str) -> bool {
    crate::attributes::is_html5_attribute_name(name)
}

/// Escapes an attribute value as [`escape_attribute`] does without `ascii`.
/// Text without a character to escape needs no copy.
pub(crate) fn escape_attribute_borrowed(text: &str) -> Cow<'_, str> {
    match text
        .bytes()
        .position(|byte| matches!(byte, b'&' | b'<' | b'>' | b'"' | b'\''))
    {
        Some(first) => Cow::Owned(escape_from(text, first, false, true)),
        None => Cow::Borrowed(text),
    }
}

/// Escapes text content as [`escape_text`] does without `ascii`. Text
/// without `&`, `<` and `>` needs no copy.
pub(crate) fn escape_text_borrowed(text: &str) -> Cow<'_, str> {
    match text
        .bytes()
        .position(|byte| matches!(byte, b'&' | b'<' | b'>'))
    {
        Some(first) => Cow::Owned(escape_from(text, first, false, false)),
        None => Cow::Borrowed(text),
    }
}

/// Copies each run of bytes that needs no escape in one step.
fn escape(text: &str, ascii: bool, attribute: bool) -> String {
    escape_from(text, 0, ascii, attribute)
}

/// Escapes `text`, starting the markup scan at byte index `first` (all bytes
/// before `first` contain no markup characters).
fn escape_from(text: &str, first: usize, ascii: bool, attribute: bool) -> String {
    let mut out = String::with_capacity(text.len() + 8);
    let mut start = 0;
    for (offset, &byte) in text.as_bytes()[first..].iter().enumerate() {
        let reference = match byte {
            b'&' => "&amp;",
            b'<' => "&lt;",
            b'>' => "&gt;",
            b'"' if attribute => "&quot;",
            b'\'' if attribute => "&#39;",
            _ => continue,
        };
        let index = first + offset;
        push_text(&mut out, &text[start..index], ascii);
        out.push_str(reference);
        start = index + 1;
    }
    push_text(&mut out, &text[start..], ascii);
    out
}

/// Appends text that has no markup characters. With `ascii`, each
/// character outside ASCII becomes a character reference.
fn push_text(out: &mut String, text: &str, ascii: bool) {
    if !ascii || text.is_ascii() {
        out.push_str(text);
        return;
    }
    let bytes = text.as_bytes();
    let mut start = 0;
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] < 0x80 {
            i += 1;
        } else {
            out.push_str(&text[start..i]);
            let ch = text[i..].chars().next().unwrap_or('\0');
            push_char_reference(out, ch);
            i += ch.len_utf8();
            start = i;
        }
    }
    out.push_str(&text[start..]);
}

fn push_char_reference(out: &mut String, c: char) {
    use std::fmt::Write;
    let _ = write!(out, "&#x{:X};", u32::from(c));
}

/// Returns `true` when HTML5 permits the attribute name without a `data-`
/// prefix, as in <!-- fact:pandoc_version -->Pandoc 3.14<!-- /fact -->: a name of the HTML5 attribute list, or a name
/// that starts with `data-` or `aria-` or that contains a `:`.
pub fn is_html5_attribute(key: &str) -> bool {
    key.starts_with("data-")
        || key.starts_with("aria-")
        || key.contains(':')
        || crate::attributes::is_html5_attribute_name(key)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn single_spaces_break_and_space_runs_stay() {
        // <!-- fact:pandoc_version -->Pandoc 3.14<!-- /fact --> with --columns=5: "aaa   bbbZ" does not break; " lead" and "trail " break.
        assert_eq!(words("aaa   bbb").render(Some(5)), "aaa   bbb");
        assert_eq!(words("trail x").render(Some(5)), "trail\nx");
        assert_eq!(words("a\nb").render(None), "a\nb");
        assert_eq!(lit("x").render(None), "x");
    }

    #[test]
    fn escapes_text_and_attributes() {
        assert_eq!(escape_text("<a> & \"'", false), "&lt;a&gt; &amp; \"'");
        assert_eq!(
            escape_attribute("<a> & \"'", false),
            "&lt;a&gt; &amp; &quot;&#39;"
        );
        assert_eq!(escape_text("é©", true), "&#xE9;&#xA9;");
        assert_eq!(escape_attribute("é", true), "&#xE9;");
        assert_eq!(escape_attribute("é", false), "é");
    }
}

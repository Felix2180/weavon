//! The losses of the DOCX, PPTX and ODT readers.
//!
//! The scan counts XML elements in the parts of the package. It does not
//! parse the XML, so it is fast, and a broken part gives no event.

use weavon_core::{Limits, ReaderOptions};

use super::LossEvent;

#[cfg(feature = "format-office")]
pub(super) fn scan(
    bytes: &[u8],
    format: &str,
    reader_options: &ReaderOptions,
    limits: &Limits,
) -> Vec<LossEvent> {
    use weavon_archive::zip::{Archive, ArchiveLimits};

    let Ok(mut archive) = Archive::open(bytes, ArchiveLimits::from_limits(limits)) else {
        return Vec::new();
    };
    let names: Vec<String> = archive
        .entry_names()
        .into_iter()
        .map(str::to_owned)
        .collect();
    let mut part = |name: &str| -> Option<String> {
        let bytes = archive.read(name).ok()??;
        Some(String::from_utf8_lossy(&bytes).into_owned())
    };
    match format {
        "docx" => rules::docx(&mut part, reader_options),
        "pptx" => rules::pptx(&mut part, &names),
        "odt" => rules::odt(&mut part),
        _ => Vec::new(),
    }
}

#[cfg(not(feature = "format-office"))]
pub(super) fn scan(_: &[u8], _: &str, _: &ReaderOptions, _: &Limits) -> Vec<LossEvent> {
    Vec::new()
}

/// The rules of each package format. They take the text of a part by name.
#[cfg_attr(not(feature = "format-office"), allow(dead_code))]
pub(super) mod rules {
    use std::collections::BTreeSet;

    use weavon_core::{Extension, ReaderOptions, TrackChanges};

    use crate::audit::{LossCategory, LossEvent, LossOrigin, LossSeverity};

    fn event(
        code: &str,
        severity: LossSeverity,
        category: LossCategory,
        part: &str,
        count: usize,
        message: String,
    ) -> LossEvent {
        LossEvent::new(code, severity, category, LossOrigin::Reader, message)
            .with_subject(part.to_owned())
            .with_count(u32::try_from(count).unwrap_or(u32::MAX))
    }

    /// Returns the number of start tags of `name` in `xml`: `<name` with a
    /// space, `>` or `/` after it.
    pub(crate) fn count_elements(xml: &str, name: &str) -> usize {
        let open = format!("<{name}");
        xml.match_indices(&open)
            .filter(|(at, _)| {
                matches!(
                    xml.as_bytes().get(at + open.len()),
                    Some(b' ' | b'>' | b'/' | b'\t' | b'\n' | b'\r')
                )
            })
            .count()
    }

    /// Returns the values of the attribute `attribute` of each `name`
    /// element, for example the `w:val` of each `w:pStyle`.
    fn attribute_values(xml: &str, name: &str, attribute: &str) -> BTreeSet<String> {
        let open = format!("<{name} ");
        let key = format!("{attribute}=\"");
        let mut values = BTreeSet::new();
        for (at, _) in xml.match_indices(&open) {
            let rest = &xml[at + open.len()..];
            let tag = &rest[..rest.find('>').unwrap_or(rest.len())];
            if let Some(start) = tag.find(&key) {
                let value = &tag[start + key.len()..];
                if let Some(end) = value.find('"') {
                    values.insert(value[..end].to_owned());
                }
            }
        }
        values
    }

    /// Returns the identifiers of the styles with `w:customStyle="1"`.
    fn custom_styles(styles: &str) -> BTreeSet<String> {
        let mut ids = BTreeSet::new();
        for (at, _) in styles.match_indices("<w:style ") {
            let rest = &styles[at..];
            let tag = &rest[..rest.find('>').unwrap_or(rest.len())];
            if !tag.contains("w:customStyle=\"1\"") && !tag.contains("w:customStyle=\"true\"") {
                continue;
            }
            if let Some(start) = tag.find("w:styleId=\"") {
                let value = &tag[start + "w:styleId=\"".len()..];
                if let Some(end) = value.find('"') {
                    ids.insert(value[..end].to_owned());
                }
            }
        }
        ids
    }

    /// The drawing elements of a part that the readers drop or flatten.
    fn drawings(xml: &str, part: &str, events: &mut Vec<LossEvent>) {
        let text_boxes = count_elements(xml, "w:txbxContent")
            + count_elements(xml, "wps:txbx")
            + count_elements(xml, "draw:text-box");
        if text_boxes > 0 {
            events.push(event(
                "office-text-box-flattened",
                LossSeverity::Flattened,
                LossCategory::OfficeElement,
                part,
                text_boxes,
                format!(
                    "{text_boxes} text box(es) in {part}: the text stays, but the box, its position and its frame go"
                ),
            ));
        }
        let smart_art = count_elements(xml, "dgm:relIds");
        if smart_art > 0 {
            events.push(event(
                "office-smartart-dropped",
                LossSeverity::Dropped,
                LossCategory::OfficeElement,
                part,
                smart_art,
                format!("{smart_art} SmartArt diagram(s) in {part} are not in the output"),
            ));
        }
        let charts = count_elements(xml, "c:chart");
        if charts > 0 {
            events.push(event(
                "office-chart-dropped",
                LossSeverity::Dropped,
                LossCategory::OfficeElement,
                part,
                charts,
                format!("{charts} chart(s) in {part} are not in the output"),
            ));
        }
        // A shape with a text box is a text box. The other shapes, the
        // VML shapes that are not images and the custom shapes go.
        let shapes = count_elements(xml, "wps:wsp").saturating_sub(count_elements(xml, "wps:txbx"))
            + count_elements(xml, "v:rect")
            + count_elements(xml, "v:oval")
            + count_elements(xml, "v:line")
            + count_elements(xml, "draw:custom-shape")
            + count_elements(xml, "p:cxnSp");
        if shapes > 0 {
            events.push(event(
                "office-shape-dropped",
                LossSeverity::Dropped,
                LossCategory::OfficeElement,
                part,
                shapes,
                format!("{shapes} drawing shape(s) in {part} are not in the output"),
            ));
        }
    }

    pub(crate) fn docx(
        part: &mut dyn FnMut(&str) -> Option<String>,
        options: &ReaderOptions,
    ) -> Vec<LossEvent> {
        let mut events = Vec::new();
        let document_part = "word/document.xml";
        let Some(document) = part(document_part) else {
            return events;
        };
        drawings(&document, document_part, &mut events);
        if options.track_changes != TrackChanges::AllChanges {
            let changes = count_elements(&document, "w:ins")
                + count_elements(&document, "w:del")
                + count_elements(&document, "w:moveFrom")
                + count_elements(&document, "w:moveTo");
            if changes > 0 {
                let kept = if options.track_changes == TrackChanges::RejectChanges {
                    "the old text"
                } else {
                    "the new text"
                };
                events.push(event(
                    "office-tracked-change-dropped",
                    LossSeverity::Dropped,
                    LossCategory::TrackedChange,
                    document_part,
                    changes,
                    format!(
                        "{changes} tracked change(s): the output keeps only {kept}, without the authors and dates (use --track-changes=all to keep them)"
                    ),
                ));
            }
            let comments_part = "word/comments.xml";
            let comments = part(comments_part)
                .map(|xml| count_elements(&xml, "w:comment"))
                .unwrap_or(0);
            if comments > 0 {
                events.push(event(
                    "office-comment-dropped",
                    LossSeverity::Dropped,
                    LossCategory::Comment,
                    comments_part,
                    comments,
                    format!(
                        "{comments} comment(s) are not in the output (use --track-changes=all to keep them)"
                    ),
                ));
            }
        }
        if !options.extensions.contains(Extension::Styles)
            && let Some(styles) = part("word/styles.xml")
        {
            let custom = custom_styles(&styles);
            let used: Vec<String> = attribute_values(&document, "w:pStyle", "w:val")
                .into_iter()
                .chain(attribute_values(&document, "w:rStyle", "w:val"))
                .filter(|id| custom.contains(id))
                .collect();
            if !used.is_empty() {
                events.push(event(
                    "office-custom-style-flattened",
                    LossSeverity::Flattened,
                    LossCategory::Style,
                    "word/styles.xml",
                    used.len(),
                    format!(
                        "{} custom style(s) go: {} (use -f docx+styles to keep them as custom-style attributes)",
                        used.len(),
                        used.join(", ")
                    ),
                ));
            }
        }
        events
    }

    pub(crate) fn pptx(
        part: &mut dyn FnMut(&str) -> Option<String>,
        names: &[String],
    ) -> Vec<LossEvent> {
        let mut events = Vec::new();
        let mut comments = 0;
        for name in names {
            let slide = name.starts_with("ppt/slides/slide") && name.ends_with(".xml");
            let comment = name.starts_with("ppt/comments/") && name.ends_with(".xml");
            if !slide && !comment {
                continue;
            }
            let Some(xml) = part(name) else {
                continue;
            };
            if slide {
                drawings(&xml, name, &mut events);
            } else {
                comments += count_elements(&xml, "p:cm");
            }
        }
        if comments > 0 {
            events.push(event(
                "office-comment-dropped",
                LossSeverity::Dropped,
                LossCategory::Comment,
                "ppt/comments",
                comments,
                format!("{comments} slide comment(s) are not in the output"),
            ));
        }
        events
    }

    pub(crate) fn odt(part: &mut dyn FnMut(&str) -> Option<String>) -> Vec<LossEvent> {
        let mut events = Vec::new();
        let content_part = "content.xml";
        let Some(content) = part(content_part) else {
            return events;
        };
        drawings(&content, content_part, &mut events);
        let comments = count_elements(&content, "office:annotation");
        if comments > 0 {
            events.push(event(
                "office-comment-dropped",
                LossSeverity::Dropped,
                LossCategory::Comment,
                content_part,
                comments,
                format!("{comments} comment(s) are not in the output"),
            ));
        }
        let changes = count_elements(&content, "text:changed-region");
        if changes > 0 {
            events.push(event(
                "office-tracked-change-dropped",
                LossSeverity::Dropped,
                LossCategory::TrackedChange,
                content_part,
                changes,
                format!("{changes} tracked change(s) are not in the output"),
            ));
        }
        events
    }
}

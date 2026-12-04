use std::collections::{BTreeMap, HashSet};
use std::fmt::Write;

use weavon_archive::xml::{self, XmlElement, XmlNode};
use weavon_ast::{Meta, MetaValue};
use weavon_citeproc::{Lang, parse_lang};
use weavon_core::shared::civil_date;
use weavon_core::shared::stringify;
use weavon_core::{Context, Error, LogMessage, Result, WriterOptions};
use weavon_highlight::{Style, TokenType};

use super::package::{MIME, parse_xml};
use super::{attribute, escaped, show};
use crate::ns::{self, OFFICE, STYLE, is_el};

pub(super) const XML: &str = "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n";

pub(super) const XLINK: &str = "http://www.w3.org/1999/xlink";
pub(super) const OOO: &str = "http://openoffice.org/2004/office";
const GRDDL: &str = "http://www.w3.org/2003/g/data-view#";

/// Writes `meta.xml` with one line for each element, as Pandoc does.
pub(super) fn meta_xml(meta: &Meta, stamp: i64) -> String {
    let mut out = format!(
        "{XML}<office:document-meta xmlns:office=\"{OFFICE}\" xmlns:xlink=\"{XLINK}\" xmlns:dc=\"{}\" xmlns:meta=\"{}\" xmlns:ooo=\"{OOO}\" xmlns:grddl=\"{GRDDL}\" office:version=\"1.3\">\n  <office:meta>\n",
        ns::DC,
        ns::META
    );
    for element in metadata(meta, stamp) {
        let _ = writeln!(out, "    {element}");
    }
    out.push_str("  </office:meta>\n</office:document-meta>");
    out
}

/// Joins the parts of an ODT package into one flat document, as Pandoc does.
/// The root has the attributes and namespace declarations of all parts in
/// the order of their names. The sections of `content.xml` come first in
/// each section, then the elements of the same section in `styles.xml`.
pub(super) fn flat_document(content: XmlElement, styles: &XmlElement, meta: XmlElement) -> String {
    let mut attributes = BTreeMap::new();
    for root in [&content, styles, &meta] {
        for (prefix, uri) in &root.ns_decls {
            let name = prefix
                .as_ref()
                .map_or_else(|| "xmlns".to_owned(), |prefix| format!("xmlns:{prefix}"));
            attributes.entry(name).or_insert_with(|| uri.to_string());
        }
        for (name, value) in &root.attrs {
            attributes
                .entry(qualified_name(name))
                .or_insert_with(|| value.to_string());
        }
    }
    let office = content
        .name
        .prefix
        .as_ref()
        .map(|prefix| prefix.to_string())
        .or_else(|| {
            attributes.iter().find_map(|(name, uri)| {
                name.strip_prefix("xmlns:")
                    .filter(|_| uri == OFFICE)
                    .map(str::to_owned)
            })
        })
        .unwrap_or_else(|| {
            attributes.insert("xmlns:odf".into(), OFFICE.into());
            "odf".into()
        });
    attributes
        .entry(format!("{office}:mimetype"))
        .or_insert_with(|| MIME.into());
    let root = match &content.name.prefix {
        Some(prefix) => format!("{prefix}:document"),
        None => "document".into(),
    };

    let section = |root: &XmlElement, name: &str| {
        root.elements()
            .find(|element| is_el(element, OFFICE, name))
            .cloned()
    };
    let mut sections = vec![
        meta.elements()
            .find(|element| is_el(element, OFFICE, "meta"))
            .cloned(),
    ];
    for name in [
        "font-face-decls",
        "styles",
        "automatic-styles",
        "master-styles",
    ] {
        sections.push(match (section(&content, name), section(styles, name)) {
            (Some(mut generated), Some(inherited)) => {
                let fonts: HashSet<String> = generated
                    .elements()
                    .filter_map(|font| font.attr(STYLE, "name").map(str::to_owned))
                    .collect();
                generated.children.extend(
                    inherited
                        .elements()
                        .filter(|element| {
                            name != "font-face-decls"
                                || element
                                    .attr(STYLE, "name")
                                    .is_none_or(|font| !fonts.contains(font))
                        })
                        .cloned()
                        .map(XmlNode::Element),
                );
                Some(generated)
            }
            (generated, inherited) => generated.or(inherited),
        });
    }
    let merged = [
        "meta",
        "font-face-decls",
        "styles",
        "automatic-styles",
        "master-styles",
    ];
    let rest = content
        .elements()
        .filter(|element| !merged.iter().any(|name| is_el(element, OFFICE, name)))
        .cloned()
        .map(Some);

    let mut out = format!("{}<{root}", show::DECLARATION);
    for (name, value) in &attributes {
        let _ = write!(out, " {name}=\"");
        show::escape(&mut out, value);
        out.push('"');
    }
    out.push('>');
    for element in sections.into_iter().chain(rest).flatten() {
        show::element(&mut out, &element);
    }
    let _ = write!(out, "</{root}>");
    out
}

fn qualified_name(name: &xml::QName) -> String {
    match &name.prefix {
        Some(prefix) => format!("{prefix}:{}", name.local),
        None => name.local.to_string(),
    }
}

pub(super) fn document_language(meta: &Meta, context: &mut Context) -> Option<Lang> {
    let value = meta.0.get("lang").and_then(meta_text)?;
    match parse_lang(&value) {
        Ok(lang) => Some(lang),
        Err(_) => {
            context.report(LogMessage::InvalidLang(value.into()));
            None
        }
    }
}

fn localize_styles(element: &mut xml::XmlElement, lang: &Lang) {
    if is_el(element, STYLE, "text-properties") {
        for (name, value) in &mut element.attrs {
            if name.ns.as_deref() == Some(ns::FO) {
                match name.local.as_str() {
                    "language" => value.replace_range(.., &lang.language),
                    "country" => value.replace_range(.., lang.region.as_deref().unwrap_or("")),
                    _ => {}
                }
            }
        }
    }
    for child in &mut element.children {
        if let XmlNode::Element(child) = child {
            localize_styles(child, lang);
        }
    }
}

pub(super) fn styles_xml(
    reference: Option<Vec<u8>>,
    options: &WriterOptions,
    lang: Option<&Lang>,
    context: &Context,
) -> Result<String> {
    let reference = reference
        .map(String::from_utf8)
        .transpose()
        .map_err(|error| Error::Xml {
            file: "'styles.xml'".into(),
            message: error.to_string().into(),
        })?;
    let additions = extra_styles(options);
    if let Some(reference) = reference {
        let mut root = parse_xml(&reference, "styles.xml", context)?.root;
        if let Some(lang) = lang {
            localize_styles(&mut root, lang);
        }
        let index =
            match root.children.iter().position(
                |node| matches!(node, XmlNode::Element(el) if is_el(el, OFFICE, "styles")),
            ) {
                Some(index) => index,
                None => {
                    let root_xml = format!("<office:styles xmlns:office=\"{OFFICE}\" />");
                    root.children.insert(
                        0,
                        XmlNode::Element(parse_xml(&root_xml, "styles.xml", context)?.root),
                    );
                    0
                }
            };
        if let Some(XmlNode::Element(styles)) = root.children.get_mut(index) {
            // Pandoc appends the styles also when the reference has a style
            // of the same name.
            for definition in additions {
                let definition = definition.replacen(
                    "<style:style",
                    &format!(
                        "<style:style xmlns:style=\"{STYLE}\" xmlns:fo=\"{}\"",
                        ns::FO
                    ),
                    1,
                );
                let mut element = parse_xml(&definition, "styles.xml", context)?.root;
                // The declarations only serve the parse: the root of the
                // reference declares these prefixes.
                element.ns_decls.clear();
                styles.children.push(XmlNode::Element(element));
            }
        }
        let mut out = show::DECLARATION.to_owned();
        show::element(&mut out, &root);
        return Ok(out);
    }

    let mut out = default_styles(lang, context.compat_mode().is_native());
    for style in additions {
        out.push_str(&style);
    }
    out.push_str("</office:styles><office:automatic-styles><style:page-layout style:name=\"PageLayout\"><style:page-layout-properties fo:page-width=\"21cm\" fo:page-height=\"29.7cm\" fo:margin=\"2cm\" style:print-orientation=\"portrait\" /></style:page-layout></office:automatic-styles><office:master-styles><style:master-page style:name=\"Standard\" style:page-layout-name=\"PageLayout\" /></office:master-styles></office:document-styles>");
    Ok(out)
}

fn native_paragraph(name: &str) -> &'static str {
    match name {
        "Title" => {
            r##"<style:paragraph-properties fo:keep-with-next="always" fo:margin-bottom="0.18in" /><style:text-properties fo:font-size="32pt" fo:font-weight="bold" fo:color="#17344a" />"##
        }
        "Subtitle" => r##"<style:text-properties fo:font-size="16pt" fo:color="#4e6577" />"##,
        "Quotations" => {
            r##"<style:paragraph-properties fo:margin-left="0.25in" fo:border-left="1.5pt solid #7497a6" fo:padding-left="0.12in" />"##
        }
        "Preformatted_20_Text" => {
            r##"<style:paragraph-properties fo:background-color="#f0f4f7" fo:padding="0.10in" fo:line-height="120%" /><style:text-properties style:font-name="Courier New" fo:font-size="10pt" />"##
        }
        "Table_20_Heading" => {
            r##"<style:paragraph-properties fo:margin-bottom="0in" /><style:text-properties fo:font-weight="bold" fo:color="#17344a" />"##
        }
        "Table_20_Contents" => r#"<style:paragraph-properties fo:margin-bottom="0in" />"#,
        "Footnote" | "Caption" | "TableCaption" => {
            r##"<style:text-properties fo:font-size="9pt" fo:color="#465d6e" />"##
        }
        "Horizontal_20_Line" => {
            r##"<style:paragraph-properties fo:border-bottom="0.5pt solid #a8bac7" />"##
        }
        _ => "",
    }
}

fn default_styles(lang: Option<&Lang>, native: bool) -> String {
    let mut out = format!(
        "{XML}<office:document-styles xmlns:office=\"{OFFICE}\" xmlns:style=\"{STYLE}\" xmlns:text=\"{}\" xmlns:fo=\"{}\" xmlns:svg=\"{}\" office:version=\"1.3\"><office:font-face-decls><style:font-face style:name=\"Courier New\" svg:font-family=\"'Courier New'\" style:font-pitch=\"fixed\" /></office:font-face-decls><office:styles>",
        ns::TEXT,
        ns::FO,
        ns::SVG
    );
    let language = lang.map_or_else(String::new, |lang| attribute("fo:language", &lang.language));
    if native || lang.is_some() {
        let country = lang.map_or_else(String::new, |lang| {
            attribute("fo:country", lang.region.as_deref().unwrap_or(""))
        });
        let locale = format!("{language}{country}");
        let (paragraph, typography) = if native {
            (
                r#"<style:paragraph-properties fo:line-height="128%" fo:margin-bottom="0.16in" />"#,
                r##" fo:font-family="Carlito" fo:font-size="11pt" fo:color="#233546""##,
            )
        } else {
            ("", "")
        };
        let _ = write!(
            out,
            "<style:default-style style:family=\"paragraph\">{paragraph}<style:text-properties{locale}{typography} /></style:default-style>"
        );
    }
    for (name, props) in [
        ("Emphasis", "fo:font-style=\"italic\""),
        ("Strong_20_Emphasis", "fo:font-weight=\"bold\""),
        ("Strikeout", "style:text-line-through-style=\"solid\""),
        ("Superscript", "style:text-position=\"super 58%\""),
        ("Subscript", "style:text-position=\"sub 58%\""),
        ("Source_20_Text", "style:font-name=\"Courier New\""),
        ("Definition", ""),
        (
            "Internet_20_link",
            "fo:color=\"#000080\" style:text-underline-style=\"solid\"",
        ),
        ("Numbering_20_Symbols", ""),
    ] {
        let lang = if name == "Source_20_Text" {
            language.as_str()
        } else {
            ""
        };
        let _ = write!(
            out,
            "<style:style style:name=\"{name}\" style:family=\"text\"><style:text-properties {props}{lang}/></style:style>"
        );
    }
    for name in [
        "Standard",
        "Text_20_body",
        "First_20_paragraph",
        "Title",
        "Subtitle",
        "Author",
        "Date",
        "Abstract",
        "Footnote",
        "Quotations",
        "Preformatted_20_Text",
        "Horizontal_20_Line",
        "Definition_20_Term",
        "Definition_20_Definition",
        "Definition_20_Term_20_Tight",
        "Definition_20_Definition_20_Tight",
        "Table_20_Contents",
        "Table_20_Heading",
        "List_20_Number",
        "List_20_Number_20_Tight",
        "List_20_Bullet",
        "List_20_Bullet_20_Tight",
        "Figure",
        "FigureWithCaption",
        "Caption",
        "FigureCaption",
        "TableCaption",
        "Contents_20_Heading",
    ] {
        let parent = if name == "FigureCaption" {
            " style:parent-style-name=\"Caption\""
        } else {
            ""
        };
        let _ = write!(
            out,
            "<style:style style:name=\"{name}\" style:family=\"paragraph\"{parent}>"
        );
        out.push_str(if native {
            native_paragraph(name)
        } else {
            match name {
                "Quotations" => "<style:paragraph-properties fo:margin-left=\"0.25in\" />",
                "Table_20_Heading" | "Title" => "<style:text-properties fo:font-weight=\"bold\" />",
                "Preformatted_20_Text" => {
                    "<style:text-properties style:font-name=\"Courier New\" />"
                }
                "Horizontal_20_Line" => {
                    "<style:paragraph-properties fo:border-bottom=\"0.5pt solid #000000\" />"
                }
                _ => "",
            }
        });
        out.push_str("</style:style>");
    }
    out.push_str("<style:style style:name=\"Formula\" style:family=\"graphic\" />");
    for level in 1..=10 {
        let properties = if native {
            let points = [24, 19, 16, 14, 13, 12, 12, 12, 12, 12][level - 1];
            format!(
                r##"<style:paragraph-properties fo:keep-with-next="always" fo:margin-top="0.23in" fo:margin-bottom="0.07in" /><style:text-properties fo:font-weight="bold" fo:font-size="{points}pt" fo:color="#17344a" />"##
            )
        } else {
            r#"<style:text-properties fo:font-weight="bold" />"#.to_owned()
        };
        let _ = write!(
            out,
            "<style:style style:name=\"Heading_20_{level}\" style:family=\"paragraph\" style:default-outline-level=\"{level}\">{properties}</style:style><style:style style:name=\"Contents_20_{level}\" style:family=\"paragraph\" />"
        );
    }
    for (name, kind, attrs) in [
        (
            "Numbering_20_1",
            "number",
            "style:num-format=\"1\" style:num-suffix=\".\"",
        ),
        ("List_20_1", "bullet", "text:bullet-char=\"•\""),
    ] {
        let _ = write!(out, "<text:list-style style:name=\"{name}\">");
        for level in 1..=10 {
            let indent = level * 5;
            let _ = write!(
                out,
                "<text:list-level-style-{kind} text:level=\"{level}\" {attrs}><style:list-level-properties text:space-before=\"{indent}mm\" text:min-label-width=\"5mm\" /></text:list-level-style-{kind}>"
            );
        }
        out.push_str("</text:list-style>");
    }
    out
}

/// Returns the styles that Pandoc adds to `styles.xml`: one text style for
/// each token type, in this order, when highlighting is on.
fn extra_styles(options: &WriterOptions) -> Vec<String> {
    let mut styles = Vec::new();
    let palette = options
        .highlight_theme
        .as_ref()
        .and_then(|file| std::str::from_utf8(&file.bytes).ok())
        .and_then(|value| Style::from_json(value).ok())
        .or_else(|| options.highlight_style.as_deref().and_then(Style::builtin));
    if let Some(palette) = palette {
        for kind in TokenType::ALL {
            let name = format!("{}Tok", kind.name());
            let style = palette.token_styles.get(&kind).copied().unwrap_or_default();
            let mut props = String::new();
            if let Some(color) = style.color.or(palette.default_color) {
                let _ = write!(props, " fo:color=\"{color}\"");
            }
            if let Some(color) = style.background {
                let _ = write!(props, " fo:background-color=\"{color}\"");
            }
            if style.italic {
                props.push_str(" fo:font-style=\"italic\"");
            }
            if style.bold {
                props.push_str(" fo:font-weight=\"bold\"");
            }
            if style.underline {
                props.push_str(" style:text-underline-style=\"solid\"");
            }
            styles.push(format!("<style:style style:name=\"{name}\" style:family=\"text\"><style:text-properties{props} /></style:style>"));
        }
    }
    styles
}

/// Returns the time of the ZIP entries and of the `meta.xml` dates.
///
/// [`Context::source_date_epoch`] comes first, so that two runs with the same
/// fixed time give the same bytes on each host clock. Compat mode then reads
/// the variable `SOURCE_DATE_EPOCH` as Pandoc does. Else the time is the
/// current time.
pub(super) fn timestamp(context: &mut Context) -> i64 {
    if let Some(seconds) = context.source_date_epoch() {
        return seconds;
    }
    let variable = if context.compat_mode().is_compat() {
        context
            .host()
            .environment_variable("SOURCE_DATE_EPOCH")
            .and_then(|value| value.parse().ok())
    } else {
        None
    };
    variable.unwrap_or_else(|| context.host().current_time().unix_seconds)
}

fn iso_time(unix_seconds: i64) -> String {
    let (year, month, day) = civil_date(unix_seconds.div_euclid(86_400));
    let seconds = unix_seconds.rem_euclid(86_400);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        seconds / 3600,
        seconds / 60 % 60,
        seconds % 60
    )
}

/// Returns the child elements of `office:meta`.
fn metadata(meta: &Meta, timestamp: i64) -> Vec<String> {
    let mut out = vec![format!(
        "<meta:generator>Pandoc/{}</meta:generator>",
        weavon_core::PANDOC_VERSION
    )];
    for (field, tag) in [
        ("title", "dc:title"),
        ("description", "dc:description"),
        ("subject", "dc:subject"),
        ("keywords", "meta:keyword"),
        ("lang", "dc:language"),
        ("author", "meta:initial-creator"),
        ("author", "dc:creator"),
    ] {
        let value = meta
            .0
            .get(field)
            .map(|field_value| match field_value {
                MetaValue::MetaList(values) if field == "keywords" => values
                    .iter()
                    .map(keyword_text)
                    .collect::<Vec<_>>()
                    .join(", "),
                _ if field == "keywords" => String::new(),
                MetaValue::MetaList(values) => values
                    .iter()
                    .filter_map(meta_text)
                    .collect::<Vec<_>>()
                    .join(if field == "author" { "; " } else { ", " }),
                _ => meta_text(field_value).unwrap_or_default(),
            })
            .unwrap_or_default();
        if field != "lang" || !value.is_empty() {
            out.push(format!("<{tag}>{}</{tag}>", escaped(&value)));
        }
    }
    let date = iso_time(timestamp);
    out.push(format!("<meta:creation-date>{date}</meta:creation-date>"));
    out.push(format!("<dc:date>{date}</dc:date>"));
    for (name, value) in &meta.0 {
        if matches!(
            name.as_str(),
            "title" | "description" | "subject" | "keywords" | "lang" | "author"
        ) {
            continue;
        }
        if let Some(value) = meta_text(value) {
            out.push(format!(
                "<meta:user-defined meta:name=\"{}\" meta:value-type=\"string\">{}</meta:user-defined>",
                escaped(name),
                escaped(&value)
            ));
        }
    }
    out
}

/// Pandoc writes only the text of `MetaInlines` and `MetaBlocks` keywords,
/// and keeps an empty place in the list for each other item.
fn keyword_text(value: &MetaValue) -> String {
    match value {
        MetaValue::MetaInlines(_) | MetaValue::MetaBlocks(_) => {
            meta_text(value).unwrap_or_default()
        }
        _ => String::new(),
    }
}

pub(super) fn meta_text(value: &MetaValue) -> Option<String> {
    match value {
        MetaValue::MetaString(value) => Some(value.to_string()),
        MetaValue::MetaBool(value) => Some(value.to_string()),
        MetaValue::MetaInlines(value) => Some((stringify(value)).into_string()),
        MetaValue::MetaBlocks(value) => {
            Some((weavon_core::shared::stringify_blocks(value)).into_string())
        }
        _ => None,
    }
}

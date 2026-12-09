use std::borrow::Cow;
use std::collections::HashSet;
use std::fmt::Write;

use weavon_archive::xml::XmlDoc;
use weavon_core::{Error, HighlightMethod, Result, WriterOptions};
use weavon_highlight::{Color, Registry, Style, TokenType};

use super::xml::{Budget, DECL, W, Xml, end_tag, start_tag, write_nodes};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    Paragraph,
    Character,
    Table,
}

impl Kind {
    fn name(self) -> &'static str {
        match self {
            Self::Paragraph => "paragraph",
            Self::Character => "character",
            Self::Table => "table",
        }
    }
}

pub(super) struct Styles {
    names: Vec<((Kind, String), String)>,
    ids: HashSet<String>,
    native: bool,
    used_highlighting: bool,
    pending_source_code: Option<(String, String)>,
    extra: Xml,
    theme: Option<Style>,
}

impl Styles {
    pub(super) fn new(
        reference: Option<&XmlDoc>,
        options: &WriterOptions,
        budget: &Budget,
        native: bool,
    ) -> Result<Self> {
        let mut styles = Self {
            names: Vec::new(),
            ids: HashSet::new(),
            native,
            used_highlighting: false,
            pending_source_code: None,
            extra: budget.xml(),
            theme: highlight_theme(options)?,
        };
        if let Some(reference) = reference {
            for element in reference.root.children_local("style") {
                let kind = match element.attr(W, "type") {
                    Some("paragraph") => Kind::Paragraph,
                    Some("character") => Kind::Character,
                    Some("table") => Kind::Table,
                    _ => continue,
                };
                if let Some(id) = element.attr(W, "styleId") {
                    styles.ids.insert(id.to_owned());
                    if native {
                        styles.set_name(kind, id.to_lowercase(), id.to_owned());
                    }
                    if let Some(name) = element
                        .child(W, "name")
                        .and_then(|name| name.attr(W, "val"))
                    {
                        styles.set_name(kind, name.to_lowercase(), id.to_owned());
                    }
                }
            }
        }
        let builtin_native = native && reference.is_none();
        for (id, name, properties) in
            triples(weavon_data::cold::get(weavon_data::cold::DOCX_STYLES_PARA))
        {
            let properties = if builtin_native {
                native_paragraph(id).unwrap_or(properties)
            } else {
                properties
            };
            if !builtin_native
                && id == "SourceCode"
                && let Some(theme) = &styles.theme
            {
                // Pandoc adds the highlighting paragraph style that a
                // reference lacks, linked to the verbatim character style.
                let link = styles
                    .get_name(Kind::Character, "verbatim char")
                    .map_or("VerbatimChar", String::as_str);
                let mut properties = budget.xml();
                properties.raw(r#"<w:link w:val=""#);
                properties.escaped(link);
                properties.raw(r#"" /><w:pPr><w:wordWrap w:val="off" />"#);
                if let Some(background) = theme.background_color {
                    let _ = write!(
                        properties,
                        r#"<w:shd w:val="clear" w:fill="{}" />"#,
                        color(background)
                    );
                }
                properties.raw("</w:pPr>");
                let properties = properties.into_string()?;
                let base = styles.id(Kind::Paragraph, "Normal").to_owned();
                let missing = !styles.ids.contains(styles.id(Kind::Paragraph, name));
                if native && missing {
                    styles.pending_source_code = Some((base, properties));
                } else {
                    styles.styled(Kind::Paragraph, id, name, Some(&base), &properties, missing);
                }
            } else {
                styles.standard(Kind::Paragraph, id, name, properties, reference.is_none());
                if !native && (id == "Title" || id == "Subtitle") {
                    styles.linked_character(id, name, properties, reference.is_none());
                }
            }
        }
        for level in 1..=10 {
            let outline = level - 1;
            let properties = if builtin_native {
                let size = [44, 34, 28, 26, 24, 22, 22, 22, 22, 22][outline];
                format!(
                    r#"<w:pPr><w:keepNext /><w:keepLines /><w:spacing w:before="300" w:after="100" /><w:outlineLvl w:val="{outline}" /></w:pPr><w:rPr><w:b /><w:bCs /><w:color w:val="17344A" /><w:sz w:val="{size}" /><w:szCs w:val="{size}" /></w:rPr>"#
                )
            } else {
                // Pandoc output shows levels 1 to 3 in 20, 16 and 14 points.
                // These styles have no heading colour, so the deeper levels
                // are bold.
                let run = match level {
                    1 => r#"<w:sz w:val="40" />"#,
                    2 => r#"<w:sz w:val="32" />"#,
                    3 => r#"<w:sz w:val="28" />"#,
                    _ => "<w:b />",
                };
                let link = if level < 10 {
                    format!(r#"<w:link w:val="Heading{level}Char" />"#)
                } else {
                    String::new()
                };
                format!(
                    r#"{link}<w:pPr><w:keepNext /><w:outlineLvl w:val="{outline}" /></w:pPr><w:rPr>{run}</w:rPr>"#
                )
            };
            let id = format!("Heading{level}");
            styles.standard(
                Kind::Paragraph,
                &id,
                &format!("heading {level}"),
                &properties,
                reference.is_none(),
            );
            if !native && level < 10 {
                styles.linked_character(
                    &id,
                    &format!("Heading {level}"),
                    &properties,
                    reference.is_none(),
                );
            }
        }
        if !native {
            styles.standard(
                Kind::Character,
                "DefaultParagraphFont",
                "Default Paragraph Font",
                "<w:semiHidden /><w:unhideWhenUsed />",
                reference.is_none(),
            );
        }
        for (id, name, properties) in
            triples(weavon_data::cold::get(weavon_data::cold::DOCX_STYLES_CHAR))
        {
            styles.standard(Kind::Character, id, name, properties, reference.is_none());
        }
        styles.standard(
            Kind::Table,
            "FigureTable",
            "Figure Table",
            "",
            reference.is_none(),
        );
        let table = if builtin_native {
            weavon_data::cold::get(weavon_data::cold::DOCX_STYLES_TABLE)
        } else {
            r#"<w:tblPr><w:tblBorders><w:top w:val="single" /><w:bottom w:val="single" /></w:tblBorders></w:tblPr>"#
        };
        styles.standard(Kind::Table, "Table", "Table", table, reference.is_none());
        budget.check()?;
        Ok(styles)
    }

    fn standard(&mut self, kind: Kind, id: &str, name: &str, properties: &str, fallback: bool) {
        self.styled(kind, id, name, None, properties, fallback);
    }

    fn styled(
        &mut self,
        kind: Kind,
        id: &str,
        name: &str,
        base: Option<&str>,
        properties: &str,
        fallback: bool,
    ) {
        let lower = name.to_lowercase();
        let resolved = self
            .get_name(kind, &lower)
            .cloned()
            .unwrap_or_else(|| id.to_owned());
        if fallback && self.ids.insert(resolved.clone()) {
            definition(
                &mut self.extra,
                kind,
                &resolved,
                name,
                base,
                properties,
                matches!(id, "Normal" | "DefaultParagraphFont"),
            );
        }
        self.set_name(kind, id.to_lowercase(), resolved.clone());
        self.set_name(kind, lower, resolved);
    }

    /// Defines the character style that Word links to the paragraph style
    /// `id`, with the run properties of `properties`.
    fn linked_character(&mut self, id: &str, name: &str, properties: &str, fallback: bool) {
        let run = properties
            .find("<w:rPr>")
            .map_or("", |start| &properties[start..]);
        self.styled(
            Kind::Character,
            &format!("{id}Char"),
            &format!("{name} Char"),
            Some("DefaultParagraphFont"),
            &format!(r#"<w:link w:val="{id}" />{run}"#),
            fallback,
        );
    }

    fn get_name(&self, kind: Kind, lower: &str) -> Option<&String> {
        self.names
            .iter()
            .find(|((k, n), _)| *k == kind && n == lower)
            .map(|(_, v)| v)
    }

    fn set_name(&mut self, kind: Kind, lower: String, value: String) {
        if let Some((_, existing)) = self
            .names
            .iter_mut()
            .find(|((k, n), _)| *k == kind && n == &lower)
        {
            *existing = value;
        } else {
            self.names.push(((kind, lower), value));
        }
    }

    pub(super) fn id<'a>(&'a self, kind: Kind, name: &'a str) -> &'a str {
        let lower = name.to_lowercase();
        self.get_name(kind, &lower).map_or(name, String::as_str)
    }

    pub(super) fn custom(&mut self, kind: Kind, name: &str, budget: &Budget) -> Result<String> {
        let lower = name.to_lowercase();
        if let Some(id) = self.get_name(kind, &lower) {
            return Ok(id.clone());
        }
        budget.charge(name.len())?;
        let stem = name.replace(' ', "");
        let mut id = stem.clone();
        let mut suffix = 1;
        while !self.ids.insert(id.clone()) {
            id = format!("{stem}{suffix}");
            suffix += 1;
        }
        let base = match kind {
            Kind::Paragraph => self.id(kind, "BodyText"),
            Kind::Character => self.id(kind, "BodyTextChar"),
            Kind::Table => self.id(kind, "Table"),
        }
        .to_owned();
        let properties = if kind == Kind::Character {
            ""
        } else {
            "<w:qFormat />"
        };
        definition(
            &mut self.extra,
            kind,
            &id,
            name,
            Some(&base),
            properties,
            false,
        );
        self.set_name(kind, lower, id.clone());
        Ok(id)
    }

    pub(super) fn source_code(&mut self) {
        if let Some((base, properties)) = self.pending_source_code.take() {
            self.styled(
                Kind::Paragraph,
                "SourceCode",
                "Source Code",
                Some(&base),
                &properties,
                true,
            );
        }
    }

    pub(super) fn block_quote_source_code(&mut self) {
        self.source_code();
        let id = "BlockQuoteSourceCode";
        if self.ids.contains(id) {
            return;
        }
        let base = self.id(Kind::Paragraph, "BlockText").to_owned();
        let properties = concat!(
            r#"<w:pPr><w:keepLines /><w:shd w:val="clear" w:fill="F0F4F7" />"#,
            r#"<w:spacing w:before="100" w:after="100" w:line="260" /><w:wordWrap w:val="off" /></w:pPr>"#,
            r#"<w:rPr><w:rFonts w:ascii="Consolas" w:hAnsi="Consolas" w:eastAsia="Consolas" w:cs="Consolas" />"#,
            r#"<w:color w:val="233546" /><w:sz w:val="19" /><w:szCs w:val="19" /></w:rPr>"#,
        );
        self.styled(
            Kind::Paragraph,
            id,
            "Block Quote Source Code",
            Some(&base),
            properties,
            true,
        );
    }

    pub(super) fn mark_highlighting(&mut self) {
        self.used_highlighting = true;
    }

    pub(super) fn additions(mut self, budget: &Budget) -> Result<String> {
        if self.used_highlighting {
            self.token_styles(budget)?;
        }
        self.extra.into_string()
    }

    pub(super) fn highlighting(&self) -> bool {
        self.theme.is_some()
    }

    pub(super) fn token(token: TokenType) -> String {
        weavon_data::concat2(token.name(), "Tok")
    }

    /// Adds a character style for each token type that the reference lacks.
    /// Pandoc adds all of them, in this order, when highlighting is on.
    fn token_styles(&mut self, budget: &Budget) -> Result<()> {
        let Some(theme) = &self.theme else {
            return Ok(());
        };
        let base = self.id(Kind::Character, "VerbatimChar").to_owned();
        for token in TokenType::ALL {
            let name = Self::token(token);
            if !self.ids.insert(name.clone()) {
                continue;
            }
            let style = theme.token_styles.get(&token).copied().unwrap_or_default();
            let mut properties = budget.xml();
            if style.bold {
                properties.raw("<w:b />");
            }
            if style.italic {
                properties.raw("<w:i />");
            }
            if let Some(value) = style.color.or(theme.default_color) {
                let _ = write!(properties, "<w:color w:val=\"{}\" />", color(value));
            }
            if style.underline {
                properties.raw(r#"<w:u w:val="single" />"#);
            }
            if let Some(value) = style.background.or(theme.background_color) {
                let _ = write!(
                    properties,
                    "<w:shd w:val=\"clear\" w:fill=\"{}\" />",
                    color(value)
                );
            }
            let properties = if properties.is_empty() {
                "<w:rPr />".to_owned()
            } else {
                format!("<w:rPr>{}</w:rPr>", properties.into_string()?)
            };
            definition(
                &mut self.extra,
                Kind::Character,
                &name,
                &name,
                Some(&base),
                &properties,
                false,
            );
        }
        budget.check()
    }

    pub(super) fn finish(mut self, reference: Option<XmlDoc>, budget: &Budget) -> Result<String> {
        if !self.native || self.used_highlighting {
            self.token_styles(budget)?;
        }
        let mut out = budget.xml();
        out.raw(DECL);
        if reference.is_none() {
            let _ = write!(out, "<w:styles xmlns:w=\"{W}\">");
        }
        if let Some(reference) = reference {
            start_tag(&mut out, &reference.root);
            out.raw(">");
            write_nodes(&mut out, &reference.root.children);
            out.append(self.extra);
            end_tag(&mut out, &reference.root);
        } else {
            out.append(self.extra);
            out.raw("</w:styles>");
        }
        out.into_string()
    }
}

fn native_paragraph(id: &str) -> Option<&'static str> {
    let idx = match id {
        "Normal" | "BodyText" | "FirstParagraph" => 0,
        "Title" => 1,
        "Subtitle" => 2,
        "SourceCode" => 3,
        "FootnoteText" | "ImageCaption" | "TableCaption" => 4,
        _ => return None,
    };
    weavon_data::cold::get(weavon_data::cold::DOCX_NATIVE_PARA)
        .lines()
        .nth(idx)
}

fn color(color: Color) -> String {
    format!("{:02x}{:02x}{:02x}", color.r, color.g, color.b)
}

fn definition(
    out: &mut Xml,
    kind: Kind,
    id: &str,
    name: &str,
    base: Option<&str>,
    properties: &str,
    default: bool,
) {
    let _ = write!(out, "<w:style w:type=\"{}\"", kind.name());
    if base.is_some() {
        out.raw(r#" w:customStyle="1""#);
    }
    out.raw(r#" w:styleId=""#);
    out.escaped(id);
    out.raw("\"");
    if default {
        out.raw(r#" w:default="1""#);
    }
    out.raw(r#"><w:name w:val=""#);
    out.escaped(name);
    out.raw("\" />");
    if let Some(base) = base {
        out.raw(r#"<w:basedOn w:val=""#);
        out.escaped(base);
        out.raw("\" />");
    }
    out.raw(properties);
    out.raw("</w:style>");
}

pub(super) fn registry(options: &WriterOptions) -> Result<Cow<'static, Registry>> {
    if options.syntax_definitions.is_empty() {
        return Ok(Cow::Borrowed(Registry::embedded()));
    }
    let mut registry = Registry::embedded().clone();
    for definition in &options.syntax_definitions {
        let source = std::str::from_utf8(&definition.bytes).map_err(|error| {
            Error::SyntaxMap(weavon_highlight::utf8_message(&definition.bytes, &error).into())
        })?;
        registry
            .add_definition(&definition.path, source)
            .map_err(|error| Error::SyntaxMap(error.into()))?;
    }
    Ok(Cow::Owned(registry))
}

fn highlight_theme(options: &WriterOptions) -> Result<Option<Style>> {
    if options.highlight_method == HighlightMethod::None {
        return Ok(None);
    }
    if let Some(file) = &options.highlight_theme {
        let source = std::str::from_utf8(&file.bytes)
            .map_err(|error| Error::App(error.to_string().into()))?;
        return Style::from_json(source)
            .map(Some)
            .map_err(|error| Error::App(error.into()));
    }
    Ok(options.highlight_style.as_deref().and_then(Style::builtin))
}

fn triples(
    table: &'static str,
) -> impl Iterator<Item = (&'static str, &'static str, &'static str)> {
    let mut it = table.split('\0');
    std::iter::from_fn(move || Some((it.next()?, it.next()?, it.next()?)))
}

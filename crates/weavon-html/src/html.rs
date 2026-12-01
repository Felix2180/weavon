//! The conversion of a document tree to HTML.

use weavon_ast::{
    Attr, Block, Caption, Format, Inline, ListAttributes, ListNumberStyle, MathType, Pandoc,
    QuoteType, Target,
};
use weavon_core::{
    Context, Error, Extension, HighlightMethod, HtmlMathMethod, LogMessage, ObfuscationMethod,
    ReferenceLocation, Result, Text, WrapOption, WriterOptions,
};

use std::borrow::{Borrow, Cow};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::time::Instant;

use crate::attributes::{HTML4_HEADING_ATTRIBUTES, HTML5_ATTRIBUTES, SECTION_ATTRIBUTES};
use crate::slides::{self, SlideFormat, Slides};
use crate::standalone::{TocEntry, without_links_and_notes};
use crate::{EpubChapter, Version};
use weavon_layout::{Doc, cr, empty, flush, literal, space};

use crate::shared::{
    Dimension, escape_attribute, escape_attribute_borrowed, escape_text, escape_text_borrowed,
};
use crate::shared::{lit, lit_static, words};
use weavon_core::shared::{stringify, stringify_blocks};

mod blocks;
mod inlines;
mod notes;
mod sections;
mod slide_render;

use blocks::{
    csl_styles, is_csl_block_class, is_csl_style_class, min_heading_level, never_a_section,
};
#[cfg(test)]
pub(crate) use inlines::MATH_ENVIRONMENTS;
use inlines::{obfuscate, starts_math_environment};
use sections::{DivPart, LooseSection, SectionNumber, div_part, holds_a_section_div};

/// Renders a document: through the template of the options, or as an HTML
/// fragment without a final newline when the options have no template.
#[cfg(test)]
pub(crate) fn write(
    doc: &Pandoc,
    options: &WriterOptions,
    context: &mut Context,
    version: Version,
) -> Result<Text> {
    write_with_slides(doc, options, context, version, None)
}

pub(crate) fn write_with_slides(
    doc: &Pandoc,
    options: &WriterOptions,
    context: &mut Context,
    version: Version,
    format: Option<SlideFormat>,
) -> Result<Text> {
    let min_level = min_heading_level(&doc.blocks);
    let mut writer = Html::new(options, version, context, min_level.unwrap_or(1));
    let slides = format.map(|format| Slides {
        format,
        level: options
            .slide_level
            .unwrap_or_else(|| weavon_core::shared::sections::slide_level(&doc.blocks)),
    });
    writer.slides = slides;
    writer.registry = crate::highlight::load_registry(options)?;
    let mut template_context = match options.template {
        Some(_) => Some(writer.meta_context(&doc.meta)?),
        None => None,
    };
    let mut body = if let Some(slides) = slides {
        let untitled = Block::Header(
            slides.level,
            Attr::default(),
            vec![Inline::Str("\0".into())],
        );
        let blocks = slides.prepare(&doc.blocks, &untitled, writer.max_depth)?;
        if blocks.iter().any(|block| std::ptr::eq(*block, &untitled)) {
            writer.min_level = min_level.map_or(slides.level, |level| level.min(slides.level));
        }
        writer.section_units(&blocks, None, 0, "\n", &[])?
    } else {
        writer.section_blocks(&doc.blocks, 0)?
    };
    // The notes that no section has taken go at the end of the document. A
    // section that does not write its notes drops them (`flush_leaf_section_notes`).
    let notes = writer.footnote_section(ReferenceLocation::EndOfDocument, "")?;
    if !notes.is_empty() {
        body += lit_static("\n");
        body += notes;
    }
    let width = match options.wrap_text {
        WrapOption::WrapAuto => usize::try_from(options.columns).ok(),
        WrapOption::WrapNone | WrapOption::WrapPreserve => None,
    };
    let mut out = match (&options.template, template_context.as_mut()) {
        (Some(template), Some(fields)) => {
            writer.add_writer_fields(fields, &doc.meta, body, context)?;
            writer.add_slide_fields(fields, context)?;
            if writer.wrote_highlighting
                && let Some(style) = &options.highlight_style
            {
                let css = weavon_highlight::style_css(&crate::highlight::load_style(
                    style,
                    options.highlight_theme.as_ref(),
                    context,
                )?);
                fields
                    .0
                    .entry("highlighting-css".to_owned())
                    .or_insert(weavon_templates::Val::text(css));
            }
            context.render_template(template, fields, width)?
        }
        _ => {
            let mut out = render_limited(&body, width, context)?;
            if slides.is_none() {
                out.truncate(out.trim_end_matches('\n').len());
            }
            out
        }
    };
    for warning in writer.warnings.take() {
        context.report(warning);
    }
    if options.prefer_ascii {
        // Pandoc measures line widths before it writes character references.
        out = ascii_references(&out);
    }
    Ok(out)
}

/// Renders blocks as an HTML fragment without a final newline, as `write`
/// does for a document of these blocks with no template.
pub(crate) fn write_blocks(
    blocks: &[Block],
    options: &WriterOptions,
    context: &mut Context,
    version: Version,
) -> Result<Text> {
    render_fragment(blocks, options, context, version).map(|(body, _)| body)
}

pub(crate) fn write_epub_chapter(
    blocks: &[Block],
    options: &WriterOptions,
    context: &mut Context,
    version: Version,
) -> Result<EpubChapter> {
    let (body, highlighted) = render_fragment(blocks, options, context, version)?;
    let highlighting_css = match &options.highlight_style {
        Some(style) if highlighted => Some(weavon_highlight::style_css(
            &crate::highlight::load_style(style, options.highlight_theme.as_ref(), context)?,
        )),
        _ => None,
    };
    let mut chapter = EpubChapter {
        highlighting_css,
        ..EpubChapter::default()
    };
    let mut rest = body.as_str();
    while let Some((_, after_open)) = rest.split_once('<') {
        if let Some(comment) = after_open.strip_prefix("!--") {
            rest = comment.split_once("-->").map_or("", |(_, tail)| tail);
            continue;
        }
        let end = after_open.find(|c: char| c == '>' || c.is_ascii_whitespace() || c == '/');
        let Some(end) = end else { break };
        match &after_open[..end] {
            "math" => chapter.has_math = true,
            "svg" => chapter.has_svg = true,
            "script" => chapter.has_script = true,
            _ => {}
        }
        let Some((_, tail)) = after_open.split_once('>') else {
            break;
        };
        rest = tail;
    }
    chapter.body = body;
    Ok(chapter)
}

fn render_fragment(
    blocks: &[Block],
    options: &WriterOptions,
    context: &mut Context,
    version: Version,
) -> Result<(Text, bool)> {
    let mut writer = Html::new(
        options,
        version,
        context,
        min_heading_level(blocks).unwrap_or(1),
    );
    writer.registry = crate::highlight::load_registry(options)?;
    let mut body = writer.section_blocks(blocks, 0)?;
    let notes = writer.footnote_section(ReferenceLocation::EndOfDocument, "")?;
    if !notes.is_empty() {
        body += lit_static("\n");
        body += notes;
    }
    let width = match options.wrap_text {
        WrapOption::WrapAuto if !writer.epub() => usize::try_from(options.columns).ok(),
        _ => None,
    };
    let mut out = render_limited(&body, width, context)?;
    out.truncate(out.trim_end_matches('\n').len());
    for warning in writer.warnings.take() {
        context.report(warning);
    }
    if options.prefer_ascii {
        out = ascii_references(&out);
    }
    Ok((out, writer.wrote_highlighting))
}

/// Renders a fragment within the output limit and the deadline of the context.
fn render_limited(body: &Doc, width: Option<usize>, context: &Context) -> Result<Text> {
    let limit = usize::try_from(context.limits.max_output_size).unwrap_or(usize::MAX);
    let out = body.render_limited_until(width, limit, context.deadline());
    context.check_deadline()?;
    out.ok_or_else(|| Error::App("The HTML output exceeds the output limit.".into()))
}

/// An attribute list in output order.
pub(crate) type Attrs = Vec<(String, String)>;

/// The state of one conversion.
pub(crate) struct Html<'a> {
    pub(crate) options: &'a WriterOptions,
    pub(crate) version: Version,
    pub(crate) max_depth: usize,
    /// The largest number of grid positions that one table can have.
    pub(crate) max_table_cells: usize,
    pub(crate) deadline: Option<Instant>,
    pub(crate) slides: Option<Slides>,
    /// Number of title sections that enclose the current Reveal.js section.
    slide_group_depth: usize,
    /// Incremental flags of enclosing divisions and list-only quotes.
    incremental_flags: Vec<bool>,
    /// The number and the rendered content of each note, in order. The notes
    /// from `pending_from` on are not yet in the output.
    notes: Vec<(usize, Doc)>,
    pending_from: usize,
    /// The counters of the numbered section levels. They start at the offsets.
    section_numbers: Vec<i64>,
    /// The number of notes that are in the output already or dropped.
    flushed: usize,
    /// The number of notes sections in the output.
    note_groups: usize,
    /// The number of block containers around the blocks that the writer
    /// renders now. A div with the class `section` does not count. Pandoc
    /// writes the notes for `--reference-location=block` after each block
    /// with a note at level 0, and after a section at level 1.
    block_level: usize,
    /// `true` inside a div with the class `csl-entry`: Pandoc writes each
    /// paragraph in it, also in a note, as plain text.
    plain_paragraphs: bool,
    /// `true` when lists get the class `incremental`: with `--incremental`,
    /// or inside a div with the class `incremental`. A div with the class
    /// `nonincremental` and not `incremental` turns it off.
    incremental: bool,
    /// `true` inside a link: Pandoc writes an inner link as a span.
    in_link: bool,
    /// `true` inside a citation: HTML5 gives a link to a bibliography entry
    /// (`#ref-...`) the role `doc-biblioref`.
    in_cite: bool,
    /// `true` while text is written as character references for e-mail obfuscation.
    obfuscating: bool,
    /// The smallest heading level of the document. Section numbers count from it.
    min_level: i64,
    /// The warnings of the conversion, in order.
    pub(crate) warnings: RefCell<Vec<LogMessage>>,
    /// The leading heading level of each div that `leading_heading_level` has
    /// walked, by address. The key is valid because the writer reads only the
    /// blocks of the input document, which lives for the whole conversion.
    /// Without it, a chain of divs with a div first takes time that grows with
    /// the square of the depth (review round 6, R6-01).
    leading_levels: RefCell<HashMap<*const Block, Option<i64>>>,
    /// The headings of the section path, for the table of contents. The
    /// writer collects them only for a template with `--toc`.
    pub(crate) toc_entries: Vec<TocEntry>,
    pub(crate) writing_toc: bool,
    /// The indexes in `toc_entries` of the sections that the writer renders now.
    toc_open: Vec<usize>,
    /// `true` inside a div that is not a section and holds more than one
    /// block: Pandoc lists no heading of its content in the table of contents.
    toc_hidden: bool,
    /// `true` when the output has a `q` element (the template variable `quotes`).
    pub(crate) wrote_q_tags: bool,
    /// `true` when the document has math (the template variable `math`).
    pub(crate) wrote_math: bool,
    pub(crate) wrote_bibliography: bool,
    /// The syntax definitions when the options add files to the embedded
    /// definitions.
    pub(crate) registry: Option<weavon_highlight::Registry>,
    /// The number of code blocks without an identifier so far. A
    /// highlighted block without an identifier gets the identifier `cbN`.
    code_blocks: usize,
    /// `true` when the output has highlighted code (the template variable
    /// `highlighting-css`).
    pub(crate) wrote_highlighting: bool,
    /// `true` in native mode: the writer renders callouts and tracked
    /// changes with their own elements. Compat mode keeps the Pandoc output.
    pub(crate) native: bool,
}

impl<'a> Html<'a> {
    pub(crate) fn new(
        options: &'a WriterOptions,
        version: Version,
        context: &Context,
        min_level: i64,
    ) -> Html<'a> {
        Html {
            options,
            version,
            max_depth: context.limits.max_nesting_depth,
            max_table_cells: context.limits.max_table_cells,
            deadline: context.deadline(),
            slides: None,
            slide_group_depth: 0,
            incremental_flags: Vec::new(),
            notes: Vec::new(),
            pending_from: 0,
            section_numbers: if matches!(version, Version::Epub2 | Version::Epub3) {
                Vec::new()
            } else {
                options.number_offset.clone()
            },
            flushed: 0,
            note_groups: 0,
            block_level: 0,
            plain_paragraphs: false,
            incremental: options.incremental,
            in_link: false,
            in_cite: false,
            obfuscating: false,
            min_level,
            warnings: RefCell::new(Vec::new()),
            leading_levels: RefCell::new(HashMap::new()),
            toc_entries: Vec::new(),
            writing_toc: false,
            toc_hidden: false,
            toc_open: Vec::new(),
            wrote_q_tags: false,
            wrote_math: false,
            wrote_bibliography: false,
            registry: None,
            code_blocks: 0,
            wrote_highlighting: false,
            native: options.native_features,
        }
    }
}

impl Html<'_> {
    fn epub(&self) -> bool {
        matches!(self.version, Version::Epub2 | Version::Epub3)
    }

    fn section_divs(&self) -> bool {
        self.epub() || self.options.section_divs
    }

    fn reference_location(&self) -> ReferenceLocation {
        if self.epub() {
            ReferenceLocation::EndOfDocument
        } else {
            self.options.reference_location
        }
    }

    pub(crate) fn html5(&self) -> bool {
        matches!(self.version, Version::Html5 | Version::Epub3)
    }

    /// Returns the next depth, or an error when the document is too deep.
    pub(crate) fn enter(&self, depth: usize) -> Result<usize> {
        if depth >= self.max_depth {
            return Err(Error::App(Text::from(
                "The document is nested too deeply for the HTML writer.",
            )));
        }
        Ok(depth + 1)
    }

    /// Returns the attributes of an element: the identifier, the classes and
    /// the key-value pairs.
    pub(crate) fn attrs(&self, attr: &Attr) -> Attrs {
        let mut out = Attrs::new();
        if !attr.id.is_empty() {
            out.push(("id".into(), self.prefixed(&attr.id)));
        }
        let classes = unique_classes(&attr.classes);
        if !classes.is_empty() {
            out.push(("class".into(), classes.join(" ")));
        }
        out.extend(self.key_values(&attr.attributes));
        out
    }

    /// Returns the key-value pairs as attributes. Pandoc leaves out a pair
    /// with an empty key, and keeps the first pair of each key with a warning
    /// for each later pair.
    pub(crate) fn key_values(&self, pairs: &[(Text, Text)]) -> Attrs {
        let mut seen = Seen::default();
        let mut out = Attrs::new();
        for (key, value) in pairs {
            if key.is_empty()
                || (self.version == Version::Epub2
                    && matches!(key.as_str(), "number" | "epub:type"))
            {
                continue;
            }
            if !seen.insert(key.as_str()) {
                self.warnings
                    .borrow_mut()
                    .push(LogMessage::DuplicateAttribute(key.clone(), value.clone()));
                continue;
            }
            out.push((self.attribute_name(key), value.clone()));
        }
        out
    }

    fn attribute_name(&self, key: &str) -> String {
        if self.html5()
            && !is_html5_attribute(key)
            && !(self.version == Version::Epub3 && key == "epub:type")
        {
            format!("data-{key}")
        } else {
            key.to_owned()
        }
    }

    /// Returns the prefixed identifier for this format.
    pub(crate) fn prefixed(&self, id: &str) -> String {
        crate::prefixed_id(
            &self.options.identifier_prefix,
            id,
            !self.html5() || self.epub(),
        )
    }

    /// Returns the `href` of a link to an identifier in this document.
    pub(crate) fn fragment_href(&self, id: &str) -> String {
        if self.revealjs() {
            format!("#/{id}")
        } else {
            self.url(&format!("#{}", self.prefixed(id)))
        }
    }

    /// Returns the start tag of an element: `<name attr="value">`.
    pub(crate) fn open(&self, name: &str, attrs: &[(String, String)]) -> Doc {
        let mut doc = self.tag_start(name, attrs);
        doc += lit_static(">");
        doc
    }

    /// Returns an empty element: `<name attr="value" />`.
    pub(crate) fn void(&self, name: &str, attrs: &[(String, String)]) -> Doc {
        let mut doc = self.tag_start(name, attrs);
        doc += lit_static(" />");
        doc
    }

    fn tag_start(&self, name: &str, attrs: &[(String, String)]) -> Doc {
        let mut doc = Doc::literal_parts(&["<", name]);
        for (key, value) in attrs {
            doc += space();
            doc += Doc::literal_parts(&[key, "=\"", &escape_attribute_borrowed(value), "\""]);
        }
        doc
    }

    /// Returns an element with inline content.
    pub(crate) fn inline_element(&self, name: &str, attrs: &[(String, String)], body: Doc) -> Doc {
        let mut doc = self.open(name, attrs);
        doc += body;
        doc += end_tag(name);
        doc
    }

    /// Returns an element with block content on its own lines.
    fn block_element(&self, name: &str, attrs: &[(String, String)], body: Doc) -> Doc {
        let mut doc = self.open(name, attrs);
        doc += lit_static("\n");
        doc += body;
        doc += lit_static("\n");
        doc += end_tag(name);
        doc
    }

    fn text(&self, text: &str) -> Doc {
        if self.obfuscating {
            return lit(&obfuscate(&self.escape_hook(text)));
        }
        let mut escaped = escape_text_borrowed(text);
        if escaped.contains('\u{21A9}') {
            escaped = Cow::Owned(self.escape_hook(&escaped));
        }
        if self.wraps() && escaped.contains(' ') {
            words(&escaped)
        } else {
            literal(escaped)
        }
    }

    /// The TeX source for MathJax and KaTeX: escaped as an attribute value
    /// (also `"` and `'`), without the presentation selector of U+21A9, and
    /// obfuscated in an e-mail link.
    fn quoted_text(&self, text: &str) -> Doc {
        if self.obfuscating {
            return lit(&obfuscate(text));
        }
        let escaped = escape_attribute(text, false);
        if self.wraps() {
            words(&escaped)
        } else {
            lit(&escaped)
        }
    }

    /// Returns `true` for `--wrap=auto`, the mode with breakable spaces.
    fn wraps(&self) -> bool {
        self.options.wrap_text == WrapOption::WrapAuto
    }

    fn escape(&self, text: &str) -> String {
        let escaped = escape_text(text, false);
        if escaped.contains('\u{21A9}') {
            self.escape_hook(&escaped)
        } else {
            escaped
        }
    }

    /// Adds the text presentation selector U+FE0E after each U+21A9, as Pandoc does.
    fn escape_hook(&self, text: &str) -> String {
        if !text.contains('\u{21A9}') {
            return text.to_owned();
        }
        let mut out = String::with_capacity(text.len() + 3);
        let mut chars = text.chars().peekable();
        while let Some(c) = chars.next() {
            out.push(c);
            if c == '\u{21A9}' && chars.peek() != Some(&'\u{FE0E}') {
                out.push('\u{FE0E}');
            }
        }
        out
    }
}

/// A set of names seen before. Each check is one hash set operation, so a
/// list of names takes linear time.
#[derive(Default)]
struct Seen<'a>(HashSet<&'a str>);

impl<'a> Seen<'a> {
    /// Adds a name and returns `true` when the set did not have it.
    fn insert(&mut self, name: &'a str) -> bool {
        #[cfg(test)]
        crate::table::steps::add(1);
        self.0.insert(name)
    }
}

/// Returns the classes without empty and repeated names, in order.
fn unique_classes(classes: &[Text]) -> Vec<Text> {
    let mut seen = Seen::default();
    classes
        .iter()
        .filter(|class| !class.is_empty() && seen.insert(class.as_str()))
        .cloned()
        .collect()
}

/// Adds `next` on a new line, when `next` is not empty.
fn then_lines(doc: &mut Doc, next: Doc) {
    if !next.is_empty() {
        *doc += cr();
        *doc += next;
    }
}

/// Replaces each character outside ASCII with a hexadecimal character reference.
fn ascii_references(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if c.is_ascii() {
            out.push(c);
        } else {
            out.push_str(&format!("&#x{:X};", u32::from(c)));
        }
    }
    out
}

/// Returns the start of a tag whose attribute values are escaped already.
fn tag_start_escaped(name: &str, attrs: &[(String, String)]) -> Doc {
    let mut doc = Doc::literal_parts(&["<", name]);
    for (key, value) in attrs {
        doc += space();
        doc += Doc::literal_parts(&[key, "=\"", value, "\""]);
    }
    doc
}

/// Returns the end tag of an element.
fn end_tag(name: &str) -> Doc {
    Doc::literal_parts(&["</", name, ">"])
}

/// Returns `true` when HTML5 permits the attribute name without a `data-` prefix.
fn is_html5_attribute(key: &str) -> bool {
    key.starts_with("data-")
        || key.starts_with("aria-")
        || key.contains(':')
        || HTML5_ATTRIBUTES.binary_search(&key).is_ok()
}

#[cfg(test)]
mod tests;

#[cfg(test)]
#[path = "option_tests.rs"]
mod option_tests;

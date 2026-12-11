//! The embedded PDF engine (ADR 31).
//!
//! The engine writes PDF 1.7 directly from the AST. It needs no TeX
//! installation, so it also works with a sandboxed host. It embeds subsets
//! of the TrueType fonts Arimo and Cousine (metric-compatible with
//! Helvetica and Courier) as CID fonts with Unicode maps, so each script
//! that a font has shows correctly. In native mode, the font packs and the
//! font files that the metadata names extend the fonts.
//!
//! The page content streams are compressed with zlib. JPEG and PNG images
//! go into the file as image objects, and SVG images as vector form
//! XObjects. TeX math is laid out with the embedded fonts and drawn as
//! glyphs, rules and paths. The file is tagged for PDF/UA-1 and by default
//! claims PDF/A-2u: it has a structure tree, marked content, the document
//! language, the sRGB output intent and XMP metadata.

mod cjk;
mod css;
pub(crate) mod font;
mod font_index;
mod hyphen;
mod image;
mod image_decode;
mod inline_html;
mod knuth_plass;
mod latex_boundary;
mod layout;
mod math;
mod pack_coverage;
mod page_import;
mod pdf;
mod presets;
mod system_fonts;
mod tags;

use std::fmt::Write as _;

use weavon_ast::{Block, Inline, Meta, MetaValue, Pandoc};
use weavon_core::shared::{stringify, stringify_blocks, stringify_meta};
use weavon_core::templates::Val;
use weavon_core::{
    CaptionPosition, Context, Diagnostic, HighlightMethod, LoadedFile, Result, WriterOptions,
};
use weavon_font::{Direction, reorder_bidi};
use weavon_highlight::{MAX_THEME_BYTES, Registry, Style as HighlightStyle};

pub use latex_boundary::FRAGMENT_ENGINES;
pub use presets::{PdfFallbackMode, PdfPreset, PdfStandard};

use font::{Font, FontFile, Fonts, Role};
use latex_boundary::Macros;

/// Maximum cumulative indirect objects copied across all external prepended/appended PDFs.
const MAX_ASSEMBLY_OBJECTS: usize = 65_536;

/// Maximum byte budget (64 MiB) allowed for external prepended/appended PDFs and standalone compliance checks.
pub const MAX_ASSEMBLY_BYTES: usize = 64 << 20;

/// Default maximum page count of the embedded PDF engine.
pub const DEFAULT_EMBEDDED_MAX_PAGES: usize = 1000;

/// Hard upper bound on the embedded PDF page limit (`-V pdf-max-pages=N`).
pub const MAX_EMBEDDED_MAX_PAGES: usize = 10_000;

use crate::{PdfResult, pdf_err};

mod options;
mod render_setup;
mod stamps;

#[cfg(test)]
use options::custom;
pub use options::{
    BatesSpec, EmbeddedPdfOptions, PDF_FALLBACK_DOCUMENT_CODE, PageSize, embedded_font_meta_text,
};
use options::{
    DocInfo, clean_texts, meta_flag, meta_texts, parse_length, parse_margin,
    parse_pdf_max_pages_val, parse_points, translated_notes_title, variable_flag, variable_texts,
    warn_help, warn_help_str,
};
pub use render_setup::{EMBEDDED_FONT_FIELDS, embedded_font_pack_paths, embedded_font_path};
use render_setup::{css_family_names, font_file, load_highlight_style, settings};
use stamps::build_page_stamps;

/// Writes a document as PDF with the embedded engine.
///
/// The title block and the PDF metadata come from the `title`, `subtitle`,
/// `author`, `date` and `lang` metadata fields. When
/// [`Context::source_date_epoch`] gives a time, the dates and the file
/// identifier come from that time and the content only, so two runs give
/// the same bytes.
///
/// The function returns an error for invalid options, when the document
/// needs more than `max_pages` pages, when the output is larger than
/// `context.limits.max_output_size`, and when the conversion deadline
/// passes. A raw LaTeX block with commands that the engine cannot typeset
/// gives the diagnostic `W_PDF_UNSUPPORTED_RAW_LATEX`, or with
/// [`PdfFallbackMode::Fragment`] compiles with an external LaTeX engine
/// and imports as a vector figure. [`PdfFallbackMode::Document`] gives an
/// error with the code [`PDF_FALLBACK_DOCUMENT_CODE`] instead.
///
/// The metadata field `pdf-fallback` gives the warning
/// `W_PDF_FALLBACK_UNTRUSTED` and has no effect: only
/// [`EmbeddedPdfOptions::fallback`] and [`Context::trusted_pdf_fallback`]
/// enable an external LaTeX engine. The metadata fields `pdf-preset`,
/// `pdf-standard`, `pdf-css`, `pdf-columns` and `header-includes` (geometry, packages and
/// `\newcommand` macros) apply when the options leave them open. In native
/// mode, `mainfont`, `monofont`, `CJKmainfont` and `pdf-font` paths of
/// `.ttf`, `.otf`, `.ttc` and `.otc` files (with an optional `#N` face index
/// for a collection) and the font packs of the user data directory extend
/// the fonts. A
/// glyph that no font has gives `W_PDF_GLYPH_MISSING`, a script that needs
/// a complex shaper gives `W_PDF_SCRIPT_NEEDS_SHAPER`, a formula that does
/// not lay out gives `W_PDF_MATH_FALLBACK`, and raw HTML that the engine
/// does not style gives `W_PDF_RAW_HTML_IGNORED`.
///
/// Images load from the media bag, from `data:` URIs and through the host,
/// with the resource path and `context.limits.max_resource_size`. A
/// sandboxed host gets no network images. An image that does not load, or
/// that is not a baseline or progressive JPEG or a non-interlaced PNG, gives
/// the diagnostic `W_PDF_IMAGE_FALLBACK`, and the PDF shows its alt text.
/// An SVG image becomes a vector form XObject; an SVG feature that the
/// engine does not draw gives `W_SVG_FEATURE_UNSUPPORTED`.
/// The limits are 8192 pixels for each side, 32 MiB of decoded data for
/// each PNG image, 64 MiB of image data for each document and 256
/// different images. The `width` and `height` attributes set the image
/// size. An image without them has its natural size at its own resolution,
/// or at 72 dpi.
///
/// ```
/// use weavon_ast::{Block, Inline, Pandoc};
/// use weavon_core::Context;
/// use weavon_pdf::{EmbeddedPdfOptions, write_embedded_pdf};
///
/// let doc = Pandoc {
///     meta: Default::default(),
///     blocks: vec![Block::Para(vec![Inline::Str("Hello".into())])],
/// };
/// let pdf = write_embedded_pdf(&doc, &EmbeddedPdfOptions::default(), &mut Context::pure())?;
/// assert!(pdf.starts_with(b"%PDF-1.7"));
/// # Ok::<(), weavon_core::Error>(())
/// ```
pub fn write_embedded_pdf(
    doc: &Pandoc,
    options: &EmbeddedPdfOptions,
    context: &mut Context,
) -> Result<Vec<u8>> {
    let lookup = |name: &str| meta_texts(&doc.meta, name);
    let flag = |name: &str| meta_flag(&doc.meta, name);
    let preset = options.preset.or_else(|| {
        lookup("pdf-preset")
            .first()
            .and_then(|text| PdfPreset::parse(text))
    });
    let options = match preset {
        Some(preset) => options.over_preset(preset),
        None => options.clone(),
    };
    let header = header_includes(doc, None);
    Ok(render(
        doc,
        &options,
        preset,
        &DocInfo::from_meta(&doc.meta),
        &lookup,
        &flag,
        &header,
        context,
    )?)
}

/// Writes a document as PDF with the embedded engine and settings from the
/// writer options.
///
/// The settings come from the template variables first and then from the
/// metadata: `pdf-preset`, `papersize`, `margin` (or a `margin=` entry of `geometry`),
/// `fontsize`, `pagestyle` (`empty` removes the page numbers), `title`,
/// `subtitle`, `author`, `date` and `lang`. A value that the engine cannot
/// read, for example `fontsize: big`, keeps the default. A value that the
/// engine reads but that is out of range, for example `fontsize: 2pt` or a
/// margin that leaves less than 72 points for the content, returns an error.
/// The `pdf-max-pages` template variable (`-V pdf-max-pages=N`, `1..=10000`)
/// overrides `max_pages` from caller-supplied variables only; document
/// metadata never overrides `max_pages`.
/// See [`write_embedded_pdf`] for the errors.
pub fn write_embedded_pdf_from_writer_options(
    doc: &Pandoc,
    writer_options: &WriterOptions,
    context: &mut Context,
) -> Result<Vec<u8>> {
    write_embedded_pdf_from_writer_options_with_assembly(
        doc,
        writer_options,
        Vec::new(),
        Vec::new(),
        context,
    )
}

/// Writes a document as PDF with the embedded engine, settings from the
/// writer options, and caller-supplied external PDF byte buffers to prepend
/// before and append after the generated body pages.
///
/// External PDF bytes are passed explicitly by the caller rather than read
/// from document metadata, preserving sandbox isolation.
pub fn write_embedded_pdf_from_writer_options_with_assembly(
    doc: &Pandoc,
    writer_options: &WriterOptions,
    prepend_pdfs: Vec<Vec<u8>>,
    append_pdfs: Vec<Vec<u8>>,
    context: &mut Context,
) -> Result<Vec<u8>> {
    let all = |name: &str| {
        let variables = variable_texts(writer_options, name);
        if variables.is_empty() {
            meta_texts(&doc.meta, name)
        } else {
            variables
        }
    };
    let first = |name: &str| all(name).into_iter().next();

    let preset = first("pdf-preset").and_then(|text| PdfPreset::parse(&text));
    let mut options = preset.map_or_else(EmbeddedPdfOptions::default, PdfPreset::options);
    options.prepend_pdfs = prepend_pdfs;
    options.append_pdfs = append_pdfs;
    options.table_of_contents = writer_options.table_of_contents;
    options.toc_depth = usize::try_from(writer_options.toc_depth.clamp(1, 6)).unwrap_or(3);
    options.number_sections = writer_options.number_sections;
    options.number_offset = writer_options.number_offset.clone();
    options.table_caption_position = writer_options.table_caption_position;
    options.figure_caption_position = writer_options.figure_caption_position;
    options.list_of_figures = writer_options.list_of_figures;
    options.list_of_tables = writer_options.list_of_tables;
    options.highlight_theme = writer_options.highlight_theme.clone();
    options.syntax_definitions = writer_options.syntax_definitions.clone();
    options.highlight_style = match &writer_options.highlight_method {
        HighlightMethod::None => None,
        HighlightMethod::Idiomatic => Some(
            writer_options
                .highlight_style
                .as_deref()
                .unwrap_or("pygments")
                .to_owned(),
        ),
        HighlightMethod::Style(style) => Some(style.as_str().to_owned()),
        HighlightMethod::Default => writer_options.highlight_style.as_deref().map(str::to_owned),
    };
    let mut explicit_papersize = false;
    if let Some(size_text) = first("papersize") {
        if let Some(size) = PageSize::parse(&size_text) {
            options.page_size = size;
            explicit_papersize = true;
        } else {
            warn_help(
                context,
                "W_PDF_PAPERSIZE_INVALID",
                format!(
                    "The embedded PDF engine does not recognize the papersize '{size_text}' and falls back to Letter."
                ),
                "Use letter, a4, a3, a5, legal, or two dimensions such as 210mm x 297mm.",
            );
        }
    }
    let mut geometry_margin = None;
    let mut geometry_landscape = false;
    for entry in all("geometry") {
        for part in entry.split(',') {
            let part = part.trim();
            if part.is_empty() {
                continue;
            }
            if let Some(margin) = part.strip_prefix("margin=").and_then(parse_margin) {
                if geometry_margin.is_none() {
                    geometry_margin = Some(margin);
                }
            } else if part.eq_ignore_ascii_case("landscape") {
                geometry_landscape = true;
            } else if part.eq_ignore_ascii_case("portrait") {
                geometry_landscape = false;
            } else if !explicit_papersize && let Some(size) = PageSize::parse(part) {
                options.page_size = size;
            }
        }
    }
    if geometry_landscape {
        options.page_size = options.page_size.landscape();
    }
    if let Some(margin) = first("margin")
        .and_then(|text| parse_margin(&text))
        .or(geometry_margin)
    {
        options.margin_pt = margin;
    }
    if let Some(size) = first("fontsize").and_then(|text| parse_length(&text)) {
        options.font_size_pt = size;
    }
    if first("pagestyle").as_deref() == Some("empty") {
        options.page_numbers = false;
    }
    if let Some(watermark) = first("pdf-watermark") {
        options.watermark = Some(watermark);
    }
    if let Some(bates) = first("pdf-bates") {
        options.bates = Some(bates);
    }
    // `pdf-max-pages` is a resource limit, so only caller-supplied template
    // variables (`-V pdf-max-pages=N`) may override it — never document YAML
    // metadata. This preserves sandbox isolation and keeps untrusted documents
    // within the default 1,000-page safety cap.
    if let Some(raw_max_pages) = writer_options.variables.get("pdf-max-pages") {
        options.max_pages = parse_pdf_max_pages_val(raw_max_pages)?;
    }

    let mut info = DocInfo::from_meta(&doc.meta);
    for (name, field) in [
        ("title", &mut info.title),
        ("subtitle", &mut info.subtitle),
        ("date", &mut info.date),
        ("abstract-title", &mut info.abstract_title),
        ("toc-title", &mut info.toc_title),
    ] {
        if let Some(text) = variable_texts(writer_options, name).into_iter().next() {
            *field = Some(text);
        }
    }
    if let Some(abs) = variable_texts(writer_options, "abstract")
        .into_iter()
        .next()
    {
        info.abstract_override = Some(abs);
    }
    let authors = variable_texts(writer_options, "author");
    if !authors.is_empty() {
        info.authors = authors;
    }
    if let Some(lang) = variable_texts(writer_options, "lang").into_iter().next() {
        info.lang = lang;
    }
    let flag =
        |name: &str| variable_flag(writer_options, name).or_else(|| meta_flag(&doc.meta, name));
    let header = header_includes(doc, Some(writer_options));
    Ok(render(
        doc, &options, preset, &info, &all, &flag, &header, context,
    )?)
}

/// Returns the LaTeX of the `header-includes` variable or metadata field.
fn header_includes(doc: &Pandoc, writer_options: Option<&WriterOptions>) -> Vec<String> {
    let mut out = Vec::new();
    if let Some(options) = writer_options {
        let simple = |value: &Val| match value {
            Val::Simple(doc) => Some(doc.render(None)),
            _ => None,
        };
        match options.variables.get("header-includes") {
            Some(Val::List(items)) => out.extend(items.iter().filter_map(simple)),
            Some(value) => out.extend(simple(value)),
            None => {}
        }
    }
    if out.is_empty()
        && let Some(value) = doc.meta.0.get("header-includes")
    {
        latex_boundary::header_texts(value, &mut out);
    }
    out
}

/// Reads the metadata settings of the new features and renders.
#[expect(
    clippy::too_many_arguments,
    reason = "render carries metadata and flag lookups separately"
)]
fn render(
    doc: &Pandoc,
    options: &EmbeddedPdfOptions,
    preset: Option<PdfPreset>,
    info: &DocInfo,
    lookup: &dyn Fn(&str) -> Vec<String>,
    flag: &dyn Fn(&str) -> Option<String>,
    header: &[String],
    context: &mut Context,
) -> PdfResult<Vec<u8>> {
    let mut options = options.clone();
    let native = context.compat_mode().is_native();
    let (mut standards, explicit_standards) = match &options.standards {
        Some(standards) => (standards.clone(), true),
        None => {
            let names = lookup("pdf-standard");
            let parsed: Vec<PdfStandard> = names
                .iter()
                .flat_map(|text| {
                    text.split([',', ' '])
                        .map(str::to_owned)
                        .collect::<Vec<_>>()
                })
                .filter(|name| !name.is_empty() && !name.eq_ignore_ascii_case("none"))
                .filter_map(|name| {
                    let standard = PdfStandard::parse(&name);
                    if standard.is_none() {
                        warn_help(
                            context,
                            "W_PDF_STANDARD_UNSUPPORTED",
                            format!(
                                "The embedded PDF engine does not support the standard {name}."
                            ),
                            "Use pdfa-2b, pdfa-2u or pdfua-1.",
                        );
                    }
                    standard
                })
                .collect();
            if names.is_empty() {
                (PdfStandard::defaults(), false)
            } else {
                (parsed, true)
            }
        }
    };
    let has_attachments = !options.prepend_pdfs.is_empty() || !options.append_pdfs.is_empty();
    if has_attachments {
        if explicit_standards && standards.contains(&PdfStandard::Ua1) {
            return Err(pdf_err(
                "PDF/UA-1 (--pdf-standard=pdfua-1) cannot be combined with --pdf-prepend or --pdf-append because imported pages do not preserve full /StructTreeRoot and /ParentTree remapping.",
            ));
        }
        if !explicit_standards {
            // Do not emit an invalid PDF/UA-1 claim when external pages are assembled.
            standards.retain(|std| *std != PdfStandard::Ua1);
        }
        warn_help_str(
            context,
            "W_PDF_ASSEMBLY_UNTAGGED",
            "PDF/UA-1 structure tags are omitted on assembled PDFs (--pdf-prepend/--pdf-append) because imported pages do not preserve full /StructTreeRoot remapping.",
            "Remove --pdf-prepend/--pdf-append when a tagged PDF/UA-1 document is required.",
        );
    }
    let fallback = options
        .fallback
        .or_else(|| {
            context
                .trusted_pdf_fallback()
                .and_then(PdfFallbackMode::parse)
        })
        .unwrap_or_else(|| {
            if !lookup("pdf-fallback").is_empty() {
                warn_help_str(
                    context,
                    "W_PDF_FALLBACK_UNTRUSTED",
                    "Document metadata cannot enable the external LaTeX fallback, so the engine ignores pdf-fallback.",
                    "Use --pdf-fallback=fragment or --pdf-fallback=document, or set pdf-fallback in a weavon.yaml that you trust with 'weavon trust'.",
                );
            }
            PdfFallbackMode::Off
        });

    let preamble = latex_boundary::preamble(header, doc, options.font_size_pt);
    for name in &preamble.unsupported {
        warn_help(
            context,
            "W_PDF_LATEX_PACKAGE_UNSUPPORTED",
            format!(
                "The embedded PDF engine does not support the LaTeX package {name} and skips it."
            ),
            "Use --pdf-fallback=document or an external engine, for example --pdf-engine=lualatex.",
        );
    }
    if fallback == PdfFallbackMode::Document && latex_boundary::needs_engine(doc, &preamble) {
        warn_help_str(
            context,
            "W_PDF_FALLBACK_DOCUMENT",
            "The document has raw LaTeX that the embedded PDF engine cannot typeset, so it needs an external LaTeX engine.",
            "Convert the document with --pdf-engine=lualatex, xelatex or pdflatex.",
        );
        return Err(pdf_err(format!(
            "{PDF_FALLBACK_DOCUMENT_CODE}: the document needs an external LaTeX engine."
        )));
    }
    let defaults = EmbeddedPdfOptions::default();
    if options.margin_pt == defaults.margin_pt
        && let Some(margin) = preamble.margin
    {
        options.margin_pt = margin;
    }
    if options.page_size == defaults.page_size
        && let Some(size) = preamble.page_size
    {
        options.page_size = size;
    }
    if preamble.landscape {
        options.page_size = options.page_size.landscape();
    }

    let mut css = options
        .css
        .clone()
        .or_else(|| lookup("pdf-css").into_iter().next())
        .unwrap_or_default();
    if native && !css.contains('{') && css.trim().to_ascii_lowercase().ends_with(".css") {
        let path = css.trim().to_owned();
        css = match context.read_file_limited(&path, 1 << 20) {
            Ok(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
            Err(_) => {
                context.emit_diagnostic(Diagnostic::warning(
                    "W_PDF_CSS_UNAVAILABLE",
                    format!("The embedded PDF engine cannot read the style sheet {path}."),
                ));
                String::new()
            }
        };
    }
    for block in &doc.blocks {
        if let Block::RawBlock(b) = block
            && inline_html::is_html(&b.0.0)
            && let Some(start) = b.1.find("<style")
            && let Some(open) = b.1.get(start..).and_then(|s| s.find('>'))
            && let Some(end) = b.1.find("</style>")
            && let Some(inner) = b.1.get(start + open + 1..end)
        {
            css.push('\n');
            css.push_str(inner);
        }
    }
    let sheet = css::parse_sheet(&css);
    if let Some(size) = sheet.page_size {
        let (w, h) = size.dimensions();
        if w.is_finite()
            && (72.0..=14_400.0).contains(&w)
            && h.is_finite()
            && (72.0..=14_400.0).contains(&h)
        {
            options.page_size = size;
        }
    }
    if let Some(size) = sheet.body.font_size {
        options.font_size_pt = size.resolve(options.font_size_pt);
    }
    if let Some(height) = sheet.body.line_height {
        options.line_height = height;
    }
    if let Some(columns) = sheet.body.columns {
        options.columns = columns;
    }
    if let Some(columns) = lookup("pdf-columns")
        .into_iter()
        .chain(lookup("columns"))
        .find_map(|text| text.trim().parse::<usize>().ok())
    {
        options.columns = columns;
    }

    if !options.table_of_contents
        && flag("toc")
            .or_else(|| flag("table-of-contents"))
            .and_then(|v| css::parse_bool_flag(&v))
            == Some(true)
    {
        options.table_of_contents = true;
    }
    if !options.number_sections
        && flag("numbersections")
            .or_else(|| flag("number-sections"))
            .and_then(|v| css::parse_bool_flag(&v))
            == Some(true)
    {
        options.number_sections = true;
    }
    if let Some(depth) = lookup("toc-depth")
        .into_iter()
        .find_map(|text| text.trim().parse::<usize>().ok())
    {
        options.toc_depth = depth.clamp(1, 6);
    }

    let mut settings = settings(&options, &sheet.page.default)?;
    settings.highlight_style = load_highlight_style(
        options.highlight_style.as_deref(),
        options.highlight_theme.as_ref(),
        context,
    )?;
    if settings.highlight_style.is_some() && !options.syntax_definitions.is_empty() {
        let mut registry = Registry::embedded().clone();
        registry
            .add_definitions(
                options
                    .syntax_definitions
                    .iter()
                    .map(|file| (file.path.as_str(), &*file.bytes)),
            )
            .map_err(pdf_err)?;
        settings.highlight_registry = Some(registry);
    }
    settings.heading_break = preset.map_or(0, PdfPreset::heading_break);
    settings.fallback = fallback;
    settings.pdfa = standards
        .iter()
        .any(|standard| matches!(standard, PdfStandard::A2b | PdfStandard::A2u));
    settings.macros = preamble.macros.clone();
    settings.preamble = preamble.source.clone();
    settings.lang = hyphen::HyphenLang::from_bcp47(&info.lang);
    settings.notes_title = translated_notes_title(&info.lang, context);
    settings.dir = flag("dir")
        .as_deref()
        .and_then(css::parse_direction)
        .or(sheet.para.direction)
        .or(sheet.body.direction);
    settings.text_align = preset.map_or(layout::Align::Justify, PdfPreset::text_align);
    settings.hyphens = preset.map_or(hyphen::Hyphens::Auto, PdfPreset::hyphens);
    let default_microtype = preset.is_none_or(PdfPreset::microtype);
    settings.protrusion = default_microtype;
    settings.expansion = default_microtype;
    if let Some(align) = sheet.para.text_align.or(sheet.body.text_align) {
        settings.text_align = align;
    }
    if let Some(hyphens) = sheet.para.hyphens.or(sheet.body.hyphens) {
        settings.hyphens = hyphens;
    }
    if let Some(protrusion) = sheet.para.protrusion.or(sheet.body.protrusion) {
        settings.protrusion = protrusion;
    }
    if let Some(expansion) = sheet.para.expansion.or(sheet.body.expansion) {
        settings.expansion = expansion;
    }
    if let Some(align) = flag("text-align")
        .or_else(|| flag("pdf-align"))
        .and_then(|v| layout::Align::parse(&v))
    {
        settings.text_align = align;
    }
    if let Some(hyphens) = flag("hyphens")
        .or_else(|| flag("hyphenate"))
        .and_then(|v| hyphen::Hyphens::parse(&v))
    {
        settings.hyphens = hyphens;
    }
    if let Some(microtype) = flag("microtype")
        .or_else(|| flag("pdf-microtype"))
        .and_then(|v| css::parse_bool_flag(&v))
    {
        settings.protrusion = microtype;
        settings.expansion = microtype;
    }
    if let Some(protrusion) = flag("hanging-punctuation")
        .or_else(|| flag("protrusion"))
        .and_then(|v| css::parse_bool_flag(&v))
    {
        settings.protrusion = protrusion;
    }
    if let Some(expansion) = flag("font-expansion")
        .or_else(|| flag("expansion"))
        .and_then(|v| css::parse_bool_flag(&v))
    {
        settings.expansion = expansion;
    }
    if let Some(autospace) = sheet.para.text_autospace.or(sheet.body.text_autospace) {
        settings.text_autospace = autospace;
    }
    if let Some(autospace) = flag("text-autospace").and_then(|v| cjk::TextAutospace::parse(&v)) {
        settings.text_autospace = autospace;
    }
    if let Some(trim) = sheet
        .para
        .text_spacing_trim
        .or(sheet.body.text_spacing_trim)
    {
        settings.text_spacing_trim = trim;
    }
    if let Some(trim) = flag("text-spacing-trim").and_then(|v| cjk::TextSpacingTrim::parse(&v)) {
        settings.text_spacing_trim = trim;
    }
    if let Some(lb) = sheet.para.line_break.or(sheet.body.line_break) {
        settings.line_break = lb;
    }
    if let Some(lb) = flag("line-break").and_then(|v| cjk::parse_line_break(&v)) {
        settings.line_break = lb;
    }
    if let Some(wb) = sheet.para.word_break.or(sheet.body.word_break) {
        settings.word_break = wb;
    }
    if let Some(wb) = flag("word-break").and_then(|v| cjk::parse_word_break(&v)) {
        settings.word_break = wb;
    }
    if let Some(indent) = sheet.para.text_indent.or(sheet.body.text_indent) {
        settings.text_indent = indent.resolve(options.font_size_pt);
    }
    if let Some(em) = sheet.para.text_emphasis.or(sheet.body.text_emphasis) {
        settings.text_emphasis = em;
    }
    if let Some(color) = sheet.body.color {
        settings.color = color;
    }
    for (style, rule) in settings.headings.iter_mut().zip(&sheet.headings) {
        let base = options.font_size_pt;
        if let Some(size) = rule.font_size {
            style.size = size.resolve(base);
            style.before = style.size * 0.9;
            style.after = style.size * 0.45;
        }
        if let Some(height) = rule.line_height {
            style.line_height = height;
        }
        if let Some(top) = rule.margin_top {
            style.before = top.resolve(style.size);
        }
        if let Some(bottom) = rule.margin_bottom {
            style.after = bottom.resolve(style.size);
        }
        if let Some(color) = rule.color {
            style.color = color;
        }
        if let Some(family) = &rule.family {
            style.family = Some(family.clone());
        }
        if let Some(align) = rule.text_align {
            style.align = match align {
                layout::Align::Justify => layout::Align::Start,
                other => other,
            };
        }
        style.break_before = rule.break_before;
        style.break_after = rule.break_after;
        style.string_set = rule.string_set.clone();
    }
    // Native mode may load the installed font of a CSS family name, so only
    // native mode collects the names.
    let css_families = if native {
        css_family_names(doc, &sheet)
    } else {
        Vec::new()
    };
    settings.sheet = sheet;
    let title = info.title.clone().unwrap_or_default();
    let running = |text: &Option<String>| text.as_ref().map(|text| text.replace("{title}", &title));
    settings.header = [
        running(&options.header_left),
        running(&options.header_right),
    ];
    settings.footer = [
        running(&options.footer_left),
        running(&options.footer_right),
    ];

    // Native mode orders the optional font packs and may find an installed
    // system font for the document's CJK language. Compat mode uses the core
    // faces only, so it never scans.
    let cjk = context
        .compat_mode()
        .is_native()
        .then(|| font::document_cjk_lang(doc, &info.lang))
        .flatten();

    let mut explicit = Vec::new();
    for name in EMBEDDED_FONT_FIELDS {
        let role = match name {
            "mainfont" => Role::Main,
            "monofont" => Role::Mono,
            _ => Role::Fallback,
        };
        let inherit_cjk_lang = name == "CJKmainfont";
        for value in lookup(name) {
            if let Some(mut file) = font_file(&value) {
                if inherit_cjk_lang && file.index.is_none() && file.lang.is_none() {
                    file.lang = cjk;
                }
                explicit.push((role, file));
            } else if value.contains('/') || value.contains('\\') || value.starts_with('.') {
                explicit.push((
                    role,
                    FontFile {
                        path: value,
                        index: None,
                        lang: if inherit_cjk_lang { cjk } else { None },
                    },
                ));
            } else if font::is_bundled_core_family(role, &value) {
                // Already bundled as the engine's core font for this role (works under --sandbox).
            } else if let Some(mut resolved) = font::resolve_system_font_family(context, &value) {
                if inherit_cjk_lang && resolved.index.is_none() && resolved.lang.is_none() {
                    resolved.lang = cjk;
                }
                explicit.push((role, resolved));
            } else if native {
                let help = if context.host().is_sandboxed() {
                    "With --sandbox, pass a TrueType or OpenType font file path (for example `-V mainfont=/path/font.ttf`)."
                } else {
                    "Install the font or pass a TrueType/OpenType font file path (.ttf, .otf, .ttc, .otc)."
                };
                warn_help(
                    context,
                    "W_PDF_FONT_UNAVAILABLE",
                    format!(
                        "The embedded PDF engine cannot resolve {name}='{value}'. It uses the core fonts."
                    ),
                    help,
                );
            }
        }
    }
    let watermark = options
        .watermark
        .clone()
        .or_else(|| lookup("pdf-watermark").into_iter().next())
        .map(|text| text.trim().to_owned())
        .filter(|text| !text.is_empty());
    let bates_raw = options
        .bates
        .clone()
        .or_else(|| lookup("pdf-bates").into_iter().next())
        .map(|text| text.trim().to_owned())
        .filter(|text| !text.is_empty());
    let bates = match bates_raw.as_deref() {
        Some(raw) => Some(BatesSpec::parse(raw).ok_or_else(|| {
            pdf_err(format!(
                "Invalid pdf-bates specification '{raw}': expected a trailing integer such as CASE-000001."
            ))
        })?),
        None => None,
    };

    let mut attachments = pdf::AssemblyDocs::default();
    let max_import_bytes = usize::try_from(context.limits.max_input_size)
        .unwrap_or(MAX_ASSEMBLY_BYTES)
        .min(MAX_ASSEMBLY_BYTES);
    let mut remaining_raw_bytes = max_import_bytes;
    let mut remaining_import_bytes = max_import_bytes;
    let mut remaining_objects = MAX_ASSEMBLY_OBJECTS;
    let mut attached_pages = 0usize;
    for (kind, list, target) in [
        ("prepended", &options.prepend_pdfs, &mut attachments.prepend),
        ("appended", &options.append_pdfs, &mut attachments.append),
    ] {
        for (index, pdf_bytes) in list.iter().enumerate() {
            context.check_deadline()?;
            if pdf_bytes.len() > remaining_raw_bytes {
                return Err(pdf_err(format!(
                    "The {kind} PDF #{} exceeds the {max_import_bytes}-byte cumulative assembly import limit.",
                    index + 1
                )));
            }
            remaining_raw_bytes = remaining_raw_bytes.saturating_sub(pdf_bytes.len());
            let remaining_pages = options.max_pages.saturating_sub(attached_pages);
            if remaining_pages == 0 {
                return Err(pdf_err(format!(
                    "The assembled PDF exceeds the {}-page limit. Increase the limit with -V pdf-max-pages=N (up to {MAX_EMBEDDED_MAX_PAGES}) or shorten the document.",
                    options.max_pages
                )));
            }
            if remaining_objects == 0 {
                return Err(pdf_err(format!(
                    "The assembled PDF exceeds the {MAX_ASSEMBLY_OBJECTS}-object import limit."
                )));
            }
            let imported = page_import::import_all_pages(
                pdf_bytes,
                remaining_pages,
                remaining_objects,
                remaining_import_bytes,
            )
            .map_err(|reason| {
                pdf_err(format!(
                    "Cannot import {kind} PDF #{}: {reason}.",
                    index + 1
                ))
            })?;
            attached_pages = attached_pages.saturating_add(imported.pages.len());
            remaining_objects = remaining_objects.saturating_sub(imported.objects.len());
            remaining_import_bytes = remaining_import_bytes.saturating_sub(imported.bytes_used);
            target.push(imported);
        }
    }
    let prepend_pages: usize = attachments.prepend.iter().map(|d| d.pages.len()).sum();
    let append_pages: usize = attachments.append.iter().map(|d| d.pages.len()).sum();
    settings.prepend_pages = prepend_pages;
    settings.append_pages = append_pages;
    settings.has_bates = bates.is_some();
    if has_attachments && bates.is_some() {
        settings.page_numbers = false;
        for doc_in in &mut attachments.prepend {
            doc_in.strip_bare_pagination_footers();
        }
        for doc_in in &mut attachments.append {
            doc_in.strip_bare_pagination_footers();
        }
    }

    let explicit_suppress = flag("weavon-suppress-title")
        .as_deref()
        .and_then(css::parse_bool_flag)
        == Some(true);
    let explicit_empty_title = doc.meta.0.contains_key("title") && info.title.is_none();
    let suppress_title = explicit_suppress || explicit_empty_title;
    let mut effective_info = info.clone();
    if explicit_suppress {
        effective_info.title = None;
    }

    // Only native mode searches the system fonts for the text, so only
    // native mode walks the document for it.
    let doc_text = if context.compat_mode().is_native() {
        collect_document_text(
            doc,
            &effective_info,
            &options,
            watermark.as_deref(),
            bates_raw.as_deref(),
        )
    } else {
        String::new()
    };
    let mut fonts = Fonts::load_for_text(context, &explicit, cjk, &doc_text, &css_families)?;
    fonts.set_cjk_runs(!font::is_cjk_lang_tag(&info.lang));

    // A CFF face that the PDF cannot embed leaves the font set, and the
    // layout runs again: the text then uses the next face of its fallback
    // chain. The diagnostics of the earlier layout go, as the next layout
    // gives them again.
    let before_layout = context.diagnostics().len();
    let mut unusable = Vec::new();
    let mut rendered = loop {
        context.check_deadline()?;
        let rendered = layout::render(doc, &effective_info, &settings, fonts, context)?;
        let Some((face, error)) = pdf::unusable_face(&rendered.fonts) else {
            break rendered;
        };
        let kept = context.diagnostics()[..before_layout].to_vec();
        context.clear_diagnostics();
        kept.into_iter()
            .for_each(|diagnostic| context.emit_diagnostic(diagnostic));
        unusable.push(
            Diagnostic::warning(
                "W_PDF_FONT_DAMAGED",
                format!(
                    "The embedded PDF engine cannot embed the font {} ({error}). The text uses the other fonts.",
                    face.postscript_name().unwrap_or("without a name")
                ),
            )
            .with_help("Repair the font file, or use a different font."),
        );
        fonts = rendered.fonts.without(&face)?;
    };
    unusable
        .into_iter()
        .for_each(|diagnostic| context.emit_diagnostic(diagnostic));
    let total_pages = attached_pages.saturating_add(rendered.pages.len());
    if total_pages > options.max_pages {
        return Err(pdf_err(format!(
            "The assembled PDF has {total_pages} pages, exceeding the {}-page limit. Increase the limit with -V pdf-max-pages=N (up to {MAX_EMBEDDED_MAX_PAGES}) or shorten the document.",
            options.max_pages
        )));
    }

    let stamps = build_page_stamps(
        &mut rendered,
        &attachments,
        watermark.as_deref(),
        bates.as_ref(),
    )?;
    rendered.fonts.report(context);

    let stamp = match context.source_date_epoch() {
        Some(seconds) => pdf::Stamp {
            seconds,
            salt: seconds.to_string().into_bytes(),
        },
        None => {
            let time = context.host().current_time();
            pdf::Stamp {
                seconds: time.unix_seconds,
                salt: format!("{}.{:09}", time.unix_seconds, time.nanoseconds).into_bytes(),
            }
        }
    };
    let archive = if standards.contains(&PdfStandard::A2u) {
        Some('U')
    } else if standards.contains(&PdfStandard::A2b) {
        Some('B')
    } else {
        None
    };
    let profile = pdf::Profile {
        archive,
        ua: standards.contains(&PdfStandard::Ua1),
    };
    if !suppress_title && !effective_info.title.as_deref().is_some_and(has_xml_text) {
        if profile.ua || profile.archive == Some('U') {
            effective_info.title = Some(fallback_title(&doc.blocks));
        } else if has_attachments && let Some(heading_title) = first_heading_title(&doc.blocks) {
            effective_info.title = Some(heading_title);
        }
    }
    let bytes = pdf::assemble(
        &rendered,
        &effective_info,
        &stamp,
        profile,
        &attachments,
        &stamps,
        context,
    )?;

    let mut next_profile = profile;
    if profile.ua {
        let report =
            crate::compliance::check_pdf_compliance(&bytes, crate::ComplianceStandard::PdfUa1);
        if !report.passed {
            next_profile.ua = false;
            if explicit_standards {
                let reasons: Vec<String> = report
                    .checks
                    .iter()
                    .filter(|c| !c.passed)
                    .map(|c| format!("{}: {}", c.id, c.message))
                    .collect();
                warn_help(
                    context,
                    "W_PDF_UA_NONCOMPLIANT",
                    format!(
                        "The document does not satisfy PDF/UA-1 checks ({}); omitting the PDF/UA-1 claim from XMP metadata.",
                        reasons.join("; ")
                    ),
                    "Start headings at H1 without skipping levels, provide alt text for figures, and verify with --pdf-check=pdfua-1.",
                );
            }
        }
    }
    if has_attachments && let Some(level) = profile.archive {
        let std = if level == 'B' {
            crate::ComplianceStandard::PdfA2b
        } else {
            crate::ComplianceStandard::PdfA2u
        };
        let report = crate::compliance::check_pdf_compliance(&bytes, std);
        if !report.passed {
            let reasons: Vec<String> = report
                .checks
                .iter()
                .filter(|c| !c.passed)
                .map(|c| format!("{}: {}", c.id, c.message))
                .collect();
            let detail = reasons.join("; ");
            if explicit_standards {
                let message = format!(
                    "Cannot claim {} on assembled PDF (--pdf-prepend/--pdf-append): imported pages fail compliance checks ({detail}).",
                    std.as_str()
                );
                context.emit_diagnostic(Diagnostic::error(
                    "E_PDF_PDFA_ATTACHMENT_NONCOMPLIANT",
                    message.clone(),
                ));
                return Err(pdf_err(message));
            }
            next_profile.archive = None;
            warn_help(
                context,
                "W_PDF_ASSEMBLY_NON_PDFA",
                format!(
                    "Omitting the {} compliance claim on assembled PDF because imported pages fail PDF/A checks ({detail}).",
                    std.as_str()
                ),
                "Use PDF/A-2u compliant input PDFs or pass --pdf-standard=none.",
            );
        }
    }
    if next_profile != profile {
        let mut scratch = Context::pure();
        scratch.limits = context.limits;
        return pdf::assemble(
            &rendered,
            &effective_info,
            &stamp,
            next_profile,
            &attachments,
            &stamps,
            &mut scratch,
        );
    }
    Ok(bytes)
}

/// Collects all visible text strings from the AST, document metadata, headers,
/// footers, watermarks, and Bates stamps so the font loader can resolve
/// multi-script system fallback faces on demand for uncovered grapheme clusters.
fn collect_document_text(
    doc: &Pandoc,
    info: &DocInfo,
    options: &EmbeddedPdfOptions,
    watermark: Option<&str>,
    bates: Option<&str>,
) -> String {
    use weavon_ast::walk::{Visitor, query};
    struct Collector {
        out: String,
    }
    impl Collector {
        fn push(&mut self, text: &str) {
            if !text.is_empty() {
                if !self.out.is_empty() {
                    self.out.push(' ');
                }
                self.out.push_str(text);
            }
        }
    }
    impl Visitor for Collector {
        fn inline(&mut self, inline: &weavon_ast::Inline) {
            match inline {
                weavon_ast::Inline::Str(text) => self.push(text.as_str()),
                weavon_ast::Inline::Code(content) => self.push(content.1.as_str()),
                weavon_ast::Inline::Math(_, text) => self.push(text.as_str()),
                _ => {}
            }
        }
        fn block(&mut self, block: &Block) {
            if let Block::CodeBlock(content) = block {
                self.push(content.1.as_str());
            }
        }
    }
    let mut collector = Collector { out: String::new() };
    for text in [
        info.title.as_deref(),
        info.subtitle.as_deref(),
        info.date.as_deref(),
        info.abstract_override.as_deref(),
        info.abstract_title.as_deref(),
        info.toc_title.as_deref(),
        options.header_left.as_deref(),
        options.header_right.as_deref(),
        options.footer_left.as_deref(),
        options.footer_right.as_deref(),
        watermark,
        bates,
    ]
    .into_iter()
    .flatten()
    {
        collector.push(text);
    }
    for author in &info.authors {
        collector.push(author);
    }
    query(doc, &mut collector);
    collector.out
}

/// Returns `true` when `text` still has non-whitespace content after XML 1.0
/// control-character stripping.
fn has_xml_text(text: &str) -> bool {
    text.chars()
        .any(|c| !c.is_whitespace() && !c.is_control() && !matches!(c, '\u{FFFE}' | '\u{FFFF}'))
}

/// Returns the text of the first heading with XML-valid text, if any.
fn first_heading_title(blocks: &[Block]) -> Option<String> {
    blocks.iter().find_map(|block| match block {
        Block::Header(header) => clean_texts(vec![stringify(&header.2).into_string()])
            .into_iter()
            .find(|title| has_xml_text(title)),
        _ => None,
    })
}

/// Returns the text of the first heading with XML-valid text, or `Untitled`.
fn fallback_title(blocks: &[Block]) -> String {
    first_heading_title(blocks).unwrap_or_else(|| "Untitled".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_page_sizes_and_lengths() {
        assert_eq!(PageSize::parse("A4paper"), Some(PageSize::A4));
        assert_eq!(PageSize::parse(" letter "), Some(PageSize::Letter));
        assert_eq!(PageSize::A4.dimensions(), (595.28, 841.89));
        assert_eq!(PageSize::Letter.landscape().dimensions(), (792.0, 612.0));
        assert_eq!(PageSize::A4.landscape().dimensions(), (841.89, 595.28));
        assert_eq!(PageSize::parse("6in x 9in"), Some(custom(432.0, 648.0)));
        assert_eq!(PageSize::parse("100,200"), Some(custom(100.0, 200.0)));
        assert_eq!(PageSize::parse("tabloid"), None);
        assert_eq!(parse_length("2.54cm"), Some(72.0));
        assert_eq!(parse_length("-1in"), None);
        assert_eq!(parse_length("1furlong"), None);
        assert_eq!(parse_length("0pt"), None);
        assert_eq!(parse_margin("0"), Some(0.0));
        assert_eq!(parse_margin("0pt"), Some(0.0));
        assert_eq!(parse_margin("-1pt"), None);
    }

    #[test]
    fn embedded_font_meta_text_preserves_windows_backslashes_from_yaml() {
        use weavon_ast::Format;

        let value = MetaValue::MetaInlines(vec![
            Inline::Str("C:".into()),
            Inline::RawInline(Box::new((Format("tex".into()), "\\Users".into()))),
            Inline::RawInline(Box::new((Format("tex".into()), "\\Temp".into()))),
            Inline::RawInline(Box::new((Format("tex".into()), "\\synthetic".into()))),
            Inline::Str(".ttf".into()),
        ]);
        assert_eq!(
            embedded_font_meta_text(&value),
            r"C:\Users\Temp\synthetic.ttf"
        );
    }
}

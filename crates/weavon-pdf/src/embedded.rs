//! The embedded PDF engine (ADR 31).
//!
//! The engine writes PDF 1.7 directly from the AST. It needs no TeX
//! installation and runs no external program, so it also works with a
//! sandboxed host. It uses the standard PDF fonts Helvetica and Courier
//! with the WinAnsi encoding, so the file embeds no font data.
//!
//! The page content streams are compressed with zlib. JPEG and PNG images
//! go into the file as image objects. The file is tagged for PDF/UA: it
//! has a structure tree, marked content, the document language and XMP
//! metadata.

pub(crate) mod font;
mod image;
mod layout;
mod math;
mod pdf;
mod tags;

use weavon_ast::{Meta, MetaValue, Pandoc};
use weavon_core::shared::stringify_meta;
use weavon_core::templates::Val;
use weavon_core::{Context, Error, Result, WriterOptions};

/// The size of each page.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum PageSize {
    /// US Letter, 612 x 792 points.
    #[default]
    Letter,
    /// ISO A4, 595.28 x 841.89 points.
    A4,
    /// A width and a height in points (1/72 inch).
    Custom {
        /// The page width in points.
        width_pt: f64,
        /// The page height in points.
        height_pt: f64,
    },
}

impl PageSize {
    /// Reads a page size name or two lengths.
    ///
    /// The names are `letter`, `a4`, `a3`, `a5` and `legal`, with an
    /// optional `paper` suffix, for example `a4paper`. Two lengths make a
    /// custom size, for example `210mm x 297mm` or `6in,9in`. The units are
    /// `pt`, `bp`, `mm`, `cm`, `in` and `px`. A length with no unit is in
    /// points. Returns `None` for other text.
    pub fn parse(text: &str) -> Option<Self> {
        let name = text.trim().to_ascii_lowercase();
        let name = name.strip_suffix("paper").unwrap_or(&name);
        match name {
            "letter" | "us-letter" | "usletter" => return Some(PageSize::Letter),
            "a4" => return Some(PageSize::A4),
            "a3" => return Some(custom(841.89, 1190.55)),
            "a5" => return Some(custom(419.53, 595.28)),
            "legal" => return Some(custom(612.0, 1008.0)),
            _ => {}
        }
        let compact: String = name.chars().filter(|c| !c.is_whitespace()).collect();
        let (width, height) = compact
            .split_once(',')
            .or_else(|| compact.split_once('*'))
            .or_else(|| compact.split_once('x'))?;
        let width_pt = parse_length(width)?;
        let height_pt = parse_length(height)?;
        Some(PageSize::Custom {
            width_pt,
            height_pt,
        })
    }

    /// Returns the width and the height in points.
    pub fn dimensions(&self) -> (f64, f64) {
        match *self {
            PageSize::Letter => (612.0, 792.0),
            PageSize::A4 => (595.28, 841.89),
            PageSize::Custom {
                width_pt,
                height_pt,
            } => (width_pt, height_pt),
        }
    }
}

fn custom(width_pt: f64, height_pt: f64) -> PageSize {
    PageSize::Custom {
        width_pt,
        height_pt,
    }
}

/// Reads a length such as `1in`, `2.5cm` or `11pt` and returns points.
fn parse_length(text: &str) -> Option<f64> {
    parse_points(text).filter(|points| *points > 0.0)
}

/// Reads a margin. A margin can be zero, for example `0` or `0pt`.
fn parse_margin(text: &str) -> Option<f64> {
    parse_points(text).filter(|points| *points >= 0.0)
}

fn parse_points(text: &str) -> Option<f64> {
    let text = text.trim();
    let split = text
        .find(|c: char| c.is_ascii_alphabetic())
        .unwrap_or(text.len());
    let (number, unit) = text.split_at(split);
    let number: f64 = number.trim().parse().ok()?;
    let factor = match unit.trim() {
        "" | "pt" | "bp" => 1.0,
        "mm" => 72.0 / 25.4,
        "cm" => 72.0 / 2.54,
        "in" => 72.0,
        "px" => 0.75,
        _ => return None,
    };
    let points = number * factor;
    points.is_finite().then_some(points)
}

/// The settings of the embedded PDF engine.
#[derive(Clone, Debug, PartialEq)]
pub struct EmbeddedPdfOptions {
    /// The page size. The default is [`PageSize::Letter`].
    pub page_size: PageSize,
    /// The margin on each side of the page, in points. The default is 72
    /// (one inch).
    pub margin_pt: f64,
    /// The body font size in points. The default is 11.
    pub font_size_pt: f64,
    /// The distance between two baselines, as a multiple of the font size.
    /// The default is 1.4.
    pub line_height: f64,
    /// Whether each page shows its number at the bottom. The default is
    /// `true`.
    pub page_numbers: bool,
    /// The largest number of pages. A longer document gives an error. The
    /// default is 1000.
    pub max_pages: usize,
}

impl Default for EmbeddedPdfOptions {
    fn default() -> Self {
        EmbeddedPdfOptions {
            page_size: PageSize::Letter,
            margin_pt: 72.0,
            font_size_pt: 11.0,
            line_height: 1.4,
            page_numbers: true,
            max_pages: 1000,
        }
    }
}

/// The document data for the title block and the PDF metadata.
#[derive(Clone, Debug, Default)]
struct DocInfo {
    title: Option<String>,
    subtitle: Option<String>,
    authors: Vec<String>,
    date: Option<String>,
    lang: String,
}

impl DocInfo {
    fn from_meta(meta: &Meta) -> Self {
        let first = |name: &str| meta_texts(meta, name).into_iter().next();
        DocInfo {
            title: first("title"),
            subtitle: first("subtitle"),
            authors: meta_texts(meta, "author"),
            date: first("date"),
            lang: first("lang").unwrap_or_else(|| "en".to_owned()),
        }
    }
}

/// Returns the text of each value of a metadata field. Empty text does not
/// count.
fn meta_texts(meta: &Meta, name: &str) -> Vec<String> {
    let texts = match meta.0.get(name) {
        None | Some(MetaValue::MetaBool(_)) => Vec::new(),
        Some(MetaValue::MetaList(items)) => items
            .iter()
            .map(|item| stringify_meta(item).into_string())
            .collect(),
        Some(value) => vec![stringify_meta(value).into_string()],
    };
    clean_texts(texts)
}

/// Returns the text of each value of a template variable.
fn variable_texts(options: &WriterOptions, name: &str) -> Vec<String> {
    let simple = |value: &Val| match value {
        Val::Simple(doc) => Some(doc.render(None)),
        _ => None,
    };
    let texts = match options.variables.get(name) {
        Some(Val::List(items)) => items.iter().filter_map(simple).collect(),
        Some(value) => simple(value).into_iter().collect(),
        None => Vec::new(),
    };
    clean_texts(texts)
}

fn clean_texts(texts: Vec<String>) -> Vec<String> {
    texts
        .into_iter()
        .map(|text| text.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|text| !text.is_empty())
        .collect()
}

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
/// gives the diagnostic `W_PDF_UNSUPPORTED_RAW_LATEX`.
///
/// Images load from the media bag, from `data:` URIs and through the host,
/// with the resource path and `context.limits.max_resource_size`. A
/// sandboxed host gets no network images. An image that does not load, or
/// that is not a baseline or progressive JPEG or a non-interlaced PNG, gives
/// the diagnostic `W_PDF_IMAGE_FALLBACK`, and the PDF shows its alt text.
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
    render(doc, options, &DocInfo::from_meta(&doc.meta), context)
}

/// Writes a document as PDF with the embedded engine and settings from the
/// writer options.
///
/// The settings come from the template variables first and then from the
/// metadata: `papersize`, `margin` (or a `margin=` entry of `geometry`),
/// `fontsize`, `pagestyle` (`empty` removes the page numbers), `title`,
/// `subtitle`, `author`, `date` and `lang`. A value that the engine cannot
/// read, for example `fontsize: big`, keeps the default. A value that the
/// engine reads but that is out of range, for example `fontsize: 2pt` or a
/// margin that leaves less than 72 points for the content, returns an error.
/// See [`write_embedded_pdf`] for the errors.
pub fn write_embedded_pdf_from_writer_options(
    doc: &Pandoc,
    writer_options: &WriterOptions,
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

    let mut options = EmbeddedPdfOptions::default();
    if let Some(size) = first("papersize").and_then(|text| PageSize::parse(&text)) {
        options.page_size = size;
    }
    let geometry_margin = || {
        all("geometry").into_iter().find_map(|entry| {
            entry
                .split(',')
                .find_map(|part| part.trim().strip_prefix("margin=").and_then(parse_margin))
        })
    };
    if let Some(margin) = first("margin")
        .and_then(|text| parse_margin(&text))
        .or_else(geometry_margin)
    {
        options.margin_pt = margin;
    }
    if let Some(size) = first("fontsize").and_then(|text| parse_length(&text)) {
        options.font_size_pt = size;
    }
    if first("pagestyle").as_deref() == Some("empty") {
        options.page_numbers = false;
    }

    let mut info = DocInfo::from_meta(&doc.meta);
    for (name, field) in [
        ("title", &mut info.title),
        ("subtitle", &mut info.subtitle),
        ("date", &mut info.date),
    ] {
        if let Some(text) = variable_texts(writer_options, name).into_iter().next() {
            *field = Some(text);
        }
    }
    let authors = variable_texts(writer_options, "author");
    if !authors.is_empty() {
        info.authors = authors;
    }
    if let Some(lang) = variable_texts(writer_options, "lang").into_iter().next() {
        info.lang = lang;
    }
    render(doc, &options, &info, context)
}

fn render(
    doc: &Pandoc,
    options: &EmbeddedPdfOptions,
    info: &DocInfo,
    context: &mut Context,
) -> Result<Vec<u8>> {
    let settings = settings(options)?;
    context.check_deadline()?;
    let rendered = layout::render(doc, info, &settings, context)?;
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
    pdf::assemble(&rendered, info, &stamp, context)
}

fn settings(options: &EmbeddedPdfOptions) -> Result<layout::Settings> {
    let invalid = |message: &str| Err(Error::Pdf(message.into()));
    let (width, height) = options.page_size.dimensions();
    let in_range =
        |value: f64, low: f64, high: f64| value.is_finite() && (low..=high).contains(&value);
    if !in_range(width, 72.0, 14_400.0) || !in_range(height, 72.0, 14_400.0) {
        return invalid("The page width and height must be from 72 to 14400 points.");
    }
    let margin = options.margin_pt;
    if !margin.is_finite()
        || margin < 0.0
        || width - 2.0 * margin < 72.0
        || height - 2.0 * margin < 72.0
    {
        return invalid(
            "The margins must leave at least 72 points of width and height for the content.",
        );
    }
    if !in_range(options.font_size_pt, 4.0, 96.0) {
        return invalid("The font size must be from 4 to 96 points.");
    }
    if !in_range(options.line_height, 1.0, 3.0) {
        return invalid("The line height must be from 1.0 to 3.0.");
    }
    if options.max_pages == 0 {
        return invalid("The page limit must be at least 1.");
    }
    Ok(layout::Settings {
        width,
        height,
        margin,
        font_size: options.font_size_pt,
        line_height: options.line_height,
        page_numbers: options.page_numbers,
        max_pages: options.max_pages,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_page_sizes_and_lengths() {
        assert_eq!(PageSize::parse("A4paper"), Some(PageSize::A4));
        assert_eq!(PageSize::parse(" letter "), Some(PageSize::Letter));
        assert_eq!(PageSize::A4.dimensions(), (595.28, 841.89));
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
}

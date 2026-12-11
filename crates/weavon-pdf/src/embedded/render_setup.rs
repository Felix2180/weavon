use super::*;

/// Returns `true` for a path of a TrueType or OpenType font file.
/// The template variables and metadata fields that name font files for the
/// embedded engine, in the order of the fallback chain: `mainfont` (the
/// main face; a collection also gives its bold face), `monofont` (the
/// monospaced face), `CJKmainfont` and `pdf-font` (fallback faces).
pub const EMBEDDED_FONT_FIELDS: [&str; 4] = ["mainfont", "monofont", "CJKmainfont", "pdf-font"];

/// The font file extensions that the embedded engine reads.
pub(super) const FONT_EXTENSIONS: [&str; 4] = [".ttf", ".otf", ".ttc", ".otc"];

/// Reads a font file value: a path that ends with `.ttf`, `.otf`, `.ttc`
/// or `.otc` (in any case), and for a collection an optional `#N` face
/// index, for example `msyh.ttc#1`. A value without such an extension, for
/// example the font name `Noto Serif`, is not a file.
pub(super) fn font_file(value: &str) -> Option<FontFile> {
    let is_font = |path: &str| {
        let lower = path.to_ascii_lowercase();
        FONT_EXTENSIONS.iter().any(|ext| lower.ends_with(ext))
    };
    if let Some((path, index)) = value.rsplit_once('#')
        && !index.is_empty()
        && index.len() <= 5
        && index.bytes().all(|b| b.is_ascii_digit())
        && is_font(path)
        && let Ok(index) = index.parse()
    {
        return Some(FontFile {
            path: path.to_owned(),
            index: Some(index),
            lang: None,
        });
    }
    is_font(value).then(|| FontFile {
        path: value.to_owned(),
        index: None,
        lang: None,
    })
}

/// Returns the path of the font file that a value of one of
/// [`EMBEDDED_FONT_FIELDS`] names, as the embedded engine reads it: the
/// spaces are normalized and a `#N` face index is removed. Returns `None`
/// for a value that is not a font file, for example a font name.
///
/// A host that limits file access, such as the `--sandbox` host of the
/// command line, uses this function to permit the font files that the
/// caller names.
///
/// ```
/// use weavon_pdf::embedded_font_path;
///
/// assert_eq!(embedded_font_path("/fonts/msyh.ttc#1").as_deref(), Some("/fonts/msyh.ttc"));
/// assert_eq!(embedded_font_path("Noto Serif"), None);
/// ```
pub fn embedded_font_path(value: &str) -> Option<String> {
    let clean = clean_texts(vec![value.to_owned()]).into_iter().next()?;
    font_file(&clean).map(|file| file.path)
}

/// Returns the paths of the font packs that the embedded engine reads from
/// the user data folder (`<dir>/fonts/<pack>`), in fallback order.
pub fn embedded_font_pack_paths(user_data_dir: &str) -> Vec<String> {
    font::font_pack_paths(user_data_dir)
}

/// The most distinct `font-family` names that one document may collect
/// before resolution.
pub(super) const MAX_CSS_FAMILY_NAMES: usize = 64;

/// The CSS `font-family` names of the style sheet and of the inline `style`
/// attributes in the document, in first-seen order. A generic family and a
/// CSS-wide keyword stay out.
pub(super) fn css_family_names(doc: &Pandoc, sheet: &css::Sheet) -> Vec<String> {
    use weavon_ast::walk::{Visitor, query};

    struct Collector {
        names: Vec<String>,
        seen: std::collections::HashSet<String>,
    }

    impl Collector {
        fn attr(&mut self, attr: &weavon_ast::Attr) {
            let Some(value) = attr.get("style") else {
                return;
            };
            let Some(family) = css::inline_style(value).family else {
                return;
            };
            for name in family.names {
                let key = name.trim().to_ascii_lowercase();
                if key.is_empty() || css::is_generic_family(&name) {
                    continue;
                }
                if self.seen.insert(key) {
                    self.names.push(name);
                }
            }
        }

        fn rows(&mut self, rows: &[weavon_ast::Row]) {
            for row in rows {
                self.attr(&row.attr);
                for cell in &row.cells {
                    self.attr(&cell.attr);
                }
            }
        }

        fn table(&mut self, table: &weavon_ast::Table) {
            self.attr(&table.attr);
            self.attr(&table.head.attr);
            self.rows(&table.head.rows);
            for body in &table.bodies {
                self.attr(&body.attr);
                self.rows(&body.head);
                self.rows(&body.body);
            }
            self.attr(&table.foot.attr);
            self.rows(&table.foot.rows);
        }
    }

    impl Visitor for Collector {
        fn inline(&mut self, inline: &Inline) {
            match inline {
                Inline::Code(content) => self.attr(&content.0),
                Inline::Link(content) => self.attr(&content.0),
                Inline::Image(content) => self.attr(&content.0),
                Inline::Span(content) => self.attr(&content.0),
                Inline::RawInline(content) if inline_html::is_html(&content.0.0) => {
                    for event in inline_html::events(&content.1) {
                        if let inline_html::Event::Open(_, inline_html::Tag::Span(attr)) = event {
                            self.attr(&attr);
                        }
                    }
                }
                _ => {}
            }
        }

        fn block(&mut self, block: &Block) {
            match block {
                Block::CodeBlock(content) => self.attr(&content.0),
                Block::Header(content) => self.attr(&content.1),
                Block::Figure(content) => self.attr(&content.0),
                Block::Div(content) => self.attr(&content.0),
                Block::Table(table) => self.table(table),
                _ => {}
            }
        }
    }

    let names = sheet.font_family_names();
    let mut collector = Collector {
        seen: names
            .iter()
            .map(|name| name.trim().to_ascii_lowercase())
            .collect(),
        names,
    };
    query(doc, &mut collector);
    collector.names.truncate(MAX_CSS_FAMILY_NAMES);
    collector.names
}

pub(super) fn settings(
    options: &EmbeddedPdfOptions,
    default_page: &css::PageRule,
) -> PdfResult<layout::Settings> {
    let invalid = |message: &str| Err(pdf_err(message));
    let (width, height) = options.page_size.dimensions();
    let in_range =
        |value: f64, low: f64, high: f64| value.is_finite() && (low..=high).contains(&value);
    if !in_range(width, 72.0, 14_400.0) || !in_range(height, 72.0, 14_400.0) {
        return invalid("The page width and height must be from 72 to 14400 points.");
    }
    let margin = options.margin_pt;
    if !margin.is_finite() || margin < 0.0 {
        return invalid(
            "The margins must leave at least 72 points of width and height for the content.",
        );
    }
    let top = default_page.margin_top.unwrap_or(margin);
    let right = default_page.margin_right.unwrap_or(margin);
    let bottom = default_page.margin_bottom.unwrap_or(margin);
    let left = default_page.margin_left.unwrap_or(margin);
    if !top.is_finite()
        || !right.is_finite()
        || !bottom.is_finite()
        || !left.is_finite()
        || top < 0.0
        || right < 0.0
        || bottom < 0.0
        || left < 0.0
        || width - left - right < 72.0
        || height - top - bottom < 72.0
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
    if !(1..=MAX_EMBEDDED_MAX_PAGES).contains(&options.max_pages) {
        return Err(pdf_err(format!(
            "The page limit must be from 1 to {MAX_EMBEDDED_MAX_PAGES}."
        )));
    }
    if !(1..=2).contains(&options.columns) {
        return invalid("The column count must be 1 or 2.");
    }
    let headings = std::array::from_fn(|index| {
        let size = layout::HEADING_SIZES[index] * options.font_size_pt / 11.0;
        layout::HeadingStyle {
            size,
            line_height: 1.25,
            before: size * 0.9,
            after: size * 0.45,
            color: layout::HEADING,
            family: None,
            align: layout::Align::Start,
            break_before: None,
            break_after: None,
            string_set: None,
        }
    });
    Ok(layout::Settings {
        width,
        height,
        margin,
        font_size: options.font_size_pt,
        line_height: options.line_height,
        page_numbers: options.page_numbers,
        max_pages: options.max_pages,
        columns: options.columns,
        header: [None, None],
        footer: [None, None],
        headings,
        color: layout::TEXT,
        heading_break: 0,
        fallback: PdfFallbackMode::Off,
        macros: Macros::default(),
        preamble: String::new(),
        pdfa: false,
        text_align: layout::Align::Justify,
        dir: None,
        hyphens: hyphen::Hyphens::Auto,
        lang: Some(hyphen::HyphenLang::EnUs),
        notes_title: None,
        protrusion: true,
        expansion: true,
        text_autospace: cjk::TextAutospace::Normal,
        text_spacing_trim: cjk::TextSpacingTrim::Normal,
        line_break: weavon_font::LineBreakStrictness::Normal,
        word_break: weavon_font::WordBreak::Normal,
        text_indent: 0.0,
        text_emphasis: None,
        sheet: css::Sheet::default(),
        table_of_contents: options.table_of_contents,
        toc_depth: options.toc_depth.clamp(1, 6),
        number_sections: options.number_sections,
        number_offset: options.number_offset.clone(),
        table_caption_position: options.table_caption_position,
        figure_caption_position: options.figure_caption_position,
        list_of_figures: options.list_of_figures,
        list_of_tables: options.list_of_tables,
        prepend_pages: 0,
        append_pages: 0,
        has_bates: false,
        highlight_style: None,
        highlight_registry: None,
    })
}

/// Resolves the requested highlight style name or KDE `.theme` JSON file.
pub(super) fn load_highlight_style(
    name: Option<&str>,
    preloaded: Option<&LoadedFile>,
    context: &mut Context,
) -> PdfResult<Option<HighlightStyle>> {
    let Some(raw) = name else {
        return Ok(None);
    };
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("none") {
        return Ok(None);
    }
    if trimmed.eq_ignore_ascii_case("default") || trimmed.eq_ignore_ascii_case("idiomatic") {
        return Ok(HighlightStyle::builtin("pygments"));
    }
    if let Some(style) = HighlightStyle::builtin(trimmed) {
        return Ok(Some(style));
    }
    let owned;
    let bytes: &[u8] = if let Some(file) = preloaded
        && file.path == trimmed
    {
        &file.bytes
    } else {
        owned = context
            .read_file_limited(trimmed, MAX_THEME_BYTES)
            .map_err(|_| pdf_err(format!("Could not read highlighting theme {trimmed}.")))?;
        &owned
    };
    let text = std::str::from_utf8(bytes)
        .map_err(|_| pdf_err(format!("Could not read highlighting theme {trimmed}.")))?;
    HighlightStyle::from_json(text)
        .map(Some)
        .map_err(|_| pdf_err(format!("Could not read highlighting theme {trimmed}.")))
}

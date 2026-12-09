//! The losses of the document tree for one target format.

use weavon_ast::source::{NodeKind, NodePath, NodeRef, SourceSpan, for_each_node};
use weavon_ast::{Attr, Block, Inline, Pandoc, Table};
use weavon_core::{ByteSpan, Context, FileId, PathKind, SourceMap, SpanTable};

use super::{AuditOptions, LossCategory, LossEvent, LossLocation, LossOrigin, LossSeverity};
use crate::shared::{auto_identifier, commonmark_auto_identifier};
use crate::util::{has_scheme, join_path, percent_decode};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MetadataSupport {
    All,
    StandardOnly,
    None,
}

/// The raw formats that a target keeps.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RawSupport {
    /// The target keeps raw content of each format.
    Any,
    /// The target keeps raw content of these formats only.
    Only(&'static [&'static str]),
}

/// What a target format can hold. Each `false` or each listed kind is a
/// loss.
#[derive(Debug, Clone, Copy)]
struct Profile {
    /// The tree of the target is the document tree, so nothing goes.
    lossless: bool,
    raw: RawSupport,
    /// The target drops the identifier, classes and attributes of a `Div`
    /// or a `Span`.
    drops_attributes: bool,
    /// The target keeps only the `custom-style` attribute (DOCX).
    keeps_custom_style: bool,
    /// The target has no merged cells, no second head row and no cell
    /// with blocks.
    simple_tables: bool,
    /// The target preserves table captions (for example MediaWiki `|+`).
    keeps_table_captions: bool,
    /// The target writes TeX math as text.
    math_as_text: bool,
    /// The target writes notes as text at the end, not as notes.
    flattens_notes: bool,
    /// The target has citation syntax of its own.
    keeps_citations: bool,
    /// The target writes a figure as plain blocks.
    flattens_figures: bool,
    /// The target writes an image as its alternative text.
    drops_images: bool,
    /// The target drops link destination URLs and keeps only the link text.
    drops_links: bool,
    /// The target flattens fenced/indented code blocks to plain text.
    flattens_code_blocks: bool,
    /// The target degrades definition lists to plain blocks.
    flattens_definition_lists: bool,
    /// How much document YAML metadata the target preserves.
    metadata: MetadataSupport,
    /// Whether the target embeds local images (so a missing local file is dropped
    /// rather than preserved as an `<img src="...">` reference).
    embeds_local_media: bool,
    /// The text styles that the target writes as plain text.
    plain_styles: &'static [NodeKind],
}

const ALL_STYLES: &[NodeKind] = &[
    NodeKind::Strikeout,
    NodeKind::Underline,
    NodeKind::Superscript,
    NodeKind::Subscript,
    NodeKind::SmallCaps,
];

const PLAIN_STYLES: &[NodeKind] = &[
    NodeKind::Emph,
    NodeKind::Strong,
    NodeKind::Code,
    NodeKind::Strikeout,
    NodeKind::Underline,
    NodeKind::Superscript,
    NodeKind::Subscript,
    NodeKind::SmallCaps,
];

const HTML_RAW: &[&str] = &["html", "html4", "html5"];

const BASE: Profile = Profile {
    lossless: false,
    raw: RawSupport::Any,
    drops_attributes: false,
    keeps_custom_style: false,
    simple_tables: false,
    keeps_table_captions: false,
    math_as_text: false,
    flattens_notes: false,
    keeps_citations: false,
    flattens_figures: false,
    drops_images: false,
    drops_links: false,
    flattens_code_blocks: false,
    flattens_definition_lists: false,
    metadata: MetadataSupport::All,
    embeds_local_media: false,
    plain_styles: &[],
};

/// Returns the base name of a format: `gfm+raw_html` gives `gfm`, and
/// `pdf` gives `latex`, the default intermediate writer of PDF output.
fn base_name(format: &str) -> String {
    let name = format
        .split(['+', '-'])
        .next()
        .unwrap_or(format)
        .to_ascii_lowercase();
    if name == "pdf" {
        "latex".to_owned()
    } else {
        name
    }
}

fn profile(target: &str) -> Profile {
    let only = RawSupport::Only;
    match target {
        "json" | "native" => Profile {
            lossless: true,
            keeps_citations: true,
            ..BASE
        },
        "markdown" | "markdown_phpextra" | "markdown_mmd" | "djot" => Profile {
            keeps_citations: target == "markdown",
            ..BASE
        },
        "commonmark" | "commonmark_x" | "markdown_strict" => Profile {
            raw: only(HTML_RAW),
            drops_attributes: target != "commonmark_x",
            simple_tables: true,
            flattens_figures: true,
            flattens_definition_lists: target != "commonmark_x",
            metadata: if target == "commonmark_x" {
                MetadataSupport::All
            } else {
                MetadataSupport::None
            },
            plain_styles: if target == "commonmark_x" {
                &[NodeKind::Underline, NodeKind::SmallCaps]
            } else {
                ALL_STYLES
            },
            ..BASE
        },
        "gfm" => Profile {
            raw: only(HTML_RAW),
            simple_tables: true,
            flattens_figures: true,
            flattens_definition_lists: true,
            metadata: MetadataSupport::None,
            plain_styles: &[
                NodeKind::Underline,
                NodeKind::Superscript,
                NodeKind::Subscript,
                NodeKind::SmallCaps,
            ],
            ..BASE
        },
        "html" | "html4" | "html5" | "chunkedhtml" | "revealjs" | "slidy" | "slideous" | "s5"
        | "dzslides" => Profile {
            raw: only(HTML_RAW),
            metadata: MetadataSupport::StandardOnly,
            ..BASE
        },
        "epub" | "epub2" | "epub3" => Profile {
            raw: only(HTML_RAW),
            metadata: MetadataSupport::StandardOnly,
            embeds_local_media: true,
            ..BASE
        },
        "latex" | "beamer" => Profile {
            raw: only(&["latex", "tex"]),
            keeps_citations: true,
            metadata: MetadataSupport::StandardOnly,
            ..BASE
        },
        // The embedded PDF engine typesets the document tree. It reads a
        // part of raw LaTeX and warns about the rest, and it has no
        // citation syntax.
        "embedded" => Profile {
            raw: only(&["latex", "tex"]),
            metadata: MetadataSupport::StandardOnly,
            embeds_local_media: true,
            ..BASE
        },
        "context" => Profile {
            raw: only(&["context", "tex"]),
            metadata: MetadataSupport::StandardOnly,
            ..BASE
        },
        "typst" => Profile {
            raw: only(&["typst"]),
            keeps_citations: true,
            metadata: MetadataSupport::StandardOnly,
            ..BASE
        },
        "docx" => Profile {
            raw: only(&["openxml"]),
            drops_attributes: true,
            keeps_custom_style: true,
            flattens_definition_lists: true,
            metadata: MetadataSupport::StandardOnly,
            embeds_local_media: true,
            ..BASE
        },
        "pptx" => Profile {
            raw: only(&["openxml"]),
            flattens_definition_lists: true,
            metadata: MetadataSupport::StandardOnly,
            embeds_local_media: true,
            ..BASE
        },
        "odt" | "opendocument" => Profile {
            raw: only(&["opendocument"]),
            metadata: MetadataSupport::StandardOnly,
            embeds_local_media: true,
            ..BASE
        },
        "plain" => Profile {
            raw: only(&[]),
            drops_attributes: true,
            simple_tables: true,
            math_as_text: true,
            flattens_notes: true,
            flattens_figures: true,
            drops_images: true,
            drops_links: true,
            flattens_code_blocks: true,
            flattens_definition_lists: true,
            metadata: MetadataSupport::None,
            embeds_local_media: true,
            plain_styles: PLAIN_STYLES,
            ..BASE
        },
        "rst" => Profile {
            drops_attributes: true,
            metadata: MetadataSupport::StandardOnly,
            plain_styles: &[
                NodeKind::Strikeout,
                NodeKind::Underline,
                NodeKind::SmallCaps,
            ],
            ..BASE
        },
        "org" => Profile {
            drops_attributes: true,
            keeps_citations: true,
            metadata: MetadataSupport::StandardOnly,
            plain_styles: &[NodeKind::SmallCaps],
            ..BASE
        },
        "rtf" => Profile {
            raw: only(&["rtf"]),
            drops_attributes: true,
            math_as_text: true,
            flattens_figures: true,
            metadata: MetadataSupport::StandardOnly,
            embeds_local_media: true,
            ..BASE
        },
        "man" | "ms" => Profile {
            raw: only(&["man", "ms", "roff"]),
            drops_attributes: true,
            math_as_text: true,
            flattens_figures: true,
            drops_images: target == "man",
            metadata: MetadataSupport::StandardOnly,
            embeds_local_media: target == "man",
            plain_styles: ALL_STYLES,
            ..BASE
        },
        "jira" => Profile {
            raw: only(&["jira"]),
            simple_tables: true,
            flattens_notes: true,
            flattens_figures: true,
            flattens_definition_lists: true,
            metadata: MetadataSupport::None,
            plain_styles: &[NodeKind::SmallCaps],
            ..BASE
        },
        "mediawiki" => Profile {
            raw: only(&["mediawiki", "html", "html5"]),
            simple_tables: true,
            keeps_table_captions: true,
            metadata: MetadataSupport::None,
            ..BASE
        },
        "jats" | "jats_archiving" | "jats_publishing" | "jats_articleauthoring" => Profile {
            raw: only(&["jats"]),
            keeps_citations: true,
            ..BASE
        },
        // Another target keeps raw content of its own format only.
        _ => Profile {
            raw: only(&[]),
            ..BASE
        },
    }
}

/// Returns `true` when the target keeps raw content of `format`.
fn keeps_raw(target: &str, raw: RawSupport, format: &str) -> bool {
    let format = format.to_ascii_lowercase();
    match raw {
        RawSupport::Any => true,
        RawSupport::Only(formats) => {
            format == target
                || formats.contains(&format.as_str())
                || (format == "tex" && formats.contains(&"latex"))
        }
    }
}

/// Returns the events of the document tree for the target of `options`.
///
/// An event of a node has the exact source range of the node when the
/// reader recorded the span of the node and the kind of the node did not
/// change after the read. A raw node with no span gets the range of the
/// first match of its first line in the source text, marked as not exact.
/// A node of a binary input, for example DOCX, has no range.
pub fn analyze_document(
    doc: &Pandoc,
    options: &AuditOptions,
    context: &mut Context,
) -> Vec<LossEvent> {
    let target = base_name(&options.target);
    let mut profile = profile(&target);
    apply_format_extensions(&options.target, &target, &mut profile);
    let mut walker = Walker {
        target: &target,
        profile,
        citations_processed: options.citations_processed,
        spans: context.span_table(),
        sources: context.source_map(),
        events: Vec::new(),
        images: Vec::new(),
    };
    if !profile.lossless {
        walker.metadata(&doc.meta.0);
        for_each_node(&doc.blocks, &mut |path, node| walker.visit(path, node));
    }
    let Walker {
        mut events, images, ..
    } = walker;
    if !options.media_dirs.is_empty() {
        let mut media = missing_media(
            &images,
            &options.media_dirs,
            &target,
            profile.embeds_local_media,
            context,
        );
        media.append(&mut events);
        events = media;
    }
    events
}

/// The facts of one image for the media check.
struct ImageRef {
    url: String,
    path: NodePath,
    location: Option<LossLocation>,
}

struct Walker<'a> {
    target: &'a str,
    profile: Profile,
    citations_processed: bool,
    spans: &'a SpanTable,
    sources: &'a SourceMap,
    events: Vec<LossEvent>,
    images: Vec<ImageRef>,
}

impl Walker<'_> {
    /// Returns the location of a node: its recorded span, else the first
    /// match of `needle` in the source text, else the span of the nearest
    /// recorded ancestor. Only the recorded span of the node is exact.
    fn locate(
        &self,
        path: &NodePath,
        kind: NodeKind,
        needle: Option<&str>,
    ) -> Option<LossLocation> {
        let exact = self
            .spans
            .entry(path)
            .filter(|entry| entry.kind.matches(kind))
            .and_then(|entry| self.byte_span(entry.span));
        if let Some(span) = exact {
            return self.location(span, true);
        }
        if let Some(found) = needle.and_then(|needle| self.search(needle)) {
            return Some(found);
        }
        // A later step of the reader can wrap a node, for example an
        // implicit figure. The nearest recorded ancestor holds the node.
        let mut parent = path.parent();
        while let Some(ancestor) = parent {
            if let Some(entry) = self.spans.entry(&ancestor) {
                let span = self.byte_span(entry.span)?;
                return self.location(span, false);
            }
            parent = ancestor.parent();
        }
        None
    }

    fn byte_span(&self, span: SourceSpan) -> Option<ByteSpan> {
        self.sources
            .map_concat_range(span.start, span.end)
            .or_else(|| {
                (!self.sources.is_empty()).then(|| ByteSpan::new(FileId(0), span.start, span.end))
            })
    }

    /// Returns the range of the first match of the first line of `needle`
    /// in the source text.
    fn search(&self, needle: &str) -> Option<LossLocation> {
        let needle = needle.trim();
        let needle = needle.lines().next()?.trim();
        if needle.is_empty() {
            return None;
        }
        let text = self.sources.file_content(FileId(0))?;
        let start = text.find(needle)?;
        let span = ByteSpan::new(
            FileId(0),
            u32::try_from(start).ok()?,
            u32::try_from(start + needle.len()).ok()?,
        );
        self.location(span, false)
    }

    fn location(&self, span: ByteSpan, exact: bool) -> Option<LossLocation> {
        let range = self.sources.lookup_range(span)?;
        Some(LossLocation {
            file: range.file_name,
            start_line: range.start.line,
            start_col: range.start.col,
            end_line: range.end.line,
            end_col: range.end.col,
            exact,
        })
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "each field of the loss event is a separate argument"
    )]
    fn emit(
        &mut self,
        path: &NodePath,
        kind: NodeKind,
        code: &str,
        severity: LossSeverity,
        category: LossCategory,
        message: String,
        subject: Option<String>,
        needle: Option<&str>,
    ) {
        let location = self.locate(path, kind, needle);
        let mut event = LossEvent::new(code, severity, category, LossOrigin::Target, message)
            .with_location(location);
        event.subject = subject;
        event.node_path = Some(path.clone());
        event.node_kind = Some(kind);
        self.events.push(event);
    }

    fn metadata(
        &mut self,
        meta: &std::collections::BTreeMap<weavon_ast::Text, weavon_ast::MetaValue>,
    ) {
        if self.profile.metadata == MetadataSupport::All || meta.is_empty() {
            return;
        }
        let target = self.target;
        for key in meta.keys() {
            if self.profile.metadata == MetadataSupport::StandardOnly
                && is_standard_metadata_key(key)
            {
                continue;
            }
            let location = self.search(&format!("{key}:"));
            let event = LossEvent::new(
                "metadata-dropped",
                LossSeverity::Dropped,
                LossCategory::Element,
                LossOrigin::Target,
                format!("the {target} writer drops the metadata field '{key}'"),
            )
            .with_subject(key.to_string())
            .with_location(location);
            self.events.push(event);
        }
    }

    fn visit(&mut self, path: &NodePath, node: NodeRef<'_>) -> bool {
        let target = self.target;
        let kind = node.kind();
        match node {
            NodeRef::Block(block) => match block {
                Block::RawBlock(raw) => {
                    let format = raw.0.as_str();
                    if !keeps_raw(target, self.profile.raw, format) {
                        self.emit(
                            path,
                            kind,
                            "raw-block-dropped",
                            LossSeverity::Dropped,
                            LossCategory::RawContent,
                            format!(
                                "the {target} writer drops a raw {format} block: {}",
                                preview(&raw.1)
                            ),
                            Some(format.to_owned()),
                            Some(&raw.1),
                        );
                    }
                }
                Block::Header(header) => {
                    let attr = &header.1;
                    let auto_id = !attr.id.is_empty()
                        && (attr.id == auto_identifier(&header.2, Default::default())
                            || attr.id
                                == commonmark_auto_identifier(&header.2, Default::default()));
                    if auto_id {
                        if !attr.classes.is_empty() || !attr.attributes.is_empty() {
                            let explicit =
                                Attr::new("", attr.classes.clone(), attr.attributes.clone());
                            self.attributes(path, kind, &explicit, "Header");
                        }
                    } else {
                        self.attributes(path, kind, attr, "Header");
                    }
                }
                Block::CodeBlock(code) => {
                    self.attributes(path, kind, &code.0, "CodeBlock");
                    if self.profile.flattens_code_blocks {
                        self.emit(
                            path,
                            kind,
                            "formatting-flattened",
                            LossSeverity::Flattened,
                            LossCategory::Formatting,
                            format!("the {target} writer flattens a code block to plain text"),
                            Some("code block".to_owned()),
                            None,
                        );
                    }
                }
                Block::DefinitionList(_) if self.profile.flattens_definition_lists => {
                    self.emit(
                        path,
                        kind,
                        "definition-list-degraded",
                        LossSeverity::Degraded,
                        LossCategory::Element,
                        format!(
                            "the {target} writer has no definition lists: terms and definitions degrade to plain blocks"
                        ),
                        None,
                        None,
                    );
                }
                Block::Div(div) => self.attributes(path, kind, &div.0, "Div"),
                Block::Table(table) => {
                    self.attributes(path, kind, &table.attr, "Table");
                    self.table(path, kind, table);
                }
                Block::Figure(figure) if self.profile.flattens_figures => {
                    let attr = &figure.0;
                    if !figure.1.long.is_empty() || !attr_is_empty(attr) {
                        self.emit(
                            path,
                            kind,
                            "figure-flattened",
                            LossSeverity::Flattened,
                            LossCategory::Figure,
                            format!(
                                "the {target} writer has no figures: the caption becomes plain text and the figure attributes go"
                            ),
                            None,
                            None,
                        );
                    }
                }
                _ => {}
            },
            NodeRef::Inline(inline) => self.inline(path, kind, inline, target),
            _ => {}
        }
        true
    }

    fn inline(&mut self, path: &NodePath, kind: NodeKind, inline: &Inline, target: &str) {
        match inline {
            Inline::RawInline(raw) => {
                let format = raw.0.as_str();
                if !keeps_raw(target, self.profile.raw, format) {
                    self.emit(
                        path,
                        kind,
                        "raw-inline-dropped",
                        LossSeverity::Dropped,
                        LossCategory::RawContent,
                        format!(
                            "the {target} writer drops raw {format} text: {}",
                            preview(&raw.1)
                        ),
                        Some(format.to_owned()),
                        Some(&raw.1),
                    );
                }
            }
            Inline::Span(span) => self.attributes(path, kind, &span.0, "Span"),
            Inline::Link(link) => {
                self.attributes(path, kind, &link.0, "Link");
                if self.profile.drops_links && !link.2.url.is_empty() {
                    self.emit(
                        path,
                        kind,
                        "link-destination-dropped",
                        LossSeverity::Dropped,
                        LossCategory::Element,
                        format!(
                            "the {target} writer drops the link destination {} and keeps only its text",
                            link.2.url
                        ),
                        Some(link.2.url.to_string()),
                        Some(&link.2.url),
                    );
                }
            }
            Inline::Code(code) => {
                self.attributes(path, kind, &code.0, "Code");
                if self.profile.plain_styles.contains(&kind) {
                    self.emit(
                        path,
                        kind,
                        "formatting-flattened",
                        LossSeverity::Flattened,
                        LossCategory::Formatting,
                        format!(
                            "the {target} writer has no {} style: the text stays plain",
                            style_name(kind)
                        ),
                        Some(style_name(kind).to_owned()),
                        None,
                    );
                }
            }
            Inline::Math(_, tex) if self.profile.math_as_text => {
                self.emit(
                    path,
                    kind,
                    "math-degraded",
                    LossSeverity::Degraded,
                    LossCategory::Math,
                    format!(
                        "the {target} writer writes the TeX math {} as text",
                        preview(tex)
                    ),
                    Some(tex.to_string()),
                    None,
                );
            }
            Inline::Note(_) if self.profile.flattens_notes => self.emit(
                path,
                kind,
                "note-flattened",
                LossSeverity::Flattened,
                LossCategory::Note,
                format!("the {target} writer has no footnotes: the note becomes text"),
                None,
                None,
            ),
            Inline::Cite(cite) if !self.citations_processed && !self.profile.keeps_citations => {
                let keys: Vec<String> = cite.0.iter().map(|c| format!("@{}", c.id)).collect();
                self.emit(
                    path,
                    kind,
                    "citation-flattened",
                    LossSeverity::Flattened,
                    LossCategory::Citation,
                    format!(
                        "the citation {} stays as its source text in {target} (use --citeproc to format it)",
                        keys.join("; ")
                    ),
                    Some(keys.join(";")),
                    None,
                );
            }
            Inline::Image(image) => {
                let url = image.2.url.to_string();
                if self.profile.drops_images {
                    self.emit(
                        path,
                        kind,
                        "image-dropped",
                        LossSeverity::Dropped,
                        LossCategory::Image,
                        format!(
                            "the {target} writer drops the image {url} and keeps only its alternative text"
                        ),
                        Some(url.clone()),
                        None,
                    );
                } else {
                    self.attributes(path, kind, &image.0, "Image");
                }
                let location = self.locate(path, kind, None);
                self.images.push(ImageRef {
                    url,
                    path: path.clone(),
                    location,
                });
            }
            Inline::Emph(_)
            | Inline::Strong(_)
            | Inline::Strikeout(_)
            | Inline::Underline(_)
            | Inline::Superscript(_)
            | Inline::Subscript(_)
            | Inline::SmallCaps(_)
                if self.profile.plain_styles.contains(&kind) =>
            {
                self.emit(
                    path,
                    kind,
                    "formatting-flattened",
                    LossSeverity::Flattened,
                    LossCategory::Formatting,
                    format!(
                        "the {target} writer has no {} style: the text stays plain",
                        style_name(kind)
                    ),
                    Some(style_name(kind).to_owned()),
                    None,
                );
            }
            _ => {}
        }
    }

    fn attributes(&mut self, path: &NodePath, kind: NodeKind, attr: &Attr, name: &str) {
        if !self.profile.drops_attributes || attr_is_empty(attr) {
            return;
        }
        let kept = |key: &str| self.profile.keeps_custom_style && key == "custom-style";
        let lost_keys: Vec<&str> = attr
            .attributes
            .iter()
            .map(|(key, _)| key.as_str())
            .filter(|key| !kept(key))
            .collect();
        if attr.id.is_empty() && attr.classes.is_empty() && lost_keys.is_empty() {
            return;
        }
        let mut parts = Vec::new();
        if !attr.id.is_empty() {
            parts.push(format!("#{}", attr.id));
        }
        parts.extend(attr.classes.iter().map(|class| format!(".{class}")));
        parts.extend(lost_keys.iter().map(|key| format!("{key}=")));
        let target = self.target;
        self.emit(
            path,
            kind,
            "attributes-flattened",
            LossSeverity::Flattened,
            LossCategory::Attributes,
            format!(
                "the {target} writer drops the attributes {{{}}} of a {name}; its content stays",
                parts.join(" ")
            ),
            Some(parts.join(" ")),
            None,
        );
    }

    fn table(&mut self, path: &NodePath, kind: NodeKind, table: &Table) {
        if !self.profile.simple_tables {
            return;
        }
        let rows = table
            .head
            .rows
            .iter()
            .chain(
                table
                    .bodies
                    .iter()
                    .flat_map(|body| body.head.iter().chain(&body.body)),
            )
            .chain(&table.foot.rows);
        let mut merged = 0usize;
        let mut block_cells = 0usize;
        for cell in rows.flat_map(|row| &row.cells) {
            if cell.row_span > 1 || cell.col_span > 1 {
                merged += 1;
            }
            let simple = match cell.content.as_slice() {
                [] => true,
                [one] => matches!(one, Block::Plain(_) | Block::Para(_)),
                _ => false,
            };
            if !simple {
                block_cells += 1;
            }
        }
        let target = self.target;
        let mut problems = Vec::new();
        if merged > 0 {
            problems.push(format!("{merged} merged cell(s)"));
        }
        if table.head.rows.len() > 1 {
            problems.push(format!("{} head rows", table.head.rows.len()));
        }
        if !table.caption.long.is_empty() && !self.profile.keeps_table_captions {
            problems.push("a table caption".to_owned());
        }
        if block_cells > 0 {
            problems.push(format!("{block_cells} cell(s) with block content"));
        }
        if problems.is_empty() {
            return;
        }
        self.emit(
            path,
            kind,
            "table-degraded",
            LossSeverity::Degraded,
            LossCategory::Table,
            format!(
                "the {target} writer has only simple tables, so the table structure degrades: {}",
                problems.join(", ")
            ),
            None,
            None,
        );
    }
}

/// Applies explicit target format extension toggles (such as
/// `gfm+definition_lists` or `markdown-definition_lists`) to `profile`.
fn apply_format_extensions(target_spec: &str, target: &str, profile: &mut Profile) {
    if target == "plain" {
        return;
    }
    let supported = weavon_core::supported_extensions(target);
    if !supported.contains(weavon_core::Extension::DefinitionLists) {
        return;
    }
    let spec = weavon_core::FormatSpec::parse(target_spec);
    for (enabled, ext) in &spec.changes {
        if ext.as_str() == "definition_lists" {
            profile.flattens_definition_lists = !*enabled;
        }
    }
}

/// Returns the events of the local images that are in none of the media
/// folders. A host without file access gives no event.
fn missing_media(
    images: &[ImageRef],
    dirs: &[String],
    target: &str,
    embeds_local_media: bool,
    context: &mut Context,
) -> Vec<LossEvent> {
    let mut events = Vec::new();
    let mut checked = std::collections::HashSet::new();
    for image in images {
        let url = image.url.as_str();
        if url.is_empty() || url.starts_with(['#', '/']) || has_scheme(url) {
            continue;
        }
        let path = url.split(['?', '#']).next().unwrap_or(url);
        if path.is_empty() || !checked.insert(path.to_owned()) {
            continue;
        }
        let decoded = percent_decode(path);
        // The reader put an embedded image, for example of a DOCX or an
        // EPUB file, in the media bag. It is not a file on the disk.
        if [url, path, decoded.as_str()]
            .iter()
            .any(|key| context.media.get(key).is_some())
        {
            continue;
        }
        let mut missing = true;
        for dir in dirs {
            match context.host().path_kind(&join_path(dir, &decoded), true) {
                Ok(PathKind::Missing) => {}
                // A host without file access cannot tell, so the image is not
                // reported.
                Ok(_) | Err(_) => {
                    missing = false;
                    break;
                }
            }
        }
        if missing {
            let (severity, message) = if embeds_local_media {
                (
                    LossSeverity::Dropped,
                    format!(
                        "the image file {path} is missing, so the output cannot show the image"
                    ),
                )
            } else {
                (
                    LossSeverity::Degraded,
                    format!(
                        "the local image file {path} was not found, though the {target} output keeps the image reference"
                    ),
                )
            };
            let mut event = LossEvent::new(
                "media-missing",
                severity,
                LossCategory::Media,
                LossOrigin::Reader,
                message,
            )
            .with_subject(url.to_owned())
            .with_location(image.location.clone());
            event.node_path = Some(image.path.clone());
            event.node_kind = Some(NodeKind::Image);
            events.push(event);
        }
    }
    events
}

fn is_standard_metadata_key(key: &str) -> bool {
    matches!(
        key,
        "title"
            | "subtitle"
            | "author"
            | "date"
            | "abstract"
            | "abstract-title"
            | "keywords"
            | "description"
            | "subject"
            | "lang"
            | "dir"
            | "pagetitle"
            | "title-prefix"
            | "toc-title"
            | "bibliography"
            | "csl"
            | "nocite"
            | "reference-section-title"
            | "link-citations"
            | "suppress-bibliography"
    )
}

fn attr_is_empty(attr: &Attr) -> bool {
    attr.id.is_empty() && attr.classes.is_empty() && attr.attributes.is_empty()
}

fn style_name(kind: NodeKind) -> &'static str {
    match kind {
        NodeKind::Emph => "emphasis",
        NodeKind::Strong => "strong emphasis",
        NodeKind::Code => "inline code",
        NodeKind::Strikeout => "strikeout",
        NodeKind::Underline => "underline",
        NodeKind::Superscript => "superscript",
        NodeKind::Subscript => "subscript",
        NodeKind::SmallCaps => "small caps",
        _ => "text",
    }
}

/// Returns the first 40 characters of the first line of a text.
fn preview(text: &str) -> String {
    let line = text.trim().lines().next().unwrap_or_default();
    let mut out: String = line.chars().take(40).collect();
    if line.chars().count() > 40 || text.trim().lines().nth(1).is_some() {
        out.push_str("...");
    }
    out
}

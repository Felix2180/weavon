use std::collections::{BTreeMap, HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

use weavon_archive::media::{image_size_and_mime, sanitize_media_path};
use weavon_archive::opc::Relationship;
use weavon_archive::xml::XmlElement;
use weavon_ast::{Attr, Block, Cell, ColWidth, Inline, Pandoc, Row, Target};
use weavon_core::{
    BinaryReader, Context, MediaItem, OfficeFamily, OfficeShadow, ReaderOptions, Result,
    SlideShadow, SourcePackage,
};

use crate::package::{
    A, P, Package, internal_target, rel_attr, rel_index, rel_kind, table, xml_limits,
};

mod rich;

use rich::RichText;

const DGM: &str = "http://schemas.openxmlformats.org/drawingml/2006/diagram";

pub(crate) struct PptxReader;

impl BinaryReader for PptxReader {
    fn read(&self, bytes: &[u8], options: &ReaderOptions, context: &mut Context) -> Result<Pandoc> {
        let native = context.compat_mode().is_native();
        let mut package = Package::open(bytes, &context.limits, "PPTX")?;
        let preserve_shadow = context.preserve_office_shadow();
        let shadow = if preserve_shadow {
            context.office_shadow = None;
            let names: Vec<_> = package
                .entry_names()
                .into_iter()
                .map(str::to_owned)
                .collect();
            let mut entries = BTreeMap::new();
            for name in names {
                context.check_deadline()?;
                let bytes = package.read(&name)?;
                entries.insert(name, bytes);
            }
            Some(OfficeShadow::new(
                OfficeFamily::Pptx,
                Arc::new(SourcePackage { entries }),
            ))
        } else {
            None
        };
        if let Some(shadow) = &shadow {
            package = Package::from_shadow(&shadow.package, &context.limits);
        }
        let root = package.relationships("")?;
        let part = root
            .iter()
            .find(|rel| rel_kind(rel, "officeDocument"))
            .and_then(|rel| internal_target("", rel))
            .unwrap_or_else(|| "ppt/presentation.xml".into());
        let presentation = package.xml(&part)?;
        let rels = rel_index(package.relationships(&part)?);
        let paths = presentation
            .root
            .child(P, "sldIdLst")
            .into_iter()
            .flat_map(|list| list.children_ns(P, "sldId"))
            .map(|slide| {
                rel_attr(slide, "id")
                    .and_then(|id| rels.get(id))
                    .and_then(|rel| internal_target(&part, rel))
                    .ok_or_else(|| package.error("Invalid slide relationship"))
            })
            .collect::<Result<Vec<_>>>()?;
        let slide_numbers = paths
            .iter()
            .enumerate()
            .map(|(index, path)| (path.clone(), index + 1))
            .collect();
        let mut reader = SlideReader {
            package,
            context,
            media: HashMap::new(),
            used_cells: 0,
            groups: native || options.native_features,
            native,
            preserve_shadow,
            slide_numbers: Rc::new(slide_numbers),
        };
        let mut blocks = Vec::new();
        let mut slide_shadows = Vec::new();
        for (number, path) in paths.iter().enumerate() {
            let slide = reader.slide(path, number + 1, &mut blocks)?;
            if let Some(slide) = slide {
                slide_shadows.push(slide);
            }
        }
        if let Some(mut shadow) = shadow {
            shadow.slides = slide_shadows;
            shadow.archive = Some(Arc::from(bytes));
            context.office_shadow = Some(shadow);
        }
        Ok(Pandoc {
            blocks,
            ..Pandoc::default()
        })
    }
}

struct SlideReader<'a, 'b> {
    package: Package<'a>,
    context: &'b mut Context,
    media: HashMap<String, String>,
    used_cells: usize,
    /// Native mode reads the shapes of a group (`p:grpSp`).
    groups: bool,
    native: bool,
    preserve_shadow: bool,
    /// The slide number for each slide part, for slide-jump links.
    slide_numbers: Rc<HashMap<String, usize>>,
}

impl SlideReader<'_, '_> {
    /// Returns the native-mode text reader for the slide part `path`.
    fn rich<'r>(
        &self,
        path: &'r str,
        rels: &'r HashMap<String, Relationship>,
        slides: &'r HashMap<String, usize>,
    ) -> RichText<'r> {
        RichText {
            path,
            rels,
            slides,
            xml_limits: xml_limits(&self.context.limits),
            max_depth: self.context.limits.max_nesting_depth,
        }
    }

    fn slide(
        &mut self,
        path: &str,
        number: usize,
        output: &mut Vec<Block>,
    ) -> Result<Option<SlideShadow>> {
        let xml = self.package.xml(path)?;
        let tree = xml
            .root
            .child(P, "cSld")
            .and_then(|slide| slide.child(P, "spTree"));
        if tree.is_none() && !self.native {
            return Ok(None);
        }
        let rels = rel_index(self.package.relationships(path)?);
        let related = |kind| {
            rels.values()
                .find(|rel| rel_kind(rel, kind))
                .and_then(|rel| internal_target(path, rel))
        };
        let layout_path = self.native.then(|| related("slideLayout")).flatten();
        let layout = layout_path
            .as_ref()
            .map(|path| self.package.xml(path))
            .transpose()?;
        let layout_name = layout
            .as_ref()
            .and_then(|layout| layout.root.child(P, "cSld"))
            .and_then(|slide| slide.attr_unqualified("name"));
        let slides = Rc::clone(&self.slide_numbers);
        let title_body = tree
            .and_then(|tree| tree.children_ns(P, "sp").find(|shape| is_title(shape)))
            .and_then(|shape| shape.child(P, "txBody"));
        let title = if self.native {
            title_body.map(|body| self.rich(path, &rels, &slides).line(body))
        } else {
            title_body
                .map(body_text)
                .filter(|title| !title.is_empty())
                .map(|title| vec![Inline::Str(title.into())])
        }
        .filter(|title| !title.is_empty())
        .unwrap_or_else(|| vec![Inline::Str(format!("Slide {number}").into())]);
        let start = output.len();
        output.push(Block::header(
            2,
            Attr::new(
                format!("slide-{number}"),
                vec![],
                layout_name
                    .into_iter()
                    .map(|name| ("layout".into(), name.into()))
                    .collect(),
            ),
            title,
        ));
        if let Some(tree) = tree {
            self.shapes(path, &rels, tree, output)?;
        }
        if !self.native {
            return Ok(None);
        }
        let notes_path = related("notesSlide");
        if let Some(path) = &notes_path {
            let parsed = self.package.xml(path)?;
            let mut content = Vec::new();
            if let Some(tree) = parsed
                .root
                .child(P, "cSld")
                .and_then(|slide| slide.child(P, "spTree"))
            {
                for shape in tree.children_ns(P, "sp").filter(|shape| {
                    placeholder(shape).and_then(|ph| ph.attr_unqualified("type")) == Some("body")
                }) {
                    if let Some(body) = shape.child(P, "txBody") {
                        self.rich(path, &rels, &slides)
                            .body(body, false, &mut content);
                    }
                }
            }
            output.push(Block::div(
                Attr::new("", vec!["notes".into()], vec![]),
                content,
            ));
        }
        Ok(self.preserve_shadow.then(|| SlideShadow {
            layout_name: layout_name.map(Into::into),
            layout_path: layout_path.map(Into::into),
            notes_path: notes_path.map(Into::into),
            content_hash: Some(OfficeShadow::hash_blocks(&output[start..])),
        }))
    }

    /// Reads the shapes of `tree` in document order.
    ///
    /// Native mode also reads the shapes in each group shape `p:grpSp`, at
    /// each level of nesting. Compat mode ignores group shapes, as Pandoc
    /// does. A stack of open groups replaces recursion, so that deep nesting
    /// cannot overflow a small thread stack. The XML limits bound the depth.
    fn shapes(
        &mut self,
        path: &str,
        rels: &HashMap<String, Relationship>,
        tree: &XmlElement,
        output: &mut Vec<Block>,
    ) -> Result<()> {
        let groups = self.groups;
        let native = self.native;
        let slides = Rc::clone(&self.slide_numbers);
        let multi_column = native
            && tree
                .elements()
                .flat_map(|shape| match rich::chosen_shapes(shape) {
                    Some(chosen) => chosen.elements().collect(),
                    None => vec![shape],
                })
                .filter_map(body_slot)
                .collect::<HashSet<_>>()
                .len()
                >= 2;
        let mut columns: Vec<Vec<Block>> = Vec::new();
        let mut column_indices = HashMap::new();
        let mut column_position = None;
        let mut open = vec![tree.elements()];
        while let Some(children) = open.last_mut() {
            let Some(shape) = children.next() else {
                open.pop();
                continue;
            };
            // Pandoc and PowerPoint put a shape with math in
            // `mc:AlternateContent`. Compat mode skips it, as Pandoc does.
            if native && let Some(chosen) = rich::chosen_shapes(shape) {
                open.push(chosen.elements());
                continue;
            }
            if shape.name.ns.as_deref() != Some(P) {
                continue;
            }
            let target = if let Some(slot) = multi_column.then(|| body_slot(shape)).flatten() {
                column_position.get_or_insert(output.len());
                let index = *column_indices.entry(slot).or_insert_with(|| {
                    columns.push(Vec::new());
                    columns.len() - 1
                });
                &mut columns[index]
            } else {
                &mut *output
            };
            match shape.name.local.as_str() {
                "grpSp" if groups => open.push(shape.elements()),
                "sp" if !is_title(shape) && !native => shape_text(shape, target),
                "sp" if !is_title(shape) && !is_auxiliary_placeholder(shape) => {
                    if let Some(body) = shape.child(P, "txBody") {
                        let list_default = is_body_placeholder(shape);
                        self.rich(path, rels, &slides)
                            .body(body, list_default, target);
                    }
                }
                "pic" => {
                    if let Some(image) = self.image(path, rels, shape)? {
                        target.push(Block::Para(vec![image]));
                    }
                }
                "graphicFrame" => {
                    let Some(data) = shape
                        .child(A, "graphic")
                        .and_then(|g| g.child(A, "graphicData"))
                    else {
                        continue;
                    };
                    if let Some(table) = data.child(A, "tbl") {
                        let rich = self.rich(path, rels, &slides);
                        let block = self.read_table(table, &rich)?;
                        target.push(block);
                    } else if let Some(ids) = data.child(DGM, "relIds")
                        && let Some(block) = self.diagram(path, rels, ids)?
                    {
                        target.push(block);
                    }
                }
                _ => {}
            }
        }
        if let Some(position) = column_position {
            output.insert(
                position,
                Block::div(
                    Attr::new("", vec!["columns".into()], vec![]),
                    columns
                        .into_iter()
                        .map(|blocks| {
                            Block::div(Attr::new("", vec!["column".into()], vec![]), blocks)
                        })
                        .collect(),
                ),
            );
        }
        Ok(())
    }

    fn image(
        &mut self,
        path: &str,
        rels: &HashMap<String, Relationship>,
        shape: &XmlElement,
    ) -> Result<Option<Inline>> {
        let Some(rel) = shape
            .child(P, "blipFill")
            .and_then(|fill| fill.child(A, "blip"))
            .and_then(|blip| rel_attr(blip, "embed"))
            .and_then(|id| rels.get(id))
        else {
            return Ok(None);
        };
        let Some(part) = internal_target(path, rel) else {
            return Ok(None);
        };
        let url = if let Some(name) = self.media.get(&part) {
            name.clone()
        } else {
            let contents = self.package.read(&part)?;
            if contents.len() as u64 > self.context.limits.max_resource_size {
                return Err(self.package.error("Image exceeds the resource limit"));
            }
            let (_, mime) = image_size_and_mime(&contents, Some(&part));
            let name = sanitize_media_path(&part, &contents);
            self.context.media.insert(
                name.clone(),
                MediaItem {
                    mime_type: mime.unwrap_or("application/octet-stream").into(),
                    contents,
                },
            );
            self.media.insert(part, name.to_string());
            name.into_string()
        };
        let title = shape
            .child(P, "nvPicPr")
            .and_then(|props| props.child(P, "cNvPr"))
            .and_then(|props| props.attr_unqualified("name"))
            .unwrap_or_default();
        Ok(Some(Inline::image(
            Attr::default(),
            Vec::new(),
            Target::new(url, title),
        )))
    }

    fn read_table(&mut self, element: &XmlElement, rich: &RichText<'_>) -> Result<Block> {
        let grid_width = element
            .child(A, "tblGrid")
            .map_or(0, |grid| grid.children_ns(A, "gridCol").count());
        let mut width = grid_width;
        let mut height = 0usize;
        let mut real_cells = 0usize;
        for row in element.children_ns(A, "tr") {
            height += 1;
            let count = row.children_ns(A, "tc").count();
            real_cells += count;
            width = width.max(count);
        }
        self.used_cells = height
            .max(1)
            .checked_mul(width)
            .and_then(|area| area.checked_sub(real_cells))
            .and_then(|padding| self.used_cells.checked_add(padding))
            .filter(|total| *total <= self.context.limits.max_table_cells)
            .ok_or_else(|| self.package.error("Table exceeds the cell limit"))?;
        if self.native {
            let rows = element.children_ns(A, "tr").map(|row| Row {
                cells: row
                    .children_ns(A, "tc")
                    .filter(|cell| {
                        !["hMerge", "vMerge"]
                            .iter()
                            .any(|attr| matches!(cell.attr_unqualified(attr), Some("1" | "true")))
                    })
                    .map(|cell| Cell {
                        col_span: cell_span(cell, "gridSpan", width),
                        row_span: cell_span(cell, "rowSpan", height),
                        content: cell
                            .child(A, "txBody")
                            .map_or_else(Vec::new, |body| rich.cell(body)),
                        ..Cell::default()
                    })
                    .collect(),
                ..Row::default()
            });
            let mut block = table(width, rows);
            if let Block::Table(value) = &mut block
                && let Some(grid) = element.child(A, "tblGrid")
            {
                let sizes: Vec<_> = grid
                    .children_ns(A, "gridCol")
                    .map(|col| {
                        col.attr_unqualified("w")
                            .and_then(|w| w.parse::<u32>().ok())
                            .unwrap_or_default()
                    })
                    .collect();
                let total: f64 = sizes.iter().map(|w| f64::from(*w)).sum();
                for (spec, size) in value
                    .col_specs
                    .iter_mut()
                    .zip(sizes)
                    .filter(|(_, size)| *size > 0)
                {
                    spec.width = ColWidth::ColWidth(f64::from(size) / total);
                }
            }
            return Ok(block);
        }
        let rows = element.children_ns(A, "tr").map(|row| {
            let mut cells: Vec<_> = row
                .children_ns(A, "tc")
                .map(|cell| {
                    let text = cell.child(A, "txBody").map_or_else(String::new, body_text);
                    plain_cell(text)
                })
                .collect();
            cells.resize_with(width, || plain_cell(String::new()));
            Row {
                cells,
                ..Row::default()
            }
        });
        Ok(table(width, rows))
    }

    fn diagram(
        &mut self,
        path: &str,
        rels: &HashMap<String, Relationship>,
        ids: &XmlElement,
    ) -> Result<Option<Block>> {
        let part = |name| {
            rel_attr(ids, name)
                .and_then(|id| rels.get(id))
                .and_then(|rel| internal_target(path, rel))
        };
        let Some(data) = part("dm") else {
            return Ok(None);
        };
        let doc = self.package.xml(&data)?;
        let layout = match part("lo") {
            Some(path) => self
                .package
                .xml(&path)?
                .root
                .attr_unqualified("uniqueId")
                .and_then(|id| id.rsplit('/').next())
                .unwrap_or_default()
                .to_owned(),
            None => String::new(),
        };
        let mut text = HashMap::new();
        let mut root = None;
        for pt in doc
            .root
            .child(DGM, "ptLst")
            .into_iter()
            .flat_map(|list| list.children_ns(DGM, "pt"))
        {
            let Some(id) = pt.attr_unqualified("modelId") else {
                continue;
            };
            match pt.attr_unqualified("type").unwrap_or("node") {
                "doc" => root = Some(id),
                "node" => {
                    if let Some(body) = pt.child(DGM, "t") {
                        text.insert(id, body_text(body));
                    }
                }
                _ => {}
            }
        }
        let Some(root) = root else { return Ok(None) };
        let mut children: HashMap<_, Vec<_>> = HashMap::new();
        for edge in doc
            .root
            .child(DGM, "cxnLst")
            .into_iter()
            .flat_map(|list| list.children_ns(DGM, "cxn"))
        {
            if edge.attr_unqualified("type").unwrap_or("parOf") == "parOf"
                && let (Some(from), Some(to)) = (
                    edge.attr_unqualified("srcId"),
                    edge.attr_unqualified("destId"),
                )
            {
                children.entry(from).or_default().push(to);
            }
        }
        let mut blocks = Vec::new();
        let mut seen = HashSet::new();
        for id in children.get(root).into_iter().flatten() {
            if !seen.insert(*id) {
                continue;
            }
            if let Some(title) = text.get(id) {
                blocks.push(Block::Para(vec![Inline::Strong(vec![Inline::Str(
                    title.clone().into(),
                )])]));
            }
            let items: Vec<_> = children
                .get(id)
                .into_iter()
                .flatten()
                .filter_map(|id| {
                    if !seen.insert(*id) {
                        return None;
                    }
                    Some(vec![Block::Plain(vec![Inline::Str(
                        weavon_ast::Text::from(text.get(id)?.clone()),
                    )])])
                })
                .collect();
            if !items.is_empty() {
                blocks.push(Block::BulletList(items));
            }
        }
        Ok(Some(Block::div(
            Attr::new(
                "",
                vec!["smartart".into(), layout.clone().into()],
                vec![("layout".into(), layout.into())],
            ),
            blocks,
        )))
    }
}

fn plain_cell(text: String) -> Cell {
    Cell {
        content: vec![Block::Plain(vec![Inline::Str(text.into())])],
        ..Cell::default()
    }
}

fn paragraph_text(para: &XmlElement) -> String {
    para.children_ns(A, "r")
        .filter_map(|run| run.child(A, "t"))
        .map(XmlElement::text)
        .collect::<Vec<_>>()
        .join(" ")
}

fn body_text(body: &XmlElement) -> String {
    body.children_ns(A, "p")
        .map(paragraph_text)
        .collect::<Vec<_>>()
        .join(" ")
}

fn cell_span(cell: &XmlElement, name: &str, limit: usize) -> i64 {
    let limit = i64::try_from(limit).unwrap_or(i64::MAX).max(1);
    cell.attr_unqualified(name)
        .and_then(|value| value.parse::<i64>().ok())
        .unwrap_or(1)
        .clamp(1, limit)
}

fn placeholder(shape: &XmlElement) -> Option<&XmlElement> {
    let properties = match shape.name.local.as_str() {
        "sp" => "nvSpPr",
        "pic" => "nvPicPr",
        "graphicFrame" => "nvGraphicFramePr",
        _ => return None,
    };
    shape.child(P, properties)?.child(P, "nvPr")?.child(P, "ph")
}

fn body_slot(shape: &XmlElement) -> Option<&str> {
    let ph = placeholder(shape)?;
    match ph.attr_unqualified("type") {
        Some("body" | "obj" | "pic" | "tbl") => Some(ph.attr_unqualified("idx").unwrap_or("0")),
        None => ph.attr_unqualified("idx"),
        _ => None,
    }
}

/// Returns `true` for a body placeholder: its paragraphs inherit the bullets
/// of the layout.
fn is_body_placeholder(shape: &XmlElement) -> bool {
    placeholder(shape)
        .is_some_and(|ph| matches!(ph.attr_unqualified("type"), None | Some("body" | "obj")))
}

fn is_auxiliary_placeholder(shape: &XmlElement) -> bool {
    matches!(
        placeholder(shape).and_then(|ph| ph.attr_unqualified("type")),
        Some("ftr" | "hdr" | "sldNum" | "dt")
    )
}

fn is_title(shape: &XmlElement) -> bool {
    matches!(
        shape
            .child(P, "nvSpPr")
            .and_then(|props| props.child(P, "nvPr"))
            .and_then(|props| props.child(P, "ph"))
            .and_then(|ph| ph.attr_unqualified("type")),
        Some("title" | "ctrTitle")
    )
}

fn shape_text(shape: &XmlElement, output: &mut Vec<Block>) {
    let Some(body) = shape.child(P, "txBody") else {
        return;
    };
    let mut bullets = Vec::new();
    let mut previous_level = None;
    for para in body.children_ns(A, "p") {
        let level = bullet_level(para);
        if level != previous_level {
            flush_bullets(&mut bullets, output);
        }
        previous_level = level;
        let content = vec![Inline::Str(weavon_ast::Text::from(paragraph_text(para)))];
        if level.is_some() {
            bullets.push(vec![Block::Plain(content)]);
        } else {
            output.push(Block::Para(content));
        }
    }
    flush_bullets(&mut bullets, output);
}

fn bullet_level(para: &XmlElement) -> Option<u8> {
    let props = para.child(A, "pPr");
    let explicit = props.is_some_and(|props| props.child(A, "buChar").is_some());
    let symbol = para.children_ns(A, "r").any(|run| {
        matches!(
            run.child(A, "rPr")
                .and_then(|props| props.child(A, "sym"))
                .and_then(|sym| sym.attr_unqualified("typeface")),
            Some("Wingdings" | "Wingdings 2" | "Wingdings 3")
        )
    });
    (explicit || symbol).then(|| {
        props
            .and_then(|props| props.attr_unqualified("lvl"))
            .and_then(|level| level.parse().ok())
            .unwrap_or(0)
    })
}

fn flush_bullets(bullets: &mut Vec<Vec<Block>>, output: &mut Vec<Block>) {
    if !bullets.is_empty() {
        output.push(Block::BulletList(std::mem::take(bullets)));
    }
}

use super::*;

/// Reads every entry of the package into a snapshot when the reader keeps
/// the Office shadow, so the writer can replay the parts it does not change.
pub(super) fn snapshot_package(
    zip: &mut Archive<'_>,
    context: &mut Context,
) -> Result<Option<Arc<SourcePackage>>> {
    if !context.preserve_office_shadow() {
        return Ok(None);
    }
    context.office_shadow = None;
    let mut entries = BTreeMap::new();
    let names: Vec<_> = zip.entry_names().into_iter().map(str::to_owned).collect();
    for name in names {
        context.check_deadline()?;
        if let Some(bytes) = zip.read(&name).map_err(map_read_error)? {
            entries.insert(name, bytes);
        }
    }
    Ok(Some(Arc::new(SourcePackage { entries })))
}

/// Returns the path of the main document part from the package relationships.
pub(super) fn main_part_path(
    archive: &mut PartSource<'_>,
    xml_limits: &XmlLimits,
) -> Result<String> {
    let root_rels_bytes = archive
        .read("_rels/.rels")
        .map_err(map_read_error)?
        .ok_or_else(|| Error::Some(DOC_ERROR.into()))?;
    let root_rels_doc = parse_xml_strict(root_rels_bytes, xml_limits)?;
    let root_rels = parse_relationships(&root_rels_doc);
    let main_target = root_rels
        .iter()
        .find(|r| !r.external && r.kind.ends_with("/officeDocument"))
        .map(|r| r.target.as_str())
        .ok_or_else(|| Error::Some(DOC_ERROR.into()))?;
    resolve_target("", main_target).ok_or_else(|| Error::Some(DOC_ERROR.into()))
}

/// Records the source XML of each top-level block, and the hashes of the
/// document and of its core properties, in the Office shadow.
pub(super) fn record_shadow(
    mut shadow: OfficeShadow,
    raw: &[Option<Arc<str>>],
    origins: Vec<Option<Range<usize>>>,
    doc: &Pandoc,
    meta_blocks: usize,
    bytes: &[u8],
) -> OfficeShadow {
    for (block, origin) in doc.blocks.iter().zip(origins.into_iter().skip(meta_blocks)) {
        let Some(original) = origin.and_then(|range| raw.get(range)) else {
            continue;
        };
        if let [Some(xml)] = original {
            shadow.record_block(block, Arc::clone(xml));
        } else if original.iter().all(Option::is_some) {
            let xml: String = original.iter().filter_map(Option::as_deref).collect();
            shadow.record_block(block, xml);
        }
    }
    shadow
        .blocks
        .entry(crate::shadow::document_hash(doc))
        .or_default();
    for &(key, separator) in crate::writer::CORE_PROPERTY_SEPARATORS {
        if let Some(value) = doc.meta.0.get(key) {
            let text = crate::writer::metadata::core_value(value, separator);
            shadow
                .blocks
                .entry(crate::shadow::meta_property_hash(key, &text))
                .or_default();
        }
    }
    shadow.archive = Some(Arc::from(bytes));
    shadow
}

pub(super) enum PartSource<'a> {
    Zip(Box<Archive<'a>>),
    Snapshot(&'a SourcePackage),
}

impl PartSource<'_> {
    pub(super) fn read(
        &mut self,
        path: &str,
    ) -> std::result::Result<Option<Vec<u8>>, ArchiveError> {
        match self {
            Self::Zip(zip) => zip.read(path),
            Self::Snapshot(source) => Ok(source.entries.get(path).cloned()),
        }
    }
}

/// Returns `true` when `bytes` begins with UTF-8/UTF-16 XML markup.
fn looks_like_xml(bytes: &[u8]) -> bool {
    let trimmed = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
    if trimmed.starts_with(&[0xFF, 0xFE]) || trimmed.starts_with(&[0xFE, 0xFF]) {
        return true;
    }
    trimmed
        .iter()
        .find(|b| !b.is_ascii_whitespace())
        .is_some_and(|&b| b == b'<')
}

// Scan local tag names so an alternate XML prefix or non-`.xml` part path
// cannot hide a revision. If an XML part uses UTF-16, do not replay it in
// accept or reject mode.
pub(super) fn has_revisions(source: &SourcePackage, main_part: &str) -> bool {
    source.entries.iter().any(|(path, bytes)| {
        let is_xml_part = path == main_part
            || path.ends_with(".xml")
            || (!path.starts_with("word/media/")
                && !path.starts_with("word/embeddings/")
                && looks_like_xml(bytes));
        is_xml_part
            && (bytes.contains(&0)
                || bytes.split(|&byte| byte == b'<').skip(1).any(|tag| {
                    let name = tag
                        .split(|byte| byte.is_ascii_whitespace() || matches!(byte, b'/' | b'>'))
                        .next()
                        .unwrap_or_default();
                    matches!(
                        name.rsplit(|&byte| byte == b':').next().unwrap_or_default(),
                        b"ins"
                            | b"del"
                            | b"moveFrom"
                            | b"moveTo"
                            | b"rPrChange"
                            | b"pPrChange"
                            | b"sectPrChange"
                            | b"tblPrChange"
                            | b"tblGridChange"
                            | b"tblPrExChange"
                            | b"trPrChange"
                            | b"tcPrChange"
                            | b"cellIns"
                            | b"cellDel"
                            | b"cellMerge"
                            | b"numberingChange"
                    )
                }))
    })
}

pub(super) fn map_open_error(err: ArchiveError) -> Error {
    match err {
        ArchiveError::InputTooLarge { .. }
        | ArchiveError::TooManyEntries { .. }
        | ArchiveError::DuplicateNames
        | ArchiveError::EntryTooLarge { .. }
        | ArchiveError::TotalTooLarge { .. }
        | ArchiveError::CompressionRatioExceeded { .. } => Error::Parse(err.to_string().into()),
        ArchiveError::NotEnoughBytes
        | ArchiveError::NoCentralDirectory
        | ArchiveError::Truncated
        | ArchiveError::CompoundFile(_)
        | ArchiveError::Corrupt { .. }
        | ArchiveError::Malformed(_)
        | ArchiveError::Write { .. } => {
            Error::Some(format!("couldn't unpack docx container: {err}").into())
        }
    }
}

pub(super) fn map_read_error(err: ArchiveError) -> Error {
    match err {
        ArchiveError::EntryTooLarge { .. }
        | ArchiveError::TotalTooLarge { .. }
        | ArchiveError::CompressionRatioExceeded { .. } => Error::Parse(err.to_string().into()),
        _ => Error::Some(DOC_ERROR.into()),
    }
}

pub(super) fn map_xml_error(err: XmlError) -> Error {
    if let Some(refusal) = err.native_refusal("DOCX") {
        return refusal;
    }
    match err {
        XmlError::NotUtf8 { byte, .. } => Error::Fatal(
            format!(
                "Cannot decode byte '\\x{byte:02x}': Data.Text.Internal.Encoding: Invalid UTF-8 stream"
            )
            .into(),
        ),
        XmlError::Depth(limit) => {
            Error::Parse(format!("DOCX XML nesting exceeded limit of {limit} levels").into())
        }
        XmlError::EntityBudget => Error::Parse("DOCX XML entity expansion exceeded limit".into()),
        XmlError::DomBudget => Error::Parse("DOCX XML DOM allocation exceeded limit".into()),
        _ => Error::Some(DOC_ERROR.into()),
    }
}

fn parse_xml_strict(bytes: Vec<u8>, limits: &XmlLimits) -> Result<CompactDoc> {
    CompactDoc::parse_bytes(bytes, limits).map_err(map_xml_error)
}

/// Returns the result of parsing an optional part. A syntax error drops the
/// part, as Pandoc does. A resource limit and, in native mode, an external
/// entity stop the conversion, so that the output does not lose the part
/// without a message.
pub(super) fn optional_part<T>(parsed: std::result::Result<T, XmlError>) -> Result<Option<T>> {
    match parsed {
        Ok(part) => Ok(Some(part)),
        Err(
            err @ (XmlError::Depth(_)
            | XmlError::EntityBudget
            | XmlError::DomBudget
            | XmlError::ExternalEntity { .. }),
        ) => Err(map_xml_error(err)),
        Err(_) => Ok(None),
    }
}

/// The parts of the package that the main document refers to.
pub(super) struct DocParts {
    pub(super) styles: StyleSheet,
    pub(super) numbering: Numbering,
    pub(super) footnotes: NotesPart,
    pub(super) endnotes: NotesPart,
    pub(super) comments: CommentsPart,
}

impl DocParts {
    pub(super) fn load(
        archive: &mut PartSource<'_>,
        rels_part: &str,
        doc_rels: &parts::RelsIndex,
        native: bool,
        xml_limits: &XmlLimits,
    ) -> Result<Self> {
        let child = |kind| main_child_part(rels_part, doc_rels, kind, native);
        let styles = load_optional_part(archive, child("/styles"), xml_limits)?
            .map(|doc| StyleSheet::parse(&doc))
            .unwrap_or_default();
        let numbering = match load_optional_part_bytes(archive, child("/numbering")) {
            Some(bytes) => optional_part(Numbering::parse_bytes(bytes, xml_limits))?,
            None => None,
        }
        .unwrap_or_default();
        let footnotes = load_notes_part(archive, child("/footnotes"), "footnote", xml_limits)?;
        let endnotes = load_notes_part(archive, child("/endnotes"), "endnote", xml_limits)?;
        let comments = load_comments_part(archive, child("/comments"), xml_limits)?;
        Ok(Self {
            styles,
            numbering,
            footnotes,
            endnotes,
            comments,
        })
    }

    pub(super) fn has_external_tables(&self) -> bool {
        self.footnotes.has_tables() || self.endnotes.has_tables() || self.comments.has_tables()
    }
}

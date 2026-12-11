//! Bounded, iterative, namespace-aware XML DOM parser and serializer.
//!
//! Designed for strict OOXML (DOCX/PPTX/XLSX), ODF (ODT/FODT), EPUB (OPF/NCX),
//! and future XML readers without recursion on document depth.

use std::fmt;
use std::ops::Range;
use std::sync::Arc;

use weavon_ast::Text;
use weavon_core::{Context, Error, Limits, XmlMemory};

mod chars;
mod element;
mod parser;

pub use chars::{first_invalid_xml_char, is_valid_xml_char};
pub use element::{
    Elements, FilteredElements, escape_xml_attr, escape_xml_text, escape_xml_text_apos,
    escape_xml_text_quot, is_illegal_xml_1_0_char, strip_illegal_xml_1_0_chars,
};
use parser::parse_nodes;
pub(crate) use parser::resolve_builtin_or_char_ref;

/// Default maximum bytes expanded by entity references in one document (16 MiB).
pub const DEFAULT_MAX_ENTITY_BYTES: usize = 16 << 20;

/// Default maximum number of internal-subset `<!ENTITY>` declarations.
pub const DEFAULT_MAX_ENTITIES: usize = 100_000;

/// Default maximum size of a single attribute value in bytes (16 MiB).
pub const DEFAULT_MAX_ATTR_BYTES: usize = 16 << 20;

const NODE_BYTES: usize = std::mem::size_of::<XmlNode>();
const ATTR_BYTES: usize = std::mem::size_of::<(QName, Text)>();
const NS_DECL_BYTES: usize = std::mem::size_of::<(Option<Arc<str>>, Arc<str>)>();
const SHARED_STR_BYTES: usize = 2 * std::mem::size_of::<usize>();
const ENTITY_BYTES: usize = std::mem::size_of::<(Text, Text)>();

/// Maximum depth of nested entity expansion.
const MAX_ENTITY_DEPTH: usize = 64;

/// The largest attribute count for a linear check of resolved names.
const LINEAR_ATTR_CHECK_MAX: usize = 32;

/// Cap on the initial `Vec` capacity pre-reserved for non-`xmlns` attributes
/// on a single start tag so attacker-controlled inputs cannot over-allocate
/// ahead of DOM budget enforcement.
const INITIAL_ATTR_RESERVE_MAX: usize = 16;

const XML_NS_URI: &str = "http://www.w3.org/XML/1998/namespace";
const XMLNS_NS_URI: &str = "http://www.w3.org/2000/xmlns/";

/// Resource limits enforced by [`parse`].
#[derive(Debug, Clone)]
pub struct XmlLimits {
    /// Maximum element nesting depth.
    pub max_depth: usize,
    /// Maximum cumulative bytes added by entity expansion across text and attributes.
    pub max_entity_bytes: usize,
    /// Maximum number of `<!ENTITY>` declarations in the internal DTD subset.
    pub max_entities: usize,
    /// Maximum byte length of any single attribute value.
    pub max_attr_bytes: usize,
    /// The largest memory, in bytes, of all trees that share `memory`. Each
    /// element, attribute, text node and string counts at its size.
    pub max_dom_bytes: usize,
    /// The count that each parse with these limits adds its trees to.
    pub memory: XmlMemory,
    /// What a `SYSTEM` or `PUBLIC` entity declaration does.
    pub external_entities: ExternalEntities,
}

/// What the parser does with an entity declaration that names an external
/// resource. The parser never loads the resource.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ExternalEntities {
    /// The declaration binds nothing, so a reference to its name is an
    /// unknown entity. Pandoc does this.
    #[default]
    Ignore,
    /// The declaration binds its name, and a reference to the name is an
    /// [`XmlError::ExternalEntity`].
    Refuse,
}

impl XmlLimits {
    /// Derives XML limits from [`weavon_core::Limits`] with a new memory
    /// count. Use [`XmlLimits::for_document`] for the parts of a document.
    pub fn from_limits(limits: &Limits) -> Self {
        Self::with_memory(limits, XmlMemory::default())
    }

    /// Derives XML limits from the limits of `context` that add each tree
    /// to the XML memory of the conversion, so that all parts of one
    /// document share [`Limits::max_xml_memory`].
    pub fn for_document(context: &Context) -> Self {
        let external_entities = if context.compat_mode().is_native() {
            ExternalEntities::Refuse
        } else {
            ExternalEntities::Ignore
        };
        Self {
            external_entities,
            ..Self::with_memory(&context.limits, context.xml_memory())
        }
    }

    fn with_memory(limits: &Limits, memory: XmlMemory) -> Self {
        let cap = usize::try_from(limits.max_resource_size).unwrap_or(usize::MAX);
        Self {
            max_depth: limits.max_nesting_depth,
            max_entity_bytes: DEFAULT_MAX_ENTITY_BYTES.min(cap),
            max_entities: DEFAULT_MAX_ENTITIES,
            max_attr_bytes: DEFAULT_MAX_ATTR_BYTES.min(cap),
            max_dom_bytes: usize::try_from(limits.max_xml_memory).unwrap_or(usize::MAX),
            memory,
            external_entities: ExternalEntities::Ignore,
        }
    }

    /// Returns the bytes that a new tree can still use.
    pub fn remaining(&self) -> usize {
        let used = usize::try_from(self.memory.used()).unwrap_or(usize::MAX);
        self.max_dom_bytes.saturating_sub(used)
    }

    /// Returns the number of nodes that fit in [`XmlLimits::remaining`],
    /// for a reader that builds nodes without [`parse`].
    pub fn nodes_left(&self) -> usize {
        self.remaining() / NODE_BYTES
    }

    /// Adds `bytes` of a finished tree to the shared memory count.
    pub fn commit(&self, bytes: usize) {
        self.memory.add(u64::try_from(bytes).unwrap_or(u64::MAX));
    }
}

impl Default for XmlLimits {
    fn default() -> Self {
        Self::from_limits(&Limits::default())
    }
}

/// Per-format parsing options for [`parse`].
#[derive(Debug, Clone, Copy, Default)]
pub struct XmlOptions {
    /// When `true`, resolve HTML5 named character references (e.g. `&eacute;`)
    /// even without an internal DTD declaration. DOCX/ODT/EPUB set this `false`.
    pub html_entities: bool,
    /// Looks up an entity after the internal DTD and HTML entity tables.
    pub extra_entities: Option<fn(&str) -> Option<&'static str>>,
}

impl PartialEq for XmlOptions {
    fn eq(&self, other: &Self) -> bool {
        self.html_entities == other.html_entities
            && match (self.extra_entities, other.extra_entities) {
                // Compare the stored function addresses.
                (Some(left), Some(right)) => std::ptr::fn_addr_eq(left, right),
                (None, None) => true,
                _ => false,
            }
    }
}

impl Eq for XmlOptions {}

/// A namespace-resolved XML qualified name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QName {
    /// Resolved namespace URI, if any (interned across the document).
    pub ns: Option<Arc<str>>,
    /// Namespace prefix as written in the XML, if any (interned across the document).
    pub prefix: Option<Arc<str>>,
    /// Local name (after `:` if prefixed).
    pub local: Text,
}

/// One child node of an [`XmlElement`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum XmlNode {
    /// A child element.
    Element(XmlElement),
    /// Character data.
    Text(Text),
}

/// An XML element node.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct XmlElement {
    /// Qualified element name.
    pub name: QName,
    /// Non-`xmlns` attributes in document order.
    pub attrs: Vec<(QName, Text)>,
    /// Namespace declarations (`xmlns` -> `None`, `xmlns:p` -> `Some("p")`)
    /// declared directly on this element, in document order.
    pub ns_decls: Vec<(Option<Arc<str>>, Arc<str>)>,
    /// Child nodes (elements and text).
    pub children: Vec<XmlNode>,
}

/// A parsed XML document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct XmlDoc {
    /// The single root element.
    pub root: XmlElement,
}

/// An XML fragment with its top-level nodes in input order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct XmlFragment {
    /// Top-level elements and text.
    pub nodes: Vec<XmlNode>,
}

/// The tree bytes that one parse uses, against the budget of its limits.
#[derive(Debug, Clone, Copy)]
pub struct DomCharge {
    budget: usize,
    used: usize,
}

impl DomCharge {
    /// Starts at zero bytes, with the bytes that `limits` still allows.
    pub fn new(limits: &XmlLimits) -> Self {
        Self {
            budget: limits.remaining(),
            used: 0,
        }
    }

    /// Adds `bytes`, then returns [`XmlError::DomBudget`] when the total is
    /// more than the budget.
    #[inline]
    pub fn charge(&mut self, bytes: usize) -> Result<(), XmlError> {
        self.add(bytes);
        if self.used > self.budget {
            return Err(XmlError::DomBudget);
        }
        Ok(())
    }

    /// Adds `bytes` with no check. The next [`DomCharge::charge`] counts them.
    #[inline]
    pub fn add(&mut self, bytes: usize) {
        self.used = self.used.saturating_add(bytes);
    }

    /// The bytes added.
    pub fn used(&self) -> usize {
        self.used
    }

    /// The bytes that stay in the budget.
    #[inline]
    pub fn left(&self) -> usize {
        self.budget.saturating_sub(self.used)
    }
}

/// A position in the input.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct XmlPos {
    /// Line number, starting at 1.
    pub line: usize,
    /// Column number, starting at 1.
    pub column: usize,
    /// Character offset, starting at 0.
    pub offset: usize,
}

impl XmlPos {
    /// Returns the position of `byte_offset` in `input`. An offset inside a
    /// character counts as the start of that character.
    pub fn at(input: &str, byte_offset: usize) -> Self {
        let prefix = &input[..floor_char_boundary(input, byte_offset)];
        let mut pos = Self {
            line: 1,
            column: 1,
            offset: 0,
        };
        for ch in prefix.chars() {
            pos.offset += 1;
            if ch == '\n' {
                pos.line += 1;
                pos.column = 1;
            } else {
                pos.column += 1;
            }
        }
        pos
    }
}

impl fmt::Display for XmlPos {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{} ({})", self.line, self.column, self.offset)
    }
}

/// Errors from XML decoding and parsing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum XmlError {
    /// XML syntax or well-formedness error.
    Syntax {
        /// Start of the error span.
        start: XmlPos,
        /// End of the error span, exclusive.
        end: XmlPos,
        /// Error description.
        detail: Text,
    },
    /// Element nesting exceeded `max_depth`.
    Depth(usize),
    /// Entity expansion or declaration count exceeded configured bounds.
    EntityBudget,
    /// Total DOM node count or allocated string bytes exceeded configured bounds.
    DomBudget,
    /// Reference to an undeclared named entity.
    UnknownEntity {
        /// Start of the error span.
        start: XmlPos,
        /// End of the error span, exclusive.
        end: XmlPos,
        /// Name of the entity.
        name: Text,
    },
    /// Reference to an entity that the DTD declares as external
    /// (`SYSTEM` or `PUBLIC`). The parser never loads it.
    ExternalEntity {
        /// Start of the error span.
        start: XmlPos,
        /// End of the error span, exclusive.
        end: XmlPos,
        /// Name of the entity, after a `%` for a parameter entity.
        name: Text,
        /// The system identifier of the declaration.
        system_id: Text,
    },
    /// Input bytes are not valid UTF-8.
    NotUtf8 {
        /// First invalid byte.
        byte: u8,
        /// Byte offset of the first invalid byte.
        offset: usize,
    },
}

impl XmlError {
    /// Formats the error with Pandoc-style positions.
    pub fn format_pandoc(&self) -> Text {
        match self {
            XmlError::Syntax { start, end, detail } => format!("{start}-{end}: {detail}").into(),
            XmlError::UnknownEntity { start, end, name } => {
                format!("{start}-{end}: Unresolved entity &{name};").into()
            }
            XmlError::ExternalEntity {
                start, end, name, ..
            } => format!("{start}-{end}: Unresolved entity {}", reference(name)).into(),
            XmlError::Depth(limit) => {
                format!("XML nesting exceeded limit of {limit} levels").into()
            }
            XmlError::EntityBudget => "XML entity expansion exceeded limit".into(),
            XmlError::DomBudget => "XML DOM allocation exceeded limit".into(),
            XmlError::NotUtf8 { byte, .. } => {
                format!(
                    "Cannot decode byte '\\x{byte:02x}': Data.Text.Internal.Encoding: Invalid UTF-8 stream"
                ).into()
            }
        }
    }
}

impl fmt::Display for XmlError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.format_pandoc())
    }
}

impl std::error::Error for XmlError {}

const MAX_SHOWN_SYSTEM_ID: usize = 200;

/// Returns the reference to the entity `name` as XML writes it: `&name;`,
/// or `%name;` for a parameter entity.
fn reference(name: &str) -> String {
    if name.starts_with('%') {
        format!("{name};")
    } else {
        format!("&{name};")
    }
}

impl XmlError {
    /// Returns the refusal for a reference to an external entity in the XML
    /// of a `format` file (for example `DOCX`), and `None` for each other
    /// error. Only native mode gives [`XmlError::ExternalEntity`], because
    /// only there [`XmlLimits::for_document`] sets [`ExternalEntities::Refuse`].
    pub fn native_refusal(&self, format: &str) -> Option<Error> {
        let XmlError::ExternalEntity {
            name, system_id, ..
        } = self
        else {
            return None;
        };
        let shown: String = system_id.chars().take(MAX_SHOWN_SYSTEM_ID).collect();
        let reference = reference(name);
        Some(Error::Parse(
            format!(
                "The {format} file uses the external entity {reference} (system identifier {shown:?}) in its XML. Weavon does not load external entities, so it refuses the file. Remove the DOCTYPE declaration and the entity reference from the XML."
            )
            .into(),
        ))
    }
}
/// Decodes strict UTF-8 bytes, stripping an optional UTF-8 BOM.
pub fn decode_utf8(bytes: &[u8]) -> Result<&str, XmlError> {
    let stripped = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
    let bom_len = bytes.len() - stripped.len();
    std::str::from_utf8(stripped).map_err(|err| {
        let idx = err.valid_up_to();
        let byte = stripped.get(idx).copied().unwrap_or(0);
        XmlError::NotUtf8 {
            byte,
            offset: bom_len + idx,
        }
    })
}

/// Releases a tree of [`XmlNode`] values iteratively without overflowing the
/// call stack on deeply nested XML documents.
pub fn drop_nodes(mut nodes: Vec<XmlNode>) {
    while let Some(node) = nodes.pop() {
        if let XmlNode::Element(mut element) = node {
            nodes.append(&mut element.children);
        }
    }
}

/// Validates an XML namespace binding (`xmlns="..."` when `prefix` is `None`,
/// or `xmlns:prefix="..."` when `Some(prefix)`) against the XML Namespaces 1.0
/// reserved-prefix and reserved-URI rules.
pub fn check_xmlns_binding(prefix: Option<&str>, uri: &str) -> Result<(), &'static str> {
    match prefix {
        None => {
            if uri == XML_NS_URI || uri == XMLNS_NS_URI {
                return Err("reserved namespace URI cannot be bound to default namespace");
            }
        }
        Some("") => return Err("empty namespace prefix"),
        Some("xmlns") => return Err("prefix 'xmlns' cannot be declared"),
        Some("xml") => {
            if uri != XML_NS_URI {
                return Err(
                    "prefix 'xml' can only be bound to http://www.w3.org/XML/1998/namespace",
                );
            }
        }
        Some(_) => {
            if uri == XML_NS_URI || uri == XMLNS_NS_URI {
                return Err("reserved namespace URI cannot be bound to prefix");
            }
        }
    }
    Ok(())
}

/// Parses an XML document string into an [`XmlDoc`] within `limits`.
pub fn parse(input: &str, limits: &XmlLimits, options: XmlOptions) -> Result<XmlDoc, XmlError> {
    parse_with_namespaces(input, limits, options, &[])
}

/// Parses an XML document string into an [`XmlDoc`] within `limits`,
/// pre-binding `default_namespaces` (`(prefix, uri)`) in the initial namespace
/// scope so well-known undeclared prefixes (such as OOXML `a14`) resolve
/// cleanly while keeping general XML namespace checking strict.
pub fn parse_with_namespaces(
    input: &str,
    limits: &XmlLimits,
    options: XmlOptions,
    default_namespaces: &[(&str, &str)],
) -> Result<XmlDoc, XmlError> {
    let input = input.strip_prefix('\u{FEFF}').unwrap_or(input);
    let mut nodes = parse_nodes(input, limits, options, false, None, default_namespaces)?;
    match nodes.pop() {
        Some(XmlNode::Element(root)) => Ok(XmlDoc { root }),
        _ => Err(syntax_at(
            input,
            input.len()..input.len(),
            "missing root element",
        )),
    }
}

/// Parses zero or more top-level text and element nodes with one shared budget.
pub fn parse_fragment(
    input: &str,
    limits: &XmlLimits,
    options: XmlOptions,
) -> Result<XmlFragment, XmlError> {
    parse_nodes(input, limits, options, true, None, &[]).map(|nodes| XmlFragment { nodes })
}

/// Parses zero or more top-level text and element nodes with one shared budget,
/// notifying `on_pi` for each processing instruction with `(parent_element, target, content)`.
///
/// `parent_element` is the 0-based pre-order index of the containing element in the
/// returned fragment, or `None` when the instruction appears at the top level.
pub fn parse_fragment_with_pi<F>(
    input: &str,
    limits: &XmlLimits,
    options: XmlOptions,
    mut on_pi: F,
) -> Result<XmlFragment, XmlError>
where
    F: FnMut(Option<usize>, &str, &str),
{
    parse_nodes(input, limits, options, true, Some(&mut on_pi), &[])
        .map(|nodes| XmlFragment { nodes })
}

type PiCallback<'pi> = &'pi mut dyn FnMut(Option<usize>, &str, &str);

fn floor_char_boundary(s: &str, mut idx: usize) -> usize {
    idx = idx.min(s.len());
    while idx > 0 && !s.is_char_boundary(idx) {
        idx -= 1;
    }
    idx
}

fn syntax_at(input: &str, span: Range<usize>, detail: impl Into<Text>) -> XmlError {
    XmlError::Syntax {
        start: XmlPos::at(input, span.start),
        end: XmlPos::at(input, span.end),
        detail: detail.into(),
    }
}

/// Counts `=` bytes outside quoted attribute values so values containing many
/// `=` characters do not inflate attribute-count estimates.
fn count_unquoted_eq(bytes: &[u8]) -> usize {
    let mut count = 0usize;
    let mut quote: Option<u8> = None;
    for &b in bytes {
        if let Some(q) = quote {
            if b == q {
                quote = None;
            }
        } else if b == b'"' || b == b'\'' {
            quote = Some(b);
        } else if b == b'=' {
            count += 1;
        }
    }
    count
}

#[cfg(test)]
mod tests {
    use super::*;

    fn native() -> XmlLimits {
        XmlLimits {
            external_entities: ExternalEntities::Refuse,
            ..XmlLimits::default()
        }
    }

    #[test]
    fn a_reference_to_an_external_entity_names_the_entity_and_its_system_id() {
        let limits = native();
        for (decl, system_id) in [
            (r#"SYSTEM "file:///etc/hosts""#, "file:///etc/hosts"),
            (
                r#"PUBLIC "-//X//Y" 'http://127.0.0.1/x'"#,
                "http://127.0.0.1/x",
            ),
            ("SYSTEM\n\t'a b'", "a b"),
        ] {
            for body in ["<r>&x;</r>", r#"<r a="&x;"/>"#] {
                let input = format!("<!DOCTYPE r [<!ENTITY x {decl}>]>{body}");
                let err = parse(&input, &limits, XmlOptions::default()).err();
                let Some(XmlError::ExternalEntity {
                    name,
                    system_id: id,
                    ..
                }) = &err
                else {
                    unreachable!("{input}: {err:?}");
                };
                assert_eq!((name.as_str(), id.as_str()), ("x", system_id), "{input}");
                let pandoc = err
                    .as_ref()
                    .map(XmlError::format_pandoc)
                    .unwrap_or_default();
                assert!(pandoc.ends_with(": Unresolved entity &x;"), "{pandoc}");
            }
        }
    }

    #[test]
    fn an_unused_external_entity_is_not_an_error() {
        let unused = r#"<!DOCTYPE r [<!ENTITY x SYSTEM "file:///etc/hosts">]><r>a</r>"#;
        assert!(parse(unused, &native(), XmlOptions::default()).is_ok());
        let undeclared = parse(
            "<!DOCTYPE r []><r>&y;</r>",
            &native(),
            XmlOptions::default(),
        );
        assert!(matches!(undeclared, Err(XmlError::UnknownEntity { .. })));
    }

    #[test]
    fn the_first_declaration_of_an_entity_binds_it() {
        let internal = r#"<!ENTITY x "in">"#;
        let external = r#"<!ENTITY x SYSTEM "file:///etc/hosts">"#;
        let text = |first: &str, second: &str, limits: &XmlLimits| {
            let input = format!("<!DOCTYPE r [{first}{second}]><r>&x;</r>");
            parse(&input, limits, XmlOptions::default()).map(|doc| doc.root.text())
        };
        assert_eq!(text(internal, external, &native()), Ok("in".into()));
        assert!(matches!(
            text(external, internal, &native()),
            Err(XmlError::ExternalEntity { .. })
        ));
        let pandoc = XmlLimits::default();
        assert_eq!(text(internal, external, &pandoc), Ok("in".into()));
        assert_eq!(text(external, internal, &pandoc), Ok("in".into()));
    }

    #[test]
    fn a_used_external_parameter_entity_is_an_error_in_native_mode() {
        let used = r#"<!DOCTYPE r [<!ENTITY % pe SYSTEM "file:///etc/hosts"> %pe;]><r/>"#;
        let err = parse(used, &native(), XmlOptions::default()).err();
        let Some(XmlError::ExternalEntity {
            name, system_id, ..
        }) = &err
        else {
            unreachable!("{err:?}");
        };
        assert_eq!(
            (name.as_str(), system_id.as_str()),
            ("%pe", "file:///etc/hosts")
        );
        let Some(Error::Parse(message)) = err.as_ref().and_then(|e| e.native_refusal("DOCX"))
        else {
            unreachable!("a parameter entity has a refusal");
        };
        assert!(
            message.contains("external entity %pe; (system"),
            "{message}"
        );
        assert!(parse(used, &XmlLimits::default(), XmlOptions::default()).is_ok());
        for input in [
            r#"<!DOCTYPE r [<!ENTITY % pe SYSTEM "file:///etc/hosts">]><r/>"#,
            r#"<!DOCTYPE r [<!ENTITY % pe "<!ENTITY x 'y'>"> <!ENTITY % pe SYSTEM "file:///etc/hosts"> %pe;]><r/>"#,
            r#"<!DOCTYPE r SYSTEM "file:///etc/hosts"><r/>"#,
        ] {
            assert!(
                parse(input, &native(), XmlOptions::default()).is_ok(),
                "{input}"
            );
        }
    }

    #[test]
    fn a_declaration_with_a_malformed_external_identifier_binds_nothing() {
        for decl in [
            r#"SYSTEMX "file:///etc/hosts""#,
            r#"SYSTEM"file:///etc/hosts""#,
            "SYSTEM",
            r#"PUBLIC "-//X//Y""#,
            r#"PUBLIC "-//X//Y""file:///etc/hosts""#,
            r#"system "file:///etc/hosts""#,
        ] {
            let input = format!("<!DOCTYPE r [<!ENTITY x {decl}>]><r>&x;</r>");
            let err = parse(&input, &native(), XmlOptions::default()).err();
            assert!(
                matches!(err, Some(XmlError::UnknownEntity { .. })),
                "{input}: {err:?}"
            );
        }
    }

    #[test]
    fn the_external_entity_refusal_exists_only_in_native_mode() {
        let input = r#"<!DOCTYPE r [<!ENTITY x SYSTEM "file:///etc/hosts">]><r>&x;</r>"#;
        let Err(pandoc) = parse(input, &XmlLimits::default(), XmlOptions::default()) else {
            unreachable!("a used external entity is an error");
        };
        assert!(
            matches!(pandoc, XmlError::UnknownEntity { .. }),
            "{pandoc:?}"
        );
        assert_eq!(pandoc.native_refusal("ODT"), None);
        let Err(err) = parse(input, &native(), XmlOptions::default()) else {
            unreachable!("a used external entity is an error");
        };
        let Some(Error::Parse(message)) = err.native_refusal("ODT") else {
            unreachable!("an external entity has a native refusal");
        };
        assert!(
            message.starts_with(
                "The ODT file uses the external entity &x; (system identifier \"file:///etc/hosts\")"
            ),
            "{message}"
        );
        assert_eq!(XmlError::EntityBudget.native_refusal("ODT"), None);
    }

    #[test]
    fn duplicate_attributes_report_both_offsets() {
        let many: String = (0..40).map(|i| format!(" a{i}=\"1\"")).collect();
        for (tag, key) in [
            (r#"<e x="1" y="2" x="3"/>"#.to_owned(), "x="),
            (
                r#"<p:e xmlns:p="u" p:x="1" xmlns:p="v"/>"#.to_owned(),
                "xmlns:p=",
            ),
            (format!("<e{many} a3=\"2\"/>"), "a3="),
        ] {
            let first = tag.find(key).expect("first attribute") - 1;
            let last = tag.rfind(key).expect("last attribute") - 1;
            let result = parse(&tag, &XmlLimits::default(), XmlOptions::default());
            let Err(XmlError::Syntax { detail, .. }) = result else {
                unreachable!("expected duplicate attribute error for {tag}");
            };
            assert_eq!(
                detail,
                format!(
                    "position {last}: duplicated attribute, previous declaration at position {first}"
                ),
                "{tag}",
            );
        }
        assert!(
            parse(
                &format!("<e{many}/>"),
                &XmlLimits::default(),
                XmlOptions::default()
            )
            .is_ok()
        );
    }

    #[test]
    fn reports_pandoc_spans_for_close_tags_and_entities() {
        let limits = XmlLimits::default();
        let options = XmlOptions::default();
        for (input, expected) in [
            (
                "<broken><p>X</broken>",
                "1:13 (12)-1:22 (21): Unexpected close tag broken",
            ),
            (
                "<package>       <p></package>",
                "1:20 (19)-1:30 (29): Unexpected close tag package",
            ),
            (
                "<a>&hellip;</a>",
                "1:4 (3)-1:12 (11): Unresolved entity &hellip;",
            ),
            (
                "<a>é😀\n&hellip;</a>",
                "2:1 (6)-2:9 (14): Unresolved entity &hellip;",
            ),
            (
                r#"<a b="&hellip;">x</a>"#,
                "1:1 (0)-1:17 (16): Unresolved entity &hellip;",
            ),
            ("</what>", "1:1 (0)-1:8 (7): Unexpected close tag what"),
        ] {
            assert_eq!(
                parse(input, &limits, options)
                    .expect_err("invalid XML")
                    .format_pandoc(),
                expected
            );
        }
    }

    #[test]
    fn fragments_keep_top_level_nodes_and_source_positions() {
        let limits = XmlLimits::default();
        let options = XmlOptions::default();
        let input = "before &amp; <p>x</p><p>y</p><![CDATA[after]]>";
        let fragment = parse_fragment(input, &limits, options).expect("fragment");
        assert!(matches!(
            fragment.nodes.as_slice(),
            [XmlNode::Text(before), XmlNode::Element(x), XmlNode::Element(y), XmlNode::Text(after)]
                if before == "before & " && x.text() == "x" && y.text() == "y" && after == "after"
        ));
        assert!(
            parse_fragment("", &limits, options)
                .expect("empty fragment")
                .nodes
                .is_empty()
        );
        assert!(parse("<p/><p/>", &limits, options).is_err());
        assert_eq!(
            parse_fragment("é\n<p></b>", &limits, options)
                .expect_err("mismatched tag")
                .format_pandoc(),
            "2:4 (5)-2:8 (9): Unexpected close tag b"
        );
        assert_eq!(
            parse_fragment(
                "<p/><p/><p/>",
                &XmlLimits {
                    max_dom_bytes: 2 * (NODE_BYTES + 1),
                    ..limits.clone()
                },
                options
            ),
            Err(XmlError::DomBudget)
        );
    }

    #[test]
    fn extra_entities_follow_dtd_and_html_precedence_and_share_a_budget() {
        let limits = XmlLimits::default();
        let options = XmlOptions {
            html_entities: true,
            extra_entities: Some(|name| match name {
                "b.alpha" => Some("𝛂"),
                "hellip" | "nbsp" => Some("extra"),
                _ => None,
            }),
        };
        let input = r#"<!DOCTYPE a [<!ENTITY nbsp "DTD">]><a title="&b.alpha;">&nbsp;&hellip;&b.alpha;</a>"#;
        let doc = parse(input, &limits, options).expect("entities");
        assert_eq!(doc.root.attr_local("title"), Some("𝛂"));
        assert_eq!(doc.root.text(), "DTD…𝛂");
        let fragment_input = format!(" \n{input}<b>&b.alpha;</b>");
        assert_eq!(
            parse_fragment(&fragment_input, &limits, options)
                .expect("fragment with DTD")
                .nodes
                .len(),
            3
        );

        let input = "<a>&b.alpha;</a><b>&b.alpha;</b>";
        assert_eq!(
            parse_fragment(
                input,
                &XmlLimits {
                    max_entity_bytes: 7,
                    ..limits
                },
                options
            ),
            Err(XmlError::EntityBudget)
        );
    }

    #[test]
    fn escapes_quotes_in_xml_text() {
        let mut out = "prefix: ".to_owned();
        escape_xml_text_quot("<&>\"'", &mut out);
        assert_eq!(out, "prefix: &lt;&amp;&gt;&quot;'");
        out.clear();
        escape_xml_text("a\x00\x01\t\n\r\x0b\x0c\x1bb\u{fffe}\u{ffff}c", &mut out);
        assert_eq!(out, "a\t\n\rbc");
        out.clear();
        escape_xml_attr("x\x0c\x0b\x1by", &mut out);
        assert_eq!(out, "xy");
    }

    #[test]
    fn parses_namespaces_and_preserves_root_decls() {
        let xml = r#"<w:document xmlns:w="urn:custom" xmlns:r="urn:rel"><w:body><y:p xmlns:y="urn:custom" r:id="1">hi &amp; bye</y:p></w:body></w:document>"#;
        let doc = parse(xml, &XmlLimits::default(), XmlOptions::default()).expect("parse");
        assert_eq!(doc.root.name.local, "document");
        assert_eq!(doc.root.name.ns.as_deref(), Some("urn:custom"));
        assert_eq!(doc.root.ns_decls.len(), 2);
        let body = doc.root.child("urn:custom", "body").expect("body");
        let p = body.child("urn:custom", "p").expect("p");
        assert_eq!(p.attr("urn:rel", "id"), Some("1"));
        assert_eq!(p.text(), "hi & bye");
    }

    #[test]
    fn expands_internal_entities_and_stops_billion_laughs() {
        let ok = r#"<!DOCTYPE doc [<!ENTITY x "EXPANDED">]><doc a="&x;">&x;</doc>"#;
        let doc = parse(ok, &XmlLimits::default(), XmlOptions::default()).expect("ok");
        assert_eq!(doc.root.text(), "EXPANDED");
        assert_eq!(doc.root.attr_local("a"), Some("EXPANDED"));

        let mut bomb = String::from("<!DOCTYPE lolz [\n<!ENTITY lol \"lol\">\n");
        for i in 1..=20 {
            let prev = if i == 1 {
                "lol".to_owned()
            } else {
                format!("lol{}", i - 1)
            };
            bomb.push_str(&format!(
                "<!ENTITY lol{i} \"&{p};&{p};&{p};&{p};&{p};&{p};&{p};&{p};&{p};&{p};\">\n",
                p = prev
            ));
        }
        bomb.push_str("]><lolz>&lol20;</lolz>");
        let limits = XmlLimits {
            max_entity_bytes: 64 * 1024,
            ..XmlLimits::default()
        };
        assert_eq!(
            parse(&bomb, &limits, XmlOptions::default()).err(),
            Some(XmlError::EntityBudget)
        );
    }

    #[test]
    fn skips_comments_and_instructions_in_the_dtd() {
        let input = r#"<!DOCTYPE doc SYSTEM "external[>id" [
            <?example ]> <!ENTITY value "wrong"> ?>
            <!-- ]> <!ENTITY value "wrong"> -->
            <!ENTITY value "correct > ]">
        ]><doc>&value;</doc>"#;
        let doc = parse(input, &XmlLimits::default(), XmlOptions::default()).expect("XML with DTD");
        assert_eq!(doc.root.text(), "correct > ]");
    }

    #[test]
    fn rejects_malformed_attribute_syntax() {
        for input in [
            r#"<a x="1"y="2"/>"#,
            r#"<a x = 1/>"#,
            r#"<a 1x="1"/>"#,
            r#"<a x="1">"#,
            r#"<a x="1/>"#,
            r#"<a x="<"/>"#,
        ] {
            assert!(
                matches!(
                    parse(input, &XmlLimits::default(), XmlOptions::default()),
                    Err(XmlError::Syntax { .. })
                ),
                "{input}"
            );
        }
    }

    #[test]
    fn skips_external_public_dtd_without_io() {
        let mathml = r#"<!DOCTYPE math:math PUBLIC "-//OpenOffice.org//DTD Modified W3C MathML 1.01//EN" "math.dtd"><math:math xmlns:math="http://www.w3.org/1998/Math/MathML"><math:mi>x</math:mi></math:math>"#;
        let doc = parse(mathml, &XmlLimits::default(), XmlOptions::default()).expect("mathml");
        assert_eq!(doc.root.name.local, "math");
    }

    #[test]
    fn strict_mode_rejects_unknown_entities_and_bare_amp() {
        assert!(matches!(
            parse("<a b='1&2'/>", &XmlLimits::default(), XmlOptions::default()),
            Err(XmlError::Syntax { .. })
        ));
        assert!(matches!(
            parse("<a>&eacute;</a>", &XmlLimits::default(), XmlOptions::default()),
            Err(XmlError::UnknownEntity { name, .. }) if name == "eacute"
        ));
        let doc = parse(
            "<a>&eacute;</a>",
            &XmlLimits::default(),
            XmlOptions {
                html_entities: true,
                ..XmlOptions::default()
            },
        )
        .expect("html entities");
        assert_eq!(doc.root.text(), "é");
    }

    #[test]
    fn deep_nesting_safe_on_small_stack() {
        let handle = std::thread::Builder::new()
            .stack_size(2 * 1024 * 1024)
            .spawn(|| {
                let depth = 50_000usize;
                let mut xml = String::with_capacity(depth * 7);
                for _ in 0..depth {
                    xml.push_str("<a>");
                }
                for _ in 0..depth {
                    xml.push_str("</a>");
                }
                let err = parse(&xml, &XmlLimits::default(), XmlOptions::default());
                assert_eq!(err, Err(XmlError::Depth(128)));
            })
            .expect("spawn");
        handle.join().expect("no stack overflow");
    }

    #[test]
    fn decode_utf8_strips_bom_and_reports_bad_byte() {
        assert_eq!(decode_utf8(b"\xEF\xBB\xBF<a/>"), Ok("<a/>"));
        assert_eq!(
            decode_utf8(b"abc\xE9def"),
            Err(XmlError::NotUtf8 {
                byte: 0xE9,
                offset: 3
            })
        );
    }

    #[test]
    fn interns_namespace_uris_and_caps_dom_budget() {
        let long_ns = format!("urn:{}", "x".repeat(4096));
        let mut xml = format!(r#"<p:root xmlns:p="{long_ns}">"#);
        for _ in 0..500 {
            xml.push_str("<p:item/>");
        }
        xml.push_str("</p:root>");
        // Without interning, 501 elements * 4 KiB > 2 MiB; with interning, well under 128 KiB.
        let limits = XmlLimits {
            max_dom_bytes: 128 * 1024,
            ..XmlLimits::default()
        };
        let doc = parse(&xml, &limits, XmlOptions::default()).expect("interned ns fits");
        let root_ns = doc.root.name.ns.as_ref().expect("root ns");
        let first_child = doc.root.elements().next().expect("child");
        let child_ns = first_child.name.ns.as_ref().expect("child ns");
        assert!(Arc::ptr_eq(root_ns, child_ns));

        // Byte cap rejects excess DOM string bytes.
        let tight_bytes = XmlLimits {
            max_dom_bytes: 2 * 1024,
            ..XmlLimits::default()
        };
        assert_eq!(
            parse(&xml, &tight_bytes, XmlOptions::default()).err(),
            Some(XmlError::DomBudget)
        );
    }

    #[test]
    fn charges_attributes_before_reading_the_rest_of_the_tag() {
        let xml = r#"<tag first="value" second="value" broken/>"#;
        let limits = XmlLimits {
            max_dom_bytes: 3,
            ..XmlLimits::default()
        };
        assert_eq!(
            parse(xml, &limits, XmlOptions::default()).err(),
            Some(XmlError::DomBudget)
        );
    }

    #[test]
    fn each_element_costs_its_size_in_memory_not_its_bytes_in_the_input() {
        let xml = format!("<r>{}</r>", "<a/>".repeat(1_000));
        let limits = XmlLimits {
            max_dom_bytes: 1_000 * NODE_BYTES,
            ..XmlLimits::default()
        };
        assert!(xml.len() < limits.max_dom_bytes);
        assert_eq!(
            parse(&xml, &limits, XmlOptions::default()).err(),
            Some(XmlError::DomBudget)
        );
    }

    #[test]
    fn the_parts_of_one_document_share_one_memory_budget() {
        let mut context = Context::pure();
        context.limits.max_xml_memory = 64 * 1024;
        let part = format!("<r>{}</r>", "<a/>".repeat(64 * 1024 / NODE_BYTES * 2 / 3));
        let limits = XmlLimits::for_document(&context);
        assert!(parse(&part, &limits, XmlOptions::default()).is_ok());
        assert_eq!(
            parse(
                &part,
                &XmlLimits::for_document(&context),
                XmlOptions::default()
            )
            .err(),
            Some(XmlError::DomBudget)
        );
        let alone = XmlLimits::from_limits(&context.limits);
        assert!(parse(&part, &alone, XmlOptions::default()).is_ok());
    }

    #[test]
    fn rejects_forbidden_xml10_literal_chars() {
        for sample in [
            "<a b='x\x00y'/>",
            "<a>\x01</a>",
            "<a>\x0B</a>",
            "<a>\x0C</a>",
            "<a>\x1F</a>",
            "<a><![CDATA[bad\x08data]]></a>",
            "<a>\u{FFFE}</a>",
            "<a>\u{FFFF}</a>",
        ] {
            assert!(
                matches!(
                    parse(sample, &XmlLimits::default(), XmlOptions::default()),
                    Err(XmlError::Syntax { .. })
                ),
                "expected syntax error for {sample:?}"
            );
        }
        // Legal whitespace (TAB, LF, CR) remains accepted.
        let ok = parse(
            "<a>\t\n\r ok</a>",
            &XmlLimits::default(),
            XmlOptions::default(),
        )
        .expect("legal whitespace");
        assert!(ok.root.text().contains("ok"));
    }

    #[test]
    fn enforces_xml_namespaces_undeclared_prefixes_and_duplicate_expanded_attrs() {
        let limits = XmlLimits::default();
        let options = XmlOptions::default();

        for invalid in [
            "<u:root/>",
            "<root u:attr=\"1\"/>",
            "<xmlns:root/>",
            "<root xmlns:a=\"\" a:k=\"1\"/>",
            "<root xmlns:a=\"urn:same\" xmlns:b=\"urn:same\" a:k=\"1\" b:k=\"2\"/>",
            "<root a:k=\"1\" b:k=\"2\" xmlns:a=\"urn:same\" xmlns:b=\"urn:same\"/>",
        ] {
            assert!(
                matches!(
                    parse(invalid, &limits, options),
                    Err(XmlError::Syntax { .. })
                ),
                "expected namespace syntax error for {invalid}"
            );
        }

        // Built-in `xml:` prefix and distinct namespaces remain accepted.
        let doc = parse(
            r#"<root xml:space="preserve" xmlns="urn:same" xmlns:a="urn:same" xmlns:b="urn:other" k="0" a:k="1" b:k="2"/>"#,
            &limits,
            options,
        )
        .expect("valid namespaced document");
        assert_eq!(
            doc.root
                .attr("http://www.w3.org/XML/1998/namespace", "space"),
            Some("preserve")
        );
    }

    #[test]
    fn enforces_reserved_xml_and_xmlns_namespace_binding_rules() {
        let limits = XmlLimits::default();
        let options = XmlOptions::default();

        for invalid in [
            r#"<root xmlns:xml="urn:evil"/>"#,
            r#"<root xmlns:xml=""/>"#,
            r#"<root xmlns:xml="http://www.w3.org/2000/xmlns/"/>"#,
            r#"<root xmlns="http://www.w3.org/XML/1998/namespace"/>"#,
            r#"<root xmlns="http://www.w3.org/2000/xmlns/"/>"#,
            r#"<root xmlns:a="http://www.w3.org/XML/1998/namespace"/>"#,
            r#"<root xmlns:a="http://www.w3.org/2000/xmlns/"/>"#,
            r#"<root xmlns:xmlns="http://www.w3.org/2000/xmlns/"/>"#,
            r#"<root xmlns:xmlns="urn:evil"/>"#,
            r#"<root xmlns:xmlns=""/>"#,
            r#"<xmlns:root/>"#,
        ] {
            assert!(
                matches!(
                    parse(invalid, &limits, options),
                    Err(XmlError::Syntax { .. })
                ),
                "expected reserved namespace syntax error for {invalid}"
            );
        }

        // Explicitly declaring `xmlns:xml` to its W3C-defined URI is valid.
        let doc = parse(
            r#"<root xmlns:xml="http://www.w3.org/XML/1998/namespace" xml:space="preserve"/>"#,
            &limits,
            options,
        )
        .expect("valid xmlns:xml binding");
        assert_eq!(doc.root.attr(XML_NS_URI, "space"), Some("preserve"));
    }

    #[test]
    fn quoted_equals_in_attr_value_do_not_over_reserve_attr_vec() {
        let many_eq = "=".repeat(4096);
        let xml = format!(r#"<root a="{many_eq}"/>"#);
        let doc = parse(&xml, &XmlLimits::default(), XmlOptions::default())
            .expect("single attribute with many equals");
        assert_eq!(doc.root.attrs.len(), 1);
        assert!(
            doc.root.attrs.capacity() <= INITIAL_ATTR_RESERVE_MAX,
            "unexpected attr capacity: {}",
            doc.root.attrs.capacity()
        );
        assert_eq!(count_unquoted_eq(br#" a="====" b='===='"#), 2);
    }

    #[test]
    fn switches_duplicate_attr_tracking_to_hash_after_32_attrs() {
        let limits = XmlLimits::default();
        let options = XmlOptions::default();

        // 48 distinct attributes succeed and keep exact count.
        let mut distinct = String::from("<root");
        for i in 0..48 {
            distinct.push_str(&format!(r#" a{i}="{i}""#));
        }
        distinct.push_str("/>");
        let doc = parse(&distinct, &limits, options).expect("48 distinct attributes");
        assert_eq!(doc.root.attrs.len(), 48);

        // Duplicate occurring after the 32-attribute linear threshold is caught.
        let mut dup_late = String::from("<root");
        for i in 0..40 {
            dup_late.push_str(&format!(r#" a{i}="{i}""#));
        }
        dup_late.push_str(r#" a0="dup"/>"#);
        assert!(matches!(
            parse(&dup_late, &limits, options),
            Err(XmlError::Syntax { .. })
        ));

        // Unquoted/malformed attributes after >32 valid attrs fail cleanly as syntax error.
        let mut unquoted = String::from("<root");
        for i in 0..40 {
            unquoted.push_str(&format!(r#" a{i}="{i}""#));
        }
        unquoted.push_str(" bad=unquoted/>");
        assert!(matches!(
            parse(&unquoted, &limits, options),
            Err(XmlError::Syntax { .. })
        ));
    }

    #[test]
    fn enforces_reserved_xml_and_xmlns_rules_in_fragment_mode() {
        let limits = XmlLimits::default();
        let options = XmlOptions::default();

        for invalid in [
            r#"<root xmlns:xml="urn:evil"/>"#,
            r#"<root xmlns:xml=""/>"#,
            r#"<root xmlns:xml="http://www.w3.org/2000/xmlns/"/>"#,
            r#"<root xmlns="http://www.w3.org/XML/1998/namespace"/>"#,
            r#"<root xmlns="http://www.w3.org/2000/xmlns/"/>"#,
            r#"<root xmlns:a="http://www.w3.org/XML/1998/namespace"/>"#,
            r#"<root xmlns:a="http://www.w3.org/2000/xmlns/"/>"#,
            r#"<root xmlns:xmlns="http://www.w3.org/2000/xmlns/"/>"#,
            r#"<root xmlns:xmlns="urn:evil"/>"#,
            r#"<root xmlns:xmlns=""/>"#,
            r#"<xmlns:root/>"#,
        ] {
            assert!(
                matches!(
                    parse_fragment(invalid, &limits, options),
                    Err(XmlError::Syntax { .. })
                ),
                "expected reserved namespace syntax error in fragment mode for {invalid}"
            );
        }

        // Valid `xmlns:xml` and undeclared prefixes remain accepted in fragment mode.
        let nodes = parse_fragment(
            r#"<root xmlns:xml="http://www.w3.org/XML/1998/namespace" xml:space="preserve"/><ns:p/>"#,
            &limits,
            options,
        )
        .expect("valid fragment");
        assert_eq!(nodes.nodes.len(), 2);
    }

    #[test]
    fn parse_with_namespaces_resolves_prebound_prefix_while_keeping_strict_parse_unchanged() {
        let limits = XmlLimits::default();
        let options = XmlOptions::default();
        let xml = r#"<p:sld xmlns:p="urn:p"><a14:m><m:oMath xmlns:m="urn:m"/></a14:m></p:sld>"#;
        let a14_uri = "http://schemas.microsoft.com/office/drawing/2010/main";

        // Default strict `parse` still rejects undeclared `a14`.
        assert!(matches!(
            parse(xml, &limits, options),
            Err(XmlError::Syntax { .. })
        ));

        // Pre-binding `a14` resolves it cleanly while still rejecting other undeclared prefixes.
        let doc = parse_with_namespaces(xml, &limits, options, &[("a14", a14_uri)])
            .expect("prebound a14");
        let a14_m = doc.root.child(a14_uri, "m").expect("a14:m element");
        assert!(a14_m.child("urn:m", "oMath").is_some());

        let unknown = r#"<p:sld xmlns:p="urn:p"><bogus:x/></p:sld>"#;
        assert!(matches!(
            parse_with_namespaces(unknown, &limits, options, &[("a14", a14_uri)]),
            Err(XmlError::Syntax { .. })
        ));

        // Explicit `xmlns:a14` declaration overrides the prebound URI.
        let overridden = r#"<p:sld xmlns:p="urn:p" xmlns:a14="urn:override"><a14:m/></p:sld>"#;
        let doc = parse_with_namespaces(overridden, &limits, options, &[("a14", a14_uri)])
            .expect("overridden a14");
        assert!(doc.root.child("urn:override", "m").is_some());
    }
}

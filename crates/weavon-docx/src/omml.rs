use weavon_archive::omml::{self, OmmlNamespace, OmmlNode};
use weavon_archive::xml::XmlLimits;
use weavon_ast::Text;

use crate::ns::DocxNs;
use crate::xml::{CompactDoc, ElemRef};

pub(crate) use weavon_archive::omml::omml_fast_runs_to_tex;

/// Converts the serialized XML of one `m:oMath` element into a TeX string.
///
/// Other OOXML formats (for example PPTX) use this function. The XML must
/// declare each prefix that it uses. Returns `None` when the XML is not
/// well-formed or its root element is not `m:oMath`.
pub fn omml_xml_to_tex(xml: &str, limits: &XmlLimits, max_depth: usize) -> Option<Text> {
    let doc = CompactDoc::parse_bytes(xml.as_bytes().to_vec(), limits).ok()?;
    let ns = DocxNs::from_doc(&doc);
    let root = doc.root();
    ns.is_m(root, "oMath")
        .then(|| omml_to_tex(root, &ns, max_depth))
}

/// Converts an `m:oMath` element into a TeX string.
pub(crate) fn omml_to_tex(el: ElemRef<'_>, ns: &DocxNs, max_depth: usize) -> Text {
    omml::omml_to_tex(DocxMath { el, ns: *ns }, max_depth)
}

#[derive(Clone, Copy)]
struct DocxMath<'a> {
    el: ElemRef<'a>,
    ns: DocxNs,
}

impl<'a> OmmlNode<'a> for DocxMath<'a> {
    fn children(self) -> impl Iterator<Item = Self> + 'a {
        self.el.elements().map(move |el| DocxMath { el, ..self })
    }

    fn namespace(self) -> OmmlNamespace {
        if self.ns.in_m(self.el) {
            OmmlNamespace::Math
        } else if self.ns.in_w(self.el) {
            OmmlNamespace::Word
        } else {
            OmmlNamespace::Other
        }
    }

    fn local(self) -> &'a str {
        self.el.local()
    }

    fn math_attr(self, local: &str) -> Option<&'a str> {
        self.ns.m_attr(self.el, local)
    }

    fn push_text(self, out: &mut String) {
        for chunk in self.el.text_chunks() {
            out.push_str(chunk);
        }
    }
}

use weavon_archive::omml::{self, OmmlNamespace, OmmlNode};
use weavon_ast::Text;

use crate::ns::DocxNs;
use crate::xml::ElemRef;

pub(crate) use weavon_archive::omml::omml_fast_runs_to_tex;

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

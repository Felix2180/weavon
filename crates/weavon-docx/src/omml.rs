use weavon_archive::omml::{self, OmmlNamespace, OmmlNode};
use weavon_ast::Text;

use crate::ns::DocxNs;
use crate::xml::ElemRef;

/// Converts the body of an `m:oMath` that `scan_fast_omath` accepted into a
/// TeX string. The body holds only
/// `<m:r>[<m:rPr><m:sty m:val="..." /></m:rPr>]<m:t>TEXT</m:t></m:r>` runs.
pub(crate) fn omml_fast_runs_to_tex(body: &str) -> Text {
    let bytes = body.as_bytes();
    let len = bytes.len();
    let mut p = 0usize;
    omml::omml_runs_to_tex(std::iter::from_fn(|| {
        if p >= len {
            return None;
        }
        // Expect `<m:r>`
        p += 5;
        let mut sty: Option<&str> = None;
        if bytes.get(p..p + 7) == Some(b"<m:rPr>") {
            p += 7;
            // Expect `<m:sty m:val="..."/>` or `<m:sty m:val="..." />`
            p += 14; // `<m:sty m:val="`
            let vs = p;
            while p < len && bytes[p] != b'"' {
                p += 1;
            }
            sty = body.get(vs..p);
            p += 1; // closing `"`
            if bytes.get(p) == Some(&b' ') {
                p += 1;
            }
            p += 2; // `/>`
            p += 8; // `</m:rPr>`
        }
        // Expect `<m:t>` or `<m:t xml:space="preserve">`
        if bytes.get(p..p + 5) == Some(b"<m:t>") {
            p += 5;
        } else {
            p += 26; // `<m:t xml:space="preserve">`
        }
        let ts = p;
        while p < len && bytes[p] != b'<' {
            p += 1;
        }
        let text = body.get(ts..p).unwrap_or_default();
        p += 12; // `</m:t></m:r>`
        Some((sty, text))
    }))
}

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

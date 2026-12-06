//! Templates, document labels and citation data that Weavon embeds.
//!
//! The Pandoc data templates use the BSD-3-Clause option. The dzslides
//! template uses the WTFPL. Weavon prepared the document labels and CSL data.
//! The core fonts (Croscore Arimo and Cousine subsets) use the Apache-2.0
//! licence, and the sRGB profile uses the MIT licence (see `fonts`).
//!
//! The build compresses the data files in groups. The crate decompresses
//! each group when a caller first asks for a file in that group.

mod blob;
pub mod cold;
pub mod csl;
pub mod fonts;
pub mod terms;

use blob::{FILES, index_text};

pub use blob::inflate_zlib;
pub use csl::{default_style, locale_tags, locale_xml, page_labels};

/// Format name and the path of its default template.
/// The slice is sorted by format name. A format that is not here has no
/// default template.
/// A string of `DEFAULT_TEMPLATE_TEXT`: its start and end byte offsets.
type Span = (u16, u16);

fn template_text((start, end): Span) -> &'static str {
    DEFAULT_TEMPLATE_TEXT
        .get(usize::from(start)..usize::from(end))
        .unwrap_or_default()
}

/// The text of `DEFAULT_TEMPLATES`.
const DEFAULT_TEMPLATE_TEXT: &str = concat!(
    "templates/default.jats_articleauthoringtemplates/default.jats_publishingtemplates/defaul",
    "t.jats_archivingtemplates/default.opendocumenttemplates/default.chunkedhtmltemplates/def",
    "ault.commonmarktemplates/default.mediawikitemplates/default.asciidoctemplates/default.bi",
    "blatextemplates/default.docbook4templates/default.docbook5templates/default.dokuwikitemp",
    "lates/default.dzslidestemplates/default.markdowntemplates/default.revealjstemplates/defa",
    "ult.slideoustemplates/default.contexttemplates/default.haddocktemplates/default.openxmlt",
    "emplates/default.texinfotemplates/default.textiletemplates/default.zimwikitemplates/defa",
    "ult.bbcodetemplates/default.beamertemplates/default.bibtextemplates/default.markuatempla",
    "tes/default.vimdoctemplates/default.epub2templates/default.epub3templates/default.html4t",
    "emplates/default.html5templates/default.latextemplates/default.plaintemplates/default.sl",
    "idytemplates/default.typsttemplates/default.xwikitemplates/default.ansitemplates/default",
    ".djottemplates/default.icmltemplates/default.jiratemplates/default.musetemplates/default",
    ".opmltemplates/default.mantemplates/default.orgtemplates/default.rsttemplates/default.rt",
    "ftemplates/default.t2ttemplates/default.teitemplates/default.mstemplates/default.s5markd",
    "own_phpextraasciidoc_legacybbcode_hubzillamarkdown_githubmarkdown_strictbbcode_xenforobb",
    "code_fluxbbbbcode_phpbbbbcode_steamcommonmark_xmarkdown_mmdasciidoctordocxfodtgfm",
);

static DEFAULT_TEMPLATES: [(Span, Span); 69] = [
    ((947, 951), (929, 951)),
    ((236, 244), (218, 244)),
    ((1244, 1259), (218, 244)),
    ((1379, 1390), (218, 244)),
    ((620, 626), (602, 626)),
    ((1318, 1331), (602, 626)),
    ((1259, 1274), (602, 626)),
    ((1331, 1343), (602, 626)),
    ((1343, 1355), (602, 626)),
    ((1304, 1318), (602, 626)),
    ((644, 650), (626, 650)),
    ((262, 270), (244, 270)),
    ((668, 674), (650, 674)),
    ((152, 163), (134, 163)),
    ((181, 191), (163, 191)),
    ((1355, 1367), (163, 191)),
    ((470, 477), (452, 477)),
    ((969, 973), (951, 973)),
    ((288, 295), (296, 322)),
    ((288, 296), (270, 296)),
    ((314, 322), (296, 322)),
    ((1390, 1394), (502, 527)),
    ((340, 348), (322, 348)),
    ((366, 374), (348, 374)),
    ((740, 744), (745, 768)),
    ((740, 745), (722, 745)),
    ((763, 768), (745, 768)),
    ((1394, 1398), (104, 134)),
    ((1398, 1401), (163, 191)),
    ((495, 502), (477, 502)),
    ((159, 163), (791, 814)),
    ((786, 791), (768, 791)),
    ((809, 814), (791, 814)),
    ((991, 995), (973, 995)),
    ((18, 22), (72, 104)),
    ((90, 104), (72, 104)),
    ((18, 39), (0, 39)),
    ((57, 72), (39, 72)),
    ((1013, 1017), (995, 1017)),
    ((265, 270), (814, 837)),
    ((1079, 1082), (1061, 1082)),
    ((392, 400), (374, 400)),
    ((1274, 1289), (374, 400)),
    ((1367, 1379), (374, 400)),
    ((1227, 1244), (374, 400)),
    ((1289, 1304), (374, 400)),
    ((692, 698), (674, 698)),
    ((209, 218), (191, 218)),
    ((1205, 1207), (1187, 1207)),
    ((1035, 1039), (1017, 1039)),
    ((1395, 1398), (104, 134)),
    ((122, 134), (104, 134)),
    ((1057, 1061), (1039, 1061)),
    ((1100, 1103), (1082, 1103)),
    ((855, 860), (837, 860)),
    ((418, 426), (400, 426)),
    ((1121, 1124), (1103, 1124)),
    ((1142, 1145), (1124, 1145)),
    ((1225, 1227), (1207, 1227)),
    ((444, 452), (426, 452)),
    ((878, 883), (860, 883)),
    ((1163, 1166), (1145, 1166)),
    ((1184, 1187), (1166, 1187)),
    ((545, 552), (527, 552)),
    ((570, 577), (552, 577)),
    ((901, 906), (883, 906)),
    ((716, 722), (698, 722)),
    ((924, 929), (906, 929)),
    ((595, 602), (577, 602)),
];

/// Returns the content of the embedded data file `name`.
///
/// `name` is the path under `data/`, for example `templates/common.latex`.
/// The result is `None` when no such file exists.
pub fn data_file(name: &str) -> Option<&'static [u8]> {
    file(name).map(str::as_bytes)
}

/// The text of the public data file `name`.
fn file(name: &str) -> Option<&'static str> {
    let index = FILES
        .binary_search_by(|&(path, _)| index_text(path).cmp(name))
        .ok()?;
    FILES
        .get(index)
        .map(|&(_, slot)| blob::text(usize::from(slot)))
}

/// Returns the default template for the output format `format`, as
/// `pandoc -D FORMAT` prints it.
///
/// The format name must be exact. Pandoc 3.13 does not accept a format with
/// extensions (for example `markdown+smart`), so this function does not
/// accept it either. The result is `None` when the format has no default
/// template (for example `json`) or is not known.
pub fn default_template(format: &str) -> Option<&'static str> {
    let index = DEFAULT_TEMPLATES
        .binary_search_by(|&(name, _)| template_text(name).cmp(format))
        .ok()?;
    let &(_, path) = DEFAULT_TEMPLATES.get(index)?;
    file(template_text(path))
}

/// Concatenates two string slices without invoking `core::fmt`.
#[inline(never)]
pub fn concat2(a: &str, b: &str) -> String {
    let mut out = String::with_capacity(a.len() + b.len());
    out.push_str(a);
    out.push_str(b);
    out
}

/// Concatenates three string slices without invoking `core::fmt`.
#[inline(never)]
pub fn concat3(a: &str, b: &str, c: &str) -> String {
    let mut out = String::with_capacity(a.len() + b.len() + c.len());
    out.push_str(a);
    out.push_str(b);
    out.push_str(c);
    out
}

/// Concatenates four string slices without invoking `core::fmt`.
#[inline(never)]
pub fn concat4(a: &str, b: &str, c: &str, d: &str) -> String {
    let mut out = String::with_capacity(a.len() + b.len() + c.len() + d.len());
    out.push_str(a);
    out.push_str(b);
    out.push_str(c);
    out.push_str(d);
    out
}

/// Concatenates five string slices without invoking `core::fmt`.
#[inline(never)]
pub fn concat5(a: &str, b: &str, c: &str, d: &str, e: &str) -> String {
    let mut out = String::with_capacity(a.len() + b.len() + c.len() + d.len() + e.len());
    out.push_str(a);
    out.push_str(b);
    out.push_str(c);
    out.push_str(d);
    out.push_str(e);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const NO_TEMPLATE: &[&str] = &[
        "csljson", "fb2", "ipynb", "json", "native", "pdf", "pptx", "xml",
    ];

    #[test]
    fn tables_are_sorted_and_unique() {
        assert!(
            FILES
                .windows(2)
                .all(|w| index_text(w[0].0) < index_text(w[1].0))
        );
        assert!(
            DEFAULT_TEMPLATES
                .windows(2)
                .all(|w| template_text(w[0].0) < template_text(w[1].0))
        );
        let mut fp: u64 = 0xcbf2_9ce4_8422_2325;
        for &(k, v) in &DEFAULT_TEMPLATES {
            let ks = DEFAULT_TEMPLATE_TEXT
                .get(usize::from(k.0)..usize::from(k.1))
                .expect("span");
            let vs = DEFAULT_TEMPLATE_TEXT
                .get(usize::from(v.0)..usize::from(v.1))
                .expect("span");
            for byte in ks.bytes().chain([0xFF]).chain(vs.bytes()).chain([0xFF]) {
                fp = (fp ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
            }
        }
        assert_eq!(fp, 0x1916_281f_57ac_c13e);
    }

    #[test]
    fn each_format_maps_to_an_existing_file() {
        for &(format, path) in &DEFAULT_TEMPLATES {
            let format = template_text(format);
            let path = template_text(path);
            assert!(data_file(path).is_some(), "{format} -> {path}");
            assert_eq!(
                default_template(format).map(str::as_bytes),
                data_file(path),
                "{format}"
            );
        }
    }

    #[test]
    fn formats_without_template_give_none() {
        for format in NO_TEMPLATE {
            assert_eq!(default_template(format), None, "{format}");
        }
    }

    #[test]
    fn inventory_formats_split_into_template_and_none() {
        let inventory = include_str!("../../../spec/inventory/output-formats.json");
        let names: Vec<&str> = inventory
            .lines()
            .filter_map(|line| line.trim().strip_prefix('"')?.split('"').next())
            .collect();
        assert_eq!(names.len(), DEFAULT_TEMPLATES.len() + NO_TEMPLATE.len());
        for name in names {
            assert_eq!(
                default_template(name).is_none(),
                NO_TEMPLATE.contains(&name),
                "{name}"
            );
        }
    }

    #[test]
    fn extensions_and_wrong_case_are_not_accepted() {
        assert_eq!(default_template("markdown+smart"), None);
        assert_eq!(default_template("HTML"), None);
        assert_eq!(default_template(""), None);
    }

    #[test]
    fn data_file_finds_partials_and_dzslides() {
        assert!(data_file("templates/common.latex").is_some());
        assert!(data_file("dzslides/template.html").is_some());
        assert_eq!(data_file("templates/missing"), None);
    }

    #[test]
    fn html_template_starts_as_pandoc_prints_it() {
        let text = default_template("html").unwrap_or_default();
        assert!(text.starts_with("<!DOCTYPE html>"));
    }
}

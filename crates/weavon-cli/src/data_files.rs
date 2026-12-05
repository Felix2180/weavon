//! The names of the data files of Pandoc 3.13, grouped by shared prefix and
//! suffix so the static table stays compact.

/// Returns `true` when `path` is one of the default data files of Pandoc 3.13.
pub(crate) fn contains(path: &str) -> bool {
    if let Some(tag) = path
        .strip_prefix("translations/")
        .and_then(|rest| rest.strip_suffix(".yaml"))
    {
        return has_word(TRANSLATION_TAGS, tag);
    }
    if let Some(rest) = path.strip_prefix("templates/") {
        return match rest.strip_prefix("default.") {
            Some(name) => has_word(DEFAULT_TEMPLATES, name),
            None => has_word(OTHER_TEMPLATES, rest),
        };
    }
    if let Some(rest) = path.strip_prefix("pptx/") {
        return match rest.strip_prefix("ppt/") {
            Some(ppt) => contains_pptx_ppt(ppt),
            None => has_word(PPTX_ROOT, rest),
        };
    }
    if let Some(rest) = path.strip_prefix("docx/") {
        return match rest.strip_prefix("word/") {
            Some(word) => has_word(DOCX_WORD, word),
            None => has_word(DOCX_ROOT, rest),
        };
    }
    if let Some(rest) = path.strip_prefix("odt/") {
        return has_word(ODT_FILES, rest);
    }
    has_word(ROOT_FILES, path)
}

fn contains_pptx_ppt(ppt: &str) -> bool {
    if let Some(num) = ppt
        .strip_prefix("slideLayouts/_rels/slideLayout")
        .and_then(|rest| rest.strip_suffix(".xml.rels"))
        .or_else(|| {
            ppt.strip_prefix("slideLayouts/slideLayout")
                .and_then(|rest| rest.strip_suffix(".xml"))
        })
    {
        return matches!(
            num,
            "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "10" | "11"
        );
    }
    if let Some(num) = ppt
        .strip_prefix("slides/_rels/slide")
        .and_then(|rest| rest.strip_suffix(".xml.rels"))
        .or_else(|| {
            ppt.strip_prefix("slides/slide")
                .and_then(|rest| rest.strip_suffix(".xml"))
        })
    {
        return matches!(num, "1" | "2" | "3" | "4");
    }
    has_word(PPTX_PPT, ppt)
}

fn has_word(list: &str, needle: &str) -> bool {
    !needle.is_empty() && list.split(' ').any(|entry| entry == needle)
}

const ROOT_FILES: &str = "abbreviations creole.lua default.csl docbook-entities.txt \
dzslides/template.html epub.css init.lua";

const DOCX_ROOT: &str =
    "[Content_Types].xml _rels/.rels docProps/app.xml docProps/core.xml docProps/custom.xml";

const DOCX_WORD: &str = "_rels/document.xml.rels _rels/footnotes.xml.rels comments.xml \
document.xml fontTable.xml footnotes.xml numbering.xml settings.xml styles.xml \
theme/theme1.xml webSettings.xml";

const ODT_FILES: &str =
    "META-INF/manifest.xml content.xml manifest.rdf meta.xml mimetype styles.xml";

const PPTX_ROOT: &str = "[Content_Types].xml _rels/.rels docProps/app.xml docProps/core.xml";

const PPTX_PPT: &str = "_rels/presentation.xml.rels \
notesMasters/_rels/notesMaster1.xml.rels notesMasters/notesMaster1.xml \
notesSlides/_rels/notesSlide1.xml.rels notesSlides/_rels/notesSlide2.xml.rels \
notesSlides/notesSlide1.xml notesSlides/notesSlide2.xml \
presProps.xml presentation.xml \
slideMasters/_rels/slideMaster1.xml.rels slideMasters/slideMaster1.xml \
tableStyles.xml theme/theme1.xml theme/theme2.xml viewProps.xml";

const OTHER_TEMPLATES: &str = "affiliations.jats after-header-includes.latex \
article.jats_publishing common.latex document-metadata.latex font-settings.latex \
fonts.latex hypersetup.latex passoptions.latex styles.citations.html styles.html \
template.typst";

const DEFAULT_TEMPLATES: &str = "ansi asciidoc bbcode beamer biblatex bibtex chunkedhtml \
commonmark context djot docbook4 docbook5 dokuwiki dzslides epub2 epub3 haddock html4 \
html5 icml jats_archiving jats_articleauthoring jats_publishing jira latex man markdown \
markua mediawiki ms muse opendocument openxml opml org plain revealjs rst rtf s5 \
slideous slidy t2t tei texinfo textile typst vimdoc xwiki zimwiki";

const TRANSLATION_TAGS: &str = "af alt am ar as ast az be bg bn bo br bs bua ca ckb-Arab \
ckb-Latn cs cu cy cz da de dsb el en eo es-ES es-MX es et eu fa fi fil fr fur ga gd gl \
grc gu ha he hi hr hsb hu hy ia id is it ja ka km kmr-Arab kmr-Latn kn ko la lb lo lt lv \
mk ml mn mr ms nb nko nl nn no oc or pa pl pms pt-BR pt-PT pt rm ro ru se si sk sl sq \
sr-Cyrl sr-Latn sr sv ta te th tk tr ua ug uk ur vi zh-Hans zh-Hant";

#[cfg(test)]
mod tests {
    use weavon::ast::sort::SortCold;

    use super::*;

    fn all_paths() -> Vec<String> {
        let mut paths = Vec::new();
        for item in ROOT_FILES.split(' ') {
            paths.push(item.to_owned());
        }
        for item in DOCX_ROOT.split(' ') {
            paths.push(format!("docx/{item}"));
        }
        for item in DOCX_WORD.split(' ') {
            paths.push(format!("docx/word/{item}"));
        }
        for item in ODT_FILES.split(' ') {
            paths.push(format!("odt/{item}"));
        }
        for item in PPTX_ROOT.split(' ') {
            paths.push(format!("pptx/{item}"));
        }
        for item in PPTX_PPT.split(' ') {
            paths.push(format!("pptx/ppt/{item}"));
        }
        for n in 1..=11 {
            paths.push(format!(
                "pptx/ppt/slideLayouts/_rels/slideLayout{n}.xml.rels"
            ));
            paths.push(format!("pptx/ppt/slideLayouts/slideLayout{n}.xml"));
        }
        for n in 1..=4 {
            paths.push(format!("pptx/ppt/slides/_rels/slide{n}.xml.rels"));
            paths.push(format!("pptx/ppt/slides/slide{n}.xml"));
        }
        for item in OTHER_TEMPLATES.split(' ') {
            paths.push(format!("templates/{item}"));
        }
        for item in DEFAULT_TEMPLATES.split(' ') {
            paths.push(format!("templates/default.{item}"));
        }
        for tag in TRANSLATION_TAGS.split(' ') {
            paths.push(format!("translations/{tag}.yaml"));
        }
        paths.sort_cold();
        paths
    }

    #[test]
    fn every_translation_file_has_an_embedded_table() {
        let tags: Vec<_> = TRANSLATION_TAGS.split(' ').collect();
        assert_eq!(tags.len(), 107);
        for tag in tags {
            assert!(weavon_data::terms::term_table(tag).is_some(), "{tag}");
        }
    }

    #[test]
    fn data_files_table_matches_pre_pack_fingerprint() {
        let paths = all_paths();
        assert_eq!(paths.len(), 247);
        let mut fp: u64 = 0xcbf2_9ce4_8422_2325;
        for path in &paths {
            assert!(contains(path), "{path}");
            for byte in path.bytes().chain([0xFF]) {
                fp = (fp ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
            }
        }
        assert_eq!(fp, 0x0c1c_c93c_81dc_9b77);
        assert!(!contains(""));
        assert!(!contains("nosuch"));
        assert!(!contains("translations/.yaml"));
        assert!(!contains("pptx/ppt/slides/slide0.xml"));
        assert!(!contains("pptx/ppt/slideLayouts/slideLayout12.xml"));
    }
}

use super::*;

/// The language names and file extensions that the highlighter of Pandoc
/// knows (`pandoc --list-highlight-languages`, and common extensions).
/// The first class of a code block that is in this list becomes the info
/// string of a fence when the format has no code attributes.
/// A string of `LANGUAGE_TEXT`: its start and end byte offsets.
type Span = (u16, u16);

fn language_text((start, end): Span) -> &'static str {
    LANGUAGE_TEXT
        .get(usize::from(start)..usize::from(end))
        .unwrap_or_default()
}

/// The text of `LANGUAGES`.
const LANGUAGE_TEXT: &str = concat!(
    "javascriptreactliteratehaskelldjangotemplaterelaxngcompactdebiancontrolliteratecurrysqlp",
    "ostgresqlsystemverilogactionscriptfortranfixedgnuassemblerobjectivecppspdxcommentsfortra",
    "nfreemathematicacoldfusioncommonlispdockerfiledoxygenluaelixirheexpostscriptpowershellpu",
    "rescripttypescriptchangelogelixireexmediawikimodelinesmonobasicocamlyaccpurebasicrmarkdo",
    "wnterraformasciidocgdscriptlilypondmakefilemetafontmustacheocamllexprotobufsqlmysqlcloju",
    "recontextcrystaldefaultdesktopgraphqljavadoclogfilemermaidmodula2modula3orgmodetexinfote",
    "xtiletlaplusapachebibtexcoffeedosbateiffelerlangfsharpgradlegroovyhamletisocppkotlinmand",
    "ocmatlabmaximaoctaveopenclpascalpovrayprologpythonquartoracketschemesparqlcabalcmakecobo",
    "lemailgleamidrisjinjajulialatexmesonnginxninjanowebpatchrhtmlscalastataswifttypstabnfagd",
    "aasn1bashconfdartdifffasmglslhaxejirajsonlessllvmmipsnasmodinperlpikepursrakurdocrestrof",
    "frubyrustsassscsssgmlstantcshtodotomlvhdlxorgxsltyamlabcadaadbadsaspatsawkbooc++cblcfgcl",
    "jcmdcsvcxxdtdelmexsf90f95fsxgapgccgprgqlhppidlinijspjsxlhsmlinimnixphppodps1qmdqmlrktrmd",
    "rstrtfscmsedstysvgtcltsxvuexmlxulymlzigzshhhhxjlm4mkp6pmrbyy",
);

static LANGUAGES: [Span; 279] = [
    (933, 936),
    (785, 789),
    (110, 122),
    (936, 939),
    (939, 942),
    (480, 484),
    (942, 945),
    (789, 793),
    (540, 546),
    (363, 371),
    (814, 817),
    (793, 797),
    (945, 948),
    (948, 951),
    (951, 954),
    (797, 801),
    (561, 564),
    (546, 549),
    (546, 552),
    (954, 957),
    (5, 6),
    (957, 960),
    (690, 695),
    (960, 963),
    (334, 336),
    (963, 966),
    (282, 291),
    (966, 969),
    (435, 442),
    (695, 700),
    (969, 972),
    (700, 703),
    (700, 705),
    (552, 558),
    (192, 202),
    (162, 170),
    (202, 212),
    (801, 805),
    (442, 449),
    (155, 158),
    (449, 456),
    (894, 896),
    (894, 897),
    (972, 975),
    (79, 84),
    (975, 978),
    (30, 31),
    (805, 809),
    (58, 71),
    (456, 463),
    (463, 470),
    (809, 813),
    (30, 44),
    (212, 214),
    (212, 222),
    (558, 564),
    (911, 914),
    (222, 229),
    (222, 232),
    (978, 981),
    (564, 570),
    (27, 29),
    (232, 238),
    (291, 300),
    (232, 242),
    (981, 984),
    (705, 710),
    (570, 573),
    (570, 576),
    (240, 242),
    (984, 987),
    (122, 123),
    (987, 990),
    (990, 993),
    (813, 817),
    (122, 134),
    (170, 181),
    (426, 428),
    (576, 582),
    (993, 996),
    (996, 999),
    (999, 1002),
    (371, 379),
    (710, 715),
    (817, 821),
    (134, 146),
    (34, 36),
    (1002, 1005),
    (1005, 1008),
    (582, 588),
    (470, 477),
    (588, 594),
    (23, 24),
    (594, 598),
    (594, 600),
    (23, 30),
    (821, 825),
    (1098, 1100),
    (1008, 1011),
    (1024, 1026),
    (761, 764),
    (761, 765),
    (1100, 1102),
    (1011, 1014),
    (715, 718),
    (715, 720),
    (1014, 1017),
    (600, 606),
    (0, 1),
    (0, 4),
    (477, 484),
    (0, 10),
    (0, 15),
    (720, 725),
    (825, 829),
    (1102, 1104),
    (829, 831),
    (829, 833),
    (1017, 1020),
    (1020, 1023),
    (725, 730),
    (26, 27),
    (606, 612),
    (466, 468),
    (15, 16),
    (730, 735),
    (833, 837),
    (416, 419),
    (1023, 1026),
    (379, 387),
    (208, 212),
    (71, 84),
    (15, 30),
    (28, 30),
    (837, 841),
    (484, 491),
    (96, 98),
    (229, 232),
    (38, 39),
    (1104, 1106),
    (387, 395),
    (612, 618),
    (346, 354),
    (181, 192),
    (618, 624),
    (624, 630),
    (970, 972),
    (300, 309),
    (491, 498),
    (735, 740),
    (395, 403),
    (841, 845),
    (1106, 1108),
    (330, 332),
    (1026, 1029),
    (164, 166),
    (309, 318),
    (498, 505),
    (505, 512),
    (318, 327),
    (403, 411),
    (845, 849),
    (740, 745),
    (1029, 1032),
    (745, 750),
    (1032, 1035),
    (750, 755),
    (146, 156),
    (146, 158),
    (327, 332),
    (411, 419),
    (327, 336),
    (630, 636),
    (849, 853),
    (636, 642),
    (512, 515),
    (512, 519),
    (1108, 1110),
    (642, 645),
    (642, 648),
    (755, 760),
    (853, 857),
    (1035, 1038),
    (857, 861),
    (39, 41),
    (1110, 1112),
    (1038, 1041),
    (242, 252),
    (648, 654),
    (252, 262),
    (156, 158),
    (419, 422),
    (654, 660),
    (419, 427),
    (1041, 1044),
    (262, 266),
    (336, 345),
    (262, 272),
    (861, 865),
    (660, 662),
    (660, 666),
    (85, 86),
    (1044, 1047),
    (1047, 1050),
    (666, 672),
    (6, 7),
    (672, 678),
    (865, 869),
    (1112, 1114),
    (869, 873),
    (44, 51),
    (44, 58),
    (873, 877),
    (760, 765),
    (1050, 1053),
    (345, 354),
    (1053, 1056),
    (877, 881),
    (256, 258),
    (1056, 1059),
    (1059, 1062),
    (881, 885),
    (885, 889),
    (4, 5),
    (889, 892),
    (889, 893),
    (765, 770),
    (678, 684),
    (364, 367),
    (1062, 1065),
    (893, 897),
    (1065, 1068),
    (897, 901),
    (257, 259),
    (1025, 1028),
    (684, 690),
    (158, 170),
    (84, 87),
    (427, 435),
    (84, 97),
    (901, 905),
    (770, 775),
    (1068, 1071),
    (973, 975),
    (1071, 1074),
    (775, 780),
    (97, 110),
    (1074, 1077),
    (905, 909),
    (354, 363),
    (445, 448),
    (519, 526),
    (526, 533),
    (121, 123),
    (533, 540),
    (909, 913),
    (913, 917),
    (168, 170),
    (1077, 1080),
    (272, 275),
    (272, 282),
    (780, 785),
    (103, 110),
    (917, 920),
    (917, 921),
    (1080, 1083),
    (305, 309),
    (1083, 1086),
    (921, 925),
    (925, 928),
    (925, 929),
    (1086, 1089),
    (83, 84),
    (332, 336),
    (929, 933),
    (1089, 1092),
    (1114, 1116),
    (1092, 1095),
    (1095, 1098),
];

/// Returns `true` when the class names a language that the highlighter knows.
fn is_language(class: &str) -> bool {
    let lower = class.to_lowercase();
    LANGUAGES
        .binary_search_by(|&span| language_text(span).cmp(lower.as_str()))
        .is_ok()
}
pub(super) enum CodeForm {
    Indented,
    BirdTrack,
    Fence(char),
}

impl W<'_> {
    pub(super) fn code_form(&self, attr: &Attr) -> CodeForm {
        // MDX has no indented code blocks, and a fence is clearer for a
        // language model: the native dialects always use a fence.
        if self.variant == Variant::Markua || self.dialect != crate::Dialect::Standard {
            return CodeForm::Fence('`');
        }
        if self.has(Extension::LiterateHaskell)
            && attr.classes.iter().any(|class| class == "haskell")
            && attr.classes.iter().any(|class| class == "literate")
        {
            return CodeForm::BirdTrack;
        }
        if self.plain() || attr.is_empty() {
            CodeForm::Indented
        } else if self.variant == Variant::Commonmark || self.has(Extension::BacktickCodeBlocks) {
            CodeForm::Fence('`')
        } else if self.has(Extension::FencedCodeBlocks) {
            CodeForm::Fence('~')
        } else {
            CodeForm::Indented
        }
    }

    pub(crate) fn code_block(&self, attr: &Attr, text: &str) -> Doc {
        let text = text.strip_suffix('\n').unwrap_or(text);
        let fence_char = match self.code_form(attr) {
            CodeForm::Indented => {
                let pad = " ".repeat(crate::run_length(self.opts.tab_stop));
                let lines: Vec<String> = text
                    .split('\n')
                    .map(|line| {
                        if line.is_empty() {
                            String::new()
                        } else {
                            format!("{pad}{line}")
                        }
                    })
                    .collect();
                return literal(lines.join("\n")) + blankline();
            }
            CodeForm::BirdTrack => {
                let lines: Vec<String> = text
                    .split_terminator('\n')
                    .map(|line| {
                        if line.is_empty() {
                            String::from(">")
                        } else {
                            format!("> {line}")
                        }
                    })
                    .collect();
                return literal(lines.join("\n")) + blankline();
            }
            CodeForm::Fence(delimiter) => delimiter,
        };
        // Only a line of fence characters alone could close the fence.
        let run = text
            .split('\n')
            .map(|line| line.trim_matches(is_haskell_space))
            .filter(|line| line.chars().all(|c| c == fence_char))
            .map(|line| line.chars().count())
            .max()
            .unwrap_or(0);
        let length = (run + 1).max(3);
        let fence: Text = std::iter::repeat_n(fence_char, length).collect();
        let attr_ext = self.has(Extension::FencedCodeAttributes) || self.has(Extension::Attributes);
        let info = if self.variant == Variant::Markua {
            String::new()
        } else if attr_ext {
            if attr.id.is_empty() && attr.attributes.is_empty() && attr.classes.len() == 1 {
                format!(" {}", attr.classes[0])
            } else {
                format!(" {}", attr_text(&self.prefixed(attr)))
            }
        } else {
            // A known language comes after a space. Another class is
            // written with no space, as Pandoc does.
            match attr.classes.iter().find(|class| is_language(class)) {
                Some(language) => format!(" {language}"),
                None => attr
                    .classes
                    .first()
                    .map(|c| c.to_string())
                    .unwrap_or_default(),
            }
        };
        let attributes = if self.variant == Variant::Markua {
            self.markua_attrs(attr, "", "")
                .map_or_else(empty, |attrs| literal(attrs) + cr())
        } else {
            empty()
        };
        attributes
            + literal(format!("{fence}{info}"))
            + cr()
            + literal(text)
            + cr()
            + literal(fence)
            + blankline()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn languages_table_matches_pre_pack_fingerprint() {
        assert!(
            LANGUAGES
                .windows(2)
                .all(|pair| language_text(pair[0]) < language_text(pair[1]))
        );
        let mut fp: u64 = 0xcbf2_9ce4_8422_2325;
        for &span in &LANGUAGES {
            let s = LANGUAGE_TEXT
                .get(usize::from(span.0)..usize::from(span.1))
                .expect("valid span");
            assert!(is_language(s), "{s}");
            assert!(is_language(&s.to_ascii_uppercase()), "{s}");
            for byte in s.bytes().chain([0xFF]) {
                fp = (fp ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
            }
        }
        assert_eq!(fp, 0x58a5_efe3_6416_115f);
        for miss in ["", "notalang", "rust2", "zzz"] {
            assert!(!is_language(miss), "{miss}");
        }
    }
}

use super::*;

/// Returns the clean text families for `script` and `body_class`, best first.
pub(super) fn preferred_families(
    script: ScriptId,
    body_class: FontClass,
) -> &'static [&'static str] {
    match (script, body_class) {
        (ScriptId::Arabic, FontClass::Serif) => ARABIC_SERIF,
        (ScriptId::Arabic, FontClass::Sans) => ARABIC_SANS,
        (ScriptId::Hebrew, FontClass::Serif) => HEBREW_SERIF,
        (ScriptId::Hebrew, FontClass::Sans) => HEBREW_SANS,
        (ScriptId::Devanagari, FontClass::Serif) => DEVANAGARI_SERIF,
        (ScriptId::Devanagari, FontClass::Sans) => DEVANAGARI_SANS,
        (ScriptId::Thai, FontClass::Serif) => THAI_SERIF,
        (ScriptId::Thai, FontClass::Sans) => THAI_SANS,
        (ScriptId::Armenian, FontClass::Serif) => ARMENIAN_SERIF,
        (ScriptId::Armenian, FontClass::Sans) => ARMENIAN_SANS,
        (ScriptId::Georgian, FontClass::Serif) => GEORGIAN_SERIF,
        (ScriptId::Georgian, FontClass::Sans) => GEORGIAN_SANS,
        (ScriptId::Hangul, FontClass::Serif) => HANGUL_SERIF,
        (ScriptId::Hangul, FontClass::Sans) => HANGUL_SANS,
        (ScriptId::Kana, FontClass::Serif) => KANA_SERIF,
        (ScriptId::Kana, FontClass::Sans) => KANA_SANS,
        (ScriptId::Han | ScriptId::FullwidthPunct, FontClass::Serif) => HAN_SERIF,
        (ScriptId::Han | ScriptId::FullwidthPunct, FontClass::Sans) => HAN_SANS,
        (ScriptId::Math, _) => MATH,
        (ScriptId::Symbols, _) => SYMBOLS,
        (ScriptId::Emoji, _) => EMOJI,
        (ScriptId::Greek | ScriptId::Cyrillic | ScriptId::Latin, FontClass::Serif) => LATIN_SERIF,
        (ScriptId::Greek | ScriptId::Cyrillic | ScriptId::Latin, FontClass::Sans) => LATIN_SANS,
        _ => &[],
    }
}

const ARABIC_SERIF: &[&str] = &[
    "geeza pro",
    "geezapro",
    "noto naskh arabic",
    "notonaskharabic",
    "amiri",
    "times new roman",
    "al nile",
    "damascus",
    "arial",
];

const ARABIC_SANS: &[&str] = &[
    "sf arabic",
    "sfarabic",
    "geeza pro",
    "geezapro",
    "damascus",
    "noto sans arabic",
    "notosansarabic",
    "arial",
    "tahoma",
    "segoe ui",
];

const HEBREW_SERIF: &[&str] = &[
    "times new roman",
    "noto serif hebrew",
    "frank ruehl",
    "david",
    "arial hebrew",
    "arialhb",
    "sf hebrew",
    "sfhebrew",
];

const HEBREW_SANS: &[&str] = &[
    "arial hebrew",
    "arialhb",
    "sf hebrew",
    "sfhebrew",
    "noto sans hebrew",
    "notosanshebrew",
    "arial",
    "tahoma",
    "segoe ui",
];

const DEVANAGARI_SERIF: &[&str] = &[
    "devanagari mt",
    "devanagarimt",
    "itf devanagari",
    "itfdevanagari",
    "noto serif devanagari",
    "kohinoor devanagari",
    "kohinoor",
];

const DEVANAGARI_SANS: &[&str] = &[
    "kohinoor devanagari",
    "kohinoor",
    "devanagari sangam",
    "noto sans devanagari",
    "notosansdevanagari",
    "nirmala ui",
    "mangal",
];

const THAI_SERIF: &[&str] = &[
    "angsana",
    "cordia",
    "noto serif thai",
    "thonburi",
    "sathu",
    "ayuthaya",
];

const THAI_SANS: &[&str] = &[
    "thonburi",
    "noto sans thai",
    "notosansthai",
    "sukhumvit",
    "ayuthaya",
    "krungthep",
    "sathu",
    "tahoma",
    "leelawadee",
];

const ARMENIAN_SERIF: &[&str] = &[
    "mshtakan",
    "noto serif armenian",
    "sylfaen",
    "noto sans armenian",
    "sf armenian",
    "sfarmenian",
];

const ARMENIAN_SANS: &[&str] = &[
    "noto sans armenian",
    "notosansarmenian",
    "sf armenian",
    "sfarmenian",
    "mshtakan",
    "dejavu sans",
    "segoe ui",
];

const GEORGIAN_SERIF: &[&str] = &[
    "noto serif georgian",
    "sylfaen",
    "sf georgian",
    "sfgeorgian",
    "noto sans georgian",
    "dejavu serif",
];

const GEORGIAN_SANS: &[&str] = &[
    "sf georgian",
    "sfgeorgian",
    "noto sans georgian",
    "notosansgeorgian",
    "dejavu sans",
    "segoe ui",
    "menlo",
];

const HANGUL_SERIF: &[&str] = &[
    "applemyungjo",
    "myungjo",
    "myeongjo",
    "batang",
    "noto serif kr",
    "noto serif cjk kr",
    "nanum myeongjo",
];

const HANGUL_SANS: &[&str] = &[
    "apple sd gothic",
    "applesdgothic",
    "malgun",
    "nanum gothic",
    "nanumgothic",
    "noto sans kr",
    "noto sans cjk kr",
    "applegothic",
    "gulim",
    "dotum",
];

const KANA_SERIF: &[&str] = &[
    "hiragino mincho",
    "hiramin",
    "yu mincho",
    "yumin",
    "ms mincho",
    "noto serif jp",
    "noto serif cjk jp",
    "ipam",
];

const KANA_SANS: &[&str] = &[
    "hiragino sans",
    "hiragino kaku",
    "hirakaku",
    "meiryo",
    "yu gothic",
    "yugoth",
    "noto sans jp",
    "noto sans cjk jp",
    "aquakana",
    "ipag",
    "stheiti",
];

const HAN_SERIF: &[&str] = &[
    "songti",
    "simsun",
    "mingliu",
    "hiragino mincho",
    "noto serif cjk",
    "noto serif sc",
];

const HAN_SANS: &[&str] = &[
    "stheiti",
    "pingfang",
    "msyh",
    "microsoft yahei",
    "hiragino sans",
    "apple sd gothic",
    "applesdgothic",
    "noto sans cjk",
    "noto sans sc",
];

const MATH: &[&str] = &[
    "stix two math",
    "stixtwomath",
    "stixgeneral",
    "stix general",
    "cambria math",
    "latin modern math",
    "dejavu math",
    "apple symbols",
];

const SYMBOLS: &[&str] = &[
    "apple symbols",
    "applesymbols",
    "dejavu sans",
    "noto sans symbols",
    "segoe ui symbol",
    "menlo",
    "arial unicode",
];

const EMOJI: &[&str] = &[
    "noto emoji",
    "notoemoji",
    "segoe ui emoji",
    "symbola",
    "apple symbols",
];

const LATIN_SERIF: &[&str] = &[
    "times new roman",
    "georgia",
    "stix two text",
    "liberation serif",
    "dejavu serif",
    "noto serif",
    "pt serif",
    "cambria",
];

const LATIN_SANS: &[&str] = &[
    "arial",
    "helvetica",
    "liberation sans",
    "dejavu sans",
    "noto sans",
    "segoe ui",
    "geneva",
    "avenir",
];

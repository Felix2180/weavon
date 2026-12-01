//! The single-byte font encodings and the glyph names.
//!
//! The tables cover `WinAnsiEncoding`, `MacRomanEncoding`,
//! `StandardEncoding` and `PDFDocEncoding`. The glyph name table covers
//! the names of these encodings, the common ligatures, the Greek letters
//! and the `uniXXXX` and `uXXXX` forms.

/// A named single-byte encoding.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BaseEncoding {
    Standard,
    WinAnsi,
    MacRoman,
    PdfDoc,
}

impl BaseEncoding {
    pub(crate) fn from_name(name: &str) -> Option<Self> {
        match name {
            "StandardEncoding" => Some(Self::Standard),
            "WinAnsiEncoding" => Some(Self::WinAnsi),
            "MacRomanEncoding" | "MacExpertEncoding" => Some(Self::MacRoman),
            "PDFDocEncoding" => Some(Self::PdfDoc),
            _ => None,
        }
    }

    /// Returns the character of a code.
    pub(crate) fn decode(self, code: u8) -> Option<char> {
        match self {
            Self::Standard => standard(code),
            Self::WinAnsi => win_ansi(code),
            Self::MacRoman => mac_roman(code),
            Self::PdfDoc => pdf_doc(code),
        }
    }
}

fn ascii(code: u8) -> Option<char> {
    (0x20..0x7F).contains(&code).then(|| char::from(code))
}

fn from_table(code: u8, start: u8, table: &[u16]) -> Option<char> {
    let index = usize::from(code.checked_sub(start)?);
    let value = *table.get(index)?;
    if value == 0 {
        None
    } else {
        char::from_u32(u32::from(value))
    }
}

/// Windows code page 1252 for the bytes 0x80 to 0x9F.
const CP1252_HIGH: [u16; 32] = [
    0x20AC, 0, 0x201A, 0x0192, 0x201E, 0x2026, 0x2020, 0x2021, 0x02C6, 0x2030, 0x0160, 0x2039,
    0x0152, 0, 0x017D, 0, 0, 0x2018, 0x2019, 0x201C, 0x201D, 0x2022, 0x2013, 0x2014, 0x02DC,
    0x2122, 0x0161, 0x203A, 0x0153, 0, 0x017E, 0x0178,
];

fn win_ansi(code: u8) -> Option<char> {
    match code {
        0x20..=0x7E => ascii(code),
        0x80..=0x9F => from_table(code, 0x80, &CP1252_HIGH),
        0xA0 => Some(' '),
        0xAD => Some('-'),
        0xA1..=0xFF => Some(char::from(code)),
        _ => None,
    }
}

/// `MacRomanEncoding` for the bytes 0x80 to 0xFF.
const MAC_ROMAN_HIGH: [u16; 128] = [
    0xC4, 0xC5, 0xC7, 0xC9, 0xD1, 0xD6, 0xDC, 0xE1, 0xE0, 0xE2, 0xE4, 0xE3, 0xE5, 0xE7, 0xE9,
    0xE8, // 0x80
    0xEA, 0xEB, 0xED, 0xEC, 0xEE, 0xEF, 0xF1, 0xF3, 0xF2, 0xF4, 0xF6, 0xF5, 0xFA, 0xF9, 0xFB,
    0xFC, // 0x90
    0x2020, 0xB0, 0xA2, 0xA3, 0xA7, 0x2022, 0xB6, 0xDF, 0xAE, 0xA9, 0x2122, 0xB4, 0xA8, 0x2260,
    0xC6, 0xD8, // 0xA0
    0x221E, 0xB1, 0x2264, 0x2265, 0xA5, 0xB5, 0x2202, 0x2211, 0x220F, 0x03C0, 0x222B, 0xAA, 0xBA,
    0x03A9, 0xE6, 0xF8, // 0xB0
    0xBF, 0xA1, 0xAC, 0x221A, 0x0192, 0x2248, 0x2206, 0xAB, 0xBB, 0x2026, 0xA0, 0xC0, 0xC3, 0xD5,
    0x0152, 0x0153, // 0xC0
    0x2013, 0x2014, 0x201C, 0x201D, 0x2018, 0x2019, 0xF7, 0x25CA, 0xFF, 0x0178, 0x2044, 0xA4,
    0x2039, 0x203A, 0xFB01, 0xFB02, // 0xD0
    0x2021, 0xB7, 0x201A, 0x201E, 0x2030, 0xC2, 0xCA, 0xC1, 0xCB, 0xC8, 0xCD, 0xCE, 0xCF, 0xCC,
    0xD3, 0xD4, // 0xE0
    0, 0xD2, 0xDA, 0xDB, 0xD9, 0x0131, 0x02C6, 0x02DC, 0xAF, 0x02D8, 0x02D9, 0x02DA, 0xB8, 0x02DD,
    0x02DB, 0x02C7, // 0xF0
];

fn mac_roman(code: u8) -> Option<char> {
    match code {
        0x20..=0x7E => ascii(code),
        0x80..=0xFF => from_table(code, 0x80, &MAC_ROMAN_HIGH),
        _ => None,
    }
}

/// `StandardEncoding` for the bytes 0xA0 to 0xFF.
const STANDARD_HIGH: [u16; 96] = [
    0, 0xA1, 0xA2, 0xA3, 0x2044, 0xA5, 0x0192, 0xA7, 0xA4, 0x27, 0x201C, 0xAB, 0x2039, 0x203A,
    0xFB01, 0xFB02, // 0xA0
    0, 0x2013, 0x2020, 0x2021, 0xB7, 0, 0xB6, 0x2022, 0x201A, 0x201E, 0x201D, 0xBB, 0x2026, 0x2030,
    0, 0xBF, // 0xB0
    0, 0x60, 0xB4, 0x02C6, 0x02DC, 0xAF, 0x02D8, 0x02D9, 0xA8, 0, 0x02DA, 0xB8, 0, 0x02DD, 0x02DB,
    0x02C7, // 0xC0
    0x2014, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, // 0xD0
    0, 0xC6, 0, 0xAA, 0, 0, 0, 0, 0x0141, 0xD8, 0x0152, 0xBA, 0, 0, 0, 0, // 0xE0
    0, 0xE6, 0, 0, 0, 0x0131, 0, 0, 0x0142, 0xF8, 0x0153, 0xDF, 0, 0, 0, 0, // 0xF0
];

fn standard(code: u8) -> Option<char> {
    match code {
        0x27 => Some('\u{2019}'),
        0x60 => Some('\u{2018}'),
        0x20..=0x7E => ascii(code),
        0xA0..=0xFF => from_table(code, 0xA0, &STANDARD_HIGH),
        _ => None,
    }
}

/// `PDFDocEncoding` for the bytes 0x18 to 0x1F.
const PDF_DOC_LOW: [u16; 8] = [
    0x02D8, 0x02C7, 0x02C6, 0x02D9, 0x02DD, 0x02DB, 0x02DA, 0x02DC,
];

/// `PDFDocEncoding` for the bytes 0x80 to 0xA0.
const PDF_DOC_HIGH: [u16; 33] = [
    0x2022, 0x2020, 0x2021, 0x2026, 0x2014, 0x2013, 0x0192, 0x2044, 0x2039, 0x203A, 0x2212, 0x2030,
    0x201E, 0x201C, 0x201D, 0x2018, 0x2019, 0x201A, 0x2122, 0xFB01, 0xFB02, 0x0141, 0x0152, 0x0160,
    0x0178, 0x017D, 0x0131, 0x0142, 0x0153, 0x0161, 0x017E, 0, 0x20AC,
];

pub(crate) fn pdf_doc(code: u8) -> Option<char> {
    match code {
        0x09 | 0x0A | 0x0D => Some(char::from(code)),
        0x18..=0x1F => from_table(code, 0x18, &PDF_DOC_LOW),
        0x20..=0x7E => ascii(code),
        0x80..=0xA0 => from_table(code, 0x80, &PDF_DOC_HIGH),
        0xA1..=0xFF => Some(char::from(code)),
        _ => None,
    }
}

/// Glyph names and their characters, sorted by name for binary search.
const GLYPHS: &[(&str, char)] = &[
    ("A", 'A'),
    ("AE", 'Æ'),
    ("Aacute", 'Á'),
    ("Acircumflex", 'Â'),
    ("Adieresis", 'Ä'),
    ("Agrave", 'À'),
    ("Alpha", 'Α'),
    ("Aring", 'Å'),
    ("Atilde", 'Ã'),
    ("B", 'B'),
    ("Beta", 'Β'),
    ("C", 'C'),
    ("Ccedilla", 'Ç'),
    ("Chi", 'Χ'),
    ("D", 'D'),
    ("Delta", 'Δ'),
    ("E", 'E'),
    ("Eacute", 'É'),
    ("Ecircumflex", 'Ê'),
    ("Edieresis", 'Ë'),
    ("Egrave", 'È'),
    ("Epsilon", 'Ε'),
    ("Eta", 'Η'),
    ("Eth", 'Ð'),
    ("Euro", '€'),
    ("F", 'F'),
    ("G", 'G'),
    ("Gamma", 'Γ'),
    ("H", 'H'),
    ("I", 'I'),
    ("Iacute", 'Í'),
    ("Icircumflex", 'Î'),
    ("Idieresis", 'Ï'),
    ("Igrave", 'Ì'),
    ("Iota", 'Ι'),
    ("J", 'J'),
    ("K", 'K'),
    ("Kappa", 'Κ'),
    ("L", 'L'),
    ("Lambda", 'Λ'),
    ("Lslash", 'Ł'),
    ("M", 'M'),
    ("Mu", 'Μ'),
    ("N", 'N'),
    ("Ntilde", 'Ñ'),
    ("Nu", 'Ν'),
    ("O", 'O'),
    ("OE", 'Œ'),
    ("Oacute", 'Ó'),
    ("Ocircumflex", 'Ô'),
    ("Odieresis", 'Ö'),
    ("Ograve", 'Ò'),
    ("Omega", 'Ω'),
    ("Omicron", 'Ο'),
    ("Oslash", 'Ø'),
    ("Otilde", 'Õ'),
    ("P", 'P'),
    ("Phi", 'Φ'),
    ("Pi", 'Π'),
    ("Psi", 'Ψ'),
    ("Q", 'Q'),
    ("R", 'R'),
    ("Rho", 'Ρ'),
    ("S", 'S'),
    ("Scaron", 'Š'),
    ("Sigma", 'Σ'),
    ("T", 'T'),
    ("Tau", 'Τ'),
    ("Theta", 'Θ'),
    ("Thorn", 'Þ'),
    ("U", 'U'),
    ("Uacute", 'Ú'),
    ("Ucircumflex", 'Û'),
    ("Udieresis", 'Ü'),
    ("Ugrave", 'Ù'),
    ("Upsilon", 'Υ'),
    ("V", 'V'),
    ("W", 'W'),
    ("X", 'X'),
    ("Xi", 'Ξ'),
    ("Y", 'Y'),
    ("Yacute", 'Ý'),
    ("Ydieresis", 'Ÿ'),
    ("Z", 'Z'),
    ("Zcaron", 'Ž'),
    ("Zeta", 'Ζ'),
    ("a", 'a'),
    ("aacute", 'á'),
    ("acircumflex", 'â'),
    ("acute", '´'),
    ("adieresis", 'ä'),
    ("ae", 'æ'),
    ("agrave", 'à'),
    ("alpha", 'α'),
    ("ampersand", '&'),
    ("aring", 'å'),
    ("arrowdown", '↓'),
    ("arrowleft", '←'),
    ("arrowright", '→'),
    ("arrowup", '↑'),
    ("asciicircum", '^'),
    ("asciitilde", '~'),
    ("asterisk", '*'),
    ("at", '@'),
    ("atilde", 'ã'),
    ("b", 'b'),
    ("backslash", '\\'),
    ("bar", '|'),
    ("beta", 'β'),
    ("braceleft", '{'),
    ("braceright", '}'),
    ("bracketleft", '['),
    ("bracketright", ']'),
    ("breve", '˘'),
    ("brokenbar", '¦'),
    ("bullet", '•'),
    ("c", 'c'),
    ("caron", 'ˇ'),
    ("ccedilla", 'ç'),
    ("cedilla", '¸'),
    ("cent", '¢'),
    ("chi", 'χ'),
    ("circumflex", 'ˆ'),
    ("colon", ':'),
    ("comma", ','),
    ("copyright", '©'),
    ("currency", '¤'),
    ("d", 'd'),
    ("dagger", '†'),
    ("daggerdbl", '‡'),
    ("degree", '°'),
    ("delta", 'δ'),
    ("dieresis", '¨'),
    ("divide", '÷'),
    ("dollar", '$'),
    ("dotaccent", '˙'),
    ("dotlessi", 'ı'),
    ("e", 'e'),
    ("eacute", 'é'),
    ("ecircumflex", 'ê'),
    ("edieresis", 'ë'),
    ("egrave", 'è'),
    ("eight", '8'),
    ("ellipsis", '…'),
    ("emdash", '—'),
    ("endash", '–'),
    ("epsilon", 'ε'),
    ("equal", '='),
    ("eta", 'η'),
    ("eth", 'ð'),
    ("exclam", '!'),
    ("exclamdown", '¡'),
    ("f", 'f'),
    ("five", '5'),
    ("florin", 'ƒ'),
    ("four", '4'),
    ("fraction", '⁄'),
    ("g", 'g'),
    ("gamma", 'γ'),
    ("germandbls", 'ß'),
    ("grave", '`'),
    ("greater", '>'),
    ("greaterequal", '≥'),
    ("guillemotleft", '«'),
    ("guillemotright", '»'),
    ("guilsinglleft", '‹'),
    ("guilsinglright", '›'),
    ("h", 'h'),
    ("hungarumlaut", '˝'),
    ("hyphen", '-'),
    ("i", 'i'),
    ("iacute", 'í'),
    ("icircumflex", 'î'),
    ("idieresis", 'ï'),
    ("igrave", 'ì'),
    ("infinity", '∞'),
    ("iota", 'ι'),
    ("j", 'j'),
    ("k", 'k'),
    ("kappa", 'κ'),
    ("l", 'l'),
    ("lambda", 'λ'),
    ("less", '<'),
    ("lessequal", '≤'),
    ("logicalnot", '¬'),
    ("lslash", 'ł'),
    ("m", 'm'),
    ("macron", '¯'),
    ("minus", '−'),
    ("mu", 'μ'),
    ("multiply", '×'),
    ("n", 'n'),
    ("nbspace", '\u{A0}'),
    ("nine", '9'),
    ("notequal", '≠'),
    ("ntilde", 'ñ'),
    ("nu", 'ν'),
    ("numbersign", '#'),
    ("o", 'o'),
    ("oacute", 'ó'),
    ("ocircumflex", 'ô'),
    ("odieresis", 'ö'),
    ("oe", 'œ'),
    ("ogonek", '˛'),
    ("ograve", 'ò'),
    ("omega", 'ω'),
    ("omicron", 'ο'),
    ("one", '1'),
    ("onehalf", '½'),
    ("onequarter", '¼'),
    ("onesuperior", '¹'),
    ("ordfeminine", 'ª'),
    ("ordmasculine", 'º'),
    ("oslash", 'ø'),
    ("otilde", 'õ'),
    ("p", 'p'),
    ("paragraph", '¶'),
    ("parenleft", '('),
    ("parenright", ')'),
    ("percent", '%'),
    ("period", '.'),
    ("periodcentered", '·'),
    ("perthousand", '‰'),
    ("phi", 'φ'),
    ("pi", 'π'),
    ("plus", '+'),
    ("plusminus", '±'),
    ("psi", 'ψ'),
    ("q", 'q'),
    ("question", '?'),
    ("questiondown", '¿'),
    ("quotedbl", '"'),
    ("quotedblbase", '„'),
    ("quotedblleft", '“'),
    ("quotedblright", '”'),
    ("quoteleft", '‘'),
    ("quoteright", '’'),
    ("quotesinglbase", '‚'),
    ("quotesingle", '\''),
    ("r", 'r'),
    ("registered", '®'),
    ("rho", 'ρ'),
    ("ring", '˚'),
    ("s", 's'),
    ("scaron", 'š'),
    ("section", '§'),
    ("semicolon", ';'),
    ("seven", '7'),
    ("sfthyphen", '\u{AD}'),
    ("sigma", 'σ'),
    ("sigma1", 'ς'),
    ("six", '6'),
    ("slash", '/'),
    ("space", ' '),
    ("sterling", '£'),
    ("t", 't'),
    ("tau", 'τ'),
    ("theta", 'θ'),
    ("thorn", 'þ'),
    ("three", '3'),
    ("threequarters", '¾'),
    ("threesuperior", '³'),
    ("tilde", '˜'),
    ("trademark", '™'),
    ("two", '2'),
    ("twosuperior", '²'),
    ("u", 'u'),
    ("uacute", 'ú'),
    ("ucircumflex", 'û'),
    ("udieresis", 'ü'),
    ("ugrave", 'ù'),
    ("underscore", '_'),
    ("upsilon", 'υ'),
    ("v", 'v'),
    ("w", 'w'),
    ("x", 'x'),
    ("xi", 'ξ'),
    ("y", 'y'),
    ("yacute", 'ý'),
    ("ydieresis", 'ÿ'),
    ("yen", '¥'),
    ("z", 'z'),
    ("zcaron", 'ž'),
    ("zero", '0'),
    ("zeta", 'ζ'),
];

/// Ligatures that become their letters, for text that a reader can search.
const LIGATURES: &[(&str, &str)] = &[
    ("f_f", "ff"),
    ("f_f_i", "ffi"),
    ("f_f_l", "ffl"),
    ("f_i", "fi"),
    ("f_l", "fl"),
    ("ff", "ff"),
    ("ffi", "ffi"),
    ("ffl", "ffl"),
    ("fi", "fi"),
    ("fl", "fl"),
];

fn hex_char(digits: &str) -> Option<char> {
    if digits.is_empty() || digits.len() > 6 || !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    char::from_u32(u32::from_str_radix(digits, 16).ok()?)
}

/// Returns the text of a glyph name, or `None` for an unknown name.
pub(crate) fn glyph_text(name: &str) -> Option<String> {
    let base = name.split('.').next().unwrap_or(name);
    if let Some((_, text)) = LIGATURES.iter().find(|(glyph, _)| *glyph == base) {
        return Some((*text).to_owned());
    }
    if let Ok(index) = GLYPHS.binary_search_by(|(glyph, _)| (*glyph).cmp(base)) {
        return Some(GLYPHS[index].1.to_string());
    }
    if let Some(digits) = base.strip_prefix("uni")
        && digits.len() >= 4
        && digits.len() % 4 == 0
    {
        let units: Option<Vec<u16>> = digits
            .as_bytes()
            .chunks(4)
            .map(|chunk| u16::from_str_radix(std::str::from_utf8(chunk).ok()?, 16).ok())
            .collect();
        return units.map(|units| {
            char::decode_utf16(units)
                .map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER))
                .collect()
        });
    }
    if let Some(digits) = base.strip_prefix('u')
        && (4..=6).contains(&digits.len())
    {
        return hex_char(digits).map(String::from);
    }
    if base.contains('_') {
        let parts: Option<String> = base.split('_').map(glyph_text).collect();
        return parts;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn glyph_table_is_sorted() {
        assert!(GLYPHS.windows(2).all(|pair| pair[0].0 < pair[1].0));
    }

    #[test]
    fn decodes_glyph_names() {
        assert_eq!(glyph_text("emdash").as_deref(), Some("—"));
        assert_eq!(glyph_text("fi").as_deref(), Some("fi"));
        assert_eq!(glyph_text("uni03B1").as_deref(), Some("α"));
        assert_eq!(glyph_text("u1F600").as_deref(), Some("😀"));
        assert_eq!(glyph_text("a.sc").as_deref(), Some("a"));
        assert_eq!(glyph_text("T_h").as_deref(), Some("Th"));
        assert_eq!(glyph_text("g123"), None);
    }

    #[test]
    fn decodes_base_encodings() {
        assert_eq!(BaseEncoding::WinAnsi.decode(0x93), Some('“'));
        assert_eq!(BaseEncoding::MacRoman.decode(0x8E), Some('é'));
        assert_eq!(BaseEncoding::Standard.decode(0x27), Some('’'));
        assert_eq!(BaseEncoding::Standard.decode(0xD0), Some('—'));
        assert_eq!(BaseEncoding::PdfDoc.decode(0xA0), Some('€'));
    }
}

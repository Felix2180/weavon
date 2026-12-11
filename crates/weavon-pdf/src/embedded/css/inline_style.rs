use super::*;

/// Reads a length or a relative size: `12pt`, `1.5em`, `120%`.
pub(super) fn size(value: &str) -> Option<Size> {
    let value = value.trim().to_ascii_lowercase();
    if let Some(number) = value
        .strip_suffix("rem")
        .or_else(|| value.strip_suffix("em"))
        .or_else(|| value.strip_suffix("ic"))
    {
        return number
            .trim()
            .parse()
            .ok()
            .filter(|f: &f64| f.is_finite() && *f >= 0.0)
            .map(Size::Relative);
    }
    if let Some(number) = value.strip_suffix('%') {
        return number
            .trim()
            .parse::<f64>()
            .ok()
            .filter(|f| f.is_finite() && *f >= 0.0)
            .map(|f| Size::Relative(f / 100.0));
    }
    parse_points(&value)
        .filter(|points| *points >= 0.0)
        .map(Size::Points)
}

pub(super) fn line_height(value: &str) -> Option<f64> {
    match size(value) {
        Some(Size::Relative(factor)) => Some(factor),
        Some(Size::Points(_)) if value.trim().chars().all(|c| c.is_ascii_digit() || c == '.') => {
            value.trim().parse().ok()
        }
        _ => None,
    }
}

pub(super) fn is_mono(family: &str) -> bool {
    let family = family.to_ascii_lowercase();
    ["mono", "courier", "consol", "menlo", "code"]
        .iter()
        .any(|word| family.contains(word))
}

/// Returns `true` when `name` is a CSS generic family, the short alias
/// `sans` or `mono`, or a CSS-wide keyword. None of these names an
/// installed font file.
pub(in super::super) fn is_generic_family(name: &str) -> bool {
    matches!(
        name.trim().to_ascii_lowercase().as_str(),
        "serif"
            | "sans-serif"
            | "sans"
            | "monospace"
            | "mono"
            | "cursive"
            | "fantasy"
            | "system-ui"
            | "ui-serif"
            | "ui-sans-serif"
            | "ui-monospace"
            | "ui-rounded"
            | "math"
            | "emoji"
            | "fangsong"
            | "inherit"
            | "initial"
            | "unset"
            | "revert"
            | "revert-layer"
    )
}

/// The longest `font-family` list the parser keeps, in names.
pub(super) const MAX_FONT_FAMILIES: usize = 16;

/// The longest `font-family` list the parser keeps, in bytes.
pub(super) const MAX_FONT_FAMILY_BYTES: usize = 512;

/// A parsed CSS `font-family` list.
///
/// The list keeps the family names in CSS order, without quotes, and a mono
/// flag that selects the bundled monospaced face. A value with no family
/// name is not a declaration.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub(in super::super) struct FontFamily {
    /// The family names, in CSS order, without quotes or surrounding spaces.
    pub(in super::super) names: Vec<String>,
    /// `true` when the list asks for a monospaced face.
    pub(in super::super) mono: bool,
}

impl FontFamily {
    /// Parses a `font-family` value. Returns `None` when the value holds no
    /// family name.
    pub(in super::super) fn parse(value: &str) -> Option<Self> {
        let mut names = Vec::new();
        let mut total = 0usize;
        let bytes = value.as_bytes();
        let mut i = 0usize;
        while i < bytes.len() && names.len() < MAX_FONT_FAMILIES {
            while i < bytes.len() && (bytes[i].is_ascii_whitespace() || bytes[i] == b',') {
                i += 1;
            }
            if i >= bytes.len() {
                break;
            }
            let name = if bytes[i] == b'"' || bytes[i] == b'\'' {
                let (text, next) = parse_css_string(value, i)?;
                i = next;
                text
            } else {
                let start = i;
                while i < bytes.len() && bytes[i] != b',' {
                    i += 1;
                }
                str_range(value, start, i).trim().to_owned()
            };
            let name = name.trim();
            if name.is_empty() {
                continue;
            }
            total += name.len();
            if total > MAX_FONT_FAMILY_BYTES {
                break;
            }
            names.push(name.to_owned());
        }
        if names.is_empty() {
            return None;
        }
        let mono = names.iter().any(|name| is_mono(name));
        Some(FontFamily { names, mono })
    }
}

/// The styles of a `style` attribute.
#[derive(Clone, Debug, Default, PartialEq)]
pub(in super::super) struct InlineStyle {
    pub(in super::super) color: Option<Rgb>,
    pub(in super::super) background: Option<Rgb>,
    pub(in super::super) bold: Option<bool>,
    pub(in super::super) italic: Option<bool>,
    pub(in super::super) family: Option<FontFamily>,
    pub(in super::super) underline: bool,
    pub(in super::super) strike: bool,
    pub(in super::super) emphasis: Option<Option<EmphasisStyle>>,
    pub(in super::super) text_align: Option<Align>,
}

/// Parses a `style` attribute.
pub(in super::super) fn inline_style(style: &str) -> InlineStyle {
    let mut out = InlineStyle::default();
    let mut pending_em_color: Option<Rgb> = None;
    let mut pending_em_pos: Option<EmphasisPosition> = None;
    for (name, value) in declarations(style) {
        let lower = value.to_ascii_lowercase();
        match name.as_str() {
            "text-align" => {
                if let Some(a) = Align::parse(&value) {
                    out.text_align = Some(a);
                }
            }
            "color" => {
                if let Some(color) = parse_color(&value) {
                    out.color = Some(color);
                }
            }
            "background" => {
                if let Some(color) = parse_background_shorthand(&value) {
                    out.background = color;
                }
            }
            "background-color" => {
                if let Some(color) = parse_background_color(&value) {
                    out.background = color;
                }
            }
            "font-weight" => {
                out.bold = Some(
                    matches!(lower.as_str(), "bold" | "bolder")
                        || lower.parse::<u32>().is_ok_and(|weight| weight >= 600),
                );
            }
            "font-style" => out.italic = Some(lower == "italic" || lower == "oblique"),
            "font-family" => out.family = FontFamily::parse(&value).or(out.family.take()),
            "text-decoration" | "text-decoration-line" => {
                out.underline |= lower.contains("underline");
                out.strike |= lower.contains("line-through");
            }
            "text-emphasis" | "-webkit-text-emphasis" => {
                apply_emphasis_shorthand(&mut out.emphasis, &value);
            }
            "text-emphasis-style" | "-webkit-text-emphasis-style" => {
                apply_emphasis_style(&mut out.emphasis, &value);
            }
            "text-emphasis-color" | "-webkit-text-emphasis-color" => {
                if let Some(col) = parse_color(&value) {
                    pending_em_color = Some(col);
                    if let Some(Some(em)) = out.emphasis.as_mut() {
                        em.color = Some(col);
                    }
                }
            }
            "text-emphasis-position" | "-webkit-text-emphasis-position" => {
                if let Some(pos) = parse_emphasis_position(&value) {
                    pending_em_pos = Some(pos);
                    if let Some(Some(em)) = out.emphasis.as_mut() {
                        em.position = pos;
                    }
                }
            }
            _ => {}
        }
    }
    if let Some(Some(em)) = out.emphasis.as_mut() {
        if em.color.is_none() {
            em.color = pending_em_color;
        }
        if let Some(pos) = pending_em_pos {
            em.position = pos;
        }
    }
    out
}

pub(super) fn apply_emphasis_style(slot: &mut Option<Option<EmphasisStyle>>, value: &str) {
    if let Some(parsed) = parse_emphasis_style(value) {
        match parsed {
            None => *slot = Some(None),
            Some((shape, fill)) => {
                let prev = slot.flatten();
                *slot = Some(Some(EmphasisStyle {
                    shape,
                    fill,
                    position: prev.map_or(EmphasisPosition::Over, |e| e.position),
                    color: prev.and_then(|e| e.color),
                }));
            }
        }
    }
}

pub(super) fn apply_emphasis_shorthand(slot: &mut Option<Option<EmphasisStyle>>, value: &str) {
    let trimmed = value.trim();
    if trimmed.eq_ignore_ascii_case("none") {
        *slot = Some(None);
        return;
    }
    if let Some(parsed) = parse_emphasis_style(trimmed) {
        match parsed {
            None => *slot = Some(None),
            Some((shape, fill)) => {
                let prev = slot.flatten();
                *slot = Some(Some(EmphasisStyle {
                    shape,
                    fill,
                    position: prev.map_or(EmphasisPosition::Over, |e| e.position),
                    color: prev.and_then(|e| e.color),
                }));
            }
        }
        return;
    }
    // Shorthand mixing style tokens and an optional color token (e.g. `filled dot #c00`).
    let mut style_tokens = Vec::new();
    let mut color = None;
    for tok in trimmed.split_whitespace() {
        if color.is_none()
            && parse_emphasis_style(tok).is_none()
            && let Some(col) = parse_color(tok)
        {
            color = Some(col);
            continue;
        }
        style_tokens.push(tok);
    }
    let joined = style_tokens.join(" ");
    if let Some(Some((shape, fill))) = parse_emphasis_style(&joined) {
        let prev = slot.flatten();
        *slot = Some(Some(EmphasisStyle {
            shape,
            fill,
            position: prev.map_or(EmphasisPosition::Over, |e| e.position),
            color: color.or_else(|| prev.and_then(|e| e.color)),
        }));
    } else if let Some(col) = color
        && let Some(Some(em)) = slot.as_mut()
    {
        em.color = Some(col);
    }
}

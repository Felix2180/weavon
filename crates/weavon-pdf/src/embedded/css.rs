//! A compact CSS subset for the embedded engine.
//!
//! The style sheet subset has `@page { size; margin }`, `body` and `h1` to
//! `h6` with `font-size`, `line-height`, `margin`, `margin-top`,
//! `margin-bottom`, `color`, `font-family` and `columns`. The `style`
//! attribute of a span takes `color`, `background`, `background-color`,
//! `font-weight`, `font-style`, `font-family` and `text-decoration`.

use super::font::Rgb;
use super::hyphen::Hyphens;
use super::layout::Align;
use super::{PageSize, parse_points};

/// A font size: points, or a factor of the body size.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Size {
    Points(f64),
    Relative(f64),
}

impl Size {
    pub(super) fn resolve(self, base: f64) -> f64 {
        match self {
            Size::Points(points) => points,
            Size::Relative(factor) => factor * base,
        }
    }
}

/// The declarations of one rule that the engine uses.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Rule {
    pub(super) font_size: Option<Size>,
    /// A multiple of the font size.
    pub(super) line_height: Option<f64>,
    pub(super) margin_top: Option<Size>,
    pub(super) margin_bottom: Option<Size>,
    pub(super) color: Option<Rgb>,
    pub(super) mono: Option<bool>,
    pub(super) columns: Option<usize>,
    pub(super) text_align: Option<Align>,
    pub(super) hyphens: Option<Hyphens>,
    pub(super) protrusion: Option<bool>,
    pub(super) expansion: Option<bool>,
}

/// The parsed style sheet.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Sheet {
    pub(super) page_size: Option<PageSize>,
    /// The first value of the `@page` margin, in points.
    pub(super) margin: Option<f64>,
    pub(super) body: Rule,
    pub(super) para: Rule,
    pub(super) headings: [Rule; 6],
}

/// The largest style sheet that the engine reads, in bytes. The rest of a
/// longer style sheet does not count.
const MAX_CSS_BYTES: usize = 1 << 20;
/// The largest number of rules that the engine reads.
const MAX_RULES: usize = 8192;
/// The largest number of selectors that the engine reads in all rules.
const MAX_SELECTORS: usize = 16_384;
/// The largest number of declarations that the engine reads in one rule.
const MAX_DECLARATIONS: usize = 256;

/// The rules of the sheet that one selector list sets.
#[derive(Clone, Copy, Default)]
struct Targets {
    page: bool,
    body: bool,
    para: bool,
    headings: [bool; 6],
}

impl Targets {
    fn any(&self) -> bool {
        self.page || self.body || self.para || self.headings.contains(&true)
    }

    fn add(&mut self, selector: &str) {
        let selector = selector.trim();
        if selector.eq_ignore_ascii_case("@page") {
            self.page = true;
        } else if ["body", "html", ":root"]
            .iter()
            .any(|name| selector.eq_ignore_ascii_case(name))
        {
            self.body = true;
        } else if selector.eq_ignore_ascii_case("p") {
            self.para = true;
        } else if let [b'h' | b'H', digit @ b'1'..=b'6'] = selector.as_bytes()
            && let Some(slot) = self.headings.get_mut(usize::from(digit - b'1'))
        {
            *slot = true;
        }
    }
}

/// Parses a style sheet. Unknown rules and declarations do not count.
///
/// The work is linear in the size of the style sheet: each declaration
/// block is parsed once, and only when a selector of the rule is one that
/// the engine uses. [`MAX_CSS_BYTES`], [`MAX_RULES`], [`MAX_SELECTORS`] and
/// [`MAX_DECLARATIONS`] bound the input.
pub(super) fn parse_sheet(css: &str) -> Sheet {
    let mut sheet = Sheet::default();
    let mut cut = css.len().min(MAX_CSS_BYTES);
    while !css.is_char_boundary(cut) {
        cut -= 1;
    }
    let css = strip_comments(&css[..cut]);
    let mut selector_budget = MAX_SELECTORS;
    for block in css.split('}').take(MAX_RULES) {
        let Some((selectors, body)) = block.split_once('{') else {
            continue;
        };
        let mut targets = Targets::default();
        for selector in selectors.split(',') {
            if selector_budget == 0 {
                break;
            }
            selector_budget -= 1;
            targets.add(selector);
        }
        if !targets.any() {
            continue;
        }
        let declarations = declarations(body);
        if targets.page {
            for (name, value) in &declarations {
                match name.as_str() {
                    "size" => sheet.page_size = PageSize::parse(value).or(sheet.page_size),
                    "margin" => {
                        sheet.margin = value
                            .split_whitespace()
                            .next()
                            .and_then(parse_points)
                            .filter(|points| *points >= 0.0)
                            .or(sheet.margin);
                    }
                    _ => {}
                }
            }
        }
        if targets.body {
            apply(&mut sheet.body, &declarations);
        }
        if targets.para {
            apply(&mut sheet.para, &declarations);
        }
        for (rule, set) in sheet.headings.iter_mut().zip(targets.headings) {
            if set {
                apply(rule, &declarations);
            }
        }
        if selector_budget == 0 {
            break;
        }
    }
    sheet
}

fn strip_comments(css: &str) -> String {
    let mut out = String::with_capacity(css.len());
    let mut rest = css;
    while let Some(start) = rest.find("/*") {
        out.push_str(&rest[..start]);
        rest = rest[start + 2..]
            .find("*/")
            .map_or("", |end| &rest[start + 2 + end + 2..]);
    }
    out.push_str(rest);
    out
}

fn declarations(body: &str) -> Vec<(String, String)> {
    body.split(';')
        .take(MAX_DECLARATIONS)
        .filter_map(|declaration| {
            let (name, value) = declaration.split_once(':')?;
            let value = value.trim().trim_end_matches("!important").trim();
            Some((name.trim().to_ascii_lowercase(), value.to_owned()))
        })
        .collect()
}

fn apply(rule: &mut Rule, declarations: &[(String, String)]) {
    for (name, value) in declarations {
        match name.as_str() {
            "font-size" => rule.font_size = size(value).or(rule.font_size),
            "line-height" => {
                rule.line_height = line_height(value).or(rule.line_height);
            }
            "margin" => {
                let parts: Vec<&str> = value.split_whitespace().collect();
                let top = parts.first().copied().and_then(size);
                let bottom = match parts.len() {
                    3 | 4 => parts.get(2).copied().and_then(size),
                    _ => top,
                };
                rule.margin_top = top.or(rule.margin_top);
                rule.margin_bottom = bottom.or(rule.margin_bottom);
            }
            "margin-top" => rule.margin_top = size(value).or(rule.margin_top),
            "margin-bottom" => rule.margin_bottom = size(value).or(rule.margin_bottom),
            "color" => rule.color = parse_color(value).or(rule.color),
            "font-family" => rule.mono = Some(is_mono(value)),
            "columns" | "column-count" => {
                rule.columns = value
                    .split_whitespace()
                    .find_map(|part| part.parse::<usize>().ok())
                    .map(|count| count.clamp(1, 2))
                    .or(rule.columns);
            }
            "text-align" => {
                rule.text_align = Align::parse(value).or(rule.text_align);
            }
            "hyphens" | "-webkit-hyphens" => {
                rule.hyphens = Hyphens::parse(value).or(rule.hyphens);
            }
            "hanging-punctuation" => {
                rule.protrusion = parse_hanging_punctuation(value).or(rule.protrusion);
            }
            "microtype" | "-weavon-microtype" => {
                if let Some(enabled) = parse_bool_flag(value) {
                    rule.protrusion = Some(enabled);
                    rule.expansion = Some(enabled);
                }
            }
            _ => {}
        }
    }
}

fn parse_hanging_punctuation(value: &str) -> Option<bool> {
    let lower = value.trim().to_ascii_lowercase();
    if lower == "none" || lower == "false" || lower == "off" {
        return Some(false);
    }
    if lower.split_whitespace().any(|tok| {
        matches!(
            tok,
            "first" | "last" | "force-end" | "allow-end" | "auto" | "true" | "on"
        )
    }) {
        return Some(true);
    }
    None
}

pub(super) fn parse_bool_flag(value: &str) -> Option<bool> {
    match value.trim().to_ascii_lowercase().as_str() {
        "true" | "yes" | "on" | "1" | "auto" => Some(true),
        "false" | "no" | "off" | "0" | "none" => Some(false),
        _ => None,
    }
}

/// Reads a length or a relative size: `12pt`, `1.5em`, `120%`.
fn size(value: &str) -> Option<Size> {
    let value = value.trim().to_ascii_lowercase();
    if let Some(number) = value
        .strip_suffix("rem")
        .or_else(|| value.strip_suffix("em"))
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

fn line_height(value: &str) -> Option<f64> {
    match size(value) {
        Some(Size::Relative(factor)) => Some(factor),
        Some(Size::Points(_)) if value.trim().chars().all(|c| c.is_ascii_digit() || c == '.') => {
            value.trim().parse().ok()
        }
        _ => None,
    }
}

fn is_mono(family: &str) -> bool {
    let family = family.to_ascii_lowercase();
    ["mono", "courier", "consol", "menlo", "code"]
        .iter()
        .any(|word| family.contains(word))
}

/// The styles of a `style` attribute.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct InlineStyle {
    pub(super) color: Option<Rgb>,
    pub(super) background: Option<Rgb>,
    pub(super) bold: Option<bool>,
    pub(super) italic: Option<bool>,
    pub(super) mono: Option<bool>,
    pub(super) underline: bool,
    pub(super) strike: bool,
}

/// Parses a `style` attribute.
pub(super) fn inline_style(style: &str) -> InlineStyle {
    let mut out = InlineStyle::default();
    for (name, value) in declarations(style) {
        let lower = value.to_ascii_lowercase();
        match name.as_str() {
            "color" => out.color = parse_color(&value),
            "background" | "background-color" => {
                out.background = value.split_whitespace().find_map(parse_color);
            }
            "font-weight" => {
                out.bold = Some(
                    matches!(lower.as_str(), "bold" | "bolder")
                        || lower.parse::<u32>().is_ok_and(|weight| weight >= 600),
                );
            }
            "font-style" => out.italic = Some(lower == "italic" || lower == "oblique"),
            "font-family" => out.mono = Some(is_mono(&lower)),
            "text-decoration" | "text-decoration-line" => {
                out.underline |= lower.contains("underline");
                out.strike |= lower.contains("line-through");
            }
            _ => {}
        }
    }
    out
}

/// Parses a CSS color: `#rgb`, `#rrggbb`, `rgb(r, g, b)` or a common name.
pub(super) fn parse_color(value: &str) -> Option<Rgb> {
    let value = value.trim().to_ascii_lowercase();
    if let Some(hex) = value.strip_prefix('#') {
        let digits: Vec<f64> = hex
            .chars()
            .map(|c| c.to_digit(16).map(f64::from))
            .collect::<Option<_>>()?;
        return match digits[..] {
            [r, g, b] | [r, g, b, _] => Some([r / 15.0, g / 15.0, b / 15.0]),
            [r1, r2, g1, g2, b1, b2] | [r1, r2, g1, g2, b1, b2, _, _] => Some([
                (r1 * 16.0 + r2) / 255.0,
                (g1 * 16.0 + g2) / 255.0,
                (b1 * 16.0 + b2) / 255.0,
            ]),
            _ => None,
        };
    }
    if let Some(inner) = value
        .strip_prefix("rgba(")
        .or_else(|| value.strip_prefix("rgb("))
        .and_then(|rest| rest.strip_suffix(')'))
    {
        let parts: Vec<f64> = inner
            .split([',', ' ', '/'])
            .filter(|part| !part.is_empty())
            .take(3)
            .map(|part| match part.strip_suffix('%') {
                Some(percent) => percent.parse::<f64>().ok().map(|p| p / 100.0),
                None => part.parse::<f64>().ok().map(|v| v / 255.0),
            })
            .collect::<Option<_>>()?;
        let [r, g, b] = parts[..] else {
            return None;
        };
        return Some([r.clamp(0.0, 1.0), g.clamp(0.0, 1.0), b.clamp(0.0, 1.0)]);
    }
    let hex = match value.as_str() {
        "black" => "000000",
        "white" => "ffffff",
        "red" => "ff0000",
        "green" => "008000",
        "blue" => "0000ff",
        "yellow" => "ffff00",
        "orange" => "ffa500",
        "purple" => "800080",
        "gray" | "grey" => "808080",
        "silver" => "c0c0c0",
        "maroon" => "800000",
        "navy" => "000080",
        "teal" => "008080",
        "olive" => "808000",
        "lime" => "00ff00",
        "aqua" | "cyan" => "00ffff",
        "fuchsia" | "magenta" => "ff00ff",
        "pink" => "ffc0cb",
        "brown" => "a52a2a",
        _ => return None,
    };
    parse_color(&format!("#{hex}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_the_page_body_and_heading_rules() {
        let sheet = parse_sheet(
            "/* x */ @page { size: A4; margin: 2cm 1cm } body { font-size: 12pt; line-height: 1.5; columns: 2; color: #333 }\nh1, h2 { font-size: 2em; color: rgb(255, 0, 0); margin: 10pt 0 4pt }",
        );
        assert_eq!(sheet.page_size, Some(PageSize::A4));
        assert!((sheet.margin.unwrap_or(0.0) - 56.69).abs() < 0.01);
        assert_eq!(sheet.body.font_size, Some(Size::Points(12.0)));
        assert_eq!(sheet.body.line_height, Some(1.5));
        assert_eq!(sheet.body.columns, Some(2));
        assert_eq!(sheet.headings[1].font_size, Some(Size::Relative(2.0)));
        assert_eq!(sheet.headings[0].color, Some([1.0, 0.0, 0.0]));
        assert_eq!(sheet.headings[0].margin_bottom, Some(Size::Points(4.0)));
    }

    #[test]
    fn hostile_selector_lists_stay_linear() {
        // 100 000 selectors on one long declaration block.
        let selectors = vec!["p.x"; 100_000].join(",");
        let body = "color: red;".repeat(20_000);
        let css = format!("{selectors}, h2 {{ {body} font-size: 3em }} h3 {{ color: blue }}");
        let started = std::time::Instant::now();
        let sheet = parse_sheet(&css);
        assert!(started.elapsed() < std::time::Duration::from_secs(2));
        // The selector budget ends the sheet before `h2`.
        assert_eq!(sheet.headings[1], Rule::default());
        assert_eq!(sheet.headings[2], Rule::default());

        // Many unknown rules with large blocks are skipped without parsing.
        let rule = format!("div {{ {} }}", "margin: 1pt;".repeat(100));
        let css = format!("{}h1, H1, h1 {{ font-size: 20pt }}", rule.repeat(800));
        let sheet = parse_sheet(&css);
        assert_eq!(sheet.headings[0].font_size, Some(Size::Points(20.0)));
        assert_eq!(sheet.body, Rule::default());
    }

    #[test]
    fn the_style_sheet_size_is_bounded() {
        let mut css = " ".repeat(MAX_CSS_BYTES - 4);
        css.push_str("é body { color: red }");
        assert_eq!(parse_sheet(&css).body.color, None);
        let rules = "x { color: red } ".repeat(MAX_RULES);
        let sheet = parse_sheet(&format!("{rules}body {{ color: red }}"));
        assert_eq!(sheet.body.color, None);
        let declarations = "color: red;".repeat(MAX_DECLARATIONS);
        let sheet = parse_sheet(&format!("body {{ {declarations} line-height: 2 }}"));
        assert_eq!(sheet.body.line_height, None);
        assert_eq!(sheet.body.color, Some([1.0, 0.0, 0.0]));
    }

    #[test]
    fn parses_inline_styles_and_colors() {
        let style = inline_style(
            "color: navy; background-color: #ff0; font-weight: 700; font-style: italic; text-decoration: underline line-through",
        );
        assert_eq!(style.color, Some([0.0, 0.0, 128.0 / 255.0]));
        assert_eq!(style.background, Some([1.0, 1.0, 0.0]));
        assert_eq!(style.bold, Some(true));
        assert_eq!(style.italic, Some(true));
        assert!(style.underline && style.strike);
        assert_eq!(parse_color("nonsense"), None);
    }

    #[test]
    fn parses_typography_rules_for_body_paragraphs_and_headings() {
        let sheet = parse_sheet(
            "body { text-align: justify; hyphens: auto; microtype: on } \
             p { hyphens: manual; hanging-punctuation: none } \
             h1 { text-align: center }",
        );
        assert_eq!(sheet.body.text_align, Some(Align::Justify));
        assert_eq!(sheet.body.hyphens, Some(Hyphens::Auto));
        assert_eq!(sheet.body.protrusion, Some(true));
        assert_eq!(sheet.body.expansion, Some(true));
        assert_eq!(sheet.para.hyphens, Some(Hyphens::Manual));
        assert_eq!(sheet.para.protrusion, Some(false));
        assert_eq!(sheet.headings[0].text_align, Some(Align::Center));
    }
}

//! TeX math for the embedded engine.
//!
//! `weavon_math::layout_tex` lays out each formula with the glyph metrics of
//! the embedded fonts. The display list draws as glyphs of the embedded CID
//! fonts, filled rectangles (`re f`) and vector paths. A formula that does
//! not lay out falls back to a plain text form: symbol commands become
//! characters, `\frac{a}{b}` becomes `a/b`, and style commands keep only
//! their argument.

use std::borrow::Cow;
use std::fmt::Write as _;

use weavon_font::Direction;
use weavon_math::layout::{
    DisplayList, GlyphMetrics, MathFont, MathItem, MathMetrics, MathPathSeg,
};

use super::font::{Font, Fonts, Rgb};
use super::pdf::{Num, text_string};

/// Lays out TeX math for the embedded PDF engine, normalizing `\mathbf` so
/// bold identifiers render in upright bold roman (`Font::Bold`) rather than
/// bold-italic while preserving `\mathbfit`, `\boldsymbol`, and `\bm`.
pub(super) fn layout_tex(
    tex: &str,
    display: bool,
    max_depth: usize,
    fonts: &Fonts,
) -> Result<DisplayList, weavon_math::MathError> {
    let normalized = normalize_mathbf(tex);
    weavon_math::layout_tex(&normalized, display, max_depth, &FaceMetrics(fonts))
}

fn normalize_mathbf(tex: &str) -> Cow<'_, str> {
    if !tex.contains(r"\mathbf") {
        return Cow::Borrowed(tex);
    }
    let bytes = tex.as_bytes();
    let mut out = String::with_capacity(tex.len());
    let mut i = 0usize;
    let mut changed = false;
    while i < bytes.len() {
        if bytes[i] == b'\\'
            && bytes.get(i + 1..i + 7) == Some(b"mathbf")
            && !bytes.get(i + 7).is_some_and(u8::is_ascii_alphabetic)
        {
            let mut j = i + 7;
            while bytes.get(j).is_some_and(u8::is_ascii_whitespace) {
                j += 1;
            }
            if bytes.get(j) == Some(&b'{') {
                let (inner, after_len) = balanced_braces(&tex[j..]);
                if !inner.is_empty()
                    && inner
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || c.is_ascii_whitespace())
                {
                    out.push_str(r"\textbf{");
                    out.push_str(inner);
                    out.push('}');
                    i = j + after_len;
                    changed = true;
                    continue;
                }
            } else if let Some(&ch) = bytes.get(j)
                && ch.is_ascii_alphanumeric()
            {
                out.push_str(r"\textbf{");
                out.push(char::from(ch));
                out.push('}');
                i = j + 1;
                changed = true;
                continue;
            }
        }
        let ch = tex[i..].chars().next().unwrap_or(' ');
        out.push(ch);
        i += ch.len_utf8();
    }
    if changed {
        Cow::Owned(out)
    } else {
        Cow::Borrowed(tex)
    }
}

fn balanced_braces(s: &str) -> (&str, usize) {
    let mut depth = 0usize;
    let mut escaped = false;
    for (idx, c) in s.char_indices() {
        match c {
            _ if escaped => escaped = false,
            '\\' => escaped = true,
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return (s.get(1..idx).unwrap_or(""), idx + 1);
                }
            }
            _ => {}
        }
    }
    (s.get(1..).unwrap_or(""), s.len())
}

/// The glyph metrics of the embedded fonts for the math layout.
pub(super) struct FaceMetrics<'a>(pub(super) &'a Fonts);

impl MathMetrics for FaceMetrics<'_> {
    fn measure(&self, font: MathFont, text: &str, size_em: f64) -> GlyphMetrics {
        let style = font_for(font);
        if let Some((w, a, d)) = single_vector_symbol_metrics(self.0, text, style) {
            return GlyphMetrics {
                width: w * size_em,
                ascent: a * size_em,
                descent: d * size_em,
            };
        }
        let (text, _) = plain_math(self.0, text, style);
        let extent = self.0.extent(&text, style);
        GlyphMetrics {
            width: extent.width * size_em,
            ascent: extent.ascent * size_em,
            descent: extent.descent * size_em,
        }
    }
}

/// Returns the text style of a math font.
fn font_for(font: MathFont) -> Font {
    match font {
        MathFont::Italic => Font::Oblique,
        MathFont::Bold => Font::Bold,
        MathFont::BoldItalic => Font::BoldOblique,
        MathFont::Mono => Font::Mono,
        MathFont::Roman
        | MathFont::Sans
        | MathFont::Script
        | MathFont::Fraktur
        | MathFont::DoubleStruck => Font::Regular,
    }
}

/// Replaces each mathematical alphanumeric or operator character that no font
/// has with a visually matching fallback that the font chain covers, for
/// example `\u{211D}` with `R` and `\u{22C5}` (`\cdot`) with `\u{00B7}` (`·`).
fn plain_math<'t>(
    fonts: &Fonts,
    text: &'t str,
    font: Font,
) -> (Cow<'t, str>, Option<(char, char)>) {
    if text.chars().all(|c| c.is_ascii() || fonts.covers(c, font)) {
        return (Cow::Borrowed(text), None);
    }
    let mut out = String::with_capacity(text.len());
    let mut alphabet = None;
    for c in text.chars() {
        if fonts.covers(c, font) {
            out.push(c);
        } else if let Some(letter) = plain_letter(c).filter(|&l| fonts.covers(l, font)) {
            out.push(letter);
            alphabet.get_or_insert((c, letter));
        } else if let Some(fallback) =
            symbol_fallback(c).filter(|s| s.chars().all(|f| fonts.covers(f, font)))
        {
            out.push_str(fallback);
        } else {
            out.push(c);
        }
    }
    (Cow::Owned(out), alphabet)
}

/// Returns a visually faithful fallback string for a math symbol that the
/// bundled core fonts lack, used only when the active font chain does not
/// cover the original code point.
fn symbol_fallback(c: char) -> Option<&'static str> {
    Some(match c {
        // Centered dot operators (`\cdot`, `\centerdot`).
        '\u{22C5}' | '\u{2B1D}' => "\u{00B7}",
        // Midline ellipsis (`\cdots`, `\dotsb`, `\dotsi`, `\dotsm`).
        '\u{22EF}' => "\u{00B7}\u{00B7}\u{00B7}",
        // Tilde operator (`\sim`).
        '\u{223C}' => "~",
        // Divides (`\mid`).
        '\u{2223}' => "|",
        // Parallel (`\parallel`).
        '\u{2225}' => "\u{2016}",
        // Set minus (`\setminus`).
        '\u{2216}' => "\\",
        // Asterisk and star operators (`\ast`, `\star`).
        '\u{2217}' | '\u{22C6}' => "*",
        // Ring operator (`\circ`).
        '\u{2218}' => "\u{25E6}",
        // Triple and quadruple primes (`'''`, `''''`).
        '\u{2034}' => "\u{2032}\u{2032}\u{2032}",
        '\u{2057}' => "\u{2032}\u{2032}\u{2032}\u{2032}",
        // Medium mathematical space (`\medspace`).
        '\u{205F}' => "\u{2005}",
        // Black medium square (`\blacksquare`).
        '\u{25FC}' => "\u{25A0}",
        // Vertical / diagonal / double-stroke / misc symbol text fallbacks.
        '\u{2261}' => "\u{2261}",
        '\u{2248}' => "\u{2248}",
        _ => return None,
    })
}

fn single_vector_symbol_metrics(fonts: &Fonts, text: &str, style: Font) -> Option<(f64, f64, f64)> {
    let mut chars = text.chars();
    let c = chars.next()?;
    if chars.next().is_some() || fonts.covers(c, style) {
        return None;
    }
    vector_symbol_metrics(c)
}

fn vector_symbol_metrics(c: char) -> Option<(f64, f64, f64)> {
    Some(match c {
        '\u{2208}' | '\u{2209}' | '\u{220B}' => (0.62, 0.64, 0.04),
        '\u{2207}' => (0.70, 0.68, 0.02),
        '\u{2205}' => (0.68, 0.68, 0.02),
        '\u{2200}' | '\u{2203}' | '\u{2204}' => (0.66, 0.68, 0.02),
        '\u{222A}' | '\u{2227}' | '\u{2228}' => (0.64, 0.60, 0.02),
        '\u{2282}' | '\u{2283}' | '\u{2286}' | '\u{2287}' => (0.64, 0.60, 0.04),
        '\u{2295}' | '\u{2296}' | '\u{2297}' | '\u{2299}' => (0.72, 0.62, 0.04),
        '\u{22A5}' | '\u{27C2}' | '\u{22A4}' | '\u{22A2}' | '\u{22A3}' | '\u{22A8}' => {
            (0.68, 0.66, 0.02)
        }
        '\u{2220}' => (0.68, 0.62, 0.02),
        '\u{221D}' => (0.74, 0.56, 0.02),
        '\u{2245}' | '\u{2243}' => (0.68, 0.62, 0.02),
        '\u{21D2}' | '\u{21D0}' | '\u{21D4}' | '\u{21A6}' => (0.86, 0.58, 0.02),
        '\u{27E8}' | '\u{2329}' | '\u{27E9}' | '\u{232A}' => (0.38, 0.72, 0.14),
        '\u{2308}' | '\u{2309}' | '\u{230A}' | '\u{230B}' => (0.42, 0.72, 0.14),
        '\u{2234}' | '\u{2235}' => (0.62, 0.56, 0.02),
        '\u{22EE}' | '\u{22F1}' => (0.44, 0.66, 0.02),
        _ => return None,
    })
}

fn draw_vector_symbol(
    out: &mut String,
    c: char,
    (ox, oy): (f64, f64),
    size: f64,
    color: Rgb,
    artifact: bool,
) -> bool {
    if vector_symbol_metrics(c).is_none() {
        return false;
    }
    let [r, g, b] = color;
    let lw = (size * 0.068).max(0.35);
    let px = |u: f64| Num(ox + u * size);
    let py = |v: f64| Num(oy + v * size);
    if !artifact {
        let mut buf = [0u8; 4];
        let hex = text_string(c.encode_utf8(&mut buf));
        let _ = write!(out, "/Span << /ActualText {hex} >> BDC ");
    }
    let _ = write!(
        out,
        "q {} {} {} RG {} {} {} rg {} w 1 J 1 j ",
        Num(r),
        Num(g),
        Num(b),
        Num(r),
        Num(g),
        Num(b),
        Num(lw),
    );
    let circle = |out: &mut String, cx: f64, cy: f64, rad: f64| {
        let k = rad * 0.552_284_75;
        let _ = write!(
            out,
            "{} {} m {} {} {} {} {} {} c {} {} {} {} {} {} c {} {} {} {} {} {} c {} {} {} {} {} {} c S ",
            px(cx + rad),
            py(cy),
            px(cx + rad),
            py(cy + k),
            px(cx + k),
            py(cy + rad),
            px(cx),
            py(cy + rad),
            px(cx - k),
            py(cy + rad),
            px(cx - rad),
            py(cy + k),
            px(cx - rad),
            py(cy),
            px(cx - rad),
            py(cy - k),
            px(cx - k),
            py(cy - rad),
            px(cx),
            py(cy - rad),
            px(cx + k),
            py(cy - rad),
            px(cx + rad),
            py(cy - k),
            px(cx + rad),
            py(cy),
        );
    };
    let dot = |out: &mut String, cx: f64, cy: f64, rad: f64| {
        let k = rad * 0.552_284_75;
        let _ = write!(
            out,
            "{} {} m {} {} {} {} {} {} c {} {} {} {} {} {} c {} {} {} {} {} {} c {} {} {} {} {} {} c f ",
            px(cx + rad),
            py(cy),
            px(cx + rad),
            py(cy + k),
            px(cx + k),
            py(cy + rad),
            px(cx),
            py(cy + rad),
            px(cx - k),
            py(cy + rad),
            px(cx - rad),
            py(cy + k),
            px(cx - rad),
            py(cy),
            px(cx - rad),
            py(cy - k),
            px(cx - k),
            py(cy - rad),
            px(cx),
            py(cy - rad),
            px(cx + k),
            py(cy - rad),
            px(cx + rad),
            py(cy - k),
            px(cx + rad),
            py(cy),
        );
    };
    let draw_c_arc = |out: &mut String, x_open: f64, x_back: f64, y_bot: f64, y_top: f64| {
        let ym = 0.5 * (y_bot + y_top);
        let ry = 0.5 * (y_top - y_bot);
        let dx = x_open - x_back;
        let x_mid = x_back + dx * 0.48;
        let _ = write!(
            out,
            "{} {} m {} {} l {} {} {} {} {} {} c {} {} {} {} {} {} c {} {} l S ",
            px(x_open),
            py(y_top),
            px(x_mid),
            py(y_top),
            px(x_back),
            py(y_top),
            px(x_back),
            py(ym + ry * 0.55),
            px(x_back),
            py(ym),
            px(x_back),
            py(ym - ry * 0.55),
            px(x_back),
            py(y_bot),
            px(x_mid),
            py(y_bot),
            px(x_open),
            py(y_bot),
        );
    };
    match c {
        '\u{2208}' => {
            draw_c_arc(out, 0.52, 0.10, 0.06, 0.56);
            let _ = write!(
                out,
                "{} {} m {} {} l S ",
                px(0.11),
                py(0.31),
                px(0.50),
                py(0.31)
            );
        }
        '\u{2209}' => {
            draw_c_arc(out, 0.52, 0.10, 0.06, 0.56);
            let _ = write!(
                out,
                "{} {} m {} {} l S {} {} m {} {} l S ",
                px(0.11),
                py(0.31),
                px(0.50),
                py(0.31),
                px(0.46),
                py(0.64),
                px(0.14),
                py(-0.02),
            );
        }
        '\u{220B}' => {
            draw_c_arc(out, 0.10, 0.52, 0.06, 0.56);
            let _ = write!(
                out,
                "{} {} m {} {} l S ",
                px(0.12),
                py(0.31),
                px(0.51),
                py(0.31)
            );
        }
        '\u{2207}' => {
            let _ = write!(
                out,
                "{} {} m {} {} l {} {} l h S ",
                px(0.08),
                py(0.64),
                px(0.62),
                py(0.64),
                px(0.35),
                py(0.04),
            );
        }
        '\u{2205}' => {
            circle(out, 0.34, 0.34, 0.22);
            let _ = write!(
                out,
                "{} {} m {} {} l S ",
                px(0.54),
                py(0.64),
                px(0.14),
                py(0.04)
            );
        }
        '\u{2200}' => {
            let _ = write!(
                out,
                "{} {} m {} {} l {} {} l S {} {} m {} {} l S ",
                px(0.08),
                py(0.64),
                px(0.33),
                py(0.04),
                px(0.58),
                py(0.64),
                px(0.18),
                py(0.36),
                px(0.48),
                py(0.36),
            );
        }
        '\u{2203}' => {
            let _ = write!(
                out,
                "{} {} m {} {} l {} {} l {} {} l S {} {} m {} {} l S ",
                px(0.12),
                py(0.64),
                px(0.54),
                py(0.64),
                px(0.54),
                py(0.04),
                px(0.12),
                py(0.04),
                px(0.16),
                py(0.34),
                px(0.54),
                py(0.34),
            );
        }
        '\u{2204}' => {
            let _ = write!(
                out,
                "{} {} m {} {} l {} {} l {} {} l S {} {} m {} {} l S {} {} m {} {} l S ",
                px(0.12),
                py(0.64),
                px(0.54),
                py(0.64),
                px(0.54),
                py(0.04),
                px(0.12),
                py(0.04),
                px(0.16),
                py(0.34),
                px(0.54),
                py(0.34),
                px(0.48),
                py(0.68),
                px(0.16),
                py(0.00),
            );
        }
        '\u{222A}' => {
            let _ = write!(
                out,
                "{} {} m {} {} l {} {} {} {} {} {} c {} {} {} {} {} {} c {} {} l S ",
                px(0.10),
                py(0.56),
                px(0.10),
                py(0.24),
                px(0.10),
                py(0.08),
                px(0.20),
                py(0.04),
                px(0.32),
                py(0.04),
                px(0.44),
                py(0.04),
                px(0.54),
                py(0.08),
                px(0.54),
                py(0.24),
                px(0.54),
                py(0.56),
            );
        }
        '\u{2227}' => {
            let _ = write!(
                out,
                "{} {} m {} {} l {} {} l S ",
                px(0.10),
                py(0.06),
                px(0.32),
                py(0.56),
                px(0.54),
                py(0.06),
            );
        }
        '\u{2228}' => {
            let _ = write!(
                out,
                "{} {} m {} {} l {} {} l S ",
                px(0.10),
                py(0.56),
                px(0.32),
                py(0.06),
                px(0.54),
                py(0.56),
            );
        }
        '\u{2282}' => draw_c_arc(out, 0.54, 0.10, 0.08, 0.54),
        '\u{2283}' => draw_c_arc(out, 0.10, 0.54, 0.08, 0.54),
        '\u{2286}' => {
            draw_c_arc(out, 0.54, 0.10, 0.14, 0.56);
            let _ = write!(
                out,
                "{} {} m {} {} l S ",
                px(0.10),
                py(0.02),
                px(0.54),
                py(0.02)
            );
        }
        '\u{2287}' => {
            draw_c_arc(out, 0.10, 0.54, 0.14, 0.56);
            let _ = write!(
                out,
                "{} {} m {} {} l S ",
                px(0.10),
                py(0.02),
                px(0.54),
                py(0.02)
            );
        }
        '\u{2295}' => {
            circle(out, 0.36, 0.32, 0.25);
            let _ = write!(
                out,
                "{} {} m {} {} l S {} {} m {} {} l S ",
                px(0.12),
                py(0.32),
                px(0.60),
                py(0.32),
                px(0.36),
                py(0.08),
                px(0.36),
                py(0.56),
            );
        }
        '\u{2296}' => {
            circle(out, 0.36, 0.32, 0.25);
            let _ = write!(
                out,
                "{} {} m {} {} l S ",
                px(0.12),
                py(0.32),
                px(0.60),
                py(0.32)
            );
        }
        '\u{2297}' => {
            circle(out, 0.36, 0.32, 0.25);
            let _ = write!(
                out,
                "{} {} m {} {} l S {} {} m {} {} l S ",
                px(0.19),
                py(0.15),
                px(0.53),
                py(0.49),
                px(0.19),
                py(0.49),
                px(0.53),
                py(0.15),
            );
        }
        '\u{2299}' => {
            circle(out, 0.36, 0.32, 0.25);
            dot(out, 0.36, 0.32, 0.055);
        }
        '\u{22A5}' | '\u{27C2}' => {
            let _ = write!(
                out,
                "{} {} m {} {} l S {} {} m {} {} l S ",
                px(0.08),
                py(0.04),
                px(0.60),
                py(0.04),
                px(0.34),
                py(0.04),
                px(0.34),
                py(0.62),
            );
        }
        '\u{22A4}' => {
            let _ = write!(
                out,
                "{} {} m {} {} l S {} {} m {} {} l S ",
                px(0.08),
                py(0.62),
                px(0.60),
                py(0.62),
                px(0.34),
                py(0.04),
                px(0.34),
                py(0.62),
            );
        }
        '\u{22A2}' => {
            let _ = write!(
                out,
                "{} {} m {} {} l S {} {} m {} {} l S ",
                px(0.14),
                py(0.04),
                px(0.14),
                py(0.62),
                px(0.14),
                py(0.33),
                px(0.56),
                py(0.33),
            );
        }
        '\u{22A3}' => {
            let _ = write!(
                out,
                "{} {} m {} {} l S {} {} m {} {} l S ",
                px(0.54),
                py(0.04),
                px(0.54),
                py(0.62),
                px(0.12),
                py(0.33),
                px(0.54),
                py(0.33),
            );
        }
        '\u{22A8}' => {
            let _ = write!(
                out,
                "{} {} m {} {} l S {} {} m {} {} l S {} {} m {} {} l S ",
                px(0.12),
                py(0.04),
                px(0.12),
                py(0.62),
                px(0.12),
                py(0.44),
                px(0.56),
                py(0.44),
                px(0.12),
                py(0.22),
                px(0.56),
                py(0.22),
            );
        }
        '\u{2220}' => {
            let _ = write!(
                out,
                "{} {} m {} {} l {} {} l S ",
                px(0.56),
                py(0.58),
                px(0.10),
                py(0.04),
                px(0.58),
                py(0.04),
            );
        }
        '\u{221D}' => {
            let _ = write!(
                out,
                "{} {} m {} {} {} {} {} {} c {} {} {} {} {} {} c {} {} {} {} {} {} c {} {} {} {} {} {} c S ",
                px(0.64),
                py(0.48),
                px(0.50),
                py(0.48),
                px(0.42),
                py(0.12),
                px(0.24),
                py(0.12),
                px(0.12),
                py(0.12),
                px(0.08),
                py(0.22),
                px(0.08),
                py(0.30),
                px(0.08),
                py(0.38),
                px(0.12),
                py(0.48),
                px(0.24),
                py(0.48),
                px(0.42),
                py(0.48),
                px(0.50),
                py(0.12),
                px(0.64),
                py(0.12),
            );
        }
        '\u{2245}' => {
            let _ = write!(
                out,
                "{} {} m {} {} {} {} {} {} c S {} {} m {} {} l S {} {} m {} {} l S ",
                px(0.10),
                py(0.46),
                px(0.24),
                py(0.64),
                px(0.44),
                py(0.32),
                px(0.58),
                py(0.50),
                px(0.10),
                py(0.28),
                px(0.58),
                py(0.28),
                px(0.10),
                py(0.12),
                px(0.58),
                py(0.12),
            );
        }
        '\u{2243}' => {
            let _ = write!(
                out,
                "{} {} m {} {} {} {} {} {} c S {} {} m {} {} l S ",
                px(0.10),
                py(0.38),
                px(0.24),
                py(0.56),
                px(0.44),
                py(0.24),
                px(0.58),
                py(0.42),
                px(0.10),
                py(0.16),
                px(0.58),
                py(0.16),
            );
        }
        '\u{21D2}' => {
            let _ = write!(
                out,
                "{} {} m {} {} l S {} {} m {} {} l S {} {} m {} {} l {} {} l S ",
                px(0.08),
                py(0.39),
                px(0.68),
                py(0.39),
                px(0.08),
                py(0.21),
                px(0.68),
                py(0.21),
                px(0.56),
                py(0.52),
                px(0.78),
                py(0.30),
                px(0.56),
                py(0.08),
            );
        }
        '\u{21D0}' => {
            let _ = write!(
                out,
                "{} {} m {} {} l S {} {} m {} {} l S {} {} m {} {} l {} {} l S ",
                px(0.18),
                py(0.39),
                px(0.78),
                py(0.39),
                px(0.18),
                py(0.21),
                px(0.78),
                py(0.21),
                px(0.30),
                py(0.52),
                px(0.08),
                py(0.30),
                px(0.30),
                py(0.08),
            );
        }
        '\u{21D4}' => {
            let _ = write!(
                out,
                "{} {} m {} {} l S {} {} m {} {} l S {} {} m {} {} l {} {} l S {} {} m {} {} l {} {} l S ",
                px(0.18),
                py(0.39),
                px(0.68),
                py(0.39),
                px(0.18),
                py(0.21),
                px(0.68),
                py(0.21),
                px(0.30),
                py(0.52),
                px(0.08),
                py(0.30),
                px(0.30),
                py(0.08),
                px(0.56),
                py(0.52),
                px(0.78),
                py(0.30),
                px(0.56),
                py(0.08),
            );
        }
        '\u{21A6}' => {
            let _ = write!(
                out,
                "{} {} m {} {} l S {} {} m {} {} l S {} {} m {} {} l {} {} l S ",
                px(0.10),
                py(0.16),
                px(0.10),
                py(0.44),
                px(0.10),
                py(0.30),
                px(0.76),
                py(0.30),
                px(0.60),
                py(0.46),
                px(0.78),
                py(0.30),
                px(0.60),
                py(0.14),
            );
        }
        '\u{27E8}' | '\u{2329}' => {
            let _ = write!(
                out,
                "{} {} m {} {} l {} {} l S ",
                px(0.30),
                py(0.70),
                px(0.08),
                py(0.29),
                px(0.30),
                py(-0.12),
            );
        }
        '\u{27E9}' | '\u{232A}' => {
            let _ = write!(
                out,
                "{} {} m {} {} l {} {} l S ",
                px(0.08),
                py(0.70),
                px(0.30),
                py(0.29),
                px(0.08),
                py(-0.12),
            );
        }
        '\u{2308}' => {
            let _ = write!(
                out,
                "{} {} m {} {} l {} {} l S ",
                px(0.34),
                py(0.68),
                px(0.12),
                py(0.68),
                px(0.12),
                py(-0.10),
            );
        }
        '\u{2309}' => {
            let _ = write!(
                out,
                "{} {} m {} {} l {} {} l S ",
                px(0.08),
                py(0.68),
                px(0.30),
                py(0.68),
                px(0.30),
                py(-0.10),
            );
        }
        '\u{230A}' => {
            let _ = write!(
                out,
                "{} {} m {} {} l {} {} l S ",
                px(0.12),
                py(0.68),
                px(0.12),
                py(-0.10),
                px(0.34),
                py(-0.10),
            );
        }
        '\u{230B}' => {
            let _ = write!(
                out,
                "{} {} m {} {} l {} {} l S ",
                px(0.30),
                py(0.68),
                px(0.30),
                py(-0.10),
                px(0.08),
                py(-0.10),
            );
        }
        '\u{2234}' => {
            dot(out, 0.31, 0.48, 0.06);
            dot(out, 0.14, 0.14, 0.06);
            dot(out, 0.48, 0.14, 0.06);
        }
        '\u{2235}' => {
            dot(out, 0.14, 0.48, 0.06);
            dot(out, 0.48, 0.48, 0.06);
            dot(out, 0.31, 0.14, 0.06);
        }
        '\u{22EE}' => {
            dot(out, 0.22, 0.56, 0.055);
            dot(out, 0.22, 0.32, 0.055);
            dot(out, 0.22, 0.08, 0.055);
        }
        '\u{22F1}' => {
            dot(out, 0.08, 0.56, 0.055);
            dot(out, 0.22, 0.32, 0.055);
            dot(out, 0.36, 0.08, 0.055);
        }
        _ => {}
    }
    out.push_str("Q\n");
    if !artifact {
        out.push_str("EMC\n");
    }
    true
}

fn plain_letter(c: char) -> Option<char> {
    const LETTERS: &[u8; 52] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";
    let code = u32::from(c);
    match code {
        0x1D400..=0x1D6A3 => Some(char::from(LETTERS[((code - 0x1D400) % 52) as usize])),
        0x1D7CE..=0x1D7FF => char::from_digit((code - 0x1D7CE) % 10, 10),
        _ => {
            let letter = match c {
                '\u{2102}' | '\u{212D}' => 'C',
                '\u{210B}' | '\u{210C}' | '\u{210D}' => 'H',
                '\u{2110}' | '\u{2111}' => 'I',
                '\u{2112}' => 'L',
                '\u{2115}' => 'N',
                '\u{2119}' => 'P',
                '\u{211A}' => 'Q',
                '\u{211B}' | '\u{211C}' | '\u{211D}' => 'R',
                '\u{2124}' | '\u{2128}' => 'Z',
                '\u{212C}' => 'B',
                '\u{2130}' => 'E',
                '\u{2131}' => 'F',
                '\u{2133}' => 'M',
                '\u{210A}' => 'g',
                '\u{210E}' => 'h',
                '\u{212F}' => 'e',
                '\u{2134}' => 'o',
                _ => return None,
            };
            Some(letter)
        }
    }
}

/// Draws a display list with its origin at `(x, baseline)`. One em is
/// `size` points. When `artifact` is `false`, any substituted fallback glyph
/// preserves the original Unicode text in `/ActualText`.
pub(super) fn draw(
    list: &DisplayList,
    fonts: &mut Fonts,
    out: &mut String,
    (x, baseline): (f64, f64),
    size: f64,
    color: Rgb,
    artifact: bool,
) -> Option<(char, char)> {
    let mut alphabet = None;
    let [r, g, b] = color;
    let at = |px: f64, py: f64| (x + px * size, baseline - py * size);
    for item in &list.items {
        match item {
            MathItem::Glyph {
                x: gx,
                y: gy,
                size: glyph_size,
                stretch_y,
                font,
                text,
            } => {
                let style = font_for(*font);
                let mut chars = text.chars();
                if let Some(c) = chars.next()
                    && chars.next().is_none()
                    && !fonts.covers(c, style)
                    && draw_vector_symbol(out, c, at(*gx, *gy), glyph_size * size, color, artifact)
                {
                    continue;
                }
                let (rendered, fallback) = plain_math(fonts, text, style);
                alphabet = alphabet.or(fallback);
                let stretch = if stretch_y.is_finite() && *stretch_y > 0.0 {
                    *stretch_y
                } else {
                    1.0
                };
                if !artifact && rendered.as_ref() != text.as_str() {
                    fonts.show_with_actual(
                        out,
                        &rendered,
                        text,
                        style,
                        glyph_size * size,
                        color,
                        at(*gx, *gy),
                        Direction::Ltr,
                        stretch,
                    );
                } else {
                    fonts.show(
                        out,
                        &rendered,
                        style,
                        glyph_size * size,
                        color,
                        at(*gx, *gy),
                        Direction::Ltr,
                        stretch,
                    );
                }
            }
            MathItem::Rule {
                x: rx,
                y: ry,
                width,
                height,
            } => {
                let (left, top) = at(*rx, *ry);
                let _ = writeln!(
                    out,
                    "{} {} {} rg {} {} {} {} re f",
                    Num(r),
                    Num(g),
                    Num(b),
                    Num(left),
                    Num(top - height * size),
                    Num(width * size),
                    Num(height * size)
                );
            }
            MathItem::Path {
                x: px,
                y: py,
                scale_x,
                scale_y,
                segs,
                stroke_width,
            } => {
                let point = |sx: f64, sy: f64| at(px + sx * scale_x, py + sy * scale_y);
                match stroke_width {
                    Some(width) => {
                        let _ = write!(
                            out,
                            "{} {} {} RG {} w 1 J 1 j ",
                            Num(r),
                            Num(g),
                            Num(b),
                            Num(width * size)
                        );
                    }
                    None => {
                        let _ = write!(out, "{} {} {} rg ", Num(r), Num(g), Num(b));
                    }
                }
                let mut current = (0.0, 0.0);
                for seg in segs {
                    match *seg {
                        MathPathSeg::MoveTo(sx, sy) => {
                            current = (sx, sy);
                            let (ex, ey) = point(sx, sy);
                            let _ = write!(out, "{} {} m ", Num(ex), Num(ey));
                        }
                        MathPathSeg::LineTo(sx, sy) => {
                            current = (sx, sy);
                            let (ex, ey) = point(sx, sy);
                            let _ = write!(out, "{} {} l ", Num(ex), Num(ey));
                        }
                        MathPathSeg::QuadTo(cx, cy, sx, sy) => {
                            // A quadratic curve is a cubic curve with control
                            // points two thirds of the way to the control point.
                            let (ox, oy) = current;
                            let c1 = point(ox + 2.0 / 3.0 * (cx - ox), oy + 2.0 / 3.0 * (cy - oy));
                            let c2 = point(sx + 2.0 / 3.0 * (cx - sx), sy + 2.0 / 3.0 * (cy - sy));
                            let end = point(sx, sy);
                            current = (sx, sy);
                            write_curve(out, c1, c2, end);
                        }
                        MathPathSeg::CubicTo(x1, y1, x2, y2, sx, sy) => {
                            current = (sx, sy);
                            write_curve(out, point(x1, y1), point(x2, y2), point(sx, sy));
                        }
                        MathPathSeg::Close => out.push_str("h "),
                    }
                }
                out.push_str(if stroke_width.is_some() { "S\n" } else { "f\n" });
            }
        }
    }
    alphabet
}

fn write_curve(out: &mut String, (x1, y1): (f64, f64), (x2, y2): (f64, f64), (x, y): (f64, f64)) {
    let _ = write!(
        out,
        "{} {} {} {} {} {} c ",
        Num(x1),
        Num(y1),
        Num(x2),
        Num(y2),
        Num(x),
        Num(y)
    );
}

/// The deepest group nesting that the cleanup follows. Deeper groups become
/// their text with no commands.
const MAX_DEPTH: usize = 32;

/// Returns a readable text form of TeX math source.
pub(super) fn tex_to_text(source: &str) -> String {
    let mut out = String::new();
    clean(source, 0, &mut out);
    let mut text = String::with_capacity(out.len());
    for word in out.split_whitespace() {
        if !text.is_empty() {
            text.push(' ');
        }
        text.push_str(word);
    }
    text
}

fn clean(source: &str, depth: usize, out: &mut String) {
    if depth > MAX_DEPTH {
        out.extend(source.chars().filter(|c| !matches!(c, '{' | '}' | '\\')));
        return;
    }
    let mut rest = source;
    while let Some(c) = rest.chars().next() {
        let after = rest.get(c.len_utf8()..).unwrap_or("");
        match c {
            '\\' => {
                let (name, tail) = command(after);
                rest = tail;
                apply(name, &mut rest, depth, out);
            }
            '{' => {
                let (inner, tail) = group(rest);
                clean(inner, depth + 1, out);
                rest = tail;
            }
            '}' => rest = after,
            '^' | '_' => {
                let (argument, tail) = argument(after);
                rest = tail;
                let mut text = String::new();
                clean(argument, depth + 1, &mut text);
                script(c, text.trim(), out);
            }
            '~' | '&' => {
                out.push(' ');
                rest = after;
            }
            _ => {
                out.push(c);
                rest = after;
            }
        }
    }
}

/// Splits a command name from the text after a backslash.
fn command(text: &str) -> (&str, &str) {
    let letters = text
        .find(|c: char| !c.is_ascii_alphabetic())
        .unwrap_or(text.len());
    if letters > 0 {
        return text.split_at(letters);
    }
    match text.chars().next() {
        Some(c) => text.split_at(c.len_utf8()),
        None => ("", ""),
    }
}

/// Splits a balanced `{...}` group from text that starts with `{`. Returns
/// the inner text and the text after the group.
fn group(text: &str) -> (&str, &str) {
    let mut depth = 0usize;
    let mut escaped = false;
    for (index, c) in text.char_indices() {
        match c {
            _ if escaped => escaped = false,
            '\\' => escaped = true,
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return (
                        text.get(1..index).unwrap_or(""),
                        text.get(index + 1..).unwrap_or(""),
                    );
                }
            }
            _ => {}
        }
    }
    (text.get(1..).unwrap_or(""), "")
}

/// Splits one argument: a group, a command, or one character.
fn argument(text: &str) -> (&str, &str) {
    let text = text.trim_start();
    match text.chars().next() {
        Some('{') => group(text),
        Some('\\') => {
            let (name, _) = command(text.get(1..).unwrap_or(""));
            text.split_at_checked(1 + name.len()).unwrap_or((text, ""))
        }
        Some(c) => text.split_at_checked(c.len_utf8()).unwrap_or((text, "")),
        None => ("", ""),
    }
}

fn script(kind: char, text: &str, out: &mut String) {
    if kind == '^' {
        match text {
            "1" => return out.push('\u{B9}'),
            "2" => return out.push('\u{B2}'),
            "3" => return out.push('\u{B3}'),
            "'" | "\u{2032}" => return out.push('\''),
            _ => {}
        }
    }
    out.push(kind);
    if text.chars().count() <= 1 {
        out.push_str(text);
    } else {
        out.push('(');
        out.push_str(text);
        out.push(')');
    }
}

fn apply(name: &str, rest: &mut &str, depth: usize, out: &mut String) {
    let take = |rest: &mut &str| {
        let (argument, tail) = argument(rest);
        *rest = tail;
        let mut text = String::new();
        clean(argument, depth + 1, &mut text);
        text.trim().to_owned()
    };
    match name {
        "frac" | "dfrac" | "tfrac" | "cfrac" => {
            let numerator = take(rest);
            let denominator = take(rest);
            out.push_str(&wrap(&numerator));
            out.push('/');
            out.push_str(&wrap(&denominator));
        }
        "sqrt" => {
            if let Some(tail) = rest.trim_start().strip_prefix('[') {
                *rest = tail.split_once(']').map_or("", |(_, after)| after);
            }
            let radicand = take(rest);
            out.push_str("sqrt(");
            out.push_str(&radicand);
            out.push(')');
        }
        "text" | "textrm" | "textit" | "textbf" | "textsf" | "texttt" | "mathrm" | "mathit"
        | "mathbf" | "mathsf" | "mathtt" | "mathcal" | "mathbb" | "mathfrak" | "boldsymbol"
        | "bm" | "operatorname" | "mbox" | "hbox" | "emph" | "overline" | "underline" | "hat"
        | "bar" | "vec" | "tilde" | "dot" | "ddot" => out.push_str(&take(rest)),
        "left" | "right" | "big" | "Big" | "bigg" | "Bigg" | "bigl" | "bigr" | "Bigl" | "Bigr"
        | "displaystyle" | "textstyle" | "scriptstyle" | "limits" | "nolimits" | "!" => {}
        "," | ";" | ":" | " " | "quad" | "qquad" | "enspace" | "thinspace" | "\\" => out.push(' '),
        "{" | "}" | "%" | "$" | "&" | "#" | "_" | "|" => out.push_str(name),
        _ => match symbol(name) {
            Some(text) => out.push_str(text),
            None if name.is_empty() => {}
            None => {
                if out.chars().last().is_some_and(char::is_alphanumeric) {
                    out.push(' ');
                }
                out.push_str(name);
                if rest.chars().next().is_some_and(char::is_alphanumeric) {
                    out.push(' ');
                }
            }
        },
    }
}

fn wrap(text: &str) -> String {
    if text.chars().count() <= 1 || text.chars().all(char::is_alphanumeric) {
        text.to_owned()
    } else {
        format!("({text})")
    }
}

fn symbol(name: &str) -> Option<&'static str> {
    Some(match name {
        "cdot" | "cdotp" => "\u{B7}",
        "times" => "\u{D7}",
        "div" => "\u{F7}",
        "pm" => "\u{B1}",
        "mp" => "-+",
        "lt" | "less" => " < ",
        "gt" | "greater" => " > ",
        "le" | "leq" => " \u{2264} ",
        "ge" | "geq" => " \u{2265} ",
        "ne" | "neq" => " \u{2260} ",
        "approx" => " \u{2248} ",
        "sim" => " ~ ",
        "equiv" => " \u{2261} ",
        "to" | "rightarrow" | "longrightarrow" => " \u{2192} ",
        "leftarrow" | "gets" | "longleftarrow" => " \u{2190} ",
        "leftrightarrow" => " \u{2194} ",
        "Rightarrow" | "implies" => " \u{21D2} ",
        "Leftarrow" => " \u{21D0} ",
        "Leftrightarrow" | "iff" => " \u{21D4} ",
        "infty" => "\u{221E}",
        "sum" => "\u{2211}",
        "prod" => "\u{220F}",
        "int" => "\u{222B}",
        "partial" => "\u{2202}",
        "nabla" => "\u{2207}",
        "in" => "\u{2208}",
        "notin" => "\u{2209}",
        "forall" => "\u{2200}",
        "exists" => "\u{2203}",
        "emptyset" | "varnothing" => "\u{2205}",
        "ldots" | "dots" | "cdots" | "dotsc" | "dotsb" => "\u{2026}",
        "circ" | "degree" => "\u{B0}",
        "prime" => "'",
        "neg" | "lnot" => "\u{AC}",
        "langle" => "<",
        "rangle" => ">",
        "vert" | "lvert" | "rvert" | "mid" => "|",
        "Vert" | "lVert" | "rVert" => "||",
        "ast" | "star" => "*",
        "land" | "wedge" => "\u{2227}",
        "lor" | "vee" => "\u{2228}",
        "cap" => "\u{2229}",
        "cup" => "\u{222A}",
        "mu" => "\u{B5}",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lays_out_with_the_embedded_fonts_and_draws_vector_operators() {
        let mut fonts = Fonts::core().unwrap();
        let list =
            weavon_math::layout_tex(r"\frac{a}{\sqrt{b}}", true, 64, &FaceMetrics(&fonts)).unwrap();
        assert!(list.width > 0.0);
        let mut out = String::new();
        draw(
            &list,
            &mut fonts,
            &mut out,
            (10.0, 100.0),
            10.0,
            [0.0; 3],
            false,
        );
        assert!(out.contains(" re f"), "{out}");
        assert!(out.contains(" Tj") || out.contains(" TJ"), "{out}");
        assert!(out.contains(" m ") && out.contains(" l "), "{out}");
        assert_eq!(plain_letter('\u{211D}'), Some('R'));
        assert_eq!(plain_letter('\u{1D44E}'), Some('a'));
    }

    #[test]
    fn writes_common_math_as_text() {
        assert_eq!(tex_to_text(r"\frac{a+b}{2}"), "(a+b)/2");
        assert_eq!(
            tex_to_text(r"x^2 + y_{ij} \le \sqrt{z}"),
            "x\u{B2} + y_(ij) \u{2264} sqrt(z)"
        );
        assert_eq!(tex_to_text(r"\alpha \cdot \mathbf{v}"), "alpha \u{B7} v");
        assert_eq!(tex_to_text(r"a \less b"), "a < b");
        assert_eq!(tex_to_text(r"a \greater b"), "a > b");
        assert_eq!(tex_to_text(r"a \lt b"), "a < b");
        assert_eq!(tex_to_text(r"a \gt b"), "a > b");
        assert_eq!(tex_to_text(r"\sin x"), "sin x");
    }

    #[test]
    fn renders_cdot_less_greater_and_common_operators_without_missing_glyphs() {
        let mut fonts = Fonts::core().unwrap();
        let formulas = [
            r"a \less b",
            r"a \greater b",
            r"a \lt b",
            r"a \gt b",
            r"a \cdot b",
            r"a \cdotp b",
            r"a + \cdots + b",
            r"a + \ldots + b",
            r"a \times b \div c \pm d",
            r"a \le b \ge c \ne d \approx e \equiv f \sim g",
            r"a \to b \leftarrow c \leftrightarrow d",
            r"a \mid b \parallel c \setminus d \ast e \star f \circ g \bullet h",
            r"\sum \prod \int \partial \infty \cap \neg",
        ];
        let mut out = String::new();
        for tex in formulas {
            let list = weavon_math::layout_tex(tex, false, 64, &FaceMetrics(&fonts))
                .unwrap_or_else(|e| panic!("failed to layout {tex}: {e:?}"));
            assert!(list.width > 0.0, "{tex}");
            draw(
                &list,
                &mut fonts,
                &mut out,
                (10.0, 100.0),
                10.0,
                [0.0; 3],
                false,
            );
        }
        let mut context = weavon_core::Context::pure();
        fonts.report(&mut context);
        assert!(
            context.diagnostics().is_empty(),
            "expected no missing glyph diagnostics, got: {:?}",
            context.diagnostics()
        );
        // `\cdot` preserves U+22C5 in `/ActualText` while drawing U+00B7 (`·`).
        assert!(
            out.contains("/Span << /ActualText <FEFF22C5> >> BDC "),
            "{out}"
        );
        // Artifact mode omits `/Span << /ActualText ... >> BDC`.
        let list = weavon_math::layout_tex(r"a \cdot b", false, 64, &FaceMetrics(&fonts)).unwrap();
        let mut artifact_out = String::new();
        draw(
            &list,
            &mut fonts,
            &mut artifact_out,
            (10.0, 100.0),
            10.0,
            [0.0; 3],
            true,
        );
        assert!(!artifact_out.contains("/ActualText"), "{artifact_out}");
    }

    #[test]
    fn stops_at_deep_groups() {
        let deep = format!("{}x{}", "{".repeat(10_000), "}".repeat(10_000));
        assert_eq!(tex_to_text(&deep), "x");
    }

    #[test]
    fn renders_set_calculus_vector_symbols_and_upright_mathbf() {
        let mut fonts = Fonts::core().unwrap();
        let formulas = [
            r"x \in A \notin B \ni c",
            r"\nabla f = 0",
            r"A \cap B = \emptyset",
            r"\forall x \exists y (x \cup y \subseteq Z)",
            r"p \land q \lor r \Rightarrow s \Leftrightarrow t",
            r"u \oplus v \otimes w \perp n",
            r"x \mapsto f(x)",
        ];
        let mut out = String::new();
        for tex in formulas {
            let list = layout_tex(tex, false, 64, &fonts)
                .unwrap_or_else(|e| panic!("failed to layout {tex}: {e:?}"));
            assert!(list.width > 0.0, "{tex}");
            draw(
                &list,
                &mut fonts,
                &mut out,
                (10.0, 100.0),
                10.0,
                [0.0; 3],
                false,
            );
        }
        let mut ctx = weavon_core::Context::pure();
        fonts.report(&mut ctx);
        assert!(
            ctx.diagnostics().is_empty(),
            "expected no missing-glyph warnings, got: {:?}",
            ctx.diagnostics()
        );
        for hex in [
            "<FEFF2208>",
            "<FEFF2207>",
            "<FEFF2205>",
            "<FEFF2200>",
            "<FEFF2203>",
        ] {
            assert!(
                out.contains(&format!("/Span << /ActualText {hex} >> BDC ")),
                "missing ActualText {hex} in {out}"
            );
        }

        // `\mathbf{A}` renders in upright bold roman (`MathFont::Bold`), not bold-italic.
        let bold_list = layout_tex(r"\mathbf{A}", false, 64, &fonts).unwrap();
        let has_upright_bold = bold_list.items.iter().any(|item| {
            matches!(
                item,
                MathItem::Glyph {
                    font: MathFont::Bold,
                    text,
                    ..
                } if text == "A"
            )
        });
        assert!(
            has_upright_bold,
            "expected upright bold A: {:?}",
            bold_list.items
        );

        let boldit_list = layout_tex(r"\mathbfit{A}", false, 64, &fonts).unwrap();
        let has_bold_italic = boldit_list.items.iter().any(|item| {
            matches!(
                item,
                MathItem::Glyph {
                    font: MathFont::BoldItalic,
                    text,
                    ..
                } if text == "A"
            )
        });
        assert!(
            has_bold_italic,
            "expected bold-italic A for \\mathbfit: {:?}",
            boldit_list.items
        );
    }
}

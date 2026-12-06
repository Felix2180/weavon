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
use super::pdf::Num;

/// The glyph metrics of the embedded fonts for the math layout.
pub(super) struct FaceMetrics<'a>(pub(super) &'a Fonts);

impl MathMetrics for FaceMetrics<'_> {
    fn measure(&self, font: MathFont, text: &str, size_em: f64) -> GlyphMetrics {
        let style = font_for(font);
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
        _ => return None,
    })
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
}

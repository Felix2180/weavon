//! Tests of the SVG renderer through the public `to_svg` function.

use weavon_ast::MathType::{self, DisplayMath, InlineMath};

use crate::{MathError, to_mathml, to_svg};

const DEPTH: usize = 128;

fn svg(kind: MathType, tex: &str) -> String {
    match to_svg(kind, tex, DEPTH) {
        Ok(svg) => {
            check_xml(&svg).unwrap_or_else(|e| panic!("{tex}: {e}\n{svg}"));
            check_numbers(&svg).unwrap_or_else(|e| panic!("{tex}: {e}\n{svg}"));
            svg
        }
        Err(err) => panic!("{tex}: {err:?}"),
    }
}

/// Checks that `xml` is one well-formed element: balanced tags, quoted
/// attributes, and no raw `<`, `>` or `&` in text or attribute values.
fn check_xml(xml: &str) -> Result<(), String> {
    let mut stack: Vec<&str> = Vec::new();
    let mut rest = xml;
    let mut roots = 0;
    while !rest.is_empty() {
        if let Some(tag) = rest.strip_prefix('<') {
            let end = tag.find('>').ok_or("unclosed tag")?;
            let body = &tag[..end];
            rest = &tag[end + 1..];
            if let Some(name) = body.strip_prefix('/') {
                if stack.pop() != Some(name) {
                    return Err(format!("unbalanced </{name}>"));
                }
                continue;
            }
            let self_closing = body.ends_with('/');
            let body = body.trim_end_matches('/');
            let (name, mut attrs) = body.split_once(' ').unwrap_or((body, ""));
            if name.is_empty() || !name.chars().all(|c| c.is_ascii_alphanumeric()) {
                return Err(format!("bad tag name {name:?}"));
            }
            if stack.is_empty() {
                roots += 1;
            }
            while !attrs.trim().is_empty() {
                let (key, value) = attrs
                    .trim_start()
                    .split_once("=\"")
                    .ok_or(format!("bad attribute in {body:?}"))?;
                if !key
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == ':')
                {
                    return Err(format!("bad attribute name {key:?}"));
                }
                let close = value.find('"').ok_or("unquoted attribute")?;
                check_text(&value[..close])?;
                attrs = &value[close + 1..];
            }
            if !self_closing {
                stack.push(name);
            }
        } else {
            let end = rest.find('<').unwrap_or(rest.len());
            if stack.is_empty() {
                return Err("text outside the root".into());
            }
            check_text(&rest[..end])?;
            rest = &rest[end..];
        }
    }
    if !stack.is_empty() || roots != 1 {
        return Err(format!("open elements {stack:?}, {roots} roots"));
    }
    Ok(())
}

fn check_text(text: &str) -> Result<(), String> {
    if text.contains(['<', '>', '"']) {
        return Err(format!("raw markup in {text:?}"));
    }
    if text
        .chars()
        .any(|c| c < ' ' && !matches!(c, '\t' | '\n' | '\r'))
    {
        return Err(format!("control character in {text:?}"));
    }
    let mut parts = text.split('&');
    parts.next();
    for part in parts {
        let entity = part.split(';').next().unwrap_or_default();
        let known = matches!(entity, "amp" | "lt" | "gt" | "quot" | "#39")
            || entity
                .strip_prefix('#')
                .is_some_and(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()));
        if !known || !part.contains(';') {
            return Err(format!("bad entity in {text:?}"));
        }
    }
    Ok(())
}

/// Checks that each attribute value is a finite number in plain notation,
/// or a word.
fn check_numbers(svg: &str) -> Result<(), String> {
    for tag in svg.split('<').skip(1).filter(|t| !t.starts_with('/')) {
        let head = tag.split('>').next().unwrap_or_default();
        let parts: Vec<&str> = head.split('"').collect();
        for pair in parts.chunks(2) {
            let [key, value] = pair else { continue };
            // The accessible name holds the TeX source, such as `\infty`.
            if key.ends_with("aria-label=") {
                continue;
            }
            if value.contains("NaN") || value.contains("inf") {
                return Err(format!("{value:?} in <{head}>"));
            }
            let chars: Vec<char> = value.chars().collect();
            for w in chars.windows(3) {
                if w[0].is_ascii_digit()
                    && matches!(w[1], 'e' | 'E')
                    && (w[2].is_ascii_digit() || matches!(w[2], '+' | '-'))
                {
                    return Err(format!("exponent in {value:?}"));
                }
            }
        }
    }
    Ok(())
}

/// The value of attribute `name` in the first tag that holds it.
fn attr<'a>(svg: &'a str, name: &str) -> Option<&'a str> {
    let key = format!(" {name}=\"");
    let start = svg.find(&key)? + key.len();
    svg[start..].split('"').next()
}

/// Each glyph run: its text, `x`, `y` and font size in user units.
fn glyphs(svg: &str) -> Vec<(String, f64, f64, f64)> {
    svg.split("<text")
        .skip(1)
        .map(|part| {
            let (head, rest) = part.split_once('>').unwrap_or_default();
            let text = rest.split("</text>").next().unwrap_or_default().to_string();
            let num = |name| attr(head, name).and_then(|v| v.parse().ok());
            let size = num("font-size").unwrap_or(1000.0);
            (text, num("x").unwrap_or(0.0), num("y").unwrap_or(0.0), size)
        })
        .collect()
}

fn glyph(svg: &str, text: &str) -> (f64, f64, f64) {
    glyphs(svg)
        .into_iter()
        .find(|(t, ..)| t == text)
        .map(|(_, x, y, size)| (x, y, size))
        .unwrap_or_else(|| panic!("no glyph {text:?} in {svg}"))
}

fn em(value: &str) -> f64 {
    value
        .trim_end_matches("em")
        .parse()
        .unwrap_or_else(|_| panic!("bad em value {value:?}"))
}

#[test]
fn the_root_element_has_the_accessible_and_sizing_attributes() {
    let inline = svg(InlineMath, "x^2");
    assert!(inline.starts_with(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" class=\"math inline\" role=\"img\" aria-label=\"x^2\""
    ));
    assert!(inline.contains("<title>x^2</title>"));
    assert!(inline.contains("fill=\"currentColor\" stroke=\"currentColor\""));
    assert!(inline.ends_with("</svg>"));
    let width = em(attr(&inline, "width").unwrap());
    let height = em(attr(&inline, "height").unwrap());
    assert!(width > 0.5 && height > 0.5, "{width} {height}");
    let view: Vec<f64> = attr(&inline, "viewBox")
        .unwrap()
        .split(' ')
        .map(|v| v.parse().unwrap())
        .collect();
    assert_eq!(view, [0.0, 0.0, width * 1000.0, height * 1000.0]);
    let style = attr(&inline, "style").unwrap();
    let align = em(style
        .strip_prefix("vertical-align:")
        .and_then(|s| s.split(';').next())
        .unwrap());
    assert!(align < 0.0 && align > -height, "{style}");

    let display = svg(DisplayMath, "x^2");
    assert!(display.contains("class=\"math display\""));
    // `x` is italic and `2` upright.
    assert!(display.contains("font-style=\"italic\">x</text>"));
    assert!(display.contains("font-size=\"700\">2</text>"));
}

#[test]
fn the_output_is_deterministic() {
    let tex = r"\int_0^\infty e^{-x^2}\,dx = \frac{\sqrt{\pi}}{2}";
    assert_eq!(svg(DisplayMath, tex), svg(DisplayMath, tex));
}

#[test]
fn fractions_draw_a_bar_and_binomials_do_not() {
    let frac = svg(InlineMath, r"\frac{a}{b}");
    assert_eq!(frac.matches("<line").count(), 1);
    let (ax, ay, a_size) = glyph(&frac, "a");
    let (bx, by, _) = glyph(&frac, "b");
    assert!(ay < by, "the numerator is above the denominator");
    assert!((ax - bx).abs() < 60.0, "both parts are centred");
    assert_eq!(a_size, 700.0, "a text-style fraction uses script size");
    let display = svg(DisplayMath, r"\frac{a}{b}");
    assert_eq!(glyph(&display, "a").2, 1000.0);

    let binom = svg(DisplayMath, r"\binom{n}{k}");
    assert!(!binom.contains("<line"));
    assert!(glyph(&binom, "n").1 < glyph(&binom, "k").1);
}

#[test]
fn roots_draw_a_radical_sign_and_an_index() {
    let sqrt = svg(InlineMath, r"\sqrt{x+1}");
    assert_eq!(sqrt.matches("<path").count(), 1);
    assert!(sqrt.contains(">+</text>") && sqrt.contains(">1</text>"));
    let root = svg(InlineMath, r"\sqrt[3]{y}");
    let (ix, iy, size) = glyph(&root, "3");
    let (yx, yy, _) = glyph(&root, "y");
    assert_eq!(size, 500.0);
    assert!(ix < yx && iy < yy);
}

#[test]
fn scripts_sit_above_and_below_the_base() {
    let out = svg(InlineMath, "x_i^2");
    let (xx, xy, _) = glyph(&out, "x");
    let (ix, iy, isize) = glyph(&out, "i");
    let (sx, sy, ssize) = glyph(&out, "2");
    assert_eq!((isize, ssize), (700.0, 700.0));
    assert!(sy < xy && iy > xy, "superscript up, subscript down");
    assert!(ix > xx && sx > xx);
    assert!(
        (sx - ix).abs() < 120.0,
        "both scripts start at the base end"
    );
    let euler = svg(InlineMath, r"e^{i\pi}+1=0");
    assert!(euler.contains(">\u{3c0}</text>"));
    // A script of a script is smaller still.
    let nested = svg(InlineMath, "x^{y^z}");
    assert_eq!(glyph(&nested, "z").2, 500.0);
}

#[test]
fn large_operators_take_limits_in_display_style_only() {
    let tex = r"\sum_{i=1}^n i^2";
    let display = svg(DisplayMath, tex);
    let (sum_x, sum_y, size) = glyph(&display, "\u{2211}");
    let (n_x, n_y, _) = glyph(&display, "n");
    assert_eq!(size, 1400.0);
    assert!((n_x - sum_x).abs() < 1.0, "the upper limit is centred");
    assert!(n_y < sum_y - 500.0, "the upper limit is above");
    let inline = svg(InlineMath, tex);
    let (sum_x, _, size) = glyph(&inline, "\u{2211}");
    let (n_x, ..) = glyph(&inline, "n");
    assert_eq!(size, 1000.0);
    assert!(n_x > sum_x + 300.0, "the upper limit is at the side");

    let integral = svg(DisplayMath, r"\int_0^\infty e^{-x^2}\,dx");
    assert!(integral.contains(">\u{222b}</text>") && integral.contains(">\u{221e}</text>"));
    let (int_x, ..) = glyph(&integral, "\u{222b}");
    assert!(
        glyph(&integral, "0").0 > int_x,
        "an integral keeps side scripts"
    );
    let lim = svg(DisplayMath, r"\lim_{x\to 0} f(x)");
    assert!((glyph(&lim, "lim").0 - glyph(&lim, "\u{2192}").0).abs() < 50.0);
    assert!(!lim.contains("font-style=\"italic\">lim"));
}

#[test]
fn accents_stretch_over_the_body() {
    let hat = svg(InlineMath, r"\hat{x}");
    assert_eq!(hat.matches("<path").count(), 1);
    let bar = svg(InlineMath, r"\overline{a+b}");
    let x1: f64 = attr(&bar, "x1").unwrap().parse().unwrap();
    let x2: f64 = attr(&bar, "x2").unwrap().parse().unwrap();
    assert!(x2 - x1 > 1500.0, "the line covers a+b: {x1} {x2}");
    let (_, line_y) = (0, attr(&bar, "y1").unwrap().parse::<f64>().unwrap());
    assert!(line_y < glyph(&bar, "a").1 - 400.0);
    let under = svg(InlineMath, r"\underbrace{a+b}_{n}");
    assert!(
        glyph(&under, "n").1 > glyph(&under, "a").1,
        "the label is below"
    );
    for tex in [
        r"\vec{v}",
        r"\tilde{n}",
        r"\dot{x}",
        r"\ddot{x}",
        r"\bar{x}",
        r"\acute{e}",
        r"\breve{a}",
        r"\mathring{A}",
        r"\check{c}",
        r"\overrightarrow{AB}",
        r"\overleftarrow{AB}",
        r"\underline{x}",
        r"\widehat{xyz}",
        r"\overbrace{a+b}^{2}",
        r"\dddot{x}",
        r"\grave{a}",
        r"\utilde{x}",
        r"\overparen{ab}",
        r"\underbracket{ab}",
    ] {
        svg(InlineMath, tex);
    }
}

#[test]
fn left_and_right_delimiters_grow_with_the_content() {
    let small = svg(InlineMath, "(x)");
    assert!(small.contains(">(</text>") && !small.contains("<path"));
    let big = svg(DisplayMath, r"\left(\frac{a}{b}\right)");
    assert_eq!(big.matches("<path").count(), 2);
    let tall = svg(
        DisplayMath,
        r"\left\{\frac{\frac{a}{b}}{c}\middle| x\right\rangle",
    );
    assert_eq!(tall.matches("<path").count(), 2);
    assert_eq!(
        tall.matches("<line").count(),
        3,
        "two fraction bars and the bar"
    );
    for tex in [
        r"\left[x\right]",
        r"\left\lfloor\frac{a}{b}\right\rfloor",
        r"\left\lceil\frac{a}{b}\right\rceil",
        r"\left\|\frac{a}{b}\right\|",
        r"\left|\frac{a}{b}\right|",
        r"\left.\frac{a}{b}\right|_0",
        r"\big( \Big[ \bigg\{ \Bigg| x",
        r"\left\llbracket \frac{a}{b} \right\rrbracket",
    ] {
        svg(DisplayMath, tex);
    }
}

#[test]
fn matrices_place_each_cell_in_its_row_and_column() {
    let m = svg(DisplayMath, r"\begin{pmatrix} a & b \\ c & d \end{pmatrix}");
    let (ax, ay, _) = glyph(&m, "a");
    let (bx, by, _) = glyph(&m, "b");
    let (cx, cy, _) = glyph(&m, "c");
    let (dx, dy, _) = glyph(&m, "d");
    assert!((ay - by).abs() < 1.0 && (cy - dy).abs() < 1.0);
    assert!((ax - cx).abs() < 60.0 && (bx - dx).abs() < 60.0);
    assert!(ax < bx && ay < cy);
    assert_eq!(m.matches("<path").count(), 2, "two tall parentheses");

    let cases = svg(
        DisplayMath,
        r"f(x) = \begin{cases} 1 & x > 0 \\ -1 & \text{otherwise} \end{cases}",
    );
    assert!(cases.contains(">otherwise</text>"));
    assert!(cases.matches("<path").count() >= 1, "a tall brace");
    let aligned = svg(
        DisplayMath,
        r"\begin{aligned} a &= b + c \\ d &= e \end{aligned}",
    );
    let (eq1, ..) = glyph(&aligned, "=");
    assert!(glyph(&aligned, "a").0 < eq1);
    for tex in [
        r"\begin{bmatrix} 1 & 0 \\ 0 & 1 \end{bmatrix}",
        r"\begin{vmatrix} a & b \\ c & d \end{vmatrix}",
        r"\begin{array}{rl} a & b \\ cc & d \end{array}",
        r"\begin{matrix} \end{matrix}",
        r"\sum_{\substack{0<i<m \\ 0<j<n}} P(i,j)",
    ] {
        svg(DisplayMath, tex);
    }
}

#[test]
fn boxes_phantoms_and_spaces_take_their_room() {
    let boxed = svg(InlineMath, r"\boxed{x}");
    assert_eq!(boxed.matches("<rect").count(), 1);
    let phantom = svg(InlineMath, r"\phantom{xxx}y");
    assert!(!phantom.contains(">x</text>"));
    let plain = svg(InlineMath, "y");
    let width = |s: &str| em(attr(s, "width").unwrap());
    assert!(width(&phantom) > width(&plain) + 1.0);
    assert!(width(&svg(InlineMath, r"a\quad b")) > width(&svg(InlineMath, "ab")) + 0.9);
    let cancel = svg(InlineMath, r"\xcancel{x}");
    assert_eq!(cancel.matches("<line").count(), 2);
}

#[test]
fn macros_symbols_and_alphabets_render() {
    let macro_ = svg(InlineMath, r"\newcommand{\f}[1]{#1^2}\f{z}");
    assert_eq!(glyph(&macro_, "2").2, 700.0);
    assert!(macro_.contains(">z</text>"));
    let greek = svg(InlineMath, r"\alpha + \Gamma \leq \infty");
    for c in ["\u{3b1}", "\u{393}", "\u{2264}", "\u{221e}"] {
        assert!(greek.contains(&format!(">{c}</text>")), "{c}");
    }
    assert!(svg(InlineMath, "\u{3b2} \u{2264} 1").contains(">\u{2264}</text>"));
    assert!(svg(InlineMath, r"\mathbb{R}").contains(">\u{211d}</text>"));
    assert!(svg(InlineMath, r"\mathfrak{g}").contains(">\u{1d524}</text>"));
    assert!(svg(InlineMath, r"\mathbf{x}").contains("font-weight=\"bold\">x</text>"));
    assert!(svg(InlineMath, r"\mathtt{x}").contains("font-family=\"monospace\">x</text>"));
    assert!(svg(InlineMath, r"\mathsf{x}").contains("font-family=\"sans-serif\">x</text>"));
    assert!(svg(InlineMath, r"\mathrm{d}x").contains(">d</text>"));
    assert!(svg(InlineMath, r"\text{a b}").contains(">a\u{a0}b</text>"));
    assert!(svg(InlineMath, r"\textbf{a}").contains("font-weight=\"bold\">a</text>"));
    let sin = svg(InlineMath, r"\sin x");
    assert!(sin.contains(">sin</text>") && !sin.contains("italic\">sin"));
}

#[test]
fn every_construct_converts() {
    for tex in [
        "",
        "12.5",
        r"a,b;c",
        r"x'",
        r"f''(x)",
        r"\operatorname{f}(x)",
        r"\operatorname*{ab}_x",
        r"\mathop{ab}_n",
        r"\dfrac{a}{b} + \tfrac{c}{d}",
        r"\cancel{x} \bcancel{y}",
        r"\xrightarrow[a]{bcd} \xleftarrow{x}",
        r"\overset{a}{=} \underset{b}{\to} \stackrel{c}{\sim}",
        r"\int\limits_0^1 \sum\nolimits_i",
        r"a \bmod b \pmod{n}",
        r"\not= \not\in",
        r"\color{red}{x}",
        r"\displaystyle\sum_i x",
        r"\left( x \middle| y \right)",
        r"\genfrac{(}{)}{0pt}{0}{a}{b}",
        r"\lVert x \rVert",
        r"\tag{1} x",
        r"\mathbfit{x} \mathsfit{y} \mathcal{L} \mathscr{F} \bm{\alpha}",
        r"\mathbb{\big(}",
        r"\! \, \: \; \enspace \qquad",
        "\u{e9}\u{2264}\u{4e2d}",
        r"\text{\% $x$ }",
        r"a\mathrel{\text{ and }}b",
        r"{}^{14}_{6}C",
        r"\sqrt[\frac{1}{2}]{\frac{a}{b}}",
    ] {
        svg(InlineMath, tex);
        svg(DisplayMath, tex);
    }
}

#[test]
fn markup_in_the_formula_cannot_escape() {
    for tex in [
        r#"\text{" onload="alert(1)<script>}"#,
        r"\text{<script>alert(1)</script>}",
        r#"x"y'<&>"#,
        "\\text{a\u{1}b\u{7}}",
        r"\text{]]> &amp; &#x3c;}",
        r"\mathrm{</svg><svg onload=alert(1)>}",
    ] {
        let out = match to_svg(InlineMath, tex, DEPTH) {
            Ok(out) => out,
            // A formula that does not parse gives no markup at all.
            Err(MathError::Parse { .. }) => continue,
            Err(err) => panic!("{tex}: {err:?}"),
        };
        check_xml(&out).unwrap_or_else(|e| panic!("{tex}: {e}\n{out}"));
        assert!(!out.contains("<script"), "{out}");
        assert!(!out.contains(" onload=\""), "{out}");
        assert_eq!(out.matches("<svg").count(), 1);
    }
    let out = svg(InlineMath, r#"\text{" onload="alert(1)<script>}"#);
    assert!(out.contains("aria-label=\"\\text{&quot; onload=&quot;alert(1)&lt;script&gt;}\""));
}

#[test]
fn parse_errors_match_the_other_renderers() {
    for tex in ["x^", r"\frac{a}", r"\foo", r"\begin{matrix}"] {
        let svg_err = to_svg(InlineMath, tex, DEPTH).unwrap_err();
        let mathml_err = to_mathml(InlineMath, tex, DEPTH).unwrap_err();
        assert_eq!(svg_err, mathml_err, "{tex}");
    }
}

#[test]
fn the_output_limits_give_unsupported() {
    let many = "x".repeat(20_000);
    assert_eq!(
        to_svg(InlineMath, &many, DEPTH),
        Err(MathError::Unsupported)
    );
    let long = format!(r"\text{{{}}}", "a".repeat(600_000));
    assert_eq!(
        to_svg(InlineMath, &long, DEPTH),
        Err(MathError::Unsupported)
    );
    assert!(to_svg(InlineMath, &"x".repeat(5_000), DEPTH).is_ok());
}

#[test]
fn deep_nesting_terminates_with_finite_output() {
    let handle = std::thread::Builder::new()
        .stack_size(2 * 1024 * 1024)
        .spawn(|| {
            let start = std::time::Instant::now();
            for &(open, core, close) in crate::tests::NESTINGS {
                for levels in [1, 2, 5, 20, 60, 130, 300, 10_000] {
                    let tex = format!("{}{core}{}", open.repeat(levels), close.repeat(levels));
                    for kind in [InlineMath, DisplayMath] {
                        for depth in [DEPTH, usize::MAX] {
                            match to_svg(kind, &tex, depth) {
                                Ok(out) => {
                                    check_xml(&out).unwrap_or_else(|e| panic!("{open}: {e}"));
                                    check_numbers(&out).unwrap_or_else(|e| panic!("{open}: {e}"));
                                }
                                Err(MathError::Parse { message, .. }) => {
                                    assert!(
                                        message.contains("depth"),
                                        "{open} {levels}: {message}"
                                    );
                                }
                                // The layout limit equals the parser limit,
                                // so a parsed tree always fits.
                                Err(MathError::Unsupported) => {
                                    panic!("{open} at {levels} levels: unsupported")
                                }
                            }
                        }
                    }
                }
            }
            assert!(start.elapsed().as_secs() < 120, "{:?}", start.elapsed());
        });
    assert!(
        handle.is_ok_and(|h| h.join().is_ok()),
        "the conversion overflowed the stack or panicked"
    );
}

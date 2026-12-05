//! A small SVG builder with a bounding box, text metrics and XML escapes.
//!
//! Each shape updates the bounding box, so the `viewBox` of the result
//! holds each shape. The numbers have at most one decimal place, so the
//! output bytes are the same on each platform.

use std::fmt::Write as _;

/// The font size of the text, in pixels.
pub(crate) const FONT_SIZE: f64 = 14.0;
/// The height of one line of text, in pixels.
pub(crate) const LINE_HEIGHT: f64 = 18.0;
/// The space around the drawing, in pixels.
const MARGIN: f64 = 16.0;
/// The largest width and height of a drawing, in pixels.
const MAX_CANVAS: f64 = 16_384.0;

/// The line color.
pub(crate) const STROKE: &str = "#333333";
/// The fill of a node.
pub(crate) const NODE_FILL: &str = "#eef2ff";
/// The fill of a group.
pub(crate) const GROUP_FILL: &str = "#f8f8f8";
/// The fill of a note.
pub(crate) const NOTE_FILL: &str = "#fff8c4";

/// Escapes text for XML content and attribute values. The braces get
/// character references too, so MDX does not read them as expressions.
pub(crate) fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            '{' => out.push_str("&#123;"),
            '}' => out.push_str("&#125;"),
            c if (c.is_control() && c != '\t') || matches!(c, '\u{FFFE}' | '\u{FFFF}') => {}
            c => out.push(c),
        }
    }
    out
}

/// Writes a number with at most one decimal place: `12`, `12.5`, `-3`.
/// A value that is not finite gives `0`.
pub(crate) fn num(value: f64) -> String {
    if !value.is_finite() {
        return "0".to_owned();
    }
    let tenths = (value * 10.0).round();
    let tenths = if tenths == 0.0 { 0.0 } else { tenths };
    if tenths % 10.0 == 0.0 {
        format!("{}", tenths / 10.0)
    } else {
        format!("{:.1}", tenths / 10.0)
    }
}

/// Returns the estimated width of one line of text in pixels.
pub(crate) fn text_width(text: &str) -> f64 {
    text.chars()
        .map(|c| match c {
            'i' | 'j' | 'l' | '.' | ',' | ':' | ';' | '\'' | '|' | '!' | ' ' => 4.5,
            'm' | 'w' | 'M' | 'W' => 12.0,
            c if c.is_ascii_uppercase() || c.is_ascii_digit() => 9.0,
            c if c.is_ascii() => 7.8,
            // Wide characters, for example CJK text.
            _ => 14.0,
        })
        .sum()
}

/// Returns the width and the height of a label with one or more lines.
pub(crate) fn label_size(lines: &[String]) -> (f64, f64) {
    let width = lines
        .iter()
        .map(|line| text_width(line))
        .fold(0.0, f64::max);
    let count = lines.len().max(1) as f64;
    (width, count * LINE_HEIGHT)
}

/// Splits a label into lines at `<br>`, `<br/>`, `<br />` and new lines.
pub(crate) fn label_lines(label: &str) -> Vec<String> {
    let mut text = label.to_owned();
    for tag in ["<br />", "<br/>", "<br>", "<BR />", "<BR/>", "<BR>"] {
        text = text.replace(tag, "\n");
    }
    text.split('\n')
        .map(|line| line.trim().to_owned())
        .collect()
}

/// The text anchor of a label.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Anchor {
    Start,
    Middle,
    End,
}

/// The line style of a path.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum Stroke {
    #[default]
    Solid,
    Dashed,
    Thick,
}

/// The marker at the end of a path. The identifier of a marker starts
/// with `rd-` and the identifier prefix of the drawing, for example
/// `rd-1a2b3c4d-arrow`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Marker {
    /// A filled arrowhead (`rd-{ids}-arrow`).
    Arrow,
    /// An open arrowhead (`rd-{ids}-arrow-open`).
    Open,
    /// A cross (`rd-{ids}-cross`).
    Cross,
    /// A hollow inheritance triangle (`rd-{ids}-inherit`).
    HollowTriangle,
    /// A filled composition diamond (`rd-{ids}-compose`).
    FilledDiamond,
    /// A hollow aggregation diamond (`rd-{ids}-agg`).
    HollowDiamond,
    /// ER cardinality: exactly one (`||`).
    ErOnlyOne,
    /// ER cardinality: zero or one (`o|` / `|o`).
    ErZeroOrOne,
    /// ER cardinality: one or many (`|{` / `}|`).
    ErOneOrMany,
    /// ER cardinality: zero or many (`o{` / `}o`).
    ErZeroOrMany,
}

impl Marker {
    const COUNT: usize = 10;

    fn name(self) -> &'static str {
        match self {
            Marker::Arrow => "arrow",
            Marker::Open => "arrow-open",
            Marker::Cross => "cross",
            Marker::HollowTriangle => "inherit",
            Marker::FilledDiamond => "compose",
            Marker::HollowDiamond => "agg",
            Marker::ErOnlyOne => "er-one",
            Marker::ErZeroOrOne => "er-zero-one",
            Marker::ErOneOrMany => "er-one-many",
            Marker::ErZeroOrMany => "er-zero-many",
        }
    }
}

/// An SVG drawing in progress.
pub(crate) struct Svg {
    body: String,
    min: (f64, f64),
    max: (f64, f64),
    markers: [bool; Marker::COUNT],
    /// The identifier prefix of the drawing.
    ids: String,
}

impl Svg {
    /// Starts a drawing. `ids` is the identifier prefix of its markers.
    pub(crate) fn new(ids: &str) -> Svg {
        Svg {
            body: String::new(),
            min: (f64::INFINITY, f64::INFINITY),
            max: (f64::NEG_INFINITY, f64::NEG_INFINITY),
            markers: [false; Marker::COUNT],
            ids: ids.to_owned(),
        }
    }

    fn marker_id(&self, marker: Marker) -> String {
        format!("rd-{}-{}", self.ids, marker.name())
    }

    fn include(&mut self, x: f64, y: f64) {
        self.min = (self.min.0.min(x), self.min.1.min(y));
        self.max = (self.max.0.max(x), self.max.1.max(y));
    }

    fn include_box(&mut self, x: f64, y: f64, width: f64, height: f64) {
        self.include(x, y);
        self.include(x + width, y + height);
    }

    /// Adds a rectangle. `dashed` gives a dashed border.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn rect(
        &mut self,
        x: f64,
        y: f64,
        width: f64,
        height: f64,
        radius: f64,
        fill: &str,
        dashed: bool,
    ) {
        self.include_box(x, y, width, height);
        let _ = write!(
            self.body,
            "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\"",
            num(x),
            num(y),
            num(width),
            num(height)
        );
        if radius > 0.0 {
            let _ = write!(self.body, " rx=\"{}\"", num(radius));
        }
        let _ = write!(self.body, " fill=\"{fill}\" stroke=\"{STROKE}\"");
        if dashed {
            self.body.push_str(" stroke-dasharray=\"4 3\"");
        }
        self.body.push_str("/>\n");
    }

    /// Adds a rectangle with custom stroke and fill.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn rect_styled(
        &mut self,
        x: f64,
        y: f64,
        width: f64,
        height: f64,
        radius: f64,
        fill: &str,
        stroke: &str,
        dashed: bool,
    ) {
        self.include_box(x, y, width, height);
        let _ = write!(
            self.body,
            "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\"",
            num(x),
            num(y),
            num(width),
            num(height)
        );
        if radius > 0.0 {
            let _ = write!(self.body, " rx=\"{}\"", num(radius));
        }
        let _ = write!(self.body, " fill=\"{fill}\" stroke=\"{stroke}\"");
        if dashed {
            self.body.push_str(" stroke-dasharray=\"4 3\"");
        }
        self.body.push_str("/>\n");
    }

    /// Adds a circle with center `(cx, cy)` and radius `r`.
    pub(crate) fn circle(&mut self, cx: f64, cy: f64, r: f64, fill: &str, stroke: &str) {
        self.include_box(cx - r, cy - r, 2.0 * r, 2.0 * r);
        let _ = writeln!(
            self.body,
            "<circle cx=\"{}\" cy=\"{}\" r=\"{}\" fill=\"{fill}\" stroke=\"{stroke}\"/>",
            num(cx),
            num(cy),
            num(r)
        );
    }

    /// Adds an ellipse with center `(cx, cy)`.
    pub(crate) fn ellipse(&mut self, cx: f64, cy: f64, rx: f64, ry: f64, fill: &str) {
        self.include_box(cx - rx, cy - ry, 2.0 * rx, 2.0 * ry);
        let _ = writeln!(
            self.body,
            "<ellipse cx=\"{}\" cy=\"{}\" rx=\"{}\" ry=\"{}\" fill=\"{fill}\" stroke=\"{STROKE}\"/>",
            num(cx),
            num(cy),
            num(rx),
            num(ry)
        );
    }

    /// Adds a closed polygon.
    pub(crate) fn polygon(&mut self, points: &[(f64, f64)], fill: &str) {
        for &(x, y) in points {
            self.include(x, y);
        }
        let _ = writeln!(
            self.body,
            "<polygon points=\"{}\" fill=\"{fill}\" stroke=\"{STROKE}\"/>",
            point_list(points)
        );
    }

    /// Adds a closed polygon with custom stroke color.
    pub(crate) fn polygon_styled(&mut self, points: &[(f64, f64)], fill: &str, stroke: &str) {
        for &(x, y) in points {
            self.include(x, y);
        }
        let _ = writeln!(
            self.body,
            "<polygon points=\"{}\" fill=\"{fill}\" stroke=\"{stroke}\"/>",
            point_list(points)
        );
    }

    /// Adds a path with SVG path data. `bounds` gives the box that the
    /// path covers.
    pub(crate) fn raw_path(&mut self, data: &str, fill: &str, bounds: (f64, f64, f64, f64)) {
        self.include_box(bounds.0, bounds.1, bounds.2, bounds.3);
        let _ = writeln!(
            self.body,
            "<path d=\"{data}\" fill=\"{fill}\" stroke=\"{STROKE}\"/>"
        );
    }

    /// Adds an open polyline with optional markers at the start and the end.
    pub(crate) fn polyline(
        &mut self,
        points: &[(f64, f64)],
        stroke: Stroke,
        start: Option<Marker>,
        end: Option<Marker>,
    ) {
        if points.len() < 2 {
            return;
        }
        for &(x, y) in points {
            self.include(x, y);
        }
        let mut data = String::new();
        for (index, &(x, y)) in points.iter().enumerate() {
            let command = if index == 0 { 'M' } else { 'L' };
            let _ = write!(data, "{}{} {}", command, num(x), num(y));
            if index + 1 < points.len() {
                data.push(' ');
            }
        }
        let _ = write!(
            self.body,
            "<path d=\"{data}\" fill=\"none\" stroke=\"{STROKE}\""
        );
        match stroke {
            Stroke::Solid => self.body.push_str(" stroke-width=\"1.5\""),
            Stroke::Dashed => self
                .body
                .push_str(" stroke-width=\"1.5\" stroke-dasharray=\"5 4\""),
            Stroke::Thick => self.body.push_str(" stroke-width=\"3\""),
        }
        for (marker, attribute) in [(start, "marker-start"), (end, "marker-end")] {
            if let Some(marker) = marker {
                self.markers[marker as usize] = true;
                let id = self.marker_id(marker);
                let _ = write!(self.body, " {attribute}=\"url(#{id})\"");
            }
        }
        self.body.push_str("/>\n");
    }

    /// Adds a plain line.
    pub(crate) fn line(&mut self, from: (f64, f64), to: (f64, f64), dashed: bool) {
        self.include(from.0, from.1);
        self.include(to.0, to.1);
        let _ = write!(
            self.body,
            "<line x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\" stroke=\"{STROKE}\"",
            num(from.0),
            num(from.1),
            num(to.0),
            num(to.1)
        );
        if dashed {
            self.body.push_str(" stroke-dasharray=\"4 4\"");
        }
        self.body.push_str("/>\n");
    }

    /// Adds a line with a custom stroke color.
    pub(crate) fn line_styled(
        &mut self,
        from: (f64, f64),
        to: (f64, f64),
        stroke: &str,
        dashed: bool,
    ) {
        self.include(from.0, from.1);
        self.include(to.0, to.1);
        let _ = write!(
            self.body,
            "<line x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\" stroke=\"{stroke}\"",
            num(from.0),
            num(from.1),
            num(to.0),
            num(to.1)
        );
        if dashed {
            self.body.push_str(" stroke-dasharray=\"4 4\"");
        }
        self.body.push_str("/>\n");
    }

    /// Adds text. The lines are centered vertically on `y`. `anchor` tells
    /// whether `x` is the left edge or the middle of each line.
    pub(crate) fn text(&mut self, x: f64, y: f64, lines: &[String], anchor: Anchor, bold: bool) {
        let (width, height) = label_size(lines);
        let left = match anchor {
            Anchor::Start => x,
            Anchor::Middle => x - width / 2.0,
            Anchor::End => x - width,
        };
        self.include_box(left, y - height / 2.0, width, height);
        let first = y - height / 2.0 + LINE_HEIGHT / 2.0;
        let anchor = match anchor {
            Anchor::Start => "start",
            Anchor::Middle => "middle",
            Anchor::End => "end",
        };
        let _ = write!(
            self.body,
            "<text x=\"{}\" y=\"{}\" text-anchor=\"{anchor}\" dominant-baseline=\"central\"",
            num(x),
            num(first)
        );
        if bold {
            self.body.push_str(" font-weight=\"bold\"");
        }
        self.body.push('>');
        if lines.len() <= 1 {
            self.body
                .push_str(&escape(lines.first().map_or("", String::as_str)));
        } else {
            for (index, line) in lines.iter().enumerate() {
                let dy = if index == 0 { 0.0 } else { LINE_HEIGHT };
                let _ = write!(
                    self.body,
                    "<tspan x=\"{}\" dy=\"{}\">{}</tspan>",
                    num(x),
                    num(dy),
                    escape(line)
                );
            }
        }
        self.body.push_str("</text>\n");
    }

    /// Adds a single line of text with custom font size, fill and weight/italic.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn text_styled(
        &mut self,
        x: f64,
        y: f64,
        text: &str,
        anchor: Anchor,
        font_size: f64,
        fill: &str,
        bold: bool,
        italic: bool,
    ) {
        let scale = font_size / FONT_SIZE;
        let width = text_width(text) * scale;
        let height = LINE_HEIGHT * scale;
        let left = match anchor {
            Anchor::Start => x,
            Anchor::Middle => x - width / 2.0,
            Anchor::End => x - width,
        };
        self.include_box(left, y - height / 2.0, width, height);
        let anchor = match anchor {
            Anchor::Start => "start",
            Anchor::Middle => "middle",
            Anchor::End => "end",
        };
        let _ = write!(
            self.body,
            "<text x=\"{}\" y=\"{}\" text-anchor=\"{anchor}\" dominant-baseline=\"central\" font-size=\"{}\" fill=\"{fill}\"",
            num(x),
            num(y),
            num(font_size)
        );
        if bold {
            self.body.push_str(" font-weight=\"bold\"");
        }
        if italic {
            self.body.push_str(" font-style=\"italic\"");
        }
        let _ = writeln!(self.body, ">{}</text>", escape(text));
    }

    /// Adds the shapes of another drawing after the shapes of this one.
    pub(crate) fn append(&mut self, other: Svg) {
        self.body.push_str(&other.body);
        if other.min.0.is_finite() {
            self.include(other.min.0, other.min.1);
            self.include(other.max.0, other.max.1);
        }
        for (used, other) in self.markers.iter_mut().zip(other.markers) {
            *used |= other;
        }
    }

    /// Returns the SVG document. `label` is the accessible name.
    ///
    /// A drawing that is wider or higher than 16,384 pixels gives an error,
    /// because a browser can run out of memory when it draws it.
    pub(crate) fn finish(self, label: &str) -> Result<String, String> {
        let (min, max) = if self.min.0.is_finite() {
            (self.min, self.max)
        } else {
            ((0.0, 0.0), (0.0, 0.0))
        };
        let x = (min.0 - MARGIN).floor();
        let y = (min.1 - MARGIN).floor();
        let width = (max.0 + MARGIN).ceil() - x;
        let height = (max.1 + MARGIN).ceil() - y;
        if !(width <= MAX_CANVAS && height <= MAX_CANVAS) {
            return Err(format!(
                "the drawing is larger than {MAX_CANVAS} pixels (the size limit)"
            ));
        }
        let mut out = String::with_capacity(self.body.len() + 1024);
        let _ = writeln!(
            out,
            "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"{} {} {} {}\" width=\"{}\" height=\"{}\" role=\"img\" aria-label=\"{}\" font-family=\"sans-serif\" font-size=\"{}\">",
            num(x),
            num(y),
            num(width),
            num(height),
            num(width),
            num(height),
            escape(label),
            num(FONT_SIZE)
        );
        if self.markers.iter().any(|used| *used) {
            out.push_str("<defs>\n");
            if self.markers[Marker::Arrow as usize] {
                let _ = writeln!(
                    out,
                    "<marker id=\"{}\" viewBox=\"0 0 10 10\" refX=\"10\" refY=\"5\" markerWidth=\"8\" markerHeight=\"8\" orient=\"auto-start-reverse\"><path d=\"M0 0 L10 5 L0 10 z\" fill=\"{STROKE}\"/></marker>",
                    self.marker_id(Marker::Arrow),
                );
            }
            if self.markers[Marker::Open as usize] {
                let _ = writeln!(
                    out,
                    "<marker id=\"{}\" viewBox=\"0 0 10 10\" refX=\"10\" refY=\"5\" markerWidth=\"8\" markerHeight=\"8\" orient=\"auto-start-reverse\"><path d=\"M0 0 L10 5 L0 10\" fill=\"none\" stroke=\"{STROKE}\"/></marker>",
                    self.marker_id(Marker::Open),
                );
            }
            if self.markers[Marker::Cross as usize] {
                let _ = writeln!(
                    out,
                    "<marker id=\"{}\" viewBox=\"0 0 10 10\" refX=\"5\" refY=\"5\" markerWidth=\"8\" markerHeight=\"8\" orient=\"auto\"><path d=\"M0 0 L10 10 M10 0 L0 10\" stroke=\"{STROKE}\" stroke-width=\"2\"/></marker>",
                    self.marker_id(Marker::Cross),
                );
            }
            if self.markers[Marker::HollowTriangle as usize] {
                let _ = writeln!(
                    out,
                    "<marker id=\"{}\" viewBox=\"0 0 12 12\" refX=\"11\" refY=\"6\" markerWidth=\"10\" markerHeight=\"10\" orient=\"auto-start-reverse\"><path d=\"M1 1 L11 6 L1 11 z\" fill=\"#ffffff\" stroke=\"{STROKE}\" stroke-width=\"1.3\"/></marker>",
                    self.marker_id(Marker::HollowTriangle),
                );
            }
            if self.markers[Marker::FilledDiamond as usize] {
                let _ = writeln!(
                    out,
                    "<marker id=\"{}\" viewBox=\"0 0 14 10\" refX=\"13\" refY=\"5\" markerWidth=\"12\" markerHeight=\"9\" orient=\"auto-start-reverse\"><path d=\"M1 5 L7 1 L13 5 L7 9 z\" fill=\"{STROKE}\" stroke=\"{STROKE}\" stroke-width=\"1\"/></marker>",
                    self.marker_id(Marker::FilledDiamond),
                );
            }
            if self.markers[Marker::HollowDiamond as usize] {
                let _ = writeln!(
                    out,
                    "<marker id=\"{}\" viewBox=\"0 0 14 10\" refX=\"13\" refY=\"5\" markerWidth=\"12\" markerHeight=\"9\" orient=\"auto-start-reverse\"><path d=\"M1 5 L7 1 L13 5 L7 9 z\" fill=\"#ffffff\" stroke=\"{STROKE}\" stroke-width=\"1.2\"/></marker>",
                    self.marker_id(Marker::HollowDiamond),
                );
            }
            if self.markers[Marker::ErOnlyOne as usize] {
                let _ = writeln!(
                    out,
                    "<marker id=\"{}\" viewBox=\"0 0 18 14\" refX=\"18\" refY=\"7\" markerWidth=\"14\" markerHeight=\"11\" orient=\"auto-start-reverse\"><path d=\"M10 2 L10 12 M14 2 L14 12\" fill=\"none\" stroke=\"{STROKE}\" stroke-width=\"1.4\"/></marker>",
                    self.marker_id(Marker::ErOnlyOne),
                );
            }
            if self.markers[Marker::ErZeroOrOne as usize] {
                let _ = writeln!(
                    out,
                    "<marker id=\"{}\" viewBox=\"0 0 18 14\" refX=\"18\" refY=\"7\" markerWidth=\"14\" markerHeight=\"11\" orient=\"auto-start-reverse\"><circle cx=\"6\" cy=\"7\" r=\"3.2\" fill=\"#ffffff\" stroke=\"{STROKE}\" stroke-width=\"1.4\"/><path d=\"M13 2 L13 12\" fill=\"none\" stroke=\"{STROKE}\" stroke-width=\"1.4\"/></marker>",
                    self.marker_id(Marker::ErZeroOrOne),
                );
            }
            if self.markers[Marker::ErOneOrMany as usize] {
                let _ = writeln!(
                    out,
                    "<marker id=\"{}\" viewBox=\"0 0 18 14\" refX=\"18\" refY=\"7\" markerWidth=\"14\" markerHeight=\"11\" orient=\"auto-start-reverse\"><path d=\"M6 2 L6 12 M8 7 L18 2 M8 7 L18 7 M8 7 L18 12\" fill=\"none\" stroke=\"{STROKE}\" stroke-width=\"1.4\"/></marker>",
                    self.marker_id(Marker::ErOneOrMany),
                );
            }
            if self.markers[Marker::ErZeroOrMany as usize] {
                let _ = writeln!(
                    out,
                    "<marker id=\"{}\" viewBox=\"0 0 18 14\" refX=\"18\" refY=\"7\" markerWidth=\"14\" markerHeight=\"11\" orient=\"auto-start-reverse\"><circle cx=\"4.5\" cy=\"7\" r=\"3.2\" fill=\"#ffffff\" stroke=\"{STROKE}\" stroke-width=\"1.4\"/><path d=\"M8.5 7 L18 2 M8.5 7 L18 7 M8.5 7 L18 12\" fill=\"none\" stroke=\"{STROKE}\" stroke-width=\"1.4\"/></marker>",
                    self.marker_id(Marker::ErZeroOrMany),
                );
            }
            out.push_str("</defs>\n");
        }
        out.push_str(&self.body);
        out.push_str("</svg>");
        Ok(out)
    }
}

fn point_list(points: &[(f64, f64)]) -> String {
    points
        .iter()
        .map(|&(x, y)| format!("{},{}", num(x), num(y)))
        .collect::<Vec<_>>()
        .join(" ")
}

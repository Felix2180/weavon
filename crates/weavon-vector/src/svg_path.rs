//! SVG path data (`d="..."`), basic geometric shapes, and `transform="..."` parsers.

use std::f64::consts::{PI, TAU};

use crate::scene::{PathSeg, Transform};
use crate::{SvgLimits, VectorError};

/// Cubic Bézier approximation constant for a quarter circle: `4/3 * tan(pi/8)`.
pub(crate) const KAPPA: f64 = 0.552_284_749_830_793_6;

/// Scanner over SVG numeric / path / transform strings.
pub(crate) struct Cursor<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> Cursor<'a> {
    pub(crate) fn new(input: &'a str) -> Self {
        Self {
            bytes: input.as_bytes(),
            pos: 0,
        }
    }

    pub(crate) fn is_eof(&self) -> bool {
        self.pos >= self.bytes.len()
    }

    pub(crate) fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    pub(crate) fn skip_ws(&mut self) {
        while let Some(b) = self.peek() {
            if b.is_ascii_whitespace() {
                self.pos += 1;
            } else {
                break;
            }
        }
    }

    pub(crate) fn skip_ws_comma(&mut self) {
        self.skip_ws();
        if self.peek() == Some(b',') {
            self.pos += 1;
            self.skip_ws();
        }
    }

    /// Reads an SVG number (`[+-]?(\d+\.?\d*|\.\d+)([eE][+-]?\d+)?`).
    pub(crate) fn next_number(&mut self) -> Option<f64> {
        self.skip_ws_comma();
        let start = self.pos;
        if matches!(self.peek(), Some(b'+' | b'-')) {
            self.pos += 1;
        }
        let mut digits = false;
        while matches!(self.peek(), Some(b'0'..=b'9')) {
            digits = true;
            self.pos += 1;
        }
        if self.peek() == Some(b'.') {
            self.pos += 1;
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                digits = true;
                self.pos += 1;
            }
        }
        if !digits {
            self.pos = start;
            return None;
        }
        let exp_mark = self.pos;
        if matches!(self.peek(), Some(b'e' | b'E')) {
            self.pos += 1;
            if matches!(self.peek(), Some(b'+' | b'-')) {
                self.pos += 1;
            }
            let mut exp_digits = false;
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                exp_digits = true;
                self.pos += 1;
            }
            if !exp_digits {
                self.pos = exp_mark;
            }
        }
        let slice = std::str::from_utf8(self.bytes.get(start..self.pos)?).ok()?;
        let val: f64 = slice.parse().ok()?;
        if val.is_finite() {
            Some(val)
        } else {
            self.pos = start;
            None
        }
    }

    /// Reads a single SVG elliptical arc flag (`'0'` or `'1'`), allowing
    /// compressed forms like `0150` with no separating whitespace.
    fn next_flag(&mut self) -> Option<bool> {
        self.skip_ws_comma();
        match self.peek()? {
            b'0' => {
                self.pos += 1;
                Some(false)
            }
            b'1' => {
                self.pos += 1;
                Some(true)
            }
            _ => None,
        }
    }

    fn next_pair(&mut self) -> Option<(f64, f64)> {
        let x = self.next_number()?;
        let y = self.next_number()?;
        Some((x, y))
    }
}

/// Parses an SVG `d` attribute into [`PathSeg`] commands while enforcing
/// `limits.max_path_segments` against the running `segment_budget`.
pub(crate) fn parse_path_data(
    d: &str,
    limits: &SvgLimits,
    total_segments: &mut usize,
) -> Result<Vec<PathSeg>, VectorError> {
    let mut cur = Cursor::new(d);
    let mut path = PathState {
        segs: Vec::new(),
        total: total_segments,
        limits,
        cx: 0.0,
        cy: 0.0,
        sx: 0.0,
        sy: 0.0,
        last_cubic_ctrl: None,
        last_quad_ctrl: None,
    };
    let mut cmd: Option<u8> = None;

    while !cur.is_eof() {
        cur.skip_ws_comma();
        let Some(b) = cur.peek() else { break };
        if b.is_ascii_alphabetic() {
            cmd = Some(b);
            cur.pos += 1;
        } else if cmd.is_none() {
            break;
        }
        let Some(active) = cmd else { break };
        let rel = active.is_ascii_lowercase();
        let complete = match active {
            b'M' | b'm' => {
                let complete = path.move_to(&mut cur, rel)?;
                // Subsequent coordinate pairs after M/m are implicit L/l.
                cmd = Some(if rel { b'l' } else { b'L' });
                complete
            }
            b'L' | b'l' => path.line_to(&mut cur, rel)?,
            b'H' | b'h' => path.horizontal_to(&mut cur, rel)?,
            b'V' | b'v' => path.vertical_to(&mut cur, rel)?,
            b'C' | b'c' => path.cubic_to(&mut cur, rel)?,
            b'S' | b's' => path.smooth_cubic_to(&mut cur, rel)?,
            b'Q' | b'q' => path.quad_to(&mut cur, rel)?,
            b'T' | b't' => path.smooth_quad_to(&mut cur, rel)?,
            b'A' | b'a' => path.arc_to(&mut cur, rel)?,
            b'Z' | b'z' => {
                path.close_path()?;
                cmd = None;
                true
            }
            _ => false,
        };
        if !complete {
            break;
        }
    }
    Ok(path.segs)
}

/// The output and the current point of [`parse_path_data`]. Each command
/// method returns `false` when its arguments are not complete.
struct PathState<'a> {
    segs: Vec<PathSeg>,
    total: &'a mut usize,
    limits: &'a SvgLimits,
    cx: f64,
    cy: f64,
    sx: f64,
    sy: f64,
    last_cubic_ctrl: Option<(f64, f64)>,
    last_quad_ctrl: Option<(f64, f64)>,
}

impl PathState<'_> {
    #[inline]
    fn push(&mut self, seg: PathSeg) -> Result<(), VectorError> {
        *self.total = self.total.saturating_add(1);
        if *self.total > self.limits.max_path_segments {
            return Err(VectorError::LimitExceeded("max_path_segments"));
        }
        self.segs.push(seg);
        Ok(())
    }

    #[inline]
    fn move_to(&mut self, cur: &mut Cursor<'_>, rel: bool) -> Result<bool, VectorError> {
        let Some((x, y)) = cur.next_pair() else {
            return Ok(false);
        };
        let (nx, ny) = if rel {
            (self.cx + x, self.cy + y)
        } else {
            (x, y)
        };
        self.push(PathSeg::MoveTo(nx, ny))?;
        self.cx = nx;
        self.cy = ny;
        self.sx = nx;
        self.sy = ny;
        self.last_cubic_ctrl = None;
        self.last_quad_ctrl = None;
        Ok(true)
    }

    #[inline]
    fn line_to(&mut self, cur: &mut Cursor<'_>, rel: bool) -> Result<bool, VectorError> {
        let Some((x, y)) = cur.next_pair() else {
            return Ok(false);
        };
        let (nx, ny) = if rel {
            (self.cx + x, self.cy + y)
        } else {
            (x, y)
        };
        self.push(PathSeg::LineTo(nx, ny))?;
        self.cx = nx;
        self.cy = ny;
        self.last_cubic_ctrl = None;
        self.last_quad_ctrl = None;
        Ok(true)
    }

    #[inline]
    fn horizontal_to(&mut self, cur: &mut Cursor<'_>, rel: bool) -> Result<bool, VectorError> {
        let Some(x) = cur.next_number() else {
            return Ok(false);
        };
        let nx = if rel { self.cx + x } else { x };
        self.push(PathSeg::LineTo(nx, self.cy))?;
        self.cx = nx;
        self.last_cubic_ctrl = None;
        self.last_quad_ctrl = None;
        Ok(true)
    }

    #[inline]
    fn vertical_to(&mut self, cur: &mut Cursor<'_>, rel: bool) -> Result<bool, VectorError> {
        let Some(y) = cur.next_number() else {
            return Ok(false);
        };
        let ny = if rel { self.cy + y } else { y };
        self.push(PathSeg::LineTo(self.cx, ny))?;
        self.cy = ny;
        self.last_cubic_ctrl = None;
        self.last_quad_ctrl = None;
        Ok(true)
    }

    #[inline]
    fn cubic_to(&mut self, cur: &mut Cursor<'_>, rel: bool) -> Result<bool, VectorError> {
        let (cx, cy) = (self.cx, self.cy);
        let Some((x1, y1)) = cur.next_pair() else {
            return Ok(false);
        };
        let Some((x2, y2)) = cur.next_pair() else {
            return Ok(false);
        };
        let Some((x, y)) = cur.next_pair() else {
            return Ok(false);
        };
        let (ax1, ay1, ax2, ay2, ax, ay) = if rel {
            (cx + x1, cy + y1, cx + x2, cy + y2, cx + x, cy + y)
        } else {
            (x1, y1, x2, y2, x, y)
        };
        self.push(PathSeg::CubicTo(ax1, ay1, ax2, ay2, ax, ay))?;
        self.last_cubic_ctrl = Some((ax2, ay2));
        self.last_quad_ctrl = None;
        self.cx = ax;
        self.cy = ay;
        Ok(true)
    }

    #[inline]
    fn smooth_cubic_to(&mut self, cur: &mut Cursor<'_>, rel: bool) -> Result<bool, VectorError> {
        let (cx, cy) = (self.cx, self.cy);
        let Some((x2, y2)) = cur.next_pair() else {
            return Ok(false);
        };
        let Some((x, y)) = cur.next_pair() else {
            return Ok(false);
        };
        let (ax1, ay1) = match self.last_cubic_ctrl {
            Some((px, py)) => (2.0 * cx - px, 2.0 * cy - py),
            None => (cx, cy),
        };
        let (ax2, ay2, ax, ay) = if rel {
            (cx + x2, cy + y2, cx + x, cy + y)
        } else {
            (x2, y2, x, y)
        };
        self.push(PathSeg::CubicTo(ax1, ay1, ax2, ay2, ax, ay))?;
        self.last_cubic_ctrl = Some((ax2, ay2));
        self.last_quad_ctrl = None;
        self.cx = ax;
        self.cy = ay;
        Ok(true)
    }

    #[inline]
    fn quad_to(&mut self, cur: &mut Cursor<'_>, rel: bool) -> Result<bool, VectorError> {
        let (cx, cy) = (self.cx, self.cy);
        let Some((x1, y1)) = cur.next_pair() else {
            return Ok(false);
        };
        let Some((x, y)) = cur.next_pair() else {
            return Ok(false);
        };
        let (ax1, ay1, ax, ay) = if rel {
            (cx + x1, cy + y1, cx + x, cy + y)
        } else {
            (x1, y1, x, y)
        };
        self.push(PathSeg::QuadTo(ax1, ay1, ax, ay))?;
        self.last_quad_ctrl = Some((ax1, ay1));
        self.last_cubic_ctrl = None;
        self.cx = ax;
        self.cy = ay;
        Ok(true)
    }

    #[inline]
    fn smooth_quad_to(&mut self, cur: &mut Cursor<'_>, rel: bool) -> Result<bool, VectorError> {
        let (cx, cy) = (self.cx, self.cy);
        let Some((x, y)) = cur.next_pair() else {
            return Ok(false);
        };
        let (ax1, ay1) = match self.last_quad_ctrl {
            Some((px, py)) => (2.0 * cx - px, 2.0 * cy - py),
            None => (cx, cy),
        };
        let (ax, ay) = if rel { (cx + x, cy + y) } else { (x, y) };
        self.push(PathSeg::QuadTo(ax1, ay1, ax, ay))?;
        self.last_quad_ctrl = Some((ax1, ay1));
        self.last_cubic_ctrl = None;
        self.cx = ax;
        self.cy = ay;
        Ok(true)
    }

    #[inline]
    fn arc_to(&mut self, cur: &mut Cursor<'_>, rel: bool) -> Result<bool, VectorError> {
        let (cx, cy) = (self.cx, self.cy);
        let Some((rx, ry)) = cur.next_pair() else {
            return Ok(false);
        };
        let Some(x_rot) = cur.next_number() else {
            return Ok(false);
        };
        let Some(large_arc) = cur.next_flag() else {
            return Ok(false);
        };
        let Some(sweep) = cur.next_flag() else {
            return Ok(false);
        };
        let Some((x, y)) = cur.next_pair() else {
            return Ok(false);
        };
        let (nx, ny) = if rel { (cx + x, cy + y) } else { (x, y) };
        arc_to_cubics(
            cx,
            cy,
            rx,
            ry,
            x_rot,
            large_arc,
            sweep,
            nx,
            ny,
            &mut |seg| self.push(seg),
        )?;
        self.cx = nx;
        self.cy = ny;
        self.last_cubic_ctrl = None;
        self.last_quad_ctrl = None;
        Ok(true)
    }

    #[inline]
    fn close_path(&mut self) -> Result<(), VectorError> {
        self.push(PathSeg::Close)?;
        self.cx = self.sx;
        self.cy = self.sy;
        self.last_cubic_ctrl = None;
        self.last_quad_ctrl = None;
        Ok(())
    }
}

/// Converts an SVG elliptical arc from `(x1, y1)` to `(x2, y2)` into exact
/// cubic Bézier segments following SVG 1.1 Appendix F.6.5 / F.6.6.
#[allow(
    clippy::too_many_arguments,
    reason = "the function takes the start point, the seven values of the SVG arc command and the output callback"
)]
fn arc_to_cubics(
    x1: f64,
    y1: f64,
    rx_in: f64,
    ry_in: f64,
    x_axis_rot_deg: f64,
    large_arc: bool,
    sweep: bool,
    x2: f64,
    y2: f64,
    emit: &mut impl FnMut(PathSeg) -> Result<(), VectorError>,
) -> Result<(), VectorError> {
    if (x1 - x2).abs() <= 1e-12 && (y1 - y2).abs() <= 1e-12 {
        return Ok(());
    }
    let mut rx = rx_in.abs();
    let mut ry = ry_in.abs();
    if rx <= 1e-12 || ry <= 1e-12 {
        return emit(PathSeg::LineTo(x2, y2));
    }

    let phi = x_axis_rot_deg.to_radians();
    let (sin_phi, cos_phi) = phi.sin_cos();

    // Step 1: transform midpoint into rotated ellipse frame.
    let dx2 = (x1 - x2) * 0.5;
    let dy2 = (y1 - y2) * 0.5;
    let x1p = cos_phi * dx2 + sin_phi * dy2;
    let y1p = -sin_phi * dx2 + cos_phi * dy2;

    // Step 2: scale radii up if they are too small to span the endpoints.
    let mut rx_sq = rx * rx;
    let mut ry_sq = ry * ry;
    let x1p_sq = x1p * x1p;
    let y1p_sq = y1p * y1p;
    let lambda = x1p_sq / rx_sq + y1p_sq / ry_sq;
    if lambda > 1.0 {
        let s = lambda.sqrt();
        rx *= s;
        ry *= s;
        rx_sq = rx * rx;
        ry_sq = ry * ry;
    }

    // Step 3: compute ellipse center in rotated frame.
    let num = (rx_sq * ry_sq - rx_sq * y1p_sq - ry_sq * x1p_sq).max(0.0);
    let den = rx_sq * y1p_sq + ry_sq * x1p_sq;
    let coef = if den > 1e-18 { (num / den).sqrt() } else { 0.0 };
    let sign = if large_arc == sweep { -1.0 } else { 1.0 };
    let cxp = sign * coef * (rx * y1p / ry);
    let cyp = sign * coef * (-ry * x1p / rx);

    // Step 4: map center back to user coordinates.
    let cx = cos_phi * cxp - sin_phi * cyp + (x1 + x2) * 0.5;
    let cy = sin_phi * cxp + cos_phi * cyp + (y1 + y2) * 0.5;

    // Step 5: compute start angle and sweep angle.
    let ux = (x1p - cxp) / rx;
    let uy = (y1p - cyp) / ry;
    let vx = (-x1p - cxp) / rx;
    let vy = (-y1p - cyp) / ry;

    let theta1 = vec_angle(1.0, 0.0, ux, uy);
    let mut dtheta = vec_angle(ux, uy, vx, vy);
    if !sweep && dtheta > 0.0 {
        dtheta -= TAU;
    } else if sweep && dtheta < 0.0 {
        dtheta += TAU;
    }

    // Step 6: subdivide sweep into <= 90-degree arcs and convert each to cubic.
    let seg_count = ((dtheta.abs() / (PI * 0.5)).ceil() as usize).clamp(1, 8);
    let delta = dtheta / (seg_count as f64);
    let alpha = (4.0 / 3.0) * (delta * 0.25).tan();

    let map_pt = |px: f64, py: f64| -> (f64, f64) {
        (
            cx + cos_phi * rx * px - sin_phi * ry * py,
            cy + sin_phi * rx * px + cos_phi * ry * py,
        )
    };

    for i in 0..seg_count {
        let t0 = theta1 + delta * (i as f64);
        let t1 = t0 + delta;
        let (sin0, cos0) = t0.sin_cos();
        let (sin1, cos1) = t1.sin_cos();

        let (c1x, c1y) = map_pt(cos0 - alpha * sin0, sin0 + alpha * cos0);
        let (c2x, c2y) = map_pt(cos1 + alpha * sin1, sin1 - alpha * cos1);
        let (ex, ey) = if i + 1 == seg_count {
            (x2, y2)
        } else {
            map_pt(cos1, sin1)
        };
        emit(PathSeg::CubicTo(c1x, c1y, c2x, c2y, ex, ey))?;
    }
    Ok(())
}

fn vec_angle(ux: f64, uy: f64, vx: f64, vy: f64) -> f64 {
    (ux * vy - uy * vx).atan2(ux * vx + uy * vy)
}

/// Builds a rectangle path, including optional rounded corners `(rx, ry)`.
pub(crate) fn rect_path(x: f64, y: f64, w: f64, h: f64, rx: f64, ry: f64) -> Vec<PathSeg> {
    if !(w > 0.0 && h > 0.0) {
        return Vec::new();
    }
    let rx = rx.clamp(0.0, w * 0.5);
    let ry = ry.clamp(0.0, h * 0.5);
    if rx <= 1e-12 || ry <= 1e-12 {
        return vec![
            PathSeg::MoveTo(x, y),
            PathSeg::LineTo(x + w, y),
            PathSeg::LineTo(x + w, y + h),
            PathSeg::LineTo(x, y + h),
            PathSeg::Close,
        ];
    }
    let kx = rx * KAPPA;
    let ky = ry * KAPPA;
    vec![
        PathSeg::MoveTo(x + rx, y),
        PathSeg::LineTo(x + w - rx, y),
        PathSeg::CubicTo(x + w - rx + kx, y, x + w, y + ry - ky, x + w, y + ry),
        PathSeg::LineTo(x + w, y + h - ry),
        PathSeg::CubicTo(
            x + w,
            y + h - ry + ky,
            x + w - rx + kx,
            y + h,
            x + w - rx,
            y + h,
        ),
        PathSeg::LineTo(x + rx, y + h),
        PathSeg::CubicTo(x + rx - kx, y + h, x, y + h - ry + ky, x, y + h - ry),
        PathSeg::LineTo(x, y + ry),
        PathSeg::CubicTo(x, y + ry - ky, x + rx - kx, y, x + rx, y),
        PathSeg::Close,
    ]
}

/// Builds a closed 4-cubic ellipse path centered at `(cx, cy)`.
pub(crate) fn ellipse_path(cx: f64, cy: f64, rx: f64, ry: f64) -> Vec<PathSeg> {
    if !(rx > 0.0 && ry > 0.0) {
        return Vec::new();
    }
    let kx = rx * KAPPA;
    let ky = ry * KAPPA;
    vec![
        PathSeg::MoveTo(cx + rx, cy),
        PathSeg::CubicTo(cx + rx, cy + ky, cx + kx, cy + ry, cx, cy + ry),
        PathSeg::CubicTo(cx - kx, cy + ry, cx - rx, cy + ky, cx - rx, cy),
        PathSeg::CubicTo(cx - rx, cy - ky, cx - kx, cy - ry, cx, cy - ry),
        PathSeg::CubicTo(cx + kx, cy - ry, cx + rx, cy - ky, cx + rx, cy),
        PathSeg::Close,
    ]
}

/// Parses an SVG `points` attribute into a polyline or closed polygon path.
pub(crate) fn parse_points(
    points: &str,
    closed: bool,
    limits: &SvgLimits,
    total_segments: &mut usize,
) -> Result<Vec<PathSeg>, VectorError> {
    let mut cur = Cursor::new(points);
    let mut segs = Vec::new();
    while let Some((x, y)) = cur.next_pair() {
        *total_segments = total_segments.saturating_add(1);
        if *total_segments > limits.max_path_segments {
            return Err(VectorError::LimitExceeded("max_path_segments"));
        }
        if segs.is_empty() {
            segs.push(PathSeg::MoveTo(x, y));
        } else {
            segs.push(PathSeg::LineTo(x, y));
        }
    }
    if closed && !segs.is_empty() {
        *total_segments = total_segments.saturating_add(1);
        if *total_segments > limits.max_path_segments {
            return Err(VectorError::LimitExceeded("max_path_segments"));
        }
        segs.push(PathSeg::Close);
    }
    Ok(segs)
}

/// Parses an SVG `transform="..."` attribute list into a composed [`Transform`].
pub(crate) fn parse_transform(input: &str) -> Transform {
    let mut result = Transform::identity();
    let mut rest = input.trim();
    while !rest.is_empty() {
        let Some((name, after_open)) = rest.split_once('(') else {
            break;
        };
        let name = name.trim();
        let Some((args_str, tail)) = after_open.split_once(')') else {
            break;
        };
        rest = tail.trim_start_matches(|c: char| c.is_ascii_whitespace() || c == ',');

        let mut cur = Cursor::new(args_str);
        let mut nums = Vec::with_capacity(6);
        while let Some(v) = cur.next_number() {
            nums.push(v);
            if nums.len() >= 6 {
                break;
            }
        }
        let step = match (name.to_ascii_lowercase().as_str(), nums.as_slice()) {
            ("matrix", &[a, b, c, d, e, f]) => Some(Transform([a, b, c, d, e, f])),
            ("translate", &[tx, ..]) => {
                let ty = nums.get(1).copied().unwrap_or(0.0);
                Some(Transform::translate(tx, ty))
            }
            ("scale", &[sx, ..]) => {
                let sy = nums.get(1).copied().unwrap_or(sx);
                Some(Transform::scale(sx, sy))
            }
            ("rotate", &[deg, cx, cy, ..]) => {
                Some(Transform::rotate_around(deg.to_radians(), cx, cy))
            }
            ("rotate", &[deg, ..]) => Some(Transform::rotate(deg.to_radians())),
            ("skewx", &[deg, ..]) => Some(Transform::skew_x(deg.to_radians())),
            ("skewy", &[deg, ..]) => Some(Transform::skew_y(deg.to_radians())),
            _ => None,
        };
        if let Some(m) = step
            && m.is_finite()
        {
            result = result.multiply(m);
        }
    }
    result
}

/// Computes the axis-aligned bounding box `[min_x, min_y, max_x, max_y]` of a path.
pub(crate) fn path_bounds(segs: &[PathSeg]) -> Option<[f64; 4]> {
    let mut min_x = f64::INFINITY;
    let mut min_y = f64::INFINITY;
    let mut max_x = f64::NEG_INFINITY;
    let mut max_y = f64::NEG_INFINITY;
    let mut include = |x: f64, y: f64| {
        if x.is_finite() && y.is_finite() {
            min_x = min_x.min(x);
            min_y = min_y.min(y);
            max_x = max_x.max(x);
            max_y = max_y.max(y);
        }
    };
    for &seg in segs {
        match seg {
            PathSeg::MoveTo(x, y) | PathSeg::LineTo(x, y) => include(x, y),
            PathSeg::QuadTo(x1, y1, x, y) => {
                include(x1, y1);
                include(x, y);
            }
            PathSeg::CubicTo(x1, y1, x2, y2, x, y) => {
                include(x1, y1);
                include(x2, y2);
                include(x, y);
            }
            PathSeg::Close => {}
        }
    }
    if min_x.is_finite() && min_y.is_finite() {
        Some([min_x, min_y, max_x, max_y])
    } else {
        None
    }
}

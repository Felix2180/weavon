//! Pure-Rust PDF content-stream vector operator emitter.
//!
//! Converts a [`Scene`] (in SVG Y-down coordinates) into PDF 1.4+ graphics
//! operators inside an isolated `q ... Q` block spanning `[0..scene.width,
//! 0..scene.height]` in standard Y-up PDF user space.

use std::collections::HashMap;
use std::fmt::Write as _;

use crate::scene::{
    ClipPath, Color, Fill, FillRule, GradientUnits, Item, LineCap, LineJoin, LinearGradient, Paint,
    PathSeg, RadialGradient, Scene, Stroke, TextItem, Transform, path_bounds,
    sample_gradient_stops,
};
use crate::stroke_font::fallback_text_paths;
use crate::svg_path::KAPPA;

/// A PDF graphics-state resource entry referenced by `/GSn gs` operators
/// emitted by [`emit_pdf_with_gstates`].
#[derive(Clone, Debug, PartialEq)]
pub struct PdfExtGState {
    /// Resource dictionary key name without leading slash (for example `"GS1"`).
    pub name: String,
    /// Non-stroking (fill) alpha in `[0.0, 1.0]` (`/ca`).
    pub fill_alpha: f32,
    /// Stroking alpha in `[0.0, 1.0]` (`/CA`).
    pub stroke_alpha: f32,
}

#[derive(Default)]
struct GStateTable {
    entries: Vec<PdfExtGState>,
    index: HashMap<(u16, u16), usize>,
}

impl GStateTable {
    fn quantize(alpha: f32) -> u16 {
        let clamped = if alpha.is_finite() {
            alpha.clamp(0.0, 1.0)
        } else {
            1.0
        };
        (clamped * 10_000.0).round() as u16
    }

    fn emit_if_needed(&mut self, out: &mut String, fill_alpha: f32, stroke_alpha: f32) {
        let fq = Self::quantize(fill_alpha);
        let sq = Self::quantize(stroke_alpha);
        if fq >= 10_000 && sq >= 10_000 {
            return;
        }
        let idx = *self.index.entry((fq, sq)).or_insert_with(|| {
            let id = self.entries.len();
            self.entries.push(PdfExtGState {
                name: format!("GS{}", id + 1),
                fill_alpha: f32::from(fq) / 10_000.0,
                stroke_alpha: f32::from(sq) / 10_000.0,
            });
            id
        });
        let name = &self.entries[idx].name;
        let _ = writeln!(out, "/{name} gs");
    }

    fn emit_alpha(&mut self, out: &mut String, fill_alpha: f32, stroke_alpha: f32) {
        let fq = Self::quantize(fill_alpha);
        let sq = Self::quantize(stroke_alpha);
        let idx = *self.index.entry((fq, sq)).or_insert_with(|| {
            let id = self.entries.len();
            self.entries.push(PdfExtGState {
                name: format!("GS{}", id + 1),
                fill_alpha: f32::from(fq) / 10_000.0,
                stroke_alpha: f32::from(sq) / 10_000.0,
            });
            id
        });
        let name = &self.entries[idx].name;
        let _ = writeln!(out, "/{name} gs");
    }
}

/// Hook allowing a PDF writer (such as `weavon-pdf`) to emit native embedded
/// font text operators for [`TextItem`] elements.
///
/// When [`emit_text`](Self::emit_text) is called, the active PDF graphics state
/// has already applied the scene's viewport transform, `item.transform`, and a
/// local Y-flip at `(item.x, item.y)` (`1 0 0 -1 x y cm`), so `(0, 0)` is the
/// text's baseline anchor point in standard Y-up PDF coordinates.
pub trait PdfTextEmitter {
    /// Writes PDF text operators for `item` into `out`.
    ///
    /// Return `true` if handled, or `false` to fall back to the built-in vector
    /// stroke font.
    fn emit_text(&mut self, item: &TextItem, out: &mut String) -> bool;
}

/// Emits PDF content-stream vector operators for `scene` into `out`.
///
/// The emitted operators assume the caller has positioned the PDF current
/// transformation matrix so that `(0, 0)` is the bottom-left corner of the
/// target box and `scene.width × scene.height` are in PDF user units.
pub fn emit_pdf(scene: &Scene, out: &mut String, text_emitter: Option<&mut dyn PdfTextEmitter>) {
    emit_pdf_impl(scene, out, text_emitter, None);
}

/// Emits PDF content-stream vector operators for `scene` into `out`, emitting
/// `/GSn gs` operators for non-opaque `fill-opacity`, `stroke-opacity`,
/// `opacity`, and alpha colors, and returning the deduplicated [`PdfExtGState`]
/// resource definitions to embed in `/Resources /ExtGState`.
pub fn emit_pdf_with_gstates(
    scene: &Scene,
    out: &mut String,
    text_emitter: Option<&mut dyn PdfTextEmitter>,
) -> Vec<PdfExtGState> {
    let mut gstates = GStateTable::default();
    emit_pdf_impl(scene, out, text_emitter, Some(&mut gstates));
    gstates.entries
}

/// Maximum PDF content-stream bytes emitted for one SVG scene (bounds repeated
/// shared clip serialization across many items).
const MAX_PDF_OPS_BYTES: usize = 8 * 1024 * 1024;

fn emit_pdf_impl(
    scene: &Scene,
    out: &mut String,
    mut text_emitter: Option<&mut dyn PdfTextEmitter>,
    mut gstates: Option<&mut GStateTable>,
) {
    let start_len = out.len();
    let h = if scene.height.is_finite() && scene.height > 0.0 {
        scene.height
    } else {
        0.0
    };
    let vb = scene.view_box_transform();
    if !vb.is_identity() && !is_valid_pdf_cm(vb) {
        return;
    }
    out.push_str("q\n");
    // Flip SVG Y-down space into PDF Y-up space.
    write_cm(out, Transform([1.0, 0.0, 0.0, -1.0, 0.0, h]));
    if !vb.is_identity() {
        write_cm(out, vb);
    }

    for item in &scene.items {
        if out.len().saturating_sub(start_len) >= MAX_PDF_OPS_BYTES {
            break;
        }
        match item {
            Item::Path {
                segs,
                fill,
                stroke,
                transform,
                clip,
                opacity,
            } => {
                if *opacity <= 0.0 || segs.is_empty() {
                    continue;
                }
                emit_path_item(
                    out,
                    start_len,
                    segs,
                    fill.as_ref(),
                    stroke.as_ref(),
                    *transform,
                    clip.as_deref(),
                    *opacity,
                    gstates.as_deref_mut(),
                );
            }
            Item::Text(text) => {
                emit_text_item(
                    out,
                    start_len,
                    text,
                    &mut text_emitter,
                    gstates.as_deref_mut(),
                );
            }
            Item::Image { .. } => {
                // Embedded raster images require PDF XObject resources outside the
                // content stream; callers handle image XObjects at the page level.
            }
        }
    }
    out.push_str("Q\n");
}

#[allow(clippy::too_many_arguments)]
fn emit_path_item(
    out: &mut String,
    start_len: usize,
    segs: &[PathSeg],
    fill: Option<&Fill>,
    stroke: Option<&Stroke>,
    transform: Transform,
    clips: Option<&[ClipPath]>,
    opacity: f64,
    mut gstates: Option<&mut GStateTable>,
) {
    if !transform.is_identity() && !is_valid_pdf_cm(transform) {
        return;
    }
    let visible_fill = fill.filter(|f| f.opacity * opacity > 0.0);
    let visible_stroke = stroke.filter(|s| s.width > 0.0 && s.opacity * opacity > 0.0);
    if visible_fill.is_none() && visible_stroke.is_none() {
        return;
    }

    out.push_str("q\n");
    if let Some(clips) = clips {
        for clip in clips {
            if out.len().saturating_sub(start_len) >= MAX_PDF_OPS_BYTES {
                out.push_str("Q\n");
                return;
            }
            emit_clip(out, start_len, clip);
        }
    }
    if !transform.is_identity() {
        write_cm(out, transform);
    }

    match (visible_fill, visible_stroke) {
        (Some(f), Some(s)) => match (&f.paint, &s.paint) {
            (Paint::Solid(fc), Paint::Solid(sc)) if fc.a > 0 && sc.a > 0 => {
                if let Some(gs) = gstates.as_deref_mut() {
                    let fa = (f.opacity * opacity * (f64::from(fc.a) / 255.0)) as f32;
                    let sa = (s.opacity * opacity * (f64::from(sc.a) / 255.0)) as f32;
                    gs.emit_if_needed(out, fa, sa);
                }
                write_fill_rgb(out, *fc);
                write_stroke_state(out, s, *sc);
                write_path_ops(out, segs);
                out.push_str(match f.rule {
                    FillRule::NonZero => "B\n",
                    FillRule::EvenOdd => "B*\n",
                });
            }
            _ => {
                emit_fill_only(out, segs, f, opacity, gstates.as_deref_mut());
                emit_stroke_only(out, segs, s, opacity, gstates);
            }
        },
        (Some(f), None) => emit_fill_only(out, segs, f, opacity, gstates),
        (None, Some(s)) => emit_stroke_only(out, segs, s, opacity, gstates),
        (None, None) => {}
    }

    out.push_str("Q\n");
}

fn emit_fill_only(
    out: &mut String,
    segs: &[PathSeg],
    fill: &Fill,
    item_opacity: f64,
    gstates: Option<&mut GStateTable>,
) {
    let eff_opacity = (fill.opacity * item_opacity).clamp(0.0, 1.0);
    match &fill.paint {
        Paint::Solid(c) => {
            if c.a == 0 {
                return;
            }
            if let Some(gs) = gstates {
                let fa = (eff_opacity * (f64::from(c.a) / 255.0)) as f32;
                gs.emit_if_needed(out, fa, 1.0);
            }
            write_fill_rgb(out, *c);
            write_path_ops(out, segs);
            out.push_str(match fill.rule {
                FillRule::NonZero => "f\n",
                FillRule::EvenOdd => "f*\n",
            });
        }
        Paint::LinearGradient(grad) => {
            emit_linear_gradient_fill(out, segs, fill.rule, grad, eff_opacity, gstates);
        }
        Paint::RadialGradient(grad) => {
            emit_radial_gradient_fill(out, segs, fill.rule, grad, eff_opacity, gstates);
        }
    }
}

fn emit_stroke_only(
    out: &mut String,
    segs: &[PathSeg],
    stroke: &Stroke,
    item_opacity: f64,
    gstates: Option<&mut GStateTable>,
) {
    let color = match &stroke.paint {
        Paint::Solid(c) => *c,
        Paint::LinearGradient(g) => sample_gradient_stops(&g.stops, 0.5, g.spread),
        Paint::RadialGradient(g) => sample_gradient_stops(&g.stops, 0.5, g.spread),
    };
    if color.a == 0 {
        return;
    }
    if let Some(gs) = gstates {
        let sa =
            ((stroke.opacity * item_opacity).clamp(0.0, 1.0) * (f64::from(color.a) / 255.0)) as f32;
        gs.emit_if_needed(out, 1.0, sa);
    }
    write_stroke_state(out, stroke, color);
    write_path_ops(out, segs);
    out.push_str("S\n");
}

/// Emits all child paths of one `<clipPath>` as ONE compound path before a
/// single `W n` (or `W* n` for a single even-odd child) operator so PDF clips
/// to their UNION (matching SVG) without cancelling overlaps between children.
fn emit_clip(out: &mut String, start_len: usize, clip: &ClipPath) {
    let mut emitted_paths = 0usize;
    let mut all_even_odd = true;
    for (cpath, rule) in clip.paths.iter() {
        if cpath.is_empty() {
            continue;
        }
        if out.len().saturating_sub(start_len) >= MAX_PDF_OPS_BYTES {
            break;
        }
        emitted_paths += 1;
        if *rule != FillRule::EvenOdd {
            all_even_odd = false;
        }
        if clip.transform.is_identity() {
            write_path_ops(out, cpath);
        } else {
            let transformed: Vec<PathSeg> = cpath
                .iter()
                .map(|&seg| match seg {
                    PathSeg::MoveTo(x, y) => {
                        let (nx, ny) = clip.transform.apply(x, y);
                        PathSeg::MoveTo(nx, ny)
                    }
                    PathSeg::LineTo(x, y) => {
                        let (nx, ny) = clip.transform.apply(x, y);
                        PathSeg::LineTo(nx, ny)
                    }
                    PathSeg::QuadTo(x1, y1, x, y) => {
                        let (nx1, ny1) = clip.transform.apply(x1, y1);
                        let (nx, ny) = clip.transform.apply(x, y);
                        PathSeg::QuadTo(nx1, ny1, nx, ny)
                    }
                    PathSeg::CubicTo(x1, y1, x2, y2, x, y) => {
                        let (nx1, ny1) = clip.transform.apply(x1, y1);
                        let (nx2, ny2) = clip.transform.apply(x2, y2);
                        let (nx, ny) = clip.transform.apply(x, y);
                        PathSeg::CubicTo(nx1, ny1, nx2, ny2, nx, ny)
                    }
                    PathSeg::Close => PathSeg::Close,
                })
                .collect();
            write_path_ops(out, &transformed);
        }
    }
    if emitted_paths > 0 {
        // Use even-odd only for a single child path; multiple overlapping even-odd
        // children would cancel in their intersection under `W*`, violating SVG union.
        out.push_str(if emitted_paths == 1 && all_even_odd {
            "W* n\n"
        } else {
            "W n\n"
        });
    }
}

/// Approximates a linear gradient fill using clipped perpendicular color bands.
fn emit_linear_gradient_fill(
    out: &mut String,
    segs: &[PathSeg],
    rule: FillRule,
    grad: &LinearGradient,
    fill_opacity: f64,
    mut gstates: Option<&mut GStateTable>,
) {
    if grad.stops.is_empty() {
        return;
    }
    let Some([min_x, min_y, max_x, max_y]) = path_bounds(segs) else {
        return;
    };
    let obb = match grad.units {
        GradientUnits::ObjectBoundingBox => {
            Transform([max_x - min_x, 0.0, 0.0, max_y - min_y, min_x, min_y])
        }
        GradientUnits::UserSpaceOnUse => Transform::identity(),
    };
    let g_xform = obb.multiply(grad.transform);
    let (p1x, p1y) = g_xform.apply(grad.x1, grad.y1);
    let (p2x, p2y) = g_xform.apply(grad.x2, grad.y2);
    let dx = p2x - p1x;
    let dy = p2y - p1y;
    let len_sq = dx * dx + dy * dy;

    out.push_str("q\n");
    write_path_ops(out, segs);
    out.push_str(match rule {
        FillRule::NonZero => "W n\n",
        FillRule::EvenOdd => "W* n\n",
    });

    if len_sq <= 1e-12 {
        let c = sample_gradient_stops(&grad.stops, 0.0, grad.spread);
        if let Some(gs) = gstates {
            let fa = (fill_opacity * (f64::from(c.a) / 255.0)) as f32;
            gs.emit_if_needed(out, fa, 1.0);
        }
        write_fill_rgb(out, c);
        write_rect_fill(out, min_x, min_y, max_x - min_x, max_y - min_y);
        out.push_str("Q\n");
        return;
    }

    let len = len_sq.sqrt();
    let ux = dx / len;
    let uy = dy / len;
    let nx = -uy;
    let ny = ux;

    // Project bbox corners onto gradient axis and perpendicular axis.
    let corners = [
        (min_x, min_y),
        (max_x, min_y),
        (max_x, max_y),
        (min_x, max_y),
    ];
    let mut t_min = f64::INFINITY;
    let mut t_max = f64::NEG_INFINITY;
    let mut s_min = f64::INFINITY;
    let mut s_max = f64::NEG_INFINITY;
    for &(cx, cy) in &corners {
        let rx = cx - p1x;
        let ry = cy - p1y;
        let t = (rx * ux + ry * uy) / len;
        let s = rx * nx + ry * ny;
        t_min = t_min.min(t);
        t_max = t_max.max(t);
        s_min = s_min.min(s);
        s_max = s_max.max(s);
    }
    let pad = 1.0;
    s_min -= pad;
    s_max += pad;

    const BANDS: usize = 32;
    let span = (t_max - t_min).max(1e-6);
    let mut cur_alpha = 10_000_u16;
    for i in 0..BANDS {
        let t0 = t_min + span * (i as f64 / BANDS as f64);
        let t1 = t_min + span * ((i + 1) as f64 / BANDS as f64) + span * 0.005;
        let tm = 0.5 * (t0 + t1);
        let c = sample_gradient_stops(&grad.stops, tm, grad.spread);
        if let Some(gs) = gstates.as_deref_mut() {
            let fa = (fill_opacity * (f64::from(c.a) / 255.0)) as f32;
            let q = GStateTable::quantize(fa);
            if q != cur_alpha {
                gs.emit_alpha(out, fa, 1.0);
                cur_alpha = q;
            }
        }
        write_fill_rgb(out, c);

        let ax = p1x + ux * (t0 * len);
        let ay = p1y + uy * (t0 * len);
        let bx = p1x + ux * (t1 * len);
        let by = p1y + uy * (t1 * len);

        write_pt(out, ax + nx * s_min, ay + ny * s_min);
        out.push_str(" m ");
        write_pt(out, bx + nx * s_min, by + ny * s_min);
        out.push_str(" l ");
        write_pt(out, bx + nx * s_max, by + ny * s_max);
        out.push_str(" l ");
        write_pt(out, ax + nx * s_max, ay + ny * s_max);
        out.push_str(" l h f\n");
    }
    out.push_str("Q\n");
}

/// Approximates a radial gradient fill using clipped concentric ellipses.
fn emit_radial_gradient_fill(
    out: &mut String,
    segs: &[PathSeg],
    rule: FillRule,
    grad: &RadialGradient,
    fill_opacity: f64,
    mut gstates: Option<&mut GStateTable>,
) {
    if grad.stops.is_empty() {
        return;
    }
    let Some([min_x, min_y, max_x, max_y]) = path_bounds(segs) else {
        return;
    };
    let obb = match grad.units {
        GradientUnits::ObjectBoundingBox => {
            Transform([max_x - min_x, 0.0, 0.0, max_y - min_y, min_x, min_y])
        }
        GradientUnits::UserSpaceOnUse => Transform::identity(),
    };
    let g_xform = obb.multiply(grad.transform);

    out.push_str("q\n");
    write_path_ops(out, segs);
    out.push_str(match rule {
        FillRule::NonZero => "W n\n",
        FillRule::EvenOdd => "W* n\n",
    });

    // Base fill with outermost stop color.
    let outer = sample_gradient_stops(&grad.stops, 1.0, grad.spread);
    let mut cur_alpha = 10_000_u16;
    if let Some(gs) = gstates.as_deref_mut() {
        let fa = (fill_opacity * (f64::from(outer.a) / 255.0)) as f32;
        let q = GStateTable::quantize(fa);
        if q != cur_alpha {
            gs.emit_alpha(out, fa, 1.0);
            cur_alpha = q;
        }
    }
    write_fill_rgb(out, outer);
    write_rect_fill(out, min_x, min_y, max_x - min_x, max_y - min_y);

    if grad.r > 1e-9 && (g_xform.is_identity() || is_valid_pdf_cm(g_xform)) {
        if !g_xform.is_identity() {
            write_cm(out, g_xform);
        }
        const RINGS: usize = 24;
        for i in (0..RINGS).rev() {
            let t = (i as f64 + 0.5) / (RINGS as f64);
            let r = grad.r * ((i + 1) as f64 / RINGS as f64);
            let cx = grad.fx + (grad.cx - grad.fx) * t;
            let cy = grad.fy + (grad.cy - grad.fy) * t;
            let c = sample_gradient_stops(&grad.stops, t, grad.spread);
            if let Some(gs) = gstates.as_deref_mut() {
                let fa = (fill_opacity * (f64::from(c.a) / 255.0)) as f32;
                let q = GStateTable::quantize(fa);
                if q != cur_alpha {
                    gs.emit_alpha(out, fa, 1.0);
                    cur_alpha = q;
                }
            }
            write_fill_rgb(out, c);
            write_circle_fill(out, cx, cy, r);
        }
    }
    out.push_str("Q\n");
}

fn emit_text_item(
    out: &mut String,
    start_len: usize,
    item: &TextItem,
    text_emitter: &mut Option<&mut dyn PdfTextEmitter>,
    mut gstates: Option<&mut GStateTable>,
) {
    if item.text.is_empty() || out.len().saturating_sub(start_len) >= MAX_PDF_OPS_BYTES {
        return;
    }
    if !item.transform.is_identity() && !is_valid_pdf_cm(item.transform) {
        return;
    }
    let text_fill_alpha = item.fill.as_ref().map_or(1.0_f32, |f| {
        let ca = match &f.paint {
            Paint::Solid(c) => f64::from(c.a) / 255.0,
            Paint::LinearGradient(g) => {
                f64::from(sample_gradient_stops(&g.stops, 0.5, g.spread).a) / 255.0
            }
            Paint::RadialGradient(g) => {
                f64::from(sample_gradient_stops(&g.stops, 0.5, g.spread).a) / 255.0
            }
        };
        (f.opacity * ca) as f32
    });
    let text_stroke_alpha = item.stroke.as_ref().map_or(1.0_f32, |s| {
        let ca = match &s.paint {
            Paint::Solid(c) => f64::from(c.a) / 255.0,
            Paint::LinearGradient(g) => {
                f64::from(sample_gradient_stops(&g.stops, 0.5, g.spread).a) / 255.0
            }
            Paint::RadialGradient(g) => {
                f64::from(sample_gradient_stops(&g.stops, 0.5, g.spread).a) / 255.0
            }
        };
        (s.opacity * ca) as f32
    });

    if let Some(emitter) = text_emitter.as_deref_mut() {
        out.push_str("q\n");
        if let Some(gs) = gstates.as_deref_mut() {
            gs.emit_if_needed(out, text_fill_alpha, text_stroke_alpha);
        }
        if !item.transform.is_identity() {
            write_cm(out, item.transform);
        }
        write_cm(out, Transform([1.0, 0.0, 0.0, -1.0, item.x, item.y]));
        let handled = emitter.emit_text(item, out);
        out.push_str("Q\n");
        if handled {
            return;
        }
    }

    // Vector stroke fallback when no external PDF font emitter handles the text.
    let (segs, stroke_w) = fallback_text_paths(item);
    if segs.is_empty() {
        return;
    }
    let (color, opacity) = item
        .fill
        .as_ref()
        .map(|f| {
            let c = match &f.paint {
                Paint::Solid(c) => *c,
                Paint::LinearGradient(g) => sample_gradient_stops(&g.stops, 0.5, g.spread),
                Paint::RadialGradient(g) => sample_gradient_stops(&g.stops, 0.5, g.spread),
            };
            (c, f.opacity)
        })
        .or_else(|| {
            item.stroke.as_ref().map(|s| {
                let c = match &s.paint {
                    Paint::Solid(c) => *c,
                    Paint::LinearGradient(g) => sample_gradient_stops(&g.stops, 0.5, g.spread),
                    Paint::RadialGradient(g) => sample_gradient_stops(&g.stops, 0.5, g.spread),
                };
                (c, s.opacity)
            })
        })
        .unwrap_or((Color::BLACK, 1.0));
    if color.a == 0 || opacity <= 0.0 {
        return;
    }

    let fallback_stroke = Stroke {
        paint: Paint::Solid(color),
        width: stroke_w,
        cap: LineCap::Round,
        join: LineJoin::Round,
        ..Stroke::default()
    };
    out.push_str("q\n");
    if let Some(gs) = gstates {
        let sa = (opacity * (f64::from(color.a) / 255.0)) as f32;
        gs.emit_if_needed(out, 1.0, sa);
    }
    if !item.transform.is_identity() {
        write_cm(out, item.transform);
    }
    write_stroke_state(out, &fallback_stroke, color);
    write_path_ops(out, &segs);
    out.push_str("S\nQ\n");
}

fn write_path_ops(out: &mut String, segs: &[PathSeg]) {
    let mut cur = (0.0_f64, 0.0_f64);
    let mut start = (0.0_f64, 0.0_f64);
    for &seg in segs {
        match seg {
            PathSeg::MoveTo(x, y) => {
                write_pt(out, x, y);
                out.push_str(" m\n");
                cur = (x, y);
                start = (x, y);
            }
            PathSeg::LineTo(x, y) => {
                write_pt(out, x, y);
                out.push_str(" l\n");
                cur = (x, y);
            }
            PathSeg::QuadTo(qx, qy, x, y) => {
                // Exact degree elevation from quadratic to cubic Bézier.
                let c1x = cur.0 + (2.0 / 3.0) * (qx - cur.0);
                let c1y = cur.1 + (2.0 / 3.0) * (qy - cur.1);
                let c2x = x + (2.0 / 3.0) * (qx - x);
                let c2y = y + (2.0 / 3.0) * (qy - y);
                write_pt(out, c1x, c1y);
                out.push(' ');
                write_pt(out, c2x, c2y);
                out.push(' ');
                write_pt(out, x, y);
                out.push_str(" c\n");
                cur = (x, y);
            }
            PathSeg::CubicTo(x1, y1, x2, y2, x, y) => {
                write_pt(out, x1, y1);
                out.push(' ');
                write_pt(out, x2, y2);
                out.push(' ');
                write_pt(out, x, y);
                out.push_str(" c\n");
                cur = (x, y);
            }
            PathSeg::Close => {
                out.push_str("h\n");
                cur = start;
            }
        }
    }
}

fn write_stroke_state(out: &mut String, stroke: &Stroke, color: Color) {
    write_stroke_rgb(out, color);
    write_num(out, stroke.width);
    out.push_str(" w\n");
    let cap = match stroke.cap {
        LineCap::Butt => 0,
        LineCap::Round => 1,
        LineCap::Square => 2,
    };
    let join = match stroke.join {
        LineJoin::Miter => 0,
        LineJoin::Round => 1,
        LineJoin::Bevel => 2,
    };
    let _ = writeln!(out, "{cap} J\n{join} j");
    write_num(out, stroke.miter_limit.max(1.0));
    out.push_str(" M\n");
    if stroke.dash_array.is_empty() {
        out.push_str("[] 0 d\n");
    } else {
        out.push('[');
        for (i, &d) in stroke.dash_array.iter().enumerate() {
            if i > 0 {
                out.push(' ');
            }
            write_num(out, d.max(0.0));
        }
        out.push_str("] ");
        write_num(out, stroke.dash_offset);
        out.push_str(" d\n");
    }
}

fn write_fill_rgb(out: &mut String, c: Color) {
    write_num(out, f64::from(c.r) / 255.0);
    out.push(' ');
    write_num(out, f64::from(c.g) / 255.0);
    out.push(' ');
    write_num(out, f64::from(c.b) / 255.0);
    out.push_str(" rg\n");
}

fn write_stroke_rgb(out: &mut String, c: Color) {
    write_num(out, f64::from(c.r) / 255.0);
    out.push(' ');
    write_num(out, f64::from(c.g) / 255.0);
    out.push(' ');
    write_num(out, f64::from(c.b) / 255.0);
    out.push_str(" RG\n");
}

fn write_cm(out: &mut String, t: Transform) {
    for (i, &v) in t.0.iter().enumerate() {
        if i > 0 {
            out.push(' ');
        }
        write_num(out, v);
    }
    out.push_str(" cm\n");
}

fn write_rect_fill(out: &mut String, x: f64, y: f64, w: f64, h: f64) {
    write_pt(out, x, y);
    out.push(' ');
    write_pt(out, w, h);
    out.push_str(" re f\n");
}

fn write_circle_fill(out: &mut String, cx: f64, cy: f64, r: f64) {
    let k = r * KAPPA;
    let segs = [
        PathSeg::MoveTo(cx + r, cy),
        PathSeg::CubicTo(cx + r, cy + k, cx + k, cy + r, cx, cy + r),
        PathSeg::CubicTo(cx - k, cy + r, cx - r, cy + k, cx - r, cy),
        PathSeg::CubicTo(cx - r, cy - k, cx - k, cy - r, cx, cy - r),
        PathSeg::CubicTo(cx + k, cy - r, cx + r, cy - k, cx + r, cy),
        PathSeg::Close,
    ];
    write_path_ops(out, &segs);
    out.push_str("f\n");
}

fn write_pt(out: &mut String, x: f64, y: f64) {
    write_num(out, x);
    out.push(' ');
    write_num(out, y);
}

/// Maximum magnitude emitted for any single PDF number so `v * 10_000.0` stays
/// well within exact `f64` integer precision and PDF viewer real limits.
const MAX_PDF_NUM: f64 = 1.0e9;

fn round_pdf_num(v: f64) -> f64 {
    if !v.is_finite() {
        return f64::NAN;
    }
    let clamped = v.clamp(-MAX_PDF_NUM, MAX_PDF_NUM);
    let scaled = clamped * 10_000.0;
    if !scaled.is_finite() {
        return f64::NAN;
    }
    scaled.round() / 10_000.0
}

/// Returns `true` if `t` is finite and non-singular both before and after
/// 4-decimal PDF number rounding (so `write_cm` never writes `0 0 0 0 0 0 cm`).
fn is_valid_pdf_cm(t: Transform) -> bool {
    if !t.is_finite() {
        return false;
    }
    let [a, b, c, d, _, _] = t.0;
    let det = a * d - b * c;
    if !det.is_finite() || det.abs() <= 1e-12 {
        return false;
    }
    let ra = round_pdf_num(a);
    let rb = round_pdf_num(b);
    let rc = round_pdf_num(c);
    let rd = round_pdf_num(d);
    let rdet = ra * rd - rb * rc;
    rdet.is_finite() && rdet.abs() > 1e-12
}

fn write_num(out: &mut String, v: f64) {
    if !v.is_finite() {
        out.push('0');
        return;
    }
    let clamped = v.clamp(-MAX_PDF_NUM, MAX_PDF_NUM);
    let scaled_raw = clamped * 10_000.0;
    if !scaled_raw.is_finite() {
        out.push('0');
        return;
    }
    let scaled = scaled_raw.round();
    if !scaled.is_finite() || scaled == 0.0 {
        out.push('0');
        return;
    }
    let clean = scaled / 10_000.0;
    if !clean.is_finite() {
        out.push('0');
        return;
    }
    let formatted = format!("{clean:.4}");
    let trimmed = formatted.trim_end_matches('0').trim_end_matches('.');
    if trimmed == "-0" || trimmed.is_empty() {
        out.push('0');
    } else {
        out.push_str(trimmed);
    }
}

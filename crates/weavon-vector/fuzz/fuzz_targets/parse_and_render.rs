#![no_main]
//! Fuzzes SVG parsing, PDF vector emission, anti-aliased rasterization, and
//! PNG encoding with tight resource limits.

use libfuzzer_sys::fuzz_target;
use weavon_vector::{SvgLimits, emit_pdf, encode_png, parse_svg, render};

fuzz_target!(|data: &[u8]| {
    let limits = SvgLimits {
        max_bytes: 64 * 1024,
        max_elements: 1_024,
        max_depth: 32,
        max_path_segments: 8_192,
        max_use_expansions: 64,
        max_raster_dim: 256,
    };
    let Ok((scene, _unsupported)) = parse_svg(data, &limits) else {
        return;
    };
    let mut pdf = String::new();
    let _ = emit_pdf(&scene, &mut pdf, None);
    if let Ok(rgba) = render(&scene, 1.0, &limits, None) {
        let _ = encode_png(&rgba);
    }
});

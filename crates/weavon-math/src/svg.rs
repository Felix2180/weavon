//! Convert-time SVG rendering of TeX math (ADR 31).
//!
//! The renderer lays out the expression tree as nested boxes in em, after
//! the TeX rules for math styles, atom spacing, scripts, fractions,
//! radicals and delimiters. It then writes one self-contained `<svg>`
//! element. Glyph runs are SVG text in the math font stack of the reader;
//! rules, radicals, accents and stretched delimiters are vector shapes.

mod boxes;
mod layout;
mod metrics;
mod shapes;
#[cfg(test)]
mod tests;

use crate::render::Unsupported;
use crate::tree::Exp;

/// Writes the `<svg>` element of a parsed formula. `max_depth` limits the
/// nesting of the layout.
pub(crate) fn render(
    items: &[Exp],
    display: bool,
    tex: &str,
    max_depth: usize,
) -> Result<String, Unsupported> {
    let formula = layout::Layout::new(max_depth).formula(items, display)?;
    boxes::write(&formula, display, tex)
}

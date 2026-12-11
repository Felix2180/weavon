//! The `cmap` table: subtable selection, character lookup and the coverage summary.

use std::cmp::Ordering;

use super::{CmapSub, CoverageSummary, Face, Span};
use crate::fallback::ScriptId;
use crate::reader::{binary_search, slice, u16_at, u32_at};

/// Selects the best Unicode `cmap` subtable.
pub(super) fn select_cmap(cmap: &[u8]) -> Option<CmapSub> {
    let count = usize::from(u16_at(cmap, 2)?);
    let mut best: Option<(u8, CmapSub)> = None;
    for i in 0..count {
        let rec = 4 + 8 * i;
        let (Some(platform), Some(encoding), Some(off)) = (
            u16_at(cmap, rec),
            u16_at(cmap, rec + 2),
            u32_at(cmap, rec + 4),
        ) else {
            break;
        };
        let Ok(off) = usize::try_from(off) else {
            continue;
        };
        let Some(format) = u16_at(cmap, off) else {
            continue;
        };
        let len = match format {
            4 | 6 => u16_at(cmap, off + 2).map(usize::from),
            12 | 13 => u32_at(cmap, off + 4).and_then(|l| usize::try_from(l).ok()),
            _ => None,
        };
        let Some(len) = len else { continue };
        if slice(cmap, off, len).is_none() {
            continue;
        }
        let unicode = platform == 0 || (platform == 3 && (encoding == 1 || encoding == 10));
        let symbol = platform == 3 && encoding == 0;
        let score = match (format, unicode, symbol) {
            (12, true, _) => 6,
            (4, true, _) => 5,
            (6, true, _) => 4,
            (13, true, _) => 3,
            (4 | 6 | 12, _, true) => 2,
            _ => 0,
        };
        if score > 0 && best.as_ref().is_none_or(|(s, _)| score > *s) {
            best = Some((
                score,
                CmapSub {
                    span: Span { off, len },
                    format,
                    symbol,
                },
            ));
        }
    }
    best.map(|(_, sub)| sub)
}

/// Looks up `code` in a `cmap` subtable.
pub(super) fn cmap_lookup(sub: &[u8], format: u16, code: u32) -> Option<u16> {
    match format {
        4 => {
            let code = u16::try_from(code).ok()?;
            let seg_x2 = usize::from(u16_at(sub, 6)?);
            let seg = seg_x2 / 2;
            let ends = 14;
            let starts = ends + seg_x2 + 2;
            let deltas = starts + seg_x2;
            let ranges = deltas + seg_x2;
            // Find the first segment whose end code is not below `code`.
            let mut lo = 0usize;
            let mut hi = seg;
            while lo < hi {
                let mid = lo + (hi - lo) / 2;
                if u16_at(sub, ends + 2 * mid)? < code {
                    lo = mid + 1;
                } else {
                    hi = mid;
                }
            }
            let i = lo;
            if i >= seg {
                return None;
            }
            let start = u16_at(sub, starts + 2 * i)?;
            if code < start {
                return None;
            }
            let delta = u16_at(sub, deltas + 2 * i)?;
            let range_pos = ranges + 2 * i;
            let range = usize::from(u16_at(sub, range_pos)?);
            if range == 0 {
                return Some(code.wrapping_add(delta));
            }
            let pos = range_pos + range + 2 * usize::from(code - start);
            let g = u16_at(sub, pos)?;
            if g == 0 {
                None
            } else {
                Some(g.wrapping_add(delta))
            }
        }
        6 => {
            let first = u32::from(u16_at(sub, 6)?);
            let count = u32::from(u16_at(sub, 8)?);
            let i = code.checked_sub(first)?;
            if i >= count {
                return None;
            }
            u16_at(sub, 10 + 2 * usize::try_from(i).ok()?)
        }
        12 | 13 => {
            let n = usize::try_from(u32_at(sub, 12)?).ok()?;
            let n = n.min(sub.len().saturating_sub(16) / 12);
            let off = binary_search(sub, 16, n, 12, |o| {
                let s = u32_at(sub, o)?;
                let e = u32_at(sub, o + 4)?;
                Some(if e < code {
                    Ordering::Less
                } else if s > code {
                    Ordering::Greater
                } else {
                    Ordering::Equal
                })
            })?;
            let s = u32_at(sub, off)?;
            let g = u32_at(sub, off + 8)?;
            let g = if format == 12 {
                g.checked_add(code - s)?
            } else {
                g
            };
            u16::try_from(g).ok()
        }
        _ => None,
    }
}

impl<'a> Face<'a> {
    /// Returns `true` when the selected `cmap` subtable is format 13
    /// (many-to-one range mapping, used by placeholder fonts such as macOS
    /// `LastResort`).
    pub fn is_many_to_one_cmap(&self) -> bool {
        self.idx.cmap.is_some_and(|sub| sub.format == 13)
    }

    /// Extracts a compact [`CoverageSummary`] from the `cmap` table in
    /// `O(segments)` time without scanning individual glyphs.
    pub fn coverage_summary(&self) -> CoverageSummary {
        let mut summary = CoverageSummary::default();
        let Some(sub) = self.idx.cmap else {
            return summary;
        };
        if sub.format == 13 {
            return summary;
        }
        let data = self.table(sub.span);
        match sub.format {
            4 => {
                if let Some(seg_x2) = u16_at(data, 6).map(usize::from) {
                    let seg = seg_x2 / 2;
                    let ends = 14;
                    let starts = ends + seg_x2 + 2;
                    for i in 0..seg {
                        let (Some(start), Some(end)) =
                            (u16_at(data, starts + 2 * i), u16_at(data, ends + 2 * i))
                        else {
                            break;
                        };
                        if start == 0xFFFF && end == 0xFFFF {
                            continue;
                        }
                        summary.mark_range(u32::from(start), u32::from(end));
                    }
                }
            }
            6 => {
                if let (Some(first), Some(count)) = (
                    u16_at(data, 6).map(u32::from),
                    u16_at(data, 8).map(u32::from),
                ) && count > 0
                {
                    summary.mark_range(first, first.saturating_add(count - 1));
                }
            }
            12 => {
                if let Some(n) = u32_at(data, 12).and_then(|v| usize::try_from(v).ok()) {
                    let n = n.min(data.len().saturating_sub(16) / 12);
                    for i in 0..n {
                        let o = 16 + 12 * i;
                        let (Some(s), Some(e), Some(g)) =
                            (u32_at(data, o), u32_at(data, o + 4), u32_at(data, o + 8))
                        else {
                            break;
                        };
                        if g != 0 || e > s {
                            summary.mark_range(s, e);
                        }
                    }
                }
            }
            _ => {}
        }
        for &script in ScriptId::ALL {
            let probes = script.probe_chars();
            if probes.is_empty() {
                continue;
            }
            let min_hits = match script {
                ScriptId::Math
                | ScriptId::Symbols
                | ScriptId::Emoji
                | ScriptId::FullwidthPunct
                | ScriptId::RareHan => 1,
                _ => probes.len().min(2),
            };
            let hits = probes.iter().filter(|&&c| self.glyph(c).is_some()).count();
            if hits >= min_hits {
                summary.script_mask |= script.bit();
            }
        }
        summary
    }
}

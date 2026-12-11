use super::*;

/// Scans forward from `start` through the current whitespace-delimited token
/// once (O(token length)), returning `Some((token_end, forbids_auto_hyphen))`,
/// or `None` if the token is already guaranteed to push `items` past
/// [`MAX_KP_ITEMS`].
pub(super) fn scan_token_forbids_auto_hyphen(
    pieces: &[Piece],
    start: usize,
    current_items: usize,
) -> Option<(usize, bool)> {
    let mut end = start;
    let mut forbids = false;
    let mut min_new_boxes = 0usize;
    while end < pieces.len() && !matches!(pieces[end], Piece::Space(_) | Piece::Break) {
        match &pieces[end] {
            Piece::Text(text, _) => {
                if !forbids
                    && (text.contains("://")
                        || text.contains("www.")
                        || text.contains(['@', '/', '\\', '_']))
                {
                    forbids = true;
                }
                if text.chars().any(|c| c != '\u{00AD}') {
                    min_new_boxes += 1;
                }
            }
            Piece::Image(_)
            | Piece::Math(_)
            | Piece::Checkbox(..)
            | Piece::Ruby(_)
            | Piece::TocPage(..) => {
                min_new_boxes += 1;
            }
            Piece::Soft | Piece::Anchor(_) | Piece::Space(_) | Piece::Break => {}
        }
        if current_items + min_new_boxes > MAX_KP_ITEMS {
            return None;
        }
        end += 1;
    }
    Some((end, forbids))
}

/// Output of [`build_items`] / [`build_items_cjk`]: the Knuth–Plass item
/// stream, anchor attachment points, an RTL flag, and whether CJK glue /
/// punctuation rules are active.
pub(super) struct BuiltItems {
    pub(super) items: Vec<KpItem>,
    pub(super) anchors: Vec<(usize, String)>,
    pub(super) has_rtl: bool,
    pub(super) has_cjk_items: bool,
}

/// Converts a `Piece::Break`-free slice into a Knuth–Plass item stream plus
/// anchor attachment points and an RTL flag, returning `None` immediately when
/// the item stream exceeds [`MAX_KP_ITEMS`].
pub(super) fn build_items(
    pieces: &[Piece],
    config: BreakConfig,
    ts: &mut Typeset,
) -> Option<BuiltItems> {
    let cap = pieces
        .len()
        .saturating_mul(2)
        .saturating_add(2)
        .min(MAX_KP_ITEMS + 2);
    let mut items: Vec<KpItem> = Vec::with_capacity(cap);
    let mut anchors: Vec<(usize, String)> = Vec::new();
    let mut has_rtl = false;
    let mut has_box = false;
    let mut pending_space: Option<StyleId> = None;
    let mut token_end = 0usize;
    let mut token_forbids_auto = false;

    for (piece_idx, piece) in pieces.iter().enumerate() {
        if items.len() > MAX_KP_ITEMS {
            return None;
        }
        match piece {
            Piece::Anchor(id) => {
                anchors.push((items.len(), id.clone()));
            }
            Piece::Space(style) => {
                if has_box && pending_space.is_none() {
                    pending_space = Some(*style);
                }
            }
            Piece::Soft => {
                if has_box && pending_space.is_none() {
                    let after_non_hyphen_penalty = matches!(
                        items.last(),
                        Some(KpItem::Penalty {
                            insert_hyphen: None,
                            ..
                        })
                    );
                    if !after_non_hyphen_penalty {
                        let after_hyphen = matches!(
                            items.last(),
                            Some(KpItem::Box {
                                payload: BoxPayload::Text { text, .. },
                                ..
                            }) if text.ends_with(['-', '\u{2010}'])
                        );
                        items.push(KpItem::Penalty {
                            width: 0.0,
                            penalty: if after_hyphen {
                                EXPLICIT_HYPHEN_PENALTY
                            } else {
                                SOFT_PENALTY
                            },
                            flagged: after_hyphen,
                            auto_hyphen: false,
                            insert_hyphen: None,
                            hyphen_right_prot: 0.0,
                        });
                    }
                }
            }
            Piece::Break => {}
            Piece::Text(raw_text, style_id) => {
                if config.hyphens == Hyphens::Auto && piece_idx >= token_end {
                    let (end, forbids) =
                        scan_token_forbids_auto_hyphen(pieces, piece_idx, items.len())?;
                    token_end = end;
                    token_forbids_auto = forbids;
                }
                if let Some(space_style) = pending_space.take() {
                    push_space_glue(&mut items, space_style, ts);
                }
                let (clean, soft_offsets) = hyphen::strip_soft_hyphens(raw_text);
                if clean.is_empty() {
                    continue;
                }
                if clean.chars().any(is_rtl) {
                    has_rtl = true;
                }
                let style = ts.style(*style_id).clone();
                let expandable = !style.mono;
                let allow_auto = config.hyphens == Hyphens::Auto
                    && !style.mono
                    && !style.caps
                    && style.scale >= 0.85
                    && soft_offsets.is_empty()
                    && !token_forbids_auto;

                let (breaks, is_auto) = if !soft_offsets.is_empty() {
                    if config.hyphens == Hyphens::None {
                        (Vec::new(), false)
                    } else {
                        (soft_offsets, false)
                    }
                } else if allow_auto {
                    (
                        hyphen::opportunities(&clean, &[], config.lang, Hyphens::Auto),
                        true,
                    )
                } else {
                    (Vec::new(), false)
                };

                let hyphen_w = if breaks.is_empty() {
                    0.0
                } else {
                    ts.measure("-", *style_id)
                };
                let hyphen_rp = hyphen_w * right_protrusion_factor('-');

                let mut prev = 0usize;
                for &offset in &breaks {
                    if offset <= prev || offset >= clean.len() || !clean.is_char_boundary(offset) {
                        continue;
                    }
                    push_text_box(
                        &mut items,
                        clean.get(prev..offset).unwrap_or(""),
                        *style_id,
                        expandable,
                        ts,
                    );
                    items.push(KpItem::Penalty {
                        width: hyphen_w,
                        penalty: HYPHEN_PENALTY,
                        flagged: true,
                        auto_hyphen: is_auto,
                        insert_hyphen: Some(*style_id),
                        hyphen_right_prot: hyphen_rp,
                    });
                    if items.len() > MAX_KP_ITEMS {
                        return None;
                    }
                    prev = offset;
                }
                push_text_box(
                    &mut items,
                    clean.get(prev..).unwrap_or(""),
                    *style_id,
                    expandable,
                    ts,
                );
                has_box = true;
            }
            Piece::Image(image) => {
                if let Some(space_style) = pending_space.take() {
                    push_space_glue(&mut items, space_style, ts);
                }
                let (w, h) = fit(
                    (image.width, image.height),
                    config.width,
                    image.inline_cap(),
                );
                items.push(KpItem::Box {
                    width: w,
                    expandable_width: 0.0,
                    payload: BoxPayload::Image {
                        index: image.index,
                        height: h,
                        alt: image.alt.clone(),
                        style: image.style,
                        align: image.align,
                        baseline: image.baseline_at(h),
                    },
                });
                has_box = true;
            }
            Piece::Math(math) => {
                if let Some(space_style) = pending_space.take() {
                    push_space_glue(&mut items, space_style, ts);
                }
                items.push(KpItem::Box {
                    width: math.width,
                    expandable_width: 0.0,
                    payload: BoxPayload::Math(*math),
                });
                has_box = true;
            }
            Piece::Checkbox(kind, style_id) => {
                if let Some(space_style) = pending_space.take() {
                    push_space_glue(&mut items, space_style, ts);
                }
                let size = ts.style(*style_id).font_size();
                items.push(KpItem::Box {
                    width: Checkbox::advance(size),
                    expandable_width: 0.0,
                    payload: BoxPayload::Checkbox(*kind, *style_id),
                });
                has_box = true;
            }
            Piece::Ruby(ruby) => {
                if let Some(space_style) = pending_space.take() {
                    push_space_glue(&mut items, space_style, ts);
                }
                items.push(KpItem::Box {
                    width: ruby.width,
                    expandable_width: 0.0,
                    payload: BoxPayload::Ruby(ruby.clone()),
                });
                has_box = true;
            }
            // A table of contents page number breaks like text. The leader that
            // fills the gap is sized after the lines are built.
            Piece::TocPage(text, style_id, _) => {
                if let Some(space_style) = pending_space.take() {
                    push_space_glue(&mut items, space_style, ts);
                }
                let expandable = !ts.style(*style_id).mono;
                push_text_box(&mut items, text, *style_id, expandable, ts);
                has_box = true;
            }
        }
        if items.len() > MAX_KP_ITEMS {
            return None;
        }
    }

    // Trim any trailing non-box items before adding the finishing glue/penalty.
    while matches!(
        items.last(),
        Some(KpItem::Glue { .. } | KpItem::Penalty { .. })
    ) {
        items.pop();
    }
    if items.is_empty() {
        return Some(BuiltItems {
            items,
            anchors,
            has_rtl,
            has_cjk_items: false,
        });
    }

    // Classic Knuth–Plass paragraph finishing glue (0 + inf - 0) and forced break.
    items.push(KpItem::Glue {
        width: 0.0,
        stretch: INF_STRETCH,
        shrink: 0.0,
        kind: GlueKind::Finishing,
    });
    items.push(KpItem::Penalty {
        width: 0.0,
        penalty: NEG_INF_PENALTY,
        flagged: false,
        auto_hyphen: false,
        insert_hyphen: None,
        hyphen_right_prot: 0.0,
    });
    if items.len() > MAX_KP_ITEMS {
        return None;
    }

    Some(BuiltItems {
        items,
        anchors,
        has_rtl,
        has_cjk_items: false,
    })
}

/// Returns the first visible character of the next text piece at or after
/// `start`, stopping at spaces, breaks, or non-text boxes (including adjacent
/// ruby annotations) so ruby overhang never crosses a box boundary.
pub(super) fn peek_next_piece_char(pieces: &[Piece], start: usize) -> Option<char> {
    for piece in pieces.get(start..)? {
        match piece {
            Piece::Anchor(_) | Piece::Soft => continue,
            Piece::Text(text, _) | Piece::TocPage(text, _, _) => {
                if let Some(ch) = text.chars().find(|&c| c != '\u{00AD}') {
                    return Some(ch);
                }
            }
            Piece::Space(_)
            | Piece::Break
            | Piece::Image(_)
            | Piece::Math(_)
            | Piece::Checkbox(..)
            | Piece::Ruby(_) => return None,
        }
    }
    None
}

pub(super) fn push_space_glue(items: &mut Vec<KpItem>, style: StyleId, ts: &mut Typeset) {
    let sw = ts.measure(" ", style);
    items.push(KpItem::Glue {
        width: sw,
        stretch: sw * 0.5,
        shrink: sw * (1.0 / 3.0),
        kind: GlueKind::WordSpace(style),
    });
}

pub(super) fn push_text_box(
    items: &mut Vec<KpItem>,
    slice: &str,
    style: StyleId,
    expandable: bool,
    ts: &mut Typeset,
) {
    let w = ts.measure(slice, style);
    let left_prot = slice.chars().next().map_or(0.0, |c| {
        let factor = left_protrusion_factor(c);
        if factor > 0.0 {
            let mut buf = [0u8; 4];
            ts.measure(c.encode_utf8(&mut buf), style) * factor
        } else {
            0.0
        }
    });
    let right_prot = slice.chars().next_back().map_or(0.0, |c| {
        let factor = right_protrusion_factor(c);
        if factor > 0.0 {
            let mut buf = [0u8; 4];
            ts.measure(c.encode_utf8(&mut buf), style) * factor
        } else {
            0.0
        }
    });
    items.push(KpItem::Box {
        width: w,
        expandable_width: if expandable { w } else { 0.0 },
        payload: BoxPayload::Text {
            text: slice.to_owned(),
            style,
            expandable,
            left_prot,
            right_prot,
            raw_width: w,
            lead_shift: 0.0,
            prefer_cjk_font: false,
        },
    });
}

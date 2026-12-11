use super::*;

/// Converts a CJK-bearing `Piece::Break`-free slice into a Knuth–Plass item
/// stream with stretchable/shrinkable inter-character glue (`kanjiskip`),
/// automatic CJK–Latin/digit spacing (`text-autospace`), adjacent fullwidth
/// punctuation compression and line-edge trimming (`text-spacing-trim`), and
/// full CLReq/JLReq/KLReq kinsoku rules across inline boundaries.
pub(super) fn build_items_cjk(
    pieces: &[Piece],
    config: BreakConfig,
    ts: &mut Typeset,
) -> Option<BuiltItems> {
    // Fast linear pre-check so adversarial 100,000-char CJK paragraphs bail
    // out before building an oversized item stream.
    let mut est_atoms = 0usize;
    for piece in pieces {
        match piece {
            Piece::Text(text, _) => {
                est_atoms += if text.len() <= 4 {
                    1
                } else {
                    text.chars().count()
                };
            }
            Piece::Image(_)
            | Piece::Math(_)
            | Piece::Checkbox(..)
            | Piece::Ruby(_)
            | Piece::TocPage(..) => {
                est_atoms += 1;
            }
            Piece::Space(_) | Piece::Soft | Piece::Break | Piece::Anchor(_) => {}
        }
        if est_atoms * 2 > MAX_KP_ITEMS {
            return None;
        }
    }

    let has_cjk_fallback = ts.fonts_mut().has_cjk_fallback();
    let cap = (est_atoms * 2 + 4).min(MAX_KP_ITEMS + 2);
    let mut items: Vec<KpItem> = Vec::with_capacity(cap);
    let mut anchors: Vec<(usize, String)> = Vec::new();
    let mut has_rtl = false;
    let mut prev_side: Option<BoundarySide> = None;
    let mut prev_was_ruby = false;
    let mut pending_space: Option<StyleId> = None;
    let mut pending_soft = false;

    for (piece_idx, piece) in pieces.iter().enumerate() {
        if items.len() > MAX_KP_ITEMS {
            return None;
        }
        match piece {
            Piece::Anchor(id) => anchors.push((items.len(), id.clone())),
            Piece::Space(style) => {
                if prev_side.is_some() && pending_space.is_none() {
                    pending_space = Some(*style);
                    pending_soft = false;
                }
            }
            Piece::Soft => {
                if prev_side.is_some() && pending_space.is_none() {
                    pending_soft = true;
                }
            }
            Piece::Break => {}
            Piece::Text(raw_text, style_id) => {
                // Fast zero-allocation path for single-character CJK atoms
                // (the common case after `words()` splits CJK text at UAX #14
                // break points): skips `strip_soft_hyphens`, `RunStyle::clone`,
                // and `grapheme_clusters`.
                let mut fast_chars = raw_text.chars();
                if let (Some(first_ch), None) = (fast_chars.next(), fast_chars.next())
                    && first_ch != '\u{00AD}'
                    && first_ch != '’'
                    && cjk::is_cjk_atom(first_ch)
                    && !is_rtl(first_ch)
                {
                    prev_was_ruby = false;
                    let (size, font, expandable, is_sup_sub) = {
                        let st = ts.style(*style_id);
                        (
                            st.font_size(),
                            st.font(),
                            !st.mono,
                            st.rise.abs() > 0.05 && st.scale < 0.85,
                        )
                    };
                    let class = cjk::classify_char(first_ch);
                    let mut pm = if class.is_fullwidth_punct() {
                        cjk::measure_punct(
                            first_ch,
                            class,
                            font,
                            size,
                            config.spacing_trim,
                            ts.fonts_mut(),
                        )
                    } else {
                        let w = ts.measure_prefer_cjk(raw_text, *style_id);
                        PunctMetrics {
                            raw_width: w,
                            left_trim: 0.0,
                            right_trim: 0.0,
                        }
                    };
                    if prev_side.is_none()
                        && pm.left_trim > 0.0
                        && !config.spacing_trim.trims_para_start()
                    {
                        pm.left_trim = 0.0;
                    }
                    emit_cjk_transition(
                        &mut items,
                        prev_side,
                        BoundarySide {
                            ch: first_ch,
                            class,
                            trim: pm.left_trim,
                            size,
                            is_sup_sub,
                        },
                        &mut pending_space,
                        &mut pending_soft,
                        config,
                        ts,
                    );
                    let ink_w = pm.ink_width();
                    items.push(KpItem::Box {
                        width: ink_w,
                        expandable_width: if expandable { ink_w } else { 0.0 },
                        payload: BoxPayload::Text {
                            text: raw_text.clone(),
                            style: *style_id,
                            expandable,
                            left_prot: 0.0,
                            right_prot: 0.0,
                            raw_width: pm.raw_width,
                            lead_shift: -pm.left_trim,
                            prefer_cjk_font: has_cjk_fallback,
                        },
                    });
                    prev_side = Some(BoundarySide {
                        ch: first_ch,
                        class,
                        trim: pm.right_trim,
                        size,
                        is_sup_sub,
                    });
                    continue;
                }

                let (clean, soft_offsets) = hyphen::strip_soft_hyphens(raw_text);
                if clean.is_empty() {
                    continue;
                }
                prev_was_ruby = false;
                if clean.chars().any(is_rtl) {
                    has_rtl = true;
                }
                let style = ts.style(*style_id).clone();
                let size = style.font_size();
                let font = style.font();
                let expandable = !style.mono;
                let is_sup_sub = style.rise.abs() > 0.05 && style.scale < 0.85;

                if style.mono && !cjk::has_cjk(&clean) {
                    let first_ch = clean.chars().next().unwrap_or(' ');
                    let last_ch = clean.chars().next_back().unwrap_or(' ');
                    let first_class = mono_edge_class(first_ch);
                    let last_class = mono_edge_class(last_ch);
                    emit_cjk_transition(
                        &mut items,
                        prev_side,
                        BoundarySide {
                            ch: first_ch,
                            class: first_class,
                            trim: 0.0,
                            size,
                            is_sup_sub,
                        },
                        &mut pending_space,
                        &mut pending_soft,
                        config,
                        ts,
                    );
                    push_text_box(&mut items, &clean, *style_id, expandable, ts);
                    prev_side = Some(BoundarySide {
                        ch: last_ch,
                        class: last_class,
                        trim: 0.0,
                        size,
                        is_sup_sub,
                    });
                    continue;
                }

                // Walk grapheme clusters, splitting CJK atoms individually and
                // keeping contiguous non-CJK words intact for Latin hyphenation.
                let clusters = grapheme_clusters(&clean);
                let mut ci = 0usize;
                while ci < clusters.len() {
                    if items.len() > MAX_KP_ITEMS {
                        return None;
                    }
                    let cluster = clusters[ci];
                    let first_ch = cluster.chars().next().unwrap_or(' ');
                    let is_latin_apostrophe = first_ch == '’'
                        && ci > 0
                        && ci + 1 < clusters.len()
                        && clusters[ci - 1]
                            .chars()
                            .last()
                            .is_some_and(|c| c.is_ascii_alphanumeric())
                        && clusters[ci + 1]
                            .chars()
                            .next()
                            .is_some_and(|c| c.is_ascii_alphanumeric());
                    if cjk::is_cjk_atom(first_ch) && !is_latin_apostrophe {
                        let class = cjk::classify_char(first_ch);
                        let mut pm = if cluster.chars().count() == 1 && class.is_fullwidth_punct() {
                            cjk::measure_punct(
                                first_ch,
                                class,
                                font,
                                size,
                                config.spacing_trim,
                                ts.fonts_mut(),
                            )
                        } else {
                            let w = ts.measure_prefer_cjk(cluster, *style_id);
                            PunctMetrics {
                                raw_width: w,
                                left_trim: 0.0,
                                right_trim: 0.0,
                            }
                        };
                        if prev_side.is_none()
                            && pm.left_trim > 0.0
                            && !config.spacing_trim.trims_para_start()
                        {
                            pm.left_trim = 0.0;
                        }
                        emit_cjk_transition(
                            &mut items,
                            prev_side,
                            BoundarySide {
                                ch: first_ch,
                                class,
                                trim: pm.left_trim,
                                size,
                                is_sup_sub,
                            },
                            &mut pending_space,
                            &mut pending_soft,
                            config,
                            ts,
                        );
                        let ink_w = pm.ink_width();
                        items.push(KpItem::Box {
                            width: ink_w,
                            expandable_width: if expandable { ink_w } else { 0.0 },
                            payload: BoxPayload::Text {
                                text: cluster.to_owned(),
                                style: *style_id,
                                expandable,
                                left_prot: 0.0,
                                right_prot: 0.0,
                                raw_width: pm.raw_width,
                                lead_shift: -pm.left_trim,
                                prefer_cjk_font: has_cjk_fallback,
                            },
                        });
                        prev_side = Some(BoundarySide {
                            ch: first_ch,
                            class,
                            trim: pm.right_trim,
                            size,
                            is_sup_sub,
                        });
                        ci += 1;
                    } else {
                        let run_start_ptr = cluster.as_ptr() as usize;
                        let base_ptr = clean.as_ptr() as usize;
                        let run_byte_start = run_start_ptr.saturating_sub(base_ptr);
                        let mut run_byte_end = run_byte_start + cluster.len();
                        ci += 1;
                        while ci < clusters.len() {
                            let next_c = clusters[ci].chars().next().unwrap_or(' ');
                            let next_is_latin_apos = next_c == '’'
                                && ci + 1 < clusters.len()
                                && clusters[ci - 1]
                                    .chars()
                                    .last()
                                    .is_some_and(|c| c.is_ascii_alphanumeric())
                                && clusters[ci + 1]
                                    .chars()
                                    .next()
                                    .is_some_and(|c| c.is_ascii_alphanumeric());
                            if cjk::is_cjk_atom(next_c) && !next_is_latin_apos {
                                break;
                            }
                            run_byte_end += clusters[ci].len();
                            ci += 1;
                        }
                        let run = clean.get(run_byte_start..run_byte_end).unwrap_or("");
                        if run.is_empty() {
                            continue;
                        }
                        let r_first = run.chars().next().unwrap_or(' ');
                        let r_last = run.chars().next_back().unwrap_or(' ');
                        let r_first_class = if style.mono {
                            mono_edge_class(r_first)
                        } else {
                            cjk::classify_char(r_first)
                        };
                        let r_last_class = if style.mono {
                            mono_edge_class(r_last)
                        } else {
                            cjk::classify_char(r_last)
                        };
                        emit_cjk_transition(
                            &mut items,
                            prev_side,
                            BoundarySide {
                                ch: r_first,
                                class: r_first_class,
                                trim: 0.0,
                                size,
                                is_sup_sub,
                            },
                            &mut pending_space,
                            &mut pending_soft,
                            config,
                            ts,
                        );

                        // Apply soft-hyphen, UAX #14 non-hyphen breaks, or
                        // automatic Liang hyphenation to Latin runs inside
                        // mixed CJK paragraphs (including long identifiers and
                        // URLs). Never emit a non-hyphen break except where
                        // UAX #14 permits one.
                        let rel_soft: Vec<usize> = soft_offsets
                            .iter()
                            .copied()
                            .filter(|&o| o > run_byte_start && o < run_byte_end)
                            .map(|o| o - run_byte_start)
                            .collect();
                        let allow_auto = config.hyphens == Hyphens::Auto
                            && !style.mono
                            && !style.caps
                            && style.scale >= 0.85
                            && rel_soft.is_empty();
                        let hyph_lang = config.lang.or(Some(HyphenLang::EnUs));
                        let run_breaks = if !rel_soft.is_empty() {
                            if config.hyphens == Hyphens::None {
                                Vec::new()
                            } else {
                                rel_soft
                                    .into_iter()
                                    .map(|o| (o, CjkRunBreak::ExplicitHyphen))
                                    .collect()
                            }
                        } else {
                            cjk_latin_run_breaks(
                                run,
                                hyph_lang,
                                allow_auto,
                                config.width,
                                *style_id,
                                ts,
                            )
                        };
                        let needs_hyphen_w = run_breaks.iter().any(|(_, kind)| {
                            matches!(
                                kind,
                                CjkRunBreak::ExplicitHyphen
                                    | CjkRunBreak::AutoHyphen
                                    | CjkRunBreak::EmergencyHyphen
                            )
                        });
                        let hyphen_w = if needs_hyphen_w {
                            ts.measure("-", *style_id)
                        } else {
                            0.0
                        };
                        let hyphen_rp = hyphen_w * right_protrusion_factor('-');
                        let mut prev_off = 0usize;
                        for (offset, kind) in run_breaks {
                            if offset <= prev_off
                                || offset >= run.len()
                                || !run.is_char_boundary(offset)
                            {
                                continue;
                            }
                            push_text_box(
                                &mut items,
                                run.get(prev_off..offset).unwrap_or(""),
                                *style_id,
                                expandable,
                                ts,
                            );
                            match kind {
                                CjkRunBreak::Uax14 => {
                                    items.push(KpItem::Penalty {
                                        width: 0.0,
                                        penalty: 30,
                                        flagged: false,
                                        auto_hyphen: false,
                                        insert_hyphen: None,
                                        hyphen_right_prot: 0.0,
                                    });
                                }
                                CjkRunBreak::ExplicitHyphen => {
                                    items.push(KpItem::Penalty {
                                        width: hyphen_w,
                                        penalty: HYPHEN_PENALTY,
                                        flagged: true,
                                        auto_hyphen: false,
                                        insert_hyphen: Some(*style_id),
                                        hyphen_right_prot: hyphen_rp,
                                    });
                                }
                                CjkRunBreak::AutoHyphen => {
                                    items.push(KpItem::Penalty {
                                        width: hyphen_w,
                                        penalty: HYPHEN_PENALTY,
                                        flagged: true,
                                        auto_hyphen: true,
                                        insert_hyphen: Some(*style_id),
                                        hyphen_right_prot: hyphen_rp,
                                    });
                                }
                                CjkRunBreak::EmergencyHyphen => {
                                    items.push(KpItem::Penalty {
                                        width: hyphen_w,
                                        penalty: HYPHEN_PENALTY + 200,
                                        flagged: true,
                                        auto_hyphen: true,
                                        insert_hyphen: Some(*style_id),
                                        hyphen_right_prot: hyphen_rp,
                                    });
                                }
                            }
                            if items.len() > MAX_KP_ITEMS {
                                return None;
                            }
                            prev_off = offset;
                        }
                        push_text_box(
                            &mut items,
                            run.get(prev_off..).unwrap_or(""),
                            *style_id,
                            expandable,
                            ts,
                        );
                        prev_side = Some(BoundarySide {
                            ch: r_last,
                            class: r_last_class,
                            trim: 0.0,
                            size,
                            is_sup_sub,
                        });
                    }
                }
            }
            Piece::Image(image) => {
                prev_was_ruby = false;
                let size = ts.style(image.style).font_size();
                emit_cjk_transition(
                    &mut items,
                    prev_side,
                    BoundarySide {
                        ch: '\u{FFFC}',
                        class: CjkClass::Other,
                        trim: 0.0,
                        size,
                        is_sup_sub: false,
                    },
                    &mut pending_space,
                    &mut pending_soft,
                    config,
                    ts,
                );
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
                prev_side = Some(BoundarySide {
                    ch: '\u{FFFC}',
                    class: CjkClass::Other,
                    trim: 0.0,
                    size,
                    is_sup_sub: false,
                });
            }
            Piece::Math(math) => {
                prev_was_ruby = false;
                let size = ts.style(math.style).font_size();
                let side = BoundarySide {
                    ch: 'x',
                    class: CjkClass::Alpha,
                    trim: 0.0,
                    size,
                    is_sup_sub: false,
                };
                emit_cjk_transition(
                    &mut items,
                    prev_side,
                    side,
                    &mut pending_space,
                    &mut pending_soft,
                    config,
                    ts,
                );
                items.push(KpItem::Box {
                    width: math.width,
                    expandable_width: 0.0,
                    payload: BoxPayload::Math(*math),
                });
                prev_side = Some(side);
            }
            Piece::Checkbox(kind, style_id) => {
                prev_was_ruby = false;
                let size = ts.style(*style_id).font_size();
                let side = BoundarySide {
                    ch: '\u{2610}',
                    class: CjkClass::Other,
                    trim: 0.0,
                    size,
                    is_sup_sub: false,
                };
                emit_cjk_transition(
                    &mut items,
                    prev_side,
                    side,
                    &mut pending_space,
                    &mut pending_soft,
                    config,
                    ts,
                );
                items.push(KpItem::Box {
                    width: Checkbox::advance(size),
                    expandable_width: 0.0,
                    payload: BoxPayload::Checkbox(*kind, *style_id),
                });
                prev_side = Some(side);
            }
            Piece::Ruby(ruby) => {
                let size = ts.style(ruby.style).font_size();
                let first_ch = ruby.base.chars().next().unwrap_or('漢');
                let last_ch = ruby.base.chars().next_back().unwrap_or('漢');
                // JLReq §3.3.3: ruby wider than its base may overhang adjacent
                // kana or fullwidth punctuation by up to half the ruby size,
                // but never into kanji, another ruby box, or Latin text.
                let mut adj_ruby = ruby.clone();
                let max_oh = adj_ruby.ruby_size * 0.5;
                let half_excess = ((adj_ruby.ruby_width - adj_ruby.base_width) * 0.5).max(0.0);
                if half_excess > 1e-4 {
                    let left_ok = !prev_was_ruby
                        && pending_space.is_none()
                        && prev_side.is_some_and(|p| cjk::allows_ruby_overhang(p.ch));
                    let right_ok = peek_next_piece_char(pieces, piece_idx + 1)
                        .is_some_and(cjk::allows_ruby_overhang);
                    if left_ok {
                        adj_ruby.left_overhang = half_excess.min(max_oh);
                    }
                    if right_ok {
                        adj_ruby.right_overhang = half_excess.min(max_oh);
                    }
                    adj_ruby.width =
                        (adj_ruby.ruby_width - adj_ruby.left_overhang - adj_ruby.right_overhang)
                            .max(adj_ruby.base_width);
                }
                emit_cjk_transition(
                    &mut items,
                    prev_side,
                    BoundarySide {
                        ch: first_ch,
                        class: CjkClass::Ideograph,
                        trim: 0.0,
                        size,
                        is_sup_sub: false,
                    },
                    &mut pending_space,
                    &mut pending_soft,
                    config,
                    ts,
                );
                let eff_width = adj_ruby.width;
                items.push(KpItem::Box {
                    width: eff_width,
                    expandable_width: 0.0,
                    payload: BoxPayload::Ruby(adj_ruby),
                });
                prev_side = Some(BoundarySide {
                    ch: last_ch,
                    class: CjkClass::Ideograph,
                    trim: 0.0,
                    size,
                    is_sup_sub: false,
                });
                prev_was_ruby = true;
            }
            Piece::TocPage(text, style_id, _) => {
                prev_was_ruby = false;
                let size = ts.style(*style_id).font_size();
                let side = BoundarySide {
                    ch: '0',
                    class: CjkClass::Numeric,
                    trim: 0.0,
                    size,
                    is_sup_sub: false,
                };
                emit_cjk_transition(
                    &mut items,
                    prev_side,
                    side,
                    &mut pending_space,
                    &mut pending_soft,
                    config,
                    ts,
                );
                let expandable = !ts.style(*style_id).mono;
                push_text_box(&mut items, text, *style_id, expandable, ts);
                prev_side = Some(side);
            }
        }
        if items.len() > MAX_KP_ITEMS {
            return None;
        }
    }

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
            has_cjk_items: true,
        });
    }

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
        has_cjk_items: true,
    })
}

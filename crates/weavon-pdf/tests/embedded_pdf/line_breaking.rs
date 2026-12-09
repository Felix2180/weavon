use super::*;

// =========================================================================
// Track B: Knuth–Plass line breaking, hyphenation, and microtypography
// =========================================================================

/// Extracts all `Tz` horizontal-scaling operands emitted in a content stream
/// and checks that every value stays strictly within `98.0..=102.0` and ends
/// reset at `100.0`.
fn check_tz_invariants(stream: &str) -> Vec<f64> {
    let mut values = Vec::new();
    let mut current = 100.0f64;
    for line in stream.lines() {
        let trimmed = line.trim();
        if let Some(num_str) = trimmed.strip_suffix(" Tz")
            && let Ok(val) = num_str.trim().parse::<f64>()
        {
            assert!(
                (98.0..=102.0).contains(&val),
                "Tz operand out of ±2% bounds: {val} in line {trimmed:?}"
            );
            values.push(val);
            current = val;
        }
    }
    assert!(
        (current - 100.0).abs() < 1e-6,
        "Tz must be reset to 100 at end of stream, ended at {current}"
    );
    values
}

#[test]
fn justified_microtypography_geometry_protrusion_and_tz_reset() -> weavon_core::Result<()> {
    let prose = "\u{201C}Typography exists to honor content,\u{201D} wrote Bringhurst in his celebrated guide to proportion, rhythm, and internationalization across narrow columns of printed pages, where careful hyphenation and optical margin alignment eliminate loose spacing rivers.";
    let mut with_br = words(
        "First line of a justified paragraph with enough words to wrap across multiple lines before a hard break arrives.",
    );
    with_br.push(Inline::LineBreak);
    with_br.extend(words("Short trailing line after break."));

    let document = doc(
        &[("lang", MetaValue::MetaString("en-US".into()))],
        vec![para(prose), Block::Para(with_br)],
    );
    let options = EmbeddedPdfOptions {
        page_size: PageSize::Custom {
            width_pt: 280.0,
            height_pt: 600.0,
        },
        margin_pt: 40.0, // content width = 200pt
        ..EmbeddedPdfOptions::default()
    };

    let mut ctx = Context::pure();
    let pdf = write_embedded_pdf(&document, &options, &mut ctx)?;
    check_structure(&pdf);
    check_pdfa2u_pdfua1(&pdf);

    // Inspect raw (un-decoded) content streams to verify `TJ` arrays and `Tz` bounds.
    let raw_inflated = String::from_utf8_lossy(&inflate_streams(&pdf)).into_owned();
    assert!(
        raw_inflated.contains("] TJ ET"),
        "justified prose should emit compact PDF TJ arrays"
    );
    let tz_values = check_tz_invariants(&raw_inflated);
    assert!(
        tz_values.iter().any(|&v| (v - 100.0).abs() >= 0.05),
        "expected subtle bounded Tz expansion on justified narrow prose: {tz_values:?}"
    );

    // Opening quote on line 1 must protrude slightly left of margin (40.0pt).
    let streams = content_streams(&pdf);
    assert!(!streams.is_empty());
    let first_line = streams[0]
        .lines()
        .find(|line| line.contains("\u{201C}Typography"))
        .ok_or_else(|| Error::Pdf("missing opening quote line".into()))?;
    let td_idx = first_line
        .find(" Td ")
        .ok_or_else(|| Error::Pdf("missing Td on first line".into()))?;
    let before_td: Vec<&str> = first_line[..td_idx].split_whitespace().collect();
    let first_x: f64 = before_td
        .get(before_td.len().saturating_sub(2))
        .and_then(|s| s.parse().ok())
        .ok_or_else(|| Error::Pdf("cannot parse x".into()))?;
    assert!(
        first_x < 40.0 && first_x > 36.0,
        "opening double quote should protrude left of 40pt margin, got x={first_x}"
    );

    // Last line after <br> must be flush-left at x=40 with no TJ array.
    let trailing_line = streams[0]
        .lines()
        .find(|line| line.contains("(Short trailing line after break.) Tj"))
        .ok_or_else(|| {
            Error::Pdf("trailing line after <br> should be flush-left single Tj".into())
        })?;
    assert!(
        trailing_line.contains(" 40 "),
        "flush-left trailing line should start at left margin 40pt: {trailing_line}"
    );

    // Disabling microtype via metadata removes all Tz operators and left protrusion.
    let no_micro_doc = doc(
        &[
            ("lang", MetaValue::MetaString("en-US".into())),
            ("microtype", MetaValue::MetaBool(false)),
        ],
        vec![para(prose)],
    );
    let mut ctx_nomicro = Context::pure();
    let pdf_nomicro = write_embedded_pdf(&no_micro_doc, &options, &mut ctx_nomicro)?;
    check_structure(&pdf_nomicro);
    let raw_nomicro = String::from_utf8_lossy(&inflate_streams(&pdf_nomicro)).into_owned();
    assert!(
        check_tz_invariants(&raw_nomicro).is_empty(),
        "microtype: false must emit no Tz operators"
    );
    let nomicro_streams = content_streams(&pdf_nomicro);
    let nomicro_first = nomicro_streams[0]
        .lines()
        .find(|line| line.contains("\u{201C}Typography"))
        .ok_or_else(|| Error::Pdf("missing opening quote line without microtype".into()))?;
    assert!(
        nomicro_first.contains(" 40 "),
        "microtype: false must align opening quote at exact 40pt margin: {nomicro_first}"
    );

    // CSS `text-align: left` disables justification TJ stretching and Tz.
    let left_opts = EmbeddedPdfOptions {
        css: Some("p { text-align: left; }".into()),
        ..options
    };
    let mut ctx_left = Context::pure();
    let pdf_left = write_embedded_pdf(&document, &left_opts, &mut ctx_left)?;
    check_structure(&pdf_left);
    let raw_left = String::from_utf8_lossy(&inflate_streams(&pdf_left)).into_owned();
    assert!(check_tz_invariants(&raw_left).is_empty());
    Ok(())
}

#[test]
fn hyphenation_lang_routing_overrides_soft_hyphens_and_exclusions() -> weavon_core::Result<()> {
    let narrow = EmbeddedPdfOptions {
        page_size: PageSize::Custom {
            width_pt: 230.0,
            height_pt: 600.0,
        },
        margin_pt: 40.0, // content width = 150pt
        ..EmbeddedPdfOptions::default()
    };

    // 1. German language routing (`de-DE`) hyphenates long German compound words.
    let de_doc = doc(
        &[("lang", MetaValue::MetaString("de-DE".into()))],
        vec![para(
            "Die Wahrscheinlichkeit einer bemerkenswerten Verantwortungsbewusstsein Entwicklung bleibt entscheidend.",
        )],
    );
    let mut ctx = Context::pure();
    let de_pdf = write_embedded_pdf(&de_doc, &narrow, &mut ctx)?;
    check_structure(&de_pdf);
    check_pdfa2u_pdfua1(&de_pdf);
    let de_stream = content_streams(&de_pdf).join("\n");
    assert!(
        de_stream.contains("-) Tj"),
        "German prose in narrow column should hyphenate: {de_stream}"
    );

    // 2. Metadata `hyphenate: false` (YAML boolean) disables hyphenation.
    let de_no_hyph = doc(
        &[
            ("lang", MetaValue::MetaString("de-DE".into())),
            ("hyphenate", MetaValue::MetaBool(false)),
        ],
        vec![para(
            "Die Wahrscheinlichkeit einer bemerkenswerten Verantwortungsbewusstsein Entwicklung bleibt entscheidend.",
        )],
    );
    let de_no_hyph_pdf = write_embedded_pdf(&de_no_hyph, &narrow, &mut Context::pure())?;
    let de_no_hyph_stream = content_streams(&de_no_hyph_pdf).join("\n");
    assert!(
        !de_no_hyph_stream.contains("-) Tj"),
        "hyphenate: false must suppress automatic hyphenation"
    );

    // 3. Template variable `-V hyphenate=false` disables hyphenation.
    let mut writer_opts = WriterOptions::default();
    writer_opts
        .variables
        .insert("hyphenate", weavon_core::templates::Val::Bool(false));
    writer_opts.variables.insert("papersize", "230pt x 600pt");
    writer_opts.variables.insert("margin", "40pt");
    let var_pdf =
        write_embedded_pdf_from_writer_options(&de_doc, &writer_opts, &mut Context::pure())?;
    check_structure(&var_pdf);
    let var_stream = content_streams(&var_pdf).join("\n");
    assert!(
        !var_stream.contains("-) Tj"),
        "-V hyphenate=false must suppress automatic hyphenation"
    );

    // 4. CSS `hyphens: manual` honors explicit soft hyphens (U+00AD) and strips them.
    let soft_doc = doc(
        &[("lang", MetaValue::MetaString("en-US".into()))],
        vec![para(
            "Explicit soft hyphens allow super\u{00AD}cali\u{00AD}fragilistic\u{00AD}expialidocious words to break cleanly while never auto-hyphenating internationalization.",
        )],
    );
    let manual_opts = EmbeddedPdfOptions {
        css: Some("body { hyphens: manual; }".into()),
        ..narrow.clone()
    };
    let manual_pdf = write_embedded_pdf(&soft_doc, &manual_opts, &mut Context::pure())?;
    check_structure(&manual_pdf);
    check_pdfa2u_pdfua1(&manual_pdf);
    let manual_stream = content_streams(&manual_pdf).join("\n");
    assert!(
        !manual_stream.contains('\u{00AD}'),
        "U+00AD must never leak into rendered PDF glyphs"
    );
    assert!(
        manual_stream.contains("-) Tj"),
        "hyphens: manual should break at explicit U+00AD soft hyphens: {manual_stream}"
    );
    assert!(
        manual_stream.contains("internationalization."),
        "hyphens: manual must not auto-hyphenate words without soft hyphens: {manual_stream}"
    );

    // 5. Never hyphenate inline code, URLs, emails, or all-caps acronyms.
    let mut protected = words("Check");
    protected.extend([
        Inline::Space,
        Inline::code(Attr::default(), "internationalization".into()),
        Inline::Space,
        Inline::Str("and".into()),
        Inline::Space,
        Inline::Str("INTERNATIONALIZATION".into()),
        Inline::Space,
        Inline::Str("at".into()),
        Inline::Space,
        Inline::Str("https://example.org/internationalization".into()),
        Inline::Space,
        Inline::Str("or".into()),
        Inline::Space,
        Inline::Str("alice@internationalization.org".into()),
        Inline::Space,
        Inline::Str("today.".into()),
    ]);
    let prot_doc = doc(
        &[("lang", MetaValue::MetaString("en-US".into()))],
        vec![Block::Para(protected)],
    );
    let prot_pdf = write_embedded_pdf(&prot_doc, &narrow, &mut Context::pure())?;
    check_structure(&prot_pdf);
    let prot_stream = content_streams(&prot_pdf).join("\n");
    assert!(
        !prot_stream.contains("-) Tj"),
        "inline code, acronyms, URLs, and emails must never be hyphenated: {prot_stream}"
    );
    Ok(())
}

#[test]
fn justified_knuth_plass_preserves_links_footnotes_math_bidi_columns_and_round_trip()
-> weavon_core::Result<()> {
    let mut mixed = words(
        "In scholarly typography, Knuth and Plass demonstrated how paragraph-wide optimization balances",
    );
    mixed.extend([
        Inline::Space,
        Inline::Strong(words("interword spacing")),
        Inline::Space,
        Inline::Emph(words("and subtle microtypography")),
        Inline::Space,
        Inline::Str("around".into()),
        Inline::Space,
        Inline::code(Attr::default(), "inline_code".into()),
        Inline::Space,
        Inline::Str("formulas like".into()),
        Inline::Space,
        Inline::Math(weavon_ast::MathType::InlineMath, "E = mc^2".into()),
        Inline::Space,
        Inline::Str("with".into()),
        Inline::Space,
        link("https://example.org/typography", "clickable external links"),
        Inline::Space,
        Inline::Str("and notes.".into()),
        Inline::Note(vec![para(
            "Footnotes also benefit from clean paragraph-wide line breaking and readable spacing.",
        )]),
    ]);

    let bidi_para = para(
        "Mixed directional prose combines English justification with \u{05E9}\u{05DC}\u{05D5}\u{05DD} \u{05E2}\u{05D5}\u{05DC}\u{05DD} and continues smoothly across the remainder of the paragraph without corrupting visual order.",
    );

    let side_by_side = columns_div(
        &[],
        vec![
            column_div(
                &[("width", "50%")],
                vec![para(
                    "Left column prose demonstrates optimal Knuth-Plass line breaking with internationalization and balanced spacing.",
                )],
            ),
            column_div(
                &[("width", "50%")],
                vec![para(
                    "Right column prose verifies side-by-side column synchronization alongside justified microtypography.",
                )],
            ),
        ],
    );

    let document = doc(
        &[
            ("title", meta_text("Typography Verification")),
            ("lang", MetaValue::MetaString("en-US".into())),
        ],
        vec![
            header(1, "intro", "Typography"),
            Block::Para(mixed),
            Block::Para(vec![Inline::Math(
                weavon_ast::MathType::DisplayMath,
                "\\sum_{i=1}^{n} i = \\frac{n(n+1)}{2}".into(),
            )]),
            bidi_para,
            side_by_side,
        ],
    );

    let options = EmbeddedPdfOptions {
        columns: 2,
        ..EmbeddedPdfOptions::default()
    };
    let mut ctx = Context::pure();
    let pdf = write_embedded_pdf(&document, &options, &mut ctx)?;
    check_structure(&pdf);
    check_pdfa2u_pdfua1(&pdf);

    // Check Tz state invariants across all pages.
    let raw_inflated = String::from_utf8_lossy(&inflate_streams(&pdf)).into_owned();
    check_tz_invariants(&raw_inflated);

    // Check link annotations (external URI + footnote internal dest) survived.
    let decoded = text(&pdf);
    assert!(decoded.contains("/URI (https://example.org/typography)"));
    assert!(decoded.contains("/Subtype /Link"));
    assert!(decoded.contains("/S /Formula"));

    // Round-trip text extraction via `weavon-pdf`'s own reader.
    let mut read_ctx = Context::pure();
    let extracted =
        weavon_pdf::read_pdf(&pdf, &weavon_core::ReaderOptions::default(), &mut read_ctx)?;
    let plain = weavon_core::shared::stringify_blocks(&extracted.blocks);
    assert!(plain.contains("Typography"));
    assert!(plain.contains("inline_code"));
    assert!(plain.contains("clickable external links"));
    assert!(plain.contains("Left column prose"));
    assert!(plain.contains("Right column prose"));
    Ok(())
}

#[test]
fn discretionary_hyphens_emit_soft_hyphen_actual_text_while_hard_hyphens_stay_literal()
-> weavon_core::Result<()> {
    let narrow = EmbeddedPdfOptions {
        page_size: PageSize::Custom {
            width_pt: 230.0,
            height_pt: 600.0,
        },
        margin_pt: 40.0, // content width = 150pt
        ..EmbeddedPdfOptions::default()
    };

    // Paragraph with both a hard hyphen (`well-known`) and long words that
    // trigger automatic discretionary hyphenation at line breaks.
    let mixed_doc = doc(
        &[("lang", MetaValue::MetaString("en-US".into()))],
        vec![para(
            "This well-known internationalization algorithm prevents extraordinarily loose spacing rivers across narrow columns.",
        )],
    );
    let pdf = write_embedded_pdf(&mixed_doc, &narrow, &mut Context::pure())?;
    check_structure(&pdf);
    check_pdfa2u_pdfua1(&pdf);

    let raw_inflated = String::from_utf8_lossy(&inflate_streams(&pdf)).into_owned();
    assert!(
        raw_inflated.contains("/Span << /ActualText <FEFF00AD> >> BDC "),
        "discretionary line-break hyphens must emit ActualText <FEFF00AD> per ISO 32000-1 §14.8.2.2.3"
    );

    let decoded = content_streams(&pdf).join("\n");
    // Every ActualText <FEFF00AD> span must wrap only the discretionary hyphen glyph.
    let actual_lines: Vec<&str> = decoded
        .lines()
        .filter(|line| line.contains("/Span << /ActualText <FEFF00AD> >> BDC "))
        .collect();
    assert!(!actual_lines.is_empty());
    for line in &actual_lines {
        assert!(
            line.contains("(-) Tj EMC"),
            "ActualText <FEFF00AD> span must wrap only the discretionary hyphen glyph: {line}"
        );
    }
    // Source hard hyphen in `well-known` must remain a normal literal hyphen.
    let hard_hyphen_line = decoded
        .lines()
        .find(|line| line.contains("well-known"))
        .expect("hard-hyphenated word `well-known` present");
    assert!(
        !hard_hyphen_line.contains("/ActualText <FEFF00AD>"),
        "hard hyphen in source text must not be wrapped in ActualText <FEFF00AD>: {hard_hyphen_line}"
    );

    // Document with only hard hyphens and hyphenation disabled emits zero <FEFF00AD>.
    let hard_only = doc(
        &[
            ("lang", MetaValue::MetaString("en-US".into())),
            ("hyphenate", MetaValue::MetaBool(false)),
        ],
        vec![para("A well-known state-of-the-art layout.")],
    );
    let hard_pdf = write_embedded_pdf(&hard_only, &narrow, &mut Context::pure())?;
    check_structure(&hard_pdf);
    let hard_raw = String::from_utf8_lossy(&inflate_streams(&hard_pdf)).into_owned();
    assert!(
        !hard_raw.contains("<FEFF00AD>"),
        "hard hyphens alone must never emit ActualText <FEFF00AD>"
    );
    Ok(())
}

#[test]
fn zero_margin_page_prevents_final_line_overflow_and_clamps_protrusion() -> weavon_core::Result<()>
{
    // 1. 72pt zero-margin page: `abcdefghijklmn` (~73.36pt at 11pt) must not
    //    be accepted unshrunk on the final line and overflow 72pt.
    let tiny_zero_margin = EmbeddedPdfOptions {
        page_size: PageSize::Custom {
            width_pt: 72.0,
            height_pt: 200.0,
        },
        margin_pt: 0.0,
        font_size_pt: 11.0,
        ..EmbeddedPdfOptions::default()
    };
    let overflow_doc = doc(
        &[
            ("lang", MetaValue::MetaString("en-US".into())),
            ("hyphenate", MetaValue::MetaBool(false)),
        ],
        vec![para("abcdefghijklmn"), para("Go abcdefghijklmn")],
    );
    let pdf1 = write_embedded_pdf(&overflow_doc, &tiny_zero_margin, &mut Context::pure())?;
    check_structure(&pdf1);
    check_pdfa2u_pdfua1(&pdf1);
    let stream1 = content_streams(&pdf1).join("\n");
    assert!(
        !stream1.contains("(abcdefghijklmn) Tj"),
        "73.36pt final line must break instead of overflowing 72pt zero-margin page: {stream1}"
    );

    // 2. 200pt zero-margin page: opening quote and right punctuation/hyphens
    //    must clamp protrusion to 0pt so no glyph bleeds outside [0, 200].
    let zero_margin = EmbeddedPdfOptions {
        page_size: PageSize::Custom {
            width_pt: 200.0,
            height_pt: 400.0,
        },
        margin_pt: 0.0,
        font_size_pt: 11.0,
        ..EmbeddedPdfOptions::default()
    };
    let prot_doc = doc(
        &[("lang", MetaValue::MetaString("en-US".into()))],
        vec![para(
            "\u{201C}Typography exists to honor content,\u{201D} wrote Bringhurst in his celebrated guide to proportion, rhythm, and internationalization across narrow zero-margin pages.",
        )],
    );
    let pdf2 = write_embedded_pdf(&prot_doc, &zero_margin, &mut Context::pure())?;
    check_structure(&pdf2);
    check_pdfa2u_pdfua1(&pdf2);
    let streams2 = content_streams(&pdf2);
    assert!(!streams2.is_empty());

    let mut found_quote = false;
    let mut found_hyphen = false;
    for line in streams2[0].lines() {
        if let Some(td_idx) = line.find(" Td ") {
            let tokens: Vec<&str> = line[..td_idx].split_whitespace().collect();
            if tokens.len() >= 2
                && let Ok(tx) = tokens[tokens.len() - 2].parse::<f64>()
            {
                assert!(
                    tx >= -1e-6,
                    "zero-margin page must clamp left protrusion so x >= 0 (got {tx}): {line}"
                );
                assert!(
                    tx < 200.0,
                    "text origin must stay inside 200pt page width (got {tx}): {line}"
                );
                if line.contains("\u{201C}Typography") {
                    found_quote = true;
                    assert!(
                        tx.abs() < 1e-3,
                        "opening quote on zero-margin page must start at x=0, got {tx}: {line}"
                    );
                }
                if line.contains("/ActualText <FEFF00AD>") {
                    found_hyphen = true;
                    // 11pt Arimo hyphen advance is ~3.66pt; without right-protrusion
                    // clamping it would hang ~2.4pt past 200pt (starting at ~198.7pt).
                    assert!(
                        tx <= 197.5,
                        "discretionary hyphen on zero-margin page must clamp right protrusion so glyph stays <= 200pt, got x={tx}: {line}"
                    );
                }
            }
        }
    }
    assert!(
        found_quote,
        "expected opening-quote line in zero-margin PDF"
    );
    assert!(
        found_hyphen,
        "expected discretionary hyphen line in zero-margin PDF to verify right protrusion clamping"
    );
    Ok(())
}

#[test]
fn greedy_fallback_preserves_explicit_soft_hyphens_with_actual_text() -> weavon_core::Result<()> {
    let narrow = EmbeddedPdfOptions {
        page_size: PageSize::Custom {
            width_pt: 190.0,
            height_pt: 600.0,
        },
        margin_pt: 40.0, // content width = 110pt
        css: Some("body { hyphens: manual; }".into()),
        ..EmbeddedPdfOptions::default()
    };
    // The overlong unbreakable URL forces Knuth–Plass to fall back to greedy
    // wrapping; explicit U+00AD in the same paragraph must still be honored.
    let doc_fallback = doc(
        &[("lang", MetaValue::MetaString("en-US".into()))],
        vec![para(
            "Explicit super\u{00AD}cali\u{00AD}fragilistic\u{00AD}expialidocious breaks survive alongside https://example.org/overlong/unbreakable/token/exceeding/width and re\u{00AD}use cleanly.",
        )],
    );
    let pdf = write_embedded_pdf(&doc_fallback, &narrow, &mut Context::pure())?;
    check_structure(&pdf);
    check_pdfa2u_pdfua1(&pdf);

    let raw_inflated = String::from_utf8_lossy(&inflate_streams(&pdf)).into_owned();
    assert!(
        raw_inflated.contains("/Span << /ActualText <FEFF00AD> >> BDC "),
        "greedy fallback under hyphens: manual must emit ActualText <FEFF00AD> for U+00AD breaks"
    );
    let decoded = content_streams(&pdf).join("\n");
    assert!(
        !decoded.contains('\u{00AD}'),
        "unused U+00AD must never leak into rendered glyphs"
    );
    assert!(
        decoded.contains("reuse"),
        "unbroken soft hyphen in `re\\u{{00AD}}use` must be stripped cleanly: {decoded}"
    );
    Ok(())
}

#[test]
fn column_preflight_matches_greedy_heading_wrapping() -> weavon_core::Result<()> {
    // Sweep vertical filler near the bottom of page 1 so we exercise the exact
    // height boundary where Knuth–Plass with auto-hyphenation would pack the
    // narrow-column heading into fewer lines than greedy `wrap()`.
    let mut saw_page0 = false;
    let mut saw_page1 = false;
    for filler_count in 20..=28 {
        let mut blocks = vec![Block::Para(vec![link("#row", "Jump")])];
        blocks.extend((0..filler_count).map(|i| para(&format!("Lead{i}"))));
        blocks.push(Block::div(
            Attr::new("row", vec!["columns".into()], vec![]),
            vec![
                column_div(
                    &[("width", "35%")],
                    vec![header(
                        3,
                        "narrow-heading",
                        "Optimal internationalization algorithms overview",
                    )],
                ),
                column_div(&[("width", "65%")], vec![para("RightSiblingColumn")]),
            ],
        ));
        let document = doc(&[("lang", MetaValue::MetaString("en-US".into()))], blocks);
        let pdf = write_embedded_pdf(
            &document,
            &EmbeddedPdfOptions::default(),
            &mut Context::pure(),
        )?;
        check_structure(&pdf);
        let streams = content_streams(&pdf);
        let left_page = streams
            .iter()
            .position(|s| s.contains("Optimal") || s.contains("overview"))
            .expect("left column heading present");
        let right_page = streams
            .iter()
            .position(|s| s.contains("RightSiblingColumn"))
            .expect("RightSiblingColumn present");
        assert_eq!(
            left_page, right_page,
            "filler={filler_count}: left heading (page {left_page}) and right sibling (page {right_page}) must start on the same page"
        );
        if left_page == 0 {
            saw_page0 = true;
        } else if left_page == 1 {
            saw_page1 = true;
        }
    }
    assert!(
        saw_page0 && saw_page1,
        "sweep must straddle the page-1/page-2 boundary (saw_page0={saw_page0}, saw_page1={saw_page1})"
    );
    Ok(())
}

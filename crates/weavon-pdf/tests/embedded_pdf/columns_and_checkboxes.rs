use super::*;

#[test]
fn renders_task_lists_as_vector_checkboxes_without_missing_glyphs() {
    // Pure task list covering ☐ (U+2610), ☑ (U+2611), ☒ (U+2612), nested
    // subtasks, single-Str prefixed checkbox, and empty task item.
    let task_list = Block::BulletList(vec![
        vec![Block::Plain(vec![
            Inline::Str("\u{2610}".into()),
            Inline::Space,
            Inline::Str("Todo".into()),
            Inline::Space,
            Inline::Str("item".into()),
        ])],
        vec![
            Block::Plain(vec![
                Inline::Str("\u{2612}".into()),
                Inline::Space,
                Inline::Str("Done".into()),
                Inline::Space,
                Inline::Str("item".into()),
            ]),
            Block::BulletList(vec![
                vec![Block::Plain(vec![
                    Inline::Str("\u{2611}".into()),
                    Inline::Space,
                    Inline::Str("Nested".into()),
                    Inline::Space,
                    Inline::Str("checked".into()),
                ])],
                vec![Block::Plain(vec![Inline::Str("\u{2610}".into())])],
            ]),
        ],
        vec![Block::Para(vec![Inline::Str(
            "\u{2610} Loose prefixed task".into(),
        )])],
    ]);
    let document = doc(&[("title", meta_text("Tasks"))], vec![task_list]);
    let mut context = Context::pure();
    let pdf = write_embedded_pdf(&document, &EmbeddedPdfOptions::default(), &mut context).unwrap();
    check_structure(&pdf);
    assert!(
        context.diagnostics().is_empty(),
        "expected zero diagnostics, got {:?}",
        codes(&context)
    );
    let body = text(&pdf);
    assert!(non_finite_tokens(&body).is_empty());
    let streams = content_streams(&pdf);
    assert_eq!(streams.len(), 1);
    let stream = &streams[0];
    check_parent_tree_matches_streams(&pdf);
    assert_eq!(
        stream.matches("BDC").count(),
        stream.matches("EMC").count(),
        "balanced BDC/EMC including ActualText spans"
    );

    // Vector box + checkmark polyline + X strokes + ActualText spans.
    assert!(stream.contains("/Span << /ActualText <FEFF2610> >> BDC "));
    assert!(stream.contains("/Span << /ActualText <FEFF2611> >> BDC "));
    assert!(stream.contains("/Span << /ActualText <FEFF2612> >> BDC "));
    assert!(stream.contains(" re S"), "square box stroke");
    assert!(stream.contains(" 1 J 1 j "), "checkmark polyline stroke");
    assert!(stream.contains(" 1 J "), "X cross stroke");

    // No `?` fallback and no redundant bullet marker `•` or `–` on pure task lists.
    assert!(!stream.contains("(?) Tj"), "must not substitute `?`");
    assert!(
        !stream.contains("(\u{2022}) Tj") && !stream.contains("(\u{2013}) Tj"),
        "must suppress redundant bullet marker on task list items"
    );
    for label in [
        "(Todo item) Tj",
        "(Done item) Tj",
        "(Nested checked) Tj",
        "(Loose prefixed task) Tj",
    ] {
        assert!(stream.contains(label), "missing {label}");
    }

    // Mixed list: regular item keeps bullet `•`, task item uses checkbox instead.
    let mixed = doc(
        &[],
        vec![Block::BulletList(vec![
            vec![Block::Plain(words("Regular bullet"))],
            vec![Block::Plain(vec![
                Inline::Str("\u{2612}".into()),
                Inline::Space,
                Inline::Str("Completed task".into()),
            ])],
        ])],
    );
    let mut mixed_ctx = Context::pure();
    let mixed_pdf =
        write_embedded_pdf(&mixed, &EmbeddedPdfOptions::default(), &mut mixed_ctx).unwrap();
    check_structure(&mixed_pdf);
    assert!(
        mixed_ctx.diagnostics().is_empty(),
        "{:?}",
        codes(&mixed_ctx)
    );
    let mixed_stream = &content_streams(&mixed_pdf)[0];
    assert_eq!(mixed_stream.matches("(\u{2022}) Tj").count(), 1);
    assert_eq!(
        mixed_stream
            .matches("/Span << /ActualText <FEFF2612> >> BDC ")
            .count(),
        1
    );
    check_parent_tree_matches_streams(&mixed_pdf);
}

#[test]
fn renders_inline_checkboxes_in_prose_headings_tables_and_code() {
    let table = table_of(
        vec![vec![para("Task")], vec![para("State")]],
        vec![
            vec![vec![para("Build")], vec![para("\u{2611}")]],
            vec![vec![para("Deploy")], vec![para("\u{2610}")]],
        ],
    );
    let ordered = Block::ordered_list(
        ListAttributes {
            start: 1,
            style: ListNumberStyle::Decimal,
            delim: ListNumberDelim::Period,
        },
        vec![vec![Block::Plain(vec![
            Inline::Str("\u{2610}".into()),
            Inline::Space,
            Inline::Str("Ordered step".into()),
        ])]],
    );
    let colored = Inline::span(
        Attr::new("", vec![], vec![("style".into(), "color: #008000".into())]),
        vec![Inline::Str("\u{2611}".into())],
    );
    let document = doc(
        &[("title", meta_text("\u{2611} Checklist"))],
        vec![
            header(2, "chk", "\u{2611} Release Checklist"),
            Block::Para(vec![
                Inline::Str("Status:".into()),
                Inline::Space,
                Inline::Str("\u{2610}".into()),
                Inline::Space,
                Inline::Str("open,".into()),
                Inline::Space,
                colored,
                Inline::Space,
                Inline::Str("a\u{2610}b\u{2611}c\u{2612}d".into()),
            ]),
            table,
            ordered,
            Block::code_block(Attr::default(), "[\u{2610}] [\u{2611}] [\u{2612}]".into()),
            Block::raw_block(Format("latex".into()), "\\newpage".into()),
            para("Page 2 checks running header."),
        ],
    );
    let options = EmbeddedPdfOptions {
        header_left: Some("\u{2610} Draft".into()),
        ..EmbeddedPdfOptions::default()
    };
    let mut context = Context::pure();
    let pdf = write_embedded_pdf(&document, &options, &mut context).unwrap();
    check_structure(&pdf);
    assert!(
        context.diagnostics().is_empty(),
        "expected zero diagnostics, got {:?}",
        codes(&context)
    );
    let body = text(&pdf);
    assert!(non_finite_tokens(&body).is_empty());
    let streams = content_streams(&pdf);
    let stream = &streams[0];
    check_parent_tree_matches_streams(&pdf);
    assert!(!stream.contains("(?) Tj"), "must not substitute `?`");
    assert!(stream.contains("/Span << /ActualText <FEFF2610> >> BDC "));
    assert!(stream.contains("/Span << /ActualText <FEFF2611> >> BDC "));
    assert!(stream.contains("/Span << /ActualText <FEFF2612> >> BDC "));
    assert!(
        stream.contains("0 0.5 0 RG "),
        "inline checkbox inherits span color"
    );
    assert!(
        stream.contains("(1.) Tj"),
        "ordered list preserves numeric marker alongside inline checkbox"
    );
    assert!(
        streams[1].contains("( Draft) Tj"),
        "header text rendered cleanly on page 2"
    );
}

#[test]
fn renders_side_by_side_columns_equal_and_explicit_widths() {
    let equal_cols = columns_div(
        &[("gap", "20pt")],
        vec![
            column_div(&[], vec![para("LeftEqual")]),
            column_div(&[], vec![para("RightEqual")]),
        ],
    );
    let weighted_cols = columns_div(
        &[],
        vec![
            column_div(&[("width", "40%")], vec![para("LeftWeighted")]),
            column_div(
                &[("width", "60%")],
                vec![
                    para("RightWeightedTop"),
                    para("RightWeightedMid"),
                    para("RightWeightedBottom"),
                ],
            ),
        ],
    );
    let three_cols = columns_div(
        &[],
        vec![
            column_div(&[], vec![para("TriOne")]),
            column_div(&[], vec![para("TriTwo")]),
            column_div(&[], vec![para("TriThree")]),
        ],
    );
    let document = doc(
        &[("title", meta_text("Side By Side"))],
        vec![equal_cols, weighted_cols, para("AfterWeighted"), three_cols],
    );
    let mut context = Context::pure();
    let pdf = write_embedded_pdf(&document, &EmbeddedPdfOptions::default(), &mut context).unwrap();
    check_structure(&pdf);
    assert!(context.diagnostics().is_empty(), "{:?}", codes(&context));
    let body = text(&pdf);
    assert!(non_finite_tokens(&body).is_empty());
    assert!(body.contains("/S /Div"));
    check_parent_tree_matches_streams(&pdf);

    let stream = &content_streams(&pdf)[0];
    // Letter content box is x=72, w=468.
    // Equal columns with gap=20pt: col_w = (468 - 20) / 2 = 224 -> x2 = 72 + 224 + 20 = 316.
    let (lx1, ly1) = text_xy(stream, "(LeftEqual) Tj").expect("LeftEqual");
    let (rx1, ry1) = text_xy(stream, "(RightEqual) Tj").expect("RightEqual");
    assert!((lx1 - 72.0).abs() < 0.1, "lx1={lx1}");
    assert!((rx1 - 316.0).abs() < 0.2, "rx1={rx1}");
    assert!(rx1 > lx1);
    assert!((ly1 - ry1).abs() < 0.1, "same y band: ly1={ly1}, ry1={ry1}");

    // 40% / 60% columns with default gap=14pt: avail=454, col1=181.6 -> x2 = 72 + 181.6 + 14 = 267.6.
    let (lx2, ly2) = text_xy(stream, "(LeftWeighted) Tj").expect("LeftWeighted");
    let (rx2, ry2) = text_xy(stream, "(RightWeightedTop) Tj").expect("RightWeightedTop");
    let (_, ry2_bot) = text_xy(stream, "(RightWeightedBottom) Tj").expect("RightWeightedBottom");
    let (ax, ay) = text_xy(stream, "(AfterWeighted) Tj").expect("AfterWeighted");
    assert!((lx2 - 72.0).abs() < 0.1, "lx2={lx2}");
    assert!((rx2 - 267.6).abs() < 0.2, "rx2={rx2}");
    assert!((ly2 - ry2).abs() < 0.1, "same y band: ly2={ly2}, ry2={ry2}");
    assert!(
        (ax - 72.0).abs() < 0.1,
        "AfterWeighted resets to left margin"
    );
    assert!(
        ay < ry2_bot,
        "subsequent block ({ay}) must draw below taller right column ({ry2_bot})"
    );

    // Three equal columns: x1 < x2 < x3 on the same vertical band.
    let (t1x, t1y) = text_xy(stream, "(TriOne) Tj").expect("TriOne");
    let (t2x, t2y) = text_xy(stream, "(TriTwo) Tj").expect("TriTwo");
    let (t3x, t3y) = text_xy(stream, "(TriThree) Tj").expect("TriThree");
    assert!(t1x < t2x && t2x < t3x, "{t1x} < {t2x} < {t3x}");
    assert!((t1y - t2y).abs() < 0.1 && (t2y - t3y).abs() < 0.1);
}

#[test]
fn renders_styled_columns_with_borders_padding_and_background() {
    let styled = columns_div(
        &[],
        vec![
            column_div(
                &[
                    ("width", "45%"),
                    (
                        "style",
                        "background: #f5f5f5; border: 1pt solid #cccccc; padding: 10pt; color: #003366",
                    ),
                ],
                vec![para("CardLeft")],
            ),
            column_div(
                &[
                    ("width", "55%"),
                    ("background", "#eef6ff"),
                    ("border", "2pt solid rgb(0, 100, 200)"),
                    ("padding", "8pt"),
                ],
                vec![para("CardRightOne"), para("CardRightTwo")],
            ),
        ],
    );
    let document = doc(&[], vec![styled, para("BelowCards")]);
    let mut context = Context::pure();
    let pdf = write_embedded_pdf(&document, &EmbeddedPdfOptions::default(), &mut context).unwrap();
    check_structure(&pdf);
    assert!(context.diagnostics().is_empty(), "{:?}", codes(&context));
    check_parent_tree_matches_streams(&pdf);

    let stream = &content_streams(&pdf)[0];
    // Both cards have background fills and stroked borders in the background layer.
    assert!(stream.contains("0.96 0.96 0.96 rg "), "CardLeft fill");
    assert!(stream.contains("0.8 0.8 0.8 RG 1 w "), "CardLeft border");
    assert!(stream.contains("0 0.39 0.78 RG 2 w "), "CardRight border");
    assert!(stream.contains("0 0.2 0.4 rg "), "CardLeft text color");

    // CardLeft starts at x=72 with 10pt padding -> text at x=82.
    let (cx1, cy1) = text_xy(stream, "(CardLeft) Tj").expect("CardLeft");
    let (cx2, cy2) = text_xy(stream, "(CardRightOne) Tj").expect("CardRightOne");
    let (_, cy2_bot) = text_xy(stream, "(CardRightTwo) Tj").expect("CardRightTwo");
    let (bx, by) = text_xy(stream, "(BelowCards) Tj").expect("BelowCards");
    assert!((cx1 - 82.0).abs() < 0.2, "cx1={cx1}");
    assert!(cx2 > cx1 + 180.0, "cx2={cx2}");
    // CardLeft has 10pt top padding, CardRight has 8pt top padding -> 2pt difference.
    assert!((cy2 - cy1 - 2.0).abs() < 0.2, "cy1={cy1}, cy2={cy2}");
    assert!((bx - 72.0).abs() < 0.1);
    assert!(
        by < cy2_bot - 8.0,
        "BelowCards ({by}) clears CardRight border"
    );
}

#[test]
fn handles_columns_edge_cases_gracefully() {
    let empty_cols = columns_div(&[], vec![]);
    let single_col = columns_div(&[], vec![column_div(&[], vec![para("OnlyOne")])]);
    let mixed_cols = columns_div(
        &[],
        vec![
            para("MixedIntro"),
            column_div(&[], vec![para("MixLeft")]),
            column_div(&[], vec![para("MixRight")]),
            para("MixedOutro"),
        ],
    );
    let invalid_widths = columns_div(
        &[("gap", "-5pt")],
        vec![
            column_div(&[("width", "0%")], vec![para("ZeroWidth")]),
            column_div(&[("width", "abc")], vec![para("BadWidth")]),
        ],
    );
    let over_and_under = vec![
        columns_div(
            &[],
            vec![
                column_div(&[("width", "200%")], vec![para("OverLeft")]),
                column_div(&[("width", "50%")], vec![para("OverRight")]),
            ],
        ),
        columns_div(
            &[],
            vec![
                column_div(&[("width", "30%")], vec![para("UnderLeft")]),
                column_div(&[("width", "30%")], vec![para("UnderRight")]),
            ],
        ),
        columns_div(
            &[],
            vec![
                column_div(&[("width", "NaN%")], vec![para("NanLeft")]),
                column_div(&[("width", "-20%")], vec![para("NegRight")]),
            ],
        ),
    ];
    let nested = columns_div(
        &[],
        vec![
            column_div(
                &[("width", "50%")],
                vec![
                    Block::BulletList(vec![vec![Block::Plain(vec![
                        Inline::Str("\u{2611}".into()),
                        Inline::Space,
                        Inline::Str("NestedTask".into()),
                    ])]]),
                    Block::code_block(Attr::default(), "let v = 1;".into()),
                ],
            ),
            column_div(
                &[("width", "50%")],
                vec![columns_div(
                    &[],
                    vec![
                        column_div(&[], vec![para("InnerA")]),
                        column_div(&[], vec![para("InnerB")]),
                    ],
                )],
            ),
        ],
    );
    // 20 columns on a 468pt content box is narrower than MIN_COLUMN_WIDTH per
    // column, so it must fall back cleanly to vertical stacking.
    let too_many = columns_div(
        &[],
        (0..20)
            .map(|i| column_div(&[], vec![para(&format!("StackItem{i}"))]))
            .collect(),
    );

    let mut blocks = vec![empty_cols, single_col, mixed_cols, invalid_widths];
    blocks.extend(over_and_under);
    blocks.push(nested);
    blocks.push(too_many);
    let document = doc(&[], blocks);
    let mut context = Context::pure();
    let pdf = write_embedded_pdf(&document, &EmbeddedPdfOptions::default(), &mut context).unwrap();
    check_structure(&pdf);
    assert!(context.diagnostics().is_empty(), "{:?}", codes(&context));
    let body = text(&pdf);
    assert!(non_finite_tokens(&body).is_empty());
    check_parent_tree_matches_streams(&pdf);

    let streams = content_streams(&pdf);
    let page0 = &streams[0];
    // Mixed container: pair renders side-by-side, outro below.
    let (mlx, mly) = text_xy(page0, "(MixLeft) Tj").expect("MixLeft");
    let (mrx, mry) = text_xy(page0, "(MixRight) Tj").expect("MixRight");
    assert!(mrx > mlx && (mly - mry).abs() < 0.1);

    // Invalid widths ("0%" and "abc") fall back to equal 50/50 split.
    let (zx, zy) = text_xy(page0, "(ZeroWidth) Tj").expect("ZeroWidth");
    let (bx, by) = text_xy(page0, "(BadWidth) Tj").expect("BadWidth");
    assert!(bx > zx && (zy - by).abs() < 0.1);

    // 200% / 50% normalizes to 80% / 20% and stays inside page margin (< 540).
    let (olx, oly) = text_xy(page0, "(OverLeft) Tj").expect("OverLeft");
    let (orx, ory) = text_xy(page0, "(OverRight) Tj").expect("OverRight");
    assert!(orx > olx + 300.0 && orx < 500.0 && (oly - ory).abs() < 0.1);

    // 30% / 30% normalizes to 50% / 50%.
    let (ulx, uly) = text_xy(page0, "(UnderLeft) Tj").expect("UnderLeft");
    let (urx, ury) = text_xy(page0, "(UnderRight) Tj").expect("UnderRight");
    assert!((urx - ulx - 241.0).abs() < 0.5 && (uly - ury).abs() < 0.1);

    // Nested columns inside right column sit side by side.
    let all_pages = streams.join("\n");
    let (iax, iay) = text_xy(&all_pages, "(InnerA) Tj").expect("InnerA");
    let (ibx, iby) = text_xy(&all_pages, "(InnerB) Tj").expect("InnerB");
    assert!(ibx > iax && (iay - iby).abs() < 0.1);

    // 20-column fallback stacks at the left margin x=72.
    let (s0x, s0y) = text_xy(&all_pages, "(StackItem0) Tj").expect("StackItem0");
    let (s1x, s1y) = text_xy(&all_pages, "(StackItem1) Tj").expect("StackItem1");
    assert!((s0x - 72.0).abs() < 0.1 && (s1x - 72.0).abs() < 0.1);
    assert!(s1y < s0y, "fallback columns stack vertically");
}

#[test]
fn handles_multipage_overflow_in_columns_and_resynchronizes() {
    // Scenario 1: left column overflows onto page 2 while right column stays on page 1.
    let mut left_blocks: Vec<Block> = (0..45)
        .map(|i| para(&format!("LeftOverflowLine{i}")))
        .collect();
    left_blocks.push(para("LeftOverflowFinal"));
    let right_blocks = vec![para("RightShortTop"), para("RightShortSecond")];
    let doc1 = doc(
        &[("title", meta_text("Overflow"))],
        vec![
            columns_div(
                &[],
                vec![
                    column_div(&[("width", "45%")], left_blocks),
                    column_div(&[("width", "55%")], right_blocks),
                ],
            ),
            para("AfterOverflow"),
        ],
    );
    let mut ctx1 = Context::pure();
    let pdf1 = write_embedded_pdf(&doc1, &EmbeddedPdfOptions::default(), &mut ctx1).unwrap();
    check_structure(&pdf1);
    assert!(ctx1.diagnostics().is_empty(), "{:?}", codes(&ctx1));
    assert_eq!(page_count(&pdf1), 2);
    check_parent_tree_matches_streams(&pdf1);

    let streams1 = content_streams(&pdf1);
    let (l0x, l0y) = text_xy(&streams1[0], "(LeftOverflowLine0) Tj").expect("line 0 on page 1");
    let (r0x, r0y) = text_xy(&streams1[0], "(RightShortTop) Tj").expect("right col on page 1");
    assert!(r0x > l0x, "right column is to the right of left column");
    assert!(
        (l0y - r0y).abs() < 0.1,
        "both columns start at same y on page 1"
    );

    let (_, final_y) =
        text_xy(&streams1[1], "(LeftOverflowFinal) Tj").expect("left overflow ends on page 2");
    let (after_x, after_y) =
        text_xy(&streams1[1], "(AfterOverflow) Tj").expect("AfterOverflow on page 2");
    assert!((after_x - 72.0).abs() < 0.1);
    assert!(
        after_y < final_y,
        "AfterOverflow ({after_y}) draws below LeftOverflowFinal ({final_y}) on page 2"
    );

    // Scenario 2: both columns overflow onto page 2 inside an enclosing callout
    // frame, and the right column ends lower on page 2 than the left column.
    let left_long: Vec<Block> = (0..42).map(|i| para(&format!("BothLeft{i}"))).collect();
    let mut right_longer: Vec<Block> = (0..48).map(|i| para(&format!("BothRight{i}"))).collect();
    right_longer.push(para("BothRightTail"));
    let callout = Block::div(
        Attr::new(
            "",
            vec!["callout".into()],
            vec![("kind".into(), "note".into())],
        ),
        vec![
            columns_div(
                &[],
                vec![
                    column_div(&[("width", "50%")], left_long),
                    column_div(&[("width", "50%")], right_longer),
                ],
            ),
            para("InsideCalloutAfter"),
        ],
    );
    let doc2 = doc(&[], vec![callout]);
    let mut ctx2 = Context::pure();
    let pdf2 = write_embedded_pdf(&doc2, &EmbeddedPdfOptions::default(), &mut ctx2).unwrap();
    check_structure(&pdf2);
    assert!(ctx2.diagnostics().is_empty(), "{:?}", codes(&ctx2));
    assert_eq!(page_count(&pdf2), 2);
    check_parent_tree_matches_streams(&pdf2);

    let streams2 = content_streams(&pdf2);
    let (p0l, _) = text_xy(&streams2[0], "(BothLeft0) Tj").expect("page 1 left");
    let (p0r, _) = text_xy(&streams2[0], "(BothRight0) Tj").expect("page 1 right");
    assert!(p0r > p0l);

    let (p1l, _) = text_xy(&streams2[1], "(BothLeft41) Tj").expect("page 2 left");
    let (p1r, p1r_tail_y) = text_xy(&streams2[1], "(BothRightTail) Tj").expect("page 2 right tail");
    let (_, after_callout_y) =
        text_xy(&streams2[1], "(InsideCalloutAfter) Tj").expect("after columns inside callout");
    assert!(p1r > p1l, "columns remain side by side on overflow page 2");
    assert!(
        after_callout_y < p1r_tail_y,
        "subsequent block draws below the taller right column on page 2"
    );
}

#[test]
fn checkboxes_emit_invisible_text_glyph_inside_actual_text_for_extraction() {
    // Document containing ONLY checkboxes (no other text) still registers a
    // valid embedded font and `/ToUnicode` mapping for PDF/A-2u + Poppler extraction.
    let only_boxes = doc(
        &[],
        vec![Block::Para(vec![
            Inline::Str("\u{2610}".into()),
            Inline::Space,
            Inline::Str("\u{2611}".into()),
            Inline::Space,
            Inline::Str("\u{2612}".into()),
        ])],
    );
    let mut ctx = Context::pure();
    let pdf = write_embedded_pdf(&only_boxes, &EmbeddedPdfOptions::default(), &mut ctx).unwrap();
    check_structure(&pdf);
    assert!(ctx.diagnostics().is_empty(), "{:?}", codes(&ctx));
    check_pdfa2u_pdfua1(&pdf);

    let raw = String::from_utf8_lossy(&inflate_streams(&pdf)).into_owned();
    let objects = parse_pdf_objects(&raw);
    let stream_text = content_streams(&pdf)[0].clone();
    for code in ["<FEFF2610>", "<FEFF2611>", "<FEFF2612>"] {
        let needle = format!("/Span << /ActualText {code} >> BDC ");
        let line = stream_text
            .lines()
            .find(|line| line.contains(&needle))
            .unwrap_or_else(|| panic!("missing {needle} in stream"));
        assert!(
            line.contains(" BT 3 Tr /F1 ") && line.contains(" Tm ( ) Tj ET EMC Q"),
            "checkbox {code} must emit invisible mapped glyph inside ActualText span: {line}"
        );
    }
    // Verify the font resource `/F1` exists in `/Resources` and has `/ToUnicode`.
    let res = &objects[&4].0;
    assert!(res.contains("/F1 "), "F1 resource registered: {res}");

    // Also render a richer checkbox document (task list, inline prose, code
    // block, table) and verify real Poppler `pdftotext` extraction if installed.
    let rich_boxes = doc(
        &[],
        vec![
            Block::BulletList(vec![
                vec![Block::Plain(vec![
                    Inline::Str("\u{2610}".into()),
                    Inline::Space,
                    Inline::Str("OpenTask".into()),
                ])],
                vec![Block::Plain(vec![
                    Inline::Str("\u{2611}".into()),
                    Inline::Space,
                    Inline::Str("CheckedTask".into()),
                ])],
                vec![Block::Plain(vec![
                    Inline::Str("\u{2612}".into()),
                    Inline::Space,
                    Inline::Str("CrossedTask".into()),
                ])],
            ]),
            Block::Para(vec![Inline::Str("a\u{2610}b\u{2611}c\u{2612}d".into())]),
            Block::code_block(Attr::default(), "[\u{2610}] [\u{2611}] [\u{2612}]".into()),
        ],
    );
    let mut rich_ctx = Context::pure();
    let rich_pdf =
        write_embedded_pdf(&rich_boxes, &EmbeddedPdfOptions::default(), &mut rich_ctx).unwrap();
    check_structure(&rich_pdf);
    assert!(rich_ctx.diagnostics().is_empty(), "{:?}", codes(&rich_ctx));
    check_pdfa2u_pdfua1(&rich_pdf);

    let has_poppler_pdftotext = std::process::Command::new("pdftotext")
        .arg("-v")
        .output()
        .ok()
        .is_some_and(|out| {
            let banner = format!(
                "{}{}",
                String::from_utf8_lossy(&out.stdout),
                String::from_utf8_lossy(&out.stderr)
            );
            banner.to_ascii_lowercase().contains("poppler")
        });
    if has_poppler_pdftotext
        && let Ok(mut child) = std::process::Command::new("pdftotext")
            .args(["-", "-"])
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
    {
        use std::io::Write;
        child.stdin.take().unwrap().write_all(&rich_pdf).unwrap();
        let output = child.wait_with_output().unwrap();
        assert!(
            output.status.success(),
            "pdftotext failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        let extracted = String::from_utf8(output.stdout).unwrap();
        for sym in ['\u{2610}', '\u{2611}', '\u{2612}'] {
            let count = extracted.chars().filter(|&c| c == sym).count();
            assert_eq!(
                count,
                3,
                "pdftotext U+{:04X} count mismatch (found {count}):\n{extracted}",
                u32::from(sym)
            );
        }
        assert!(
            extracted.contains("a\u{2610}b\u{2611}c\u{2612}d"),
            "adjacent inline checkboxes extracted cleanly:\n{extracted}"
        );
        assert!(
            extracted.contains("[\u{2610}] [\u{2611}] [\u{2612}]"),
            "code block checkboxes extracted cleanly:\n{extracted}"
        );
        assert!(
            extracted.contains("OpenTask")
                && extracted.contains("CheckedTask")
                && extracted.contains("CrossedTask"),
            "missing task labels in pdftotext output:\n{extracted}"
        );

        // Also check the checkboxes-only PDF through pdftotext.
        let mut child2 = std::process::Command::new("pdftotext")
            .args(["-", "-"])
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        child2.stdin.take().unwrap().write_all(&pdf).unwrap();
        let output2 = child2.wait_with_output().unwrap();
        assert!(output2.status.success());
        let extracted2 = String::from_utf8(output2.stdout).unwrap();
        assert!(
            extracted2.contains('\u{2610}')
                && extracted2.contains('\u{2611}')
                && extracted2.contains('\u{2612}'),
            "checkboxes-only PDF extracted all three symbols:\n{extracted2}"
        );
    }
}

#[test]
fn code_block_checkboxes_stay_strictly_inside_narrow_column_width() {
    let boxes = "\u{2610}\u{2611}\u{2612}".repeat(14); // 42 checkboxes
    let cols = columns_div(
        &[("gap", "10pt")],
        vec![
            column_div(
                &[("width", "35%")],
                vec![Block::code_block(Attr::default(), boxes.into())],
            ),
            column_div(&[("width", "65%")], vec![para("RightNeighbor")]),
        ],
    );
    let document = doc(&[], vec![cols]);
    let mut ctx = Context::pure();
    let pdf = write_embedded_pdf(&document, &EmbeddedPdfOptions::default(), &mut ctx).unwrap();
    check_structure(&pdf);
    assert!(ctx.diagnostics().is_empty(), "{:?}", codes(&ctx));
    check_pdfa2u_pdfua1(&pdf);

    let stream = &content_streams(&pdf)[0];
    let (rx, _) = page_space_text_xy(stream, "(RightNeighbor) Tj").expect("RightNeighbor");
    // Column 1 spans [72.0, 72.0 + 0.35 * (468 - 10)] = [72.0, 232.3]; col 2 starts at 242.3.
    let col1_left = 72.0;
    let col1_right = rx - 10.0;
    assert!((col1_right - 232.3).abs() < 0.5, "col1_right={col1_right}");

    let mut checkbox_count = 0usize;
    for line in stream.lines() {
        if line.contains("/ActualText <FEFF261") {
            checkbox_count += 1;
            let rects = page_space_rects(line);
            assert_eq!(rects.len(), 1, "one box rect per checkbox: {line}");
            let [bx, _, bw, _] = rects[0];
            assert!(
                bx >= col1_left + 5.0 && bx + bw <= col1_right - 5.0,
                "checkbox rect [{bx}, {}] overflowed column 1 [{col1_left}, {col1_right}]",
                bx + bw
            );
        }
    }
    assert_eq!(checkbox_count, 42, "all 42 checkboxes rendered");
}

#[test]
fn list_markers_in_narrow_columns_never_draw_left_of_column_origin() {
    // Two columns with gap=0 where column 2 is exactly MIN_COLUMN_WIDTH (36pt)
    // and contains a task list, a bullet list, and an ordered list.
    let narrow_lists = vec![
        Block::BulletList(vec![
            vec![Block::Plain(vec![
                Inline::Str("\u{2610}".into()),
                Inline::Space,
                Inline::Str("T1".into()),
            ])],
            vec![Block::Plain(vec![
                Inline::Str("\u{2611}".into()),
                Inline::Space,
                Inline::Str("T2".into()),
            ])],
            vec![Block::Plain(words("Bul"))],
        ]),
        Block::ordered_list(
            ListAttributes {
                start: 10,
                style: ListNumberStyle::Decimal,
                delim: ListNumberDelim::Period,
            },
            vec![vec![Block::Plain(words("Ord"))]],
        ),
    ];
    let cols = columns_div(
        &[("gap", "0pt")],
        vec![
            column_div(&[("width", "432pt")], vec![para("WideLeftCol")]),
            column_div(&[("width", "36pt")], narrow_lists),
        ],
    );
    let document = doc(&[], vec![cols]);
    let mut ctx = Context::pure();
    let pdf = write_embedded_pdf(&document, &EmbeddedPdfOptions::default(), &mut ctx).unwrap();
    check_structure(&pdf);
    assert!(ctx.diagnostics().is_empty(), "{:?}", codes(&ctx));
    check_pdfa2u_pdfua1(&pdf);

    let stream = &content_streams(&pdf)[0];
    // Letter content box: x=72, w=468. Col 1 = 432pt -> Col 2 starts at x = 72 + 432 = 504.
    let col2_x = 504.0;
    for marker in [
        "(\u{2022}) Tj",
        "(10.) Tj",
        "(T1) Tj",
        "(T2) Tj",
        "(Bul) Tj",
        "(Ord) Tj",
    ] {
        let (mx, _) =
            page_space_text_xy(stream, marker).unwrap_or_else(|| panic!("missing {marker}"));
        assert!(
            mx >= col2_x - 0.05,
            "marker/item {marker} drew left of column 2 origin {col2_x}: x={mx}"
        );
    }
    // Check both task checkbox rects stay >= col2_x.
    let mut cb_seen = 0usize;
    for line in stream.lines() {
        if line.contains("/ActualText <FEFF261") {
            cb_seen += 1;
            let [bx, _, bw, _] = page_space_rects(line)[0];
            assert!(
                bx >= col2_x - 0.05 && bx + bw <= col2_x + 36.0 + 0.05,
                "checkbox [{bx}, {}] outside narrow col2 [{col2_x}, {}]",
                bx + bw,
                col2_x + 36.0
            );
        }
    }
    assert_eq!(cb_seen, 2);
}

#[test]
fn nested_overflowing_columns_preserve_cumulative_outer_frame_padding() {
    // Outer padded frame (36pt) -> outer .columns row -> padded column (6pt) ->
    // nested overflowing .columns row spanning into page 2.
    let nested_long: Vec<Block> = (0..46).map(|i| para(&format!("DeepRow{i}"))).collect();
    let nested_row = columns_div(
        &[],
        vec![
            column_div(&[("width", "50%")], nested_long),
            column_div(&[("width", "50%")], vec![para("DeepSibling")]),
        ],
    );
    let outer_row = columns_div(
        &[],
        vec![
            column_div(
                &[
                    ("width", "70%"),
                    (
                        "style",
                        "background: #eef6ff; border: 1pt solid #0055aa; padding: 6pt",
                    ),
                ],
                vec![nested_row, para("AfterNestedInInnerCol")],
            ),
            column_div(&[("width", "30%")], vec![para("OuterRightShort")]),
        ],
    );
    let outer_frame = Block::div(
        Attr::new(
            "",
            vec![],
            vec![(
                "style".into(),
                "background: #f5f5f5; border: 1pt solid #cccccc; padding: 36pt".into(),
            )],
        ),
        vec![outer_row, para("AfterOuterRow")],
    );
    let document = doc(&[], vec![outer_frame]);
    let mut ctx = Context::pure();
    let pdf = write_embedded_pdf(&document, &EmbeddedPdfOptions::default(), &mut ctx).unwrap();
    check_structure(&pdf);
    assert!(ctx.diagnostics().is_empty(), "{:?}", codes(&ctx));
    check_pdfa2u_pdfua1(&pdf);

    let streams = content_streams(&pdf);
    assert!(streams.len() >= 2, "must overflow to page 2");

    // On every page, NO frame fill/border rectangle may draw below bottom margin (72pt).
    for (page_idx, stream) in streams.iter().enumerate() {
        for [rx, ry, rw, rh] in page_space_rects(stream) {
            // Skip tiny inline/checkbox rects; check background frame boxes (w > 50).
            if rw > 50.0 {
                assert!(
                    ry >= 71.95,
                    "page {page_idx} frame [{rx}, {ry}, w={rw}, h={rh}] drew below bottom margin 72"
                );
            }
        }
    }

    // On page 2: outer frame top = 720, inner padded column top = 720 - 36 = 684,
    // and nested row continuation text starts below 720 - (36 + 6) = 678.
    let page2 = &streams[1];
    let outer_box_p2 = page_space_rects(page2)
        .into_iter()
        .find(|r| (r[0] - 72.0).abs() < 0.5 && (r[2] - 468.0).abs() < 0.5)
        .expect("outer frame box on page 2");
    let outer_top_p2 = outer_box_p2[1] + outer_box_p2[3];
    assert!(
        (outer_top_p2 - 720.0).abs() < 0.5,
        "outer frame resumes at page top 720, got {outer_top_p2}"
    );

    let inner_box_p2 = page_space_rects(page2)
        .into_iter()
        .find(|r| (r[0] - 108.0).abs() < 0.5 && r[2] > 200.0 && r[2] < 400.0)
        .expect("inner padded column box on page 2");
    let inner_top_p2 = inner_box_p2[1] + inner_box_p2[3];
    assert!(
        (inner_top_p2 - 684.0).abs() < 0.5,
        "inner padded column resumes at 720 - 36 = 684 (not raw 720), got {inner_top_p2}"
    );

    // First DeepRow line on page 2 must sit below 684 - 6 = 678 (combined 42pt continuation pad).
    let first_p2_deep_y = page2
        .lines()
        .filter(|line| line.contains("(DeepRow"))
        .filter_map(|line| text_xy(line, "(DeepRow").map(|(_, y)| y))
        .fold(f64::NEG_INFINITY, f64::max);
    assert!(
        first_p2_deep_y < 678.0,
        "page 2 nested text baseline ({first_p2_deep_y}) must stay inside 36+6=42pt top pad (< 678)"
    );
}

#[test]
fn column_anchors_land_on_final_page_and_emit_column_x_in_xyz() {
    // Filler paragraphs push the framed column near the bottom of page 1 so
    // `begin_frame` moves it to page 2, PLUS a side-by-side right-column anchor.
    let mut blocks: Vec<Block> = (0..28).map(|i| para(&format!("Lead{i}"))).collect();
    blocks.push(Block::Para(vec![
        link("#right-col-head", "Jump right"),
        Inline::Space,
        link("#pushed-box", "Jump box"),
    ]));
    blocks.push(columns_div(
        &[("gap", "20pt")],
        vec![
            column_div(&[], vec![para("LeftSideAnchor")]),
            column_div(
                &[],
                vec![header(1, "right-col-head", "Right Column Target")],
            ),
        ],
    ));
    // Push down to near bottom of page 1 so the padded div breaks onto page 2.
    blocks.extend((0..12).map(|i| para(&format!("Push{i}"))));
    blocks.push(Block::div(
        Attr::new(
            "pushed-box",
            vec![],
            vec![(
                "style".into(),
                "border: 1pt solid #888; padding: 36pt".into(),
            )],
        ),
        vec![para("InsidePushedBox")],
    ));

    let document = doc(&[], blocks);
    let mut ctx = Context::pure();
    let pdf = write_embedded_pdf(&document, &EmbeddedPdfOptions::default(), &mut ctx).unwrap();
    check_structure(&pdf);
    assert!(ctx.diagnostics().is_empty(), "{:?}", codes(&ctx));
    check_pdfa2u_pdfua1(&pdf);

    let streams = content_streams(&pdf);
    assert!(streams.len() >= 2, "pushed box must land on page 2");
    let (target_x, _) = page_space_text_xy(&streams[0], "(Right Column Target) Tj")
        .or_else(|| page_space_text_xy(&streams[1], "(Right Column Target) Tj"))
        .expect("Right Column Target");
    assert!(target_x > 300.0, "right column target x={target_x}");
    assert!(
        streams[1].contains("(InsidePushedBox) Tj"),
        "pushed box moved to page 2"
    );

    // Inspect raw PDF objects to verify both `/Dest [page_obj 0 R /XYZ x y null]` targets.
    let raw = String::from_utf8_lossy(&inflate_streams(&pdf)).into_owned();
    let objects = parse_pdf_objects(&raw);
    let catalog = parse_pdf_values(&objects[&1].0);
    let pages_id = catalog[0].dict_get("Pages").and_then(pdf_ref_id).unwrap();
    let pages_vals = parse_pdf_values(&objects[&pages_id].0);
    let PdfVal::Arr(kids) = pages_vals[0].dict_get("Kids").unwrap() else {
        panic!("Pages /Kids");
    };
    let page_objs = parse_indirect_ref_list(kids);

    let mut found_right = false;
    let mut found_box = false;
    for (body, _) in objects.values() {
        if !body.contains("/Subtype /Link") {
            continue;
        }
        let vals = parse_pdf_values(body);
        let dict = &vals[0];
        let Some(PdfVal::Arr(dest)) = dict.dict_get("Dest") else {
            continue;
        };
        let dest_page_obj = dest[0].as_u32().unwrap();
        assert_eq!(dest[3].as_name(), Some("XYZ"));
        let dest_x = dest[4].as_f64().unwrap();
        if body.contains(&utf16_hex("Jump right")) {
            found_right = true;
            assert!(
                (dest_x - target_x).abs() < 0.5,
                "right-column /XYZ x ({dest_x}) must match column x ({target_x})"
            );
        }
        if body.contains(&utf16_hex("Jump box")) {
            found_box = true;
            assert_eq!(
                dest_page_obj, page_objs[1],
                "framed div anchor must point to page 2 ({}), got {dest_page_obj}",
                page_objs[1]
            );
            assert!((dest_x - 72.0).abs() < 0.5, "box dest_x={dest_x}");
        }
    }
    assert!(found_right && found_box, "both link destinations verified");
}

#[test]
fn columns_row_keeps_siblings_on_same_page_for_tall_image_and_wrapped_heading() {
    // Fixture A: tall image in column 1 near bottom of page 1.
    let tall_jpg = jpeg(8, 120, 220, 3, false);
    let mut blocks_img: Vec<Block> = (0..26).map(|i| para(&format!("ImgFiller{i}"))).collect();
    blocks_img.push(columns_div(
        &[],
        vec![
            column_div(
                &[("width", "50%")],
                vec![Block::Para(vec![image(
                    "tall.jpg",
                    "Tall diagram",
                    &[("width", "120pt"), ("height", "220pt")],
                )])],
            ),
            column_div(&[("width", "50%")], vec![para("ImgSiblingCol2")]),
        ],
    ));
    let mut ctx_img = media_context(&[("tall.jpg", &tall_jpg)]);
    let pdf_img = write_embedded_pdf(
        &doc(&[], blocks_img),
        &EmbeddedPdfOptions::default(),
        &mut ctx_img,
    )
    .unwrap();
    check_structure(&pdf_img);
    assert!(ctx_img.diagnostics().is_empty(), "{:?}", codes(&ctx_img));
    check_pdfa2u_pdfua1(&pdf_img);
    let streams_img = content_streams(&pdf_img);
    assert_eq!(
        streams_img.len(),
        2,
        "tall image row moves cleanly to page 2"
    );
    assert!(
        !streams_img[0].contains("/Im1 Do") && !streams_img[0].contains("(ImgSiblingCol2) Tj"),
        "neither sibling starts on page 1"
    );
    assert!(
        streams_img[1].contains("/Im1 Do") && streams_img[1].contains("(ImgSiblingCol2) Tj"),
        "both tall image and sibling start together on page 2"
    );

    // Fixture B: wrapped multi-line heading in column 1 near bottom of page 1.
    let mut blocks_hdr: Vec<Block> = (0..28).map(|i| para(&format!("HdrFiller{i}"))).collect();
    blocks_hdr.push(columns_div(
        &[],
        vec![
            column_div(
                &[("width", "40%")],
                vec![
                    header(
                        1,
                        "wrapped-col-h2",
                        "Long Multi Line Wrapped Column Heading Title",
                    ),
                    para("UnderWrappedHeading"),
                ],
            ),
            column_div(&[("width", "60%")], vec![para("HdrSiblingCol2")]),
        ],
    ));
    let mut ctx_hdr = Context::pure();
    let pdf_hdr = write_embedded_pdf(
        &doc(&[], blocks_hdr),
        &EmbeddedPdfOptions::default(),
        &mut ctx_hdr,
    )
    .unwrap();
    check_structure(&pdf_hdr);
    assert!(ctx_hdr.diagnostics().is_empty(), "{:?}", codes(&ctx_hdr));
    check_pdfa2u_pdfua1(&pdf_hdr);
    let streams_hdr = content_streams(&pdf_hdr);
    assert_eq!(
        streams_hdr.len(),
        2,
        "wrapped heading row moves cleanly to page 2"
    );
    let col1_page = streams_hdr
        .iter()
        .position(|s| s.contains("(Long Multi"))
        .expect("col1 wrapped heading");
    let col2_page = streams_hdr
        .iter()
        .position(|s| s.contains("(HdrSiblingCol2) Tj"))
        .expect("col2 sibling");
    assert_eq!(
        col1_page, col2_page,
        "column 1 heading (page {col1_page}) and column 2 sibling (page {col2_page}) must start on same page"
    );
}

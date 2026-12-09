use super::*;

#[test]
fn repeated_table_headers_suppress_untagged_link_annotations() {
    let linked_cb = Inline::link(
        Attr::default(),
        vec![
            Inline::Str("\u{2610}".into()),
            Inline::Space,
            Inline::Str("LinkedBox".into()),
        ],
        Target::new("https://example.org/box", ""),
    );
    let table = table_of(
        vec![
            vec![Block::Plain(vec![linked_cb])],
            vec![Block::Plain(vec![link(
                "https://example.org/col",
                "LinkedText",
            )])],
        ],
        (0..75)
            .map(|i| vec![vec![para(&format!("Row{i}"))], vec![para("Val")]])
            .collect(),
    );
    let document = doc(&[], vec![table]);
    let mut ctx = Context::pure();
    let pdf = write_embedded_pdf(&document, &EmbeddedPdfOptions::default(), &mut ctx).unwrap();
    check_structure(&pdf);
    assert!(ctx.diagnostics().is_empty(), "{:?}", codes(&ctx));
    // Full ParentTree verification asserts ZERO untagged annotations on any page.
    check_pdfa2u_pdfua1(&pdf);

    assert!(
        page_count(&pdf) >= 2,
        "table must repeat headers across pages"
    );
    let body = text(&pdf);
    assert_eq!(
        body.matches("/Subtype /Link").count(),
        2,
        "only the 2 original header links emit annotations; repeated artifact headers emit 0"
    );
    assert_eq!(body.matches("/StructParent ").count(), 2);
}

#[test]
fn three_column_sibling_overflow_and_newspaper_mode_verify_parent_tree_and_coords() {
    // Fixture A: 3-column sibling overflow:
    // col 1 -> page 2 (with external link), col 2 -> page 1 (with image),
    // col 3 -> page 3 (with link, footnote, and image).
    let thumb = png_rows(2, 2, &[vec![20, 80, 180, 200, 100, 40]], 0);
    let mut col1_blocks: Vec<Block> = (0..38).map(|i| para(&format!("C1Line{i}"))).collect();
    col1_blocks.push(Block::Para(vec![link(
        "https://example.org/c1",
        "Col1Link",
    )]));
    let col2_blocks = vec![
        para("C2OnlyPage1"),
        Block::Para(vec![image("thumb.png", "Col2 icon", &[("width", "24pt")])]),
    ];
    let mut col3_blocks: Vec<Block> = (0..66).map(|i| para(&format!("C3Line{i}"))).collect();
    col3_blocks.push(Block::Para(vec![
        link("https://example.org/c3", "Col3Link"),
        Inline::Note(vec![para("Col3 footnote body.")]),
    ]));
    col3_blocks.push(Block::Para(vec![image(
        "thumb.png",
        "Col3 icon",
        &[("width", "24pt")],
    )]));

    let doc3 = doc(
        &[("title", meta_text("Three Column Overflow"))],
        vec![
            columns_div(
                &[("gap", "12pt")],
                vec![
                    column_div(&[], col1_blocks),
                    column_div(&[], col2_blocks),
                    column_div(&[], col3_blocks),
                ],
            ),
            para("AfterThreeColumns"),
        ],
    );
    let mut ctx3 = media_context(&[("thumb.png", &thumb)]);
    let pdf3 = write_embedded_pdf(&doc3, &EmbeddedPdfOptions::default(), &mut ctx3).unwrap();
    check_structure(&pdf3);
    assert!(ctx3.diagnostics().is_empty(), "{:?}", codes(&ctx3));
    check_pdfa2u_pdfua1(&pdf3);

    let streams3 = content_streams(&pdf3);
    assert_eq!(streams3.len(), 3, "col 1 -> p2, col 2 -> p1, col 3 -> p3");
    // Page 1: all three start side-by-side.
    let (c1x, c1y) = page_space_text_xy(&streams3[0], "(C1Line0) Tj").expect("C1 p1");
    let (c2x, c2y) = page_space_text_xy(&streams3[0], "(C2OnlyPage1) Tj").expect("C2 p1");
    let (c3x, c3y) = page_space_text_xy(&streams3[0], "(C3Line0) Tj").expect("C3 p1");
    assert!(c1x < c2x && c2x < c3x, "{c1x} < {c2x} < {c3x}");
    assert!((c1y - c2y).abs() < 0.1 && (c2y - c3y).abs() < 0.1);
    // Page 2: col 1 ends on page 2, col 2 absent.
    assert!(streams3[1].contains("(Col1Link) Tj"));
    assert!(!streams3[1].contains("(C2OnlyPage1) Tj"));
    assert!(!streams3[2].contains("(Col1Link) Tj"));
    // Page 3: col 3 finishes on page 3, AfterThreeColumns draws below it at x=72.
    let (_, c3_end_y) = page_space_text_xy(&streams3[2], "(Col3Link) Tj").expect("C3 p3");
    let (after_x, after_y) =
        page_space_text_xy(&streams3[2], "(AfterThreeColumns) Tj").expect("AfterThreeColumns p3");
    assert!((after_x - 72.0).abs() < 0.1, "after_x={after_x}");
    assert!(
        after_y < c3_end_y,
        "after_y={after_y} < c3_end_y={c3_end_y}"
    );

    // Fixture B: Newspaper mode (`columns: 2`) with `.columns` divs in BOTH
    // newspaper column 0 (left half) and newspaper column 1 (right half, col_dx > 0).
    let mut news_blocks = vec![columns_div(
        &[("gap", "8pt")],
        vec![
            column_div(&[], vec![para("News0Left")]),
            column_div(&[], vec![para("News0Right")]),
        ],
    )];
    // Fill newspaper column 0 so the next `.columns` div flows into newspaper column 1.
    news_blocks.extend((0..30).map(|i| para(&format!("NewsFill{i}"))));
    news_blocks.push(columns_div(
        &[("gap", "8pt")],
        vec![
            column_div(&[], vec![para("News1Left")]),
            column_div(&[], vec![para("News1Right")]),
        ],
    ));
    news_blocks.push(para("News1After"));

    let doc_news = doc(
        &[("pdf-css", meta_text("body { columns: 2 }"))],
        news_blocks,
    );
    let mut ctx_news = Context::pure();
    let pdf_news =
        write_embedded_pdf(&doc_news, &EmbeddedPdfOptions::default(), &mut ctx_news).unwrap();
    check_structure(&pdf_news);
    assert!(ctx_news.diagnostics().is_empty(), "{:?}", codes(&ctx_news));
    check_pdfa2u_pdfua1(&pdf_news);

    let news_stream = &content_streams(&pdf_news)[0];
    // Letter width=612, margin=72, full=468, default newspaper gap=2*11=22 ->
    // news_col_w = (468 - 22) / 2 = 223.
    // Newspaper col 0 spans [72, 295]; newspaper col 1 spans [317, 540].
    // Inside each 223pt newspaper column, a 2-column fenced div with gap=8pt
    // puts its two columns at offset 0 and (223 - 8)/2 + 8 = 115.5.
    let (n0lx, n0ly) = page_space_text_xy(news_stream, "(News0Left) Tj").expect("News0Left");
    let (n0rx, n0ry) = page_space_text_xy(news_stream, "(News0Right) Tj").expect("News0Right");
    assert!((n0lx - 72.0).abs() < 0.2, "n0lx={n0lx}");
    assert!((n0rx - 187.5).abs() < 0.2, "n0rx={n0rx}");
    assert!((n0ly - n0ry).abs() < 0.1);

    let (n1lx, n1ly) = page_space_text_xy(news_stream, "(News1Left) Tj").expect("News1Left");
    let (n1rx, n1ry) = page_space_text_xy(news_stream, "(News1Right) Tj").expect("News1Right");
    let (n1ax, n1ay) = page_space_text_xy(news_stream, "(News1After) Tj").expect("News1After");
    assert!((n1lx - 317.0).abs() < 0.2, "n1lx={n1lx}");
    assert!((n1rx - 432.5).abs() < 0.2, "n1rx={n1rx}");
    assert!((n1ly - n1ry).abs() < 0.1);
    assert!((n1ax - 317.0).abs() < 0.2, "n1ax={n1ax}");
    assert!(n1ay < n1ly);
}

#[test]
fn stacked_empty_columns_respect_deadline() {
    let empty_cols: Vec<Block> = (0..2000).map(|_| column_div(&[], vec![])).collect();
    let document = doc(&[], vec![columns_div(&[], empty_cols)]);
    let mut ctx = Context::pure();
    ctx.set_deadline(Some(Instant::now()));
    let err = write_embedded_pdf(&document, &EmbeddedPdfOptions::default(), &mut ctx).unwrap_err();
    assert_eq!(err, Error::Timeout);
}

#[test]
fn handles_task_inline_boundary_extreme_weights_malformed_css_and_tiny_strokes() {
    // Finding 10: Str("☐") immediately followed by Strong("Bold") stays inline with bullet.
    let list = Block::BulletList(vec![vec![Block::Plain(vec![
        Inline::Str("\u{2610}".into()),
        Inline::Strong(vec![Inline::Str("BoldImmediately".into())]),
    ])]]);
    // Finding 11: extreme weights 1e308% + 1%.
    let extreme = columns_div(
        &[],
        vec![
            column_div(&[("width", "1e308%")], vec![para("HugeWeight")]),
            column_div(&[("width", "1%")], vec![para("Tiny")]),
        ],
    );
    // Finding 12: malformed padding & non-finite RGB ignored cleanly.
    let bad_css = Block::div(
        Attr::new(
            "",
            vec![],
            vec![(
                "style".into(),
                "padding: 12pt junk; color: rgb(NaN, 0, 0); background: rgb(inf, 0, 0)".into(),
            )],
        ),
        vec![para("BadCssDiv")],
    );
    // Finding 13: deeply nested superscript checkbox stays hollow with proportional stroke.
    let tiny_cb = Block::Para(vec![Inline::Superscript(vec![Inline::Superscript(vec![
        Inline::Superscript(vec![Inline::Superscript(vec![Inline::Str(
            "\u{2611}".into(),
        )])]),
    ])])]);

    let document = doc(&[], vec![list, extreme, bad_css, tiny_cb]);
    let mut ctx = Context::pure();
    let pdf = write_embedded_pdf(&document, &EmbeddedPdfOptions::default(), &mut ctx).unwrap();
    check_structure(&pdf);
    assert!(ctx.diagnostics().is_empty(), "{:?}", codes(&ctx));
    check_pdfa2u_pdfua1(&pdf);

    let stream = &content_streams(&pdf)[0];
    assert!(
        stream.contains("(\u{2022}) Tj"),
        "Str(☐) followed by Strong must keep bullet marker"
    );
    assert!(stream.contains("(BoldImmediately) Tj"));

    // HugeWeight and Tiny sit side by side within margins, with Tiny >= 36pt wide.
    let (hx, hy) = page_space_text_xy(stream, "(HugeWeight) Tj").expect("HugeWeight");
    let (tx, ty) = page_space_text_xy(stream, "(Tiny) Tj").expect("Tiny");
    assert!((hx - 72.0).abs() < 0.2);
    assert!((tx - (540.0 - 36.0)).abs() < 0.5, "tx={tx}");
    assert!((hy - ty).abs() < 0.1);

    // BadCssDiv should NOT have a background fill or NaN/0-clamped color.
    let (bx, _) = page_space_text_xy(stream, "(BadCssDiv) Tj").expect("BadCssDiv");
    assert!(
        (bx - 72.0).abs() < 0.2,
        "malformed padding rejected so x stays 72, got {bx}"
    );

    // Tiny nested superscript checkbox stroke must be strictly less than 0.20 * side.
    let tiny_line = stream
        .lines()
        .find(|line| line.contains("/ActualText <FEFF2611>"))
        .expect("tiny superscript checkbox");
    let [_, _, side, _] = page_space_rects(tiny_line)[0];
    let stroke: f64 = tiny_line
        .split(" w ")
        .next()
        .and_then(|before| before.split_whitespace().last())
        .and_then(|tok| tok.parse().ok())
        .expect("stroke width");
    assert!(
        stroke <= side * 0.15,
        "tiny checkbox stroke ({stroke}) must be capped below side ({side})"
    );
}

#[test]
fn embedded_svg_text_renders_ballot_boxes_natively_without_missing_glyphs() {
    let svg = "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"160\" height=\"40\" viewBox=\"0 0 160 40\">\
<text x=\"80\" y=\"24\" text-anchor=\"middle\" font-size=\"12\" fill=\"#112233\">\u{2610} Todo \u{2611} Done \u{2612} Fail</text>\
</svg>";
    let mut ctx = Context::pure();
    ctx.media.insert(
        "tasks.svg",
        MediaItem {
            mime_type: "image/svg+xml".into(),
            contents: svg.as_bytes().to_vec(),
        },
    );
    let document = doc(
        &[],
        vec![Block::Para(vec![Inline::image(
            Attr::default(),
            words("Task SVG"),
            Target::new("tasks.svg", ""),
        )])],
    );
    let pdf = write_embedded_pdf(&document, &EmbeddedPdfOptions::default(), &mut ctx).unwrap();
    check_structure(&pdf);
    assert!(
        ctx.diagnostics().is_empty(),
        "expected zero diagnostics (no W_PDF_GLYPH_MISSING), got {:?}",
        codes(&ctx)
    );
    check_pdfa2u_pdfua1(&pdf);

    let body = text(&pdf);
    assert!(!body.contains("(?) Tj"), "SVG text must not substitute `?`");
    assert!(body.contains("/Span << /ActualText <FEFF2610> >> BDC "));
    assert!(body.contains("/Span << /ActualText <FEFF2611> >> BDC "));
    assert!(body.contains("/Span << /ActualText <FEFF2612> >> BDC "));
    assert!(
        body.contains("( Todo ) Tj") && body.contains("( Done ) Tj") && body.contains("( Fail) Tj")
    );
}

#[test]
fn sibling_columns_with_tall_table_header_break_together() {
    let mut blocks: Vec<Block> = (0..24).map(|i| para(&format!("FillerLine{i}"))).collect();
    let header_text = format!("LeftTable {}", "wideword ".repeat(28));
    let tall_table = table_of(
        vec![vec![Block::Plain(words(header_text.trim()))]],
        vec![vec![vec![Block::Plain(words("CellBody"))]]],
    );
    blocks.push(columns_div(
        &[],
        vec![
            column_div(&[("width", "40%")], vec![tall_table]),
            column_div(&[("width", "60%")], vec![para("RightSibling")]),
        ],
    ));
    let mut ctx = Context::pure();
    let pdf =
        write_embedded_pdf(&doc(&[], blocks), &EmbeddedPdfOptions::default(), &mut ctx).unwrap();
    check_structure(&pdf);
    check_pdfa2u_pdfua1(&pdf);

    let streams = content_streams(&pdf);
    assert!(
        streams.len() >= 2,
        "expected 2+ pages, got {}",
        streams.len()
    );
    let left_page = streams
        .iter()
        .position(|s| s.contains("(LeftTable"))
        .expect("LeftTable present");
    let right_page = streams
        .iter()
        .position(|s| s.contains("(RightSibling) Tj"))
        .expect("RightSibling present");
    assert_eq!(
        left_page, right_page,
        "table column (page {left_page}) and sibling (page {right_page}) must start on the same page"
    );
}

#[test]
fn narrow_column_task_checkbox_stays_with_wrapped_label_across_page_break() {
    let mut blocks: Vec<Block> = (0..28).map(|i| para(&format!("LeadPara{i}"))).collect();
    let task_list = Block::BulletList(vec![vec![Block::Plain(vec![
        Inline::Str("\u{2610}".into()),
        Inline::Space,
        Inline::Str("Task".into()),
        Inline::Space,
        Inline::Str("label".into()),
        Inline::Space,
        Inline::Str("has".into()),
        Inline::Space,
        Inline::Str("words".into()),
    ])]]);
    blocks.push(columns_div(
        &[],
        vec![
            column_div(&[("width", "1%")], vec![task_list]),
            column_div(&[("width", "99%")], vec![para("WideRight")]),
        ],
    ));
    let mut ctx = Context::pure();
    let pdf =
        write_embedded_pdf(&doc(&[], blocks), &EmbeddedPdfOptions::default(), &mut ctx).unwrap();
    check_structure(&pdf);
    check_pdfa2u_pdfua1(&pdf);

    let streams = content_streams(&pdf);
    let box_page = streams
        .iter()
        .position(|s| s.contains("/ActualText <FEFF2610>"))
        .expect("checkbox present");
    let label_page = streams
        .iter()
        .position(|s| s.contains("(Task)"))
        .expect("Task label present");
    assert_eq!(
        box_page, label_page,
        "checkbox (page {box_page}) must stay on the same page as its label (page {label_page})"
    );
}

#[test]
fn link_to_columns_wrapper_targets_the_page_where_columns_start() {
    let mut blocks = vec![Block::Para(vec![link("#row", "Jump")])];
    blocks.extend((0..23).map(|i| para(&format!("ParaBeforeRow{i}"))));
    let wrapper = Block::div(
        Attr::new("row", vec!["columns".into()], vec![]),
        vec![
            column_div(
                &[("width", "40%")],
                vec![header(
                    1,
                    "left-h",
                    "LeftTitle long wrapped heading words more lots of words another line",
                )],
            ),
            column_div(&[("width", "60%")], vec![para("RightAfterHeading")]),
        ],
    );
    blocks.push(wrapper);

    let mut ctx = Context::pure();
    let pdf =
        write_embedded_pdf(&doc(&[], blocks), &EmbeddedPdfOptions::default(), &mut ctx).unwrap();
    check_structure(&pdf);
    check_pdfa2u_pdfua1(&pdf);

    let streams = content_streams(&pdf);
    assert!(streams.len() >= 2, "expected 2+ pages");
    let left_page = streams
        .iter()
        .position(|s| s.contains("(LeftTitle"))
        .expect("LeftTitle present");
    let right_page = streams
        .iter()
        .position(|s| s.contains("(RightAfterHeading) Tj"))
        .expect("RightAfterHeading present");
    assert_eq!(left_page, 1, "columns should start on page 2 (index 1)");
    assert_eq!(right_page, 1, "right sibling should start on page 2");

    let raw = String::from_utf8_lossy(&inflate_streams(&pdf)).into_owned();
    let objects = parse_pdf_objects(&raw);
    let catalog = parse_pdf_values(&objects[&1].0);
    let pages_id = catalog[0].dict_get("Pages").and_then(pdf_ref_id).unwrap();
    let pages_vals = parse_pdf_values(&objects[&pages_id].0);
    let PdfVal::Arr(kids) = pages_vals[0].dict_get("Kids").unwrap() else {
        panic!("Pages /Kids");
    };
    let page_objs = parse_indirect_ref_list(kids);
    let target_obj = page_objs[left_page];
    let mut found_jump = false;
    for (body, _) in objects.values() {
        if !body.contains("/Subtype /Link") || !body.contains(&utf16_hex("Jump")) {
            continue;
        }
        let vals = parse_pdf_values(body);
        let Some(PdfVal::Arr(dest)) = vals[0].dict_get("Dest") else {
            continue;
        };
        found_jump = true;
        assert_eq!(
            dest[0].as_u32(),
            Some(target_obj),
            "link to #row targeted {:?}, expected page 2 obj {target_obj}",
            dest[0]
        );
    }
    assert!(found_jump, "Jump link annotation not found");
}

#[test]
fn large_checkbox_clamps_inside_narrow_column_width() {
    let document = doc(
        &[("pdf-css", meta_text("body { font-size: 64pt }"))],
        vec![columns_div(
            &[("gap", "0pt")],
            vec![
                column_div(&[("width", "1%")], vec![para("\u{2610}")]),
                column_div(&[("width", "99%")], vec![para("Next")]),
            ],
        )],
    );
    let mut ctx = Context::pure();
    let pdf = write_embedded_pdf(&document, &EmbeddedPdfOptions::default(), &mut ctx).unwrap();
    check_structure(&pdf);
    check_pdfa2u_pdfua1(&pdf);

    let stream = &content_streams(&pdf)[0];
    let (next_x, _) = page_space_text_xy(stream, "(Next) Tj").expect("Next column text");
    let cb_line = stream
        .lines()
        .find(|line| line.contains("/ActualText <FEFF2610>"))
        .expect("checkbox line");
    let [bx, _, side, _] = page_space_rects(cb_line)[0];
    assert!(
        bx >= 72.0 - 0.01 && bx + side <= next_x + 0.01,
        "checkbox [{bx}, {}] must stay inside col 1 [72, {next_x}]",
        bx + side
    );
}

#[test]
fn malformed_rgb_and_rgba_values_are_rejected() {
    let bad_styles = [
        ("BadEmptyChannel", "color: rgb(255,,0,0)"),
        ("BadNaNAlpha", "color: rgba(255,0,0,NaN)"),
        ("BadSlashNaN", "color: rgb(255 0 0 / NaN)"),
        ("BadMixedSep", "color: rgb(255, 0, 0 / 0.5)"),
    ];
    let blocks: Vec<Block> = bad_styles
        .iter()
        .map(|(label, style)| {
            Block::div(
                Attr::new("", vec![], vec![("style".into(), (*style).into())]),
                vec![para(label)],
            )
        })
        .collect();
    let mut ctx = Context::pure();
    let pdf =
        write_embedded_pdf(&doc(&[], blocks), &EmbeddedPdfOptions::default(), &mut ctx).unwrap();
    check_structure(&pdf);
    let stream = &content_streams(&pdf)[0];
    assert!(
        !stream.contains("1 0 0 rg"),
        "malformed rgb/rgba must not apply red color:\n{stream}"
    );
}

#[test]
fn embedded_svg_rtl_text_with_checkbox_preserves_visual_order() {
    let svg = "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"200\" height=\"40\" viewBox=\"0 0 200 40\">\
<text x=\"10\" y=\"24\" font-size=\"12\">\u{05D0}\u{05D1}\u{05D2} \u{2611} \u{05D3}\u{05D4}\u{05D5}</text>\
</svg>";
    let mut ctx = Context::pure();
    ctx.media.insert(
        "rtl.svg",
        MediaItem {
            mime_type: "image/svg+xml".into(),
            contents: svg.as_bytes().to_vec(),
        },
    );
    let document = doc(
        &[],
        vec![Block::Para(vec![Inline::image(
            Attr::default(),
            words("RTL SVG"),
            Target::new("rtl.svg", ""),
        )])],
    );
    let pdf = write_embedded_pdf(&document, &EmbeddedPdfOptions::default(), &mut ctx).unwrap();
    check_structure(&pdf);
    assert!(ctx.diagnostics().is_empty(), "{:?}", codes(&ctx));

    let body = text(&pdf);
    // SVG renders as a Form XObject stream (not inline in the page stream).
    // In RTL visual order, the second logical word (דהו) sits to the LEFT of
    // the checkbox, and the first logical word (אבג) sits to the RIGHT.
    let second_word_pos = body
        .find("(\u{05D5}\u{05D4}\u{05D3}")
        .expect("visual RTL second word דהו");
    let checkbox_pos = body
        .find("/ActualText <FEFF2611>")
        .expect("checked SVG box");
    let first_word_pos = body
        .find("\u{05D2}\u{05D1}\u{05D0})")
        .expect("visual RTL first word אבג");
    assert!(
        second_word_pos < checkbox_pos && checkbox_pos < first_word_pos,
        "expected visual order דהו ({second_word_pos}) < ☑ ({checkbox_pos}) < אבג ({first_word_pos})"
    );
    let (second_x, _) = text_xy(&body, "(\u{05D5}\u{05D4}\u{05D3}").expect("second word x");
    let (first_x, _) = text_xy(&body, "\u{05D2}\u{05D1}\u{05D0})").expect("first word x");
    let cb_line_start = body[..checkbox_pos].rfind('\n').map_or(0, |i| i + 1);
    let cb_line_end = body[checkbox_pos..]
        .find('\n')
        .map_or(body.len(), |i| checkbox_pos + i);
    let [cb_x, _, _, _] = page_space_rects(&body[cb_line_start..cb_line_end])[0];
    assert!(
        second_x < cb_x && cb_x < first_x,
        "expected RTL x-coords דהו ({second_x}) < ☑ ({cb_x}) < אבג ({first_x})"
    );
}

#[test]
fn table_header_and_task_label_with_raw_br_and_leading_comment_columns_fit_together() {
    // 1. Table header with seven `<br>LongHeader` segments breaks together with RightSibling.
    let mut header_inlines = vec![Inline::Str("LeftTable".into())];
    for _ in 0..7 {
        header_inlines.push(raw_html("<br>"));
        header_inlines.push(Inline::Str("LongHeader".into()));
    }
    let br_table = table_of(
        vec![vec![Block::Plain(header_inlines)]],
        vec![vec![vec![Block::Plain(words("BodyCell"))]]],
    );
    let mut blocks1 = vec![Block::Para(vec![link("#row", "Jump")])];
    blocks1.extend((0..24).map(|i| para(&format!("LeadTbl{i}"))));
    blocks1.push(Block::div(
        Attr::new("row", vec!["columns".into()], vec![]),
        vec![
            column_div(&[("width", "40%")], vec![br_table]),
            column_div(&[("width", "60%")], vec![para("RightSibling")]),
        ],
    ));
    let mut ctx1 = Context::pure();
    let pdf1 = write_embedded_pdf(
        &doc(&[], blocks1),
        &EmbeddedPdfOptions::default(),
        &mut ctx1,
    )
    .unwrap();
    check_structure(&pdf1);
    let streams1 = content_streams(&pdf1);
    let left_p1 = streams1
        .iter()
        .position(|s| s.contains("(LeftTable) Tj"))
        .expect("LeftTable present");
    let right_p1 = streams1
        .iter()
        .position(|s| s.contains("(RightSibling) Tj"))
        .expect("RightSibling present");
    assert_eq!(
        left_p1, right_p1,
        "table with <br> header must break with sibling"
    );

    // 2. Narrow column task item `- ☐ A<br>B` keeps checkbox and label on the same page.
    let mut blocks2: Vec<Block> = (0..28).map(|i| para(&format!("Lead{i}"))).collect();
    let br_task = Block::BulletList(vec![vec![Block::Plain(vec![
        Inline::Str("\u{2610}".into()),
        Inline::Space,
        Inline::Str("Alpha".into()),
        raw_html("<br>"),
        Inline::Str("Beta".into()),
    ])]]);
    blocks2.push(columns_div(
        &[],
        vec![
            column_div(&[("width", "1%")], vec![br_task]),
            column_div(&[("width", "99%")], vec![para("RightWide")]),
        ],
    ));
    let mut ctx2 = Context::pure();
    let pdf2 = write_embedded_pdf(
        &doc(&[], blocks2),
        &EmbeddedPdfOptions::default(),
        &mut ctx2,
    )
    .unwrap();
    check_structure(&pdf2);
    let streams2 = content_streams(&pdf2);
    let box_p2 = streams2
        .iter()
        .position(|s| s.contains("/ActualText <FEFF2610>"))
        .expect("checkbox present");
    let label_p2 = streams2
        .iter()
        .position(|s| s.contains("(Alpha) Tj"))
        .expect("Alpha present");
    assert_eq!(
        box_p2, label_p2,
        "checkbox and <br> task label must share a page"
    );

    // 3. `{#row .columns}` starting with `<!-- silent -->` records `#row` on page 2.
    let mut blocks3 = vec![Block::Para(vec![link("#row", "Jump")])];
    blocks3.extend((0..24).map(|i| para(&format!("Lead{i}"))));
    blocks3.push(Block::div(
        Attr::new("row", vec!["columns".into()], vec![]),
        vec![
            Block::RawBlock(Box::new((Format::new("html"), "<!-- silent -->".into()))),
            column_div(
                &[("width", "1%")],
                vec![header(
                    2,
                    "narrow-h",
                    "Left text that needs a lot of vertical room",
                )],
            ),
            column_div(&[("width", "99%")], vec![para("WideRight")]),
        ],
    ));
    let mut ctx3 = Context::pure();
    let pdf3 = write_embedded_pdf(
        &doc(&[], blocks3),
        &EmbeddedPdfOptions::default(),
        &mut ctx3,
    )
    .unwrap();
    check_structure(&pdf3);
    let streams3 = content_streams(&pdf3);
    let wide_p3 = streams3
        .iter()
        .position(|s| s.contains("(WideRight) Tj"))
        .expect("WideRight present");
    assert_eq!(
        wide_p3, 1,
        "columns after leading comment should start on page 2"
    );
    let assert_jump_link_page = |pdf: &[u8], expected_page: usize, label: &str| {
        let raw = String::from_utf8_lossy(&inflate_streams(pdf)).into_owned();
        let objects = parse_pdf_objects(&raw);
        let catalog = parse_pdf_values(&objects[&1].0);
        let pages_id = catalog[0].dict_get("Pages").and_then(pdf_ref_id).unwrap();
        let pages_vals = parse_pdf_values(&objects[&pages_id].0);
        let PdfVal::Arr(kids) = pages_vals[0].dict_get("Kids").unwrap() else {
            panic!("Pages /Kids");
        };
        let page_objs = parse_indirect_ref_list(kids);
        let expected_obj = page_objs[expected_page];
        let mut found = false;
        for (body, _) in objects.values() {
            if !body.contains("/Subtype /Link") || !body.contains(&utf16_hex("Jump")) {
                continue;
            }
            let vals = parse_pdf_values(body);
            let Some(PdfVal::Arr(dest)) = vals[0].dict_get("Dest") else {
                continue;
            };
            found = true;
            assert_eq!(
                dest[0].as_u32(),
                Some(expected_obj),
                "{label}: Jump link /Dest targeted {:?}, expected page {expected_page} obj {expected_obj}",
                dest[0]
            );
        }
        assert!(found, "{label}: Jump link annotation not found");
    };
    assert_jump_link_page(&pdf3, wide_p3, "leading HTML comment");

    // 4. Nested `.columns` starting with a leading HTML comment breaks together with outer sibling and `#row`.
    let mut blocks4 = vec![Block::Para(vec![link("#row", "Jump")])];
    blocks4.extend((0..24).map(|i| para(&format!("Lead{i}"))));
    let nested_inner = Block::div(
        Attr::new("", vec!["columns".into()], vec![]),
        vec![
            Block::RawBlock(Box::new((Format::new("html"), "<!-- silent -->".into()))),
            column_div(
                &[("width", "1%")],
                vec![header(
                    2,
                    "nested-narrow-h",
                    "Left text that needs a lot of vertical room",
                )],
            ),
            column_div(&[("width", "99%")], vec![para("NestedWideRight")]),
        ],
    );
    blocks4.push(Block::div(
        Attr::new("row", vec!["columns".into()], vec![]),
        vec![
            column_div(&[("width", "75%")], vec![nested_inner]),
            column_div(&[("width", "25%")], vec![para("OuterSibling")]),
        ],
    ));
    let mut ctx4 = Context::pure();
    let pdf4 = write_embedded_pdf(
        &doc(&[], blocks4),
        &EmbeddedPdfOptions::default(),
        &mut ctx4,
    )
    .unwrap();
    check_structure(&pdf4);
    let streams4 = content_streams(&pdf4);
    let nested_p4 = streams4
        .iter()
        .position(|s| s.contains("(NestedWideRight) Tj"))
        .expect("NestedWideRight present");
    let outer_p4 = streams4
        .iter()
        .position(|s| s.contains("(OuterSibling) Tj"))
        .expect("OuterSibling present");
    assert_eq!(nested_p4, 1, "nested columns should start on page 2");
    assert_eq!(
        outer_p4, nested_p4,
        "outer sibling (page {outer_p4}) must break with nested row (page {nested_p4})"
    );
    assert_jump_link_page(&pdf4, outer_p4, "nested leading HTML comment");

    // 5. `{#row .columns}` starting with skipped raw LaTeX (`\unrecognized`, fallback=Off) links to page 2.
    let mut blocks5 = vec![Block::Para(vec![link("#row", "Jump")])];
    blocks5.extend((0..24).map(|i| para(&format!("Lead{i}"))));
    blocks5.push(Block::div(
        Attr::new("row", vec!["columns".into()], vec![]),
        vec![
            Block::RawBlock(Box::new((Format::new("latex"), "\\unrecognized".into()))),
            column_div(
                &[("width", "1%")],
                vec![header(
                    2,
                    "latex-narrow-h",
                    "Left text that needs a lot of vertical room",
                )],
            ),
            column_div(&[("width", "99%")], vec![para("LatexWideRight")]),
        ],
    ));
    let mut ctx5 = Context::pure();
    let opts5 = EmbeddedPdfOptions {
        fallback: Some(PdfFallbackMode::Off),
        ..EmbeddedPdfOptions::default()
    };
    let pdf5 = write_embedded_pdf(&doc(&[], blocks5), &opts5, &mut ctx5).unwrap();
    check_structure(&pdf5);
    let streams5 = content_streams(&pdf5);
    let wide_p5 = streams5
        .iter()
        .position(|s| s.contains("(LatexWideRight) Tj"))
        .expect("LatexWideRight present");
    assert_eq!(
        wide_p5, 1,
        "columns after skipped LaTeX should start on page 2"
    );
    assert_jump_link_page(&pdf5, wide_p5, "leading skipped LaTeX");

    // 6. `{#row .columns}` starting with standalone raw LaTeX break (`\\`) links to page 2.
    let mut blocks6 = vec![Block::Para(vec![link("#row", "Jump")])];
    blocks6.extend((0..24).map(|i| para(&format!("Lead{i}"))));
    blocks6.push(Block::div(
        Attr::new("row", vec!["columns".into()], vec![]),
        vec![
            Block::RawBlock(Box::new((Format::new("latex"), "\\\\".into()))),
            column_div(
                &[("width", "1%")],
                vec![header(
                    2,
                    "latex-break-narrow-h",
                    "Left text that needs a lot of vertical room",
                )],
            ),
            column_div(&[("width", "99%")], vec![para("LatexBreakWideRight")]),
        ],
    ));
    let mut ctx6 = Context::pure();
    let pdf6 = write_embedded_pdf(
        &doc(&[], blocks6),
        &EmbeddedPdfOptions::default(),
        &mut ctx6,
    )
    .unwrap();
    check_structure(&pdf6);
    let streams6 = content_streams(&pdf6);
    let wide_p6 = streams6
        .iter()
        .position(|s| s.contains("(LatexBreakWideRight) Tj"))
        .expect("LatexBreakWideRight present");
    assert_eq!(
        wide_p6, 1,
        "columns after standalone LaTeX break should start on page 2"
    );
    assert_jump_link_page(&pdf6, wide_p6, "leading standalone LaTeX break");
}

//! Regression cases checked against <!-- fact:pandoc_version -->Pandoc 3.14<!-- /fact -->.

use weavon_ast::{
    Attr, Block, Caption, Cell, Citation, CitationMode, ColSpec, ColWidth, Format, Inline,
    MetaValue, Pandoc, Row, Table, TableBody, TableHead, Target,
};
use weavon_core::{Context, FormatSpec, Output, WrapOption, WriterOptions};

fn render(format: &str, doc: Pandoc, mut options: WriterOptions) -> String {
    let spec = FormatSpec::parse(format);
    options.extensions = spec.extensions().unwrap();
    let writer = crate::writer(&spec.name).unwrap();
    let Output::Text(text) = writer.write(&doc, &options, &mut Context::pure()).unwrap() else {
        unreachable!("the Markdown writer gives text");
    };
    if options.template.is_none() {
        crate::without_final_line(text).into_string()
    } else {
        text.into_string()
    }
}

fn render_with_logs(
    format: &str,
    doc: Pandoc,
    mut options: WriterOptions,
) -> (String, Vec<String>) {
    let spec = FormatSpec::parse(format);
    options.extensions = spec.extensions().unwrap();
    let writer = crate::writer(&spec.name).unwrap();
    let mut context = Context::pure();
    let Output::Text(text) = writer.write(&doc, &options, &mut context).unwrap() else {
        unreachable!("the Markdown writer gives text");
    };
    let out = if options.template.is_none() {
        crate::without_final_line(text).into_string()
    } else {
        text.into_string()
    };
    let logs = context
        .log()
        .iter()
        .map(|m| m.render().into_string())
        .collect();
    (out, logs)
}

fn document(blocks: Vec<Block>) -> Pandoc {
    Pandoc {
        blocks,
        ..Pandoc::default()
    }
}

fn write(format: &str, blocks: Vec<Block>) -> String {
    render(format, document(blocks), WriterOptions::default())
}

fn text(s: &str) -> Inline {
    Inline::Str(s.into())
}

fn para(s: &str) -> Block {
    Block::Para(vec![text(s)])
}

fn markdown_template() -> weavon_templates::Template {
    let source = weavon_data::default_template("markdown").unwrap();
    weavon_templates::Template::compile("markdown", source, 64, &mut |_| Err("no partials"))
        .unwrap()
}

fn plain_template() -> weavon_templates::Template {
    let source = weavon_data::default_template("plain").unwrap();
    weavon_templates::Template::compile("plain", source, 64, &mut |_| Err("no partials")).unwrap()
}

fn citation(id: &str) -> Inline {
    Inline::cite(
        vec![Citation {
            id: id.into(),
            prefix: vec![],
            suffix: vec![],
            mode: CitationMode::NormalCitation,
            note_num: 0,
            hash: 0,
        }],
        vec![text("fallback")],
    )
}

#[test]
fn wildcard_citations_in_metadata_and_body_use_a_bare_key() {
    let mut doc = document(vec![Block::Para(vec![citation("*")])]);
    doc.meta
        .0
        .insert("nocite".into(), MetaValue::MetaInlines(vec![citation("*")]));
    let mut options = WriterOptions::default();
    options.template = Some(markdown_template());
    assert_eq!(
        render("markdown", doc, options),
        "---\nnocite: \"[@*]\"\n---\n\n[@*]\n"
    );
}

#[test]
fn citation_keys_use_pandoc_brace_rules() {
    let cases = [
        ("", "{}"),
        ("*foo", "*foo"),
        ("**", "{**}"),
        ("a*b", "{a*b}"),
        ("foo:bar", "foo:bar"),
        ("foo:", "{foo:}"),
        (":foo", "{:foo}"),
        ("123", "123"),
        ("_", "_"),
        ("foo://bar/_baz", "foo://bar/_baz"),
        ("a//b", "a//b"),
        ("a--b", "{a--b}"),
        ("a!b", "{a!b}"),
        ("a b", "{a b}"),
        ("a ", "a "),
        ("a{b}", "{a{b}}"),
        ("éⅣ", "éⅣ"),
        ("a\u{0345}b", "{a\u{0345}b}"),
    ];
    for (id, key) in cases {
        assert_eq!(
            write("markdown", vec![Block::Para(vec![citation(id)])]),
            format!("[@{key}]"),
            "{id:?}"
        );
    }
}

#[test]
fn figure_and_caption_use_the_div_syntax() {
    let figure = Block::figure(
        Attr::new("f", vec!["k".into()], vec![("a".into(), "b".into())]),
        Caption {
            short: None,
            long: vec![Block::Plain(vec![text("cap")])],
        },
        vec![Block::Plain(vec![Inline::image(
            Attr::new("im", Vec::new(), Vec::new()),
            vec![text("cap")],
            Target::new("i.png", ""),
        )])],
    );
    let cases = [
        (
            "markdown-implicit_figures-raw_html",
            ":::: {#f .figure .k a=\"b\"}\n![cap](i.png){#im}\n\n::: caption\ncap\n:::\n::::",
        ),
        (
            "commonmark_x-implicit_figures-raw_html",
            ":::: {#f .figure .k a=\"b\"}\n![cap](i.png){#im}\n\n::: {.caption}\ncap\n:::\n::::",
        ),
        (
            "markdown-raw_html-fenced_divs",
            "<div id=\"f\" class=\"figure k\" data-a=\"b\">\n\n![cap](i.png){#im}\n\n<div class=\"caption\">\n\ncap\n\n</div>\n\n</div>",
        ),
        ("markdown_mmd-raw_html", "![cap](i.png)"),
        ("markdown_phpextra-raw_html", "![cap](i.png){#im}\n\ncap"),
    ];
    for (format, expected) in cases {
        assert_eq!(
            write(format, vec![figure.clone(), para("after")]),
            format!("{expected}\n\nafter"),
            "{format}"
        );
    }
    let bare = Block::figure(Attr::default(), Caption::default(), vec![para("body")]);
    assert_eq!(
        write("markdown-implicit_figures-raw_html", vec![bare]),
        "::: figure\nbody\n:::"
    );
}

#[test]
fn hard_line_breaks_collapse_and_need_no_marker() {
    let paragraph = Block::Para(vec![
        Inline::LineBreak,
        text("a"),
        Inline::LineBreak,
        Inline::LineBreak,
        text("b"),
        Inline::LineBreak,
    ]);
    for format in ["markdown+hard_line_breaks", "gfm+hard_line_breaks"] {
        assert_eq!(write(format, vec![paragraph.clone()]), "a\nb", "{format}");
    }
}

#[test]
fn simple_table_width_includes_final_spaces() {
    for (tail, dashes) in [
        (vec![], "-----"),
        (vec![Inline::Space], "------"),
        (vec![Inline::Space, Inline::Space], "-------"),
        (vec![Inline::SoftBreak], "------"),
    ] {
        let mut inlines = vec![text("abc")];
        inlines.extend(tail);
        let cell = Cell {
            content: vec![Block::Plain(inlines)],
            ..Cell::default()
        };
        let table = Table {
            col_specs: vec![Default::default()],
            bodies: vec![TableBody {
                body: vec![Row {
                    cells: vec![cell],
                    ..Row::default()
                }],
                ..TableBody::default()
            }],
            ..Table::default()
        };
        for format in ["markdown", "plain"] {
            assert_eq!(
                write(format, vec![Block::Table(Box::new(table.clone()))]),
                format!("  {dashes}\n  abc\n  {dashes}"),
                "{format}"
            );
        }
    }
}

#[test]
fn ascii_entities_apply_to_text() {
    let paragraph = Block::Para(vec![
        Inline::code(Attr::default(), "é".into()),
        Inline::Space,
        text("©™®∀…εΩℝ→· æé—“😀中｡⃗¨Åˇ≪≫"),
        Inline::Space,
        Inline::link(
            Attr::default(),
            vec![text("é")],
            Target::new("http://x/é", ""),
        ),
        Inline::Space,
        Inline::span(
            Attr::new("", Vec::new(), vec![("title".into(), "é".into())]),
            vec![text("x")],
        ),
    ]);
    let mut opts = WriterOptions::default();
    opts.prefer_ascii = true;
    opts.wrap_text = WrapOption::WrapNone;
    assert_eq!(
        render("markdown-smart", document(vec![paragraph]), opts),
        concat!(
            "`é` &COPY;&TRADE;&REG;&ForAll;&mldr;&epsi;&ohm;&Ropf;&rarr;",
            "&middot;&nbsp;&aelig;&eacute;&mdash;&ldquo;&#128512;&#20013;&#65377;&#8407;",
            "&die;&angst;&caron;&ll;&gg; [&eacute;](http://x/é) [x]{title=\"é\"}"
        )
    );
}

#[test]
fn underline_and_small_caps_follow_the_span_extensions() {
    let paragraph = Block::Para(vec![
        Inline::Underline(vec![text("u")]),
        Inline::Space,
        Inline::SmallCaps(vec![text("Sc")]),
    ]);
    for (format, expected) in [
        ("markdown", "[u]{.underline} [Sc]{.smallcaps}"),
        (
            "markdown-bracketed_spans-raw_html",
            "<span class=\"underline\">u</span> <span class=\"smallcaps\">Sc</span>",
        ),
        (
            "markdown-bracketed_spans-native_spans",
            "<u>u</u> <span class=\"smallcaps\">Sc</span>",
        ),
        ("markdown-bracketed_spans-native_spans-raw_html", "*u* SC"),
        ("markdown-native_spans-raw_html", "[u]{.underline} SC"),
        ("plain", "u SC"),
    ] {
        assert_eq!(write(format, vec![paragraph.clone()]), expected, "{format}");
    }
    let paragraph = vec![Block::Para(vec![
        text("a"),
        Inline::Underline(vec![Inline::Space, text("u"), Inline::Space]),
        text("b"),
    ])];
    assert_eq!(write("markdown", paragraph.clone()), "a [u]{.underline} b");
    assert_eq!(
        write("markdown-bracketed_spans", paragraph),
        "a<span class=\"underline\"> u </span>b"
    );
}

#[test]
fn mark_spans_use_delimiters_and_text_escapes_them() {
    let span = |id| {
        Inline::span(
            Attr::new(id, vec!["mark".into()], Vec::new()),
            vec![text("m")],
        )
    };
    assert_eq!(
        write(
            "markdown+mark",
            vec![
                Block::Para(vec![span(""), Inline::Space, text("==marked==")]),
                Block::Para(vec![span("i")]),
                Block::Para(vec![
                    text("a"),
                    Inline::span(
                        Attr::new("", vec!["mark".into()], Vec::new()),
                        vec![Inline::Space, text("m"), Inline::Space],
                    ),
                    text("b"),
                ]),
            ],
        ),
        "==m== \\==marked\\==\n\n[m]{#i .mark}\n\na== m ==b"
    );
}

#[test]
fn a_note_label_precedes_a_list_on_its_own_line() {
    let paragraphs = vec![
        Block::Para(vec![
            text("x"),
            Inline::Note(vec![Block::BulletList(vec![
                vec![Block::Plain(vec![text("i")])],
                vec![Block::Plain(vec![text("j")])],
            ])]),
        ]),
        Block::Para(vec![text("y"), Inline::Note(vec![para("text")])]),
    ];
    for format in [
        "plain",
        "commonmark",
        "markdown-footnotes",
        "markdown_strict",
    ] {
        assert_eq!(
            write(format, paragraphs.clone()),
            "x[1]\n\ny[2]\n\n[1]\n- i\n- j\n\n[2] text",
            "{format}"
        );
    }
}

#[test]
fn raw_blocks_keep_final_blank_lines() {
    for format in ["markdown", "markdown_strict"] {
        let blocks = vec![
            para("z"),
            Block::raw_block(Format::new("html"), "<i>\n\n".into()),
        ];
        assert_eq!(write(format, blocks.clone()), "z\n\n<i>\n\n", "{format}");
        let mut blocks = blocks;
        blocks.push(Block::raw_block(Format::new("tex"), "<drop>".into()));
        assert_eq!(
            write(format, blocks),
            if format == "markdown" {
                "z\n\n<i>\n\n\n<drop>"
            } else {
                "z\n\n<i>\n\n"
            }
        );
    }
}

#[test]
fn commonmark_passes_through_only_its_raw_markdown_formats() {
    let paragraph = Block::Para(vec![
        text("x"),
        Inline::raw_inline(Format::new("markdown_strict"), "_s_".into()),
        Inline::raw_inline(Format::new("markdown"), "_m_".into()),
        Inline::raw_inline(Format::new("gfm"), "_g_".into()),
        text("x"),
    ]);
    for (format, expected) in [
        ("markdown", "x_s__m_`_g_`{=gfm}x"),
        ("commonmark", "x_m__g_x"),
        ("gfm", "x_m__g_x"),
        ("commonmark_x", "x`_s_`{=markdown_strict}_m__g_x"),
    ] {
        assert_eq!(write(format, vec![paragraph.clone()]), expected, "{format}");
    }
}

#[test]
fn plain_smart_reverses_typographic_punctuation() {
    assert_eq!(
        write("plain+smart", vec![para("“q” ‘s’ a–b — c…")]),
        "\"q\" 's' a--b --- c..."
    );
}

#[test]
fn only_tex_math_dollars_escapes_text_dollars() {
    for (format, expected) in [
        ("gfm-tex_math_dollars", "$x$ a $5"),
        ("commonmark+tex_math_gfm", "$x$ a $5"),
        ("gfm-tex_math_gfm", "\\$x\\$ a \\$5"),
    ] {
        assert_eq!(write(format, vec![para("$x$ a $5")]), expected, "{format}");
    }
}

#[test]
fn four_space_rule_pads_the_bullet_marker() {
    let list = Block::BulletList(vec![vec![para("x"), para("y")]]);
    assert_eq!(
        write("markdown+four_space_rule", vec![list]),
        "-   x\n\n    y"
    );
}

#[test]
fn only_full_uris_with_known_schemes_become_autolinks() {
    for (url, label, expected) in [
        ("ftp://foo", "ftp://foo", "<ftp://foo>"),
        ("irc://host", "irc://host", "<irc://host>"),
        ("urn:isbn:1", "urn:isbn:1", "<urn:isbn:1>"),
        (
            "HTTPS://example.org",
            "HTTPS://example.org",
            "<HTTPS://example.org>",
        ),
        (
            "mailto:reader@example.org",
            "reader@example.org",
            "<reader@example.org>",
        ),
        (
            "M-x:doom/help",
            "M-x:doom/help",
            "[M-x:doom/help](M-x:doom/help)",
        ),
        (r"Example:\", r"Example:\", r"[Example:\\](Example:\)"),
        ("http:A B", "http:A B", "[http:A B](<http:A B>)"),
        (
            "https://a/%XX",
            "https://a/%XX",
            "[https://a/%XX](https://a/%XX)",
        ),
        (
            "https://a:port",
            "https://a:port",
            "[https://a:port](https://a:port)",
        ),
    ] {
        let link = Inline::link(Attr::default(), vec![text(label)], Target::new(url, ""));
        assert_eq!(
            write("markdown", vec![Block::Para(vec![link])]),
            expected,
            "{url}"
        );
    }
}

#[test]
fn citations_remove_only_the_final_top_level_refs_div() {
    let refs = Block::div(Attr::new("refs", vec![], vec![]), vec![para("refs")]);
    let inner = Block::div(Attr::new("parent", vec![], vec![]), vec![refs.clone()]);
    assert_eq!(write("markdown", vec![para("body"), refs.clone()]), "body");
    assert!(write("markdown", vec![refs.clone(), para("body")]).contains("#refs"));
    assert!(write("markdown", vec![inner]).contains("#refs"));
    assert!(write("markdown-citations", vec![refs]).contains("#refs"));
}

#[test]
fn images_omit_a_plain_label_equal_to_the_full_url() {
    let image = |url, label| {
        Block::Para(vec![Inline::image(
            Attr::new("", vec![], vec![("width".into(), "30".into())]),
            vec![text(label)],
            Target::new(url, "tip"),
        )])
    };
    assert_eq!(
        write(
            "markdown",
            vec![
                image("folder/a.jpg", "folder/a.jpg"),
                image("folder/a.jpg", "a.jpg")
            ]
        ),
        "![](folder/a.jpg \"tip\"){width=\"30\"}\n\n![a.jpg](folder/a.jpg \"tip\"){width=\"30\"}"
    );
}

#[test]
fn a_period_after_nine_digits_is_escaped_at_the_start_of_a_line() {
    assert_eq!(
        write(
            "markdown",
            vec![
                para("12345678.foo"),
                para("123456789.foo"),
                para("1234567890.foo"),
                Block::Para(vec![text("number"), Inline::Space, text("123456789.foo")])
            ]
        ),
        "12345678.foo\n\n123456789\\.foo\n\n1234567890.foo\n\nnumber 123456789.foo"
    );
}

fn table_cell(content: Vec<Block>) -> Cell {
    Cell {
        content,
        ..Cell::default()
    }
}

fn table_row(cells: Vec<Cell>) -> Row {
    Row {
        cells,
        ..Row::default()
    }
}

#[test]
fn table_forms_keep_headers_with_empty_text() {
    let empty_cell = table_cell(vec![Block::Plain(vec![text("")])]);
    let table = Table {
        col_specs: vec![ColSpec::default(); 2],
        head: TableHead {
            rows: vec![table_row(vec![empty_cell.clone(); 2])],
            ..TableHead::default()
        },
        bodies: vec![TableBody {
            body: vec![table_row(vec![empty_cell; 2]); 2],
            ..TableBody::default()
        }],
        ..Table::default()
    };
    let actual = write("markdown", vec![Block::Table(Box::new(table))]);
    assert_eq!(actual.lines().filter(|line| line.contains("--")).count(), 1);

    let table = Table {
        col_specs: vec![ColSpec {
            width: ColWidth::ColWidth(0.999),
            ..ColSpec::default()
        }],
        head: TableHead {
            rows: vec![table_row(vec![table_cell(vec![Block::Plain(vec![text(
                "header",
            )])])])],
            ..TableHead::default()
        },
        ..Table::default()
    };
    let actual = write("markdown", vec![Block::Table(Box::new(table.clone()))]);
    assert!(actual.starts_with('+'));
    assert!(actual.lines().last().unwrap().contains('='));

    let actual = write(
        "markdown-grid_tables",
        vec![Block::Table(Box::new(table.clone()))],
    );
    assert!(actual.trim_start().starts_with('|'));

    let mut table = table;
    table.bodies.push(TableBody {
        body: vec![table_row(vec![table_cell(vec![Block::Plain(vec![text(
            "body",
        )])])])],
        ..TableBody::default()
    });
    let actual = write("markdown", vec![Block::Table(Box::new(table))]);
    assert!(actual.trim_start().starts_with("---"), "{actual:?}");
    assert!(actual.lines().any(|line| line.trim() == "body"));
}

#[test]
fn grid_widths_share_unused_space_and_keep_indivisible_text() {
    let words = |word: &str, n| {
        let mut inlines = vec![text(word)];
        for _ in 1..n {
            inlines.extend([Inline::Space, text(word)]);
        }
        table_cell(vec![Block::Para(inlines)])
    };
    let format = "markdown-simple_tables-multiline_tables-pipe_tables";
    for (left, right, widths) in [
        (words("word", 18), words("x", 22), (34, 34)),
        (words("word", 6), words("x", 30), (31, 38)),
        (words(&"x".repeat(41), 1), words("word", 22), (43, 34)),
    ] {
        for spans in [false, true] {
            let mut left = left.clone();
            left.row_span = if spans { 2 } else { 1 };
            let mut rows = vec![table_row(vec![left, right.clone()])];
            if spans {
                rows.push(table_row(vec![table_cell(vec![para("second")])]));
            }
            let table = Table {
                col_specs: vec![ColSpec::default(); 2],
                bodies: vec![TableBody {
                    body: rows,
                    ..TableBody::default()
                }],
                ..Table::default()
            };
            let actual = write(format, vec![Block::Table(Box::new(table))]);
            let expected = format!("+{}+{}+", "-".repeat(widths.0), "-".repeat(widths.1));
            assert_eq!(actual.lines().next(), Some(expected.as_str()));
            if spans {
                assert!(actual.contains(&format!(
                    "|{}+{}+",
                    " ".repeat(widths.0),
                    "-".repeat(widths.1)
                )));
            }
        }
    }
}

#[test]
fn definition_terms_keep_trailing_space_and_empty_definitions_are_loose() {
    let code = |classes, value: &str| Inline::code(Attr::new("", classes, vec![]), value.into());
    let block = Block::DefinitionList(vec![
        (
            vec![
                Inline::span(Attr::default(), vec![code(vec![], "m")]),
                Inline::Space,
            ],
            vec![vec![]],
        ),
        (
            vec![text("+"), code(vec!["variable".into()], "number")],
            vec![vec![]],
        ),
    ]);
    assert_eq!(
        write("markdown", vec![block]),
        "`m` \n\n: \n\n\\+`number`{.variable}\n\n: "
    );
}

#[test]
fn escaped_markers_allow_wrapping() {
    assert_eq!(
        write(
            "markdown",
            vec![Block::Para(vec![
                Inline::Space,
                text("*"),
                Inline::Space,
                text("x")
            ])],
        ),
        r"\* x"
    );
    for (marker, escaped) in [("*", r"\*"), (">", r"\>")] {
        let mut options = WriterOptions::default();
        options.columns = 14;
        let blocks = vec![Block::Para(vec![
            text("abcdefghijkl"),
            Inline::Space,
            text(marker),
            Inline::Space,
            text("tail"),
            Inline::Space,
            text("words"),
        ])];
        assert_eq!(
            render("markdown", document(blocks), options),
            format!("abcdefghijkl\n{escaped} tail words")
        );
    }
}

#[test]
fn list_wrapping_keeps_an_ordered_marker_with_the_previous_word() {
    let blocks = vec![
        Block::BulletList(vec![vec![Block::Plain(vec![
            text("xxxxxxxxxxxxxxxxxxx"),
            Inline::Space,
            text("(28)"),
            Inline::Space,
            text("end"),
        ])]]),
        Block::Para(vec![text("C."), Inline::Space, text("Author")]),
    ];
    let mut options = WriterOptions::default();
    options.columns = 20;
    assert_eq!(
        render("markdown", document(blocks), options),
        "- xxxxxxxxxxxxxxxxxxx (28)\n  end\n\nC. Author"
    );
}

#[test]
fn image_and_figure_labels_keep_the_first_marker_and_repeat_the_note() {
    let note = |body| Inline::Note(vec![para(body)]);
    let image = |alt| Inline::image(Attr::default(), alt, Target::new("a.jpg", ""));
    let blocks = vec![
        Block::Para(vec![
            note("before"),
            Inline::Space,
            image(vec![text("label"), note("image")]),
        ]),
        Block::figure(
            Attr::default(),
            Caption {
                long: vec![Block::Para(vec![text("caption"), note("figure")])],
                ..Caption::default()
            },
            vec![Block::Plain(vec![image(vec![])])],
        ),
        Block::Para(vec![note("after")]),
    ];
    assert_eq!(
        write("markdown", blocks),
        concat!(
            "[^1] ![label[^2]](a.jpg)\n\n![caption[^4]](a.jpg)\n\n[^6]\n\n",
            "[^1]: before\n\n[^2]: image\n\n[^3]: image\n\n[^4]: figure\n\n[^5]: figure\n\n[^6]: after"
        )
    );
}

#[test]
fn image_label_note_repeats_have_depth_and_document_limits() {
    let image = |content| Inline::image(Attr::default(), content, Target::new("a.jpg", ""));
    let image_note = |body| image(vec![Inline::Note(vec![body])]);
    // <!-- fact:pandoc_version -->Pandoc 3.14<!-- /fact --> doubles the notes at each level of labels inside labels
    // (16 for 4 levels). The writer repeats a label up to 3 levels deep.
    for levels in [4, 40] {
        let labels = (0..levels).fold(vec![Inline::Note(vec![para("deep note")])], |inner, _| {
            vec![image(inner)]
        });
        let actual = write("markdown", vec![Block::Para(labels)]);
        assert_eq!(actual.matches(": deep note").count(), 8, "{levels} levels");
    }

    // A note is written after its label, so a label in a note is not inside
    // the outer label: 5 levels give the 32 copies of <!-- fact:pandoc_version -->Pandoc 3.14<!-- /fact -->.
    let nested = |levels| {
        (0..levels).fold(para("nested note"), |body, _| {
            Block::Para(vec![image_note(body)])
        })
    };
    let actual = write("markdown", vec![nested(5)]);
    assert_eq!(actual.matches(": nested note").count(), 32);
    // After 64 repeats in a document a label no longer repeats its notes.
    let actual = write("markdown", vec![nested(12)]);
    assert_eq!(actual.matches(": nested note").count(), 65);

    let labels = vec![Block::Para(vec![image_note(para("separate note"))]); 70];
    let actual = write("markdown", labels);
    assert_eq!(actual.matches(": separate note").count(), 70 + 64);
}

#[test]
fn quoted_yaml_wraps_at_the_requested_width() {
    let mut doc = document(vec![]);
    let value = MetaValue::MetaInlines(
        vec![
            text("Survey:"),
            Inline::Space,
            Inline::Quoted(weavon_ast::QuoteType::DoubleQuote, vec![text("quoted")]),
            Inline::Space,
            text(r"C:\Tools"),
            Inline::Space,
            Inline::span(
                Attr::new("", vec!["nocase".into()], vec![]),
                vec![text("CamelCase")],
            ),
            Inline::Space,
            text("a\u{a0}b"),
        ]
        .into_iter()
        .chain(
            "and several more words that wrap in the reference"
                .split(' ')
                .flat_map(|word| [Inline::Space, text(word)]),
        )
        .collect(),
    );
    doc.meta.0.insert(
        "references".into(),
        MetaValue::MetaList(vec![MetaValue::MetaMap(
            [
                ("id".into(), MetaValue::MetaString("x".into())),
                ("title".into(), value),
            ]
            .into_iter()
            .collect(),
        )]),
    );
    doc.meta.0.insert(
        "multiline".into(),
        MetaValue::MetaInlines(vec![text("one"), Inline::LineBreak, text("two")]),
    );
    let prefix = "---\nmultiline: |\n  one\\\n  two\nreferences:\n- id: x\n";
    let title = r#"  title: "Survey: \"quoted\" C:\\\\Tools"#;
    for (columns, wrap, tail) in [
        (
            72,
            WrapOption::WrapAuto,
            " [CamelCase]{.nocase} a\u{a0}b and\n    several more words that wrap in the reference",
        ),
        (
            45,
            WrapOption::WrapAuto,
            "\n    [CamelCase]{.nocase} a\u{a0}b and several more\n    words that wrap in the reference",
        ),
        (
            45,
            WrapOption::WrapNone,
            " [CamelCase]{.nocase} a\u{a0}b and several more words that wrap in the reference",
        ),
    ] {
        let mut options = WriterOptions::default();
        options.columns = columns;
        options.wrap_text = wrap;
        options.template = Some(markdown_template());
        assert_eq!(
            render("markdown", doc.clone(), options),
            format!("{prefix}{title}{tail}\"\n---\n\n"),
            "{columns}, {wrap:?}"
        );
    }
}

#[test]
#[ignore = "requires local Pandoc reference fixtures"]
fn wave8_fixture_replay() {
    let root = std::path::PathBuf::from(std::env::var_os("WEAVON_W8_REPLAY").unwrap());
    let writer = crate::writer("markdown").unwrap();
    let mut failures = Vec::new();
    for (list, total, standalone) in [("corpus-ids", 35, false), ("bib-ids", 32, true)] {
        let ids = std::fs::read_to_string(root.join(list)).unwrap();
        assert_eq!(ids.lines().count(), total);
        let mut passed = 0;
        for id in ids.lines() {
            let doc = weavon_ast::json::from_json(
                &std::fs::read_to_string(root.join(format!("{id}.json"))).unwrap(),
            )
            .unwrap();
            let mut options = WriterOptions::default();
            options.extensions = FormatSpec::parse("markdown").extensions().unwrap();
            if standalone {
                options.template = Some(markdown_template());
            }
            let mut context = Context::pure();
            let Output::Text(mut actual) = writer.write(&doc, &options, &mut context).unwrap()
            else {
                unreachable!("the Markdown writer gives text")
            };
            if !standalone && !actual.ends_with('\n') {
                actual.push('\n');
            }
            let expected = std::fs::read_to_string(root.join(format!("{id}.md"))).unwrap();
            if expected == actual && context.log().is_empty() {
                passed += 1;
            } else {
                failures.push(id.to_owned());
            }
        }
        println!("{list}: {passed}/{total}");
    }
    assert!(failures.is_empty(), "{failures:?}");
}

/// Autolinks in plain text, in strong text and in small caps:
/// `https://example.test/a`, the same URL with `%20` for a space,
/// `mailto:` without a class, and an e-mail address.
fn autolinks() -> Vec<Block> {
    let link = |class: &str, label: &str, url: &str| {
        let classes = if class.is_empty() {
            vec![]
        } else {
            vec![class.into()]
        };
        Inline::link(
            Attr::new("", classes, vec![]),
            vec![text(label)],
            Target::new(url, ""),
        )
    };
    vec![
        Block::Para(vec![
            link("uri", "https://example.test/a", "https://example.test/a"),
            Inline::Space,
            link(
                "uri",
                "https://example.test/a b",
                "https://example.test/a%20b",
            ),
            Inline::Space,
            link("", "mailto:x@y.z", "mailto:x@y.z"),
            Inline::Space,
            link("email", "x@y.z", "mailto:x@y.z"),
        ]),
        Block::Para(vec![
            Inline::Strong(vec![link(
                "uri",
                "https://example.test/a",
                "https://example.test/a",
            )]),
            Inline::Space,
            Inline::SmallCaps(vec![link(
                "uri",
                "https://example.test/b",
                "https://example.test/b",
            )]),
            Inline::Space,
            Inline::Strong(vec![link("uri", "HTTPS://EX.TEST/", "HTTPS://EX.TEST/")]),
        ]),
    ]
}

#[test]
fn autolinks_follow_case_conversion_and_the_markua_link_form() {
    // `pandoc -f native -t FORMAT [--reference-links]`.
    let markua = concat!(
        "[https:~/~/example.test/a](https://example.test/a){class: uri}\n",
        "[https:~/~/example.test/a b](https://example.test/a%20b){class: uri}\n",
        "[mailto:x@y.z](mailto:x@y.z) [x@y.z](mailto:x@y.z){class: email}\n\n",
        "**[https:~/~/example.test/a](https://example.test/a){class: uri}**\n",
        "[HTTPS:~/~/EXAMPLE.TEST/B](https://example.test/b){class: uri}\n",
        "**[HTTPS:~/~/EX.TEST/](HTTPS://EX.TEST/){class: uri}**",
    );
    let plain_first = "https://example.test/a https://example.test/a%20b mailto:x@y.z x@y.z\n\n";
    let cases = [
        ("markua", false, markua.to_owned()),
        (
            "markua",
            true,
            format!(
                "{markua}\n\n  [mailto:x@y.z]: mailto:x@y.z\n  [HTTPS:~/~/EXAMPLE.TEST/B]: https://example.test/b"
            ),
        ),
        (
            "plain+gutenberg",
            false,
            format!("{plain_first}HTTPS://EXAMPLE.TEST/A HTTPS://EXAMPLE.TEST/B HTTPS://EX.TEST/"),
        ),
        (
            "plain+gutenberg",
            true,
            format!(
                "{plain_first}HTTPS://EXAMPLE.TEST/A HTTPS://EXAMPLE.TEST/B HTTPS://EX.TEST/\n\n  [mailto:x@y.z]: mailto:x@y.z\n  [HTTPS://EXAMPLE.TEST/A]: https://example.test/a\n  [HTTPS://EXAMPLE.TEST/B]: https://example.test/b"
            ),
        ),
        (
            "plain",
            true,
            format!(
                "{plain_first}https://example.test/a HTTPS://EXAMPLE.TEST/B HTTPS://EX.TEST/\n\n  [mailto:x@y.z]: mailto:x@y.z\n  [HTTPS://EXAMPLE.TEST/B]: https://example.test/b"
            ),
        ),
    ];
    for (format, reference_links, expected) in cases {
        let mut options = WriterOptions::default();
        options.reference_links = reference_links;
        let actual = render(format, document(autolinks()), options);
        assert_eq!(actual, expected, "{format} {reference_links}");
    }
}

#[test]
fn markua_links_keep_the_inline_form_with_attributes() {
    // `pandoc -f native -t markua --reference-links`.
    let blocks = vec![Block::Para(vec![
        Inline::link(
            Attr::new(
                "i",
                vec!["c".into(), "d".into()],
                vec![("k".into(), "v".into())],
            ),
            vec![text("t1")],
            Target::new("https://u.test/", "ti"),
        ),
        Inline::Space,
        Inline::link(Attr::default(), vec![text("t2")], Target::new("u v", "")),
    ])];
    let mut options = WriterOptions::default();
    options.reference_links = true;
    assert_eq!(
        render("markua", document(blocks), options),
        concat!(
            "[t1](https://u.test/){id: i, class: c, class: d, title: \"ti\", k: v}\n[t2](u v)\n\n",
            "  [t1]: https://u.test/ \"ti\"\n  [t2]: <u v>"
        )
    );
}

#[test]
fn markua_scripts_use_their_delimiters() {
    // `pandoc -f native -t markua`.
    let s = |t: &str| text(t);
    let blocks = vec![Block::Para(vec![
        s("x"),
        Inline::Superscript(vec![s("1"), Inline::Space, s("2")]),
        Inline::Space,
        s("y"),
        Inline::Subscript(vec![s("1"), Inline::Space, s("2")]),
        Inline::Space,
        Inline::Superscript(vec![Inline::Emph(vec![s("e")]), Inline::Space, s("f")]),
        Inline::Space,
        Inline::Subscript(vec![s("c~d")]),
        Inline::Space,
        Inline::Superscript(vec![Inline::Space, s("p"), Inline::Space]),
        Inline::Space,
        Inline::Superscript(vec![Inline::Superscript(vec![s("n")])]),
        Inline::Space,
        Inline::Superscript(vec![s("3"), Inline::SoftBreak, s("4")]),
        Inline::Space,
        s("a//b"),
    ])];
    assert_eq!(
        write("markua", blocks),
        "x^1 2^ y~1 2~ ^*e* f^ ~c~d~ ^p^ ^^n^^ ^3 4^ a~/~/b"
    );
}

#[test]
fn citation_display_spans_start_on_separate_lines() {
    let span = |class: &str, value: &str| {
        Inline::span(Attr::new("", vec![class.into()], vec![]), vec![text(value)])
    };
    let blocks = vec![Block::Para(vec![
        span("csl-block", "Author"),
        span("csl-left-margin", "Year"),
        span("csl-right-inline", "Title"),
    ])];
    assert_eq!(
        write("markdown-citations", blocks),
        "[Author]{.csl-block}\n[Year]{.csl-left-margin}[Title]{.csl-right-inline}"
    );
}

#[test]
fn plain_empty_note_paragraph_keeps_separator() {
    let blocks = vec![Block::Para(vec![
        text("a"),
        Inline::Note(vec![Block::Para(vec![])]),
    ])];
    assert_eq!(write("plain", blocks), "a[1]\n\n[1] ");
}

#[test]
fn literate_code_and_quotes_use_distinct_prefixes() {
    let output = write(
        "markdown+lhs",
        vec![
            Block::code_block(
                Attr::new("", vec!["literate".into(), "haskell".into()], vec![]),
                "a\n\nb\n\n".into(),
            ),
            Block::BlockQuote(vec![para("quote")]),
        ],
    );
    assert_eq!(output.trim_end_matches('\n'), "> a\n>\n> b\n\n > quote");
}

#[test]
fn plain_and_markua_end_a_nonempty_division_with_a_blank_line() {
    for format in ["plain", "markua"] {
        let output = write(
            format,
            vec![
                Block::div(Attr::default(), vec![Block::Plain(vec![text("A")])]),
                Block::div(Attr::default(), vec![]),
                para("B"),
            ],
        );
        assert_eq!(output.trim_end_matches('\n'), "A\n\nB");
    }
}

#[test]
fn markua_renders_block_attributes_and_inline_markup() {
    use weavon_ast::{ListAttributes, ListNumberDelim, ListNumberStyle, MathType};
    let blocks = vec![
        Block::header(1, Attr::new("h", vec![], vec![]), vec![text("H")]),
        Block::HorizontalRule,
        Block::BulletList(vec![vec![Block::Plain(vec![text("A")])]]),
        Block::BulletList(vec![vec![Block::Plain(vec![text("B")])]]),
        Block::ordered_list(
            ListAttributes {
                start: 4,
                style: ListNumberStyle::LowerRoman,
                delim: ListNumberDelim::TwoParens,
            },
            vec![vec![Block::Plain(vec![text("C")]), para("D")]],
        ),
        Block::DefinitionList(vec![(
            vec![text("Term")],
            vec![vec![Block::Plain(vec![text("E")]), para("F")]],
        )]),
        Block::code_block(Attr::new("", vec!["rust".into()], vec![]), "x".into()),
        Block::Para(vec![
            Inline::Strikeout(vec![text("G")]),
            Inline::LineBreak,
            text("a*b [c] _ # ` <x> //"),
        ]),
        Block::Para(vec![
            Inline::Math(MathType::InlineMath, " y ".into()),
            Inline::Math(MathType::DisplayMath, "z".into()),
            Inline::image(
                Attr::default(),
                vec![text("alt")],
                Target::new("pic", "title"),
            ),
            Inline::Space,
            text("H"),
            Inline::Note(vec![
                para("note"),
                Block::code_block(Attr::default(), "q".into()),
            ]),
        ]),
    ];
    assert_eq!(
        write("markua", blocks).trim_end_matches('\n'),
        concat!(
            "{id: h}\n# H\n\n* * *\n\n* A\n\n* B\n\niv) C\n    D\n\n",
            "Term\n: E\n  F\n\n{class: rust}\n```\nx\n```\n\n",
            "~~G~~\na*b [c] _ # ` <x> ~/~/\n\n` y `$\n\n{format: latex}\n```\nz\n```\n\n",
            "{alt: \"alt\", title: \"title\"}\n![](pic)\nH[^1]\n\n[^1]: note\n\n    ```\n    q\n    ```",
        )
    );
}

#[test]
fn fragments_keep_block_line_endings_and_leave_references_unpadded() {
    let writer = crate::writer("markdown").unwrap();
    let mut options = WriterOptions::default();
    options.extensions = FormatSpec::parse("markdown").extensions().unwrap();
    options.reference_links = true;
    for (block, expected) in [
        (para("word"), "word\n"),
        (
            Block::Para(vec![Inline::link(
                Attr::default(),
                vec![text("name")],
                Target::new("u", ""),
            )]),
            "[name]\n\n  [name]: u",
        ),
    ] {
        let output = writer
            .write(&document(vec![block]), &options, &mut Context::pure())
            .unwrap();
        assert!(
            matches!(output, Output::Text(text) if text == expected),
            "{expected:?}"
        );
    }
}

#[test]
fn the_markdown_github_writer_does_not_report_alias_selection() {
    let writer = crate::writer("markdown_github").unwrap();
    let mut context = Context::pure();
    writer
        .write(
            &document(vec![para("word")]),
            &WriterOptions::default(),
            &mut context,
        )
        .unwrap();
    assert!(context.log().is_empty());
}

#[test]
fn discarded_nodes_are_logged_in_document_order() {
    use weavon_core::LogMessage;
    let table = Block::Table(Box::default());
    let inline = Inline::raw_inline(Format::new("latex"), "x".into());
    let blocks = vec![
        Block::Para(vec![inline]),
        table,
        Block::raw_block(Format::new("html"), "y".into()),
    ];
    let writer = crate::writer("plain").unwrap();
    let mut context = Context::pure();
    writer
        .write(&document(blocks), &WriterOptions::default(), &mut context)
        .unwrap();
    assert!(matches!(context.log(), [
        LogMessage::InlineNotRendered(inline),
        LogMessage::BlockNotRendered(table),
        LogMessage::BlockNotRendered(block),
    ] if inline == r#"RawInline (Format "latex") "x""#
        && table.starts_with("Table ")
        && block == r#"RawBlock (Format "html") "y""#));
}

#[test]
fn a_wide_markua_pipe_table_uses_fixed_separator_widths() {
    let col_specs = [0.6, 0.4]
        .map(|width| ColSpec {
            width: ColWidth::ColWidth(width),
            ..ColSpec::default()
        })
        .to_vec();
    let cells = ["first wide", "second wide"]
        .map(|word| Cell {
            content: vec![Block::Plain(vec![text(word)])],
            ..Cell::default()
        })
        .to_vec();
    let blocks = vec![Block::Table(Box::new(Table {
        col_specs,
        head: TableHead {
            rows: vec![Row {
                cells,
                ..Row::default()
            }],
            ..TableHead::default()
        },
        ..Table::default()
    }))];
    let mut options = WriterOptions::default();
    options.columns = 12;
    assert_eq!(
        render("markua", document(blocks), options),
        "| first wide | second wide |\n|----|----|"
    );
}

#[test]
fn preserved_soft_break_escapes_heading_openers_like_pandoc_314() {
    let para_heading = vec![Block::Para(vec![
        text("intro"),
        Inline::SoftBreak,
        text("# Heading"),
    ])];
    let mut preserve = WriterOptions::default();
    preserve.wrap_text = WrapOption::WrapPreserve;
    assert_eq!(
        render(
            "markdown-blank_before_header",
            document(para_heading.clone()),
            preserve.clone(),
        ),
        "intro\n\\# Heading"
    );
    assert_eq!(
        render("markdown", document(para_heading.clone()), preserve.clone()),
        "intro\n\\# Heading"
    );
    assert_eq!(
        render(
            "markdown",
            document(para_heading.clone()),
            WriterOptions::default(),
        ),
        "intro \\# Heading"
    );
    assert_eq!(
        render(
            "markdown",
            document(vec![Block::Para(vec![
                text("intro"),
                Inline::SoftBreak,
                text("#Heading"),
            ])]),
            preserve.clone(),
        ),
        "intro\n#Heading"
    );
    assert_eq!(
        render(
            "markdown-space_in_atx_header",
            document(vec![Block::Para(vec![
                text("intro"),
                Inline::SoftBreak,
                text("#Heading"),
            ])]),
            preserve.clone(),
        ),
        "intro\n\\#Heading"
    );
    assert_eq!(
        render(
            "markdown",
            document(vec![Block::Para(vec![
                text("intro"),
                Inline::SoftBreak,
                text("-"),
                Inline::Space,
                text("item"),
            ])]),
            preserve,
        ),
        "intro\n- item"
    );
}

#[test]
fn markua_writer_matches_pandoc_314_rules() {
    // Aside and blurb divs (blurb takes precedence over aside).
    assert_eq!(
        write(
            "markua",
            vec![
                Block::div(
                    Attr::new("i", vec!["aside".into()], vec![]),
                    vec![para("a"), para("b")],
                ),
                Block::div(
                    Attr::new("", vec!["aside".into(), "blurb".into()], vec![]),
                    vec![para("c")],
                ),
            ]
        ),
        "A> a\nA>\nA> b\n\nB> c"
    );
    // Double-dash escaping and line-start ordered marker dropping.
    assert_eq!(
        write(
            "markua",
            vec![
                para("a--b --- //"),
                Block::Para(vec![text("1."), Inline::Space, text("kept")]),
            ]
        ),
        "a~-~-b ~-~-- ~/~/\n\nkept"
    );
    // Spans, inline code attributes, and quoted title/alt/caption keys.
    assert_eq!(
        write(
            "markua",
            vec![
                Block::Para(vec![
                    Inline::span(Attr::new("s1", vec!["c".into()], vec![]), vec![text("sp")]),
                    Inline::Space,
                    Inline::code(
                        Attr::new("c1", vec!["py".into()], vec![("title".into(), "ti".into())]),
                        "x".into(),
                    ),
                ]),
                Block::code_block(
                    Attr::new(
                        "",
                        vec!["py".into()],
                        vec![("caption".into(), "cap".into())]
                    ),
                    "code".into(),
                ),
            ]
        ),
        "`sp`{id: s1, class: c} `x`{id: c1, class: py, title: \"ti\"}\n\n{class: py, caption: \"cap\"}\n```\ncode\n```"
    );
    // Display math uses 3 backticks; inline math before digits needs no HTML comment.
    assert_eq!(
        write(
            "markua",
            vec![Block::Para(vec![
                Inline::Math(weavon_ast::MathType::InlineMath, "x".into()),
                text("5"),
                Inline::Math(weavon_ast::MathType::DisplayMath, "```\na\n```".into()),
            ])]
        ),
        "`x`$5\n\n{format: latex}\n```\n```\na\n```\n```"
    );
    // Setext headers, empty setext header, and TOC bullets.
    let mut setext = WriterOptions::default();
    setext.setext_headers = true;
    assert_eq!(
        render(
            "markua",
            document(vec![
                Block::header(1, Attr::new("h1", vec![], vec![]), vec![text("Hi")]),
                Block::header(1, Attr::new("h2", vec![], vec![]), vec![]),
            ]),
            setext,
        ),
        "Hi{id: h1}\n==\n\n{id: h2}"
    );
    // Image reference links and figure with blurb class.
    let mut reflinks = WriterOptions::default();
    reflinks.reference_links = true;
    assert_eq!(
        render(
            "markua",
            document(vec![Block::Plain(vec![Inline::image(
                Attr::default(),
                vec![],
                Target::new("f.png", ""),
            )])]),
            reflinks,
        ),
        "![](f.png)\n\n  [1]: f.png"
    );
    assert_eq!(
        write(
            "markua",
            vec![Block::figure(
                Attr::new("", vec!["blurb".into()], vec![]),
                Caption {
                    short: None,
                    long: vec![Block::Plain(vec![text("cap")])],
                },
                vec![para("body")],
            )]
        ),
        "B> body\nB>\nB> cap"
    );
}

#[test]
fn delimited_edge_peeling_headings_code_blocks_and_notes_match_pandoc_314() {
    // Line breaks and multi-spaces peeled outside delimiters.
    assert_eq!(
        write(
            "markdown",
            vec![Block::Para(vec![
                text("p"),
                Inline::Strong(vec![text("a"), Inline::LineBreak]),
                text("q"),
            ])]
        ),
        "p**a\\**\nq"
    );
    assert_eq!(
        write(
            "markdown",
            vec![Block::Para(vec![
                text("p"),
                Inline::Superscript(vec![Inline::LineBreak]),
                text("q"),
            ])]
        ),
        "p^\\^\nq"
    );
    assert_eq!(
        write(
            "markdown",
            vec![Block::DefinitionList(vec![(
                vec![Inline::Strong(vec![Inline::Space, Inline::SoftBreak])],
                vec![vec![]],
            )])]
        ),
        "  ****\n\n: "
    );
    // Heading spaces, LineBreak hoisting, level 0, and mmd_header_identifiers.
    assert_eq!(
        write(
            "markdown",
            vec![
                Block::header(1, Attr::default(), vec![Inline::Emph(vec![Inline::Space])]),
                Block::header(
                    3,
                    Attr::default(),
                    vec![Inline::Underline(vec![Inline::LineBreak])],
                ),
                Block::header(0, Attr::default(), vec![text("hi")]),
            ]
        ),
        "#  **\n\n###  []{.underline}\n\n hi"
    );
    assert_eq!(
        write(
            "markdown+mmd_header_identifiers",
            vec![
                Block::header(
                    5,
                    Attr::new("", vec![], vec![("alt".into(), "x".into())]),
                    vec![],
                ),
                Block::header(
                    5,
                    Attr::new("myid", vec!["c".into()], vec![]),
                    vec![text("hi")],
                ),
            ]
        ),
        "#####  []\n\n##### hi [myid]"
    );
    let mut pre = WriterOptions::default();
    pre.identifier_prefix = "p-".into();
    assert_eq!(
        render(
            "markdown_mmd",
            document(vec![Block::header(
                1,
                Attr::new("myid", vec![], vec![]),
                vec![text("Hi")],
            )]),
            pre,
        ),
        "# Hi [myid]"
    );
    assert_eq!(
        write(
            "commonmark",
            vec![Block::header(
                1,
                Attr::default(),
                vec![Inline::Strong(vec![Inline::LineBreak])],
            )]
        ),
        "**\\**\n====="
    );
    // Fenced code block preserves newlines; indented code block trims empty/trailing newlines.
    assert_eq!(
        write(
            "markdown",
            vec![
                Block::code_block(Attr::new("", vec!["py".into()], vec![]), "\n".into()),
                Block::code_block(Attr::default(), "\n\n".into()),
            ]
        ),
        "``` py\n\n```"
    );
    // Note marker padding and continuation indent follow tab_stop.
    let mut tab8 = WriterOptions::default();
    tab8.tab_stop = 8;
    assert_eq!(
        render(
            "markdown",
            document(vec![Block::Para(vec![
                text("a"),
                Inline::Note(vec![para("x"), para("y")]),
            ])]),
            tab8,
        ),
        "a[^1]\n\n[^1]:   x\n\n        y"
    );
    // Subscript under --ascii skips Unicode subscript mapping as Pandoc does.
    let mut ascii = WriterOptions::default();
    ascii.prefer_ascii = true;
    assert_eq!(
        render(
            "plain",
            document(vec![Block::Para(vec![Inline::Subscript(vec![text("2")])])]),
            ascii,
        ),
        "²"
    );
}

#[test]
fn html_links_tag_wrapping_and_yaml_metadata_match_pandoc_314() {
    use weavon_ast::{MathType, Meta};
    // HTML link fallback uses the HTML writer for inner content and forwards logs.
    let link_doc = document(vec![Block::Para(vec![Inline::link(
        Attr::new("myid", vec!["cls".into()], vec![("k".into(), "v".into())]),
        vec![Inline::Emph(vec![text("hi")])],
        Target::new("https://example.com", "tit"),
    )])]);
    assert_eq!(
        render("gfm", link_doc, WriterOptions::default()),
        "<a href=\"https://example.com\" id=\"myid\" class=\"cls\" data-k=\"v\"\ntitle=\"tit\"><em>hi</em></a>"
    );
    let mut pre = WriterOptions::default();
    pre.identifier_prefix = "pre-".into();
    assert_eq!(
        render(
            "gfm",
            document(vec![Block::Para(vec![Inline::link(
                Attr::new("myid", vec![], vec![]),
                vec![text("hi")],
                Target::new("https://example.com", ""),
            )])]),
            pre,
        ),
        "<a href=\"https://example.com\" id=\"pre-myid\">hi</a>"
    );
    // Warnings from HTML link fallback are forwarded; markdown_strict emits twice.
    let math_link = document(vec![Block::Para(vec![Inline::link(
        Attr::new("myid", vec![], vec![]),
        vec![Inline::Math(MathType::InlineMath, "\\badcmd{".into())],
        Target::new("https://example.com", ""),
    )])]);
    let (_, gfm_logs) = render_with_logs("gfm", math_link.clone(), WriterOptions::default());
    assert_eq!(gfm_logs.len(), 1);
    let (_, strict_logs) = render_with_logs("markdown_strict", math_link, WriterOptions::default());
    assert_eq!(strict_logs.len(), 2);

    // HTML div and span tags keep `<tag first-attr` together and wrap between later attributes.
    let mut col15 = WriterOptions::default();
    col15.columns = 15;
    let div_doc = document(vec![Block::div(
        Attr::new(
            "myid",
            vec!["c1".into(), "c2".into()],
            vec![
                ("align".into(), "left".into()),
                ("foo:bar".into(), "1".into()),
            ],
        ),
        vec![para("hi")],
    )]);
    assert_eq!(
        render("gfm", div_doc.clone(), col15.clone()),
        "<div id=\"myid\"\nclass=\"c1 c2\"\ndata-align=\"left\"\nfoo:bar=\"1\">\n\nhi\n\n</div>"
    );
    assert_eq!(
        render("markdown_mmd", div_doc, col15),
        "<div id=\"myid\"\nclass=\"c1 c2\"\nmarkdown=\"1\"\ndata-align=\"left\"\nfoo:bar=\"1\">\n\nhi\n\n</div>"
    );
    let span_doc = document(vec![Block::Para(vec![
        text(&"x".repeat(50)),
        Inline::Space,
        Inline::span(
            Attr::new(
                "myid",
                vec!["c1".into(), "c2".into()],
                vec![("k".into(), "v".into())],
            ),
            vec![text("hi")],
        ),
    ])]);
    assert_eq!(
        render("gfm", span_doc, WriterOptions::default()),
        format!(
            "{} <span id=\"myid\"\nclass=\"c1 c2\" data-k=\"v\">hi</span>",
            "x".repeat(50)
        )
    );

    // YAML metadata empty maps, empty list items, and scalar quoting.
    let mut meta = Meta::default();
    meta.0
        .insert("empty_map".into(), MetaValue::MetaMap(Default::default()));
    meta.0.insert(
        "list".into(),
        MetaValue::MetaList(vec![
            MetaValue::MetaString("".into()),
            MetaValue::MetaList(vec![]),
            MetaValue::MetaMap(Default::default()),
            MetaValue::MetaString("x".into()),
        ]),
    );
    meta.0.insert(
        "lead_dash".into(),
        MetaValue::MetaInlines(vec![Inline::Space, text("-")]),
    );
    meta.0.insert(
        "lead_dash_sp".into(),
        MetaValue::MetaInlines(vec![Inline::Space, text("-"), Inline::Space]),
    );
    meta.0.insert(
        "split_true".into(),
        MetaValue::MetaInlines(vec![text("t"), text("rue")]),
    );
    meta.0.insert(
        "trail_num".into(),
        MetaValue::MetaInlines(vec![text("1.0"), Inline::Space]),
    );
    meta.0
        .insert("bare_num".into(), MetaValue::MetaInlines(vec![text("1.0")]));
    let mut standalone = WriterOptions::default();
    let tpl_src = weavon_data::default_template("markdown").unwrap_or_else(|| unreachable!());
    let tpl = weavon_templates::Template::compile("markdown", tpl_src, 64, &mut |_| Err("no"))
        .unwrap_or_else(|_| unreachable!());
    standalone.template = Some(tpl);
    let yaml_out = render(
        "markdown",
        Pandoc {
            meta,
            blocks: vec![para("b")],
        },
        standalone.clone(),
    );
    assert_eq!(
        yaml_out,
        concat!(
            "---\n",
            "bare_num: \"1.0\"\n",
            "empty_map: {}\n",
            "lead_dash: \" -\"\n",
            "lead_dash_sp:  -\n",
            "list:\n",
            "- \n",
            "- \n",
            "- \n",
            "- x\n",
            "split_true: true\n",
            "trail_num: 1.0\n",
            "---\n\nb\n"
        )
    );

    // Title blocks ignore list values for title and date.
    let mut title_meta = Meta::default();
    title_meta.0.insert(
        "title".into(),
        MetaValue::MetaList(vec![MetaValue::MetaString("T1".into())]),
    );
    title_meta.0.insert(
        "author".into(),
        MetaValue::MetaList(vec![
            MetaValue::MetaString("A1".into()),
            MetaValue::MetaString("A2".into()),
        ]),
    );
    title_meta.0.insert(
        "date".into(),
        MetaValue::MetaList(vec![MetaValue::MetaString("D1".into())]),
    );
    let title_doc = Pandoc {
        meta: title_meta,
        blocks: vec![para("b")],
    };
    assert_eq!(
        render(
            "markdown-yaml_metadata_block",
            title_doc.clone(),
            standalone.clone()
        ),
        "% \n% A1\n  A2\n% \n\nb\n"
    );
    let mut mj_meta = Meta::default();
    mj_meta
        .0
        .insert("meta-json".into(), MetaValue::MetaString("custom".into()));
    mj_meta
        .0
        .insert("a".into(), MetaValue::MetaString("1".into()));
    assert_eq!(
        render(
            "markdown",
            Pandoc {
                meta: mj_meta,
                blocks: vec![],
            },
            standalone
        ),
        "---\na: 1\nmeta-json: custom\n---\n\n"
    );
    let mut plain_s = WriterOptions::default();
    let ptpl_src = weavon_data::default_template("plain").unwrap_or_else(|| unreachable!());
    let ptpl = weavon_templates::Template::compile("plain", ptpl_src, 64, &mut |_| Err("no"))
        .unwrap_or_else(|_| unreachable!());
    plain_s.template = Some(ptpl);
    assert_eq!(render("plain", title_doc, plain_s), "A1; A2\n\n\nb\n");
}

#[test]
fn tables_lists_wrapping_notes_plain_and_markua_match_pandoc_314() {
    use weavon_ast::{Alignment, ListAttributes, ListNumberDelim, ListNumberStyle, MathType};
    use weavon_core::ReferenceLocation;

    let cell = |blocks: Vec<Block>| Cell {
        content: blocks,
        ..Cell::default()
    };
    let make_table = |aligns: Vec<Alignment>,
                      head_rows: Vec<Vec<Vec<Block>>>,
                      body_rows: Vec<Vec<Vec<Block>>>,
                      caption: Vec<Block>| {
        let col_specs = aligns
            .into_iter()
            .map(|align| ColSpec {
                align,
                width: ColWidth::ColWidthDefault,
            })
            .collect();
        let to_rows = |rows: Vec<Vec<Vec<Block>>>| {
            rows.into_iter()
                .map(|r| Row {
                    cells: r.into_iter().map(&cell).collect(),
                    ..Row::default()
                })
                .collect()
        };
        let bodies = if body_rows.is_empty() {
            Vec::new()
        } else {
            vec![TableBody {
                body: to_rows(body_rows),
                ..TableBody::default()
            }]
        };
        Block::Table(Box::new(Table {
            col_specs,
            caption: Caption {
                short: None,
                long: caption,
            },
            head: TableHead {
                rows: to_rows(head_rows),
                ..TableHead::default()
            },
            bodies,
            ..Table::default()
        }))
    };

    // Empty grid table, all-empty grid head kept, all-empty simple head/rows dropped.
    assert_eq!(
        write(
            "markdown-simple_tables-multiline_tables-pipe_tables+grid_tables",
            vec![make_table(
                vec![Alignment::AlignDefault],
                vec![],
                vec![],
                vec![Block::Plain(vec![text("cap")])],
            )]
        ),
        ": cap"
    );
    assert_eq!(
        write(
            "markdown",
            vec![make_table(
                vec![Alignment::AlignDefault, Alignment::AlignDefault],
                vec![vec![vec![], vec![]]],
                vec![vec![vec![para("a"), para("b")], vec![para("c")]]],
                vec![],
            )]
        ),
        "+---+---+\n|   |   |\n+===+===+\n| a | c |\n|   |   |\n| b |   |\n+---+---+"
    );
    assert_eq!(
        write(
            "markdown",
            vec![make_table(
                vec![Alignment::AlignDefault],
                vec![vec![vec![]]],
                vec![vec![vec![Block::Plain(vec![text("a")])]]],
                vec![],
            )]
        ),
        "  ---\n  a\n  ---"
    );
    assert_eq!(
        write(
            "markdown",
            vec![make_table(
                vec![Alignment::AlignDefault],
                vec![vec![vec![Block::Plain(vec![text("h")])]]],
                vec![vec![vec![]], vec![vec![Block::Plain(vec![text("a")])]]],
                vec![],
            )]
        ),
        "  h\n  ---\n  a"
    );

    // Tables inside list items: only headed simple tables break onto the next line.
    assert_eq!(
        write(
            "markdown",
            vec![Block::BulletList(vec![vec![make_table(
                vec![Alignment::AlignDefault],
                vec![],
                vec![vec![vec![Block::Plain(vec![text("a")])]]],
                vec![],
            )]])]
        ),
        "- ---\n    a\n    ---"
    );
    assert_eq!(
        write(
            "markdown",
            vec![Block::BulletList(vec![vec![make_table(
                vec![Alignment::AlignDefault],
                vec![vec![vec![Block::Plain(vec![text("h")])]]],
                vec![vec![vec![Block::Plain(vec![text("a")])]]],
                vec![],
            )]])]
        ),
        "- \n    h\n    ---\n    a"
    );

    // Pipe tables preserve multiline cells under --wrap=preserve and keep space padding.
    let mut preserve = WriterOptions::default();
    preserve.wrap_text = WrapOption::WrapPreserve;
    assert_eq!(
        render(
            "gfm",
            document(vec![make_table(
                vec![Alignment::AlignDefault, Alignment::AlignRight],
                vec![vec![
                    vec![Block::Plain(vec![text("h1")])],
                    vec![Block::Plain(vec![text("h2")])],
                ]],
                vec![vec![
                    vec![Block::Plain(vec![text("a"), Inline::SoftBreak, text("b"),])],
                    vec![Block::Plain(vec![text("c")])],
                ]],
                vec![],
            )]),
            preserve,
        ),
        "| h1  |  h2 |\n|-----|----:|\n| a   \n b    |   c |"
    );

    // Definition lists (fallback, plain, raw block tight), nested tight lists, ordered code block.
    assert_eq!(
        write(
            "gfm",
            vec![Block::DefinitionList(vec![(
                vec![text("t"), Inline::Space],
                vec![vec![para("d")]],
            )])]
        ),
        "t  \nd"
    );
    assert_eq!(
        write(
            "plain",
            vec![Block::DefinitionList(vec![(
                vec![text("term")],
                vec![vec![para("def1")], vec![para("def2")]],
            )])]
        ),
        "term\n\n  def1\n\n  def2"
    );
    assert_eq!(
        write(
            "markdown",
            vec![Block::DefinitionList(vec![(
                vec![text("t")],
                vec![vec![
                    Block::raw_block(Format::new("html"), "<i>".into()),
                    para("a"),
                ]],
            )])]
        ),
        "t\n\n: <i>\n  a"
    );
    assert_eq!(
        write(
            "markdown",
            vec![Block::BulletList(vec![vec![
                Block::Plain(vec![text("a")]),
                Block::BulletList(vec![vec![Block::Plain(vec![text("b")])]]),
            ]])]
        ),
        "- a\n  - b"
    );
    assert_eq!(
        write(
            "markdown+four_space_rule",
            vec![Block::ordered_list(
                ListAttributes {
                    start: 1,
                    style: ListNumberStyle::Decimal,
                    delim: ListNumberDelim::Period,
                },
                vec![vec![Block::code_block(Attr::default(), "x".into())]],
            )]
        ),
        "1.     x"
    );

    // hard_line_breaks disables wrapping in non-plain formats and HTML fallbacks.
    let mut col20 = WriterOptions::default();
    col20.columns = 20;
    assert_eq!(
        render(
            "markdown+hard_line_breaks",
            document(vec![Block::Para(vec![
                text("alpha"),
                Inline::Space,
                text("beta"),
                Inline::Space,
                text("gamma"),
                Inline::Space,
                text("delta"),
            ])]),
            col20.clone(),
        ),
        "alpha beta gamma delta"
    );
    assert_eq!(
        render(
            "gfm+hard_line_breaks",
            document(vec![Block::Para(vec![Inline::link(
                Attr::new("id", vec!["cls".into()], vec![("k".into(), "v".into())]),
                vec![text("alpha"), Inline::Space, text("beta")],
                Target::new("https://example.com", ""),
            )])]),
            col20,
        ),
        "<a href=\"https://example.com\" id=\"id\" class=\"cls\" data-k=\"v\">alpha beta</a>"
    );

    // ReferenceLocation::EndOfSection keeps block_spacing between blocks.
    let mut refloc_sec = WriterOptions::default();
    refloc_sec.reference_location = ReferenceLocation::EndOfSection;
    assert_eq!(
        render(
            "markdown_strict",
            document(vec![
                Block::Plain(vec![text("a")]),
                Block::Plain(vec![text("b")]),
                Block::header(1, Attr::new("h", vec![], vec![]), vec![text("H")]),
                Block::Plain(vec![text("c")]),
            ]),
            refloc_sec,
        ),
        "a\n\nb\n\n# H\n\nc"
    );

    // Escaping (@ex), AuthorInText suffix spaces, plain+gutenberg math, plain extensions.
    assert_eq!(
        write(
            "markdown",
            vec![Block::Para(vec![
                text("(@ex)"),
                Inline::Space,
                text("text"),
            ])]
        ),
        "\\(@ex\\) text"
    );
    assert_eq!(
        write(
            "markdown",
            vec![Block::Para(vec![Inline::cite(
                vec![Citation {
                    id: "foo".into(),
                    prefix: vec![],
                    suffix: vec![Inline::Space, text("p. 1")],
                    mode: CitationMode::AuthorInText,
                    note_num: 0,
                    hash: 0,
                }],
                vec![],
            )])]
        ),
        "@foo [ p. 1]"
    );
    assert_eq!(
        write(
            "plain+gutenberg",
            vec![Block::Para(vec![Inline::Math(
                MathType::InlineMath,
                "x + y".into()
            )])]
        ),
        "x\u{2005}+\u{2005}y"
    );
    let (plain_ext_out, plain_ext_logs) = render_with_logs(
        "plain+footnotes+backtick_code_blocks+raw_attribute+literate_haskell",
        document(vec![
            Block::header(1, Attr::default(), vec![text("H")]),
            Block::code_block(Attr::new("", vec!["py".into()], vec![]), "x".into()),
            Block::raw_block(Format::new("html"), "<i>".into()),
            Block::Para(vec![text("a"), Inline::Note(vec![para("n")])]),
        ]),
        WriterOptions::default(),
    );
    assert_eq!(
        plain_ext_out,
        "H\n\n``` py\nx\n```\n\n```{=html}\n<i>\n```\na[^1]\n\n[^1]: n"
    );
    assert_eq!(plain_ext_logs.len(), 1);

    // Non-footnote note padding, reference links (empty URL, non-text reuse, fragment --toc).
    let mut tab8 = WriterOptions::default();
    tab8.tab_stop = 8;
    assert_eq!(
        render(
            "markdown_strict",
            document(vec![Block::Para(vec![
                text("a"),
                Inline::Note(vec![para("x"), para("y")]),
            ])]),
            tab8,
        ),
        "a[1]\n\n[1]   x\n\ny"
    );
    let mut reflinks = WriterOptions::default();
    reflinks.reference_links = true;
    assert_eq!(
        render(
            "markdown",
            document(vec![Block::Para(vec![Inline::link(
                Attr::default(),
                vec![text("a")],
                Target::new("", "tit"),
            )])]),
            reflinks.clone(),
        ),
        "[a]\n\n  [a]:  \"tit\""
    );
    assert_eq!(
        render(
            "markdown-shortcut_reference_links",
            document(vec![Block::Para(vec![
                Inline::link(
                    Attr::default(),
                    vec![text("a")],
                    Target::new("https://x.test", ""),
                ),
                Inline::Space,
                Inline::link(
                    Attr::default(),
                    vec![text("b")],
                    Target::new("https://x.test", ""),
                ),
            ])]),
            reflinks.clone(),
        ),
        "[a][] [b][a]\n\n  [a]: https://x.test"
    );
    let mut toc_ref = reflinks;
    toc_ref.table_of_contents = true;
    assert_eq!(
        render(
            "markdown",
            document(vec![Block::header(
                1,
                Attr::new("h", vec![], vec![]),
                vec![Inline::link(
                    Attr::default(),
                    vec![text("L")],
                    Target::new("https://a.test", ""),
                )],
            )]),
            toc_ref,
        ),
        "# [L][1] {#h}\n\n  [L]: #h {#toc-h}\n  [1]: https://a.test"
    );

    // Wikilink image, plain alt==url image, Markua figure/span, alerts, div fallback & raw html.
    assert_eq!(
        write(
            "markdown+wikilinks_title_after_pipe",
            vec![Block::Para(vec![Inline::image(
                Attr::new("", vec!["wikilink".into()], vec![]),
                vec![text("cap")],
                Target::new("img.png", ""),
            )])]
        ),
        "![[img.png|cap]]"
    );
    assert_eq!(
        write(
            "plain",
            vec![Block::Para(vec![Inline::image(
                Attr::default(),
                vec![text("a.png")],
                Target::new("a.png", ""),
            )])]
        ),
        "[]"
    );
    assert_eq!(
        write(
            "markua",
            vec![Block::figure(
                Attr::default(),
                Caption {
                    short: None,
                    long: vec![Block::Plain(vec![text("cap")])],
                },
                vec![para("body")],
            )]
        ),
        "body\n\ncap"
    );
    assert_eq!(
        write(
            "markua",
            vec![Block::Para(vec![
                text("a"),
                Inline::span(
                    Attr::new("", vec!["csl-block".into()], vec![]),
                    vec![text("b")],
                ),
            ])]
        ),
        "a\n`b`{class: csl-block}"
    );
    let alert_div = Block::div(
        Attr::new("", vec!["note".into()], vec![]),
        vec![
            Block::div(
                Attr::new("", vec!["title".into()], vec![]),
                vec![para("Note")],
            ),
            para("hi"),
        ],
    );
    assert_eq!(
        write("markdown_mmd+alerts", vec![alert_div.clone()]),
        "> [!NOTE]\n> hi"
    );
    assert_eq!(
        write(
            "markdown+alerts",
            vec![Block::div(Attr::new("id", vec![], vec![]), vec![alert_div])]
        ),
        "::::: {#id}\n> [!NOTE]\n> hi\n:::::"
    );
    assert_eq!(
        write(
            "markdown",
            vec![Block::div(
                Attr::new("id", vec![], vec![]),
                vec![Block::raw_block(Format::new("html"), "<i>\n\n".into())],
            )]
        ),
        "::: {#id}\n<i>\n:::"
    );
    assert_eq!(
        write(
            "markdown-fenced_divs-native_divs-raw_html",
            vec![
                Block::div(
                    Attr::new("id", vec![], vec![]),
                    vec![Block::Plain(vec![text("a")])],
                ),
                Block::Plain(vec![text("b")]),
            ]
        ),
        "a\n\nb"
    );
    assert_eq!(
        write(
            "markdown-fenced_divs-native_divs+markdown_attribute+markdown_in_html_blocks",
            vec![Block::div(Attr::new("id", vec![], vec![]), vec![para("a")])]
        ),
        "<div id=\"id\">\n\na\n\n</div>"
    );
}

#[test]
fn round3_tables_escaping_plain_markua_and_refs_match_pandoc_314() {
    use weavon_ast::{Alignment, ListAttributes, ListNumberDelim, ListNumberStyle, MathType, Meta};
    use weavon_core::ReferenceLocation;

    let cell = |blocks: Vec<Block>| Cell {
        content: blocks,
        ..Cell::default()
    };
    let make_table = |attr: Attr,
                      aligns: Vec<(Alignment, Option<f64>)>,
                      head_rows: Vec<Vec<Vec<Block>>>,
                      body_rows: Vec<Vec<Vec<Block>>>,
                      foot_rows: Vec<Vec<Vec<Block>>>,
                      caption: Vec<Block>| {
        let col_specs = aligns
            .into_iter()
            .map(|(align, w)| ColSpec {
                align,
                width: w.map_or(ColWidth::ColWidthDefault, ColWidth::ColWidth),
            })
            .collect();
        let to_rows = |rows: Vec<Vec<Vec<Block>>>| {
            rows.into_iter()
                .map(|r| Row {
                    cells: r.into_iter().map(&cell).collect(),
                    ..Row::default()
                })
                .collect()
        };
        let bodies = if body_rows.is_empty() {
            Vec::new()
        } else {
            vec![TableBody {
                body: to_rows(body_rows),
                ..TableBody::default()
            }]
        };
        Block::Table(Box::new(Table {
            attr,
            col_specs,
            caption: Caption {
                short: None,
                long: caption,
            },
            head: TableHead {
                rows: to_rows(head_rows),
                ..TableHead::default()
            },
            bodies,
            foot: weavon_ast::TableFoot {
                rows: to_rows(foot_rows),
                ..weavon_ast::TableFoot::default()
            },
        }))
    };

    // Grid cell Plain+Para keeps blank line; foot-only preserves header alignment; min_offset widths.
    assert_eq!(
        write(
            "markdown",
            vec![make_table(
                Attr::default(),
                vec![
                    (Alignment::AlignDefault, None),
                    (Alignment::AlignDefault, None)
                ],
                vec![],
                vec![vec![vec![], vec![Block::Plain(vec![text("x")]), para("x")]]],
                vec![],
                vec![],
            )]
        ),
        "+---+---+\n|   | x |\n|   |   |\n|   | x |\n+---+---+"
    );
    assert_eq!(
        write(
            "markdown",
            vec![make_table(
                Attr::default(),
                vec![
                    (Alignment::AlignDefault, None),
                    (Alignment::AlignRight, None),
                    (Alignment::AlignDefault, None),
                ],
                vec![vec![vec![], vec![], vec![]]],
                vec![],
                vec![vec![vec![], vec![], vec![]]],
                vec![],
            )]
        ),
        "+---+---+---+\n|   |   |   |\n+===+==:+===+\n|   |   |   |\n+===+===+===+"
    );
    // Multiline empty row emits single blank line; nbsp & literal space preserved in simple tables.
    let mut col20 = WriterOptions::default();
    col20.columns = 20;
    assert_eq!(
        render(
            "markdown",
            document(vec![make_table(
                Attr::default(),
                vec![(Alignment::AlignDefault, Some(0.3))],
                vec![],
                vec![vec![vec![]]],
                vec![],
                vec![],
            )]),
            col20.clone(),
        ),
        "  -----\n\n  -----"
    );
    assert_eq!(
        write(
            "markdown",
            vec![make_table(
                Attr::default(),
                vec![(Alignment::AlignDefault, None)],
                vec![],
                vec![vec![vec![Block::Plain(vec![text("\u{00a0}")])]]],
                vec![],
                vec![],
            )]
        ),
        "  ---\n  \u{00a0}\n  ---"
    );
    assert_eq!(
        write(
            "plain",
            vec![make_table(
                Attr::default(),
                vec![(Alignment::AlignDefault, None)],
                vec![],
                vec![vec![vec![Block::Para(vec![Inline::code(
                    Attr::default(),
                    " ".into(),
                )])]]],
                vec![],
                vec![],
            )]
        ),
        "  ---\n   \n  ---"
    );
    // Table caption attributes wrap via attr_doc; caption trims Space/SoftBreak before LineBreak.
    assert_eq!(
        render(
            "gfm",
            document(vec![make_table(
                Attr::new(
                    "a:b",
                    vec!["discussion".into()],
                    vec![("k".into(), "".into())],
                ),
                vec![(Alignment::AlignDefault, None)],
                vec![],
                vec![],
                vec![],
                vec![Block::Plain(vec![Inline::Space])],
            )]),
            col20.clone(),
        ),
        "|     |\n|-----|\n\n{#a:b .discussion\nk=\"\"}"
    );
    assert_eq!(
        write(
            "gfm",
            vec![make_table(
                Attr::default(),
                vec![(Alignment::AlignDefault, None)],
                vec![],
                vec![],
                vec![],
                vec![
                    Block::Para(vec![
                        Inline::code(Attr::default(), "x".into()),
                        Inline::SoftBreak
                    ]),
                    Block::Para(vec![]),
                ],
            )]
        ),
        "|     |\n|-----|\n\n`x`\\"
    );
    // Pipe table collapses consecutive leading BreakingSpace.
    assert_eq!(
        write(
            "commonmark_x",
            vec![make_table(
                Attr::default(),
                vec![
                    (Alignment::AlignDefault, None),
                    (Alignment::AlignDefault, None)
                ],
                vec![],
                vec![vec![
                    vec![],
                    vec![Block::Plain(vec![
                        Inline::Space,
                        Inline::Space,
                        Inline::code(Attr::default(), " ".into()),
                    ])],
                ]],
                vec![],
                vec![],
            )]
        ),
        "|     |       |\n|-----|-------|\n|     |  ` `  |"
    );

    // Escaping: `%` at start, LineBreak inside delimited inline, empty/id emoji span, tight list.
    assert_eq!(
        write("markdown", vec![Block::Para(vec![text("%"), text("x")])]),
        "\\%x"
    );
    assert_eq!(
        write(
            "markdown",
            vec![Block::Plain(vec![Inline::Underline(vec![
                Inline::LineBreak,
                text("(@)"),
            ])])]
        ),
        "[\\\n(@)]{.underline}"
    );
    assert_eq!(
        write(
            "markdown",
            vec![Block::Para(vec![Inline::Strikeout(vec![
                Inline::LineBreak,
                text("123456789."),
            ])])]
        ),
        "~~\\\n123456789.~~"
    );
    assert_eq!(
        write(
            "markdown",
            vec![Block::Para(vec![
                Inline::span(Attr::new("", vec!["emoji".into()], vec![]), vec![]),
                Inline::Space,
                Inline::span(
                    Attr::new("id", vec!["emoji".into()], vec![]),
                    vec![text("x")]
                ),
            ])]
        ),
        "[]{.emoji} [x]{#id .emoji}"
    );
    assert_eq!(
        write(
            "markdown",
            vec![Block::BulletList(vec![
                vec![],
                vec![
                    Block::BulletList(vec![]),
                    Block::header(3, Attr::default(), vec![]),
                ],
            ])]
        ),
        "- \n\n- \n\n  ### "
    );
    // List separator without raw_html emits `&nbsp;`.
    let bl = Block::BulletList(vec![vec![Block::Plain(vec![text("a")])]]);
    assert_eq!(
        write("markdown-raw_html", vec![bl.clone(), bl]),
        "- a\n\n&nbsp;\n\n- a"
    );

    // Empty GFM DisplayMath, CommonMark-raw_html RawBlock, CommonMark heading LineBreak.
    assert_eq!(
        write(
            "gfm",
            vec![Block::Para(vec![Inline::Math(
                MathType::DisplayMath,
                "".into()
            )])]
        ),
        "``` math\n```"
    );
    assert_eq!(
        write(
            "commonmark_x-raw_html",
            vec![Block::raw_block(Format::new("html"), "raw\n\n".into())]
        ),
        "raw\n&#10;"
    );
    assert_eq!(
        write(
            "commonmark_x+hard_line_breaks",
            vec![Block::header(1, Attr::default(), vec![Inline::LineBreak])]
        ),
        ""
    );
    assert_eq!(
        write(
            "commonmark_x",
            vec![Block::header(
                6,
                Attr::new("", vec![], vec![("style".into(), "color:red".into())]),
                vec![Inline::LineBreak],
            )]
        ),
        "###### \\\n {style=\"color:red\"}"
    );

    // Reference links: empty URL + attr, long label + title/attr wrapping, multiline label.
    let mut ref_col20 = col20.clone();
    ref_col20.reference_links = true;
    assert_eq!(
        render(
            "markdown_phpextra",
            document(vec![Block::Para(vec![Inline::link(
                Attr::new("", vec![], vec![("data-emoji".into(), "smile".into())]),
                vec![],
                Target::new("", ""),
            )])]),
            ref_col20.clone(),
        ),
        "[][1]\n\n  [1]:\n  {data-emoji=\"smile\"}"
    );
    assert_eq!(
        render(
            "markdown_phpextra",
            document(vec![Block::LineBlock(vec![
                vec![],
                vec![Inline::link(
                    Attr::default(),
                    vec![text("https://e.x/a b")],
                    Target::new("mailto:p@e.x", "a \"q\""),
                )],
            ])]),
            ref_col20,
        ),
        "  \n[https://e.x/a b]\n\n  [https://e.x/a b]:\n    mailto:p@e.x\n    \"a \"q\"\""
    );

    // Doc-level freeze_space_before across transparent wrappers, deflist fallback, plain extensions.
    assert_eq!(
        write(
            "plain",
            vec![
                Block::Para(vec![
                    Inline::span(Attr::default(), vec![Inline::SoftBreak]),
                    text("+"),
                    Inline::SoftBreak,
                ]),
                Block::Para(vec![
                    Inline::SoftBreak,
                    Inline::SmallCaps(vec![text("+"), Inline::SoftBreak]),
                ]),
                Block::Plain(vec![Inline::Subscript(vec![
                    Inline::Space,
                    text(">"),
                    Inline::Space,
                ])]),
            ]
        ),
        " +\n\n +\n\n_( >)"
    );
    assert_eq!(
        write(
            "plain+raw_html+citations+tex_math_single_backslash",
            vec![
                Block::Para(vec![
                    Inline::Subscript(vec![text("1")]),
                    Inline::Space,
                    Inline::Math(MathType::DisplayMath, "\\alpha".into()),
                    Inline::Space,
                    Inline::cite(
                        vec![Citation {
                            id: "doe".into(),
                            prefix: vec![],
                            suffix: vec![],
                            mode: CitationMode::SuppressAuthor,
                            note_num: 1,
                            hash: 0,
                        }],
                        vec![],
                    ),
                ]),
                Block::figure(Attr::default(), Caption::default(), vec![]),
            ]
        ),
        "<sub>1</sub> \\[\\alpha\\] [-@doe]\n\n<figure>\n\n</figure>"
    );
    assert_eq!(
        write(
            "plain+four_space_rule",
            vec![Block::ordered_list(
                ListAttributes {
                    start: 99,
                    style: ListNumberStyle::Decimal,
                    delim: ListNumberDelim::TwoParens,
                },
                vec![vec![Block::HorizontalRule]],
            )]
        ),
        format!("(99) \n\n    {}", "-".repeat(72))
    );

    // Markua Underline([Note]), Figure Plain+Plain, and alt wrapping.
    assert_eq!(
        write(
            "markua",
            vec![Block::Para(vec![Inline::Underline(vec![Inline::Note(
                vec![]
            )])])]
        ),
        "*[^2]*\n\n[^1]:\n\n[^2]:"
    );
    assert_eq!(
        write(
            "markua",
            vec![Block::figure(
                Attr::default(),
                Caption {
                    short: None,
                    long: vec![Block::Plain(vec![text("|")])],
                },
                vec![Block::Plain(vec![text("|")])],
            )]
        ),
        "|\n\n|"
    );

    // YAML MetaBlocks([Plain([])]) and MMD title block double blankline.
    let mut meta_plain = Meta::default();
    meta_plain.0.insert(
        "title".into(),
        MetaValue::MetaBlocks(vec![Block::Plain(vec![])]),
    );
    let mut stand = WriterOptions::default();
    stand.template = Some(markdown_template());
    assert_eq!(
        render(
            "markdown",
            Pandoc {
                meta: meta_plain,
                blocks: vec![],
            },
            stand.clone(),
        ),
        "---\ntitle: |\n---\n\n"
    );
    let mut meta_div = Meta::default();
    meta_div.0.insert(
        "date".into(),
        MetaValue::MetaBlocks(vec![Block::div(Attr::default(), vec![])]),
    );
    assert_eq!(
        render(
            "markdown_mmd",
            Pandoc {
                meta: meta_div,
                blocks: vec![],
            },
            stand,
        ),
        "date: <div markdown=\"1\">\n  .\n  .\n  </div>\n\n"
    );
    // Metadata note with --reference-location=section flushes in fragment mode.
    let mut meta_note = Meta::default();
    meta_note.0.insert(
        "nested".into(),
        MetaValue::MetaBlocks(vec![Block::Plain(vec![Inline::Note(vec![])])]),
    );
    let mut refloc_sec = WriterOptions::default();
    refloc_sec.reference_location = ReferenceLocation::EndOfSection;
    assert_eq!(
        render(
            "markdown_strict",
            Pandoc {
                meta: meta_note,
                blocks: vec![],
            },
            refloc_sec,
        ),
        "[1]"
    );

    // Multi-Plain cells choose multiline tables; 1-column vs 2-column blank lines and wrap=preserve.
    let table_multi_plain = Block::Table(Box::new(Table {
        col_specs: vec![
            ColSpec {
                align: Alignment::AlignDefault,
                width: ColWidth::ColWidthDefault,
            },
            ColSpec {
                align: Alignment::AlignDefault,
                width: ColWidth::ColWidthDefault,
            },
        ],
        bodies: vec![TableBody {
            body: vec![Row {
                cells: vec![
                    Cell {
                        content: vec![Block::Plain(vec![text("a")]), Block::Plain(vec![text("b")])],
                        ..Cell::default()
                    },
                    Cell::default(),
                ],
                ..Row::default()
            }],
            ..TableBody::default()
        }],
        ..Table::default()
    }));
    assert_eq!(
        write("markdown", vec![table_multi_plain]),
        "  --- --\n  a   \n      \n  b   \n\n  --- --"
    );
    let table_1col_plain = Block::Table(Box::new(Table {
        col_specs: vec![ColSpec {
            align: Alignment::AlignDefault,
            width: ColWidth::ColWidthDefault,
        }],
        bodies: vec![TableBody {
            body: vec![Row {
                cells: vec![Cell {
                    content: vec![Block::Plain(vec![text("a")]), Block::Plain(vec![text("b")])],
                    ..Cell::default()
                }],
                ..Row::default()
            }],
            ..TableBody::default()
        }],
        ..Table::default()
    }));
    assert_eq!(
        write("markdown", vec![table_1col_plain]),
        "  ---\n  a\n  b\n\n  ---"
    );
    let table_grid_preserve = Block::Table(Box::new(Table {
        col_specs: vec![
            ColSpec {
                align: Alignment::AlignDefault,
                width: ColWidth::ColWidth(0.2),
            },
            ColSpec {
                align: Alignment::AlignDefault,
                width: ColWidth::ColWidth(0.2),
            },
        ],
        bodies: vec![TableBody {
            body: vec![Row {
                cells: vec![
                    Cell {
                        content: vec![
                            Block::Para(vec![
                                text("alpha"),
                                Inline::Space,
                                text("beta"),
                                Inline::Space,
                                text("gamma"),
                            ]),
                            para("d"),
                        ],
                        ..Cell::default()
                    },
                    Cell::default(),
                ],
                ..Row::default()
            }],
            ..TableBody::default()
        }],
        ..Table::default()
    }));
    let mut wrap_preserve = WriterOptions::default();
    wrap_preserve.wrap_text = WrapOption::WrapPreserve;
    assert_eq!(
        render(
            "markdown",
            document(vec![table_grid_preserve]),
            wrap_preserve,
        ),
        "+-------------+-------------+\n| alpha beta  |             |\n| gamma       |             |\n|             |             |\n| d           |             |\n+-------------+-------------+"
    );

    // Plain extensions (+raw_html-strikeout, +emoji, +mark, +alerts, implicit figure refs) and spanned grid min width.
    assert_eq!(
        write(
            "plain+raw_html-strikeout+emoji+mark",
            vec![Block::Para(vec![
                Inline::Strikeout(vec![text("x")]),
                Inline::Space,
                Inline::span(
                    Attr::new(
                        "",
                        vec!["emoji".into()],
                        vec![("data-emoji".into(), "smile".into())]
                    ),
                    vec![text("s")],
                ),
                Inline::Space,
                Inline::span(Attr::new("", vec!["mark".into()], vec![]), vec![text("m")]),
            ])]
        ),
        "<s>x</s> :smile: ==m=="
    );
    assert_eq!(
        write(
            "plain+alerts",
            vec![Block::div(
                Attr::new("", vec!["note".into()], vec![]),
                vec![
                    Block::div(Attr::new("", vec!["title".into()], vec![]), vec![para("T")]),
                    para("b"),
                ],
            )]
        ),
        "> [!NOTE]\n> b"
    );
    let mut ref_plain = WriterOptions::default();
    ref_plain.reference_links = true;
    assert_eq!(
        render(
            "plain",
            document(vec![Block::figure(
                Attr::default(),
                Caption {
                    short: None,
                    long: vec![Block::Plain(vec![text("cap")])],
                },
                vec![Block::Plain(vec![Inline::image(
                    Attr::default(),
                    vec![text("cap")],
                    Target::new("f.png", ""),
                )])],
            )]),
            ref_plain,
        ),
        "[cap]\n\n  [cap]: f.png"
    );
    let spanned_grid = Block::Table(Box::new(Table {
        col_specs: vec![
            ColSpec {
                align: Alignment::AlignDefault,
                width: ColWidth::ColWidth(0.1),
            },
            ColSpec {
                align: Alignment::AlignDefault,
                width: ColWidth::ColWidth(0.1),
            },
        ],
        bodies: vec![TableBody {
            body: vec![Row {
                cells: vec![Cell {
                    col_span: 2,
                    content: vec![Block::Plain(vec![text(&"a".repeat(30))])],
                    ..Cell::default()
                }],
                ..Row::default()
            }],
            ..TableBody::default()
        }],
        ..Table::default()
    }));
    assert_eq!(
        write("markdown", vec![spanned_grid]),
        format!(
            "+{}+\n| {}    |\n+{}+",
            "-".repeat(35),
            "a".repeat(30),
            "-".repeat(35)
        )
    );
    // CommonMark heading with LineBreak + attrs, old_dashes, and whitespace in URLs.
    assert_eq!(
        write(
            "commonmark_x",
            vec![Block::header(
                1,
                Attr::new("h1", vec![], vec![]),
                vec![text("Title"), Inline::LineBreak, text("Two")],
            )]
        ),
        "Title\\\nTwo {#h1}\n======"
    );
    assert_eq!(
        write("markdown+old_dashes", vec![para("a\u{2014}b\u{2013}c")]),
        "a--b-c"
    );
    assert_eq!(
        write("plain+smart+old_dashes", vec![para("a\u{2014}b\u{2013}c")]),
        "a--b-c"
    );
    assert_eq!(
        write(
            "markdown",
            vec![Block::Para(vec![Inline::link(
                Attr::default(),
                vec![text("x")],
                Target::new("a\tb", ""),
            )])]
        ),
        "[x](<a\tb>)"
    );
}

#[test]
fn round4_tables_inlines_raw_refs_and_escapes_match_pandoc_314() {
    use weavon_ast::{Alignment, ListAttributes, ListNumberDelim, ListNumberStyle, MathType, Meta};
    use weavon_core::ReferenceLocation;

    // 1. freeze_space_before inside delimited inlines, headings, and multi-word code tokens.
    assert_eq!(
        write(
            "markdown",
            vec![Block::BulletList(vec![vec![Block::Para(vec![
                Inline::Strikeout(vec![Inline::Space, text("2)"), Inline::Space]),
            ])]])]
        ),
        "- ~~ 2)~~"
    );
    assert_eq!(
        write(
            "markdown",
            vec![Block::Para(vec![Inline::Emph(vec![
                Inline::SoftBreak,
                text("1."),
                Inline::Space,
            ])])]
        ),
        "* 1.*"
    );
    assert_eq!(
        write(
            "plain",
            vec![Block::Plain(vec![
                Inline::SoftBreak,
                Inline::code(Attr::default(), "> ~".into()),
                Inline::Space,
            ])]
        ),
        " > ~"
    );
    assert_eq!(
        write(
            "plain",
            vec![Block::header(
                4,
                Attr::default(),
                vec![Inline::Subscript(vec![
                    Inline::Space,
                    text(">"),
                    Inline::Space,
                ])],
            )]
        ),
        "_( >)"
    );
    assert_eq!(
        write(
            "markua",
            vec![Block::Para(vec![Inline::Underline(vec![
                Inline::SoftBreak,
                text("*"),
                Inline::SoftBreak,
            ])])]
        ),
        "* **"
    );

    // 2. Table row_head_columns clamps col_span; spanned grid uses only 1-col relative widths.
    let rh_table = Block::Table(Box::new(Table {
        col_specs: vec![ColSpec::default(), ColSpec::default()],
        bodies: vec![TableBody {
            row_head_columns: 1,
            body: vec![Row {
                cells: vec![Cell {
                    col_span: 2,
                    ..Cell::default()
                }],
                ..Row::default()
            }],
            ..TableBody::default()
        }],
        ..Table::default()
    }));
    assert_eq!(
        write("markdown", vec![rh_table]),
        "+---+---+\n|   |   |\n+---+---+"
    );
    let rel_span = Block::Table(Box::new(Table {
        col_specs: vec![
            ColSpec::default(),
            ColSpec {
                align: Alignment::AlignDefault,
                width: ColWidth::ColWidth(0.5),
            },
            ColSpec::default(),
        ],
        bodies: vec![TableBody {
            body: vec![Row {
                cells: vec![
                    Cell {
                        col_span: 2,
                        ..Cell::default()
                    },
                    Cell::default(),
                ],
                ..Row::default()
            }],
            ..TableBody::default()
        }],
        ..Table::default()
    }));
    assert_eq!(
        write("markdown", vec![rel_span]),
        format!(
            "+{}+---+\n|{}|   |\n+{}+---+",
            "-".repeat(39),
            " ".repeat(39),
            "-".repeat(39)
        )
    );

    // 3. Recursive is_simple_cell + heading note breaks_as_spaces in HTML & pipe tables.
    let underline_lb_table = Block::Table(Box::new(Table {
        col_specs: vec![ColSpec::default()],
        bodies: vec![TableBody {
            body: vec![Row {
                cells: vec![Cell {
                    content: vec![Block::Para(vec![Inline::Underline(vec![
                        Inline::LineBreak,
                    ])])],
                    ..Cell::default()
                }],
                ..Row::default()
            }],
            ..TableBody::default()
        }],
        ..Table::default()
    }));
    assert_eq!(
        write("gfm", vec![underline_lb_table]),
        "<table>\n<tbody>\n<tr>\n<td><p><u><br />\n</u></p></td>\n</tr>\n</tbody>\n</table>"
    );
    assert_eq!(
        write(
            "commonmark",
            vec![Block::header(
                3,
                Attr::default(),
                vec![Inline::Note(vec![Block::figure(
                    Attr::default(),
                    Caption::default(),
                    vec![Block::Para(vec![Inline::LineBreak])],
                )])],
            )]
        ),
        "### [1]\n\n[1]\n<figure>\n<p> </p>\n</figure>"
    );

    // 4. Pipe table unpadded consecutive spaces, separate separator threshold, and 0-column tables.
    let mut col2 = WriterOptions::default();
    col2.columns = 2;
    let sp2_table = Block::Table(Box::new(Table {
        col_specs: vec![ColSpec::default()],
        bodies: vec![TableBody {
            body: vec![Row {
                cells: vec![Cell {
                    content: vec![Block::Plain(vec![
                        text("a"),
                        Inline::Space,
                        Inline::Space,
                        text("b"),
                    ])],
                    ..Cell::default()
                }],
                ..Row::default()
            }],
            ..TableBody::default()
        }],
        ..Table::default()
    }));
    assert_eq!(
        render("gfm", document(vec![sp2_table]), col2),
        "|  |\n|----|\n| a  b |"
    );
    let mut col20 = WriterOptions::default();
    col20.columns = 20;
    let rel_pipe = Block::Table(Box::new(Table {
        col_specs: vec![ColSpec {
            align: Alignment::AlignDefault,
            width: ColWidth::ColWidth(0.5),
        }],
        bodies: vec![TableBody {
            body: vec![Row {
                cells: vec![Cell {
                    content: vec![Block::Plain(vec![text(&"x".repeat(19))])],
                    ..Cell::default()
                }],
                ..Row::default()
            }],
            ..TableBody::default()
        }],
        ..Table::default()
    }));
    assert_eq!(
        render("markdown_phpextra", document(vec![rel_pipe]), col20),
        format!(
            "|{}|\n|-----------|\n| {} |",
            " ".repeat(21),
            "x".repeat(19)
        )
    );
    let zero_col = Block::Table(Box::new(Table {
        caption: Caption {
            short: None,
            long: vec![Block::Plain(vec![text("cap")])],
        },
        ..Table::default()
    }));
    assert_eq!(write("markdown", vec![zero_col.clone()]), "  : cap");
    assert_eq!(write("gfm", vec![zero_col]), "||\n||\n\ncap");

    // 5. Task list breaks & Div spacing, LineBlock line 0 escape, caption trailing space, bang+Span.
    assert_eq!(
        write(
            "markdown",
            vec![Block::BulletList(vec![vec![Block::Plain(vec![
                text("\u{2610}"),
                Inline::Space,
                Inline::LineBreak,
                text("+"),
            ])]])]
        ),
        "- [ ] \\\n  \\+"
    );
    assert_eq!(
        write(
            "markdown",
            vec![Block::BulletList(vec![vec![
                Block::Plain(vec![text("\u{2610}")]),
                Block::div(Attr::default(), vec![]),
            ]])]
        ),
        "- [ ]\n\n  ::: {}\n  :::"
    );
    assert_eq!(
        write("gfm", vec![Block::LineBlock(vec![vec![text("+")], vec![]])]),
        "\\+\\"
    );
    assert_eq!(
        write(
            "gfm",
            vec![Block::Table(Box::new(Table {
                col_specs: vec![ColSpec::default()],
                caption: Caption {
                    short: None,
                    long: vec![Block::Para(vec![Inline::LineBreak]), Block::Para(vec![]),],
                },
                ..Table::default()
            }))]
        ),
        "|     |\n|-----|\n\n\\\n\\"
    );
    assert_eq!(
        write(
            "markdown",
            vec![Block::Para(vec![
                text("!!"),
                Inline::span(Attr::default(), vec![]),
            ])]
        ),
        "!\\!"
    );
    assert_eq!(
        write(
            "plain",
            vec![Block::Para(vec![
                text("!"),
                Inline::link(Attr::default(), vec![text("a")], Target::new("u", "")),
            ])]
        ),
        "\\!a"
    );

    // 6. Emoji span with non-Str child, empty indented CodeBlock, Figure dedup & list spacing.
    assert_eq!(
        write(
            "markdown",
            vec![Block::Plain(vec![Inline::span(
                Attr::new("", vec!["emoji".into()], vec![]),
                vec![Inline::Space],
            )])]
        ),
        "[ ]{.emoji}"
    );
    assert_eq!(
        write(
            "commonmark",
            vec![Block::BulletList(vec![vec![
                Block::code_block(Attr::default(), "".into()),
                Block::Plain(vec![text("x")]),
            ]])]
        ),
        "- \n\n  x"
    );
    assert_eq!(
        write(
            "commonmark_x-raw_html",
            vec![Block::figure(
                Attr::new("", vec!["figure".into()], vec![]),
                Caption::default(),
                vec![],
            )]
        ),
        "::: {.figure}\n:::"
    );
    assert_eq!(
        write(
            "plain",
            vec![Block::BulletList(vec![vec![
                Block::figure(
                    Attr::default(),
                    Caption::default(),
                    vec![Block::Plain(vec![])],
                ),
                Block::Plain(vec![text("x")]),
            ]])]
        ),
        "- \n  x"
    );

    // 7. SmallCaps/Gutenberg math, RawBlock empty & markdown trimming, OrderedList start=0.
    assert_eq!(
        write(
            "plain",
            vec![Block::Plain(vec![Inline::SmallCaps(vec![Inline::Math(
                MathType::InlineMath,
                "\\frac{1}{2}".into(),
            )])])]
        ),
        "$\\frac{1}{2}$"
    );
    assert_eq!(
        write(
            "plain+gutenberg",
            vec![Block::header(
                1,
                Attr::default(),
                vec![Inline::Math(MathType::DisplayMath, "a\nb".into())],
            )]
        ),
        "\n\n_a__b_"
    );
    assert_eq!(
        write(
            "markdown_strict",
            vec![Block::raw_block(Format::new("markdown"), "<i>\n\n".into())]
        ),
        "<i>"
    );
    assert_eq!(
        write(
            "markdown",
            vec![
                Block::raw_block(Format::new("html"), "</p>".into()),
                Block::code_block(Attr::default(), "\ncode".into()),
            ]
        ),
        "</p>\n\n\n    code"
    );
    assert_eq!(
        write(
            "markdown",
            vec![
                para("p"),
                Block::raw_block(Format::new("markdown"), "\n".into()),
                para("a"),
            ]
        ),
        "p\n\n\na"
    );
    assert_eq!(
        write(
            "markdown_strict",
            vec![Block::BlockQuote(vec![
                Block::raw_block(Format::new("html"), "".into()),
                para("x"),
            ])]
        ),
        "> \n> x"
    );
    assert_eq!(
        write(
            "plain",
            vec![
                Block::raw_block(Format::new("plain"), "".into()),
                Block::code_block(Attr::default(), "x = 1".into()),
            ]
        ),
        "\n    x = 1"
    );
    assert_eq!(
        write(
            "markdown_strict+fancy_lists",
            vec![Block::ordered_list(
                ListAttributes {
                    start: 0,
                    style: ListNumberStyle::UpperAlpha,
                    delim: ListNumberDelim::TwoParens,
                },
                vec![vec![]],
            )]
        ),
        "(A) "
    );

    // 8. Reference links: whitespace label, EndOfSection inside Note, plain+link_attributes.
    let mut ref_sec = WriterOptions::default();
    ref_sec.reference_links = true;
    ref_sec.reference_location = ReferenceLocation::EndOfSection;
    assert_eq!(
        render(
            "markdown_mmd+definition_lists",
            document(vec![Block::Para(vec![
                Inline::link(Attr::default(), vec![], Target::new("page", "")),
                Inline::Note(vec![Block::header(6, Attr::default(), vec![])]),
            ])]),
            ref_sec,
        ),
        "[][1][^1]\n\n[^1]:\n\n      [1]: page\n\n    ###### "
    );
    let mut ref_opts = WriterOptions::default();
    ref_opts.reference_links = true;
    assert_eq!(
        render(
            "commonmark+wikilinks_title_after_pipe-raw_html",
            document(vec![Block::Para(vec![Inline::image(
                Attr::new("", vec!["wikilink".into()], vec![]),
                vec![Inline::SoftBreak],
                Target::new("http://e.x/i.png", "ti"),
            )])]),
            ref_opts.clone(),
        ),
        "![[http://e.x/i.png| ]]\n\n  [1]: http://e.x/i.png \"ti\""
    );
    assert_eq!(
        render(
            "plain+link_attributes",
            document(vec![Block::Para(vec![Inline::link(
                Attr::new("id", vec!["c".into()], vec![]),
                vec![text("a")],
                Target::new("u", ""),
            )])]),
            ref_opts,
        ),
        "a\n\n  [a]: u {#id .c}"
    );

    // 9. Plain standalone author list validation, TOC + FourSpaceRule, escaping @{ / @. / (@a--b).
    let mut meta_bad_auth = Meta::default();
    meta_bad_auth.0.insert(
        "author".into(),
        MetaValue::MetaList(vec![
            MetaValue::MetaInlines(vec![]),
            MetaValue::MetaString("[x]".into()),
            MetaValue::MetaList(vec![]),
        ]),
    );
    let plain_tpl = {
        let src = weavon_data::default_template("plain").unwrap_or_else(|| unreachable!());
        let mut load = |_: &str| Err("no partials");
        weavon_templates::Template::compile("plain", src, 64, &mut load)
            .unwrap_or_else(|_| unreachable!())
    };
    let mut stand_plain = WriterOptions::default();
    stand_plain.template = Some(plain_tpl);
    assert_eq!(
        render(
            "plain",
            Pandoc {
                meta: meta_bad_auth.clone(),
                blocks: vec![],
            },
            stand_plain,
        ),
        "\n\n"
    );
    let md_tpl = {
        let src = weavon_data::default_template("markdown").unwrap_or_else(|| unreachable!());
        let mut load = |_: &str| Err("no partials");
        weavon_templates::Template::compile("markdown", src, 64, &mut load)
            .unwrap_or_else(|_| unreachable!())
    };
    let mut stand_md = WriterOptions::default();
    stand_md.template = Some(md_tpl);
    assert_eq!(
        render(
            "markdown-yaml_metadata_block",
            Pandoc {
                meta: meta_bad_auth,
                blocks: vec![],
            },
            stand_md,
        ),
        "% \n% \n% \n\n"
    );
    assert_eq!(write("markdown", vec![para("@{foo}")]), "\\@{foo}");
    assert_eq!(
        write(
            "markdown",
            vec![
                Block::Para(vec![text("@."), Inline::Space, text("x")]),
                Block::Para(vec![text("(@_a)"), Inline::Space, text("x")]),
                Block::Para(vec![text("(@a--b)"), Inline::Space, text("x")]),
            ]
        ),
        "@\\. x\n\n\\(@_a\\) x\n\n(@a\\--b) x"
    );
    assert_eq!(
        write(
            "plain+four_space_rule",
            vec![Block::DefinitionList(vec![(
                vec![text("term")],
                vec![vec![Block::Plain(vec![text("def")])]],
            )])]
        ),
        "term\n    def"
    );
    let mut col15 = WriterOptions::default();
    col15.columns = 15;
    assert_eq!(
        render(
            "plain",
            document(vec![Block::Para(vec![
                text("aaaaaaaaaa"),
                Inline::Space,
                text("word"),
                Inline::Space,
                Inline::code(Attr::default(), "1".into()),
                text("."),
                Inline::Space,
                text("x"),
            ])]),
            col15,
        ),
        "aaaaaaaaaa word\n1. x"
    );

    // 10. Round 5 fixes: plain code marker, Figure wikilink, commonmark wikilink ref label,
    // Markua unwrapped ref label, list separator + newline CodeBlock, TOC base level,
    // plain+markdown_attribute HTML raw block, plain+fenced_divs figure, grid explicit <= 3 cols.
    assert_eq!(
        write(
            "plain",
            vec![Block::Para(vec![
                Inline::SoftBreak,
                Inline::code(Attr::default(), "1. ]".into()),
                Inline::Space,
            ])]
        ),
        "1. ]"
    );
    assert_eq!(
        write(
            "markdown+wikilinks_title_before_pipe",
            vec![Block::figure(
                Attr::default(),
                Caption::default(),
                vec![Block::Plain(vec![Inline::image(
                    Attr::new("", vec!["wikilink".into()], vec![]),
                    vec![],
                    Target::new("f.png", "ti"),
                )])],
            )]
        ),
        "![[|f.png]]"
    );
    let mut ref_opts2 = WriterOptions::default();
    ref_opts2.reference_links = true;
    assert_eq!(
        render(
            "commonmark+wikilinks_title_after_pipe-raw_html",
            document(vec![Block::Para(vec![Inline::image(
                Attr::new("", vec!["wikilink".into()], vec![]),
                vec![Inline::LineBreak],
                Target::new("http://e.x/i.png", "ti"),
            )])]),
            ref_opts2.clone(),
        ),
        "![[http://e.x/i.png| ]]\n\n  [\\\n  ]: http://e.x/i.png \"ti\""
    );
    let long_alt = "lorem ipsum dolor sit amet consectetur adipiscing elit sed do eiusmod tempor incididunt ut labore";
    assert_eq!(
        render(
            "markua",
            document(vec![Block::Plain(vec![Inline::image(
                Attr::default(),
                vec![Inline::Space, text(long_alt)],
                Target::new("f.png", ""),
            )])]),
            ref_opts2,
        ),
        format!("{{alt: \"\n{long_alt}\"}}\n![](f.png)\n\n  [{long_alt}]:\n    f.png")
    );
    assert_eq!(
        write(
            "markdown",
            vec![
                Block::ordered_list(ListAttributes::default(), vec![]),
                Block::code_block(Attr::default(), "\n".into()),
            ]
        ),
        "<!-- -->\n\n"
    );
    assert_eq!(
        write(
            "plain+markdown_attribute",
            vec![Block::raw_block(Format::new("html"), "<!-- c -->".into())]
        ),
        "<!-- c -->"
    );
    assert_eq!(
        write(
            "plain+fenced_divs",
            vec![Block::figure(Attr::default(), Caption::default(), vec![])]
        ),
        "::: figure\n:::"
    );
    let mut col20 = WriterOptions::default();
    col20.columns = 20;
    assert_eq!(
        render(
            "markdown-multiline_tables",
            document(vec![Block::Table(Box::new(Table {
                col_specs: vec![ColSpec {
                    align: Alignment::AlignDefault,
                    width: ColWidth::ColWidth(0.15),
                }],
                bodies: vec![TableBody {
                    attr: Attr::default(),
                    row_head_columns: 0,
                    head: vec![],
                    body: vec![Row {
                        attr: Attr::default(),
                        cells: vec![Cell {
                            attr: Attr::default(),
                            align: Alignment::AlignCenter,
                            row_span: 1,
                            col_span: 1,
                            content: vec![Block::Plain(vec![Inline::Space, Inline::SoftBreak])],
                        }],
                    }],
                }],
                ..Table::default()
            }))]),
            col20,
        ),
        "+----+\n|    |\n+----+"
    );
    let mut toc_opts = WriterOptions::default();
    toc_opts.table_of_contents = true;
    toc_opts.number_sections = true;
    let md_tpl2 = {
        let src = weavon_data::default_template("markdown").unwrap_or_else(|| unreachable!());
        let mut load = |_: &str| Err("no partials");
        weavon_templates::Template::compile("markdown", src, 64, &mut load)
            .unwrap_or_else(|_| unreachable!())
    };
    toc_opts.template = Some(md_tpl2);
    assert_eq!(
        render(
            "markdown",
            document(vec![Block::header(2, Attr::default(), vec![])]),
            toc_opts,
        ),
        "- [1]{.toc-section-number}\n\n## \n"
    );
    assert_eq!(
        write(
            "gfm",
            vec![Block::Para(vec![text("123456789."), text("x")])]
        ),
        "123456789.x"
    );
    assert_eq!(
        write(
            "gfm",
            vec![Block::DefinitionList(vec![(
                vec![Inline::Emph(vec![
                    Inline::SoftBreak,
                    text("A."),
                    Inline::SoftBreak,
                ])],
                vec![vec![]],
            )])]
        ),
        "* A.*  "
    );
    let mut setext_preserve = WriterOptions::default();
    setext_preserve.wrap_text = weavon_core::WrapOption::WrapPreserve;
    setext_preserve.setext_headers = true;
    assert_eq!(
        render(
            "gfm",
            document(vec![Block::header(
                1,
                Attr::default(),
                vec![Inline::SoftBreak],
            )]),
            setext_preserve,
        ),
        ""
    );

    // 11. Seed 101 rare cases: HTML link in heading, meta notes under EndOfBlock,
    // Figure fallback in list, MMD title block key order & blank lines, pipe cell WrapPreserve.
    assert_eq!(
        write(
            "markdown_strict",
            vec![Block::header(
                1,
                Attr::default(),
                vec![Inline::link(
                    Attr::new("", vec!["email".into()], vec![]),
                    vec![Inline::LineBreak],
                    Target::new("#frag", ""),
                )],
            )]
        ),
        "# <a href=\"#frag\" class=\"email\"> </a>"
    );
    let mut meta_note = Meta::default();
    meta_note.0.insert(
        "flag".into(),
        MetaValue::MetaInlines(vec![Inline::Note(vec![])]),
    );
    meta_note
        .0
        .insert("title".into(), MetaValue::MetaBlocks(vec![]));
    let mut refloc_block = WriterOptions::default();
    refloc_block.reference_location = ReferenceLocation::EndOfBlock;
    assert_eq!(
        render(
            "markdown_strict",
            Pandoc {
                meta: meta_note,
                blocks: vec![],
            },
            refloc_block,
        ),
        "[1]"
    );
    assert_eq!(
        write(
            "markdown_mmd-raw_html",
            vec![Block::BulletList(vec![vec![
                Block::figure(
                    Attr::default(),
                    Caption::default(),
                    vec![Block::Plain(vec![])],
                ),
                para("x"),
            ]])]
        ),
        "- \n  x"
    );
    let mut meta_mmd_ord = Meta::default();
    meta_mmd_ord
        .0
        .insert("DOI".into(), MetaValue::MetaString("D".into()));
    meta_mmd_ord
        .0
        .insert("author".into(), MetaValue::MetaString("A".into()));
    meta_mmd_ord
        .0
        .insert("date".into(), MetaValue::MetaString("T".into()));
    let md_tpl3 = {
        let src = weavon_data::default_template("markdown").unwrap_or_else(|| unreachable!());
        let mut load = |_: &str| Err("no partials");
        weavon_templates::Template::compile("markdown", src, 64, &mut load)
            .unwrap_or_else(|_| unreachable!())
    };
    let mut stand_mmd = WriterOptions::default();
    stand_mmd.template = Some(md_tpl3);
    assert_eq!(
        render(
            "markdown_mmd",
            Pandoc {
                meta: meta_mmd_ord,
                blocks: vec![],
            },
            stand_mmd.clone(),
        ),
        "author: A\ndate: T\nDOI: D\n\n"
    );
    let mut meta_mmd_div = Meta::default();
    meta_mmd_div.0.insert(
        "nested".into(),
        MetaValue::MetaBlocks(vec![Block::div(
            Attr::default(),
            vec![Block::Plain(vec![])],
        )]),
    );
    assert_eq!(
        render(
            "markdown_mmd",
            Pandoc {
                meta: meta_mmd_div,
                blocks: vec![],
            },
            stand_mmd,
        ),
        "nested: <div markdown=\"1\">\n  .\n  .\n  .\n  </div>\n\n"
    );
    let mut wrap_pres = WriterOptions::default();
    wrap_pres.wrap_text = weavon_core::WrapOption::WrapPreserve;
    assert_eq!(
        render(
            "markdown_phpextra",
            document(vec![Block::Table(Box::new(Table {
                col_specs: vec![ColSpec {
                    align: Alignment::AlignRight,
                    width: ColWidth::ColWidthDefault,
                }],
                head: weavon_ast::TableHead {
                    attr: Attr::default(),
                    rows: vec![Row {
                        attr: Attr::default(),
                        cells: vec![Cell {
                            attr: Attr::default(),
                            align: Alignment::AlignCenter,
                            row_span: 1,
                            col_span: 1,
                            content: vec![Block::Plain(vec![Inline::SoftBreak, text("x")])],
                        }],
                    }],
                },
                ..Table::default()
            }))]),
            wrap_pres,
        ),
        "|   x |\n|----:|"
    );

    // 12. Pipe table alignment padding with leading space/SoftBreak under wrap=preserve.
    let mut wrap_pres2 = WriterOptions::default();
    wrap_pres2.wrap_text = weavon_core::WrapOption::WrapPreserve;
    assert_eq!(
        write(
            "gfm",
            vec![Block::Table(Box::new(Table {
                col_specs: vec![ColSpec {
                    align: Alignment::AlignDefault,
                    width: ColWidth::ColWidthDefault,
                }],
                bodies: vec![TableBody {
                    body: vec![Row {
                        attr: Attr::default(),
                        cells: vec![Cell {
                            attr: Attr::default(),
                            align: Alignment::AlignDefault,
                            row_span: 1,
                            col_span: 1,
                            content: vec![Block::Plain(vec![Inline::Space, text("<")])],
                        }],
                    }],
                    ..TableBody::default()
                }],
                ..Table::default()
            }))],
        ),
        "|     |\n|-----|\n|  \\< |"
    );
    assert_eq!(
        render(
            "gfm",
            document(vec![Block::Table(Box::new(Table {
                col_specs: vec![ColSpec {
                    align: Alignment::AlignLeft,
                    width: ColWidth::ColWidthDefault,
                }],
                head: weavon_ast::TableHead {
                    attr: Attr::default(),
                    rows: vec![Row {
                        attr: Attr::default(),
                        cells: vec![Cell {
                            attr: Attr::default(),
                            align: Alignment::AlignDefault,
                            row_span: 1,
                            col_span: 1,
                            content: vec![Block::Plain(vec![Inline::SoftBreak, text("x")])],
                        }],
                    }],
                },
                ..Table::default()
            }))]),
            wrap_pres2,
        ),
        "|     \n x    |\n|:----|"
    );

    // 13. Literate Haskell ATX heading warning preserves literal spaces in Str.
    {
        let writer = crate::writer("markdown").unwrap();
        let mut opts = WriterOptions::default();
        opts.extensions = FormatSpec::parse("markdown+literate_haskell")
            .extensions()
            .unwrap();
        let mut ctx = Context::pure();
        let Output::Text(lhs_out) = writer
            .write(
                &document(vec![Block::header(1, Attr::default(), vec![text(" ")])]),
                &opts,
                &mut ctx,
            )
            .unwrap()
        else {
            unreachable!()
        };
        assert_eq!(lhs_out, " \n");
        assert!(matches!(
            ctx.log(),
            [weavon_core::LogMessage::AtxHeadingInLhs(1, title)] if title == " "
        ));
    }

    // 14. Spanned grid table: columns covered by an explicit-width span do not expand as defaults.
    assert_eq!(
        write(
            "markdown",
            vec![Block::Table(Box::new(Table {
                col_specs: vec![
                    ColSpec {
                        align: Alignment::AlignDefault,
                        width: ColWidth::ColWidth(0.15),
                    },
                    ColSpec {
                        align: Alignment::AlignDefault,
                        width: ColWidth::ColWidthDefault,
                    },
                    ColSpec {
                        align: Alignment::AlignDefault,
                        width: ColWidth::ColWidthDefault,
                    },
                ],
                bodies: vec![TableBody {
                    body: vec![
                        Row {
                            attr: Attr::default(),
                            cells: vec![
                                Cell {
                                    attr: Attr::default(),
                                    align: Alignment::AlignRight,
                                    row_span: 1,
                                    col_span: 2,
                                    content: vec![],
                                },
                                Cell {
                                    attr: Attr::default(),
                                    align: Alignment::AlignDefault,
                                    row_span: 1,
                                    col_span: 1,
                                    content: vec![],
                                },
                            ],
                        },
                        Row {
                            attr: Attr::default(),
                            cells: vec![
                                Cell {
                                    attr: Attr::default(),
                                    align: Alignment::AlignLeft,
                                    row_span: 1,
                                    col_span: 1,
                                    content: vec![],
                                },
                                Cell {
                                    attr: Attr::default(),
                                    align: Alignment::AlignLeft,
                                    row_span: 1,
                                    col_span: 1,
                                    content: vec![Block::Para(vec![text("&copy;"), Inline::Space])],
                                },
                                Cell {
                                    attr: Attr::default(),
                                    align: Alignment::AlignDefault,
                                    row_span: 1,
                                    col_span: 1,
                                    content: vec![],
                                },
                            ],
                        },
                    ],
                    ..TableBody::default()
                }],
                ..Table::default()
            }))],
        ),
        "+---------+---------+---+\n|                   |   |\n+---------+---------+---+\n|         | \\&copy; |   |\n+---------+---------+---+"
    );

    // 15. Grid table cell keeps trailing blank lines from RawBlock.
    assert_eq!(
        write(
            "markdown",
            vec![Block::Table(Box::new(Table {
                col_specs: vec![
                    ColSpec {
                        align: Alignment::AlignDefault,
                        width: ColWidth::ColWidthDefault,
                    },
                    ColSpec {
                        align: Alignment::AlignDefault,
                        width: ColWidth::ColWidthDefault,
                    },
                ],
                head: weavon_ast::TableHead {
                    attr: Attr::default(),
                    rows: vec![Row {
                        attr: Attr::default(),
                        cells: vec![
                            Cell {
                                attr: Attr::default(),
                                align: Alignment::AlignDefault,
                                row_span: 1,
                                col_span: 1,
                                content: vec![Block::raw_block(
                                    Format::new("latex"),
                                    "raw\n\n".into(),
                                )],
                            },
                            Cell {
                                attr: Attr::default(),
                                align: Alignment::AlignDefault,
                                row_span: 1,
                                col_span: 1,
                                content: vec![],
                            },
                        ],
                    }],
                },
                ..Table::default()
            }))],
        ),
        "+-----+---+\n| raw |   |\n|     |   |\n+=====+===+"
    );

    // 16. Figure image with existing alt attribute avoids duplicate alt; empty alt="" is replaced.
    assert_eq!(
        write(
            "markdown",
            vec![Block::figure(
                Attr::default(),
                Caption::default(),
                vec![Block::Plain(vec![Inline::image(
                    Attr::new("", vec![], vec![("alt".into(), "altx".into())]),
                    vec![text("x")],
                    Target::new("f.png", "fig:t"),
                )])],
            )],
        ),
        "![](f.png \"t\"){alt=\"altx\"}"
    );
    assert_eq!(
        write(
            "markdown-link_attributes",
            vec![Block::figure(
                Attr::default(),
                Caption::default(),
                vec![Block::Plain(vec![Inline::image(
                    Attr::new("", vec![], vec![("alt".into(), "".into())]),
                    vec![text("x")],
                    Target::new("f.png", "fig:t"),
                )])],
            )],
        ),
        "<img src=\"f.png\" title=\"t\" alt=\"x\" />"
    );

    // 17. Non-implicit Figure fallback delegates to div (blank line when empty, Plain-before-caption spacing).
    assert_eq!(
        write(
            "gfm-raw_html",
            vec![Block::BulletList(vec![vec![
                Block::figure(Attr::default(), Caption::default(), vec![]),
                para("x"),
            ]])],
        ),
        "- \n\n  x"
    );
    assert_eq!(
        write(
            "plain+native_divs",
            vec![Block::DefinitionList(vec![(
                vec![],
                vec![vec![Block::figure(
                    Attr::default(),
                    Caption {
                        short: None,
                        long: vec![Block::Plain(vec![])],
                    },
                    vec![Block::Plain(vec![text("x")])],
                )]],
            )])],
        ),
        "  <div class=\"figure\">\n\n  x\n  <div class=\"caption\">\n\n  </div>\n\n  </div>"
    );

    // 18. TOC base section level scans headings inside lists and other containers.
    let mut toc_opts = WriterOptions::default();
    toc_opts.table_of_contents = true;
    toc_opts.number_sections = true;
    toc_opts.template = Some(
        weavon_templates::Template::compile(
            "toc",
            "$if(toc)$\n$toc$\n\n$endif$\n$body$",
            64,
            &mut |_| Err("no partials"),
        )
        .unwrap(),
    );
    assert_eq!(
        render(
            "markua",
            document(vec![
                Block::header(3, Attr::default(), vec![]),
                Block::ordered_list(
                    ListAttributes {
                        start: 10,
                        style: ListNumberStyle::DefaultStyle,
                        delim: ListNumberDelim::OneParen,
                    },
                    vec![vec![Block::header(1, Attr::default(), vec![])]],
                ),
            ]),
            toc_opts,
        ),
        "* `0.0.1`{class: toc-section-number}\n\n### \n\n10) \n    # \n"
    );

    // 19. Fenced div with empty class name omits trailing space; unwrapped sourceCode div still increments fence depth.
    assert_eq!(
        write(
            "markdown",
            vec![Block::div(Attr::new("", vec!["".into()], vec![]), vec![])]
        ),
        ":::\n:::"
    );
    assert_eq!(
        write(
            "markdown",
            vec![Block::div(
                Attr::default(),
                vec![Block::div(
                    Attr::new("", vec!["sourceCode".into()], vec![]),
                    vec![Block::code_block(
                        Attr::new("", vec!["sourceCode".into()], vec![]),
                        "print(1)".into(),
                    )],
                )],
            )]
        ),
        ":::: {}\n``` sourceCode\nprint(1)\n```\n::::"
    );

    // 20. AuthorInText citation suffix breaks after semicolon before following citations.
    let mut narrow_cite = WriterOptions::default();
    narrow_cite.columns = 15;
    assert_eq!(
        render(
            "markdown",
            document(vec![Block::Para(vec![
                text("word"),
                Inline::Space,
                Inline::cite(
                    vec![
                        weavon_ast::Citation {
                            id: "alpha_key".into(),
                            prefix: vec![],
                            suffix: vec![text("p."), Inline::Space, text("1")],
                            mode: weavon_ast::CitationMode::AuthorInText,
                            note_num: 1,
                            hash: 0,
                        },
                        weavon_ast::Citation {
                            id: "beta_key".into(),
                            prefix: vec![],
                            suffix: vec![],
                            mode: weavon_ast::CitationMode::SuppressAuthor,
                            note_num: 1,
                            hash: 0,
                        },
                    ],
                    vec![],
                ),
            ])]),
            narrow_cite,
        ),
        "word @alpha_key\n[p. 1;\n-@beta_key]"
    );

    // 21. HTML <img> fallback inside a reference link keeps the HTML tag as the reference label.
    let mut ref_opts = WriterOptions::default();
    ref_opts.reference_links = true;
    assert_eq!(
        render(
            "commonmark",
            document(vec![Block::Plain(vec![Inline::link(
                Attr::default(),
                vec![Inline::image(
                    Attr::new("a:b", vec![], vec![]),
                    vec![],
                    Target::new("i.png", "a \"q\""),
                )],
                Target::new("a b.html", ""),
            )])]),
            ref_opts,
        ),
        "[<img src=\"i.png\" title=\"a &quot;q&quot;\" id=\"a:b\" />]\n\n  [<img src=\"i.png\" title=\"a &quot;q&quot;\" id=\"a:b\" />]: <a b.html>"
    );

    // 22. Underline falling back to emphasis cancels directly nested Emph, matching Pandoc.
    assert_eq!(
        write(
            "markua",
            vec![Block::Para(vec![Inline::Underline(vec![Inline::Emph(
                vec![text("a")]
            )])])]
        ),
        "a"
    );
    assert_eq!(
        write(
            "markua",
            vec![Block::LineBlock(vec![
                vec![],
                vec![Inline::Underline(vec![Inline::Emph(vec![])])],
            ])]
        ),
        ""
    );

    // 23. Pandoc title block keeps author lines unwrapped (preserving trailing spaces).
    let mut meta_author_sp = Meta::default();
    meta_author_sp
        .0
        .insert("author".into(), MetaValue::MetaInlines(vec![Inline::Space]));
    let mut stand_pandoc = WriterOptions::default();
    stand_pandoc.template = Some(markdown_template());
    assert_eq!(
        render(
            "markdown_phpextra+pandoc_title_block",
            Pandoc {
                meta: meta_author_sp,
                blocks: vec![],
            },
            stand_pandoc.clone(),
        ),
        "% \n%  \n% \n\n"
    );

    // 24. MultiMarkdown metadata keeps the trailing blankline of DefinitionList before HR.
    let mut meta_mmd_dl = Meta::default();
    meta_mmd_dl.0.insert(
        "DOI".into(),
        MetaValue::MetaBlocks(vec![
            Block::DefinitionList(vec![(vec![], vec![vec![Block::Plain(vec![])], vec![]])]),
            Block::HorizontalRule,
        ]),
    );
    assert_eq!(
        render(
            "markdown_mmd",
            Pandoc {
                meta: meta_mmd_dl,
                blocks: vec![],
            },
            stand_pandoc,
        ),
        "DOI: \n  .\n  : \n  : \n  .\n  .\n  .\n  ------------------------------------------------------------------------\n\n"
    );

    // 25. Line-start `%` is only escaped when both pandoc_title_block and all_symbols_escapable are on.
    assert_eq!(
        write("markdown-all_symbols_escapable", vec![para("%")]),
        "%"
    );
    assert_eq!(write("markdown", vec![para("%")]), "\\%");

    // 26. Figure div fallback moves class `figure` to the front and deduplicates it.
    assert_eq!(
        write(
            "markdown-raw_html",
            vec![Block::figure(
                Attr::new("", vec!["note".into(), "figure".into()], vec![]),
                Caption::default(),
                vec![],
            )]
        ),
        "::: {.figure .note}\n:::"
    );

    // 27. HTML <img> fallback uppercases alt text inside Gutenberg H1 and SmallCaps.
    assert_eq!(
        write(
            "plain+raw_html+gutenberg",
            vec![Block::header(
                1,
                Attr::default(),
                vec![Inline::image(
                    Attr::new("", vec![], vec![("start".into(), "3".into())]),
                    vec![text("x")],
                    Target::new("a b.jpg", "fig:cap"),
                )],
            )]
        ),
        "\n\n<img src=\"a b.jpg\" title=\"fig:cap\" start=\"3\" alt=\"X\" />"
    );

    // 28. Plain titleblock collapses leading Space on author while YAML literal block wraps leading SoftBreak before >=72-char word.
    let long80 = "a".repeat(80);
    let mut meta_plain_author = Meta::default();
    meta_plain_author.0.insert(
        "author".into(),
        MetaValue::MetaInlines(vec![Inline::Space, text(&long80)]),
    );
    let plain_tpl = plain_template();
    let mut stand_plain = WriterOptions::default();
    stand_plain.template = Some(plain_tpl.clone());
    assert_eq!(
        render(
            "plain",
            Pandoc {
                meta: meta_plain_author,
                blocks: vec![],
            },
            stand_plain,
        ),
        format!("{long80}\n\n\n")
    );
    let mut meta_yaml_sb = Meta::default();
    meta_yaml_sb.0.insert(
        "b".into(),
        MetaValue::MetaBlocks(vec![Block::Plain(vec![Inline::SoftBreak, text(&long80)])]),
    );
    let mut stand_yaml = WriterOptions::default();
    stand_yaml.template = Some(plain_tpl);
    assert_eq!(
        render(
            "markdown",
            Pandoc {
                meta: meta_yaml_sb,
                blocks: vec![],
            },
            stand_yaml,
        ),
        format!("---\nb: |\n\n  {long80}\n---\n\n")
    );

    // 29. Empty default column in a relative-width grid table gets width 0 when no room remains.
    assert_eq!(
        write(
            "markdown",
            vec![Block::Table(Box::new(Table {
                col_specs: vec![
                    ColSpec {
                        align: Alignment::AlignDefault,
                        width: ColWidth::ColWidth(0.3),
                    },
                    ColSpec {
                        align: Alignment::AlignDefault,
                        width: ColWidth::ColWidthDefault,
                    },
                ],
                bodies: vec![TableBody {
                    body: vec![Row {
                        attr: Attr::default(),
                        cells: vec![
                            Cell {
                                attr: Attr::default(),
                                align: Alignment::AlignCenter,
                                row_span: 1,
                                col_span: 1,
                                content: vec![Block::HorizontalRule],
                            },
                            Cell {
                                attr: Attr::default(),
                                align: Alignment::AlignLeft,
                                row_span: 1,
                                col_span: 1,
                                content: vec![],
                            },
                        ],
                    }],
                    ..TableBody::default()
                }],
                ..Table::default()
            }))],
        ),
        "+--------------------------------------------------------------------------+--+\n| ------------------------------------------------------------------------ |  |\n+--------------------------------------------------------------------------+--+"
    );

    // 30. Bare task list marker without a trailing Space emits no extra space (grid width 5, not 6).
    assert_eq!(
        write(
            "markdown",
            vec![Block::Table(Box::new(Table {
                col_specs: vec![
                    ColSpec {
                        align: Alignment::AlignDefault,
                        width: ColWidth::ColWidthDefault,
                    },
                    ColSpec {
                        align: Alignment::AlignDefault,
                        width: ColWidth::ColWidthDefault,
                    },
                ],
                head: weavon_ast::TableHead {
                    attr: Attr::default(),
                    rows: vec![Row {
                        attr: Attr::default(),
                        cells: vec![
                            Cell {
                                attr: Attr::default(),
                                align: Alignment::AlignLeft,
                                row_span: 1,
                                col_span: 1,
                                content: vec![Block::BulletList(vec![vec![para("\u{2713}")]])],
                            },
                            Cell {
                                attr: Attr::default(),
                                align: Alignment::AlignLeft,
                                row_span: 1,
                                col_span: 1,
                                content: vec![],
                            },
                        ],
                    }],
                },
                ..Table::default()
            }))],
        ),
        "+-------+---+\n| - [x] |   |\n+=======+===+"
    );

    // 31. Plain LineBlock emits a blankline for any line whose rendered inlines are empty (e.g. [Str("")]).
    assert_eq!(
        write(
            "plain",
            vec![Block::DefinitionList(vec![(
                vec![],
                vec![
                    vec![],
                    vec![Block::LineBlock(vec![vec![text("")], vec![text("x")]])],
                ],
            )])],
        ),
        "  \n\n  \n\n  x"
    );

    // 32. Figure implicit-figure attributes check `link_attributes` specifically, not `attributes`.
    assert_eq!(
        write(
            "commonmark_x+implicit_figures",
            vec![Block::figure(
                Attr::new("sec-2", vec![], vec![]),
                Caption::default(),
                vec![Block::Plain(vec![Inline::image(
                    Attr::default(),
                    vec![],
                    Target::new("f.png", ""),
                )])],
            )],
        ),
        "<figure id=\"sec-2\">\n<img src=\"f.png\" />\n</figure>"
    );

    // 33. Nested links inside links and images force numbered reference labels, and collapsed outer links disable shortcut refs inside.
    {
        let mut opts = WriterOptions::default();
        opts.reference_links = true;
        let nested_in_image = document(vec![Block::Para(vec![Inline::image(
            Attr::default(),
            vec![Inline::link(
                Attr::default(),
                vec![text("x")],
                Target::new("http://e.x/x", ""),
            )],
            Target::new("http://e.x/i.png", ""),
        )])]);
        assert_eq!(
            render("markdown_phpextra", nested_in_image, opts.clone()),
            "![[x]][1]\n\n  [x]: http://e.x/x\n  [1]: http://e.x/i.png"
        );
        let collapsed_nested = document(vec![Block::Para(vec![
            Inline::link(
                Attr::default(),
                vec![Inline::link(
                    Attr::default(),
                    vec![text("x")],
                    Target::new("http://a", ""),
                )],
                Target::new("http://b", ""),
            ),
            text("["),
        ])]);
        assert_eq!(
            render("markdown_mmd", collapsed_nested, opts),
            "[[x][]][1]\\[\n\n  [x]: http://a\n  [1]: http://b"
        );
    }

    // 34. Reference collision normalizes outer whitespace, while numeric label reservation checks exact integer text.
    {
        let mut opts = WriterOptions::default();
        opts.reference_links = true;
        let doc_collide = document(vec![Block::Para(vec![
            Inline::link(
                Attr::default(),
                vec![text("x ")],
                Target::new("http://a", ""),
            ),
            Inline::Space,
            Inline::link(
                Attr::default(),
                vec![text("x")],
                Target::new("http://b", ""),
            ),
        ])]);
        assert_eq!(
            render("markdown", doc_collide, opts.clone()),
            "[x ][] [x][1]\n\n  [x ]: http://a\n  [1]: http://b"
        );
        let doc_num = document(vec![Block::Para(vec![
            Inline::link(
                Attr::default(),
                vec![text("1 ")],
                Target::new("http://a", ""),
            ),
            Inline::Space,
            Inline::link(Attr::default(), vec![], Target::new("http://b", "")),
        ])]);
        assert_eq!(
            render("markdown", doc_num, opts),
            "[1 ][] [][1]\n\n  [1 ]: http://a\n  [1]: http://b"
        );
    }

    // 35. Multi-paragraph caption trims one leading Space/SoftBreak after the inter-block LineBreak.
    assert_eq!(
        write(
            "gfm",
            vec![Block::BulletList(vec![vec![Block::Table(Box::new(
                Table {
                    caption: Caption {
                        short: None,
                        long: vec![
                            Block::Para(vec![]),
                            Block::Para(vec![Inline::SoftBreak, text("A."), Inline::SoftBreak]),
                        ],
                    },
                    col_specs: vec![ColSpec {
                        align: Alignment::AlignDefault,
                        width: ColWidth::ColWidthDefault,
                    }],
                    ..Table::default()
                }
            ))]])],
        ),
        "- |     |\n  |-----|\n\n  \\\n  A."
    );

    // 36. Grid tables evaluate head -> foot -> body and pad width-0 columns for non-empty cell Docs.
    {
        let mut opts = WriterOptions::default();
        opts.reference_links = true;
        let tbl = Block::Table(Box::new(Table {
            col_specs: vec![ColSpec {
                align: Alignment::AlignDefault,
                width: ColWidth::ColWidthDefault,
            }],
            head: weavon_ast::TableHead {
                attr: Attr::default(),
                rows: vec![Row {
                    attr: Attr::default(),
                    cells: vec![Cell {
                        content: vec![Block::Plain(vec![Inline::link(
                            Attr::default(),
                            vec![],
                            Target::new("http://head", ""),
                        )])],
                        ..Cell::default()
                    }],
                }],
            },
            bodies: vec![TableBody {
                body: vec![Row {
                    attr: Attr::default(),
                    cells: vec![Cell {
                        content: vec![Block::Plain(vec![Inline::link(
                            Attr::default(),
                            vec![],
                            Target::new("http://body", ""),
                        )])],
                        ..Cell::default()
                    }],
                }],
                ..TableBody::default()
            }],
            foot: weavon_ast::TableFoot {
                attr: Attr::default(),
                rows: vec![Row {
                    attr: Attr::default(),
                    cells: vec![Cell {
                        content: vec![Block::Plain(vec![Inline::link(
                            Attr::default(),
                            vec![],
                            Target::new("http://foot", ""),
                        )])],
                        ..Cell::default()
                    }],
                }],
            },
            ..Table::default()
        }));
        assert_eq!(
            render("markdown", document(vec![tbl]), opts),
            "+-------+\n| [][1] |\n+=======+\n| [][3] |\n+=======+\n| [][2] |\n+=======+\n\n  [1]: http://head\n  [2]: http://foot\n  [3]: http://body"
        );
    }
    {
        let mut opts = WriterOptions::default();
        opts.columns = 20;
        let tbl = Block::Table(Box::new(Table {
            col_specs: vec![
                ColSpec {
                    align: Alignment::AlignDefault,
                    width: ColWidth::ColWidth(0.9),
                },
                ColSpec {
                    align: Alignment::AlignDefault,
                    width: ColWidth::ColWidthDefault,
                },
            ],
            bodies: vec![TableBody {
                body: vec![
                    Row {
                        attr: Attr::default(),
                        cells: vec![
                            Cell {
                                content: vec![para("x")],
                                ..Cell::default()
                            },
                            Cell {
                                content: vec![Block::Para(vec![])],
                                ..Cell::default()
                            },
                        ],
                    },
                    Row {
                        attr: Attr::default(),
                        cells: vec![
                            Cell {
                                content: vec![para("y")],
                                ..Cell::default()
                            },
                            Cell {
                                content: vec![],
                                ..Cell::default()
                            },
                        ],
                    },
                ],
                ..TableBody::default()
            }],
            ..Table::default()
        }));
        assert_eq!(
            render("markdown", document(vec![tbl]), opts),
            "+-----------------+--+\n| x               |   |\n+-----------------+--+\n| y               |  |\n+-----------------+--+"
        );
    }

    // 37. Spanned pipe fallback checks simplicity on the flattened grid, not the raw grid.
    {
        let tbl = Block::Table(Box::new(Table {
            col_specs: vec![
                ColSpec {
                    align: Alignment::AlignDefault,
                    width: ColWidth::ColWidthDefault,
                },
                ColSpec {
                    align: Alignment::AlignDefault,
                    width: ColWidth::ColWidthDefault,
                },
            ],
            head: weavon_ast::TableHead {
                attr: Attr::default(),
                rows: vec![
                    Row {
                        attr: Attr::default(),
                        cells: vec![Cell::default(), Cell::default()],
                    },
                    Row {
                        attr: Attr::default(),
                        cells: vec![
                            Cell::default(),
                            Cell {
                                content: vec![Block::BlockQuote(vec![])],
                                ..Cell::default()
                            },
                        ],
                    },
                ],
            },
            bodies: vec![TableBody {
                body: vec![Row {
                    attr: Attr::default(),
                    cells: vec![Cell {
                        col_span: 2,
                        ..Cell::default()
                    }],
                }],
                ..TableBody::default()
            }],
            ..Table::default()
        }));
        assert_eq!(write("markua", vec![tbl]), "[TABLE]");
    }

    // 38. EndOfSection flushes nested inner notes safely at EOF and suppresses inner flushes while flushing before a section header.
    {
        let mut opts = WriterOptions::default();
        opts.reference_location = ReferenceLocation::EndOfSection;
        opts.reference_links = true;
        let before_h2 = document(vec![
            Block::Para(vec![
                Inline::link(
                    Attr::default(),
                    vec![text("lnk")],
                    Target::new("http://lnk", ""),
                ),
                Inline::Note(vec![Block::header(4, Attr::default(), vec![text("H4")])]),
            ]),
            Block::header(2, Attr::default(), vec![text("H2")]),
        ]);
        assert_eq!(
            render("markdown", before_h2, opts.clone()),
            "[lnk][^1]\n\n[^1]:\n    #### H4\n\n  [lnk]: http://lnk\n\n## H2"
        );
        let eof_nested = document(vec![Block::Para(vec![
            Inline::Note(vec![Block::Para(vec![Inline::Note(vec![])])]),
            Inline::Note(vec![Block::header(2, Attr::default(), vec![])]),
        ])]);
        assert_eq!(
            render("commonmark_x", eof_nested, opts),
            "[^1][^2]\n\n[^1]: [^3]\n\n[^2]:\n\n    [^3]:\n\n    ## "
        );
    }

    // 39. BirdTrack uses `prefixed("> ", ...)` so nested contexts (e.g. DefinitionList) align properly.
    assert_eq!(
        write(
            "markdown+lhs",
            vec![Block::DefinitionList(vec![(
                vec![],
                vec![vec![Block::code_block(
                    Attr::new("", vec!["haskell".into(), "literate".into()], vec![]),
                    "x = 1\ny = 2\n".into(),
                )]],
            )])],
        ),
        ": x = 1\n  > y = 2"
    );

    // 40. GitHub alerts separate the `[!KIND]` header from `prefixed("> ", rest_doc)`.
    {
        let mut opts = WriterOptions::default();
        opts.columns = 40;
        let doc = document(vec![Block::div(
            Attr::new("", vec!["warning".into()], vec![]),
            vec![
                Block::div(Attr::new("", vec!["title".into()], vec![]), vec![]),
                Block::Para(vec![
                    Inline::Space,
                    text("beta river alpha stone verylongwordhere 2."),
                ]),
            ],
        )]);
        assert_eq!(
            render("gfm", doc, opts),
            "> [!WARNING]\n>\n> beta river alpha stone verylongwordhere 2."
        );
    }

    // 41. Plain title block preserves trailing LineBreak in `date` under standalone rendering.
    {
        let mut opts = WriterOptions::default();
        opts.template = Some(plain_template());
        let mut meta = weavon_ast::Meta::default();
        meta.0.insert(
            "date".into(),
            weavon_ast::MetaValue::MetaInlines(vec![text("x"), Inline::LineBreak]),
        );
        let doc = Pandoc {
            meta,
            blocks: vec![para("body")],
        };
        assert_eq!(render("plain", doc, opts), "x\n\n\nbody\n");
    }

    // 42. YAML literal block preserves extra trailing blank lines from raw blocks.
    {
        let mut opts = WriterOptions::default();
        opts.template = Some(markdown_template());
        let mut meta = weavon_ast::Meta::default();
        meta.0.insert(
            "DOI".into(),
            weavon_ast::MetaValue::MetaBlocks(vec![Block::raw_block(
                Format::new("latex"),
                "raw\n\n".into(),
            )]),
        );
        let doc = Pandoc {
            meta,
            blocks: vec![],
        };
        assert_eq!(
            render("markdown", doc, opts),
            "---\nDOI: |\n  raw\n\n---\n\n"
        );
    }

    // 43. Plain RawBlock inside Figure ends with `cr()`, not `blankline()`.
    assert_eq!(
        write(
            "plain",
            vec![
                Block::figure(
                    Attr::default(),
                    Caption::default(),
                    vec![Block::raw_block(Format::new("plain"), "<!-- c -->".into())],
                ),
                Block::BulletList(vec![vec![]]),
            ],
        ),
        "<!-- c -->\n- "
    );

    // 44. Wikilink text respects `self.upper` inside SmallCaps.
    assert_eq!(
        write(
            "commonmark_x-raw_html-bracketed_spans+wikilinks_title_after_pipe",
            vec![Block::Para(vec![Inline::SmallCaps(vec![Inline::link(
                Attr::new("", vec!["wikilink".into()], vec![]),
                vec![text("https://e.x/a b")],
                Target::new("mailto:p@e.x", ""),
            )])])],
        ),
        "[[mailto:p@e.x|HTTPS://E.X/A B]]"
    );

    // 45. MMD metadata table appends trailing blankline so HorizontalRule gets 3 dot lines.
    {
        let mut opts = WriterOptions::default();
        opts.template = Some(markdown_template());
        let mut meta = weavon_ast::Meta::default();
        meta.0.insert(
            "author".into(),
            weavon_ast::MetaValue::MetaBlocks(vec![
                Block::Table(Box::new(Table {
                    col_specs: vec![
                        ColSpec {
                            align: Alignment::AlignDefault,
                            width: ColWidth::ColWidthDefault,
                        },
                        ColSpec {
                            align: Alignment::AlignDefault,
                            width: ColWidth::ColWidthDefault,
                        },
                    ],
                    ..Table::default()
                })),
                Block::HorizontalRule,
            ]),
        );
        let doc = Pandoc {
            meta,
            blocks: vec![],
        };
        assert_eq!(
            render("markdown_mmd", doc, opts),
            "author: |     |     |\n  |-----|-----|\n  .\n  .\n  .\n  ------------------------------------------------------------------------\n\n"
        );
    }

    // 46. TOC under EndOfBlock flushes pending metadata notes with clean spacing in both standalone and fragment modes.
    {
        let mut opts = WriterOptions::default();
        opts.table_of_contents = true;
        opts.reference_location = ReferenceLocation::EndOfBlock;
        let mut meta = weavon_ast::Meta::default();
        meta.0.insert(
            "k".into(),
            weavon_ast::MetaValue::MetaInlines(vec![Inline::Note(vec![para("n")])]),
        );
        let doc = Pandoc {
            meta: meta.clone(),
            blocks: vec![Block::header(
                1,
                Attr::new("h", vec![], vec![]),
                vec![text("H")],
            )],
        };
        assert_eq!(render("markdown", doc.clone(), opts.clone()), "# H");
        opts.template = Some(markdown_template());
        assert_eq!(
            render("markdown", doc, opts.clone()),
            "---\nk: \"[^1]\"\n---\n\n- [H](#h){#toc-h}\n\n[^1]: n\n\n# H\n"
        );
        let doc_no_hdr = Pandoc {
            meta,
            blocks: vec![para("p")],
        };
        assert_eq!(
            render("markdown", doc_no_hdr, opts),
            "---\nk: \"[^1]\"\n---\n\n[^1]: n\n\np\n"
        );
    }

    // 47. Markua reference-link image with a note in alt text registers the first-pass marker and writes the second-pass alt.
    {
        let mut opts = WriterOptions::default();
        opts.reference_links = true;
        let doc = document(vec![Block::Para(vec![Inline::image(
            Attr::default(),
            vec![Inline::Note(vec![])],
            Target::new("", ""),
        )])]);
        assert_eq!(
            render("markua", doc, opts),
            "{alt: \"[^2]\"}\n![]()\n\n[^1]:\n\n[^2]:\n\n  [[^1]]:"
        );
    }
}

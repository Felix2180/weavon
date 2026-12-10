use std::io;

use weavon_ast::{Attr, Block, Inline, Pandoc};
use weavon_core::shared::stringify;
use weavon_core::{
    Context, Error, Host, LogMessage, PureHost, Reader, ReaderOptions, Result, Source, Sources,
    Writer, WriterOptions, default_extensions,
};
use weavon_templates::Template;

use crate::{reader, writer};

fn read(input: &str, context: &mut Context) -> Result<Pandoc> {
    read_sources(&Sources::from_text(input), context)
}

fn read_sources(sources: &Sources, context: &mut Context) -> Result<Pandoc> {
    let Some(Reader::Text(reader)) = reader("org") else {
        return Err(weavon_core::Error::App("Missing Org reader.".into()));
    };
    let mut options = ReaderOptions::default();
    options.extensions = default_extensions("org");
    reader.read(sources, &options, context)
}

fn write(doc: &Pandoc, options: &WriterOptions, context: &mut Context) -> Result<String> {
    let Some(Writer::Text(writer)) = writer("org") else {
        return Err(weavon_core::Error::App("Missing Org writer.".into()));
    };
    assert!(writer.renders_template());
    writer
        .write(doc, options, context)
        .map(weavon_ast::Text::into_string)
}

#[test]
fn headings_tables_and_figures() -> Result<()> {
    let input = "#+TITLE: Example\n* TODO Heading :tag:\n:PROPERTIES:\n:CUSTOM_ID: chosen\n:END:\n\n#+caption: Picture\n[[file:p.png]]\n\n| a | b |\n|---+---|\n| 1 | 2 |";
    let doc = read(input, &mut Context::pure())?;
    assert_eq!(doc.blocks.len(), 3);
    assert!(
        matches!(&doc.blocks[0], Block::Header(b) if b.0 == 1 && b.1.id == "chosen" && stringify(&b.2) == "TODO Heading tag")
    );
    assert!(matches!(&doc.blocks[1], Block::Figure(b) if b.1.long.len() == 1));
    assert!(
        matches!(&doc.blocks[2], Block::Table(table) if table.head.rows.len() == 1 && table.bodies[0].body[0].cells.len() == 2)
    );
    assert!(doc.meta.get("title").is_some());
    Ok(())
}

#[test]
fn macro_cycles_and_growth_are_bounded() -> Result<()> {
    let mut context = Context::pure();
    let doc = read(
        "#+macro: a {{{b}}}\n#+macro: b {{{a}}}\n{{{a}}}",
        &mut context,
    )?;
    assert!(matches!(doc.blocks.as_slice(), [Block::Para(text)] if stringify(text) == "{{{b}}}"));
    let input = "#+macro: double $1$1\n{{{double(123456789)}}}";
    context.limits.max_input_size = input.len() as u64 + 10;
    assert!(read(input, &mut context).is_err());
    Ok(())
}

#[test]
fn include_expansion_uses_a_budget_based_on_source_size() -> Result<()> {
    let mut host = PureHost::default();
    host.files.insert("chapter.org".into(), vec![b'x'; 2 << 20]);
    let mut context = Context::new(Box::new(host));
    let doc = read("#+include: \"chapter.org\"\n\nAfter", &mut context)?;
    assert!(matches!(doc.blocks.as_slice(), [Block::Para(text)] if stringify(text) == "After"));
    Ok(())
}

#[test]
fn include_cycles_use_the_host_and_stop() -> Result<()> {
    let mut host = PureHost::default();
    host.files.insert(
        "dir/b.org".into(),
        b"second\n\n#+include: \"./a.org\"\n".to_vec(),
    );
    host.files.insert(
        "dir/a.org".into(),
        b"first\n\n#+include: \"b.org\"".to_vec(),
    );
    let mut context = Context::new(Box::new(host));
    let source = Sources(vec![Source {
        name: "dir/a.org".into(),
        text: "first\n\n#+include: \"b.org\"".into(),
    }]);
    let doc = read_sources(&source, &mut context)?;
    assert_eq!(
        doc.blocks,
        vec![
            Block::Para(vec![Inline::Str("first".into())]),
            Block::Para(vec![Inline::Str("second".into())])
        ]
    );
    Ok(())
}

#[test]
fn input_and_table_limits_apply_across_the_document() {
    let mut context = Context::pure();
    context.limits.max_input_size = 4;
    assert!(read("words", &mut context).is_err());
    context.limits.max_input_size = 1024;
    context.limits.max_table_cells = 7;
    assert!(read("| a | b |\n\n| c | d |", &mut context).is_err());
}

#[test]
fn nested_content_stays_within_a_two_mib_stack() -> std::thread::Result<()> {
    std::thread::Builder::new()
        .stack_size(2 * 1024 * 1024)
        .spawn(|| {
            let mut context = Context::pure();
            let mut options = WriterOptions::default();
            options.extensions = default_extensions("org");
            for depth in [12, 24, 44, 400] {
                let names = (0..depth).map(|i| format!("quote{i}")).collect::<Vec<_>>();
                let mut input = String::new();
                for name in &names {
                    input.push_str(&format!("#+begin_{name}\n"));
                }
                input.push_str("base^{x}\n");
                for name in names.iter().rev() {
                    input.push_str(&format!("#+end_{name}\n"));
                }
                assert_eq!(read(&input, &mut context).is_ok(), depth + 2 < 48);

                let mut input = String::from("See [fn:n0].\n\n");
                for i in 0..depth {
                    input.push_str(&format!("[fn:n{i}] Note [fn:n{}].\n", i + 1));
                }
                assert_eq!(read(&input, &mut context).is_ok(), depth * 2 + 1 < 48);

                let mut inline = Inline::Str("text".into());
                for i in 0..depth {
                    inline = if i % 2 == 0 {
                        Inline::Strong(vec![inline])
                    } else {
                        Inline::Note(vec![Block::Para(vec![inline])])
                    };
                }
                let doc = Pandoc {
                    blocks: vec![Block::Plain(vec![inline])],
                    ..Pandoc::default()
                };
                assert_eq!(
                    write(&doc, &options, &mut context).is_ok(),
                    depth + depth / 2 + 1 < 48
                );

                let input = format!("{}x{}", "^{".repeat(depth), "}".repeat(depth));
                let input = format!("base{input}");
                assert_eq!(read(&input, &mut context).is_ok(), depth < 48);

                let mut blocks = vec![Block::Plain(vec![Inline::Str("text".into())])];
                for _ in 0..depth {
                    blocks = vec![Block::div(Attr::default(), blocks)];
                }
                let doc = Pandoc {
                    blocks,
                    ..Pandoc::default()
                };
                assert_eq!(write(&doc, &options, &mut context).is_ok(), depth < 48);
            }
        })
        .map_err(|err| Box::new(err) as Box<dyn std::any::Any + Send>)?
        .join()
}

#[test]
fn standalone_template_and_notes() -> std::result::Result<(), Box<dyn std::error::Error>> {
    let mut context = Context::pure();
    let doc = read(
        "#+TITLE: Example\n\nBody[fn:a].\n\n[fn:a] Note.",
        &mut context,
    )?;
    let mut options = WriterOptions::default();
    options.extensions = default_extensions("org");
    let template = weavon_data::default_template("org")
        .ok_or_else(|| io::Error::other("Missing Org template."))?;
    options.template = Some(Template::compile(
        "default.org",
        template,
        32,
        &mut |path| Err(io::Error::other(format!("Missing partial {path}."))),
    )?);
    let result = write(&doc, &options, &mut context)?;
    assert_eq!(result, "#+title: Example\n\nBody[fn:1].\n\n[fn:1] Note.\n");
    Ok(())
}

#[test]
fn export_options_apply_in_source_order() -> Result<()> {
    let input = r#"a_b \alpha

#+options: ^:nil e:nil tex:nil
a_b \alpha \textbf{hidden}

#+options: ^:t tex:verbatim
a_b \textbf{shown}
"#;
    let doc = read(input, &mut Context::pure())?;
    assert!(
        matches!(&doc.blocks[0], Block::Para(text) if matches!(text.as_slice(), [
        Inline::Str(base), Inline::Subscript(_), Inline::Space, Inline::Str(alpha),
    ] if base == "a" && alpha == "α"))
    );
    assert!(matches!(&doc.blocks[1], Block::Para(text) if stringify(text) == r"a_b \alpha"));
    assert!(
        matches!(&doc.blocks[2], Block::Para(text) if matches!(text.as_slice(), [
        Inline::Str(base), Inline::Subscript(_), Inline::Space, Inline::Str(command),
    ] if base == "a" && command == r"\textbf{shown}"))
    );
    Ok(())
}

#[test]
fn inline_footnote_labels_can_follow_references() -> Result<()> {
    let doc = read(
        "Before [fn:x] [fn:x: *bold* and ~code~] [fn:x].",
        &mut Context::pure(),
    )?;
    let [Block::Para(text)] = doc.blocks.as_slice() else {
        return Err(weavon_core::Error::App("Expected one paragraph.".into()));
    };
    let notes = text
        .iter()
        .filter_map(|inline| match inline {
            Inline::Note(note) => Some(note),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(notes.len(), 3);
    assert_eq!(notes[0], notes[1]);
    assert_eq!(notes[1], notes[2]);
    assert!(matches!(notes[0].as_slice(), [Block::Para(text)] if
        matches!(text.first(), Some(Inline::Strong(_)))
        && matches!(text.last(), Some(Inline::Str(code)) if code == "~code~")));
    Ok(())
}

#[test]
fn include_byte_limit_applies_before_line_slicing() -> Result<()> {
    let mut host = PureHost::default();
    host.files
        .insert("one".into(), b"line one\nline two\nline three\n".to_vec());
    let mut context = Context::new(Box::new(host));
    let input = "#+include: \"one\" src text :lines \"2-3\"";
    let doc = read(input, &mut context)?;
    assert!(matches!(doc.blocks.as_slice(), [Block::CodeBlock(b)] if
        b.0.classes == ["text"] && b.1 == "line two\n"));
    context.limits.max_input_size = input.len() as u64 + 10;
    assert!(read(input, &mut context)?.blocks.is_empty());
    Ok(())
}

#[test]
fn writer_limits_multiline_table_projection() -> Result<()> {
    use weavon_ast::{Cell, ColSpec, Row, Table, TableBody};

    let lines = vec![
        Block::Para(vec![Inline::Str("First.".into())]),
        Block::Para(vec![Inline::Str("Second.".into())]),
    ];
    let table = Table {
        col_specs: vec![ColSpec::default()],
        bodies: vec![TableBody {
            body: vec![Row {
                cells: vec![Cell {
                    content: lines,
                    ..Cell::default()
                }],
                ..Row::default()
            }],
            ..TableBody::default()
        }],
        ..Table::default()
    };
    let doc = Pandoc {
        blocks: vec![Block::Table(Box::new(table))],
        ..Pandoc::default()
    };
    let mut context = Context::pure();
    context.limits.max_table_cells = 3;
    assert!(write(&doc, &WriterOptions::default(), &mut context).is_err());
    Ok(())
}

#[test]
fn link_expansion_charges_encoded_bytes_before_allocation() -> Result<()> {
    let input = "#+link: a https://x/%h%h\n[[a:é][A]] [[a:é][B]]";
    let mut context = Context::pure();
    let destination = "https://x/%C3%A9%h";
    context.limits.max_input_size = (input.len() + destination.len() * 2) as u64;
    let doc = read(input, &mut context)?;
    assert!(matches!(doc.blocks.as_slice(), [Block::Para(text)] if
        matches!(text.as_slice(), [Inline::Link(a), Inline::Space, Inline::Link(b)]
        if a.2.url == destination && b.2.url == destination)));
    context.limits.max_input_size -= 1;
    assert!(matches!(read(input, &mut context), Err(Error::Parse(_))));
    Ok(())
}

#[test]
fn oversized_includes_exhaust_the_budget_and_skip_repeated_reads() -> Result<()> {
    use std::sync::{Arc, Mutex};

    struct CountingHost(Arc<Mutex<Vec<String>>>);

    impl Host for CountingHost {
        fn read_file_limited(&mut self, path: &str, max_bytes: usize) -> io::Result<Vec<u8>> {
            self.0.lock().unwrap().push(path.into());
            match path {
                "dir/one" => Err(io::ErrorKind::NotFound.into()),
                "one" if max_bytes == 10 => Err(io::ErrorKind::FileTooLarge.into()),
                "other" => Err(io::Error::other("Host read failure.")),
                _ => Err(io::ErrorKind::NotFound.into()),
            }
        }
    }

    let reads = Arc::new(Mutex::new(Vec::new()));
    let mut context = Context::new(Box::new(CountingHost(reads.clone())));
    context.state.resource_path = vec!["./dir/.".into(), "dir".into()];
    let input = "#+include: \"one\" src text\n#+include: \"one\" src text";
    context.limits.max_input_size = input.len() as u64 + 10;
    assert!(read(input, &mut context)?.blocks.is_empty());
    assert_eq!(*reads.lock().unwrap(), ["dir/one", "one"]);
    assert!(context.log().is_empty());

    assert!(matches!(
        read("#+include: \"other\" src text", &mut context),
        Err(Error::App(message)) if message.contains("Host read failure.")
    ));
    Ok(())
}

#[test]
fn invalid_and_missing_includes_warn_and_keep_literal_blocks() -> Result<()> {
    use weavon_ast::Format;

    let mut host = PureHost::default();
    host.files
        .insert("invalid".into(), vec![b'a', 0xff, b'b', b'\n']);
    let mut context = Context::new(Box::new(host));
    let doc = read(
        "#+include: \"absent\" src sh\n#+include: \"invalid\" example\n#+include: \"invalid\" export html\n#+include: \"invalid\"",
        &mut context,
    )?;
    assert_eq!(
        doc.blocks,
        [
            Block::code_block(
                Attr::new("", vec!["sh".into()], vec![]),
                weavon_ast::Text::default()
            ),
            Block::code_block(Attr::default(), weavon_ast::Text::default()),
            Block::raw_block(Format::new("html"), weavon_ast::Text::default()),
        ]
    );
    assert_eq!(context.log().len(), 4);
    assert!(
        context
            .log()
            .iter()
            .all(|message| matches!(message, LogMessage::CouldNotLoadIncludeFile(_, _)))
    );
    Ok(())
}

#[test]
fn padded_table_output_has_a_cumulative_byte_limit() -> Result<()> {
    let mut context = Context::pure();
    let doc = read("| wide |\n| x |\n| x |", &mut context)?;
    let options = WriterOptions::default();
    const TABLE: &str = "| wide |\n| x    |\n| x    |\n";
    context.limits.max_input_size = TABLE.len() as u64;
    assert_eq!(write(&doc, &options, &mut context)?, TABLE);
    context.limits.max_input_size -= 1;
    assert!(matches!(
        write(&doc, &options, &mut context),
        Err(Error::Parse(_))
    ));

    let mut twice = doc.clone();
    twice.blocks.extend(doc.blocks);
    context.limits.max_input_size = TABLE.len() as u64;
    assert!(matches!(
        write(&twice, &options, &mut context),
        Err(Error::Parse(_))
    ));
    let mut context = Context::pure();
    let narrow_and_wide = format!("| {} |\n{}", "x".repeat(100_000), "| y |\n".repeat(1_000));
    let large = read(&narrow_and_wide, &mut context)?;
    assert!(matches!(
        write(&large, &options, &mut context),
        Err(Error::Parse(_))
    ));
    Ok(())
}

#[test]
fn ragged_table_charges_only_retained_cells() -> Result<()> {
    let mut context = Context::pure();
    context.limits.max_table_cells = 3;
    let input = format!("| <r> |\n| a |\n| b {}|", "|discarded".repeat(10_000));
    let doc = read(&input, &mut context)?;
    assert!(matches!(doc.blocks.as_slice(), [Block::Table(table)] if
        table.col_specs.len() == 1 && table.bodies[0].body.len() == 2
        && table.bodies[0].body.iter().all(|row| row.cells.len() == 1)));
    context.limits.max_table_cells -= 1;
    assert!(matches!(read(&input, &mut context), Err(Error::Parse(_))));
    Ok(())
}

/// Runs one text writer of `weavon-native` or this crate.
fn run_writer(name: &str, doc: &Pandoc, options: &WriterOptions) -> Result<String> {
    let writer = if name == "native" {
        weavon_native::writer(name)
    } else {
        writer(name)
    };
    let Some(Writer::Text(writer)) = writer else {
        return Err(Error::App(format!("Missing writer {name}.").into()));
    };
    writer
        .write(doc, options, &mut Context::pure())
        .map(weavon_ast::Text::into_string)
}

#[test]
fn reader_matches_the_oracle_cases() -> Result<()> {
    let mut failures = Vec::new();
    for (name, input, expected) in crate::oracle_cases::READER {
        let Some(Reader::Text(reader)) = reader("org") else {
            return Err(Error::App("Missing Org reader.".into()));
        };
        let mut options = ReaderOptions::default();
        options.extensions = default_extensions("org");
        options.columns = 72;
        let doc = reader.read(&Sources::from_text(*input), &options, &mut Context::pure())?;
        let native = run_writer("native", &doc, &WriterOptions::default())?;
        // The command line adds the final line break.
        if native.trim_end() != expected.trim_end() {
            failures.push(format!(
                "{name}\n--- expected\n{expected}--- actual\n{native}"
            ));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    Ok(())
}

#[test]
fn writer_matches_the_oracle_cases() -> std::result::Result<(), Box<dyn std::error::Error>> {
    let mut failures = Vec::new();
    for (name, format, args, input, expected) in crate::oracle_cases::WRITER {
        let Some(Reader::Text(native)) = weavon_native::reader("native") else {
            return Err(io::Error::other("Missing native reader.").into());
        };
        let doc = native.read(
            &Sources::from_text(*input),
            &ReaderOptions::default(),
            &mut Context::pure(),
        )?;
        let mut options = WriterOptions::default();
        options.extensions = weavon_core::FormatSpec::parse(format).extensions()?;
        for arg in *args {
            if let Some(columns) = arg.strip_prefix("--columns=") {
                options.columns = columns.parse()?;
            } else if *arg == "-s" {
                let template = weavon_data::default_template("org")
                    .ok_or_else(|| io::Error::other("Missing Org template."))?;
                options.template = Some(Template::compile(
                    "default.org",
                    template,
                    32,
                    &mut |path| Err(io::Error::other(format!("Missing partial {path}."))),
                )?);
            }
        }
        let org = run_writer("org", &doc, &options)?;
        if org.trim_end() != expected.trim_end() {
            failures.push(format!("{name}\n--- expected\n{expected}--- actual\n{org}"));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    Ok(())
}

#[test]
fn abstract_block_goes_to_the_metadata() -> Result<()> {
    let doc = read(
        "#+begin_abstract\nShort /summary/.\n#+end_abstract\n\n#+BEGIN_ABSTRACT\nKept.\n#+END_ABSTRACT",
        &mut Context::pure(),
    )?;
    assert!(matches!(
        doc.meta.get("abstract"),
        Some(weavon_ast::MetaValue::MetaBlocks(blocks)) if matches!(blocks.as_slice(), [Block::Para(_)])
    ));
    assert!(matches!(doc.blocks.as_slice(), [Block::Div(b)] if b.0.classes == ["ABSTRACT"]));
    Ok(())
}

#[test]
fn grid_tables_and_list_blocks_respect_the_limits() {
    let row = "+---+---+\n| a | b |\n";
    let mut context = Context::pure();
    // The column count is charged once more for the border line.
    context.limits.max_table_cells = 8;
    assert!(read(&format!("{}+---+---+\n", row.repeat(3)), &mut context).is_ok());
    assert!(read(&format!("{}+---+---+\n", row.repeat(4)), &mut context).is_err());
    let mut context = Context::pure();
    context.limits.max_nesting_depth = 8;
    let nested = (0..12)
        .map(|level| format!("{}- item\n", "  ".repeat(level)))
        .collect::<String>();
    assert!(read(&nested, &mut context).is_err());
}

#[test]
fn paragraphs_stop_at_grid_borders() -> Result<()> {
    let doc = read(
        "text\n+---+---+\n| a | b |\n+---+---+\n",
        &mut Context::pure(),
    )?;
    assert!(matches!(
        doc.blocks.as_slice(),
        [Block::Para(text), Block::Table(table)]
            if stringify(text) == "text" && table.col_specs.len() == 2
    ));
    let doc = read("text\n+-+x\n", &mut Context::pure())?;
    assert!(matches!(
        doc.blocks.as_slice(),
        [Block::Para(_), Block::Para(_)]
    ));
    let doc = read("text\n+=+\n", &mut Context::pure())?;
    assert!(matches!(doc.blocks.as_slice(), [Block::Para(_)]));
    Ok(())
}

#[test]
fn grid_cells_keep_text_after_a_leading_no_break_space() -> Result<()> {
    let doc = read("+---+\n|\u{a0}a |\n+---+\n", &mut Context::pure())?;
    let [Block::Table(table)] = doc.blocks.as_slice() else {
        panic!("Expected a table: {doc:?}");
    };
    let [Block::Plain(text)] = table.bodies[0].body[0].cells[0].content.as_slice() else {
        panic!("Expected one plain cell: {table:?}");
    };
    assert_eq!(stringify(text), "a");
    Ok(())
}

#[test]
fn locator_labels_use_a_normal_space() -> Result<()> {
    let cite = |suffix: Vec<Inline>| {
        Inline::cite(
            vec![weavon_ast::Citation {
                id: "k".into(),
                prefix: Vec::new(),
                suffix,
                mode: weavon_ast::CitationMode::NormalCitation,
                note_num: 0,
                hash: 0,
            }],
            Vec::new(),
        )
    };
    let doc = Pandoc {
        meta: weavon_ast::Meta::default(),
        blocks: vec![Block::Para(vec![
            cite(vec![Inline::Str("p.\u{a0}12".into())]),
            Inline::Space,
            cite(vec![
                Inline::Str(",".into()),
                Inline::Space,
                Inline::Str("p.\u{a0}12".into()),
            ]),
            Inline::Space,
            cite(vec![Inline::Space, Inline::Str("p.\u{a0}12".into())]),
            Inline::Space,
            cite(vec![Inline::Str("a\u{a0}b".into())]),
        ])],
    };
    let mut options = WriterOptions::default();
    options.extensions = default_extensions("org");
    assert_eq!(
        write(&doc, &options, &mut Context::pure())?,
        "[cite:@k p. 12] [cite:@k p. 12] [cite:@k p. 12] [cite:@k , a\u{a0}b]\n"
    );
    Ok(())
}

#[test]
fn table_caption_footnote_numbers_before_table_cell_footnotes() -> Result<()> {
    use weavon_ast::{
        Alignment, Attr, Caption, Cell, ColSpec, ColWidth, Row, Table, TableBody, TableFoot,
        TableHead,
    };

    let note = |text: &str| Inline::Note(vec![Block::Para(vec![Inline::Str(text.into())])]);
    let cell = |inlines| Cell {
        attr: Attr::default(),
        align: Alignment::AlignDefault,
        row_span: 1,
        col_span: 1,
        content: vec![Block::Plain(inlines)],
    };
    let table = Table {
        attr: Attr::default(),
        caption: Caption {
            short: None,
            long: vec![Block::Plain(vec![
                Inline::Str("Table".into()),
                Inline::Space,
                Inline::Str("caption".into()),
                note("cap note"),
            ])],
        },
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
        head: TableHead {
            attr: Attr::default(),
            rows: vec![Row {
                attr: Attr::default(),
                cells: vec![
                    cell(vec![Inline::Str("A".into())]),
                    cell(vec![Inline::Str("B".into())]),
                ],
            }],
        },
        bodies: vec![TableBody {
            attr: Attr::default(),
            row_head_columns: 0,
            head: Vec::new(),
            body: vec![Row {
                attr: Attr::default(),
                cells: vec![
                    cell(vec![Inline::Str("cell".into()), note("cell note")]),
                    cell(vec![Inline::Str("x".into())]),
                ],
            }],
        }],
        foot: TableFoot::default(),
    };
    let doc = Pandoc {
        meta: weavon_ast::Meta::default(),
        blocks: vec![Block::Table(Box::new(table))],
    };
    let mut options = WriterOptions::default();
    options.extensions = default_extensions("org");
    let output = write(&doc, &options, &mut Context::pure())?;
    assert_eq!(
        output,
        concat!(
            "| A          | B |\n",
            "|------------+---|\n",
            "| cell[fn:2] | x |\n",
            "#+caption: Table caption[fn:1]\n\n",
            "[fn:1] cap note\n\n",
            "[fn:2] cell note\n",
        )
    );
    Ok(())
}

#[test]
fn footnote_ends_after_begin_end_block_followed_by_blank_line() -> Result<()> {
    for (begin, body, end) in [
        ("#+BEGIN_EXAMPLE", "ex", "#+END_EXAMPLE"),
        ("#+BEGIN_SRC python", "x = 1", "#+END_SRC"),
        ("#+BEGIN_QUOTE", "q", "#+END_QUOTE"),
        ("#+BEGIN_CENTER", "c", "#+END_CENTER"),
    ] {
        let input =
            format!("Text [fn:1]\n\n[fn:1] footnote\n\n{begin}\n{body}\n{end}\n\nafter para\n");
        let doc = read(&input, &mut Context::pure())?;
        assert_eq!(doc.blocks.len(), 2, "for {begin}: {:?}", doc.blocks);
        assert!(
            matches!(&doc.blocks[1], Block::Para(inlines) if stringify(inlines) == "after para"),
            "after para should stay outside footnote for {begin}: {:?}",
            doc.blocks
        );
        let Block::Para(first) = &doc.blocks[0] else {
            return Err(weavon_core::Error::App("Expected first paragraph.".into()));
        };
        let Some(Inline::Note(note_blocks)) = first.last() else {
            return Err(weavon_core::Error::App("Expected note inline.".into()));
        };
        assert_eq!(note_blocks.len(), 2, "for {begin}: {note_blocks:?}");
    }

    // Without a blank line after #+END_EXAMPLE, following text stays in the footnote.
    let tight =
        "Text [fn:1]\n\n[fn:1] footnote\n\n#+BEGIN_EXAMPLE\nex\n#+END_EXAMPLE\nstill note\n";
    let doc = read(tight, &mut Context::pure())?;
    assert_eq!(doc.blocks.len(), 1, "{:?}", doc.blocks);

    // Multi-paragraph footnotes still span a single blank line and stop at two blank lines.
    let multi = "Text [fn:1]\n\n[fn:1] p1\n\np2\n\n\nafter para\n";
    let doc = read(multi, &mut Context::pure())?;
    assert_eq!(doc.blocks.len(), 2, "{:?}", doc.blocks);
    assert!(matches!(&doc.blocks[1], Block::Para(inlines) if stringify(inlines) == "after para"));
    Ok(())
}

#[test]
fn block_after_a_nested_list_belongs_to_its_last_item() -> Result<()> {
    // Returns the list depth of the first code block or quote, and the blocks
    // of the item that holds it.
    fn owner(blocks: &[Block], depth: usize) -> Option<(usize, &[Block])> {
        for block in blocks {
            if matches!(block, Block::CodeBlock(..) | Block::BlockQuote(_)) {
                return Some((depth, blocks));
            }
            let items = match block {
                Block::BulletList(items) => items,
                Block::OrderedList(list) => &list.1,
                _ => continue,
            };
            if let Some(found) = items.iter().find_map(|item| owner(item, depth + 1)) {
                return Some(found);
            }
        }
        None
    }
    let src = "#+begin_src\n{0}x\n{0}#+end_src";
    let block = |indent: &str| format!("{indent}{}", src.replace("{0}", indent));
    for (input, depth, first) in [
        (format!("- a\n  - b\n{}\n- d", block("  ")), 2, "b"),
        (format!("- a\n  - b\n\n{}\n- d", block("  ")), 2, "b"),
        (format!("- a\n  - b\n{}\n- d", block("   ")), 2, "b"),
        (format!("- a\n  - b\n{}\n- d", block(" ")), 1, "a"),
        (format!("- a\n  - b\n    - c\n{}", block("   ")), 3, "c"),
        (format!("- a\n  - b\n    - c\n{}", block(" ")), 1, "a"),
        (format!("- a\n  - b\n      - c\n{}", block("  ")), 2, "b"),
        (format!("1. a\n   - b\n{}\n2. d", block("   ")), 2, "b"),
        (format!("1. a\n   - b\n{}\n2. d", block("  ")), 1, "a"),
        (
            format!("- a\n  - b\n  #+name: n\n{}\n- d", block("  ")),
            2,
            "b",
        ),
        (
            "- a\n  1. b\n  #+begin_quote\n  q\n  #+end_quote\n- d".into(),
            2,
            "b",
        ),
        ("- a\n  - b\n  : x\n- d".into(), 1, "a"),
        (
            "- a\n  - b\n  c\n  #+begin_src\n  x\n  #+end_src".into(),
            1,
            "a",
        ),
    ] {
        let doc = read(&input, &mut Context::pure())?;
        let Some((found, item)) = owner(&doc.blocks, 0) else {
            return Err(Error::App(format!("No block in {input:?}.").into()));
        };
        assert_eq!(found, depth, "{input:?}: {:?}", doc.blocks);
        assert!(
            matches!(item.first(), Some(Block::Para(text) | Block::Plain(text)) if stringify(text) == first),
            "{input:?}: {:?}",
            doc.blocks
        );
        if depth > 1 {
            // A block directly after the item's paragraph makes the nested
            // list loose; a nested list in between keeps it tight.
            let has_nested = matches!(
                item.get(1),
                Some(Block::BulletList(_) | Block::OrderedList(_) | Block::DefinitionList(_))
            );
            assert!(
                matches!(item.first(), Some(Block::Para(_))) != has_nested,
                "{input:?}: {:?}",
                doc.blocks
            );
        }
    }
    let doc = read(
        "- a\n  - b\n  #+begin_src\n  x\n  #+end_src\n  - e\n- d",
        &mut Context::pure(),
    )?;
    assert!(
        matches!(
            doc.blocks.as_slice(),
            [Block::BulletList(items)]
                if matches!(items[0].as_slice(), [_, Block::BulletList(nested)]
                    if nested.len() == 2 && matches!(nested[0].as_slice(), [_, Block::CodeBlock(..)]))
        ),
        "{:?}",
        doc.blocks
    );
    Ok(())
}

#[test]
fn silent_block_after_nested_list_keeps_tightness() -> Result<()> {
    fn deepest_item_first(blocks: &[Block]) -> Option<&Block> {
        match blocks {
            [Block::BulletList(items), ..] => items.first().and_then(|item| {
                item.iter()
                    .find(|b| matches!(b, Block::BulletList(_) | Block::OrderedList(_)))
                    .and_then(|sub| deepest_item_first(std::slice::from_ref(sub)))
                    .or_else(|| item.first())
            }),
            [Block::OrderedList(list), ..] => list.1.first().and_then(|item| {
                item.iter()
                    .find(|b| matches!(b, Block::BulletList(_) | Block::OrderedList(_)))
                    .and_then(|sub| deepest_item_first(std::slice::from_ref(sub)))
                    .or_else(|| item.first())
            }),
            _ => None,
        }
    }
    for input in [
        "- a\n\n  - b\n\n  #+begin_comment\n  x\n  #+end_comment\n",
        "- a\n\n  - b\n\n  #+begin_abstract\n  x\n  #+end_abstract\n",
        "- a\n\n  - b\n\n  #+begin_src python :exports none\n  x\n  #+end_src\n",
        "- a\n\n  - b\n\n  #+begin_src python :exports results\n  x\n  #+end_src\n",
        "1. a\n\n   1. b\n\n   #+begin_comment\n   x\n   #+end_comment\n",
        "- [ ] a\n\n  - [X] b\n\n  #+begin_comment\n  x\n  #+end_comment\n",
        "- a\n\n  - b\n\n    - c\n\n    #+begin_comment\n    x\n    #+end_comment\n",
        "- a\r\n\r\n  - b\r\n\r\n  #+begin_comment\r\n  x\r\n  #+end_comment\r\n",
    ] {
        let doc = read(input, &mut Context::pure())?;
        assert!(
            matches!(deepest_item_first(&doc.blocks), Some(Block::Plain(_))),
            "{input:?}: {:?}",
            doc.blocks
        );
    }
    // A nested definition item with two paragraphs keeps its trailing Para
    // when a silent block follows after a blank line.
    let def_doc = read(
        "- a\n\n  - term :: p1\n\n    p2\n\n  #+begin_comment\n  x\n  #+end_comment\n",
        &mut Context::pure(),
    )?;
    assert!(
        matches!(
            def_doc.blocks.as_slice(),
            [Block::BulletList(items)]
                if matches!(
                    items[0].as_slice(),
                    [Block::Para(_), Block::DefinitionList(defs)]
                        if matches!(defs[0].1[0].as_slice(), [Block::Para(_), Block::Para(_)])
                )
        ),
        "{:?}",
        def_doc.blocks
    );
    // A silent block followed by another item in the same nested list keeps
    // both items in one loose list.
    let next_doc = read(
        "- a\n  - b\n\n  #+begin_comment\n  x\n  #+end_comment\n\n  - e\n",
        &mut Context::pure(),
    )?;
    assert!(
        matches!(
            next_doc.blocks.as_slice(),
            [Block::BulletList(items)]
                if matches!(
                    items[0].as_slice(),
                    [_, Block::BulletList(nested)]
                        if nested.len() == 2
                            && matches!(nested[0].as_slice(), [Block::Para(_)])
                            && matches!(nested[1].as_slice(), [Block::Para(_)])
                )
        ),
        "{:?}",
        next_doc.blocks
    );
    Ok(())
}

#[test]
fn table_line_after_a_nested_list_starts_a_paragraph() -> Result<()> {
    // Describes the blocks of the first item after its nested list. Whether
    // a paragraph is `Para` or `Plain` depends on list tightness, so both
    // read as `text`.
    fn after_nested(blocks: &[Block]) -> Vec<String> {
        let items = match blocks {
            [Block::BulletList(items), ..] => items,
            [Block::OrderedList(list), ..] => &list.1,
            [Block::BlockQuote(blocks)] => return after_nested(blocks),
            _ => return vec![format!("{blocks:?}")],
        };
        let item = items.first().map_or(&[][..], Vec::as_slice);
        let start = item
            .iter()
            .position(|block| {
                matches!(
                    block,
                    Block::BulletList(_) | Block::OrderedList(_) | Block::DefinitionList(_)
                )
            })
            .map_or(item.len(), |index| index + 1);
        item[start..]
            .iter()
            .map(|block| match block {
                Block::Para(text) | Block::Plain(text) => format!("text {}", stringify(text)),
                Block::Table(table) => format!("table {}", table.attr.id),
                Block::RawBlock(raw) => format!("raw {}", raw.1),
                Block::BulletList(_) => "list".into(),
                other => format!("{other:?}"),
            })
            .collect()
    }
    for (input, expected) in [
        ("- a\n  - b\n  | t |\n- d", &["text | t |"][..]),
        ("- a\n  - b\n\n  | t |\n- d", &["text | t |"]),
        (
            "- a\n  - b\n  | t |\n  | u |\n- d",
            &["text | t |", "table "],
        ),
        ("- a\n  - b\n  | t |\n  c\n- d", &["text | t | c"]),
        ("- a\n  - b\n  |t\n- d", &["text |t"]),
        ("- a\n  - b\n    - c\n  | t |\n- d", &["text | t |"]),
        ("1. a\n   - b\n   | t |\n2. d", &["text | t |"]),
        ("- a\n  1. b\n  | t |\n- d", &["text | t |"]),
        ("- a\n  - b :: c\n  | t |\n- d", &["text | t |"]),
        (
            "- a\n  - b\n  | t |\n  - c\n  | u |\n- d",
            &["text | t |", "list", "text | u |"],
        ),
        (
            "- a\n  - b\n  #+name: x\n  | t |\n- d",
            &["raw #+name: x", "table "],
        ),
        (
            "- a\n  - b\n  #+name: x\n  #+name: y\n  | t |\n- d",
            &["raw #+name: x", "table y"],
        ),
        (
            "- a\n  - b\n  #+name: x\n  c\n- d",
            &["raw #+name: x", "text c"],
        ),
        (
            "#+begin_quote\n- a\n  - b\n  | t |\n#+end_quote",
            &["text | t |"],
        ),
        // A paragraph, a fixed-width line or a rule in between, or a nested
        // list that is not in a bullet or ordered list item, keeps the table.
        ("- a\n  - b\n  c\n\n  | t |\n- d", &["text c", "table "]),
        (
            "- a\n  - b\n  : y\n  | t |\n- d",
            &[
                "CodeBlock((Attr { id: \"\", classes: [], attributes: [] }, \"y\\n\"))",
                "table ",
            ],
        ),
        (
            "- a\n  - b\n  -----\n  | t |\n- d",
            &["HorizontalRule", "table "],
        ),
    ] {
        let doc = read(input, &mut Context::pure())?;
        assert_eq!(after_nested(&doc.blocks), expected, "{input:?}");
    }
    let doc = read("- a :: x\n  - b\n  | t |\n- d", &mut Context::pure())?;
    assert!(
        matches!(
            doc.blocks.first(),
            Some(Block::DefinitionList(items))
                if matches!(items[0].1[0].as_slice(), [_, Block::BulletList(_), Block::Table(_)])
        ),
        "{:?}",
        doc.blocks
    );
    Ok(())
}

#[test]
fn footnote_referenced_in_list_keeps_table_after_definition_nested_list() -> Result<()> {
    for (input, expected_id) in [
        ("- a[fn:1]\n\n[fn:1] - k :: v\n\n  - b\n  | t |\n", ""),
        (
            "- a[fn:1]\n\n[fn:1] - k :: v\n\n  - b\n  #+name: x\n  | t |\n",
            "x",
        ),
    ] {
        let doc = read(input, &mut Context::pure())?;
        let Some(Block::BulletList(items)) = doc.blocks.first() else {
            return Err(Error::App(
                format!("Expected bullet list for {input:?}").into(),
            ));
        };
        let Some(Block::Plain(inlines) | Block::Para(inlines)) = items[0].first() else {
            return Err(Error::App(
                format!("Expected text in item for {input:?}").into(),
            ));
        };
        let Some(Inline::Note(note)) = inlines
            .iter()
            .find(|inline| matches!(inline, Inline::Note(_)))
        else {
            return Err(Error::App(
                format!("Expected footnote for {input:?}").into(),
            ));
        };
        assert!(
            matches!(
                note.as_slice(),
                [Block::DefinitionList(defs)]
                    if matches!(
                        defs[0].1[0].as_slice(),
                        [_, Block::BulletList(_), Block::Table(table)]
                            if table.attr.id == expected_id
                    )
            ),
            "{input:?}: {note:?}"
        );
    }
    Ok(())
}

#[test]
fn list_stays_tight_when_content_follows_a_nested_list() -> Result<()> {
    for (input, loose) in [
        ("- a\n  - b\n  c\n- d", false),
        ("- a\n  1. x\n  c\n- d", false),
        ("- a\n  - x :: y\n  c\n- d", false),
        ("- a\n  - b\n  c\nText", false),
        ("- \n  : x\n  c\n- d", false),
        ("- \n  : x\n\n  c\n- d", false),
        ("- \n  -----\n\n- d", false),
        ("- a\n  - b\n\n  -----\n- d", false),
        ("- a\n  # x\n- d\n- e", true),
        ("- a\n  -----\n- d", true),
        ("- a\n  : x\n\n  c\n- d", true),
        ("- a\n  #+begin_src\n  x\n  #+end_src\n  c\n- d", true),
        (
            "- a\n  - b\n  c\n  #+begin_src\n  x\n  #+end_src\n- d",
            true,
        ),
        ("- a\n  - b\n  c\n\n  e\n- d", true),
        ("- a\n  - b\n  c\n- d\n\n- e", true),
        ("- a\n  - b\n\n  c\n\n- d", true),
    ] {
        let doc = read(input, &mut Context::pure())?;
        let Some(Block::BulletList(items)) = doc.blocks.first() else {
            return Err(Error::App(format!("Expected a list for {input:?}.").into()));
        };
        let paragraphs = items
            .iter()
            .flatten()
            .filter(|block| matches!(block, Block::Para(_) | Block::Plain(_)))
            .collect::<Vec<_>>();
        assert!(!paragraphs.is_empty(), "{input:?}");
        assert!(
            paragraphs
                .iter()
                .all(|block| matches!(block, Block::Para(_)) == loose),
            "{input:?}: {:?}",
            doc.blocks
        );
    }
    Ok(())
}

#[test]
fn two_blank_lines_split_into_tight_lists() -> Result<()> {
    for (input, ordered, expected_lists, first_loose) in [
        ("- a\n\n- b", false, 1, true),
        ("- a\n\n\n- b", false, 2, false),
        ("- a\n- b\n\n\n- c", false, 2, false),
        ("1. a\n\n2. b", true, 1, true),
        ("1. a\n\n\n2. b", true, 2, false),
        ("1. a\n2. b\n\n\n3. c", true, 2, false),
    ] {
        let doc = read(input, &mut Context::pure())?;
        assert_eq!(
            doc.blocks.len(),
            expected_lists,
            "{input:?}: {:?}",
            doc.blocks
        );
        let items = match doc.blocks.first() {
            Some(Block::BulletList(items)) if !ordered => items,
            Some(Block::OrderedList(list)) if ordered => &list.1,
            other => {
                return Err(Error::App(
                    format!("Unexpected list for {input:?}: {other:?}").into(),
                ));
            }
        };
        let paragraphs = items
            .iter()
            .flatten()
            .filter(|block| matches!(block, Block::Para(_) | Block::Plain(_)))
            .collect::<Vec<_>>();
        assert!(!paragraphs.is_empty(), "{input:?}");
        assert!(
            paragraphs
                .iter()
                .all(|block| matches!(block, Block::Para(_)) == first_loose),
            "{input:?}: {:?}",
            doc.blocks
        );
    }
    Ok(())
}

#[test]
fn two_blank_lines_after_item_content_keep_the_item_open() -> Result<()> {
    // Writes blocks as `L[...]` (list items), `P`/`Pl` (Para/Plain with their
    // text), `C` (code), `Q` (quote), `D` (definition list) and `T` (table).
    fn shape(blocks: &[Block]) -> String {
        let items = |items: &[Vec<Block>]| {
            items
                .iter()
                .map(|item| format!("[{}]", shape(item)))
                .collect::<String>()
        };
        blocks
            .iter()
            .map(|block| match block {
                Block::Para(text) => format!("P {}", stringify(text)),
                Block::Plain(text) => format!("Pl {}", stringify(text)),
                Block::BulletList(list) => format!("L{}", items(list)),
                Block::OrderedList(list) => format!("L{}", items(&list.1)),
                Block::CodeBlock(..) => "C".to_owned(),
                Block::BlockQuote(_) => "Q".to_owned(),
                Block::DefinitionList(_) => "D".to_owned(),
                Block::Table(_) => "T".to_owned(),
                other => format!("{other:?}"),
            })
            .collect::<Vec<_>>()
            .join(", ")
    }
    for (input, expected) in [
        ("- a\n  - b\n\n\n  c\n- d", "L[Pl a, L[Pl b], Pl c][Pl d]"),
        ("- a\n  - b\n\n\n\n  c\n- d", "L[Pl a, L[Pl b], Pl c][Pl d]"),
        (
            "1. a\n   1. b\n\n\n   c\n2. d",
            "L[Pl a, L[Pl b], Pl c][Pl d]",
        ),
        ("- a\n  - b\n\n\n- d", "L[Pl a, L[Pl b]][Pl d]"),
        (
            "- a\n  - b\n\n\n  - e\n- d",
            "L[Pl a, L[Pl b], L[Pl e]][Pl d]",
        ),
        ("- a\n  - b\n\n\n    c\n- d", "L[Pl a, L[Pl b], Pl c][Pl d]"),
        (
            "- a\n  - b\n    y\n\n\n    c\n- d",
            "L[Pl a, L[P b y, P c]][Pl d]",
        ),
        ("- a\n  - b :: z\n\n\n  c\n- d", "L[Pl a, D, Pl c][Pl d]"),
        ("- a\n  b\n\n\n  c\n- d", "L[P a b, P c][P d]"),
        ("- a\n  b\n\n\n- d", "L[P a b][P d]"),
        ("1. a\n   b\n\n\n2. d", "L[P a b][P d]"),
        ("- a\n  : fix\n\n\n  c\n- d", "L[P a, C, P c][P d]"),
        (
            "- a\n  #+begin_quote\n  q\n  #+end_quote\n\n\n  c\n- d",
            "L[P a, Q, P c][P d]",
        ),
        (
            "- a\n  - b\n\n\n  c\n\n\n  e\n- d",
            "L[P a, L[Pl b], P c, P e][P d]",
        ),
        // Two blank lines right after the marker line still end the list.
        ("- a\n\n\n  c\n- d", "L[Pl a], P c, L[Pl d]"),
        ("- a\n\n\n- d", "L[Pl a], L[Pl d]"),
        ("- a\n  b\n\n\nc", "L[Pl a b], P c"),
        ("- a\n  - b\n\n\nc", "L[Pl a, L[Pl b]], P c"),
        // Two blank lines end a nested list, so a table or block that follows
        // belongs to the item that holds that list.
        ("- a\n  - b\n\n\n  | x |", "L[Pl a, L[Pl b], T]"),
        (
            "- a\n  - b\n\n\n  #+name: n\n  | x |",
            "L[Pl a, L[Pl b], T]",
        ),
        (
            "- a\n  - b\n    - c\n\n\n  #+begin_quote\n  q\n  #+end_quote",
            "L[Pl a, L[Pl b, L[Pl c], Q]]",
        ),
        // An indented keyword takes its block into the item.
        (
            "- a\n  b\n\n\n  #+name: n\n#+begin_comment\nz\n#+end_comment",
            "L[Pl a b]",
        ),
        (
            "- a\n  #+name: n\n#+begin_quote\nz\n#+end_quote\n- d",
            "L[P a, Q][P d]",
        ),
    ] {
        let doc = read(input, &mut Context::pure())?;
        assert_eq!(shape(&doc.blocks), expected, "{input:?}");
    }
    Ok(())
}

#[test]
fn list_tightness_with_exported_results_and_silent_blocks() -> Result<()> {
    for (input, loose) in [
        (
            "- \n  #+begin_src python :exports results\n  1\n  #+end_src\n  #+results:\n  res\n\n- b",
            true,
        ),
        (
            "- \n  #+begin_src python :exports both\n  1\n  #+end_src\n  #+results:\n  res\n\n- b",
            true,
        ),
        (
            "- \n  #+begin_src python :exports results\n  1\n  #+end_src\n  #+results:\n  res\n- b",
            false,
        ),
        (
            "- a\n  #+begin_src python :exports none\n  x\n  #+end_src",
            false,
        ),
        (
            "- a\n  #+begin_src python :exports none\n  x\n  #+end_src\nText",
            false,
        ),
        (
            "- a\n  #+begin_src python :exports none\n  x\n  #+end_src\n- b",
            true,
        ),
        ("- a\n  #+begin_comment\n  x\n  #+end_comment", false),
        ("- a\n  #+begin_comment\n  x\n  #+end_comment\n- b", true),
    ] {
        let doc = read(input, &mut Context::pure())?;
        let Some(Block::BulletList(items)) = doc.blocks.first() else {
            return Err(Error::App(format!("Expected a list for {input:?}.").into()));
        };
        let paragraphs = items
            .iter()
            .flatten()
            .filter(|block| matches!(block, Block::Para(_) | Block::Plain(_)))
            .collect::<Vec<_>>();
        assert!(!paragraphs.is_empty(), "{input:?}");
        assert!(
            paragraphs
                .iter()
                .all(|block| matches!(block, Block::Para(_)) == loose),
            "{input:?}: {:?}",
            doc.blocks
        );
    }
    Ok(())
}

#[test]
fn checkbox_without_text_keeps_a_space() -> Result<()> {
    for (input, mark) in [
        ("- [ ]\n- d", "\u{2610}"),
        ("- [X]\n- d", "\u{2612}"),
        ("- [-]\n- d", "\u{2610}"),
        ("1. [ ]\n2. d", "\u{2610}"),
        ("- [ ]\n  : x\n- d", "\u{2610}"),
    ] {
        let doc = read(input, &mut Context::pure())?;
        let items = match doc.blocks.first() {
            Some(Block::BulletList(items)) => items,
            Some(Block::OrderedList(list)) => &list.1,
            _ => return Err(Error::App(format!("Expected a list for {input:?}.").into())),
        };
        assert!(
            matches!(
                items[0].first(),
                Some(Block::Para(text) | Block::Plain(text))
                    if matches!(text.as_slice(), [Inline::Str(s), Inline::Space] if s.as_str() == mark)
            ),
            "{input:?}: {:?}",
            doc.blocks
        );
    }
    Ok(())
}

#[test]
fn checkbox_without_text_round_trips_without_a_trailing_space() -> Result<()> {
    let mut options = WriterOptions::default();
    options.extensions = default_extensions("org");
    for (input, expected) in [
        ("- [ ]\n- [X]\n", "- [ ]\n- [X]\n"),
        ("- [ ] a\n- [X]\n", "- [ ] a\n- [X]\n"),
        ("1. [ ]\n2. d\n", "1. [ ]\n2. d\n"),
    ] {
        let mut context = Context::pure();
        let doc = read(input, &mut context)?;
        assert_eq!(write(&doc, &options, &mut context)?, expected, "{input:?}");
    }
    Ok(())
}

#[test]
fn org_table_with_empty_header_row_omits_header_and_rule() -> weavon_core::Result<()> {
    use weavon_ast::{
        Alignment, Attr, Caption, Cell, ColSpec, ColWidth, Meta, Row, Table, TableBody, TableFoot,
        TableHead,
    };

    let empty_cell = || Cell {
        attr: Attr::default(),
        align: Alignment::AlignDefault,
        row_span: 1,
        col_span: 1,
        content: Vec::new(),
    };
    let text_cell = |t: &str| Cell {
        attr: Attr::default(),
        align: Alignment::AlignDefault,
        row_span: 1,
        col_span: 1,
        content: vec![Block::Plain(vec![Inline::Str(t.into())])],
    };
    let table = Table {
        attr: Attr::default(),
        caption: Caption::default(),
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
        head: TableHead {
            attr: Attr::default(),
            rows: vec![Row {
                attr: Attr::default(),
                cells: vec![empty_cell(), empty_cell()],
            }],
        },
        bodies: vec![TableBody {
            attr: Attr::default(),
            row_head_columns: 0,
            head: Vec::new(),
            body: vec![Row {
                attr: Attr::default(),
                cells: vec![text_cell("1"), text_cell("2")],
            }],
        }],
        foot: TableFoot::default(),
    };
    let doc = Pandoc {
        meta: Meta::default(),
        blocks: vec![Block::Table(Box::new(table))],
    };
    let out = crate::writer::write(&doc, &WriterOptions::default(), &mut Context::pure())?;
    assert_eq!(out, "| 1 | 2 |\n");
    Ok(())
}

#[test]
fn writer_emits_case_insensitive_special_div_blocks() -> Result<()> {
    use weavon_ast::{Attr, Meta};
    for (class, expected) in [
        ("NOTE", "#+begin_NOTE\nd\n#+end_NOTE\n"),
        ("Note", "#+begin_Note\nd\n#+end_Note\n"),
        ("TIP", "#+begin_TIP\nd\n#+end_TIP\n"),
        ("IMPORTANT", "#+begin_IMPORTANT\nd\n#+end_IMPORTANT\n"),
        ("CAUTION", "#+begin_CAUTION\nd\n#+end_CAUTION\n"),
        ("WARNING", "#+begin_WARNING\nd\n#+end_WARNING\n"),
        ("Center", "#+begin_Center\nd\n#+end_Center\n"),
        ("Quote", "#+begin_Quote\nd\n#+end_Quote\n"),
        ("CUSTOM", "d\n"),
    ] {
        let doc = Pandoc {
            meta: Meta::default(),
            blocks: vec![Block::div(
                Attr::new("", vec![class.into()], vec![]),
                vec![Block::Para(vec![Inline::Str("d".into())])],
            )],
        };
        let out = crate::writer::write(&doc, &WriterOptions::default(), &mut Context::pure())?;
        assert_eq!(out, expected, "{class}");
    }
    Ok(())
}

#[test]
fn definition_text_before_a_block_stays_a_paragraph() -> Result<()> {
    // Writes the blocks of each definition as `P`/`Pl` (Para/Plain) or `B`
    // for any other block.
    fn shape(blocks: &[Block]) -> String {
        let Some(Block::DefinitionList(items)) = blocks.first() else {
            return format!("{blocks:?}");
        };
        items
            .iter()
            .map(|(_, definitions)| {
                let blocks = definitions.iter().flatten().map(|block| match block {
                    Block::Para(_) => "P",
                    Block::Plain(_) => "Pl",
                    _ => "B",
                });
                format!("[{}]", blocks.collect::<Vec<_>>().join(" "))
            })
            .collect()
    }
    for (input, expected) in [
        (
            "- a :: b\n  #+begin_quote\n  q\n  #+end_quote\n- d :: e",
            "[P B][Pl]",
        ),
        ("- a :: b\n  #+begin_quote\n  q\n  #+end_quote", "[P B]"),
        ("- a :: b\n  : fix\n- d :: e", "[P B][Pl]"),
        ("- a :: b\n  : fix", "[P B]"),
        ("- a :: b\n  c\n  : fix\n- d :: e", "[P B][Pl]"),
        (
            "- a :: b\n  #+begin_src sh\n  x\n  #+end_src\n- d :: e",
            "[P B][Pl]",
        ),
        (
            "- a :: b\n  #+begin_example\n  q\n  #+end_example\n- d :: e",
            "[P B][Pl]",
        ),
        ("- a :: b\n  - n\n- d :: e", "[P B][Pl]"),
        ("- a :: b\n  - n\n  c\n- d :: e", "[P B Pl][Pl]"),
        ("- a :: b\n  | x |\n- d :: e", "[P B][Pl]"),
        ("- a :: b\n  -----\n- d :: e", "[P B][Pl]"),
        ("- a :: b\n  #+name: n\n- d :: e", "[P B][Pl]"),
        ("- a :: b\n  : x\n  c\n  : y\n- d :: e", "[P B P B][Pl]"),
        ("- a :: b\n  : x\n  c\n- d :: e", "[P B Pl][Pl]"),
        ("- a ::\n  b\n  : x\n- d :: e", "[P B][Pl]"),
        (
            "- a ::\n  #+begin_quote\n  q\n  #+end_quote\n- d :: e",
            "[B][Pl]",
        ),
        // A comment or a silent block between the text and the next item.
        ("- a :: b\n  c\n  # note\n- d :: e", "[P][Pl]"),
        (
            "- a :: b\n  #+begin_comment\n  q\n  #+end_comment\n- d :: e",
            "[P][Pl]",
        ),
        (
            "- a :: b\n  :PROPERTIES:\n  :k: v\n  :END:\n- d :: e",
            "[P][Pl]",
        ),
        // Without a next item the text stays plain.
        ("- a :: b\n  # note", "[Pl]"),
        ("- a :: b\n  #+begin_comment\n  q\n  #+end_comment", "[Pl]"),
        ("- a :: b\n  c\n- e :: f", "[Pl][Pl]"),
    ] {
        let doc = read(input, &mut Context::pure())?;
        assert_eq!(shape(&doc.blocks), expected, "{input:?}");
    }
    // Inside a list item, text that a list follows directly is plain. A blank
    // line or a comment before the list keeps the paragraph.
    for (input, expected) in [
        ("- o\n  - a :: b\n    - n\n  - d :: e", "[Pl B][Pl]"),
        ("1. o\n   - a :: b\n     1. n", "[Pl B]"),
        ("- o\n  - a :: b\n    - k :: v", "[Pl B]"),
        ("- o\n  - a :: b\n    : x\n    t\n    - n", "[P B Pl B]"),
        ("- o\n  - a :: b\n\n    - n\n  - d :: e", "[P B][Pl]"),
        ("- o\n  - a :: b\n    # c\n    - n\n  - d :: e", "[P B][Pl]"),
    ] {
        let doc = read(input, &mut Context::pure())?;
        let item = match doc.blocks.first() {
            Some(Block::BulletList(items)) => items.first(),
            Some(Block::OrderedList(list)) => list.1.first(),
            _ => None,
        };
        let nested = item.and_then(|item| item.get(1..)).unwrap_or_default();
        assert_eq!(shape(nested), expected, "{input:?}");
    }
    Ok(())
}

#[test]
fn checkbox_parses_without_trailing_space() -> Result<()> {
    for (input, mark, text) in [
        ("- [ ]a", "\u{2610}", "a"),
        ("- [X]b", "\u{2612}", "b"),
        ("- [-]c", "\u{2610}", "c"),
        ("1. [ ]a", "\u{2610}", "a"),
    ] {
        let doc = read(input, &mut Context::pure())?;
        let items = match doc.blocks.first() {
            Some(Block::BulletList(items)) => items,
            Some(Block::OrderedList(list)) => &list.1,
            other => {
                return Err(Error::App(
                    format!("Expected list for {input:?}, got {other:?}").into(),
                ));
            }
        };
        assert!(
            matches!(
                items[0].first(),
                Some(Block::Plain(inlines) | Block::Para(inlines))
                    if matches!(
                        inlines.as_slice(),
                        [Inline::Str(m), Inline::Space, Inline::Str(t)]
                            if m.as_str() == mark && t.as_str() == text
                    )
            ),
            "{input:?}: {:?}",
            doc.blocks
        );
    }
    Ok(())
}

#[test]
fn results_marker_requires_no_leading_indent() -> Result<()> {
    let unindented = read(
        "#+begin_src python :exports results\n1\n#+end_src\n#+RESULTS:\n: 1\n",
        &mut Context::pure(),
    )?;
    assert!(
        matches!(unindented.blocks.as_slice(), [Block::CodeBlock(..)]),
        "{:?}",
        unindented.blocks
    );

    let indented = read(
        "  #+begin_src python :exports results\n  1\n  #+end_src\n  #+RESULTS:\n  : 1\n",
        &mut Context::pure(),
    )?;
    assert!(
        matches!(
            indented.blocks.as_slice(),
            [Block::RawBlock(raw), Block::CodeBlock(..)] if raw.1 == "#+RESULTS:"
        ),
        "{:?}",
        indented.blocks
    );

    let in_list = read(
        "- \n  #+begin_src python :exports results\n  1\n  #+end_src\n  #+RESULTS:\n  res\n",
        &mut Context::pure(),
    )?;
    assert!(
        matches!(
            in_list.blocks.as_slice(),
            [Block::BulletList(items)]
                if matches!(
                    items[0].as_slice(),
                    [Block::RawBlock(raw), Block::Plain(_) | Block::Para(_)] if raw.1 == "#+RESULTS:"
                )
        ),
        "{:?}",
        in_list.blocks
    );
    Ok(())
}

fn assert_pandoc_blocks(cases: &[(&str, &str)]) -> Result<()> {
    let Some(Reader::Text(native)) = weavon_native::reader("native") else {
        return Err(Error::App("Missing native reader.".into()));
    };
    let Some(Reader::Text(org)) = reader("org") else {
        return Err(Error::App("Missing Org reader.".into()));
    };
    // The command line reads with 72 columns, which sets table column widths.
    let mut options = ReaderOptions::default();
    options.extensions = default_extensions("org");
    options.columns = 72;
    for (input, expected) in cases {
        let expected = native.read(
            &Sources::from_text(*expected),
            &ReaderOptions::default(),
            &mut Context::pure(),
        )?;
        let actual = org.read(&Sources::from_text(*input), &options, &mut Context::pure())?;
        assert_eq!(actual.blocks, expected.blocks, "{input:?}");
    }
    Ok(())
}

#[test]
fn two_blank_lines_split_a_definition_list_into_plain_definitions() -> Result<()> {
    assert_pandoc_blocks(&[
        (
            "- t :: a\n\n\n- u :: d",
            "[ DefinitionList [ ( [ Str \"t\" ] , [ [ Plain [ Str \"a\" ] ] ] ) ] , DefinitionList [ ( [ Str \"u\" ] , [ [ Plain [ Str \"d\" ] ] ] ) ] ]",
        ),
        (
            "- t :: a\n\n- u :: d",
            "[ DefinitionList [ ( [ Str \"t\" ] , [ [ Para [ Str \"a\" ] ] ] ) , ( [ Str \"u\" ] , [ [ Plain [ Str \"d\" ] ] ] ) ] ]",
        ),
    ])
}

#[test]
fn a_list_keeps_a_footnote_definition_open_after_two_blank_lines() -> Result<()> {
    assert_pandoc_blocks(&[
        (
            "text[fn:1]\n\n[fn:1] n\n- a\n  b\n\n\n  c\n- d",
            "[ Para [ Str \"text\" , Note [ Para [ Str \"n\" ] , BulletList [ [ Para [ Str \"a\" , SoftBreak , Str \"b\" ] , Para [ Str \"c\" ] ] , [ Para [ Str \"d\" ] ] ] ] ] ]",
        ),
        (
            "z[fn:1]\n\n[fn:1] - a\n\n\nq",
            "[ Para [ Str \"z\" , Note [ BulletList [ [ Plain [ Str \"a\" ] ] ] , Para [ Str \"q\" ] ] ] ]",
        ),
        (
            "z[fn:1]\n\n[fn:1] - a\n\n\n  c\n\n\nd",
            "[ Para [ Str \"z\" , Note [ BulletList [ [ Plain [ Str \"a\" ] ] ] , Para [ Str \"c\" ] ] ] , Para [ Str \"d\" ] ]",
        ),
        (
            "z[fn:1]\n\n[fn:1] - a\n\n\n\nq",
            "[ Para [ Str \"z\" , Note [ BulletList [ [ Plain [ Str \"a\" ] ] ] ] ] , Para [ Str \"q\" ] ]",
        ),
        (
            "z[fn:1]\n\n[fn:1] - a\n  - k\n\n\n\nq",
            "[ Para [ Str \"z\" , Note [ BulletList [ [ Plain [ Str \"a\" ] , BulletList [ [ Plain [ Str \"k\" ] ] ] ] ] , Para [ Str \"q\" ] ] ] ]",
        ),
        (
            "z[fn:1]\n\n[fn:1] - a\n  #+begin_quote\n  q\n  #+end_quote\n\n  c\n\n\nd",
            "[ Para [ Str \"z\" , Note [ BulletList [ [ Para [ Str \"a\" ] , BlockQuote [ Para [ Str \"q\" ] ] , Para [ Str \"c\" ] ] ] , Para [ Str \"d\" ] ] ] ]",
        ),
        (
            "z[fn:1]\n\n[fn:1] - a\n#+begin_quote\nq\n#+end_quote\n\nw",
            "[ Para [ Str \"z\" , Note [ BulletList [ [ Plain [ Str \"a\" ] ] ] , BlockQuote [ Para [ Str \"q\" ] ] ] ] , Para [ Str \"w\" ] ]",
        ),
        (
            "z[fn:1]\n\n[fn:1] n\n+---+\n| a |\n+---+\n\n\nq\n\n\nr",
            "[ Para [ Str \"z\" , Note [ Para [ Str \"n\" ] , Table ( \"\" , [] , [] ) (Caption Nothing []) [ ( AlignDefault , ColWidth 5.555555555555555e-2 ) ] (TableHead ( \"\" , [] , [] ) []) [ TableBody ( \"\" , [] , [] ) (RowHeadColumns 0) [] [ Row ( \"\" , [] , [] ) [ Cell ( \"\" , [] , [] ) AlignDefault (RowSpan 1) (ColSpan 1) [ Plain [ Str \"a\" ] ] ] ] ] (TableFoot ( \"\" , [] , [] ) []) , Para [ Str \"q\" ] ] ] , Para [ Str \"r\" ] ]",
        ),
        (
            "z[fn:1]\n\n[fn:1] n\n\n\nq",
            "[ Para [ Str \"z\" , Note [ Para [ Str \"n\" ] ] ] , Para [ Str \"q\" ] ]",
        ),
        (
            "z[fn:1]\n\n[fn:1] - a\n#+title: T\n- b",
            "[ Para [ Str \"z\" , Note [ BulletList [ [ Plain [ Str \"a\" ] ] ] , BulletList [ [ Plain [ Str \"b\" ] ] ] ] ] ]",
        ),
        (
            "z[fn:1]\n\n[fn:1] - a\n  #+title: T\n\n\n  c",
            "[ Para [ Str \"z\" , Note [ BulletList [ [ Para [ Str \"a\" ] , Para [ Str \"c\" ] ] ] ] ] ]",
        ),
    ])
}

#[test]
fn the_last_definition_keeps_a_second_paragraph_after_a_block() -> Result<()> {
    assert_pandoc_blocks(&[
        (
            "- a :: b\n  : x\n  c",
            "[ DefinitionList [ ( [ Str \"a\" ] , [ [ Para [ Str \"b\" ] , CodeBlock ( \"\" , [] , [] ) \"x\\n\" , Para [ Str \"c\" ] ] ] ) ] ]",
        ),
        (
            "- a ::\n  : x\n  c",
            "[ DefinitionList [ ( [ Str \"a\" ] , [ [ CodeBlock ( \"\" , [] , [] ) \"x\\n\" , Plain [ Str \"c\" ] ] ] ) ] ]",
        ),
        (
            "- a :: b\n  : x\n  c\n- d :: e",
            "[ DefinitionList [ ( [ Str \"a\" ] , [ [ Para [ Str \"b\" ] , CodeBlock ( \"\" , [] , [] ) \"x\\n\" , Plain [ Str \"c\" ] ] ] ) , ( [ Str \"d\" ] , [ [ Plain [ Str \"e\" ] ] ] ) ] ]",
        ),
        (
            "- o\n  - a :: b\n    - n\n    c",
            "[ BulletList [ [ Plain [ Str \"o\" ] , DefinitionList [ ( [ Str \"a\" ] , [ [ Plain [ Str \"b\" ] , BulletList [ [ Plain [ Str \"n\" ] ] ] , Plain [ Str \"c\" ] ] ] ) ] ] ] ]",
        ),
    ])
}

#[test]
fn the_last_definition_keeps_a_second_paragraph_after_a_blank_line() -> Result<()> {
    assert_pandoc_blocks(&[
        (
            "- a :: b\n\n  c",
            "[ DefinitionList [ ( [ Str \"a\" ] , [ [ Para [ Str \"b\" ] , Para [ Str \"c\" ] ] ] ) ] ]",
        ),
        (
            "- a :: b\n\n  c\n- d :: e",
            "[ DefinitionList [ ( [ Str \"a\" ] , [ [ Para [ Str \"b\" ] , Plain [ Str \"c\" ] ] ] ) , ( [ Str \"d\" ] , [ [ Plain [ Str \"e\" ] ] ] ) ] ]",
        ),
        (
            "- a ::\n\n  c\n\nz",
            "[ DefinitionList [ ( [ Str \"a\" ] , [ [ Plain [ Str \"c\" ] ] ] ) ] , Para [ Str \"z\" ] ]",
        ),
        (
            "- a ::\n\n  c\n\n- d :: e",
            "[ DefinitionList [ ( [ Str \"a\" ] , [ [ Para [ Str \"c\" ] ] ] ) , ( [ Str \"d\" ] , [ [ Plain [ Str \"e\" ] ] ] ) ] ]",
        ),
        (
            "- a :: b\n\n  c\ng",
            "[ DefinitionList [ ( [ Str \"a\" ] , [ [ Para [ Str \"b\" ] , Plain [ Str \"c\" ] ] ] ) ] , Para [ Str \"g\" ] ]",
        ),
        (
            "- o\n  - a :: b\n\n    c\n- p",
            "[ BulletList [ [ Plain [ Str \"o\" ] , DefinitionList [ ( [ Str \"a\" ] , [ [ Para [ Str \"b\" ] , Plain [ Str \"c\" ] ] ] ) ] ] , [ Plain [ Str \"p\" ] ] ] ]",
        ),
        (
            "- o\n  - a :: b\n\n    c",
            "[ BulletList [ [ Plain [ Str \"o\" ] , DefinitionList [ ( [ Str \"a\" ] , [ [ Para [ Str \"b\" ] , Para [ Str \"c\" ] ] ] ) ] ] ] ]",
        ),
        (
            "z[fn:1]\n\n[fn:1] - a :: b\n\n  c\n[fn:2] m",
            "[ Para [ Str \"z\" , Note [ DefinitionList [ ( [ Str \"a\" ] , [ [ Para [ Str \"b\" ] , Plain [ Str \"c\" ] ] ] ) ] ] ] ]",
        ),
        (
            "z[fn:1]\n\n[fn:1] - a :: b\n\n  c\n\n[fn:2] m",
            "[ Para [ Str \"z\" , Note [ DefinitionList [ ( [ Str \"a\" ] , [ [ Para [ Str \"b\" ] , Para [ Str \"c\" ] ] ] ) ] ] ] ]",
        ),
        (
            "z[fn:1]\n\n[fn:1] - a :: b\n\n  c\n#+title: T\nm",
            "[ Para [ Str \"z\" , Note [ DefinitionList [ ( [ Str \"a\" ] , [ [ Para [ Str \"b\" ] , Plain [ Str \"c\" ] ] ] ) ] , Para [ Str \"m\" ] ] ] ]",
        ),
    ])
}

#[test]
fn a_latex_environment_starts_without_its_indentation() -> Result<()> {
    assert_pandoc_blocks(&[
        (
            "- a :: b\n  \\begin{x}\n  y\n  \\end{x}",
            "[ DefinitionList [ ( [ Str \"a\" ] , [ [ Para [ Str \"b\" ] , RawBlock (Format \"latex\") \"\\\\begin{x}\\n y\\n \\\\end{x}\\n\" ] ] ) ] ]",
        ),
        (
            "- a\n    \\begin{x}\n       y\n    \\end{x}",
            "[ BulletList [ [ Para [ Str \"a\" ] , RawBlock (Format \"latex\") \"\\\\begin{x}\\n      y\\n   \\\\end{x}\\n\" ] ] ]",
        ),
        (
            "    \\begin{x}\n    y\n    \\end{x}",
            "[ RawBlock (Format \"latex\") \"\\\\begin{x}\\n    y\\n    \\\\end{x}\\n\" ]",
        ),
    ])
}

#[test]
fn text_before_a_list_is_plain_in_a_block_in_a_list_item() -> Result<()> {
    assert_pandoc_blocks(&[
        (
            "- o\n  #+begin_quote\n  t\n  - m\n  #+end_quote\n\n- p",
            "[ BulletList [ [ Para [ Str \"o\" ] , BlockQuote [ Plain [ Str \"t\" ] , BulletList [ [ Plain [ Str \"m\" ] ] ] ] ] , [ Para [ Str \"p\" ] ] ] ]",
        ),
        (
            "- o\n  :d:\n  t\n  - m\n  :end:",
            "[ BulletList [ [ Para [ Str \"o\" ] , Div ( \"\" , [ \"D\" , \"drawer\" ] , [] ) [ Plain [ Str \"t\" ] , BulletList [ [ Plain [ Str \"m\" ] ] ] ] ] ] ]",
        ),
        (
            "- o\n  #+begin_quote\n  #+begin_center\n  t\n  - m\n  u\n  - k\n  v\n  #+end_center\n  #+end_quote",
            "[ BulletList [ [ Para [ Str \"o\" ] , BlockQuote [ Div ( \"\" , [ \"center\" ] , [] ) [ Plain [ Str \"t\" ] , BulletList [ [ Plain [ Str \"m\" ] ] ] , Plain [ Str \"u\" ] , BulletList [ [ Plain [ Str \"k\" ] ] ] , Para [ Str \"v\" ] ] ] ] ] ]",
        ),
        (
            "- o\n  #+begin_quote\n  t\n\n  - m\n  #+end_quote",
            "[ BulletList [ [ Para [ Str \"o\" ] , BlockQuote [ Para [ Str \"t\" ] , BulletList [ [ Plain [ Str \"m\" ] ] ] ] ] ] ]",
        ),
        (
            "- o :: p\n  #+begin_quote\n  t\n  - m\n  #+end_quote",
            "[ DefinitionList [ ( [ Str \"o\" ] , [ [ Para [ Str \"p\" ] , BlockQuote [ Para [ Str \"t\" ] , BulletList [ [ Plain [ Str \"m\" ] ] ] ] ] ] ) ] ]",
        ),
        (
            "#+begin_quote\nt\n- m\n#+end_quote",
            "[ BlockQuote [ Para [ Str \"t\" ] , BulletList [ [ Plain [ Str \"m\" ] ] ] ] ]",
        ),
    ])
}

#[test]
fn an_included_definition_runs_on_into_the_next_line() -> Result<()> {
    let mut host = PureHost::default();
    host.files
        .insert("d.org".into(), b"- a :: b\n\n  c\n".to_vec());
    let mut context = Context::new(Box::new(host));
    let doc = read("#+include: \"d.org\"\nz", &mut context)?;
    assert!(
        matches!(
            doc.blocks.as_slice(),
            [Block::DefinitionList(items), Block::Para(_)]
                if matches!(items[0].1[0].as_slice(), [Block::Para(_), Block::Plain(_)])
        ),
        "{:?}",
        doc.blocks
    );
    Ok(())
}

#[test]
fn a_comment_after_a_results_keyword_is_not_a_result() -> Result<()> {
    assert_pandoc_blocks(&[
        (
            "#+begin_src c\ns\n#+end_src\n#+RESULTS:\n# c\n: r",
            "[ CodeBlock ( \"\" , [ \"c\" ] , [] ) \"s\\n\" , CodeBlock ( \"\" , [] , [] ) \"r\\n\" ]",
        ),
        (
            "#+begin_src c\ns\n#+end_src\n#+RESULTS:\nr\n# c\nu",
            "[ CodeBlock ( \"\" , [ \"c\" ] , [] ) \"s\\n\" , Para [ Str \"u\" ] ]",
        ),
        (
            "z[fn:1]\n\n[fn:1] #+begin_src c :exports both\n#+end_src\n#+RESULTS:\n#+title: T\n#+begin_src c :exports both\n#+end_src\n#+RESULTS:",
            "[ Para [ Str \"z\" , Note [ CodeBlock ( \"\" , [ \"c\" ] , [ ( \"exports\" , \"both\" ) ] ) \"\" , CodeBlock ( \"\" , [ \"c\" ] , [ ( \"exports\" , \"both\" ) ] ) \"\" ] ] ]",
        ),
    ])
}

#[test]
fn text_before_an_included_list_stays_a_paragraph() -> Result<()> {
    for input in [
        "- a\n  #+include: \"l.org\"",
        "- o\n  #+begin_quote\n  a\n  #+include: \"l.org\"\n  #+end_quote",
    ] {
        let mut host = PureHost::default();
        host.files.insert("l.org".into(), b"- m\n".to_vec());
        let doc = read(input, &mut Context::new(Box::new(host)))?;
        let [Block::BulletList(items)] = doc.blocks.as_slice() else {
            return Err(Error::App(format!("{input:?}: {:?}", doc.blocks).into()));
        };
        let blocks = match items[0].as_slice() {
            [_, Block::BlockQuote(quoted)] => quoted,
            blocks => blocks,
        };
        assert!(
            matches!(blocks, [Block::Para(_), Block::BulletList(_)]),
            "{input:?}: {blocks:?}"
        );
    }
    Ok(())
}

#[test]
fn a_math_environment_in_a_paragraph_keeps_the_indentation_of_its_lines() -> Result<()> {
    assert_pandoc_blocks(&[
        (
            "1. a\n   \\begin{equation}\n   y\n   \\end{equation}",
            "[ OrderedList ( 1 , DefaultStyle , DefaultDelim ) [ [ Plain [ Str \"a\" , SoftBreak , RawInline (Format \"latex\") \"\\\\begin{equation}\\n  y\\n  \\\\end{equation}\" ] ] ] ]",
        ),
        (
            "1. a\n   \\begin{equation}\n   y\n   \\end{equation}\n   c",
            "[ OrderedList ( 1 , DefaultStyle , DefaultDelim ) [ [ Plain [ Str \"a\" , SoftBreak , RawInline (Format \"latex\") \"\\\\begin{equation}\\n  y\\n  \\\\end{equation}\" , SoftBreak , Str \"c\" ] ] ] ]",
        ),
        (
            "1. a\n   \\begin{equation}\n   y\n   \\end{equation}\n- e :: f",
            "[ OrderedList ( 1 , DefaultStyle , DefaultDelim ) [ [ Plain [ Str \"a\" , SoftBreak , RawInline (Format \"latex\") \"\\\\begin{equation}\\n  y\\n  \\\\end{equation}\" ] ] ] , DefinitionList [ ( [ Str \"e\" ] , [ [ Plain [ Str \"f\" ] ] ] ) ] ]",
        ),
        (
            "- a\n  \\begin{equation}\n      y\n  \\end{equation}",
            "[ BulletList [ [ Plain [ Str \"a\" , SoftBreak , RawInline (Format \"latex\") \"\\\\begin{equation}\\n     y\\n \\\\end{equation}\" ] ] ] ]",
        ),
        (
            "a\n  \\begin{equation}\n  y\n  \\end{equation}",
            "[ Para [ Str \"a\" , SoftBreak , RawInline (Format \"latex\") \"\\\\begin{equation}\\n  y\\n  \\\\end{equation}\" ] ]",
        ),
        (
            "#+begin_quote\na\n  \\begin{equation}\n    y\n  \\end{equation}\n#+end_quote",
            "[ BlockQuote [ Para [ Str \"a\" , SoftBreak , RawInline (Format \"latex\") \"\\\\begin{equation}\\n    y\\n  \\\\end{equation}\" ] ] ]",
        ),
        (
            "- a\n  \\begin{equation}\n y\n  \\end{equation}",
            "[ BulletList [ [ Plain [ Str \"a\" , SoftBreak , RawInline (Format \"latex\") \"\\\\begin{equation}\\ny\\n \\\\end{equation}\" ] ] ] ]",
        ),
    ])
}

#[test]
fn a_block_body_loses_its_smallest_indentation() -> Result<()> {
    assert_pandoc_blocks(&[
        (
            "#+begin_quote\n  \\begin{x}\n  y\n  \\end{x}\n#+end_quote",
            "[ BlockQuote [ RawBlock (Format \"latex\") \"\\\\begin{x}\\ny\\n\\\\end{x}\\n\" ] ]",
        ),
        (
            "#+begin_quote\n  \\begin{x}\n y\n      \\end{x}\n#+end_quote",
            "[ BlockQuote [ RawBlock (Format \"latex\") \"\\\\begin{x}\\ny\\n     \\\\end{x}\\n\" ] ]",
        ),
        (
            "#+begin_quote\n y\n    \\begin{x}\n    z\n    \\end{x}\n#+end_quote",
            "[ BlockQuote [ Para [ Str \"y\" ] , RawBlock (Format \"latex\") \"\\\\begin{x}\\n   z\\n   \\\\end{x}\\n\" ] ]",
        ),
        (
            "#+begin_center\n  \\begin{x}\n  y\n  \\end{x}\n#+end_center",
            "[ Div ( \"\" , [ \"center\" ] , [] ) [ RawBlock (Format \"latex\") \"\\\\begin{x}\\ny\\n\\\\end{x}\\n\" ] ]",
        ),
        (
            "#+begin_note\n  \\begin{x}\n  y\n  \\end{x}\n#+end_note",
            "[ Div ( \"\" , [ \"note\" ] , [] ) [ Div ( \"\" , [ \"title\" ] , [] ) [ Para [ Str \"Note\" ] ] , RawBlock (Format \"latex\") \"\\\\begin{x}\\ny\\n\\\\end{x}\\n\" ] ]",
        ),
        (
            "#+begin: x\n  \\begin{x}\n  y\n  \\end{x}\n#+end:",
            "[ Div ( \"\" , [ \"x\" ] , [] ) [ RawBlock (Format \"latex\") \"\\\\begin{x}\\ny\\n\\\\end{x}\\n\" ] ]",
        ),
        (
            "- a\n  #+begin_quote\n    \\begin{x}\n    y\n    \\end{x}\n  #+end_quote",
            "[ BulletList [ [ Para [ Str \"a\" ] , BlockQuote [ RawBlock (Format \"latex\") \"\\\\begin{x}\\ny\\n\\\\end{x}\\n\" ] ] ] ]",
        ),
        (
            ":d:\n  \\begin{x}\n  y\n  \\end{x}\n:end:",
            "[ Div ( \"\" , [ \"D\" , \"drawer\" ] , [] ) [ RawBlock (Format \"latex\") \"\\\\begin{x}\\n  y\\n  \\\\end{x}\\n\" ] ]",
        ),
    ])
}

#[test]
fn a_latex_environment_line_ends_a_paragraph_also_without_its_end() -> Result<()> {
    assert_pandoc_blocks(&[
        (
            "a\n\\begin{x}\ny",
            "[ Para [ Str \"a\" ] , Para [ Str \"\\\\begin{x}\" , SoftBreak , Str \"y\" ] ]",
        ),
        (
            "a\n\\begin{x}",
            "[ Para [ Str \"a\" ] , Para [ Str \"\\\\begin{x}\" ] ]",
        ),
        (
            "a\n\\begin{x}\ny\n\\end{w}",
            "[ Para [ Str \"a\" ] , Para [ Str \"\\\\begin{x}\" , SoftBreak , Str \"y\" , SoftBreak , Str \"\\\\end{w}\" ] ]",
        ),
        (
            "- a\n  \\begin{x}\ny\n\\end{x}",
            "[ BulletList [ [ Para [ Str \"a\" ] , Para [ Str \"\\\\begin{x}\" ] ] ] , Para [ Str \"y\" , SoftBreak , Str \"\\\\end{x}\" ] ]",
        ),
        (
            "- a\n  \\begin{x}\n  y\n\\end{x}\nz",
            "[ BulletList [ [ Para [ Str \"a\" ] , Para [ Str \"\\\\begin{x}\" , SoftBreak , Str \"y\" ] ] ] , Para [ Str \"\\\\end{x}\" , SoftBreak , Str \"z\" ] ]",
        ),
        (
            "- a :: b\n  \\begin{x}\ny\n\\end{x}",
            "[ DefinitionList [ ( [ Str \"a\" ] , [ [ Para [ Str \"b\" ] , Plain [ Str \"\\\\begin{x}\" ] ] ] ) ] , Para [ Str \"y\" , SoftBreak , Str \"\\\\end{x}\" ] ]",
        ),
        (
            "- o\n  - a\n    \\begin{x}\ny\n\\end{x}",
            "[ BulletList [ [ Plain [ Str \"o\" ] , BulletList [ [ Para [ Str \"a\" ] , Para [ Str \"\\\\begin{x}\" ] ] ] ] ] , Para [ Str \"y\" , SoftBreak , Str \"\\\\end{x}\" ] ]",
        ),
        (
            "#+begin_quote\na\n\\begin{x}\ny\n#+end_quote\n\\end{x}",
            "[ BlockQuote [ Para [ Str \"a\" ] , Para [ Str \"\\\\begin{x}\" , SoftBreak , Str \"y\" ] ] , Para [ Str \"\\\\end{x}\" ] ]",
        ),
        (
            "a\n\\begin{equation}\ny",
            "[ Para [ Str \"a\" , SoftBreak , Str \"\\\\begin{equation}\" , SoftBreak , Str \"y\" ] ]",
        ),
    ])
}

#[test]
fn keywords_before_an_image_line_apply_only_when_the_image_is_the_whole_paragraph() -> Result<()> {
    assert_pandoc_blocks(&[
        (
            "#+caption: c\n[[./i.png]]\nc",
            "[ RawBlock (Format \"org\") \"#+caption: c\" , Para [ Image ( \"\" , [] , [] ) [] ( \"./i.png\" , \"\" ) , SoftBreak , Str \"c\" ] ]",
        ),
        (
            "#+caption: c\n#+name: n\n[[./i.png]]\nc",
            "[ RawBlock (Format \"org\") \"#+caption: c\" , RawBlock (Format \"org\") \"#+name: n\" , Para [ Image ( \"\" , [] , [] ) [] ( \"./i.png\" , \"\" ) , SoftBreak , Str \"c\" ] ]",
        ),
        (
            "#+caption: c\n[[./i.png]]\n[[./j.png]]",
            "[ RawBlock (Format \"org\") \"#+caption: c\" , Para [ Image ( \"\" , [] , [] ) [] ( \"./i.png\" , \"\" ) , SoftBreak , Image ( \"\" , [] , [] ) [] ( \"./j.png\" , \"\" ) ] ]",
        ),
        (
            "#+caption: c\n[[./i.png]]\n\nc",
            "[ Figure ( \"\" , [] , [] ) (Caption Nothing [ Plain [ Str \"c\" ] ]) [ Plain [ Image ( \"\" , [] , [] ) [] ( \"./i.png\" , \"\" ) ] ] , Para [ Str \"c\" ] ]",
        ),
        (
            "#+caption: c\n[[./i.png]]\n- a",
            "[ Figure ( \"\" , [] , [] ) (Caption Nothing [ Plain [ Str \"c\" ] ]) [ Plain [ Image ( \"\" , [] , [] ) [] ( \"./i.png\" , \"\" ) ] ] , BulletList [ [ Plain [ Str \"a\" ] ] ] ]",
        ),
        (
            "- a\n  #+caption: c\n  [[./i.png]]\n  c",
            "[ BulletList [ [ Para [ Str \"a\" ] , RawBlock (Format \"org\") \"#+caption: c\" , Para [ Image ( \"\" , [] , [] ) [] ( \"./i.png\" , \"\" ) , SoftBreak , Str \"c\" ] ] ] ]",
        ),
        (
            "- a :: b\n\n  #+caption: c\n  [[./i.png]]\n  c",
            "[ DefinitionList [ ( [ Str \"a\" ] , [ [ Para [ Str \"b\" ] , RawBlock (Format \"org\") \"#+caption: c\" , Para [ Image ( \"\" , [] , [] ) [] ( \"./i.png\" , \"\" ) , SoftBreak , Str \"c\" ] ] ] ) ] ]",
        ),
        (
            "1. a\n   #+caption: c\n   [[./i.png]]\n- e :: f",
            "[ OrderedList ( 1 , DefaultStyle , DefaultDelim ) [ [ Para [ Str \"a\" ] , RawBlock (Format \"org\") \"#+caption: c\" , Para [ Image ( \"\" , [] , [] ) [] ( \"./i.png\" , \"\" ) ] ] ] , DefinitionList [ ( [ Str \"e\" ] , [ [ Plain [ Str \"f\" ] ] ] ) ] ]",
        ),
    ])
}

#[test]
fn a_captioned_image_needs_a_blank_line_or_the_end_after_it_in_its_block() -> Result<()> {
    assert_pandoc_blocks(&[
        (
            "- a\n  #+caption: c\n  [[./i.png]]\n- e",
            "[ BulletList [ [ Para [ Str \"a\" ] , RawBlock (Format \"org\") \"#+caption: c\" , Para [ Image ( \"\" , [] , [] ) [] ( \"./i.png\" , \"\" ) ] ] , [ Para [ Str \"e\" ] ] ] ]",
        ),
        (
            "- a\n  #+caption: c\n  [[./i.png]]\nc",
            "[ BulletList [ [ Para [ Str \"a\" ] , RawBlock (Format \"org\") \"#+caption: c\" , Para [ Image ( \"\" , [] , [] ) [] ( \"./i.png\" , \"\" ) ] ] ] , Para [ Str \"c\" ] ]",
        ),
        (
            "- a\n  #+caption: c\n  [[./i.png]]\n\n- e",
            "[ BulletList [ [ Para [ Str \"a\" ] , Figure ( \"\" , [] , [] ) (Caption Nothing [ Plain [ Str \"c\" ] ]) [ Plain [ Image ( \"\" , [] , [] ) [] ( \"./i.png\" , \"\" ) ] ] ] , [ Para [ Str \"e\" ] ] ] ]",
        ),
        (
            "- a\n  #+caption: c\n  [[./i.png]]\n  - n\n- e",
            "[ BulletList [ [ Para [ Str \"a\" ] , Figure ( \"\" , [] , [] ) (Caption Nothing [ Plain [ Str \"c\" ] ]) [ Plain [ Image ( \"\" , [] , [] ) [] ( \"./i.png\" , \"\" ) ] ] , BulletList [ [ Plain [ Str \"n\" ] ] ] ] , [ Para [ Str \"e\" ] ] ] ]",
        ),
        (
            "- o\n  - a\n    #+caption: c\n    [[./i.png]]\n  - e",
            "[ BulletList [ [ Plain [ Str \"o\" ] , BulletList [ [ Para [ Str \"a\" ] , RawBlock (Format \"org\") \"#+caption: c\" , Para [ Image ( \"\" , [] , [] ) [] ( \"./i.png\" , \"\" ) ] ] , [ Para [ Str \"e\" ] ] ] ] ] ]",
        ),
        (
            "x\n- a\n  #+caption: c\n  [[./i.png]]\n- e",
            "[ Para [ Str \"x\" ] , BulletList [ [ Para [ Str \"a\" ] , RawBlock (Format \"org\") \"#+caption: c\" , Para [ Image ( \"\" , [] , [] ) [] ( \"./i.png\" , \"\" ) ] ] , [ Para [ Str \"e\" ] ] ] ]",
        ),
        (
            "#+caption: c\n[[./i.png]]\n- a",
            "[ Figure ( \"\" , [] , [] ) (Caption Nothing [ Plain [ Str \"c\" ] ]) [ Plain [ Image ( \"\" , [] , [] ) [] ( \"./i.png\" , \"\" ) ] ] , BulletList [ [ Plain [ Str \"a\" ] ] ] ]",
        ),
    ])
}

#[test]
fn a_drawer_line_ends_a_paragraph_also_without_its_end() -> Result<()> {
    assert_pandoc_blocks(&[
        ("a\n:d:", "[ Para [ Str \"a\" ] , Para [ Str \":d:\" ] ]"),
        (
            "a\n:end:",
            "[ Para [ Str \"a\" ] , Para [ Str \":end:\" ] ]",
        ),
        (
            "a\n:d:\nb",
            "[ Para [ Str \"a\" ] , Para [ Str \":d:\" , SoftBreak , Str \"b\" ] ]",
        ),
        ("a\n :d:", "[ Para [ Str \"a\" ] , Para [ Str \":d:\" ] ]"),
        (
            "a\n:d: x",
            "[ Para [ Str \"a\" , SoftBreak , Str \":d:\" , Space , Str \"x\" ] ]",
        ),
        (
            "- a\n  :d:\n  b",
            "[ BulletList [ [ Para [ Str \"a\" ] , Para [ Str \":d:\" , SoftBreak , Str \"b\" ] ] ] ]",
        ),
        (
            "#+caption: c\n[[./i.png]]\n:d:",
            "[ Figure ( \"\" , [] , [] ) (Caption Nothing [ Plain [ Str \"c\" ] ]) [ Plain [ Image ( \"\" , [] , [] ) [] ( \"./i.png\" , \"\" ) ] ] , Para [ Str \":d:\" ] ]",
        ),
        (
            "z[fn:1]\n\n[fn:1] n\n#+caption: c\n[[./i.png]]\n[fn:2] m",
            "[ Para [ Str \"z\" , Note [ Para [ Str \"n\" ] , Figure ( \"\" , [] , [] ) (Caption Nothing [ Plain [ Str \"c\" ] ]) [ Plain [ Image ( \"\" , [] , [] ) [] ( \"./i.png\" , \"\" ) ] ] ] ] ]",
        ),
    ])
}

#[test]
fn a_block_on_the_line_of_a_footnote_label_keeps_the_definition_open() -> Result<()> {
    assert_pandoc_blocks(&[
        (
            "z[fn:1]\n\n[fn:1] #+begin_quote\nq\n\n\nr\n#+end_quote\ns",
            "[ Para [ Str \"z\" , Note [ BlockQuote [ Para [ Str \"q\" ] , Para [ Str \"r\" ] ] , Para [ Str \"s\" ] ] ] ]",
        ),
        (
            "z[fn:1]\n\n[fn:1] #+begin_quote\nq\n\n\nr\n#+end_quote",
            "[ Para [ Str \"z\" , Note [ BlockQuote [ Para [ Str \"q\" ] , Para [ Str \"r\" ] ] ] ] ]",
        ),
        (
            "z[fn:1]\n\n[fn:1] #+begin_src c\nq\n\n\nr\n#+end_src\ns",
            "[ Para [ Str \"z\" , Note [ CodeBlock ( \"\" , [ \"c\" ] , [] ) \"q\\n\\n\\nr\\n\" , Para [ Str \"s\" ] ] ] ]",
        ),
        (
            "z[fn:1]\n\n[fn:1] :d:\nx\n\n\ny\n:end:\ns",
            "[ Para [ Str \"z\" , Note [ Div ( \"\" , [ \"D\" , \"drawer\" ] , [] ) [ Para [ Str \"x\" ] , Para [ Str \"y\" ] ] , Para [ Str \"s\" ] ] ] ]",
        ),
        (
            "z[fn:1]\n\n[fn:1] \\begin{x}\nq\n\n\nr\n\\end{x}\ns",
            "[ Para [ Str \"z\" , Note [ RawBlock (Format \"latex\") \"\\\\begin{x}\\nq\\n\\n\\nr\\n\\\\end{x}\\n\" , Para [ Str \"s\" ] ] ] ]",
        ),
        (
            "z[fn:1]\n\n[fn:1] #+begin_quote\nq\n#+end_quote\n\ns",
            "[ Para [ Str \"z\" , Note [ BlockQuote [ Para [ Str \"q\" ] ] ] ] , Para [ Str \"s\" ] ]",
        ),
        (
            "z[fn:1]\n\n[fn:1] #+begin_quote\nq\n#+end_quote\n\n\ns",
            "[ Para [ Str \"z\" , Note [ BlockQuote [ Para [ Str \"q\" ] ] ] ] , Para [ Str \"s\" ] ]",
        ),
    ])
}

#[test]
fn the_text_after_a_definition_term_starts_a_block() -> Result<()> {
    assert_pandoc_blocks(&[
        (
            "- a :: : x",
            "[ DefinitionList [ ( [ Str \"a\" ] , [ [ CodeBlock ( \"\" , [] , [] ) \"x\\n\" ] ] ) ] ]",
        ),
        (
            "- a :: : x\n  c",
            "[ DefinitionList [ ( [ Str \"a\" ] , [ [ CodeBlock ( \"\" , [] , [] ) \"x\\n\" , Plain [ Str \"c\" ] ] ] ) ] ]",
        ),
        (
            "- a :: #+begin_quote\n  q\n  #+end_quote",
            "[ DefinitionList [ ( [ Str \"a\" ] , [ [ BlockQuote [ Para [ Str \"q\" ] ] ] ] ) ] ]",
        ),
        (
            "- a :: | x |",
            "[ DefinitionList [ ( [ Str \"a\" ] , [ [ Table ( \"\" , [] , [] ) (Caption Nothing []) [ ( AlignDefault , ColWidthDefault ) ] (TableHead ( \"\" , [] , [] ) []) [ TableBody ( \"\" , [] , [] ) (RowHeadColumns 0) [] [ Row ( \"\" , [] , [] ) [ Cell ( \"\" , [] , [] ) AlignDefault (RowSpan 1) (ColSpan 1) [ Plain [ Str \"x\" ] ] ] ] ] (TableFoot ( \"\" , [] , [] ) []) ] ] ) ] ]",
        ),
        (
            "- a :: - b",
            "[ DefinitionList [ ( [ Str \"a\" ] , [ [ BulletList [ [ Plain [ Str \"b\" ] ] ] ] ] ) ] ]",
        ),
        (
            "- a :: -----",
            "[ DefinitionList [ ( [ Str \"a\" ] , [ [ HorizontalRule ] ] ) ] ]",
        ),
        (
            "- a :: #+key: v",
            "[ DefinitionList [ ( [ Str \"a\" ] , [ [ RawBlock (Format \"org\") \"#+key: v\" ] ] ) ] ]",
        ),
        (
            "- a :: :d:\n  x\n  :end:",
            "[ DefinitionList [ ( [ Str \"a\" ] , [ [ Div ( \"\" , [ \"D\" , \"drawer\" ] , [] ) [ Para [ Str \"x\" ] ] ] ] ) ] ]",
        ),
        (
            "- a :: \\begin{x}\n  y\n  \\end{x}",
            "[ DefinitionList [ ( [ Str \"a\" ] , [ [ RawBlock (Format \"latex\") \"\\\\begin{x}\\n y\\n \\\\end{x}\\n\" ] ] ) ] ]",
        ),
        (
            "- a :: 1. b",
            "[ DefinitionList [ ( [ Str \"a\" ] , [ [ OrderedList ( 1 , DefaultStyle , DefaultDelim ) [ [ Plain [ Str \"b\" ] ] ] ] ] ) ] ]",
        ),
        (
            "- a :: :",
            "[ DefinitionList [ ( [ Str \"a\" ] , [ [ CodeBlock ( \"\" , [] , [] ) \"\\n\" ] ] ) ] ]",
        ),
        (
            "- a :: : x\n- b :: : y",
            "[ DefinitionList [ ( [ Str \"a\" ] , [ [ CodeBlock ( \"\" , [] , [] ) \"x\\n\" ] ] ) , ( [ Str \"b\" ] , [ [ CodeBlock ( \"\" , [] , [] ) \"y\\n\" ] ] ) ] ]",
        ),
        (
            "- a :: : x\n\n  c",
            "[ DefinitionList [ ( [ Str \"a\" ] , [ [ CodeBlock ( \"\" , [] , [] ) \"x\\n\" , Plain [ Str \"c\" ] ] ] ) ] ]",
        ),
    ])
}

#[test]
fn an_item_with_a_headline_as_its_text_has_no_content() -> Result<()> {
    assert_pandoc_blocks(&[
        ("- * b\n  c", "[ BulletList [ [] ] ]"),
        (
            "- a\n  - * b\n  - d",
            "[ BulletList [ [ Plain [ Str \"a\" ] , BulletList [ [] , [ Plain [ Str \"d\" ] ] ] ] ] ]",
        ),
        (
            "- a :: * b",
            "[ DefinitionList [ ( [ Str \"a\" ] , [ [] ] ) ] ]",
        ),
        (
            "- a :: * b\n  c\n- d :: e",
            "[ DefinitionList [ ( [ Str \"a\" ] , [ [] ] ) , ( [ Str \"d\" ] , [ [ Plain [ Str \"e\" ] ] ] ) ] ]",
        ),
        (
            "1. * b",
            "[ OrderedList ( 1 , DefaultStyle , DefaultDelim ) [ [] ] ]",
        ),
        (
            "- [ ] * b",
            "[ BulletList [ [ Plain [ Str \"\\9744\" , Space , Str \"*\" , Space , Str \"b\" ] ] ] ]",
        ),
        ("- ** b", "[ BulletList [ [] ] ]"),
    ])
}

#[test]
fn a_table_that_starts_a_block_body_in_a_bullet_item_is_text() -> Result<()> {
    assert_pandoc_blocks(&[
        (
            "- o\n  #+begin_quote\n  | x |\n  - m\n  #+end_quote",
            "[ BulletList [ [ Para [ Str \"o\" ] , BlockQuote [ Plain [ Str \"|\" , Space , Str \"x\" , Space , Str \"|\" ] , BulletList [ [ Plain [ Str \"m\" ] ] ] ] ] ] ]",
        ),
        (
            "- o\n  #+begin_quote\n  | x |\n  #+end_quote",
            "[ BulletList [ [ Para [ Str \"o\" ] , BlockQuote [ Para [ Str \"|\" , Space , Str \"x\" , Space , Str \"|\" ] ] ] ] ]",
        ),
        (
            "- o\n  #+begin_quote\n  | x |\n  | y |\n  #+end_quote",
            "[ BulletList [ [ Para [ Str \"o\" ] , BlockQuote [ Para [ Str \"|\" , Space , Str \"x\" , Space , Str \"|\" ] , Table ( \"\" , [] , [] ) (Caption Nothing []) [ ( AlignDefault , ColWidthDefault ) ] (TableHead ( \"\" , [] , [] ) []) [ TableBody ( \"\" , [] , [] ) (RowHeadColumns 0) [] [ Row ( \"\" , [] , [] ) [ Cell ( \"\" , [] , [] ) AlignDefault (RowSpan 1) (ColSpan 1) [ Plain [ Str \"y\" ] ] ] ] ] (TableFoot ( \"\" , [] , [] ) []) ] ] ] ]",
        ),
        (
            "- o\n  #+begin_quote\n  | x |\n  y\n  #+end_quote",
            "[ BulletList [ [ Para [ Str \"o\" ] , BlockQuote [ Para [ Str \"|\" , Space , Str \"x\" , Space , Str \"|\" , SoftBreak , Str \"y\" ] ] ] ] ]",
        ),
        (
            "- o\n  #+begin_center\n  | x |\n  - m\n  #+end_center",
            "[ BulletList [ [ Para [ Str \"o\" ] , Div ( \"\" , [ \"center\" ] , [] ) [ Plain [ Str \"|\" , Space , Str \"x\" , Space , Str \"|\" ] , BulletList [ [ Plain [ Str \"m\" ] ] ] ] ] ] ]",
        ),
        (
            "- o\n  :d:\n  | x |\n  - m\n  :end:",
            "[ BulletList [ [ Para [ Str \"o\" ] , Div ( \"\" , [ \"D\" , \"drawer\" ] , [] ) [ Plain [ Str \"|\" , Space , Str \"x\" , Space , Str \"|\" ] , BulletList [ [ Plain [ Str \"m\" ] ] ] ] ] ] ]",
        ),
        (
            "1. o\n   #+begin_quote\n   | x |\n   #+end_quote",
            "[ OrderedList ( 1 , DefaultStyle , DefaultDelim ) [ [ Para [ Str \"o\" ] , BlockQuote [ Para [ Str \"|\" , Space , Str \"x\" , Space , Str \"|\" ] ] ] ] ]",
        ),
        (
            "- o\n  #+begin_quote\n  +---+\n  | x |\n  +---+\n  #+end_quote",
            "[ BulletList [ [ Para [ Str \"o\" ] , BlockQuote [ Para [ Strikeout [ Str \"\\8212\" ] ] , Table ( \"\" , [] , [] ) (Caption Nothing []) [ ( AlignDefault , ColWidthDefault ) ] (TableHead ( \"\" , [] , [] ) []) [ TableBody ( \"\" , [] , [] ) (RowHeadColumns 0) [] [ Row ( \"\" , [] , [] ) [ Cell ( \"\" , [] , [] ) AlignDefault (RowSpan 1) (ColSpan 1) [ Plain [ Str \"x\" ] ] ] ] ] (TableFoot ( \"\" , [] , [] ) []) , Para [ Strikeout [ Str \"\\8212\" ] ] ] ] ] ]",
        ),
        (
            "- o\n  #+begin_quote\n  #+caption: c\n  | x |\n  #+end_quote",
            "[ BulletList [ [ Para [ Str \"o\" ] , BlockQuote [ RawBlock (Format \"org\") \"#+caption: c\" , Table ( \"\" , [] , [] ) (Caption Nothing []) [ ( AlignDefault , ColWidthDefault ) ] (TableHead ( \"\" , [] , [] ) []) [ TableBody ( \"\" , [] , [] ) (RowHeadColumns 0) [] [ Row ( \"\" , [] , [] ) [ Cell ( \"\" , [] , [] ) AlignDefault (RowSpan 1) (ColSpan 1) [ Plain [ Str \"x\" ] ] ] ] ] (TableFoot ( \"\" , [] , [] ) []) ] ] ] ]",
        ),
        (
            "- o\n  #+begin_quote\n\n  | x |\n  #+end_quote",
            "[ BulletList [ [ Para [ Str \"o\" ] , BlockQuote [ Table ( \"\" , [] , [] ) (Caption Nothing []) [ ( AlignDefault , ColWidthDefault ) ] (TableHead ( \"\" , [] , [] ) []) [ TableBody ( \"\" , [] , [] ) (RowHeadColumns 0) [] [ Row ( \"\" , [] , [] ) [ Cell ( \"\" , [] , [] ) AlignDefault (RowSpan 1) (ColSpan 1) [ Plain [ Str \"x\" ] ] ] ] ] (TableFoot ( \"\" , [] , [] ) []) ] ] ] ]",
        ),
        (
            "- o\n  #+begin_quote\n  y\n  | x |\n  #+end_quote",
            "[ BulletList [ [ Para [ Str \"o\" ] , BlockQuote [ Para [ Str \"y\" ] , Table ( \"\" , [] , [] ) (Caption Nothing []) [ ( AlignDefault , ColWidthDefault ) ] (TableHead ( \"\" , [] , [] ) []) [ TableBody ( \"\" , [] , [] ) (RowHeadColumns 0) [] [ Row ( \"\" , [] , [] ) [ Cell ( \"\" , [] , [] ) AlignDefault (RowSpan 1) (ColSpan 1) [ Plain [ Str \"x\" ] ] ] ] ] (TableFoot ( \"\" , [] , [] ) []) ] ] ] ]",
        ),
        (
            "- o :: p\n  #+begin_quote\n  | x |\n  #+end_quote",
            "[ DefinitionList [ ( [ Str \"o\" ] , [ [ Para [ Str \"p\" ] , BlockQuote [ Table ( \"\" , [] , [] ) (Caption Nothing []) [ ( AlignDefault , ColWidthDefault ) ] (TableHead ( \"\" , [] , [] ) []) [ TableBody ( \"\" , [] , [] ) (RowHeadColumns 0) [] [ Row ( \"\" , [] , [] ) [ Cell ( \"\" , [] , [] ) AlignDefault (RowSpan 1) (ColSpan 1) [ Plain [ Str \"x\" ] ] ] ] ] (TableFoot ( \"\" , [] , [] ) []) ] ] ] ) ] ]",
        ),
        (
            "#+begin_quote\n| x |\n#+end_quote",
            "[ BlockQuote [ Table ( \"\" , [] , [] ) (Caption Nothing []) [ ( AlignDefault , ColWidthDefault ) ] (TableHead ( \"\" , [] , [] ) []) [ TableBody ( \"\" , [] , [] ) (RowHeadColumns 0) [] [ Row ( \"\" , [] , [] ) [ Cell ( \"\" , [] , [] ) AlignDefault (RowSpan 1) (ColSpan 1) [ Plain [ Str \"x\" ] ] ] ] ] (TableFoot ( \"\" , [] , [] ) []) ] ]",
        ),
    ])
}

#[test]
fn a_results_line_in_a_block_in_a_list_item_keeps_its_result() -> Result<()> {
    assert_pandoc_blocks(&[
        (
            "- o\n  #+begin_quote\n  #+begin_src c :exports both\n  s\n  #+end_src\n  #+RESULTS:\n  t\n  - m\n  #+end_quote",
            "[ BulletList [ [ Para [ Str \"o\" ] , BlockQuote [ CodeBlock ( \"\" , [ \"c\" ] , [ ( \"exports\" , \"both\" ) ] ) \"s\\n\" , Plain [ Str \"t\" ] , BulletList [ [ Plain [ Str \"m\" ] ] ] ] ] ] ]",
        ),
        (
            "- o\n  #+begin_quote\n  #+begin_src c :exports both\n  s\n  #+end_src\n  #+RESULTS:\n  t\n  #+end_quote",
            "[ BulletList [ [ Para [ Str \"o\" ] , BlockQuote [ CodeBlock ( \"\" , [ \"c\" ] , [ ( \"exports\" , \"both\" ) ] ) \"s\\n\" , Para [ Str \"t\" ] ] ] ] ]",
        ),
        (
            "- o\n  #+begin_quote\n  #+begin_src c :exports both\n  s\n  #+end_src\n  #+RESULTS:\n  : r\n  - m\n  #+end_quote",
            "[ BulletList [ [ Para [ Str \"o\" ] , BlockQuote [ CodeBlock ( \"\" , [ \"c\" ] , [ ( \"exports\" , \"both\" ) ] ) \"s\\n\" , CodeBlock ( \"\" , [] , [] ) \"r\\n\" , BulletList [ [ Plain [ Str \"m\" ] ] ] ] ] ] ]",
        ),
        (
            "- o\n  #+begin_quote\n  #+begin_src c :exports both\n  s\n  #+end_src\n  #+RESULTS:\n  #+end_quote",
            "[ BulletList [ [ Para [ Str \"o\" ] , BlockQuote [ CodeBlock ( \"\" , [ \"c\" ] , [ ( \"exports\" , \"both\" ) ] ) \"s\\n\" ] ] ] ]",
        ),
        (
            "- o\n  #+begin_src c :exports both\n  s\n  #+end_src\n  #+RESULTS:\n  t\n  - m",
            "[ BulletList [ [ Para [ Str \"o\" ] , CodeBlock ( \"\" , [ \"c\" ] , [ ( \"exports\" , \"both\" ) ] ) \"s\\n\" , RawBlock (Format \"org\") \"#+RESULTS:\" , Para [ Str \"t\" ] , BulletList [ [ Plain [ Str \"m\" ] ] ] ] ] ]",
        ),
    ])
}

/// Checks each included file against the blocks that the oracle gives for a
/// document that includes it.
fn assert_included_blocks(cases: &[(&str, &str)]) -> Result<()> {
    let Some(Reader::Text(native)) = weavon_native::reader("native") else {
        return Err(Error::App("Missing native reader.".into()));
    };
    let Some(Reader::Text(org)) = reader("org") else {
        return Err(Error::App("Missing Org reader.".into()));
    };
    let mut options = ReaderOptions::default();
    options.extensions = default_extensions("org");
    options.columns = 72;
    for (file, expected) in cases {
        let expected = native.read(
            &Sources::from_text(*expected),
            &ReaderOptions::default(),
            &mut Context::pure(),
        )?;
        let mut host = PureHost::default();
        host.files.insert("f.org".into(), file.as_bytes().to_vec());
        let actual = org.read(
            &Sources::from_text("#+include: \"f.org\"\n"),
            &options,
            &mut Context::new(Box::new(host)),
        )?;
        assert_eq!(actual.blocks, expected.blocks, "{file:?}");
    }
    Ok(())
}

#[test]
fn the_last_line_of_an_included_file_without_a_newline_starts_no_item() -> Result<()> {
    assert_included_blocks(&[
        (
            "- k :: v\n\n  c",
            "[ DefinitionList [ ( [ Str \"k\" ] , [ [ Plain [ Str \"v\" ] ] ] ) ] , Plain [ Str \"c\" ] ]",
        ),
        ("- a", "[ Plain [ Str \"-\" , Space , Str \"a\" ] ]"),
        (
            "- a\n- b",
            "[ BulletList [ [ Plain [ Str \"a\" ] ] ] , Plain [ Str \"-\" , Space , Str \"b\" ] ]",
        ),
        (
            "- a\n  b",
            "[ BulletList [ [ Plain [ Str \"a\" ] ] ] , Plain [ Str \"b\" ] ]",
        ),
        (
            "- a\n  - n",
            "[ BulletList [ [ Plain [ Str \"a\" ] ] ] , Plain [ Str \"-\" , Space , Str \"n\" ] ]",
        ),
        (
            "- a :: b",
            "[ Plain [ Str \"-\" , Space , Str \"a\" , Space , Str \"::\" , Space , Str \"b\" ] ]",
        ),
        (
            "- a :: b\n- c :: d",
            "[ DefinitionList [ ( [ Str \"a\" ] , [ [ Plain [ Str \"b\" ] ] ] ) ] , Plain [ Str \"-\" , Space , Str \"c\" , Space , Str \"::\" , Space , Str \"d\" ] ]",
        ),
        (
            "x\n- b",
            "[ Para [ Str \"x\" ] , Plain [ Str \"-\" , Space , Str \"b\" ] ]",
        ),
        (
            "* h\n- b",
            "[ Header 1 ( \"h\" , [] , [] ) [ Str \"h\" ] , Plain [ Str \"-\" , Space , Str \"b\" ] ]",
        ),
        (
            "- a\n\n- b",
            "[ BulletList [ [ Plain [ Str \"a\" ] ] ] , Plain [ Str \"-\" , Space , Str \"b\" ] ]",
        ),
        (
            "- a\n  b\n\n  c",
            "[ BulletList [ [ Plain [ Str \"a\" , SoftBreak , Str \"b\" ] ] ] , Plain [ Str \"c\" ] ]",
        ),
        (
            "- a\n  # c",
            "[ BulletList [ [ Plain [ Str \"a\" ] ] ] , Plain [ Str \"#\" , Space , Str \"c\" ] ]",
        ),
        (
            "- a\n  :d:",
            "[ BulletList [ [ Plain [ Str \"a\" ] ] ] , Plain [ Str \":d:\" ] ]",
        ),
        (
            "1. a\n   b",
            "[ OrderedList ( 1 , DefaultStyle , DefaultDelim ) [ [ Plain [ Str \"a\" ] ] ] , Plain [ Str \"b\" ] ]",
        ),
        ("x\ny", "[ Plain [ Str \"x\" , SoftBreak , Str \"y\" ] ]"),
        ("p\n\nq", "[ Para [ Str \"p\" ] , Plain [ Str \"q\" ] ]"),
        (
            "- k :: v\n\n  c\n",
            "[ DefinitionList [ ( [ Str \"k\" ] , [ [ Para [ Str \"v\" ] , Plain [ Str \"c\" ] ] ] ) ] ]",
        ),
    ])
}

#[test]
fn the_name_of_an_image_paragraph_is_also_its_title() -> Result<()> {
    assert_pandoc_blocks(&[
        (
            "#+name: n\n[[./i.png]]",
            "[ Para [ Image ( \"n\" , [] , [] ) [] ( \"./i.png\" , \"n\" ) ] ]",
        ),
        (
            "#+name: n\n#+attr_html: :width 5\n[[./i.png]]",
            "[ Para [ Image ( \"n\" , [] , [ ( \"width\" , \"5\" ) ] ) [] ( \"./i.png\" , \"n\" ) ] ]",
        ),
        (
            "#+name: n\n[[./i.png]]\n- a",
            "[ Para [ Image ( \"n\" , [] , [] ) [] ( \"./i.png\" , \"n\" ) ] , BulletList [ [ Plain [ Str \"a\" ] ] ] ]",
        ),
        (
            "#+attr_html: :width 5\n[[./i.png]]",
            "[ Para [ Image ( \"\" , [] , [ ( \"width\" , \"5\" ) ] ) [] ( \"./i.png\" , \"\" ) ] ]",
        ),
        (
            "#+name: n\n#+caption: c\n[[./i.png]]",
            "[ Figure ( \"n\" , [] , [] ) (Caption Nothing [ Plain [ Str \"c\" ] ]) [ Plain [ Image ( \"\" , [] , [] ) [] ( \"./i.png\" , \"\" ) ] ] ]",
        ),
    ])
}

#[test]
fn a_drawer_may_have_an_empty_name() -> Result<()> {
    assert_pandoc_blocks(&[
        ("a\n::", "[ Para [ Str \"a\" ] , Para [ Str \"::\" ] ]"),
        (
            "a\n::\nb",
            "[ Para [ Str \"a\" ] , Para [ Str \"::\" , SoftBreak , Str \"b\" ] ]",
        ),
        (
            "::\nx\n:end:",
            "[ Div ( \"\" , [ \"\" , \"drawer\" ] , [] ) [ Para [ Str \"x\" ] ] ]",
        ),
        (
            "a\n::\nx\n:end:",
            "[ Para [ Str \"a\" ] , Div ( \"\" , [ \"\" , \"drawer\" ] , [] ) [ Para [ Str \"x\" ] ] ]",
        ),
        (
            "- a\n  ::",
            "[ BulletList [ [ Para [ Str \"a\" ] , Para [ Str \"::\" ] ] ] ]",
        ),
        (
            "- a\n  ::\n  x\n  :end:",
            "[ BulletList [ [ Para [ Str \"a\" ] , Div ( \"\" , [ \"\" , \"drawer\" ] , [] ) [ Para [ Str \"x\" ] ] ] ] ]",
        ),
        ("a\n:::", "[ Para [ Str \"a\" , SoftBreak , Str \":::\" ] ]"),
        (
            "a\n::\n\nz",
            "[ Para [ Str \"a\" ] , Para [ Str \"::\" ] , Para [ Str \"z\" ] ]",
        ),
    ])
}

#[test]
fn an_included_file_that_ends_in_a_keyword_or_headline_without_a_newline_is_not_included()
-> Result<()> {
    let raw = "[ RawBlock (Format \"org\") \"#+include: \\\"f.org\\\"\" ]";
    assert_included_blocks(&[
        ("- a\n  #+key: v", raw),
        ("#+key: v", raw),
        ("a\n#+title: x", raw),
        ("#+begin_src", raw),
        ("x\n\n** h", raw),
        ("* ", raw),
        ("#+macro:", raw),
        ("#+link: ", raw),
        ("#+options: x", "[]"),
        ("#+macro: m", "[]"),
        ("#+link: a b", "[]"),
        ("*x", "[ Plain [ Str \"*x\" ] ]"),
        (
            "#+begin_quote\nq\n#+end_quote",
            "[ BlockQuote [ Para [ Str \"q\" ] ] ]",
        ),
        (
            "- a\n  #+key: v\n",
            "[ BulletList [ [ Para [ Str \"a\" ] , RawBlock (Format \"org\") \"#+key: v\" ] ] ]",
        ),
    ])
}

#[test]
fn the_last_line_of_an_included_file_without_a_newline_cannot_end_a_block_that_needs_one()
-> Result<()> {
    assert_included_blocks(&[
        (
            "x\n-----",
            "[ Plain [ Str \"x\" , SoftBreak , Str \"\\8212\\8211\" ] ]",
        ),
        ("-----", "[ Plain [ Str \"\\8212\\8211\" ] ]"),
        ("x\n#", "[ Plain [ Str \"x\" , SoftBreak , Str \"#\" ] ]"),
        ("#", "[ Plain [ Str \"#\" ] ]"),
        (
            "x\n:d:",
            "[ Plain [ Str \"x\" , SoftBreak , Str \":d:\" ] ]",
        ),
        ("x\n::", "[ Plain [ Str \"x\" , SoftBreak , Str \"::\" ] ]"),
        ("x\n-----\n", "[ Para [ Str \"x\" ] , HorizontalRule ]"),
    ])
}

#[test]
fn a_drawer_line_named_end_opens_a_drawer_that_the_next_end_line_closes() -> Result<()> {
    let end_drawer = "Div ( \"\" , [ \"END\" , \"drawer\" ] , [] )";
    assert_pandoc_blocks(&[
        (
            ":END:\nx\n:END:",
            &format!("[ {end_drawer} [ Para [ Str \"x\" ] ] ]"),
        ),
        (":END:\n:END:", &format!("[ {end_drawer} [] ]")),
        (
            ":END:\nx\n:END:\ny\n:END:",
            &format!(
                "[ {end_drawer} [ Para [ Str \"x\" ] ] , Para [ Str \"y\" ] , Para [ Str \":END:\" ] ]"
            ),
        ),
        (
            "a\n:END:\nx\n:END:",
            &format!("[ Para [ Str \"a\" ] , {end_drawer} [ Para [ Str \"x\" ] ] ]"),
        ),
        (
            "- a\n  :END:\n  x\n  :END:",
            &format!(
                "[ BulletList [ [ Para [ Str \"a\" ] , {end_drawer} [ Para [ Str \"x\" ] ] ] ] ]"
            ),
        ),
        (
            ":END:\nx",
            "[ Para [ Str \":END:\" , SoftBreak , Str \"x\" ] ]",
        ),
    ])
}

#[test]
fn a_drawer_name_is_any_text_without_a_space_or_a_colon() -> Result<()> {
    assert_pandoc_blocks(&[
        (
            ":a.b:\nx\n:END:",
            "[ Div ( \"\" , [ \"A.B\" , \"drawer\" ] , [] ) [ Para [ Str \"x\" ] ] ]",
        ),
        (
            ":a!b:\nx\n:end:",
            "[ Div ( \"\" , [ \"A!B\" , \"drawer\" ] , [] ) [ Para [ Str \"x\" ] ] ]",
        ),
        (
            ":a b:\nx\n:END:",
            "[ Para [ Str \":a\" , Space , Str \"b:\" , SoftBreak , Str \"x\" ] , Para [ Str \":END:\" ] ]",
        ),
        (
            ":a:b:\nx\n:END:",
            "[ Para [ Str \":a:b:\" , SoftBreak , Str \"x\" ] , Para [ Str \":END:\" ] ]",
        ),
    ])
}

#[test]
fn a_drawer_runs_past_a_headline_to_its_end_line() -> Result<()> {
    assert_pandoc_blocks(&[
        (
            ":foo:\nx\n* H\ny\n:END:\nz",
            "[ Div ( \"\" , [ \"FOO\" , \"drawer\" ] , [] ) [ Para [ Str \"x\" ] ] , Para [ Str \"z\" ] ]",
        ),
        (
            "* A\n:foo:\n* H\n:END:",
            "[ Header 1 ( \"a\" , [] , [] ) [ Str \"A\" ] , Div ( \"\" , [ \"FOO\" , \"drawer\" ] , [] ) [] ]",
        ),
        (
            ":foo:\nx\n* H",
            "[ Para [ Str \":foo:\" , SoftBreak , Str \"x\" ] , Header 1 ( \"h\" , [] , [] ) [ Str \"H\" ] ]",
        ),
    ])
}

#[test]
fn a_logbook_drawer_is_hidden_unless_the_drawer_option_names_it() -> Result<()> {
    let logbook = "[ Div ( \"\" , [ \"LOGBOOK\" , \"drawer\" ] , [] ) [ Para [ Str \"x\" ] ] ]";
    assert_pandoc_blocks(&[
        (":LOGBOOK:\nx\n:END:", "[]"),
        (
            "* H\n:logbook:\nx\n:end:",
            "[ Header 1 ( \"h\" , [] , [] ) [ Str \"H\" ] ]",
        ),
        ("#+options: d:t\n:LOGBOOK:\nx\n:END:", logbook),
        ("#+options: d:(not \"FOO\")\n:LOGBOOK:\nx\n:END:", logbook),
    ])
}

#[test]
fn a_counter_cookie_is_digits_or_one_letter_and_a_bullet_item_drops_it() -> Result<()> {
    assert_pandoc_blocks(&[
        ("- [@3] a", "[ BulletList [ [ Plain [ Str \"a\" ] ] ] ]"),
        ("- [@3]", "[ BulletList [ [] ] ]"),
        (
            "- [@3] [ ] a",
            "[ BulletList [ [ Plain [ Str \"\\9744\" , Space , Str \"a\" ] ] ] ]",
        ),
        (
            "- [@3] a :: b",
            "[ DefinitionList [ ( [ Str \"a\" ] , [ [ Plain [ Str \"b\" ] ] ] ) ] ]",
        ),
        (
            "- a\n- [@x] b",
            "[ BulletList [ [ Plain [ Str \"a\" ] ] , [ Plain [ Str \"b\" ] ] ] ]",
        ),
        (
            "1. [@x] a",
            "[ OrderedList ( 24 , DefaultStyle , DefaultDelim ) [ [ Plain [ Str \"a\" ] ] ] ]",
        ),
        (
            "1. [@A] a",
            "[ OrderedList ( 1 , DefaultStyle , DefaultDelim ) [ [ Plain [ Str \"a\" ] ] ] ]",
        ),
        (
            "1. [@99999999999999999999] a",
            "[ OrderedList ( 7766279631452241919 , DefaultStyle , DefaultDelim ) [ [ Plain [ Str \"a\" ] ] ] ]",
        ),
        (
            "1. [@ab] a",
            "[ OrderedList ( 1 , DefaultStyle , DefaultDelim ) [ [ Plain [ Str \"[@ab]\" , Space , Str \"a\" ] ] ] ]",
        ),
        (
            "- [@-1] a",
            "[ BulletList [ [ Plain [ Str \"[@-1]\" , Space , Str \"a\" ] ] ] ]",
        ),
    ])
}

#[test]
fn an_export_option_without_a_colon_is_reported_as_unknown() -> Result<()> {
    let mut context = Context::pure();
    read("#+options: x toc:nil z\n", &mut context)?;
    let messages: Vec<String> = context
        .log()
        .iter()
        .map(|message| message.text().to_string())
        .collect();
    assert_eq!(
        messages,
        [
            "Ignoring unknown Org export option: x",
            "Ignoring unknown Org export option: z"
        ]
    );
    Ok(())
}

#[test]
fn an_unterminated_last_comment_or_fixed_width_line_of_an_included_file_is_plain_text() -> Result<()>
{
    let raw = "[ RawBlock (Format \"org\") \"#+include: \\\"f.org\\\"\" ]";
    let comment = "Plain [ Str \"#\" , Space , Str \"c\" ]";
    let fixed = "Plain [ Str \":\" , Space , Str \"x\" ]";
    assert_included_blocks(&[
        ("# c", raw),
        (" # c", raw),
        ("#\n# c", raw),
        ("# d\n# c", raw),
        ("\n# c", &format!("[ {comment} ]")),
        ("#+title: t\n# c", &format!("[ {comment} ]")),
        ("x\n# c", &format!("[ Para [ Str \"x\" ] , {comment} ]")),
        ("x\n # c", &format!("[ Para [ Str \"x\" ] , {comment} ]")),
        (
            "- a\n# d\n# c",
            &format!("[ BulletList [ [ Plain [ Str \"a\" ] ] ] , {comment} ]"),
        ),
        (": x", &format!("[ {fixed} ]")),
        (" : x", &format!("[ {fixed} ]")),
        (
            ": y\n: x",
            &format!("[ CodeBlock ( \"\" , [] , [] ) \"y\\n\" , {fixed} ]"),
        ),
        (
            "- a\n\n: x",
            &format!("[ BulletList [ [ Plain [ Str \"a\" ] ] ] , {fixed} ]"),
        ),
        ("# c\n", "[]"),
        (": x\n", "[ CodeBlock ( \"\" , [] , [] ) \"x\\n\" ]"),
    ])
}

#[test]
fn an_unterminated_last_keyword_that_reads_to_the_end_after_a_list_item_gives_no_block()
-> Result<()> {
    let list = "[ BulletList [ [ Plain [ Str \"a\" ] ] ] ]";
    assert_included_blocks(&[
        ("- a\n #+macro: m", list),
        ("- a\n #+link: a b", list),
        ("- a\n #+options: x", list),
        (
            "- a\n  - b\n #+macro: m",
            "[ BulletList [ [ Plain [ Str \"a\" ] , BulletList [ [ Plain [ Str \"b\" ] ] ] ] ] ]",
        ),
    ])
}

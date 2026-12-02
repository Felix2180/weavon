use weavon_ast::{Block, MetaValue};
use weavon_core::{CompatMode, PureHost, default_extensions};

use super::*;
use crate::util::stringify_blocks;

fn context(files: &[(&str, &str)]) -> Context {
    let mut host = PureHost::sandboxed();
    for (path, text) in files {
        host.files.insert((*path).into(), text.as_bytes().to_vec());
    }
    Context::new(Box::new(host)).with_compat(CompatMode::Native)
}

fn read(text: &str, context: &mut Context) -> Pandoc {
    let mut options = ReaderOptions::default();
    options.extensions = default_extensions("markdown");
    weavon_markdown::read_markdown(text, "main.md", &options, context).unwrap()
}

fn options(source: &str) -> IncludeOptions {
    IncludeOptions {
        source_file: Some(source.to_owned()),
        ..IncludeOptions::default()
    }
}

fn expand(text: &str, files: &[(&str, &str)]) -> (Pandoc, Vec<String>) {
    let mut context = context(files);
    let mut doc = read(text, &mut context);
    let included = expand_includes(&mut doc, &options("main.md"), &mut context).unwrap();
    (doc, included)
}

#[test]
fn a_fenced_div_includes_a_file() {
    let (doc, included) = expand(
        "Before\n\n::: {.include file=\"part.md\"}\n:::\n\nAfter\n",
        &[("part.md", "# Part\n\nPart text.\n")],
    );
    assert_eq!(included, ["part.md"]);
    assert_eq!(doc.blocks.len(), 4);
    assert!(matches!(&doc.blocks[1], Block::Header(b) if b.0 == 1));
    assert_eq!(
        stringify_blocks(&doc.blocks),
        "Before Part Part text. After"
    );
}

#[test]
fn paragraph_directives_include_files_relative_to_the_including_file() {
    let (doc, included) = expand(
        "!include docs/a.md\n\n{{< include docs/b.md >}}\n",
        &[
            ("docs/a.md", "A text.\n\n!include sub/c.md\n"),
            ("docs/sub/c.md", "C text.\n"),
            ("docs/b.md", "B text.\n"),
        ],
    );
    assert_eq!(included, ["docs/a.md", "docs/sub/c.md", "docs/b.md"]);
    assert_eq!(stringify_blocks(&doc.blocks), "A text. C text. B text.");
}

#[test]
fn line_ranges_select_lines() {
    let file = "one\ntwo\nthree\nfour\nfive\n";
    let cases = [
        ("2-3", "two\nthree"),
        ("4-", "four\nfive"),
        ("-2", "one\ntwo"),
        ("5", "five"),
    ];
    for (range, expected) in cases {
        let (doc, _) = expand(
            &format!("!include f.txt lines={range} code=text\n"),
            &[("f.txt", file)],
        );
        assert_eq!(
            doc.blocks,
            [Block::code_block(
                Attr::new("", vec!["text".into()], vec![]),
                expected.into()
            )],
            "{range}"
        );
    }
}

#[test]
fn snippet_markers_code_and_dedent() {
    let source = "fn other() {}\nmod m {\n    // [start:main]\n    fn main() {\n        run();\n    }\n    // [end:main]\n}\n";
    let (doc, _) = expand(
        "::: {.include file=\"src/lib.rs\" start=\"[start:main]\" end=\"[end:main]\" code=\"rust\" dedent=\"true\"}\n:::\n",
        &[("src/lib.rs", source)],
    );
    assert_eq!(
        doc.blocks,
        [Block::code_block(
            Attr::new("", vec!["rust".into()], vec![]),
            "fn main() {\n    run();\n}".into()
        )]
    );
}

#[test]
fn headings_shift_and_clamp() {
    let (doc, _) = expand(
        "!include ch.md shift-headings=1\n",
        &[("ch.md", "# One\n\n## Two\n\n###### Six\n")],
    );
    let levels: Vec<i64> = doc
        .blocks
        .iter()
        .filter_map(|block| match block {
            Block::Header(b) => {
                let (level, _, _) = &**b;
                Some(*level)
            }
            _ => None,
        })
        .collect();
    assert_eq!(levels, [2, 3, 6]);
}

#[test]
fn metadata_merges_recursively_and_the_parent_wins() {
    let (doc, _) = expand(
        "---\ntitle: Main\n---\n\n!include a.md\n",
        &[
            ("a.md", "---\ntitle: A\nauthor: Ann\n---\n\n!include b.md\n"),
            ("b.md", "---\nauthor: Bob\ndate: 2026\n---\n\nB.\n"),
        ],
    );
    let text = |key: &str| match doc.meta.get(key) {
        Some(MetaValue::MetaInlines(inlines)) => crate::util::stringify(inlines),
        other => panic!("{key}: {other:?}"),
    };
    assert_eq!(text("title"), "Main");
    assert_eq!(text("author"), "Ann");
    assert_eq!(text("date"), "2026");
}

#[test]
fn a_cycle_is_an_error_with_the_chain() {
    let mut context = context(&[("a.md", "!include b.md\n"), ("b.md", "!include a.md\n")]);
    let mut doc = read("!include b.md\n", &mut context);
    let error = expand_includes(&mut doc, &options("a.md"), &mut context).unwrap_err();
    assert_eq!(
        error,
        Error::App("include cycle: a.md -> b.md -> a.md".into())
    );
    let diagnostic = &context.diagnostics()[0];
    assert_eq!(diagnostic.code, "E_INCLUDE_CYCLE");
    assert_eq!(diagnostic.severity, weavon_core::Severity::Error);
    assert!(diagnostic.message.contains("a.md -> b.md -> a.md"));
}

#[test]
fn a_self_include_without_a_root_name_stops_at_the_cycle() {
    let mut context = context(&[("loop.md", "!include loop.md\n")]);
    let mut doc = read("!include loop.md\n", &mut context);
    let error = expand_includes(&mut doc, &IncludeOptions::default(), &mut context).unwrap_err();
    assert_eq!(
        error,
        Error::App("include cycle: loop.md -> loop.md".into())
    );
}

#[test]
fn the_depth_limit_stops_deep_includes() {
    let files: Vec<(String, String)> = (0..5)
        .map(|n| (format!("f{n}.md"), format!("!include f{}.md\n", n + 1)))
        .collect();
    let refs: Vec<(&str, &str)> = files
        .iter()
        .map(|(path, text)| (path.as_str(), text.as_str()))
        .collect();
    let mut context = context(&refs);
    let mut doc = read("!include f0.md\n", &mut context);
    let options = IncludeOptions {
        max_depth: 3,
        ..options("main.md")
    };
    assert!(expand_includes(&mut doc, &options, &mut context).is_err());
    assert_eq!(context.diagnostics()[0].code, "E_INCLUDE_DEPTH");
}

#[test]
fn a_missing_file_and_a_bad_range_are_errors() {
    let mut context = context(&[("a.md", "a\n")]);
    let mut doc = read("!include missing.md\n", &mut context);
    assert!(expand_includes(&mut doc, &options("main.md"), &mut context).is_err());
    assert_eq!(context.diagnostics()[0].code, "E_INCLUDE_READ");

    let mut context = self::context(&[("a.md", "a\n")]);
    let mut doc = read("!include a.md lines=3-1\n", &mut context);
    assert!(expand_includes(&mut doc, &options("main.md"), &mut context).is_err());
    assert_eq!(context.diagnostics()[0].code, "E_INCLUDE_DIRECTIVE");
}

#[test]
fn nested_containers_and_other_formats_are_expanded() {
    let (doc, _) = expand(
        "> !include q.html\n",
        &[("q.html", "<p>From <em>HTML</em></p>\n")],
    );
    let Block::BlockQuote(children) = &doc.blocks[0] else {
        panic!("{:?}", doc.blocks);
    };
    assert_eq!(stringify_blocks(children), "From HTML");
}

#[test]
fn ordinary_paragraphs_are_not_directives() {
    assert!(Directive::from_inlines(&[Inline::Str("!include".into())]).is_none());
    let (doc, included) = expand("Text about !include here.\n", &[]);
    assert!(included.is_empty());
    assert_eq!(stringify_blocks(&doc.blocks), "Text about !include here.");
}

fn expand_error(text: &str, files: &[(&str, &str)], options: &IncludeOptions) -> String {
    let mut context = context(files);
    let mut doc = read(text, &mut context);
    assert!(expand_includes(&mut doc, options, &mut context).is_err());
    context.diagnostics()[0].code.to_string()
}

#[test]
fn files_outside_the_root_are_rejected() {
    let files = [
        ("/tmp/secret.txt", "SECRET\n"),
        ("/etc/hosts", "127.0.0.1 localhost\n"),
        ("/w/secret.txt", "SECRET\n"),
        ("/w/docs/part.md", "Part.\n"),
    ];
    let root = options("/w/docs/main.md");
    for text in [
        "!include /etc/hosts\n",
        "!include /tmp/secret.txt code=\n",
        "!include ../secret.txt\n",
        "::: {.include file=\"sub/../../secret.txt\"}\n:::\n",
    ] {
        assert_eq!(
            expand_error(text, &files, &root),
            "E_INCLUDE_OUTSIDE_ROOT",
            "{text}"
        );
    }
    // A relative root document: the root is its folder.
    assert_eq!(
        expand_error(
            "!include ../secret.txt\n",
            &[("secret.txt", "x\n")],
            &options("docs/main.md")
        ),
        "E_INCLUDE_OUTSIDE_ROOT"
    );
    // A wider root or the opt-out permits the file.
    for options in [
        IncludeOptions {
            root: Some("/w".to_owned()),
            ..options("/w/docs/main.md")
        },
        IncludeOptions {
            allow_outside_root: true,
            ..options("/w/docs/main.md")
        },
    ] {
        let mut context = context(&files);
        let mut doc = read("!include ../secret.txt\n\n!include part.md\n", &mut context);
        let included = expand_includes(&mut doc, &options, &mut context).unwrap();
        assert_eq!(included, ["/w/secret.txt", "/w/docs/part.md"]);
    }
}

#[test]
fn an_include_bomb_stops_at_the_budget() {
    // Ten files, each includes the next one four times: 4^9 expansions
    // without a budget.
    let files: Vec<(String, String)> = (0..10)
        .map(|n| {
            let text = if n == 9 {
                "Leaf text.\n".to_owned()
            } else {
                format!("!include f{}.md\n\n", n + 1).repeat(4)
            };
            (format!("f{n}.md"), text)
        })
        .collect();
    let refs: Vec<(&str, &str)> = files
        .iter()
        .map(|(path, text)| (path.as_str(), text.as_str()))
        .collect();
    let started = std::time::Instant::now();
    assert_eq!(
        expand_error("!include f0.md\n", &refs, &options("main.md")),
        "E_INCLUDE_BUDGET"
    );
    assert!(started.elapsed() < std::time::Duration::from_secs(5));
    let bytes = IncludeOptions {
        max_total_bytes: Some(100),
        ..options("main.md")
    };
    assert_eq!(
        expand_error("!include f0.md\n", &refs, &bytes),
        "E_INCLUDE_BUDGET"
    );
}

#[test]
fn repeated_includes_use_the_cache_and_count_each_expansion() {
    let mut context = context(&[("a.md", "A text.\n\n!include b.md\n"), ("b.md", "Bee.\n")]);
    let mut doc = read(
        "!include a.md\n\n!include a.md\n\n::: {.include file=\"a.md\" shift-headings=\"1\"}\n:::\n",
        &mut context,
    );
    let included = expand_includes(&mut doc, &options("main.md"), &mut context).unwrap();
    assert_eq!(included, ["a.md", "b.md"]);
    assert_eq!(
        stringify_blocks(&doc.blocks),
        "A text. Bee. A text. Bee. A text. Bee."
    );
    let options = IncludeOptions {
        max_expansions: 5,
        ..options("main.md")
    };
    let mut doc = read(
        "!include a.md\n\n!include a.md\n\n!include a.md\n",
        &mut context,
    );
    assert!(expand_includes(&mut doc, &options, &mut context).is_err());
}

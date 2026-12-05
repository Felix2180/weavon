use weavon_archive::zip::ArchiveWriter;
use weavon_ast::callout::{Callout, CalloutCollapse, CalloutKind};
use weavon_ast::walk::walk_inlines_mut;
use weavon_ast::{Block, Inline, MetaValue, Pandoc};
use weavon_core::shared::{stringify, stringify_meta};
use weavon_core::{CompatMode, Context, Reader, ReaderOptions};

use crate::formats;
use crate::importers::confluence::read_confluence;
use crate::importers::notion::{clean_notion_path, read_notion, strip_notion_uuid};

/// Minimal valid 1x1 red PNG for testing media deduplication and storage.
const SAMPLE_PNG: &[u8] = &[
    137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 1, 0, 0, 0, 1, 8, 2, 0,
    0, 0, 144, 119, 83, 222, 0, 0, 0, 12, 73, 68, 65, 84, 8, 215, 99, 248, 207, 192, 0, 0, 3, 1, 1,
    0, 24, 221, 141, 176, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
];

fn make_zip(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut writer = ArchiveWriter::new();
    for (name, data) in entries {
        let _ = writer.write_deflated(name, data);
    }
    writer.finish().unwrap_or_default()
}

fn collect_links(doc: &Pandoc) -> Vec<String> {
    let mut urls = Vec::new();
    let mut clone = doc.clone();
    walk_inlines_mut(&mut clone, |inline| {
        if let Inline::Link(b) = inline {
            urls.push(b.2.url.to_string());
        }
    });
    urls
}

fn collect_images(doc: &Pandoc) -> Vec<String> {
    let mut urls = Vec::new();
    let mut clone = doc.clone();
    walk_inlines_mut(&mut clone, |inline| {
        if let Inline::Image(b) = inline {
            urls.push(b.2.url.to_string());
        }
    });
    urls
}

#[test]
fn notion_uuid_stripping_and_path_cleaning() {
    assert_eq!(
        strip_notion_uuid("Project Spec 4a1b2c3d4e5f60718293a4b5c6d7e8f9"),
        "Project Spec"
    );
    assert_eq!(strip_notion_uuid("Regular Title"), "Regular Title");
    assert_eq!(
        clean_notion_path("Project%20Spec%204a1b2c3d4e5f60718293a4b5c6d7e8f9.md"),
        "project-spec.md"
    );
    assert_eq!(
        clean_notion_path(
            "Workspace%200123456789abcdef0123456789abcdef/Diagram%20a1b2c3d4e5f60718293a4b5c6d7e8f90.png"
        ),
        "workspace/diagram.png"
    );
}

#[test]
fn notion_zip_markdown_export_handles_uuids_callouts_toggles_media_and_tasks() {
    let root_md = concat!(
        "# Project Spec\n",
        "Author: Alice\n",
        "Status: Active\n",
        "Date: 2026-03-01\n\n",
        "See [Sub Page](Sub%20Page%200123456789abcdef0123456789abcdef.md).\n\n",
        "![Hero](Project%20Spec%204a1b2c3d4e5f60718293a4b5c6d7e8f9/Hero%20aaaa1111bbbb2222cccc3333dddd4444.png)\n\n",
        "<aside>\n💡 Use pure Rust for fast builds.\n</aside>\n\n",
        "<details>\n<summary>Architecture Details</summary>\n\nHidden toggle body.\n</details>\n\n",
        "- [x] Ship importer\n",
        "- [ ] Celebrate\n",
    );
    let sub_md = concat!(
        "# Sub Page\n\n",
        "![Duplicate](Sub%20Page%200123456789abcdef0123456789abcdef/Copy%20eeee5555ffff66667777888899990000.png)\n",
    );
    let inner_zip = make_zip(&[
        (
            "Project Spec 4a1b2c3d4e5f60718293a4b5c6d7e8f9.md",
            root_md.as_bytes(),
        ),
        (
            "Sub Page 0123456789abcdef0123456789abcdef.md",
            sub_md.as_bytes(),
        ),
        (
            "Project Spec 4a1b2c3d4e5f60718293a4b5c6d7e8f9/Hero aaaa1111bbbb2222cccc3333dddd4444.png",
            SAMPLE_PNG,
        ),
        (
            "Sub Page 0123456789abcdef0123456789abcdef/Copy eeee5555ffff66667777888899990000.png",
            SAMPLE_PNG,
        ),
    ]);
    // Wrap in an outer Notion Export-*.zip to verify bounded nested ZIP unpacking.
    let outer_zip = make_zip(&[("Export-4a1b2c3d-part-1.zip", &inner_zip)]);

    let mut ctx = Context::pure().with_compat(CompatMode::Native);
    let doc = read_notion(&outer_zip, &ReaderOptions::default(), &mut ctx)
        .ok()
        .unwrap_or_default();

    // Metadata extracted from Notion properties.
    assert_eq!(
        doc.meta
            .get("title")
            .map(|v| stringify_meta(v).into_string())
            .as_deref(),
        Some("Project Spec")
    );
    assert_eq!(
        doc.meta
            .get("date")
            .map(|v| stringify_meta(v).into_string())
            .as_deref(),
        Some("2026-03-01")
    );
    assert!(matches!(
        doc.meta.get("author"),
        Some(MetaValue::MetaList(_))
    ));

    // Internal link rewritten to clean anchor without UUID.
    let links = collect_links(&doc);
    assert!(links.iter().any(|u| u == "#sub-page"), "{links:?}");
    assert!(links.iter().all(|u| !u.contains("0123456789abcdef")));

    // Two identical images deduplicated into a single clean MediaBag entry.
    assert_eq!(ctx.media.len(), 1);
    let images = collect_images(&doc);
    assert_eq!(images.len(), 2, "{images:?}");
    assert_eq!(images[0], images[1]);
    assert!(images[0].starts_with("media/"), "{images:?}");
    assert!(!images[0].contains("aaaa1111"));

    // Callout, toggle, property table, and checkboxes present.
    let callouts: Vec<Callout> = doc.blocks.iter().filter_map(Callout::from_block).collect();
    assert!(
        callouts.iter().any(|c| c.kind == CalloutKind::Tip),
        "{callouts:?}"
    );
    assert!(
        callouts
            .iter()
            .any(|c| c.collapse == CalloutCollapse::Closed
                && c.title.as_deref() == Some("Architecture Details")),
        "{callouts:?}"
    );
    assert!(
        doc.blocks
            .iter()
            .any(|b| matches!(b, Block::Table(t) if t.attr.has_class("notion-properties")))
    );
    let full_text = weavon_core::shared::stringify_blocks(&doc.blocks);
    assert!(
        full_text.contains('☒') && full_text.contains('☐'),
        "{full_text}"
    );
}

#[test]
fn notion_zip_rejects_path_traversal() {
    let evil_zip = make_zip(&[("../escape.md", b"# Evil\n")]);
    let mut ctx = Context::pure().with_compat(CompatMode::Native);
    let err = read_notion(&evil_zip, &ReaderOptions::default(), &mut ctx);
    assert!(err.is_err(), "expected traversal error");
}

#[test]
fn notion_html_export_converts_callouts_toggles_todos_and_links() {
    let html = concat!(
        r#"<html><head><title>Design Doc</title><style>.page{color:black}</style></head><body>"#,
        r#"<article class="page"><header><div class="page-header-icon">📘</div>"#,
        r#"<h1 class="page-title">Design Doc</h1>"#,
        r#"<table class="properties"><tr><th>Author</th><td>Bob</td></tr></table></header>"#,
        r#"<div class="page-body">"#,
        r#"<figure class="callout"><div class="icon">⚠️</div><div>Watch out!</div></figure>"#,
        r#"<details><summary>More Info</summary><p>Expanded text.</p></details>"#,
        r#"<ul class="to-do-list"><li><div class="checkbox checkbox-on"></div><span>Done task</span></li>"#,
        r#"<li><div class="checkbox checkbox-off"></div><span>Open task</span></li></ul>"#,
        r#"<p><a href="Spec%204a1b2c3d4e5f60718293a4b5c6d7e8f9.html">Linked Spec</a></p>"#,
        r#"</div></article></body></html>"#,
    );
    let mut ctx = Context::pure().with_compat(CompatMode::Native);
    let doc = read_notion(html.as_bytes(), &ReaderOptions::default(), &mut ctx)
        .ok()
        .unwrap_or_default();

    let callouts: Vec<Callout> = doc.blocks.iter().filter_map(Callout::from_block).collect();
    assert!(
        callouts.iter().any(|c| c.kind == CalloutKind::Warning),
        "{callouts:?}"
    );
    assert!(
        callouts
            .iter()
            .any(|c| c.collapse == CalloutCollapse::Closed
                && c.title.as_deref() == Some("More Info")),
        "{callouts:?}"
    );
    let links = collect_links(&doc);
    assert!(links.iter().any(|u| u == "spec.html"), "{links:?}");
    let text = weavon_core::shared::stringify_blocks(&doc.blocks);
    assert!(text.contains('☒') && text.contains('☐'), "{text}");
}

#[test]
fn confluence_storage_xml_converts_macros_tasks_links_and_images() {
    let xml = concat!(
        r#"<h1>Release Notes</h1>"#,
        r#"<ac:structured-macro ac:name="toc"><ac:parameter ac:name="maxLevel">3</ac:parameter></ac:structured-macro>"#,
        r#"<ac:structured-macro ac:name="info"><ac:parameter ac:name="title">Heads Up</ac:parameter><ac:rich-text-body><p>Info body.</p></ac:rich-text-body></ac:structured-macro>"#,
        r#"<ac:structured-macro ac:name="warning"><ac:rich-text-body><p>Breaking change.</p></ac:rich-text-body></ac:structured-macro>"#,
        r#"<ac:structured-macro ac:name="code"><ac:parameter ac:name="language">rust</ac:parameter><ac:plain-text-body><![CDATA[fn main() { println!("hi"); }]]></ac:plain-text-body></ac:structured-macro>"#,
        r#"<ac:structured-macro ac:name="expand"><ac:parameter ac:name="title">Migration Steps</ac:parameter><ac:rich-text-body><p>Step one.</p></ac:rich-text-body></ac:structured-macro>"#,
        r#"<ac:task-list>"#,
        r#"<ac:task><ac:task-status>complete</ac:task-status><ac:task-body>Update Cargo.toml</ac:task-body></ac:task>"#,
        r#"<ac:task><ac:task-status>incomplete</ac:task-status><ac:task-body>Publish release</ac:task-body></ac:task>"#,
        r#"</ac:task-list>"#,
        r#"<p>Read <ac:link><ri:page ri:content-title="Architecture Guide"/><ac:plain-text-link-body><![CDATA[Arch Guide]]></ac:plain-text-link-body></ac:link> and <ac:link><ri:attachment ri:filename="report.pdf"/></ac:link>.</p>"#,
        r#"<p><ac:image ac:alt="System Diagram"><ri:attachment ri:filename="arch.png"/></ac:image></p>"#,
    );
    let mut ctx = Context::pure().with_compat(CompatMode::Native);
    let doc = read_confluence(xml.as_bytes(), &ReaderOptions::default(), &mut ctx)
        .ok()
        .unwrap_or_default();

    let callouts: Vec<Callout> = doc.blocks.iter().filter_map(Callout::from_block).collect();
    assert!(
        callouts
            .iter()
            .any(|c| c.kind == CalloutKind::Info && c.title.as_deref() == Some("Heads Up")),
        "{callouts:?}"
    );
    assert!(
        callouts.iter().any(|c| c.kind == CalloutKind::Warning),
        "{callouts:?}"
    );
    assert!(
        doc.blocks
            .iter()
            .any(|b| matches!(b, Block::Div(d) if d.0.has_class("callout-warning")))
    );

    // Fenced code block with `rust` class.
    assert!(doc.blocks.iter().any(|b| matches!(
        b,
        Block::CodeBlock(cb) if cb.0.has_class("rust") && cb.1.contains("println!")
    )));

    // Expand titled Div.
    assert!(doc.blocks.iter().any(|b| matches!(
        b,
        Block::Div(d) if d.0.has_class("expand") && d.0.get("title") == Some("Migration Steps")
    )));

    // Task list markers.
    let text = weavon_core::shared::stringify_blocks(&doc.blocks);
    assert!(text.contains('☒') && text.contains('☐'), "{text}");

    // Links & image.
    let links = collect_links(&doc);
    assert!(
        links.iter().any(|u| u == "architecture-guide.html"),
        "{links:?}"
    );
    assert!(
        links.iter().any(|u| u == "attachments/report.pdf"),
        "{links:?}"
    );
    let images = collect_images(&doc);
    assert!(
        images.iter().any(|u| u == "attachments/arch.png"),
        "{images:?}"
    );
}

#[test]
fn confluence_html_export_strips_chrome_extracts_meta_and_maps_macros() {
    let html = concat!(
        r#"<html><head><title>Space : Runbook</title></head><body>"#,
        r#"<div id="page"><div id="main">"#,
        r#"<div id="breadcrumb-section"><ol id="breadcrumbs"><li>Space</li><li>Docs</li></ol></div>"#,
        r#"<h1 id="title-heading"><span id="title-text">Incident Runbook</span></h1>"#,
        r#"<div class="page-metadata">Created by Ada Lovelace, last modified by Grace Hopper on Mar 10, 2026</div>"#,
        r#"<div id="main-content">"#,
        r#"<div class="confluence-information-macro confluence-information-macro-tip">"#,
        r#"<span class="aui-icon aui-icon-small aui-iconfont-approve"></span>"#,
        r#"<div class="confluence-information-macro-body"><p>Check dashboards first.</p></div></div>"#,
        r#"<div class="code panel pdl"><div class="codeContent panelContent pdl">"#,
        r#"<pre class="syntaxhighlighter-pre" data-syntaxhighlighter-params="brush: python; gutter: false">print("ok")</pre>"#,
        r#"</div></div>"#,
        r#"<table class="confluenceTable"><tr><th class="confluenceTh">Service</th><th class="confluenceTh">Owner</th></tr>"#,
        r#"<tr><td class="confluenceTd">API</td><td class="confluenceTd">Core</td></tr></table>"#,
        r#"<p><span class="confluence-embedded-file-wrapper"><img class="confluence-embedded-image" src="attachments/flow.png" alt="Flow"/></span></p>"#,
        r#"</div>"#,
        r#"<div id="footer"><section class="footer-body"><p>Generated by Confluence</p></section></div>"#,
        r#"</div></div></body></html>"#,
    );
    let mut ctx = Context::pure().with_compat(CompatMode::Native);
    let doc = read_confluence(html.as_bytes(), &ReaderOptions::default(), &mut ctx)
        .ok()
        .unwrap_or_default();

    // Author & date populated in Meta, chrome stripped from body.
    assert_eq!(
        doc.meta
            .get("author")
            .map(|v| stringify_meta(v).into_string())
            .as_deref(),
        Some("Ada Lovelace")
    );
    assert_eq!(
        doc.meta
            .get("date")
            .map(|v| stringify_meta(v).into_string())
            .as_deref(),
        Some("Mar 10, 2026")
    );
    let text = weavon_core::shared::stringify_blocks(&doc.blocks);
    assert!(!text.contains("Generated by Confluence"), "{text}");
    assert!(!text.contains("Created by Ada Lovelace"), "{text}");

    // Tip callout Div, python CodeBlock, Table, and unwrapped Image.
    let callouts: Vec<Callout> = doc.blocks.iter().filter_map(Callout::from_block).collect();
    assert!(
        callouts.iter().any(|c| c.kind == CalloutKind::Tip),
        "{callouts:?}"
    );
    assert!(doc.blocks.iter().any(|b| matches!(
        b,
        Block::CodeBlock(cb) if cb.0.has_class("python") && cb.1.contains("print")
    )));
    assert!(doc.blocks.iter().any(|b| matches!(b, Block::Table(_))));
    let images = collect_images(&doc);
    assert!(
        images.iter().any(|u| u == "attachments/flow.png"),
        "{images:?}"
    );
    let _ = stringify(&[]);
}

#[test]
fn notion_and_confluence_are_native_only_formats() {
    for name in ["notion", "confluence"] {
        assert!(formats::native_reader_names().contains(&name));
        assert!(formats::is_native_only_format(name));
        assert!(formats::reader(name).is_none());
        assert!(formats::reader_with_mode(name, CompatMode::Pandoc3_13).is_none());
        assert!(matches!(
            formats::reader_with_mode(name, CompatMode::Native),
            Some(Reader::Binary(_))
        ));
    }
}

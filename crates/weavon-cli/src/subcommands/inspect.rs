//! `weavon inspect`: the format, the extensions and the tree of a document
//! (ADR 34 item 5).

use std::fmt::Write as _;

use serde_json::{Value, json};
use weavon::ast::walk::{Visitor, query};
use weavon::ast::{Block, Inline, Pandoc};
use weavon::config::discover_config_path;
use weavon::{CompatMode, NativeHost, Result, SniffConfidence, shared::stringify};

use super::args::{Arg, Args};
use super::document::{LoadOptions, Loaded, load, native_context, write_output};

pub(super) const USAGE: &str = "\
Usage: weavon inspect [INPUT] [OPTIONS]

Prints the input format, the mode, the project file, the extensions, the
metadata keys, the element counts and the heading outline of a document.

Options:
  -f, --from FORMAT    The input format. The default comes from the file
                       extension or from the content.
      --extensions     Print only the extensions.
      --meta           Print only the metadata keys.
      --ast            Print the block tree.
      --json           Print a JSON object.
  -h, --help           Show this text.
";

const KNOWN: &[&str] = &["from", "extensions", "meta", "ast", "json", "help"];

/// The counts of the elements of a document.
#[derive(Debug, Default)]
struct Counts {
    blocks: usize,
    inlines: usize,
    headings: usize,
    tables: usize,
    code_blocks: usize,
    images: usize,
    links: usize,
}

impl Visitor for Counts {
    fn block(&mut self, block: &Block) {
        self.blocks += 1;
        match block {
            Block::Header(..) => self.headings += 1,
            Block::Table(..) => self.tables += 1,
            Block::CodeBlock(..) => self.code_blocks += 1,
            _ => {}
        }
    }

    fn inline(&mut self, inline: &Inline) {
        self.inlines += 1;
        match inline {
            Inline::Image(..) => self.images += 1,
            Inline::Link(..) => self.links += 1,
            _ => {}
        }
    }
}

/// The sections that the output shows.
struct Sections {
    summary: bool,
    extensions: bool,
    meta: bool,
    ast: bool,
}

pub(super) fn run(arguments: &[String]) -> Result<i32> {
    let mut args = Args::new("inspect", KNOWN, arguments);
    let mut load_options = LoadOptions::default();
    let (mut extensions, mut meta, mut ast, mut json) = (false, false, false, false);
    let mut input = None;
    while let Some(arg) = args.next_arg() {
        match arg {
            Arg::Option(name, value) => {
                let target = match name.as_str() {
                    "-f" | "--from" => {
                        load_options.from = Some(args.value(&name, value)?);
                        continue;
                    }
                    "--extensions" => &mut extensions,
                    "--meta" => &mut meta,
                    "--ast" => &mut ast,
                    "--json" => &mut json,
                    _ => return Err(args.unknown(&name)),
                };
                args.flag(&name, value)?;
                *target = true;
            }
            Arg::Positional(path) if input.is_none() => input = Some(path),
            Arg::Positional(path) => return Err(args.extra(&path)),
        }
    }
    let mut context = native_context();
    let loaded = load(input.as_deref(), &load_options, &mut context)?;
    let start = input
        .as_deref()
        .filter(|path| *path != "-")
        .and_then(|path| std::path::Path::new(path).parent())
        .map(|parent| parent.to_string_lossy().into_owned())
        .filter(|parent| !parent.is_empty())
        .unwrap_or_else(|| ".".to_owned());
    let config = discover_config_path(&start, &mut NativeHost);
    let sections = Sections {
        summary: !(extensions || meta),
        extensions: extensions || !meta,
        meta: meta || !extensions,
        ast,
    };
    let text = if json {
        let mut value = report_json(&loaded, config.as_deref(), &sections);
        if let Value::Object(map) = &mut value
            && sections.ast
        {
            map.insert(
                "ast".to_owned(),
                Value::Array(block_tree_json(&loaded.doc.blocks)),
            );
        }
        let mut text = serde_json::to_string_pretty(&value).unwrap_or_default();
        text.push('\n');
        text
    } else {
        report_text(&loaded, config.as_deref(), &sections)
    };
    write_output(None, text.as_bytes())?;
    Ok(0)
}

fn extension_names(loaded: &Loaded) -> Vec<&'static str> {
    loaded
        .extensions
        .iter()
        .map(weavon::Extension::name)
        .collect()
}

fn meta_keys(doc: &Pandoc) -> Vec<String> {
    doc.meta.0.keys().map(ToString::to_string).collect()
}

fn counts(doc: &Pandoc) -> Counts {
    let mut counts = Counts::default();
    query(doc, &mut counts);
    counts
}

fn sniffed_text(loaded: &Loaded) -> String {
    match &loaded.sniffed {
        None => loaded.format.clone(),
        Some(sniffed) => format!(
            "{} (sniffed, {} confidence: {})",
            loaded.format,
            confidence(sniffed.confidence),
            sniffed.reason
        ),
    }
}

fn confidence(level: SniffConfidence) -> &'static str {
    match level {
        SniffConfidence::High => "high",
        SniffConfidence::Medium => "medium",
        SniffConfidence::Fallback => "fallback",
    }
}

fn report_text(loaded: &Loaded, config: Option<&str>, sections: &Sections) -> String {
    let mut out = String::new();
    if sections.summary {
        let _ = writeln!(out, "format: {}", sniffed_text(loaded));
        let _ = writeln!(out, "mode: {}", CompatMode::Native.as_str());
        let _ = writeln!(out, "config: {}", config.unwrap_or("none"));
    }
    if sections.extensions {
        let _ = writeln!(out, "extensions: {}", extension_names(loaded).join(" "));
    }
    if sections.meta {
        let _ = writeln!(out, "metadata: {}", meta_keys(&loaded.doc).join(", "));
    }
    if sections.summary {
        let counts = counts(&loaded.doc);
        let _ = writeln!(
            out,
            "counts: blocks {}, inlines {}, headings {}, tables {}, code blocks {}, images {}, links {}",
            counts.blocks,
            counts.inlines,
            counts.headings,
            counts.tables,
            counts.code_blocks,
            counts.images,
            counts.links
        );
        out.push_str("outline:\n");
        for (level, title) in headings(&loaded.doc) {
            let indent = "  ".repeat(usize::try_from(level).unwrap_or(1).max(1));
            let marks = "#".repeat(usize::try_from(level).unwrap_or(1).max(1));
            let _ = writeln!(out, "{indent}{marks} {title}");
        }
    }
    if sections.ast {
        out.push_str("ast:\n");
        let blocks: Vec<&Block> = loaded.doc.blocks.iter().collect();
        block_tree(&blocks, 1, &mut out);
    }
    out
}

fn report_json(loaded: &Loaded, config: Option<&str>, sections: &Sections) -> Value {
    let mut map = serde_json::Map::new();
    if sections.summary {
        map.insert("format".to_owned(), json!(loaded.format));
        map.insert(
            "sniffed".to_owned(),
            loaded.sniffed.map_or(Value::Null, |sniffed| {
                json!({
                    "confidence": confidence(sniffed.confidence),
                    "reason": sniffed.reason,
                })
            }),
        );
        map.insert("mode".to_owned(), json!(CompatMode::Native.as_str()));
        map.insert("config".to_owned(), json!(config));
    }
    if sections.extensions {
        map.insert("extensions".to_owned(), json!(extension_names(loaded)));
    }
    if sections.meta {
        map.insert("metadata".to_owned(), json!(meta_keys(&loaded.doc)));
    }
    if sections.summary {
        let counts = counts(&loaded.doc);
        map.insert(
            "counts".to_owned(),
            json!({
                "blocks": counts.blocks,
                "inlines": counts.inlines,
                "headings": counts.headings,
                "tables": counts.tables,
                "code_blocks": counts.code_blocks,
                "images": counts.images,
                "links": counts.links,
            }),
        );
        let outline: Vec<Value> = headings(&loaded.doc)
            .into_iter()
            .map(|(level, title)| json!({"level": level, "title": title}))
            .collect();
        map.insert("outline".to_owned(), Value::Array(outline));
    }
    Value::Object(map)
}

/// Returns the level and the text of each heading in document order.
fn headings(doc: &Pandoc) -> Vec<(i64, String)> {
    struct Headings(Vec<(i64, String)>);
    impl Visitor for Headings {
        fn block(&mut self, block: &Block) {
            if let Block::Header(b) = block {
                let (level, _, inlines) = &**b;
                self.0.push((*level, stringify(inlines).into_string()));
            }
        }
    }
    let mut found = Headings(Vec::new());
    query(doc, &mut found);
    found.0
}

/// Returns the name of the kind of a block.
fn block_kind(block: &Block) -> String {
    let debug = format!("{block:?}");
    debug
        .split(['(', ' ', '{'])
        .next()
        .unwrap_or_default()
        .to_owned()
}

/// Returns the blocks inside a block.
fn children(block: &Block) -> Vec<&Block> {
    match block {
        Block::BlockQuote(blocks) => blocks.iter().collect(),
        Block::Div(b) => {
            let (_, blocks) = &**b;
            blocks.iter().collect()
        }
        Block::BulletList(items) => items.iter().flatten().collect(),
        Block::OrderedList(b) => {
            let (_, items) = &**b;
            items.iter().flatten().collect()
        }
        Block::DefinitionList(items) => items
            .iter()
            .flat_map(|(_, definitions)| definitions.iter().flatten())
            .collect(),
        Block::Figure(b) => {
            let (_, _, blocks) = &**b;
            blocks.iter().collect()
        }
        _ => Vec::new(),
    }
}

fn block_tree(blocks: &[&Block], depth: usize, out: &mut String) {
    for block in blocks {
        let _ = writeln!(out, "{}{}", "  ".repeat(depth), block_kind(block));
        block_tree(&children(block), depth + 1, out);
    }
}

fn block_tree_json(blocks: &[Block]) -> Vec<Value> {
    blocks.iter().map(block_json).collect()
}

fn block_json(block: &Block) -> Value {
    let inner: Vec<Value> = children(block).into_iter().map(block_json).collect();
    if inner.is_empty() {
        json!({"type": block_kind(block)})
    } else {
        json!({"type": block_kind(block), "children": inner})
    }
}

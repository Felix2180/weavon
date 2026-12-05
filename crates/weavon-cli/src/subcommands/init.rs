//! `weavon init`: a starter `weavon.yaml` or clean-room project template.

use std::io::Write as _;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use weavon::{Error, Result, did_you_mean};

use super::args::{Arg, Args};

pub(super) const USAGE: &str = "\
Usage: weavon init [--dir DIR] [--force]
       weavon init --template NAME [--dir DIR] [--force]

Writes a starter weavon.yaml in the current folder, or scaffolds a complete
buildable project from a built-in template. Existing files stay unchanged
unless you give --force.

Templates:
  paper     Academic paper with abstract, math, crossrefs and BibTeX refs
  resume    Clean single-page resume using the embedded PDF resume preset
  book      Multi-target book (PDF, EPUB, DOCX, HTML + search.json) with CSV data
  slides    Presentation slides with 2-column layout, diagram, math and notes
  invoice   Client invoice with a live CSV line-items table
  report    Executive report with callouts, tables and the report PDF preset

Options:
      --template NAME  Scaffold a starter project template.
      --dir DIR        Write files in DIR. Weavon makes DIR when it is missing.
      --force          Replace existing files.
  -h, --help           Show this text.
";

const KNOWN: &[&str] = &["dir", "force", "help", "template"];

/// The name of the file that `weavon init` writes.
const FILE_NAME: &str = "weavon.yaml";

/// Names of the built-in project templates.
const TEMPLATE_NAMES: &[&str] = &["paper", "resume", "book", "slides", "invoice", "report"];

/// One file emitted by a project template.
struct TemplateFile {
    path: &'static str,
    contents: &'static str,
}

/// The starter project file. Each key is one that the project file applies
/// (see `weavon::config`), so each line has an effect.
pub(super) const STARTER: &str = "\
# Weavon project settings.
#
# Weavon reads this file when it converts a file in this folder or in a
# subfolder. An option on the command line wins over a value here.
# Run weavon --print-config to see each setting and where it comes from.

to: html
standalone: true
metadata:
  lang: en

# Pick a profile with --profile NAME.
profiles:
  # A complete web page.
  #   weavon notes.md --profile web -o notes.html
  web:
    to: html
    standalone: true

  # A PDF from the built-in engine, so TeX is not necessary.
  #   weavon notes.md --profile pdf -o notes.pdf
  pdf:
    to: pdf
    pdf-engine: embedded

  # Clean Markdown for language models and retrieval.
  #   weavon page.html --profile llm -o page.md
  llm:
    to: llm-markdown
    standalone: false
    clean: true
";

const PAPER_FILES: &[TemplateFile] = &[
    TemplateFile {
        path: "weavon.yaml",
        contents: "\
title: \"Deterministic Single-Binary Document Pipelines\"
author: [\"A. Researcher\", \"B. Engineer\"]
from: markdown+x_include+x_crossref+x_diagrams
output-dir: dist
chapters: [paper.md]
bibliography: refs.bib
citeproc: true
number-sections: true
targets:
  pdf:
    preset: article
    standard: \"a-2u,ua-1\"
  html: {}
",
    },
    TemplateFile {
        path: "paper.md",
        contents: "\
---
abstract: |
  We describe a deterministic document pipeline that compiles Markdown,
  math, cross-references and citations into archival PDF and HTML.
---

# Introduction {#sec:intro}

Reproducible publishing benefits from compact, self-contained toolchains
[@vance2021]. As detailed in @sec:method, throughput scales linearly with
document size.

# Methodology {#sec:method}

Let $n$ denote input blocks and $t$ denote render time. The effective rate
satisfies @eq:rate:

$$R = \\frac{n}{t} \\times 10^3$$ {#eq:rate}

Prior studies confirm that single-binary pipelines reduce setup drift
[@lee2025].

# References {.unnumbered}

::: {#refs}
:::
",
    },
    TemplateFile {
        path: "refs.bib",
        contents: "\
@book{vance2021,
  author = {Vance, Clara},
  title = {Structured Document Compilers},
  publisher = {Harbor Technical Press},
  year = {2021}
}

@article{lee2025,
  author = {Lee, Morgan},
  title = {Reproducible Single-Binary Publishing},
  journal = {Journal of Document Engineering},
  year = {2025},
  volume = {12},
  pages = {1--14}
}
",
    },
];

const RESUME_FILES: &[TemplateFile] = &[
    TemplateFile {
        path: "weavon.yaml",
        contents: "\
title: \"Jordan Taylor\"
author: \"Jordan Taylor\"
from: markdown+x_include+x_crossref
output-dir: dist
chapters: [resume.md]
targets:
  pdf:
    preset: resume
    css: \"body { font-size: 10pt; line-height: 1.3; } h1 { font-size: 18pt; }\"
  html: {}
",
    },
    TemplateFile {
        path: "resume.md",
        contents: "\
# Jordan Taylor

San Francisco, CA | jordan@example.com | github.com/jtaylor

## Summary

Systems engineer focused on fast Rust compilers, document tooling and
reliable developer infrastructure.

## Experience

**Senior Systems Engineer — Northwind Labs** *(2023–Present)*

- Designed a zero-dependency PDF layout engine cutting build times by 8x.
- Led multi-target publishing pipelines producing PDF, EPUB and HTML.

**Software Engineer — Harbor Data** *(2020–2023)*

- Built incremental static documentation builds for 400+ engineering docs.
- Reduced CI artifact sizes by 45% through size-focused profiling.

## Education

**B.S. Computer Science** — State University *(2016–2020)*

## Skills

Rust, TypeScript, WebAssembly, PDF/UA, Typography, Distributed Systems
",
    },
];

const BOOK_FILES: &[TemplateFile] = &[
    TemplateFile {
        path: "weavon.yaml",
        contents: "\
title: \"Field Guide to Modern Documentation\"
author: [\"Ada Writer\", \"Sam Editor\"]
from: markdown+x_include+x_crossref+x_diagrams
output-dir: dist
chapters:
  - ch01.md
  - ch02.md
targets: [pdf, epub, docx, html]
search: true
number-sections: true
",
    },
    TemplateFile {
        path: "ch01.md",
        contents: "\
# Foundations {#sec:foundations}

Modern technical books compile once from plain source into print and web
formats. See @sec:metrics for benchmark methodology and @tbl:metrics for
live build measurements.

```mermaid
flowchart LR
  Source[Markdown + Data] --> Build[Weavon Build]
  Build --> Outputs[PDF + EPUB + DOCX + HTML]
```

Cross-chapter references stay synchronized across every generated target.
",
    },
    TemplateFile {
        path: "ch02.md",
        contents: "\
# Benchmarks and Metrics {#sec:metrics}

Building on @sec:foundations, this chapter pulls live tabular data directly
from CSV so figures never drift from source measurements.

::: {#tbl:metrics .include file=\"data/metrics.csv\" caption=\"Multi-target build timings\"}
:::

All targets listed in @tbl:metrics are produced in a single parallel pass.
",
    },
    TemplateFile {
        path: "data/metrics.csv",
        contents: "\
Target,Format,BuildMs,Status
Print,PDF 1.7,18,Ready
Reader,EPUB 3,12,Ready
Office,DOCX,14,Ready
Web,HTML5,9,Ready
",
    },
];

const SLIDES_FILES: &[TemplateFile] = &[
    TemplateFile {
        path: "weavon.yaml",
        contents: "\
title: \"Quarterly Architecture Review\"
author: \"Engineering Team\"
from: markdown+x_include+x_crossref+x_diagrams
output-dir: dist
chapters: [slides.md]
targets:
  pdf:
    preset: slides
  html:
    css: \"div.notes { display: none; }\"
",
    },
    TemplateFile {
        path: "slides.md",
        contents: "\
# Quarterly Architecture Review

Platform milestones, pipeline throughput and next-quarter roadmap.

::: {.notes}
Welcome everyone. Keep this intro slide to one minute.
:::

## Pipeline Overview

::: {.columns}
::: {.column width=\"50%\"}
- Unified AST for all readers
- Embedded PDF with zero TeX setup
- Parallel multi-target builds
:::
::: {.column width=\"50%\"}
```mermaid
flowchart TD
  In[Sources] --> AST[Unified AST]
  AST --> Out[PDF / HTML]
```
:::
:::

## Scaling Model

Throughput scales with worker threads $p$:

$$T(p) = T_s + \\frac{T_p}{p}$$

::: {.notes}
Highlight shared BatchCache reuse across worker threads.
:::
",
    },
];

const INVOICE_FILES: &[TemplateFile] = &[
    TemplateFile {
        path: "weavon.yaml",
        contents: "\
title: \"Invoice #2026-042\"
author: \"Northwind Studio LLC\"
from: markdown+x_include+x_crossref
output-dir: dist
chapters: [invoice.md]
targets:
  pdf:
    preset: letter
  html: {}
",
    },
    TemplateFile {
        path: "invoice.md",
        contents: "\
# Invoice #2026-042

**From:** Northwind Studio LLC, 100 Harbor Way  
**Bill To:** Acme Publishing Corp, 42 Market St  
**Invoice Date:** 2026-12-01 | **Due Date:** 2026-12-31

## Line Items

::: {.include file=\"items.csv\" caption=\"Services Rendered\"}
:::

**Subtotal:** $6,150.00 | **Tax (0%):** $0.00 | **Total Due:** **$6,150.00**

Please remit payment via ACH within 30 days referencing Invoice #2026-042.
",
    },
    TemplateFile {
        path: "items.csv",
        contents: "\
Item,Hours,Rate,Amount
Architecture Design,12,$150,$1800
Rust Implementation,24,$150,$3600
Documentation and QA,6,$125,$750
",
    },
];

const REPORT_FILES: &[TemplateFile] = &[
    TemplateFile {
        path: "weavon.yaml",
        contents: "\
title: \"Annual Systems Reliability Report\"
author: \"Platform Reliability Group\"
from: markdown+x_alerts+x_include+x_crossref+x_diagrams
output-dir: dist
chapters: [report.md]
number-sections: true
targets:
  pdf:
    preset: report
    standard: \"a-2u,ua-1\"
  html: {}
",
    },
    TemplateFile {
        path: "report.md",
        contents: "\
# Executive Summary {#sec:summary}

Core document services maintained 99.98% availability across all regions.
Key service level objectives appear in @tbl:slo.

> [!NOTE]
> All metrics reflect production traffic measured over the full calendar year.

# Service Level Objectives {#sec:slo}

| Service | Target | Observed | Status |
| ---- | ---- | ---- | ---- |
| Conversion API | 99.90% | 99.98% | Met |
| Embedded PDF | 99.90% | 99.96% | Met |
| Batch Builder | 99.50% | 99.91% | Met |

: Annual SLO attainment {#tbl:slo}

# Recommendations {#sec:next}

1. Expand automated archival PDF/A-2u checks in continuous integration.
2. Enable shared `BatchCache` warming for multi-target book pipelines.
",
    },
];

fn template_files(name: &str) -> Result<(&'static str, &'static [TemplateFile])> {
    let lower = name.trim().to_ascii_lowercase();
    match lower.as_str() {
        "paper" => Ok(("paper", PAPER_FILES)),
        "resume" => Ok(("resume", RESUME_FILES)),
        "book" => Ok(("book", BOOK_FILES)),
        "slides" => Ok(("slides", SLIDES_FILES)),
        "invoice" => Ok(("invoice", INVOICE_FILES)),
        "report" => Ok(("report", REPORT_FILES)),
        _ => {
            let mut msg = format!(
                "weavon init: unknown template '{name}'. Available templates: {}.",
                TEMPLATE_NAMES.join(", ")
            );
            if let Some(near) = did_you_mean(&lower, TEMPLATE_NAMES.iter().copied()) {
                msg.push_str(&format!("\nDid you mean '{near}'?"));
            }
            Err(Error::Option(msg.into()))
        }
    }
}

pub(super) fn run(arguments: &[String]) -> Result<i32> {
    let mut args = Args::new("init", KNOWN, arguments);
    let mut dir = None;
    let mut force = false;
    let mut template = None;
    while let Some(arg) = args.next_arg() {
        match arg {
            Arg::Option(name, value) if name == "--dir" => {
                dir = Some(PathBuf::from(args.value(&name, value)?));
            }
            Arg::Option(name, value) if name == "--force" => {
                args.flag(&name, value)?;
                force = true;
            }
            Arg::Option(name, value) if name == "--template" || name == "-t" => {
                template = Some(args.value(&name, value)?);
            }
            Arg::Option(name, _) => return Err(args.unknown(&name)),
            Arg::Positional(path) => return Err(args.extra(&path)),
        }
    }
    if let Some(template_name) = template {
        let (canonical, files) = template_files(&template_name)?;
        let base = dir.unwrap_or_else(|| PathBuf::from("."));
        write_template_files(&base, files, force)?;
        let listed: Vec<String> = files.iter().map(|f| display_path(&base, f.path)).collect();
        crate::write_stdout(
            format!(
                "Created '{canonical}' project ({} files):\n  {}\n\n\
                 Build with:\n  weavon build --trust-config\n",
                files.len(),
                listed.join("\n  ")
            )
            .as_bytes(),
        )?;
        return Ok(0);
    }
    let base = dir.unwrap_or_else(|| PathBuf::from("."));
    let path = if base == Path::new(".") {
        PathBuf::from(FILE_NAME)
    } else {
        base.join(FILE_NAME)
    };
    preflight_descendant(&base, Path::new(FILE_NAME), force)?;
    if base != Path::new(".") {
        std::fs::create_dir_all(&base).map_err(|error| {
            weavon::error::io_error(&base.to_string_lossy(), "createDirectory", &error)
        })?;
    }
    write_starter(&path, force)?;
    let shown = path.display();
    crate::write_stdout(
        format!(
            "Created {shown} with the profiles web, pdf and llm.\n\
             \n\
             Try these next\n  \
             weavon notes.md --profile web -o notes.html\n  \
             weavon build docs --output-dir site\n  \
             weavon doctor\n"
        )
        .as_bytes(),
    )?;
    Ok(0)
}

fn display_path(base: &Path, rel: &str) -> String {
    if base == Path::new(".") {
        rel.to_owned()
    } else {
        base.join(rel).display().to_string()
    }
}

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Checks every path component of `rel` below `base` using `symlink_metadata`.
///
/// Rejects any symlinked descendant (including dangling symlinks), any
/// non-directory intermediate component, any directory at a leaf path, and
/// any existing leaf path when `force` is `false`.
fn preflight_descendant(base: &Path, rel: &Path, force: bool) -> Result<()> {
    let components: Vec<_> = rel
        .components()
        .filter(|c| !matches!(c, Component::CurDir))
        .collect();
    let mut cur = base.to_path_buf();
    for (idx, component) in components.iter().enumerate() {
        let is_last = idx + 1 == components.len();
        cur.push(component.as_os_str());
        let shown = display_path(base, &rel.to_string_lossy());
        match std::fs::symlink_metadata(&cur) {
            Ok(meta) => {
                if meta.file_type().is_symlink() {
                    return Err(Error::App(
                        format!(
                            "weavon init: refuses to write through symlink '{}'",
                            cur.display()
                        )
                        .into(),
                    ));
                }
                if !is_last {
                    if !meta.is_dir() {
                        return Err(Error::App(
                            format!(
                                "weavon init: '{}' exists and is not a directory",
                                cur.display()
                            )
                            .into(),
                        ));
                    }
                } else if meta.is_dir() {
                    return Err(Error::App(
                        format!("weavon init: {shown} is an existing directory").into(),
                    ));
                } else if !force {
                    return Err(Error::App(
                        format!(
                            "weavon init: {shown} already exists, so weavon init left it unchanged.\n\
                             Use --force to replace it."
                        )
                        .into(),
                    ));
                }
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => break,
            Err(error) => {
                return Err(weavon::error::io_error(
                    &cur.to_string_lossy(),
                    "symlinkMetadata",
                    &error,
                ));
            }
        }
    }
    Ok(())
}

/// Creates missing directories between `base` and `dir`, recording every newly
/// created directory in `created_dirs` for rollback on failure.
fn create_dirs_tracked(
    base: &Path,
    rel_parent: &Path,
    created_dirs: &mut Vec<PathBuf>,
) -> Result<()> {
    let mut cur = base.to_path_buf();
    if !base.as_os_str().is_empty() && base != Path::new(".") {
        let mut missing = Vec::new();
        let mut probe = base;
        while !probe.as_os_str().is_empty() && probe != Path::new(".") {
            match std::fs::symlink_metadata(probe) {
                Ok(_) => break,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                    missing.push(probe.to_path_buf());
                    match probe.parent() {
                        Some(parent) if parent != probe => probe = parent,
                        _ => break,
                    }
                }
                Err(error) => {
                    return Err(weavon::error::io_error(
                        &probe.to_string_lossy(),
                        "createDirectory",
                        &error,
                    ));
                }
            }
        }
        for dir in missing.into_iter().rev() {
            std::fs::create_dir(&dir).map_err(|err| {
                weavon::error::io_error(&dir.to_string_lossy(), "createDirectory", &err)
            })?;
            created_dirs.push(dir);
        }
    }
    for component in rel_parent.components() {
        if matches!(component, Component::CurDir) {
            continue;
        }
        cur.push(component.as_os_str());
        match std::fs::symlink_metadata(&cur) {
            Ok(meta) => {
                if meta.file_type().is_symlink() || !meta.is_dir() {
                    return Err(Error::App(
                        format!(
                            "weavon init: refuses to use '{}' as a directory",
                            cur.display()
                        )
                        .into(),
                    ));
                }
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                std::fs::create_dir(&cur).map_err(|err| {
                    weavon::error::io_error(&cur.to_string_lossy(), "createDirectory", &err)
                })?;
                created_dirs.push(cur.clone());
            }
            Err(error) => {
                return Err(weavon::error::io_error(
                    &cur.to_string_lossy(),
                    "createDirectory",
                    &error,
                ));
            }
        }
    }
    Ok(())
}

/// Writes every file of a template. Preflights all paths (including dangling
/// symlinks and symlinked descendant directories) before touching disk, rolls
/// back any newly created files and empty directories on error, and replaces
/// files atomically under `--force`.
fn write_template_files(base: &Path, files: &[TemplateFile], force: bool) -> Result<()> {
    for file in files {
        preflight_descendant(base, Path::new(file.path), force)?;
    }

    let mut created_files: Vec<PathBuf> = Vec::new();
    let mut created_dirs: Vec<PathBuf> = Vec::new();

    let result: Result<()> = (|| {
        for file in files {
            let rel = Path::new(file.path);
            let rel_parent = rel.parent().unwrap_or_else(|| Path::new(""));
            create_dirs_tracked(base, rel_parent, &mut created_dirs)?;
            let dest = base.join(rel);
            let existed_before = std::fs::symlink_metadata(&dest).is_ok();
            write_file_checked(&dest, file.contents.as_bytes(), force)?;
            if !existed_before {
                created_files.push(dest);
            }
        }
        Ok(())
    })();

    if result.is_err() {
        for file in created_files.into_iter().rev() {
            let _ = std::fs::remove_file(file);
        }
        for dir in created_dirs.into_iter().rev() {
            let _ = std::fs::remove_dir(dir);
        }
    }
    result
}

/// Writes [`STARTER`] to `path`. Without `force`, an existing file stops
/// the command, and the check and the write are one step, so a file that
/// appears in between is not replaced.
fn write_starter(path: &Path, force: bool) -> Result<()> {
    if let Ok(meta) = std::fs::symlink_metadata(path)
        && meta.file_type().is_symlink()
    {
        return Err(Error::App(
            format!(
                "weavon init: refuses to write through symlink '{}'",
                path.display()
            )
            .into(),
        ));
    }
    write_file_checked(path, STARTER.as_bytes(), force)
}

fn write_file_checked(path: &Path, contents: &[u8], force: bool) -> Result<()> {
    let shown = path.to_string_lossy();
    if !force {
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(path)
            .map_err(|error| {
                if error.kind() == std::io::ErrorKind::AlreadyExists {
                    Error::App(
                        format!(
                            "weavon init: {shown} already exists, so weavon init left it unchanged.\n\
                             Use --force to replace it."
                        )
                        .into(),
                    )
                } else {
                    weavon::error::io_error(&shown, "withFile", &error)
                }
            })?;
        if let Err(error) = file.write_all(contents).and_then(|()| file.flush()) {
            drop(file);
            let _ = std::fs::remove_file(path);
            return Err(weavon::error::io_error(&shown, "withFile", &error));
        }
        return Ok(());
    }

    // Atomic replacement via sibling temp file + rename.
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("weavon");
    let seq = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let tmp = parent.join(format!(
        ".{file_name}.weavon-init-tmp-{}-{seq}",
        std::process::id()
    ));
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&tmp)
        .map_err(|error| weavon::error::io_error(&tmp.to_string_lossy(), "withFile", &error))?;
    if let Err(error) = file.write_all(contents).and_then(|()| file.flush()) {
        drop(file);
        let _ = std::fs::remove_file(&tmp);
        return Err(weavon::error::io_error(&shown, "withFile", &error));
    }
    drop(file);
    if let Err(error) = std::fs::rename(&tmp, path) {
        #[cfg(windows)]
        {
            if path.exists() && std::fs::remove_file(path).is_ok() {
                if std::fs::rename(&tmp, path).is_ok() {
                    return Ok(());
                }
            }
        }
        let _ = std::fs::remove_file(&tmp);
        return Err(weavon::error::io_error(&shown, "renameFile", &error));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_starter_parses_and_has_the_three_profiles() {
        let mut host = weavon::NativeHost;
        let dir = std::env::temp_dir().join(format!("weavon-init-unit-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap_or_default();
        let path = dir.join(FILE_NAME);
        std::fs::write(&path, STARTER).unwrap_or_default();
        let config =
            weavon::config::load_project_config(&path.to_string_lossy(), Some("llm"), &mut host);
        let _ = std::fs::remove_dir_all(&dir);
        let config = config.unwrap_or_default();
        assert_eq!(config.available_profiles, ["llm", "pdf", "web"]);
        assert_eq!(config.to.as_deref(), Some("llm-markdown"));
        assert_eq!(config.clean, Some(true));
        assert_eq!(config.standalone, Some(false));
        assert!(
            config.unknown_key_warnings.is_empty(),
            "{:?}",
            config.unknown_key_warnings
        );
    }

    #[test]
    fn the_starter_pdf_profile_selects_the_embedded_engine_without_trust() {
        let mut host = weavon::NativeHost;
        let dir = std::env::temp_dir().join(format!("weavon-init-pdf-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap_or_default();
        let path = dir.join(FILE_NAME);
        std::fs::write(&path, STARTER).unwrap_or_default();
        let config =
            weavon::config::load_project_config(&path.to_string_lossy(), Some("pdf"), &mut host);
        let _ = std::fs::remove_dir_all(&dir);
        let config = config.unwrap_or_default();
        assert_eq!(config.pdf_engine.as_deref(), Some("embedded"));
        assert!(config.unsafe_keys_present().is_empty());
    }

    #[test]
    fn the_starter_uses_no_key_that_needs_trust() {
        for key in weavon::config::UNSAFE_KEYS {
            assert!(
                !STARTER.contains(&format!("{key}:")),
                "{key} needs --trust-config"
            );
        }
    }

    #[test]
    fn a_second_write_needs_force() {
        let dir = std::env::temp_dir().join(format!("weavon-init-force-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap_or_default();
        let path = dir.join(FILE_NAME);
        std::fs::write(&path, "to: docx\n").unwrap_or_default();
        let refused = write_starter(&path, false);
        let kept = std::fs::read_to_string(&path).unwrap_or_default();
        let replaced = write_starter(&path, true);
        let after = std::fs::read_to_string(&path).unwrap_or_default();
        let _ = std::fs::remove_dir_all(&dir);
        assert!(matches!(refused, Err(Error::App(_))), "{refused:?}");
        assert_eq!(kept, "to: docx\n");
        assert!(replaced.is_ok());
        assert_eq!(after, STARTER);
    }

    #[test]
    fn all_six_templates_are_compact_and_parse_cleanly() {
        let mut host = weavon::NativeHost;
        for name in TEMPLATE_NAMES {
            let (canonical, files) = template_files(name).unwrap();
            assert_eq!(canonical, *name);
            let total_bytes: usize = files.iter().map(|f| f.contents.len()).sum();
            assert!(
                total_bytes < 2048,
                "template {name} is {total_bytes} bytes (must be < 2048)"
            );
            let dir =
                std::env::temp_dir().join(format!("weavon-init-tpl-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            write_template_files(&dir, files, false).unwrap();
            let cfg_path = dir.join("weavon.yaml");
            let cfg =
                weavon::config::load_project_config(&cfg_path.to_string_lossy(), None, &mut host)
                    .unwrap();
            assert!(
                cfg.unknown_key_warnings.is_empty(),
                "{name}: {:?}",
                cfg.unknown_key_warnings
            );
            assert!(cfg.is_multi_target(), "{name}");
            // Refuses overwrite without --force.
            assert!(write_template_files(&dir, files, false).is_err());
            // Succeeds with --force.
            assert!(write_template_files(&dir, files, true).is_ok());
            let _ = std::fs::remove_dir_all(&dir);
        }
        assert!(template_files("unknown").is_err());
    }

    #[cfg(unix)]
    #[test]
    fn init_rejects_dangling_and_descendant_symlinks_without_partial_scaffold() {
        let dir = std::env::temp_dir().join(format!("weavon-init-sym-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        // Dangling symlink at second file must fail preflight before creating weavon.yaml.
        std::os::unix::fs::symlink(dir.join("missing-target"), dir.join("ch01.md")).unwrap();
        let err = write_template_files(&dir, BOOK_FILES, false).unwrap_err();
        assert!(err.to_string().contains("symlink"), "{err}");
        assert!(
            !dir.join("weavon.yaml").exists(),
            "failed preflight must not leave partial weavon.yaml"
        );
        // Even --force refuses symlinked descendants.
        assert!(write_template_files(&dir, BOOK_FILES, true).is_err());
        std::fs::remove_file(dir.join("ch01.md")).unwrap();

        // Symlinked descendant directory (`data -> outside`) must also be rejected.
        let outside = std::env::temp_dir().join(format!("weavon-init-out-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&outside);
        std::fs::create_dir_all(&outside).unwrap();
        std::os::unix::fs::symlink(&outside, dir.join("data")).unwrap();
        let err = write_template_files(&dir, BOOK_FILES, true).unwrap_err();
        assert!(err.to_string().contains("symlink"), "{err}");
        assert!(!dir.join("weavon.yaml").exists());
        assert!(!outside.join("metrics.csv").exists());

        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(&outside);
    }

    #[test]
    fn init_rolls_back_created_files_on_write_error() {
        let dir = std::env::temp_dir().join(format!("weavon-init-rb-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        // Two template files where the second tries to write to an existing directory after
        // creating the first (simulated via custom TemplateFile slice with colliding path).
        let files = &[
            TemplateFile {
                path: "sub/first.txt",
                contents: "hello",
            },
            TemplateFile {
                path: "sub",
                contents: "cannot overwrite dir",
            },
        ];
        assert!(write_template_files(&dir, files, false).is_err());
        assert!(
            !dir.join("sub/first.txt").exists(),
            "rollback must remove files created before failure"
        );
        assert!(
            !dir.join("sub").exists(),
            "rollback must remove newly created empty directories"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}

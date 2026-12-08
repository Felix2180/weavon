# Weavon 1.0 product vision and working-backwards specification

This document describes Weavon 1.0, the product that we aim to release. We start from the announcement that we want to post on release day and work backwards from it. As a result, each subsystem, public interface, security boundary, licence decision, and verification suite exists to keep a promise that the announcement makes.

The [README](../README.md#differences-from-pandoc) gives the current state of the implementation, and [`CHANGELOG.md`](../CHANGELOG.md) gives the changes of each release.

## Target announcement

The post goes to Show HN with the title **Weavon, a 100% compatible drop-in replacement for Pandoc in Rust**.

Hi HN,

I built Weavon, an independent Rust implementation of Pandoc. Pass `--compat=pandoc-3.14` or symlink `pandoc` to `weavon`, and it matches Pandoc 3.14 across all 52 input formats, 77 output formats, 90 extensions, Lua 5.4 filters, `lpeg`, `pandoc.layout`, `PANDOC_API_VERSION`, citeproc, and `pandoc-server`. Your existing Makefiles, R Markdown builds, Quarto pipelines, and custom Lua readers and writers run unchanged.

In default native mode, Weavon fixes long-standing Pandoc limitations that compatibility mode preserves. DOCX round-trips keep styles, comments, tracked changes, and merged table cells. The PPTX writer preserves slide layouts, themes, and multi-column content. Every reader records exact source positions, so warnings, broken-link lints, missing citations, unresolved cross-references, and live-preview scroll sync all map back to source lines.

Here is what changes once Pandoc is a modular Rust codebase under MIT and Apache-2.0.

- **Typed AST and in-process native filters across Rust, Python, JS, and WASM.** The CLI ships as a single 14 MB static binary, so you no longer start a 180 MB GPL executable as a subprocess or serialize documents over JSON stdio pipes. Embed Weavon directly with `cargo add weavon`, `pip install weavon`, `npm install weavon`, or the C ABI. Then walk the typed AST in your host language and attach native filter callbacks or WASM filter modules in-process.
- **An embedded PDF engine built to replace TeX Live.** All 15 `--pdf-engine` flags still work. The default AST-direct PDF backend compiles `weavon paper.md -o paper.pdf` in under 50 ms with bundled permissive Unicode and math fonts. It gives full math coverage, CJK and right-to-left scripts, proper line breaking, and tagged PDF/UA and PDF/A output by default. It handles the raw LaTeX that people put in Markdown, and it emits explicit diagnostics for unsupported `\usepackage` preambles and custom macros instead of silently dropping them. For diagrams such as TikZ, it falls back to an external LaTeX engine.
- **Zero external media or browser math runtimes.** Built-in SVG rasterization removes the `rsvg-convert` dependency, and convert-time math rendering to MathML or SVG removes MathJax from generated HTML.
- **20 to 50 times faster with shared-state parallel builds and watch mode.** Cold start is under 2 ms, and converting a 500-page book takes about 80 ms. Multi-file book projects, built-in `pandoc-crossref` numbering, and watch mode share parsed `.bib` files, CSL styles, templates, and pre-warmed Lua states across worker threads with content-hash incremental caching.
- **Modular Cargo features and full browser WebAssembly under 4 MB.** Formats, fonts, syntax highlighting, and CSL locales compile as modular Cargo features and lazy-loaded WASM chunks. Drop a `.docx` or `.tex` file into the browser playground and convert it offline with citeproc and Lua filters.
- **Built for untrusted input in multi-tenant services.** Lua 5.4 and `lpeg` run behind a virtual filesystem with `io.open` and `mediabag` emulation. They get no host file or network access unless the caller explicitly allows it, and they run under configurable CPU and memory caps. Bounded step limits on LaTeX macro expansion and filters mean that malicious macros cannot loop forever.
- **Less glue code around the formats you already use.** Weavon gives you `weavon.yaml` project settings with named profiles, built-in file includes, glob and folder batch builds, `weavon fmt`, `weavon lint` with SARIF output, `weavon diff` with Word redlines, clean Markdown and JSONL chunks for LLM pipelines, Obsidian and static site dialects, built-in diagrams, and DOI citation lockfiles. Every warning names its file, line, and column, with a rule code and a fix hint.
- **Original MIT data and accessibility checks.** Weavon ships original MIT templates, `reference.docx`, `reference.pptx`, `reference.odt`, and audited syntax, font, and CSL data, along with EPUB accessibility checks and built-in document linting.

We run nightly compatibility checks against Pandoc's test suite and against real-world corpora, which include arXiv LaTeX sources, DOCX files from the wild, MediaWiki dumps, and GitHub READMEs. The checks compare DOCX, PPTX, ODT, and EPUB through normalized XML and archive-entry equivalence. A public nightly differential dashboard tracks every format, new Pandoc releases land within days, and we are working with Quarto so it can bundle Weavon as its engine.

Try it on your hardest `.tex` paper, `.docx` manuscript, or Quarto Lua filter, and open an issue if anything breaks.

## Primary pillars

Three pillars drive priority and architecture decisions, and they come before every other goal.

1. **Compatibility switch with a better default native mode.** `--compat=pandoc-3.14` locks byte-identical compatibility for existing Pandoc pipelines, while default native mode fixes structural Pandoc weaknesses such as lossy DOCX round-trips, weak PPTX output, and missing source spans.
2. **Typed AST and in-process native filter API.** Rust, Python, Node, and WASM callers parse, transform, and render typed documents in-process with native host callbacks and WASM filter modules instead of subprocesses and JSON-over-stdio pipes.
3. **Production-grade embedded PDF engine.** The built-in AST-direct PDF backend handles real-world academic and technical Markdown well enough that users uninstall TeX Live, while reporting clear diagnostics and external fallbacks when raw LaTeX exceeds its boundary.

## Target architecture and requirements

### 1. Compatibility switch and native mode

- **Compatibility flag (`--compat=pandoc-3.14`).** The flag enables strict Pandoc 3.14 behaviour across formats, extensions, warnings, exit codes, and output bytes. When the binary starts through a `pandoc` symlink, or in any other way with `argv[0] == "pandoc"`, it selects compatibility mode by default, unless the command line overrides that choice.
- **Default native mode.** Native mode is active when you invoke the program as `weavon` without `--compat`. It is free to improve output quality and fidelity in the three ways below.
  - **Lossless DOCX round-trips.** Preserve paragraph and character styles, review comments, tracked changes, and merged table cells across DOCX read and write pipelines.
  - **Improved PPTX writer.** Preserve slide layouts, masters, themes, speaker notes, tables, and multi-column content cleanly.
  - **Universal source positions.** Every reader records byte and line-column source spans on blocks, inlines, metadata, and diagnostics rather than restricting source positions to CommonMark.

See [ADR 28](ADR.md#adr-28-dual-conversion-modes-compat-and-native).

### 2. Typed AST and in-process native filters

- **Typed AST API across all bindings.** Expose typed AST node structs, enums, builders, and tree walkers in Rust (`weavon-ast` and `weavon`), Python (`pip install weavon` via PyO3), JavaScript and TypeScript (`npm install weavon` via N-API and WASM), and C ABI. Do not restrict bindings to string-in and string-out conversion.
- **In-process native filter callbacks.** Allow host callers in Rust, Python, Node, and browser WASM to register typed block, inline, metadata, and document filter callbacks directly against the in-memory AST. Eliminate JSON-over-stdio subprocess serialization for native filters.
- **WebAssembly filter modules.** Support portable sandboxed filters compiled to WASM alongside native callbacks, Lua filters, and legacy JSON filters.

See [ADR 29](ADR.md#adr-29-typed-ast-and-in-process-native-filter-api).

### 3. Production-grade embedded PDF engine

- **Explicit AST-direct boundary.** Render PDFs directly from the Weavon AST with no TeX Live dependency (`weavon paper.md -o paper.pdf`). Define the supported raw LaTeX Markdown subset explicitly and emit actionable diagnostics for unsupported `\usepackage` preambles and custom LaTeX macros instead of silently dropping them.
- **Raw LaTeX and external fallback.** Handle the raw LaTeX constructs authors put in Markdown documents, and provide an explicit fallback path to an external LaTeX engine for unsupported packages and diagrams such as TikZ. Keep all 15 `--pdf-engine` flags working as before.
- **Typography, math, and scripts.** Deliver complete TeX math typesetting, CJK and right-to-left script shaping and bidirectional layout, proper line breaking and hyphenation, footnotes, headers, tables, and floating figures.
- **Standards by default.** Produce tagged PDF/UA for accessibility and PDF/A for archival compliance by default.
- **Bundled permissive fonts.** Ship permissively licensed Unicode and math fonts so bare Linux containers, continuous integration (CI) runners, and browser environments never render missing-glyph boxes. Load fonts modularly so WASM builds stay within budget.

In v0.1.0, Weavon has the PDF 1.7 core (`--pdf-engine=embedded`). The core is pure Rust with no `unsafe` code, it needs no TeX Live, and it runs with `--sandbox` and an empty `PATH`. It writes bookmarks, links, tables, callouts, footnotes, and PDF redlines with `SOURCE_DATE_EPOCH` determinism, and it does so from the command line, from `weavon-server`, and from `weavon-c`. It also has Flate streams, JPEG and PNG images with `/SMask` transparency, and a PDF/UA structure tree.

Around the PDF core, Weavon has convert-time SVG math for HTML (`--math-svg`), the `weavon-wasm` browser module, and the opt-in PDF reader `reader-pdf` for born-digital PDF. The core bundle of the browser module is 1.86 MiB (1.95 MB) gzipped, and the bundle with the PDF writer and reader is 2.04 MiB (2.13 MB) gzipped. The engine uses the standard PDF fonts, so it writes WinAnsi text only. For that reason, the next steps are bundled Unicode, CJK, and math TrueType fonts with glyph subsetting, math typesetting in the PDF, and PDF/A output.

See [ADR 31](ADR.md#adr-31-ast-direct-embedded-pdf-engine-and-built-in-media-rendering).

### 4. Built-in SVG rasterization and convert-time math

- **Embedded SVG rasterization.** Rasterize SVG images in-process when target formats need bitmap fallbacks, removing any runtime dependency on `rsvg-convert`.
- **Convert-time HTML math.** Render TeX math directly to MathML or inline SVG during conversion so HTML pages need no client-side MathJax or external script loaders.

See [ADR 31](ADR.md#adr-31-ast-direct-embedded-pdf-engine-and-built-in-media-rendering).

### 5. Sandboxed Lua 5.4 and multi-tenant security

- **Virtual filesystem for Lua 5.4 and `lpeg`.** Route `io.open`, `io.lines`, `os`, `package`, and `mediabag` through the `Host` virtual filesystem abstraction so browser tabs, edge workers, and embedded servers never touch the host operating system.
- **Quarto and R Markdown Lua parity.** Maintain full parity for custom Lua readers and writers, `pandoc.layout`, `PANDOC_API_VERSION`, `PANDOC_STATE`, `PANDOC_READER_OPTIONS`, `PANDOC_WRITER_OPTIONS`, `lpeg`, and `re` inside the sandboxed runtime.
- **Configurable resource caps.** Enforce configurable CPU instruction budgets and Lua allocator memory limits per conversion. Deny all host file and network access unless the caller grants explicit capabilities.
- **Bounded expansion and filter steps.** Enforce deterministic step limits on LaTeX macro expansion, template recursion, and filter loops. Because arbitrary LaTeX macros can loop forever, linear-time guarantees depend on hard expansion budgets with clear error diagnostics.

See [ADR 30](ADR.md#adr-30-sandboxed-lua-virtual-filesystem-and-multi-tenant-resource-caps).

### 6. Modular Cargo features and 4 MB WASM budget

- **Modular Cargo features.** Split format families, bundled PDF fonts, syntax highlighting groups, citeproc locales, Lua, and server transport into granular Cargo features so embedders compile only what they use.
- **Lazy-loaded WASM chunks.** Keep the core browser WASM bundle under 4 MB gzipped by splitting heavy format readers, syntax definitions, fonts, and CSL locales into lazy-loaded chunks fetched on demand.

See [ADR 32](ADR.md#adr-32-modular-packaging-wasm-chunking-and-shared-batch-state).

### 7. Authoring workflows, projects, incremental builds, and linting

- **Built-in cross-references.** Implement native `pandoc-crossref` numbering and referencing for figures, tables, equations, code listings, and sections with zero external filter binary.
- **Multi-file book projects.** Support project manifests defining chapters, shared metadata, bibliography, cross-reference scope, and multi-target builds.
- **Shared-state parallel batch mode.** Convert directories and projects across CPU cores while sharing parsed `.bib` files, CSL styles, compiled templates, and pre-warmed Lua states across worker threads. Pair shared state with content-hash incremental caching so unchanged files skip work.
- **Watch mode and scroll sync.** Provide a file-watching live preview mode that maps output blocks and elements back to exact input file and line spans for bidirectional editor scroll sync.
- **EPUB accessibility and document linting.** Add built-in EPUB accessibility conformance checks and a document linter that reports broken links, missing citations, and unresolved cross-references with exact source spans.

See [ADR 32](ADR.md#adr-32-modular-packaging-wasm-chunking-and-shared-batch-state).

### 8. Original MIT data and normalized archive verification

- **Original MIT assets.** Ship original MIT-licensed default templates, `reference.docx`, `reference.pptx`, `reference.odt`, and support data files so standalone `-s` builds work out of the box under `MIT OR Apache-2.0` with no GPL data dependency.
- **Continuous licence auditing.** Audit every bundled CSL style, locale table, Unicode and math font, and syntax-highlighting definition before inclusion and enforce the boundary with `tools/measure/licence_scan.py`.
- **Normalized archive equivalence.** Verify DOCX, PPTX, ODT, and EPUB compatibility by comparing normalized XML trees and archive entries rather than raw compressed `zlib` byte streams. Keep raw archive byte checks only where explicitly needed in compatibility probes.

See [ADR 33](ADR.md#adr-33-original-mit-assets-and-normalized-archive-verification).

### 9. Real-world parity, nightly dashboard, and Quarto integration

- **Real-world corpora beyond Pandoc's test suite.** Expand differential verification to arXiv LaTeX sources, real-world DOCX files from the wild, MediaWiki dumps, and GitHub READMEs.
- **Public nightly differential dashboard.** Publish automated nightly parity, performance, and regression dashboards across Pandoc's test suite, real-world corpora, and all 129 formats.
- **Fast Pandoc release tracking.** Automate upstream release inventory diffs so Weavon tracks each new Pandoc release within days.
- **Quarto integration.** Coordinate with Quarto on Lua filter compatibility, CLI flags, project builds, and packaging so Quarto can bundle Weavon as its conversion engine.

### 10. Native developer workflows

These features come from the two developer wishlist reports of 2026-11-30. Each one is a native-mode feature. `--compat=pandoc-3.14` stays byte-identical with Pandoc 3.14 for each of them. See [ADR 34](ADR.md#adr-34-developer-wishlist-native-extensions-spanned-diagnostics-llmrag-ingestion-and-semantic-diff).

#### 10.1 Compatibility contract

- **One pipeline and one mode value.** The command line, the server, and the bindings use one `weavon::Pipeline`. The command line resolves one `CompatMode` value before it reads a defaults file. `argv[0] == "pandoc"` and `--compat=pandoc-3.14` select compat mode. Readers and writers get plain options and do not read the mode.
- **The `x_` prefix.** Each native-only extension has the `x_` prefix. Pandoc has no extension with this prefix. In compat mode, an `x_` extension, a native option, and a native subcommand word take the existing Pandoc error path, with the same text and exit code.
- **No discovery and no network in compat mode.** Compat mode reads no file and makes no network request that Pandoc does not.
- **Test rule.** Each feature adds one conformance test that runs its trigger input with `--compat=pandoc-3.14` and checks equality with the oracle. `spec/baseline.json` stays green.

#### 10.2 Source spans and diagnostics

- **`SpanTable` and `SourceMap`.** Each reader records source spans in a side table in native mode. The key of a span is the index of its node in walk order. The AST types and the Pandoc JSON form do not change. `SourceMap` maps byte offsets to file, line, and column, and records the origin of transcluded text.
- **Structured diagnostics.** Each diagnostic has a stable rule code, a severity, a primary span, optional secondary spans, a help text, and an optional fix. `--diagnostics=human|json|sarif` selects the output. The `sarif` output is SARIF 2.1.0 for code scanning and editor annotations.
- **"Did you mean?" hints.** An unknown option, format, extension, profile, or template variable gets the nearest known name as a hint.

#### 10.3 Zero-glue command line

- **Project configuration.** Native mode finds `weavon.yaml` in the input folder and its parent folders, up to the folder that holds `.git`. The schema is a superset of the defaults-file schema. Named profiles select a target (`--profile NAME`). `--print-config` prints each effective value and its origin.
- **Transclusion (`x_include`).** Include a file, a line range, or a named snippet. Shift headings and merge metadata. Each read goes through `Host`. A cycle is an error that names each file of the chain.
- **Batch mode.** A glob argument or a folder with `--output-dir` converts files in parallel, mirrors the input tree, continues after a failed file, and prints a summary.
- **`weavon inspect` and `weavon doctor`.** `inspect` prints the AST with spans, the effective extensions, and the resolved options. `doctor` checks PDF engines, the data folder, fonts, Lua, and the network policy.

#### 10.4 LLM and RAG ingestion

- **Clean Markdown.** `--clean` removes attributes, raw HTML, and empty spans and divs. `--main-content` keeps only the main article of an HTML page. `--base-url` resolves relative links. `--to=llm-markdown` applies these settings.
- **AST chunker.** `weavon chunk` writes JSONL chunks with heading breadcrumbs, token estimates, source spans, and metadata. A chunk does not split a table or a code block below the token limit. `--emit-llms-txt` writes `llms.txt` and `llms-full.txt` for a batch.
- **Format sniffing.** In native mode, standard input with no `-f` gets its format from its content.
- **PDF input.** The opt-in Cargo feature `reader-pdf` reads born-digital PDF with a pure-Rust parser. The `PdfPageFallback` hook lets a caller add an OCR or layout engine for image-only pages.

#### 10.5 Semantic diff, dialects, and authoring

- **Semantic diff.** `weavon diff OLD NEW` aligns blocks and then compares words. It writes CriticMarkup, HTML, Markdown, or DOCX with native `<w:ins>` and `<w:del>` redlines.
- **Obsidian and static site dialects.** `-f obsidian` enables `x_callouts`, `x_alerts`, `x_embeds`, `x_block_refs`, and `x_tags`. One canonical callout (a `Div` with a fixed class and attribute schema) feeds writers for Docusaurus MDX (with `x_mdx_safe` escapes), MkDocs Material, Hugo, Astro Starlight, and MyST.
- **Cross-references, lint, and format.** `x_crossref` runs before `citeproc`. `weavon lint` checks accessibility and DocOps rules in each input format and writes SARIF 2.1.0. `weavon fmt` formats Markdown with minimal changes, has `--check`, and refuses to write output whose AST differs from the input AST.
- **Citation lockfiles.** `doi:`, `arxiv:`, `pmid:`, and `isbn:` keys resolve to CSL JSON. `--resolve-citations=off|lockfile|update` selects the resolver, and `off` is the default. `update` writes `weavon-citations.lock.json`. `lockfile` makes no network request.
- **Diagram code blocks.** `x_diagrams` renders Mermaid, Graphviz, Pikchr, and D2 blocks with pure-Rust renderers and a content-hash cache.
- **Bidirectional DOCX collaboration.** `x_criticmarkup` maps review marks to Word tracked changes and comments. The DOCX reader and writer split the overlapping ranges that Google Docs exports. The writer applies custom table styles from `--reference-doc` and can write live Word cross-reference fields and Zotero citation fields.

#### 10.6 Embedding and determinism

- **Cancellation and progress.** `CancelToken` stops a conversion at the next deadline check. `ProgressSink` reports each stage and the file index of a batch. The bindings map them to the cancellation and callback forms of each host language.
- **`SOURCE_DATE_EPOCH` determinism.** With the variable set, native mode writes the same PDF, EPUB, DOCX, PPTX, ODT, and HTML bytes on each run.
- **YAML type preservation.** `--preserve-yaml-types` keeps the source text of a scalar, so `3.10` stays `3.10`. It is the default in native mode.

## Post-v0.1.0 ecosystem backlog

These items come from the ecosystem wishlist. They follow the v0.1.0 tag. Each one is a native-mode feature, and `--compat=pandoc-3.14` stays byte-identical with Pandoc 3.14.

| Item | Scope | Status |
| --- | --- | --- |
| Scanned PDF pages | Detect a page with images and no text, and give it to the caller for OCR. | Landed in v0.1.0. The reader gives `W_PDF_SCANNED_PAGE_NEEDS_OCR` or calls the `PdfPageFallback` hook. |
| Tables in untagged PDF pages | Read tables from lines with aligned column gaps. | Landed in v0.1.0 (`crates/weavon-pdf/src/reader/layout.rs`). |
| Multi-column PDF pages | Read the text of a page with two or more text columns in column order. | Open. The v0.1.0 reader sorts the lines top to bottom and then left to right. |
| MCP server | A built-in stdio MCP server (`weavon mcp`) with tools for conversion, PDF and Office extraction, RAG chunks, diff, and lint. | Open. |
| PDF page presets | Simple YAML and CSS presets for `--pdf-engine=embedded`, for margins, fonts, line spacing, headers, and footers, with no LaTeX template work. | Open. |
| DOCX table styles | A custom DOCX style for each table, and the column widths of the source. | Open. |
| Inline HTML in PDF | Render common inline HTML (`<sup>`, `<sub>`, and a `<span>` with a style) in embedded PDF output. | Open. |
| Browser playground | One offline HTML page that converts documents with the WebAssembly bundle. | Open. |

## Phased delivery roadmap

Each phase ends in a verifiable state with green multi-OS CI and zero regressions against `spec/baseline.json`.

| Phase | Scope | Key deliverables |
| --- | --- | --- |
| **Phase 0 (done)** | Foundation | Done. All 194 built-in Pandoc 3.13 highlight languages (62 KDE language definitions plus the shared Alerts helper, and 132 original Rust definitions), module splits across 21 crate areas, and green CI on Linux, macOS, and Windows. |
| **Phase 1 (v0.1.0, launch-ready)** | Release readiness | Launch-ready. Adversarial review, full HTTP and CGI server parity sweep, launch benchmarks on idle hardware, one-line installers with SHA-256 checks, shell completions, launch README and notices, tag v0.1.0. |
| **Phase 2 (Pillar 1 and data, ADR 34 milestones landed)** | Compat switch, native mode, MIT assets | The ADR 34 milestones landed. These are `--compat=pandoc-3.14` and native mode, `CompatMode` and `weavon::Pipeline`, `SourceMap` and `SpanTable`, SARIF 2.1.0 diagnostics, the zero-glue command line (`weavon.yaml`, `x_include`, `weavon build`), LLM and RAG ingestion (`llm-markdown`, `weavon chunk`), `weavon diff` with DOCX redlines, Obsidian and static site dialects, `weavon lint`, `weavon fmt`, `weavon inspect`, `weavon doctor`, `x_crossref`, `x_diagrams`, citation lockfiles, `SOURCE_DATE_EPOCH` determinism, and `--preserve-yaml-types`. The full scope is the `--compat=pandoc-3.14` switch, default native mode, universal source spans, normalized XML and archive verifier, original MIT templates and `reference.docx`, `reference.pptx`, and `reference.odt`, lossless DOCX round-trips (styles, comments, tracked changes, merged cells), upgraded PPTX writer. The wishlist foundation is `weavon::Pipeline` and `CompatMode`, `SpanTable` and `SourceMap`, structured diagnostics, `x_criticmarkup` and DOCX range hardening, custom DOCX table styles, `SOURCE_DATE_EPOCH` determinism, `--preserve-yaml-types`. |
| **Phase 3 (Pillar 2 and sandbox, in progress)** | Typed AST, native filters, Lua VFS | The phase has delivered the C ABI (`weavon-c`), the Lua deadline and cancel hook, `Limits::max_macro_expansions`, and the `PolicyHost` embedder API. Early parts of Phases 4 and 5 are also done. These are Cargo features for format groups, `x_diagrams` SVGs in the `MediaBag` for the archive writers, a shared file and bibliography cache for `weavon build`, and `weavon watch`. The Python package (`ctypes` over the C ABI) and the Node package (the WASM module with TypeScript types) give a typed AST and `walk` in the process. The full scope is Rust, Python (PyO3), Node (N-API), WASM, and C ABI typed AST and in-process native callbacks, WASM filter modules, Lua 5.4 and `lpeg` virtual filesystem with CPU and memory caps, LaTeX macro expansion and filter step limits, full Quarto Lua API verification, `CancelToken` and `ProgressSink` across the bindings. |
| **Phase 4 (Pillar 3 and WASM, started)** | Embedded PDF, media, modular build | The phase has delivered the embedded PDF 1.7 core (`--pdf-engine=embedded`, pure Rust, no TeX Live, bookmarks, tables, callouts, PDF redlines, `SOURCE_DATE_EPOCH` determinism, in-process PDF in `weavon-server` and `weavon-c`) and the native server routes (`/healthz`, `/metrics`, `/v1/*`, `CancelToken`), Flate streams, JPEG and PNG images, PDF/UA tags, convert-time SVG math (`--math-svg`, `math=svg`), the modular `weavon-wasm` module with an ESM wrapper, and the opt-in PDF reader `reader-pdf` (core `dist` bundle 1.86 MiB gzipped and 2.04 MiB with `--features pdf`, 9.62 ms for 100 KB Markdown to HTML in Node.js). Bundled Unicode, CJK, and math TrueType fonts with glyph subsetting, and original MIT reference documents are next. The full scope is the AST-direct embedded PDF engine with bundled permissive Unicode and math fonts, CJK and RTL shaping, PDF/UA and PDF/A output, raw LaTeX Markdown subset with `\usepackage` diagnostics and TikZ fallback, built-in SVG rasterization, convert-time MathML and SVG math, modular Cargo features, lazy WASM chunks under 4 MB, `x_diagrams` SVG output in the `MediaBag` for LaTeX and PDF. |
| **Phase 5 (Authoring and ecosystem)** | Batch, watch, lint, dashboard, Quarto | Built-in `pandoc-crossref`, multi-file book projects, shared-state parallel batch mode with content-hash caching, watch mode and source-line scroll sync, EPUB accessibility and document linter, arXiv and wild corpora, nightly differential dashboard, rapid Pandoc release automation, Quarto integration. The remaining wishlist workflows are `--resolve-citations=update` through a network-capable `Host::fetch_url`, and live Word and Zotero fields. |

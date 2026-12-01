# Weavon progress

This file holds the current state of `main`. The machine-readable numbers are
in [`spec/baseline.json`](spec/baseline.json),
[`spec/capabilities.json`](spec/capabilities.json),
[`spec/corpus.json`](spec/corpus.json), and
[`spec/pandoc-testsuite.json`](spec/pandoc-testsuite.json).

## Release

- **Version.** 0.1.0, tag `v0.1.0`, 2026-12-01.
- **Changes.** See [`CHANGELOG.md`](CHANGELOG.md) and the
  [release page](https://github.com/weavon/weavon/releases).
- **Installation.** `install.sh` (macOS and Linux), `install.ps1`
  (Windows),
  `cargo binstall --git https://github.com/weavon/weavon weavon-cli`, and
  the archives of the GitHub Release. Each archive has a SHA-256 checksum.

## Current state of `main`

- **47 Rust crates** in the workspace (46 publishable crates and
  `weavon-harness`). The command line, Lua, the server, the C ABI
  (`weavon-c`) and the WebAssembly crate (`weavon-wasm`) share one format
  registry.
- **Formats.** The command line supports all 52 Pandoc 3.13 input formats
  and all 77 output formats, including PDF. The PDF driver supports all
  15 `--pdf-engine` values. Lua uses the shared registry for all 52 readers
  and 76 writers. All 7,232 LaTeX reader units pass. See
  [known issues](docs/ISSUES.md) for the remaining differences.
- **Math.** The math crate renders TeX as Typst, Office Math Markup Language
  (OMML), and eqn with `to_typst`, `to_omml`, and `to_eqn`.
- **Clean-room highlighting.** A Rust syntax builder and 74 clean-room
  definitions, with the 63 permissive KDE definitions, highlight 137
  languages. The registry loads each definition on first use. It has
  0 unresolved embedded targets and no external keyword lists. The
  highlight replay has 0 differences in 13,986 cases.
- **HTML resources and the server.** `--embed-resources` and
  `--self-contained` work across the 8 HTML and slide writers and the
  HTML-to-PDF engines. The zero-dependency HTTP/1.1 server
  (`weavon-server`) runs as `weavon server` and `pandoc-server`, and as a
  CGI program.
- **Lua.** Lua 5.4.8 and LPeg 1.1.0 run filters, custom readers, and custom
  writers. All `pandoc.*` modules are present. A deadline and a cancel hook
  stop long filters.
- **Limits.** Template rendering, conversion deadlines, worker panic
  recovery, LaTeX macro expansion (`Limits::max_macro_expansions`), and the
  Org, ZIP, CSL, TagSoup, and PDF reader budgets bound the work for hostile
  input.
- **Native mode (ADR 34).** `CompatMode`, source spans, SARIF 2.1.0
  diagnostics, `CancelToken`, the `x_` extensions, and the input format
  sniffer are in the core crates. `weavon.yaml` profiles with
  `--trust-config`, `x_include`, `x_crossref`, `x_diagrams` (pure-Rust SVG
  for Mermaid, Graphviz DOT, and D2), citation lockfiles, HTML readability
  extraction, `llm-markdown`, DOCX redlines, the Obsidian preset, 5 static
  site writers, `--preserve-yaml-types`, and `SOURCE_DATE_EPOCH` archives
  are available.
- **Subcommands.** `weavon build`, `watch`, `chunk`, `diff`, `lint`, `fmt`,
  `inspect`, `doctor`, `completions`, and `server`. `weavon completions`
  prints Bash, Zsh, fish, and PowerShell scripts. `weavon doctor` reports
  if `pandoc` on the `PATH` is Weavon.
- **Embedded PDF engine.** `--pdf-engine=embedded` writes PDF 1.7 in pure
  Rust (`#![forbid(unsafe_code)]`), with no TeX Live and no external
  program. It writes bookmarks, links, tables, callouts, footnotes, Flate
  streams, JPEG and PNG images, PDF/UA tags, and PDF redlines
  (`weavon diff old new -o redline.pdf`). The CLI, `weavon-server`, and
  `weavon-c` use it in native mode.
- **PDF input.** The opt-in Cargo feature `reader-pdf` reads born-digital
  PDF in native mode (`read_pdf`, `read_pdf_with_fallback`, and the
  `PdfPageFallback` hook). A page with images and no text gives
  `W_PDF_SCANNED_PAGE_NEEDS_OCR`.
- **Native server routes.** `weavon server` adds `GET /healthz`, Prometheus
  `GET /metrics`, and the raw-body routes `POST /v1/convert`, `/v1/diff`,
  `/v1/chunk`, and `/v1/lint`. `pandoc-server` and `--compat=pandoc-3.13`
  keep the Pandoc 3.13 behaviour.
- **Embedding.** The C ABI (`include/weavon.h`) runs each call in a sandbox
  with 64 MiB input and output limits, an 8 MiB stack, and panic capture.
  `weavon-wasm` builds a browser module with an ESM wrapper. The core
  bundle is about 2.05 MB gzipped, and the core bundle with PDF about
  2.24 MB. `bindings/python` (`ctypes` over the C ABI) and `bindings/node`
  (the WASM module) give a typed AST and `walk` in the process.
- **Size and speed.** The stripped `dist` binary is 13,360,368 bytes
  (12.74 MiB). The embedded data is compressed.
  [`docs/BENCHMARKS.md`](docs/BENCHMARKS.md) has the results.
- **Verification and measurement suites** are in `tools/measure/` and the
  tool folders that [`docs/README.md`](docs/README.md#tools) lists.
  `weavon-harness` compares work-folder files, symlinks, and ZIP archive
  content.

### Implemented formats and subsystems

- **Readers.** `json`, `native`, `commonmark`, `gfm`, `commonmark_x`,
  `markdown` (and variants), `html`, `csljson`, `docx` (105 of 105 Pandoc
  `readers/docx` tests, 33 of 33 corpus units), `odt`, `fodt` (44 of 44 Pandoc
  `readers/odt` tests, 24 of 24 corpus units), `rst` (48 of 48 corpus units),
  `latex`, `org`, `rtf`, `mediawiki`, `dokuwiki`, `jira`, `creole`,
  `docbook`, `jats`, `bits`, `fb2`, `epub`, `bibtex`, `biblatex`, `ris`,
  `typst`, `man`, `mdoc`, `csv`, `tsv`, `pod`, `endnotexml`, `asciidoc`,
  `ipynb`, `djot`, `tikiwiki`, `twiki`, `vimwiki`, `textile`, `muse`,
  `t2t`, `haddock`, `opml`, `xml`, `xlsx`, and `pptx`.
- **Writers.** `json`, `native`, `html`, `html4`, `csljson`, `markdown`,
  `gfm`, `commonmark`, `commonmark_x`, `plain` (+ variants, with standalone
  templates), `latex`, `beamer` (fragments + standalone templates, `$highlighting-macros$`, `$pdf-trailer-id$`),
  `opendocument`, `odt`, `fodt` (fragment + standalone `default.opendocument`, `--reference-doc`, MathML),
  `rst` (fragment + standalone `default.rst`, simple/grid/list tables, `+literate_haskell`),
  `org`, `rtf`, `mediawiki`, `dokuwiki`, `jira`, `docbook`, `docbook4`,
  `docbook5`, `jats`, `jats_archiving`, `jats_publishing`, `jats_articleauthoring`,
  `fb2`, `tei`, `epub`, `epub2`, `epub3`, `bibtex`, `biblatex`, `typst`,
  `man`, `ms`, `docx`, `asciidoc`, `asciidoctor`, `asciidoc_legacy`,
  `ipynb`, `djot`, `xwiki`, `zimwiki`, `revealjs`, `slidy`, `dzslides`,
  `slideous`, `s5`, `textile`, `muse`, `t2t`, `haddock`, `opml`,
  `vimdoc`, `icml`, `texinfo`, `context`, `ansi`, `bbcode`,
  `bbcode_fluxbb`, `bbcode_hubzilla`, `bbcode_phpbb`, `bbcode_steam`,
  `bbcode_xenforo`, `xml`, `chunkedhtml`, and `pptx`.
- **CLI and infrastructure.** command-line option parsing, defaults files,
  resource search, `--extract-media`, `--citeproc` / `-C` (full CSL 1.0.2
  engine with DUCET 13.0.0 collation, sorting, disambiguation, collapsing,
  positions, bibliography generation; 63/72 Pandoc `cite` tests pass with
  runtime data dir), templates, JSON filters, Lua 5.4.8 + LPeg 1.1.0 filters,
  Lua custom readers (`-f FILE.lua`), Lua custom writers (`-t FILE.lua`),
  `pandoc lua` / `pandoc-lua` interpreter mode, `pandoc.read`/`pandoc.write`
  in filters, syntax highlighting (`weavon-highlight` wired into `weavon-html`,
  `weavon-latex`, and `weavon-cli`), PDF output through `weavon-pdf`,
  logging, errors, and exit codes.

### Measured results of `v0.1.0`

- **Conformance harness (`spec/baseline.json`).** 65,891 of 65,937 runnable
  units pass (99.93%). 65,776 units are byte-identical, 420 units are skipped,
  46 units fail on purpose, and 0 units regress.
- **Capability matrix (`spec/capabilities.json`).** 90 of 90 extensions,
  50 of 52 input formats, 75 of 77 output formats, and 99 of 109 options
  pass. No entry fails. The other entries are partial or not applicable.
- **Pandoc 3.13 upstream test suite (`spec/pandoc-testsuite.json`).** 2,228 of
  2,231 tests pass. This is 100% of the tests that are not GPL text. The
  3 failures are the GPL shell completion scripts.
- **Real-document corpus (`spec/corpus.json`).** 690 of 690 units pass
  (100.0%), with 230 HTML, 230 JSON, and 230 Markdown units.
- **Syntax highlighting.** 137 languages highlight (63 permissive KDE
  definitions and 74 clean-room Rust definitions). The registry has
  0 unresolved embedded targets. The replay has 0 differences in 13,986 cases.
- **HTTP and CGI server (`weavon server`, `pandoc-server`).** 120 of 120
  contract oracle cases pass. All 25 of 25 fixable server parity clusters are
  byte-identical over HTTP and CGI (50 of 50 checks). In the full server
  matrix (`tools/server/server.py`), 67,813 of 67,828
  units are equal (99.98%). The 15 other units are deliberate: the oracle
  crash of I-JSON-01 (6), the server nesting limit of I-SERVER-04 (8), and
  the version text of I-CLI-09 (1).
- **Lua interface (`crates/weavon-lua/MODULES.md`).** 468 of 468 Pandoc 3.13
  API names match, with 0 different kinds and 0 absent names.
- **Speed and size.** On 1 MB inputs, the `dist`
  binary needs 36.4 ms for CommonMark to JSON, 32.3 ms for HTML to JSON,
  22.2 ms for JSON to HTML, 20.6 ms for JSON to LaTeX, and 136.2 ms for
  Markdown to HTML. Pandoc 3.13 needs 225.8 ms to 2,235.4 ms for the same
  conversions. The peak RSS is 28.7 MiB to 131.1 MiB (Pandoc 153.7 MiB to
  263.2 MiB).

## Open priorities

The working-backwards 1.0 specification and the phased roadmap are in
[`docs/VISION.md`](docs/VISION.md).

1. **Phase 1 (v0.1.0 launch).** The release is ready. Tag `v0.1.0` on a
   commit with green CI on all 5 jobs.
2. **Phase 2 (ADR 34 native mode).** The compatibility switch, the
   diagnostics, the zero-glue command line, LLM and RAG ingestion, the
   semantic diff, lint, fmt, `x_crossref`, `x_diagrams`, and citation
   lockfiles are done and on `main`.
3. **Phase 3 (next).** The next items follow.
   - Add PyO3 and N-API bindings for the typed AST and in-process native
     filters.
   - Put Lua 5.4 and `lpeg` behind the virtual filesystem with CPU and
     memory caps.
   - Add a `Host::fetch_url` with network access, so that
     `--resolve-citations=update` can fetch missing keys.
   - Let LaTeX and PDF output use the `x_diagrams` SVG output from the
     `MediaBag`.
4. **Phase 4 (started).** The embedded PDF 1.7 engine, the native server
   routes, images, PDF/UA tags, SVG math for HTML, the browser WASM module,
   and the PDF reader are done. The next items follow.
   - Bundle permissive Unicode, CJK, and math TrueType fonts with glyph
     subsetting, so the embedded engine writes text outside WinAnsi.
   - Write clean-room MIT reference documents.
   - Add PDF/A output, and typeset math in the PDF.
5. **Phase 5.** Execute the rest of [`docs/VISION.md`](docs/VISION.md) in
   the order of its three primary pillars.

## Oracle and licence decisions

- **Pinned oracle.** Pandoc 3.13 (`pandoc-3.13-arm64-macOS.zip`), binary
  SHA-256 `8f17378a70e46eed7b63b5433fff6f5a0802f92659aa5782418548e0ca4a8e44`
  (recorded in `spec/inventory/oracle.json`).
- **Copyleft data files (D1 to D4).** GPL and CC-BY-SA Pandoc data files
  (`default.csl`, translations, reference documents, 98 copyleft and
  34 unlicensed syntax definitions) are not in this repository. Weavon ships
  its own clean-room replacements for the CSL data, the labels, and 74 syntax
  definitions. Users can load the Pandoc files at run time from a data
  directory (`--data-dir` or `WEAVON_DATA_DIR`).
- **External test suites (D5).** The repository holds no Pandoc tests and no
  CommonMark specification examples. Tools under `tools/` run them outside the
  repository and record only numbers.
- **Output script literals (D7).** Byte-identical HTML needs some fixed output
  byte sequences (for example the `--katex` loader). These sequences can be
  documented literals in the source. Stored conformance results check them by
  digest and do not hold the script text.

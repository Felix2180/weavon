# Weavon progress

This file describes the current state of `main`. The machine-readable numbers
are in [`spec/baseline.json`](spec/baseline.json),
[`spec/capabilities.json`](spec/capabilities.json),
[`spec/corpus.json`](spec/corpus.json), and
[`spec/pandoc-testsuite.json`](spec/pandoc-testsuite.json).

## Release

- **Version.** The current release is 0.1.0, with the tag `v0.1.0`, from
  2026-12-02.
- **Changes.** [`CHANGELOG.md`](CHANGELOG.md) and the
  [release page](https://github.com/weavon/weavon/releases) list them.
- **Installation.** Weavon installs with `install.sh` on macOS and Linux,
  with `install.ps1` on Windows, with
  `cargo binstall --git https://github.com/weavon/weavon weavon-cli`, or from
  the archives of the GitHub Release. Each archive has a SHA-256 checksum.

## Current state of `main`

- **47 Rust crates** make up the workspace, which is 46 publishable crates
  and `weavon-harness`. The command line, Lua, the server, the C ABI
  (`weavon-c`), and the WebAssembly crate (`weavon-wasm`) share one format
  registry.
- **Formats.** The command line supports all 52 Pandoc 3.13 input formats
  and all 77 output formats, including PDF, and the PDF driver supports all
  15 `--pdf-engine` values. Lua uses the shared registry for all 52 readers
  and 76 writers. All 7,232 LaTeX reader units pass, and the
  [known issues](docs/ISSUES.md) list the remaining differences.
- **Math.** The math crate renders TeX as Typst, Office Math Markup Language
  (OMML), and eqn with `to_typst`, `to_omml`, and `to_eqn`.
- **Clean-room highlighting.** 62 KDE language definitions (plus the shared
  Alerts helper) and 132 clean-room Rust definitions embedded in
  `clean-syntaxes.zlib` highlight all 194 of 194 Pandoc 3.13 built-in
  languages. The registry loads each definition on first use. It has 0
  unresolved embedded targets and no external keyword lists, and the highlight
  replay has 0 differences in 13,986 cases.
- **HTML resources and the server.** `--embed-resources` and
  `--self-contained` work across the 8 HTML and slide writers and the
  HTML-to-PDF engines. The zero-dependency HTTP/1.1 server
  (`weavon-server`) runs as `weavon server`, as `pandoc-server`, and as a
  CGI program.
- **Lua.** Lua 5.4.8 and LPeg 1.1.0 run filters, custom readers, and custom
  writers. All `pandoc.*` modules are present, and a deadline and a cancel
  hook stop long filters.
- **Limits.** Template rendering, conversion deadlines, worker panic
  recovery, LaTeX macro expansion (`Limits::max_macro_expansions`), and the
  Org, ZIP, CSL, TagSoup, and PDF reader budgets bound the work on hostile
  input.
- **Native mode (ADR 34).** `CompatMode`, source spans, SARIF 2.1.0
  diagnostics, `CancelToken`, the `x_` extensions, and the input format
  sniffer live in the core crates. Native mode also offers `weavon.yaml`
  profiles with `--trust-config`, `x_include`, `x_crossref`, `x_diagrams`
  (pure-Rust SVG for Mermaid, Graphviz DOT, and D2), citation lockfiles,
  HTML readability extraction, `llm-markdown`, DOCX redlines, the Obsidian
  preset, 5 static site writers, `--preserve-yaml-types`, and
  `SOURCE_DATE_EPOCH` archives.
- **Subcommands.** Weavon has `weavon build`, `watch`, `chunk`, `diff`,
  `lint`, `fmt`, `inspect`, `doctor`, `completions`, and `server`.
  `weavon completions` prints Bash, Zsh, fish, and PowerShell scripts, and
  `weavon doctor` reports whether the `pandoc` on the `PATH` is Weavon. The
  new `weavon init` writes a starter `weavon.yaml`, and the new
  `weavon setup` shows and changes the drop-in `pandoc` link.
- **Embedded PDF engine.** `--pdf-engine=embedded` writes PDF 1.7 in pure
  Rust (`#![forbid(unsafe_code)]`), with no TeX Live and no external
  program. It writes bookmarks, links, tables, callouts, footnotes, Flate
  streams, JPEG and PNG images, `PDF/UA` tags, and PDF redlines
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
  The `dist-lib` profile keeps `panic = "unwind"` for the C ABI, Python
  bindings, and the official Docker server image (`Dockerfile`), so panic
  capture still works. `weavon-wasm` builds a browser module with an ESM
  wrapper. The `dist` core bundle is 1.86 MiB (1,952,445 bytes) gzipped
  (4.21 MiB raw) and converts 100 KB Markdown to HTML in 9.62 ms (6.48 ms
  CommonMark to HTML) in Node.js, and adding `--features pdf` gives 2.04 MiB
  (2,133,909 bytes) gzipped (4.67 MiB raw). `bindings/python` (`ctypes` over
  the C ABI) and `bindings/node` (the `dist` WASM module, where a panic traps
  inside the WASM instance while the Node process continues and the Vite
  plugin resets automatically) give a typed AST and `walk` inside the process.
- **Size and speed.** The stripped ARM64 `dist` binary is 9,377,504 bytes
  (8.94 MiB, 9.38 MB, down 29.5% from 13.30 MB), and the shipped ARM64 binary
  before `strip` is 9,432,128 bytes (9.43 MB), with embedded data compressed
  and `panic = "abort"` (exit code 62 on internal error). That is 20.8 times
  smaller than Pandoc 3.13 (195.35 MB), 18.6% smaller than Carta 0.0.16 binary
  alone (11.52 MB), and 42.7% smaller than Carta plus its required `syntax/`
  directory (16.37 MB). [`docs/BENCHMARKS.md`](docs/BENCHMARKS.md) has the
  full quiet Apple M1 head-to-head results, and
  [`docs/SERVER.md`](docs/SERVER.md) documents server deployment profiles.
- **Verification and measurement suites** are in `tools/measure/` and in the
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
  `gfm`, `commonmark`, `commonmark_x`, `plain` (and variants, with
  standalone templates), `latex`, `beamer` (fragments and standalone
  templates, with `$highlighting-macros$` and `$pdf-trailer-id$`),
  `opendocument`, `odt`, `fodt` (fragment and standalone
  `default.opendocument`, with `--reference-doc` and MathML), `rst`
  (fragment and standalone `default.rst`, with simple tables, grid tables,
  list tables, and `+literate_haskell`), `org`, `rtf`, `mediawiki`,
  `dokuwiki`, `jira`, `docbook`, `docbook4`, `docbook5`, `jats`,
  `jats_archiving`, `jats_publishing`, `jats_articleauthoring`, `fb2`,
  `tei`, `epub`, `epub2`, `epub3`, `bibtex`, `biblatex`, `typst`, `man`,
  `ms`, `docx`, `asciidoc`, `asciidoctor`, `asciidoc_legacy`, `ipynb`,
  `djot`, `xwiki`, `zimwiki`, `revealjs`, `slidy`, `dzslides`, `slideous`,
  `s5`, `textile`, `muse`, `t2t`, `haddock`, `opml`, `vimdoc`, `icml`,
  `texinfo`, `context`, `ansi`, `bbcode`, `bbcode_fluxbb`,
  `bbcode_hubzilla`, `bbcode_phpbb`, `bbcode_steam`, `bbcode_xenforo`,
  `xml`, `chunkedhtml`, and `pptx`.
- **CLI and infrastructure.** The command line has option parsing, defaults
  files, resource search, `--extract-media`, templates, JSON filters,
  logging, errors, and exit codes. `--citeproc` (or `-C`) runs a full
  CSL 1.0.2 engine with DUCET 13.0.0 collation, sorting, disambiguation,
  collapsing, positions, and bibliography generation, and 63 of 72 Pandoc
  `cite` tests pass with a runtime data directory. Lua 5.4.8 and
  LPeg 1.1.0 run filters, custom readers (`-f FILE.lua`), and custom
  writers (`-t FILE.lua`). `pandoc lua` and `pandoc-lua` start the
  interpreter mode, and filters can call `pandoc.read` and `pandoc.write`.
  Syntax highlighting comes from `weavon-highlight`, which `weavon-html`,
  `weavon-latex`, and `weavon-cli` use, and PDF output goes through
  `weavon-pdf`.

### Measured results of `v0.1.0`

- **Conformance harness (`spec/baseline.json`).** 65,891 of 65,937 runnable
  units pass (99.93%), and 65,776 of the passing units are byte-identical.
  The 46 units that do not pass fail on purpose, 420 more units are
  skipped, and 0 units regress.
- **Capability matrix (`spec/capabilities.json`).** 90 of 90 extensions,
  50 of 52 input formats, 75 of 77 output formats, and 99 of 109 options
  pass. No entry fails, and the other entries are partial or not
  applicable.
- **Pandoc 3.13 upstream test suite (`spec/pandoc-testsuite.json`).** 2,228 of
  2,231 tests pass, which is 100% of the tests that are not GPL text. The
  3 failures are the GPL shell completion scripts.
- **Real-document corpus (`spec/corpus.json`).** 690 of 690 units pass
  (100.0%), with 230 HTML, 230 JSON, and 230 Markdown units.
- **Syntax highlighting.** All 194 of 194 Pandoc 3.13 built-in languages
  highlight, using 62 KDE language definitions (plus the shared Alerts helper)
  and 132 clean-room Rust definitions embedded in `clean-syntaxes.zlib`. The
  registry has 0 unresolved embedded targets, and the replay has 0 differences
  in 13,986 cases.
- **HTTP and CGI server (`weavon server`, `pandoc-server`).** 120 of 120
  contract oracle cases pass. All 25 of 25 fixable server parity clusters are
  byte-identical over HTTP and CGI (50 of 50 checks). In the full server
  matrix (`tools/server/server.py`), 67,813 of 67,828 units are equal
  (99.98%). The 15 other units differ on purpose. They are the oracle crash
  of I-JSON-01 (6 units), the server nesting limit of I-SERVER-04 (8 units),
  and the version text of I-CLI-09 (1 unit).
- **Lua interface (`crates/weavon-lua/MODULES.md`).** 468 of 468 Pandoc 3.13
  API names match, with 0 different kinds and 0 absent names.
- **Speed and size.** On a quiet Apple M1 (21 interleaved `posix_spawn` runs,
  11 of 11 outputs byte-equal to Pandoc 3.13), the stripped 9.38 MB `dist`
  binary beats Pandoc 3.13 by 16.8x to 46.1x in wall time and 4.2x to 17.5x in
  peak RSS (CommonMark to JSON 23.88 ms, HTML to JSON 18.16 ms, JSON to HTML
  10.06 ms, JSON to LaTeX 12.54 ms, Markdown to HTML 53.60 ms, LaTeX to JSON
  22.02 ms, DOCX to JSON 51.27 ms, cold start 2.65 ms and 2.5 MiB RSS). It
  also beats Carta 0.0.16 on all 11 cases in speed (1.13x to 1.77x faster
  default, 1.22x to 1.67x with `--mathml`) and peak RSS (1.04x to 3.66x
  lower), and beats ferrodoc 1.0.1 on all 10 supported cases in speed (1.20x
  to 3.82x faster) and peak RSS (1.04x to 3.00x lower).

## Open priorities

The working-backwards 1.0 specification and the phased roadmap are in
[`docs/VISION.md`](docs/VISION.md).

1. **Phase 1 (v0.1.0 launch).** The release is ready. Tag `v0.1.0` on a
   commit with green CI on all 5 jobs.
2. **Phase 2 (ADR 34 native mode).** The compatibility switch, the
   diagnostics, the zero-glue command line, LLM and RAG ingestion, the
   semantic diff, lint, fmt, `x_crossref`, `x_diagrams`, and citation
   lockfiles are done and on `main`.
3. **Phase 3 (next).** Phase 3 has four items.
   - Add PyO3 and N-API bindings for the typed AST and for native filters
     inside the process.
   - Put Lua 5.4 and `lpeg` behind the virtual filesystem with CPU and
     memory caps.
   - Add a `Host::fetch_url` with network access, so that
     `--resolve-citations=update` can fetch missing keys.
   - Let LaTeX and PDF output use the `x_diagrams` SVG output from the
     `MediaBag`.
4. **Phase 4 (started).** The embedded PDF 1.7 engine, the native server
   routes, images, `PDF/UA` tags, SVG math for HTML, the browser WASM
   module, and the PDF reader are done. Three items remain.
   - Bundle permissive Unicode, CJK, and math TrueType fonts with glyph
     subsetting, so the embedded engine writes text outside WinAnsi.
   - Write clean-room MIT reference documents.
   - Add `PDF/A` output, and typeset math in the PDF.
5. **Phase 5.** Carry out the rest of [`docs/VISION.md`](docs/VISION.md) in
   the order of its three primary pillars.

## Oracle and licence decisions

- **Pinned oracle.** The oracle is Pandoc 3.13
  (`pandoc-3.13-arm64-macOS.zip`), with the binary SHA-256
  `8f17378a70e46eed7b63b5433fff6f5a0802f92659aa5782418548e0ca4a8e44`
  recorded in `spec/inventory/oracle.json`.
- **Copyleft data files (D1 to D4).** The GPL and CC-BY-SA Pandoc data files
  (`default.csl`, translations, reference documents, 98 copyleft and
  34 unlicensed syntax definitions) are not in this repository. Weavon ships
  its own clean-room replacements for the CSL data, the labels, and 132 syntax
  definitions (covering all 194 built-in languages alongside 62 KDE language
  definitions and the shared Alerts helper). Users can load the Pandoc files at run time from a data
  directory (`--data-dir` or `WEAVON_DATA_DIR`).
- **External test suites (D5).** The repository holds no Pandoc tests and no
  CommonMark specification examples. Tools under `tools/` run them outside the
  repository and record only numbers.
- **Output script literals (D7).** Byte-identical HTML needs some fixed output
  byte sequences, for example the `--katex` loader. These sequences can be
  documented literals in the source. Stored conformance results check them by
  digest and do not hold the script text.

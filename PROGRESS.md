# Weavon progress

This file describes the current state of `main`. The machine-readable numbers
are in [`spec/baseline.json`](spec/baseline.json),
[`spec/capabilities.json`](spec/capabilities.json),
[`spec/corpus.json`](spec/corpus.json), and
[`spec/pandoc-testsuite.json`](spec/pandoc-testsuite.json).

## Release

The release version is `0.2.0`, dated 2026-12-04. The canonical site is
[weavon.org](https://weavon.org/). The shell installer downloads the release
archive and checks its SHA-256 checksum.

```sh
curl -fsSL https://weavon.org/install.sh | sh
```

Windows uses `https://weavon.org/install.ps1`. See the
[changelog](CHANGELOG.md) for release changes and the
[release page](https://github.com/weavon/weavon/releases) for archives.

## Waves 2 to 6

| Wave | Status |
| --- | --- |
| 2 | Reduced binary size and memory use. Added shared parsers, sandboxed Lua, bounded network fetch, and web article extraction. Closed several parity cases in [the issue list](docs/ISSUES.md). |
| 3 | Extended embedded PDF with font subsets, mathematics, vector images, and tagged output. Added native same-format preservation for DOCX and PPTX. |
| 4 | Added sandboxed WebAssembly filters and native Python and Node.js bindings. Added opt-in sandboxed Lua to the native HTTP service. |
| 5 | Added `mcp`, `lsp`, `preview`, `extract`, `redact`, and `git-setup`. Added data tables, multi-target books, and starter templates. |
| 6 | Deferred abbreviation and translation loading. Reduced work in DOCX parsing and highlighting. Set the release version and site metadata. |

## Current state of `main`

- **51 Rust crates** make up the workspace. Cargo can publish 50 crates.
  `weavon-harness` is the test tool. The command line, Lua, the server, the
  C ABI, and the WebAssembly crate share one format registry.
- **Formats.** The command line supports all 52 Pandoc 3.13 input formats
  and all 77 output formats, including PDF, and the PDF driver supports all
  15 `--pdf-engine` values. Lua uses the shared registry for all 52 readers
  and 76 writers. All 7,232 LaTeX reader units pass, and the
  [known issues](docs/ISSUES.md) list the remaining differences.
- **Math.** The math crate renders TeX as Typst, Office Math Markup Language
  (OMML), and eqn with `to_typst`, `to_omml`, and `to_eqn`.
- **Syntax highlighting.** 62 KDE language definitions (plus the shared
  Alerts helper) and 132 original Rust definitions embedded in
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
- **Subcommands.** Weavon has `build`, `watch`, `chunk`, `diff`, `lint`,
  `fmt`, `inspect`, `doctor`, `completions`, `server`, `init`, and `setup`.
  Wave 5 added `mcp`, `lsp`, `preview`, `extract`, `redact`, and
  `git-setup`.
- **Embedded PDF engine.** `--pdf-engine=embedded` writes PDF 1.7 in Rust
  without TeX. It renders math, embeds Unicode font subsets, and supports
  vector images, links, tables, footnotes, and PDF tags. It supports a
  subset of raw LaTeX. The command line, server, and C ABI use it in native
  mode.
- **PDF input.** The opt-in Cargo feature `reader-pdf` reads born-digital
  PDF in native mode (`read_pdf`, `read_pdf_with_fallback`, and the
  `PdfPageFallback` hook). A page with images and no text gives
  `W_PDF_SCANNED_PAGE_NEEDS_OCR`.
- **Native server routes.** `weavon server` adds `GET /healthz`, Prometheus
  `GET /metrics`, and the raw-body routes `POST /v1/convert`, `/v1/diff`,
  `/v1/chunk`, and `/v1/lint`. `pandoc-server` and `--compat=pandoc-3.13`
  keep the Pandoc 3.13 behaviour.
- **Embedding.** The C ABI (`include/weavon.h`) runs each call in a
  sandbox with size limits and panic capture. The `dist-lib` profile
  keeps `panic = "unwind"`. The browser build uses `weavon-wasm`.
  Python and Node.js can use native modules built with PyO3 and Node-API.
  The publish workflow packages the C library for Python and WebAssembly
  for Node.js.
- **Size.** The stripped ARM64 `dist` binary is 9,256,784 bytes
  (9.26 MB, 8.83 MiB). It is 120,736 bytes smaller than the v0.1.0
  baseline of 9,377,520 bytes. It links only to
  `/usr/lib/libSystem.B.dylib` on macOS.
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

### Measured results of `v0.2.0`

The conformance baseline has 65,891 exact matches out of 65,937 units
(99.93%). The other 46 units differ on purpose.

These are the quiet Apple Silicon ARM64 macOS medians on 1 MB inputs.
RSS means resident set size. See [the full benchmark tables](docs/BENCHMARKS.md#weavon-v020)
for the other tools.

| Workload | Weavon v0.2.0 (ms) | Peak RSS (MiB) | Speedup vs Pandoc |
| --- | ---: | ---: | ---: |
| `cm-json` | 28.51 | 27.1 | 26.8x |
| `html-json` | 19.53 | 20.0 | 41.3x |
| `json-json` | 7.87 | 9.3 | 16.5x |
| `json-html` | 13.95 | 11.1 | 17.7x |
| `json-html-nohl` | 9.52 | 10.2 | 21.3x |
| `json-latex` | 14.41 | 10.7 | 15.3x |
| `json-latex-nohl` | 9.89 | 9.9 | 18.5x |
| `md-html` | 62.61 | 29.3 | 36.7x |
| `md-html-nohl` | 44.82 | 28.2 | 49.7x |
| `latex-json` | 26.06 | 27.3 | 22.0x |
| `docx-json` | 54.65 | 35.9 | 33.0x |

### Recorded compatibility checks

The following results describe the recorded test suites.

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
  and 132 original Rust definitions embedded in `clean-syntaxes.zlib`. The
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
## Open priorities

The [1.0 roadmap](docs/VISION.md) lists the remaining work. The embedded
PDF engine still has limits on raw LaTeX and font coverage. See
[the issue list](docs/ISSUES.md) for remaining Pandoc differences and
[the architecture decisions](docs/ADR.md) for current implementation limits.

## Oracle and licence decisions

- **Pinned oracle.** The oracle is Pandoc 3.13
  (`pandoc-3.13-arm64-macOS.zip`), with the binary SHA-256
  `8f17378a70e46eed7b63b5433fff6f5a0802f92659aa5782418548e0ca4a8e44`
  recorded in `spec/inventory/oracle.json`.
- **Copyleft data files (D1 to D4).** The GPL and CC-BY-SA Pandoc data files
  (`default.csl`, translations, reference documents, 98 copyleft and
  34 unlicensed syntax definitions) are not in this repository. Weavon ships
  its own original MIT-licensed replacements for the CSL data, the labels, and 132 syntax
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

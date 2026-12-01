# Changelog

All notable changes to Weavon are in this file. The versions follow
[Semantic Versioning](https://semver.org/).

## [0.1.0] - 2026-12-01

First release of Weavon, a Rust document converter that is compatible with
Pandoc 3.13. The results below are the measured results of `v0.1.0`.

### Installation

- Install with one command on macOS and Linux:
  `curl -fsSL https://weavon.github.io/weavon/install.sh | sh`. The script
  detects the operating system and the processor, downloads the archive of
  the GitHub Release, checks its SHA-256 checksum, and installs `weavon`
  into `~/.local/bin`. `--as-pandoc` also makes a `pandoc` link to `weavon`,
  and `--uninstall` removes both.
- Install with one command on Windows:
  `irm https://weavon.github.io/weavon/install.ps1 | iex`. The script works
  in Windows PowerShell 5.1 and PowerShell 7, checks the SHA-256 checksum,
  installs `weavon.exe`, and adds the folder to the user `PATH` one time.
- Install with
  `cargo binstall --git https://github.com/weavon/weavon weavon-cli`.
  The crate metadata points to the release archives.
- Each GitHub Release has archives for 5 targets, a `.sha256` file for each
  archive, and `SHA256SUMS.txt` with all the checksums.

### Command-line tools

- Add `weavon completions bash|zsh|fish|powershell`. The scripts complete
  the subcommands, the options, the input and output formats, and the PDF
  engines. Weavon makes them from its own option tables.
  `weavon completions --help` shows the install command for each shell.
- `weavon doctor` reports the `pandoc` program on the `PATH`. It tells you
  if `pandoc` is Weavon (drop-in mode), another program, or not found, and
  gives a hint. `weavon doctor --json` adds `pandoc_on_path` and
  `pandoc_is_weavon`.
- `weavon --help` starts with quick start examples and a list of the
  commands. `weavon --compat=pandoc-3.13 --help` and `pandoc --help` keep
  the help text of Pandoc 3.13.

### Project name

The project name changed from Randoc to Weavon before the first release. The
crates, the program, the C, WebAssembly, Python, and Node interfaces, the
configuration files, and the environment variables now use the names
`weavon`, `Weavon`, and `WEAVON_*`. The repository is
<https://github.com/weavon/weavon>.

### Formats and features

- Read all 52 input formats and write all 77 output formats of Pandoc 3.13,
  with all 90 extensions.
- Apply Lua 5.4 filters, custom readers, and custom writers with LPeg 1.1.0.
  All 468 names of the Pandoc 3.13 Lua interface are available.
- Apply JSON filters.
- Process citations with CSL 1.0.2. Weavon includes its own default style and
  locales, so `--citeproc` works without `--csl`.
- Write PDF through the 15 external engines of `--pdf-engine`.
- Embed resources in HTML output with `--embed-resources` and
  `--self-contained`.
- Highlight code in 137 languages. 74 definitions are clean-room Rust code,
  and 63 are permissively licensed KDE definitions.
- Run the conversion server as `weavon server`, `weavon-server`, or
  `pandoc-server`, over HTTP or as a CGI program (`pandoc-server.cgi`).
- Run as `pandoc` through a link. The first line of `--version` is then
  `pandoc 3.13`.

### Native mode and developer workflows

These features follow [ADR 34](docs/ADR.md#adr-34-developer-wishlist-native-extensions-spanned-diagnostics-llmrag-ingestion-and-semantic-diff).
Each user-visible feature is active only in native mode. Compat mode (`--compat=pandoc-3.13`, or
the program name `pandoc`) keeps the behaviour of Pandoc 3.13.

- Add two modes. `CompatMode` selects compat mode or native mode before
  Weavon reads a defaults file. Each native-only extension has the prefix
  `x_`.
- Add the foundations in the AST and core crates. These are the Myers
  semantic diff, `SourceMap` and `SpanTable` source spans, SARIF 2.1.0
  diagnostics, `CancelToken`, the input format sniffer, and
  `weavon::Pipeline`.
- Add 9 subcommands. These are `weavon build`, `weavon watch`,
  `weavon chunk`, `weavon diff`, `weavon lint`, `weavon fmt`,
  `weavon inspect`, `weavon doctor`, and `weavon completions`.
- Add project configuration. Weavon finds `weavon.yaml` and applies named
  profiles (`--profile`). `--print-config` prints each value and its
  origin. Keys that run programs or write files need `--trust-config`.
- Add parallel batch conversion (`weavon build`, `--output-dir`, `-j`),
  standard input format sniffing, "did you mean?" hints, and
  `--diagnostics=human|json|sarif`.
- Add LLM and RAG ingestion. These are `--main-content`, `--clean`,
  `--base-url`, `-t llm-markdown`, `weavon chunk`, and `--emit-llms-txt`.
- Add DOCX redlines. `weavon diff` writes native `<w:ins>` and `<w:del>`
  tracked changes, CriticMarkup, HTML, Markdown, or JSON.
- Add the `-f obsidian` preset (`x_callouts`, `x_alerts`, `x_embeds`,
  `x_block_refs`, `x_tags`), canonical HTML5 and DOCX callouts, and 5 static
  site writers (`docusaurus-mdx` with `x_mdx_safe`, `mkdocs-md`, `hugo-md`,
  `starlight-md`, `myst-md`).
- Add `x_include` file transclusion. It stays inside the project root and
  stops at cycles and at a size budget.
- Add `x_crossref`. It numbers figures, tables, equations, listings, and
  sections before `--citeproc` runs.
- Add `x_diagrams`. Pure-Rust renderers draw Mermaid flowcharts and sequence
  diagrams, Graphviz DOT, and D2 as SVG, with a content-hash cache.
- Add citation lockfiles. `--resolve-citations=off|lockfile|update` resolves
  `doi:`, `arxiv:`, `pmid:`, and `isbn:` keys through
  `weavon-citations.lock.json`. The `lockfile` mode makes no network request.
- Make DOCX, EPUB, ODT, and PPTX output byte-identical on each run when
  `SOURCE_DATE_EPOCH` is set.
- Add `--preserve-yaml-types`. It keeps the source text of a YAML scalar, so
  `3.10` stays `3.10`.
- Harden the XLSX and PPTX readers in native mode. The XLSX reader resolves
  absolute part paths (from `openpyxl` and `pandas`) and joins rich-text
  runs. The PPTX reader reads the shapes in group shapes.
- Add `weavon watch`. It converts again when a file that the conversion
  reads changes. With `--sandbox`, it watches only the input files and
  `weavon.yaml`. It writes the output through a new temporary file and a
  rename.

### Embedding, sandbox, and limits

These features start Phase 3 of [`docs/VISION.md`](docs/VISION.md).

- Add the `weavon-c` crate, a C ABI (`cdylib` and `staticlib`) with the
  header `include/weavon.h`. The functions are `weavon_convert`,
  `weavon_diff`, `weavon_chunk`, `weavon_lint`, `weavon_result_free`, and a
  version function. Each call runs with `PureHost::sandboxed()` (no files, no
  network, and no processes), with 64 MiB input and output limits, on its own
  thread with an 8 MiB stack. A panic gives `WEAVON_ERR_PANIC`.
  `weavon_result_free` takes a pointer, so a second call does nothing.
- Add Cargo features to the `weavon` crate. The default feature
  `all-formats` turns on `format-markdown`, `format-html`, `format-latex`,
  `format-office`, `format-epub`, `format-xml`, `format-academic`,
  `format-wiki`, `format-markup`, and `citeproc`.
- Share file bytes and parsed bibliographies between the workers of
  `weavon build` (`weavon::cache::BatchCache`). The cache keeps only regular
  files, at most 16 MiB for each file and 512 MiB in total. Each worker has
  its own working directory and environment (`ScopedNativeHost`).
- Add `PolicyHost` to `weavon-core` for embedders. It limits a host to read
  roots, write roots, a URL host allow list, and a process allow list.
- Add a deadline and a cancel hook for Lua filters.
- Add `Limits::max_macro_expansions` for LaTeX macro expansion. The default
  stays 1,000,000. The error code is `E_LATEX_MACRO_LIMIT`.
- Put `x_diagrams` SVGs into the media bag for DOCX, ODT, PPTX, and EPUB
  output. Text writers keep `data:` URI images.

### Embedded PDF engine and native server

These features start Phase 4 of [`docs/VISION.md`](docs/VISION.md).

- Add an embedded PDF 1.7 engine in pure Rust (`--pdf-engine=embedded`,
  native mode only). It writes the PDF directly from the document tree. It
  needs no TeX Live and runs no external program, so it works with
  `--sandbox` and with an empty `PATH`. The crate has
  `#![forbid(unsafe_code)]`. The engine writes `/Outlines` bookmarks,
  internal and external links, tables with repeated header rows, code
  blocks, callouts, footnotes, and page numbers. It uses the standard PDF
  fonts Helvetica and Courier with the WinAnsi encoding, so it embeds no
  font data. With `SOURCE_DATE_EPOCH` set, the PDF bytes are the same on
  each run. Raw LaTeX gives the warning `W_PDF_UNSUPPORTED_RAW_LATEX`.
- Write PDF redlines. `weavon diff old.md new.md -o redline.pdf` draws
  insertions and deletions as colored, underlined, and struck-through text.
- Write PDF in the process from `weavon-server` and `weavon-c`.
  `weavon_convert` with the output format `pdf` uses the embedded engine in
  native mode.
- Add native routes to `weavon server` and `weavon-server`. `GET /healthz`
  gives the health state. `GET /metrics` gives Prometheus counters
  (`weavon_requests_total`, `weavon_conversions_total`,
  `weavon_errors_total`, `weavon_timeouts_total`, and `weavon_in_flight`).
  `POST /v1/convert`, `/v1/diff`, `/v1/chunk`, and `/v1/lint` take the raw
  request body, with no JSON wrapper and no Base64, and give the raw output
  bytes. `/v1/convert?to=pdf` and `/v1/diff` with `"to": "pdf"` write PDF.
  Each error has a JSON body. `weavon server --help` lists these routes.
  `--compat=pandoc-3.13` turns them off.
- Stop server conversions cooperatively. Each conversion job has a
  `CancelToken`. The server cancels the token when the request deadline
  passes or when the server stops. Long loops in the PDF layout, the
  semantic diff, and the chunker check the token.
- `pandoc-server`, `pandoc-server.cgi`, and `--compat=pandoc-3.13` keep the
  routes, the bytes, and the help text of Pandoc 3.13.

### Images, PDF/UA, SVG math, and WebAssembly

These features continue Phase 4 of [`docs/VISION.md`](docs/VISION.md).

- Compress the content streams of the embedded PDF engine with Flate. The
  compressed bytes depend on the input only, so `SOURCE_DATE_EPOCH` output
  stays the same on each run.
- Embed images in the embedded PDF. A JPEG file goes into the PDF without
  change. A PNG file is decoded, and transparent pixels go into a `/SMask`
  soft mask. The `width` and `height` attributes set the size. An image
  that the engine cannot read gives the warning `W_PDF_IMAGE_FALLBACK`, and
  the PDF shows the alt text. Limits on pixels, decoded bytes, image count,
  and decode attempts keep broken or very large images from using too much
  memory.
- Tag each embedded PDF for PDF/UA. The file has a structure tree with
  headings, paragraphs, lists, tables, links, notes, and figures with alt
  text, an XMP metadata stream, and the document language. Page numbers,
  rules, and repeated table headers are artifacts.
- Convert TeX math to SVG during HTML conversion, in native mode. Use
  `--math-svg`, `--html-math-method=mathsvg`, `html-math-method: mathsvg` in
  a defaults file, `math=svg` on the server, or `"math": "svg"` in WASM. The
  HTML needs no MathJax. `--compat=pandoc-3.13` refuses these options.
- Add the WebAssembly crate `weavon-wasm` and its ESM wrapper
  (`crates/weavon-wasm/js/weavon.mjs`, with TypeScript types). It gives
  `convert`, `convertBytes`, `diff`, `chunk`, `lint`, and `sniffFormat`.
  Each call runs in a sandbox with no files, no network, and no processes.
  The core bundle (Markdown and HTML) is about 2.05 MB gzipped. The core
  bundle with the `pdf` feature has the PDF writer and the PDF reader, and
  it is about 2.24 MB gzipped.
- CI checks `weavon-cli` without default features, checks `weavon-wasm` for
  `wasm32-unknown-unknown`, and tests `weavon-wasm` with all formats.

### PDF input and Python and Node bindings

- Read born-digital PDF files with the opt-in Cargo feature `reader-pdf`
  (`weavon_pdf::read_pdf`). The reader parses PDF 1.0 to 1.7, with classic
  cross-reference tables, cross-reference streams, and object streams. A
  tagged PDF gives its blocks from the structure tree. An untagged page
  gives headings, paragraphs, lists, tables, and code blocks from the
  layout.
- Send a page with images and no text to an OCR engine through the
  `PdfPageFallback` hook (`read_pdf_with_fallback`). With no hook, the page
  gives the warning `W_PDF_SCANNED_PAGE_NEEDS_OCR`.
- Limit the work of the PDF reader for hostile input on each surface, also
  when the caller sets no deadline. Budgets for each document limit the
  content tokens, the lexed content bytes, the form XObject runs, the kept
  text, the text runs, the decoded stream bytes, the parse work, the font
  work, and the text of the `/ToUnicode` CMaps. A page or a document above a budget gives the warning
  `W_PDF_PAGE_TRUNCATED`, and the reader keeps the text before the limit.
- PDF input is a native feature. `--compat=pandoc-3.13` gives the error of
  Pandoc 3.13 for `-f pdf`, `-f PDF`, and `-f pdf+smart` on the command
  line, the server, the C ABI, WASM, Python, and Node.
- Add the Python package in `bindings/python`. It calls the C ABI through
  `ctypes`, with no subprocess and no dependency. It gives `convert`,
  `diff`, `chunk`, `lint`, a typed Pandoc AST, and `walk` for filters in
  Python. Each error that it raises is a `WeavonError`.
- Add the Node package in `bindings/node`. It runs the WASM module in the
  process, with no subprocess and no npm dependency. It gives the same
  operations, a typed AST with builders, `walk`, `transform`, and
  TypeScript types. The package contains all the files that it imports.
- CI tests the Python package with the C library, runs the WASM smoke test
  for both bundles, and tests the Node package.

### Performance and binary size

The size and speed work changed no output. The `--compat=pandoc-3.13`
output stays byte-equal to Pandoc 3.13.

- Make the stripped `dist` binary 13,360,368 bytes (12.74 MiB). Before this
  work it was 22,165,024 bytes (21.14 MiB). The `dist` profile compiles for
  size, and the crates on the benchmark paths keep `opt-level = 3`. The
  release workflow builds with this profile and no overrides. `panic = "unwind"`
  stays, so the server and the C ABI still catch panics.
- Compress the embedded syntax definitions, CSL styles, CSL locales, and
  other data in the binary. Weavon decompresses each item on first use.
- Make the readers faster. On a 1 MB input, CommonMark to JSON takes
  36.4 ms (before 53.8 ms), HTML to JSON 32.3 ms (before 52.1 ms), and
  Markdown to HTML 136.2 ms (before 413.0 ms).
- Make the JSON reader, the layout engine, and the HTML and LaTeX writers
  faster. On a 1 MB input, JSON to HTML takes 22.2 ms (before 33.6 ms) and
  JSON to LaTeX 20.6 ms (before 28.8 ms).
- Lower the peak memory. CommonMark to JSON needs 82.1 MiB (before
  101.5 MiB), and Markdown to HTML 131.1 MiB (before 200.5 MiB).
- Make the code highlighter about 3 times faster.
- The CLI reads the input without extra copies and does not free the
  document before the process ends.
- `docs/BENCHMARKS.md` gives the method and all results.

### Compatibility results

- In the conformance harness, 65,891 of 65,937 units are equal (99.93%), with
  0 regressions.
- In the Pandoc 3.13 test suite, 2,228 of 2,231 tests pass. The 3 failures are
  the GPL shell completion scripts.
- In the real-document corpus, 690 of 690 units are equal.
- In the server parity suite, 25 of 25 groups are equal over HTTP and CGI
  (50 of 50 checks).
- In the full server matrix, 67,813 of 67,828 units are equal over HTTP and
  CGI (99.98%). The 15 other units differ on purpose (see `docs/ISSUES.md`
  rows I-JSON-01, I-SERVER-04, and I-CLI-09).

### Known differences

Some formats, options, and default data produce different results from
Pandoc 3.13. The [README](README.md) lists the differences that users can
see. [`docs/ISSUES.md`](docs/ISSUES.md) lists all known differences.

[0.1.0]: https://github.com/weavon/weavon/releases/tag/v0.1.0

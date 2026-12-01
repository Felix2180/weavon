<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/weavon-logo-dark.svg">
    <img src="assets/weavon-logo.svg" width="148" alt="The Weavon panda, a minimalist black and white panda head">
  </picture>
</p>

<h1 align="center">Weavon</h1>

<p align="center"><strong>The Pandoc command line, rebuilt in Rust.</strong><br>6.4 to 22.9 times faster than Pandoc 3.13 on 1 MB documents. One 13.4 MB program. MIT or Apache-2.0.</p>

<p align="center">
  <a href="https://weavon.github.io/weavon/"><strong>Website</strong></a> ·
  <a href="https://weavon.github.io/weavon/playground.html">Playground</a> ·
  <a href="https://weavon.github.io/weavon/benchmarks.html">Benchmarks</a> ·
  <a href="https://weavon.github.io/weavon/dashboard.html">Compatibility</a> ·
  <a href="https://weavon.github.io/weavon/install.html">Install</a> ·
  <a href="https://github.com/weavon/weavon/tree/main/docs">Docs</a>
</p>

<p align="center">
  <a href="https://github.com/weavon/weavon/releases/tag/v0.1.0"><img alt="Release v0.1.0" src="https://img.shields.io/badge/release-v0.1.0-0b8075"></a>
  <a href="https://weavon.github.io/weavon/dashboard.html"><img alt="Pandoc 3.13 parity 99.93%" src="https://img.shields.io/badge/Pandoc%203.13%20parity-99.93%25-0b8075"></a>
  <a href="#licence"><img alt="Licence MIT or Apache-2.0" src="https://img.shields.io/badge/licence-MIT%20or%20Apache--2.0-0f172a"></a>
</p>

Weavon is a document converter. It is compatible with
[Pandoc](https://pandoc.org) 3.13. It reads and writes the same formats, and
it accepts the same options. For most documents, its output is equal to the
output of Pandoc, byte for byte. Weavon is written in Rust. It is free
software under the MIT licence or the Apache License 2.0.

Weavon is not affiliated with the Pandoc project.

## Quick install

macOS and Linux:

```sh
curl -fsSL https://weavon.github.io/weavon/install.sh | sh
```

Drop-in Pandoc. This command also makes `~/.local/bin/pandoc` a link to
Weavon, so that each `pandoc` command runs Weavon in compat mode:

```sh
curl -fsSL https://weavon.github.io/weavon/install.sh | sh -s -- --as-pandoc
```

Windows (PowerShell):

```powershell
irm https://weavon.github.io/weavon/install.ps1 | iex
```

The installers download the prebuilt v0.1.0 program for your system from the
[release page](https://github.com/weavon/weavon/releases) and check its
SHA-256 checksum. Prebuilt programs are available for macOS (arm64 and
x86_64), Linux (x86_64 and arm64), and Windows (x86_64).

With Cargo:

```sh
cargo binstall --git https://github.com/weavon/weavon weavon-cli
# Without cargo-binstall, build from the Git repository:
cargo install --locked --git https://github.com/weavon/weavon weavon-cli
```

From source (Rust 1.99 or later and a C compiler):

```sh
git clone https://github.com/weavon/weavon
cd weavon
cargo build --release -p weavon-cli
```

Shell completions for zsh, bash, fish, and PowerShell:

```sh
weavon completions zsh > "${fpath[1]}/_weavon"
weavon completions bash > ~/.local/share/bash-completion/completions/weavon
weavon completions fish > ~/.config/fish/completions/weavon.fish
weavon completions powershell >> $PROFILE
```

## Quick start

```sh
# Convert Markdown to HTML, as with Pandoc.
weavon -f markdown -t html input.md -o output.html

# Write a PDF with no TeX installation.
weavon paper.md --pdf-engine=embedded -o paper.pdf

# Compare two versions as Word tracked changes.
weavon diff contract-v1.docx contract-v2.docx -o redline.docx
```

Weavon accepts the command line of Pandoc. To use Weavon as `pandoc`, install
it with `--as-pandoc`, or make a link with the name `pandoc`:

```sh
ln -s "$(command -v weavon)" ~/.local/bin/pandoc
```

With the name `pandoc`, the first line of `--version` is `pandoc 3.13`. The
second line names Weavon.

## Status

These results are the measurements for Weavon v0.1.0 (2026-11-30). Each test
compares Weavon with Pandoc 3.13.

| Test | Result | Evidence |
| --- | --- | --- |
| Conformance harness (Weavon test cases with Pandoc results) | 65,891 of 65,937 units equal (99.93%). 46 units differ on purpose, and 0 units regress. | [`spec/baseline.json`](spec/baseline.json) |
| Input formats | 50 of 52 pass, 2 partial, 0 fail | [`spec/capabilities.json`](spec/capabilities.json) |
| Output formats | 75 of 77 pass, 1 partial, 0 fail (`pdf` has no oracle comparison) | [`spec/capabilities.json`](spec/capabilities.json) |
| Extensions | 90 of 90 pass | [`spec/capabilities.json`](spec/capabilities.json) |
| Options | 99 of 109 pass, 9 partial, 0 fail | [`spec/capabilities.json`](spec/capabilities.json) |
| Pandoc 3.13 test suite (run outside this repository) | 2,228 of 2,231 pass. The 3 failures are the shell completion tests, because Pandoc's scripts are GPL text. | [`spec/pandoc-testsuite.json`](spec/pandoc-testsuite.json) |
| Real documents (230 open-licence documents, 3 output formats) | 690 of 690 equal | [`spec/corpus.json`](spec/corpus.json) |
| Server mode over HTTP and CGI (full matrix) | 67,813 of 67,828 units equal (99.98%). 15 units differ on purpose. 25 of 25 parity groups equal over both transports (50 of 50 checks). | [`tools/server/`](tools/server/) |
| Lua 5.4 API names | 468 of 468 equal (100%) | [`PROGRESS.md`](PROGRESS.md) |

"Equal" means equal output, warnings, and exit code.

## Pandoc features

Weavon supports these features of Pandoc 3.13:

- Lua 5.4 filters, custom readers, and custom writers (`--lua-filter`,
  `-f FILE.lua`, `-t FILE.lua`, `pandoc lua`), with LPeg 1.1.0.
- JSON filters (`--filter`).
- Citations (`--citeproc`) with CSL 1.0.2 styles. Weavon includes its own
  default style and locales, so `--citeproc` works without `--csl`.
- PDF output through the 15 engines of `--pdf-engine`. Native mode adds a
  built-in engine (`--pdf-engine=embedded`) that needs no TeX installation.
- Syntax highlighting for 137 languages.
- A server mode that is compatible with `pandoc-server`. Start it with
  `weavon server`, or run the program as `pandoc-server` or
  `pandoc-server.cgi`.

## Beyond Pandoc (native mode)

Weavon has two modes.

- **Compat mode.** Run the program as `pandoc` (through the link above) or
  give `--compat=pandoc-3.13`. Weavon then behaves as Pandoc 3.13. The
  native features of this section are off. Compat mode reads no
  configuration file and makes no network request that Pandoc does not.
- **Native mode.** Run the program as `weavon`. Weavon accepts the same
  command line and adds the workflows below.

Each native-only extension has the prefix `x_`. Pandoc has no extension
with this prefix. [ADR 34](docs/ADR.md#adr-34-developer-wishlist-native-extensions-spanned-diagnostics-llmrag-ingestion-and-semantic-diff)
gives the design.

- **Zero-glue command line.** Weavon finds `weavon.yaml` in the input folder
  or in a parent folder. Named profiles select a target (`--profile NAME`).
  `--print-config` prints each effective value and its origin. Keys that run
  programs or write files apply only from a trusted file (`--trust-config`).
  The `x_include` extension includes other files. It stays inside the project
  root and stops at cycles and at a size budget. `weavon build` and
  `--output-dir` convert many files in parallel (`-j N`), and the workers
  share file bytes and parsed bibliographies. `weavon watch` converts again
  when a file that the conversion reads changes. With `--sandbox`, it watches
  only the input files and `weavon.yaml`. Standard input with
  no `-f` gets its format from its content. An unknown option, format, or
  extension gets a "did you mean?" hint. `--diagnostics=human|json|sarif`
  selects the diagnostic output (SARIF 2.1.0).
- **LLM and RAG ingestion.** `--main-content` keeps only the main article
  of an HTML page. `--clean` removes raw HTML, attributes, and wrappers.
  `--base-url` resolves relative links. `-t llm-markdown` applies these
  settings. `weavon chunk` writes JSON Lines chunks with heading
  breadcrumbs and token estimates for retrieval-augmented generation (RAG).
  `--emit-llms-txt` writes `llms.txt` and `llms-full.txt` for a batch.
- **Semantic diff and Word redlines.** `weavon diff OLD NEW` compares two
  documents block by block and word by word. It writes Word tracked changes
  (native `<w:ins>` and `<w:del>` in DOCX), CriticMarkup, HTML with `<ins>`
  and `<del>`, Markdown, or JSON.
- **Obsidian and static site dialects.** `-f obsidian` enables `x_callouts`,
  `x_alerts`, `x_embeds`, `x_block_refs`, and `x_tags`. Callouts become
  canonical HTML5 and DOCX callouts. Five writers produce static site
  Markdown. They are `docusaurus-mdx` (with `x_mdx_safe`), `mkdocs-md`, `hugo-md`,
  `starlight-md`, and `myst-md`.
- **Authoring and CI quality.** `x_crossref` numbers figures, tables, equations,
  listings, and sections before `--citeproc` runs. `x_diagrams` draws Mermaid flowcharts
  and sequence diagrams, Graphviz DOT, and D2 as SVG in pure Rust, with no
  browser and no Graphviz program. `--resolve-citations=lockfile` resolves
  `doi:`, `arxiv:`, `pmid:`, and `isbn:` keys from
  `weavon-citations.lock.json` with no network request. `weavon lint` checks
  10 accessibility and DocOps rules in each input format and writes SARIF
  2.1.0. `weavon fmt` formats Markdown and refuses output whose document
  tree differs from the input. `weavon inspect` prints the format, the
  extensions, and the tree. `weavon doctor` checks the environment.
  `--preserve-yaml-types` keeps `3.10` as `3.10`. With `SOURCE_DATE_EPOCH`
  set, DOCX, EPUB, ODT, and PPTX output is byte-identical on each run.
- **Embedded PDF engine.** `--pdf-engine=embedded` writes PDF 1.7 directly
  from the document tree, in pure Rust with no `unsafe` code. It needs no
  TeX Live and runs no external program, so it works with `--sandbox` and
  with an empty `PATH`. The PDF has bookmarks (`/Outlines`), links, tables,
  code blocks, callouts, and footnotes. With `SOURCE_DATE_EPOCH` set, the
  PDF bytes are the same on each run. The engine embeds JPEG and PNG
  images, and it tags each PDF for PDF/UA with alt text for figures. It
  uses the standard PDF fonts, so it writes Latin text only (the WinAnsi
  character set).
  Raw LaTeX gives a warning (`W_PDF_UNSUPPORTED_RAW_LATEX`). For other text
  and for raw LaTeX, use an external engine such as `--pdf-engine=lualatex`.
- **Native server.** `weavon server` and `weavon-server` add native routes on
  the same address and port. `GET /healthz` gives the health state, and
  `GET /metrics` gives Prometheus counters. `POST /v1/convert`, `/v1/diff`,
  `/v1/chunk`, and `/v1/lint` take the raw input bytes, with no JSON
  wrapper and no Base64, and give the raw output bytes. With `to=pdf`, the
  server writes PDF in the process. A request deadline or a server stop
  cancels the conversion job. `--compat=pandoc-3.13` turns off the native
  routes, and `pandoc-server` always behaves as Pandoc 3.13.
- **Embedding.** The `weavon-c` crate gives a C ABI (`include/weavon.h`) for
  conversion (PDF too, with the embedded engine), diff, chunks, and lint. Each call runs in a sandbox with no
  files, no network, and no processes, and with input and output limits of
  64 MiB. The `weavon` library has one Cargo feature for each group of
  formats (for example `format-markdown`), so an embedder can build only the
  formats that it needs. `PolicyHost` limits the files, URL hosts, and
  programs that a conversion can use.
- **SVG math.** `--math-svg` converts TeX math to SVG during HTML
  conversion, so the page needs no MathJax. The server takes `math=svg`.
- **WebAssembly.** The `weavon-wasm` crate builds a browser module with an
  ESM wrapper (`crates/weavon-wasm/js/weavon.mjs`). It converts, diffs,
  chunks, and checks documents in a sandbox. The core bundle (Markdown and
  HTML) is about 2.05 MB gzipped. With the `pdf` feature, it is about
  2.24 MB gzipped, and it writes and reads PDF in the browser.
- **PDF input.** The opt-in Cargo feature `reader-pdf` reads born-digital
  PDF in native mode. A tagged PDF gives its blocks from the structure
  tree. An untagged page gives headings, paragraphs, lists, and tables
  from the layout. The reader does no OCR. A page with images and no text
  goes to a `PdfPageFallback` hook, or gives the warning
  `W_PDF_SCANNED_PAGE_NEEDS_OCR`.
- **Python and Node.** `bindings/python` calls the C ABI through `ctypes`.
  `bindings/node` runs the WASM module. Both run in the process with no
  subprocess. Both give a typed Pandoc AST and a `walk` function for
  filters in the host language. The Node package has TypeScript types.

These commands show the native workflows.

```sh
# Convert a folder in parallel with the "web" profile of weavon.yaml.
weavon build docs/ --output-dir site/ -j 8 --profile web

# Convert again each time that the input or a file that it reads changes.
weavon watch notes.md -o notes.html

# Turn a web page into clean Markdown, then into chunks for a vector store.
weavon page.html --main-content -t llm-markdown -o page.md
weavon chunk page.md --max-tokens 512 -o chunks.jsonl

# Write a Word document with tracked changes between two versions.
weavon diff contract-v1.docx contract-v2.docx --author "Legal" -o redline.docx

# Write a PDF with no TeX installation, and a PDF redline.
weavon paper.md --pdf-engine=embedded -o paper.pdf
weavon diff old.md new.md -o redline.pdf

# Serve the native routes, then convert raw bytes to PDF over HTTP.
weavon server --port 3030
curl --data-binary @paper.md "http://localhost:3030/v1/convert?to=pdf" -o paper.pdf

# Draw diagrams, number cross-references, and resolve citations offline.
weavon -f markdown+x_diagrams+x_crossref paper.md --citeproc \
  --resolve-citations=lockfile -o paper.html

# Check documents in CI and format Markdown in place.
weavon lint docs/*.md --diagnostics=sarif > lint.sarif
weavon fmt --check docs/*.md
```

## Differences from Pandoc

Some data files of Pandoc have a licence that does not permit their
distribution with Weavon. Some features are not complete. This table gives
each difference that a user can see. [`docs/ISSUES.md`](docs/ISSUES.md) gives
all known differences.

| Area | Difference | What to do |
| --- | --- | --- |
| Default citation style | The built-in style and locales are Weavon's own work. Some citations can differ from Pandoc's `default.csl`. | Use `--csl` with the style that you need. |
| DOCX, ODT, FODT, and PPTX styles | Weavon writes its own default styles, because the reference documents of Pandoc are GPL. The output bytes differ. | Use `--reference-doc` with your reference document. |
| EPUB stylesheet | Weavon uses its own default stylesheet. | Use `--css`. |
| Translated labels | Weavon has its own labels (for example "Abstract") for 107 language tags. Some labels differ from Pandoc. | Put translation files in `DATADIR/translations/`. |
| Syntax highlighting | Weavon has built-in definitions for 137 languages. Pandoc lists 194 language names. Code in a language without a definition is plain text. | Use `--syntax-definition FILE.xml` with a KDE definition. |
| `--print-default-data-file` | Templates and some built-in data are available. Pandoc translation files are not. | Get other files from the Pandoc distribution. |
| Shell completion | Weavon makes its own completion scripts. | None. |
| Limits | Weavon stops with an error at limits for nesting depth, input size, table size, and archive size. Pandoc can use all memory or run without end on such input. | None for normal documents. |
| Error messages | Weavon does not print the Haskell call stack lines of Pandoc. Some JSON and YAML error texts differ. | None. |

## Safety

- Weavon treats each input as untrusted. Readers stop at limits. They do not
  stop the program with a panic.
- The Rust code forbids `unsafe` code. One crate, `weavon-lua`, permits two
  audited calls to the Lua C interface. The unchanged C sources of Lua 5.4.8
  and LPeg 1.1.0 are compiled into the program. The C ABI crate, `weavon-c`,
  permits audited `unsafe` code only where it reads and writes C pointers.
- `--sandbox` restricts file and network access, as in Pandoc.
- The HTML writer is not a sanitizer. Raw HTML in the input goes to the
  output, as in Pandoc.

[`SECURITY.md`](SECURITY.md) tells you how to report a vulnerability.

## Clean-room implementation

Weavon contains no Pandoc source code and no Pandoc test files. The project
rules forbid reading the Haskell source of Pandoc. The behaviour comes from
the Pandoc manual, documented interfaces, and the output of Pandoc 3.13 as a
black box. Pandoc runs only in the test tools. The `weavon` program never
calls it.

Some libraries that Pandoc uses have permissive licences. Weavon ports parts
of them, for example `pandoc-types`, `doclayout`, `doctemplates`,
`commonmark-hs`, `citeproc`, `skylighting-core`, and `tagsoup`.
[`THIRD_PARTY_NOTICES.md`](THIRD_PARTY_NOTICES.md) lists each item and its
licence.

## Performance

The table compares Weavon v0.1.0 with Pandoc 3.13 on an Apple M1 MacBook Pro
(16 GiB, macOS 27.0.1, 2026-12-01). Each time is the median wall time of 15
runs of the command-line program on an input of 1 MB, so it includes the
process start. The outputs are byte-equal to Pandoc 3.13.

| Measurement | Weavon | Pandoc 3.13 | Speedup | Weavon peak RSS | Pandoc peak RSS |
| --- | ---: | ---: | ---: | ---: | ---: |
| Binary size | 13.4 MB (12.74 MiB) | 186.3 MiB | | | |
| Startup (`--version`) | 4.4 ms | 34.7 ms | 7.9x | 3.7 MiB | 36.6 MiB |
| CommonMark to JSON | 36.4 ms | 597.5 ms | 16.4x | 82.1 MiB | 229.3 MiB |
| HTML to JSON | 32.3 ms | 739.8 ms | 22.9x | 58.4 MiB | 383.2 MiB |
| JSON to HTML | 22.2 ms | 242.6 ms | 10.9x | 30.4 MiB | 155.0 MiB |
| JSON to LaTeX | 20.6 ms | 225.8 ms | 11.0x | 28.7 MiB | 153.7 MiB |
| Markdown to HTML | 136.2 ms | 2,235.4 ms | 16.4x | 131.1 MiB | 263.2 MiB |
| LaTeX to JSON | 88.6 ms | 566.4 ms | 6.4x | 102.8 MiB | 152.5 MiB |
| DOCX (108,533 bytes) to JSON | 224.2 ms | 1,752.6 ms | 7.8x | 231.9 MiB | 463.3 MiB |

On the corpus of 230 real documents (690 conversions in sequence), Weavon
needs 5.82 s of CPU time and Pandoc 3.13 needs 73.73 s. The median peak
memory of one conversion is 7.2 MiB for Weavon and 109.3 MiB for Pandoc.
[`docs/BENCHMARKS.md`](docs/BENCHMARKS.md) gives all benchmarks, the
confidence intervals, the commands, and the raw data.

## Build and test

```sh
cargo build --release -p weavon-cli
scripts/gate.sh
```

[`docs/CONTRIBUTING.md`](docs/CONTRIBUTING.md) gives the rules and the test
tools. [`docs/README.md`](docs/README.md) is the index of the documentation
and the repository. [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md) describes
the 47 crates.

## Licence

Weavon is available under the [MIT licence](LICENSE-MIT) or the
[Apache License 2.0](LICENSE-APACHE), at your option. Third-party material
keeps its own licence. See [`THIRD_PARTY_NOTICES.md`](THIRD_PARTY_NOTICES.md).

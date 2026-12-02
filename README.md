<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/weavon-logo-dark.svg">
    <img src="assets/weavon-logo.svg" width="148" alt="The Weavon panda, a minimalist black and white panda head">
  </picture>
</p>

<h1 align="center">Weavon</h1>

<p align="center"><strong>The Pandoc command line, rebuilt in Rust.</strong><br>16.8 to 46.1 times faster than Pandoc 3.13 on 1 MB documents. One 9.38 MB stripped binary (9.43 MB shipped). MIT or Apache-2.0.</p>

<p align="center">
  <a href="https://weavon.github.io/weavon/"><strong>Website</strong></a> ·
  <a href="https://weavon.github.io/weavon/playground.html">Playground</a> ·
  <a href="https://weavon.github.io/weavon/benchmarks.html">Benchmarks</a> ·
  <a href="https://weavon.github.io/weavon/dashboard.html">Compatibility</a> ·
  <a href="https://weavon.github.io/weavon/install.html">Install</a> ·
  <a href="docs/INTEGRATIONS.md">Integrations</a> ·
  <a href="https://github.com/weavon/weavon/tree/main/docs">Docs</a>
</p>

<p align="center">
  <a href="https://github.com/weavon/weavon/releases/tag/v0.1.0"><img alt="Release v0.1.0" src="https://img.shields.io/badge/release-v0.1.0-0b8075"></a>
  <a href="https://weavon.github.io/weavon/dashboard.html"><img alt="Pandoc 3.13 parity 99.93%" src="https://img.shields.io/badge/Pandoc%203.13%20parity-99.93%25-0b8075"></a>
  <a href="#licence"><img alt="Licence MIT or Apache-2.0" src="https://img.shields.io/badge/licence-MIT%20or%20Apache--2.0-0f172a"></a>
</p>

Weavon is a document converter that reads and writes the same formats as
[Pandoc](https://pandoc.org) 3.13 and accepts the same options. For most
documents, its output is equal to the output of Pandoc, byte for byte, so you
can put it in place of Pandoc and keep your scripts and filters. Weavon is
written in Rust and is free software under the MIT licence or the Apache
License 2.0.

Weavon is not affiliated with the Pandoc project.

## Quick install

On macOS and Linux, one line installs the `weavon` program into
`~/.local/bin`.

```sh
curl -fsSL https://weavon.github.io/weavon/install.sh | sh
```

Add `--as-pandoc` to use Weavon as Pandoc right away. The installer then also
makes `~/.local/bin/pandoc` a link to Weavon, so each `pandoc` command runs
Weavon in Pandoc 3.13 mode.

```sh
curl -fsSL https://weavon.github.io/weavon/install.sh | sh -s -- --as-pandoc
```

On Windows, run the installer in PowerShell with the first line. Use the
second line in its place to also add a `pandoc` command.

```powershell
irm https://weavon.github.io/weavon/install.ps1 | iex
& ([scriptblock]::Create((irm https://weavon.github.io/weavon/install.ps1))) -AsPandoc
```

The installers download the prebuilt program of the latest release from the
[release page](https://github.com/weavon/weavon/releases) and check its
SHA-256 checksum before they install it. Prebuilt programs are available for
macOS (arm64 and x86_64), Linux (x86_64 and arm64) and Windows (x86_64).

Homebrew installs from the Weavon tap on macOS and Linux, together with the
shell completions for bash, zsh and fish.

```sh
brew install weavon/tap/weavon
```

Scoop installs from the Weavon bucket on Windows.

```powershell
scoop bucket add weavon https://github.com/weavon/scoop-bucket
scoop install weavon/weavon
```

Cargo users can download the same release archive with `cargo binstall`, or
build the program from the Git repository with `cargo install`.

```sh
cargo binstall --git https://github.com/weavon/weavon weavon-cli
cargo install --locked --git https://github.com/weavon/weavon weavon-cli
```

In GitHub Actions, one step installs Weavon on Linux, macOS and Windows
runners. With `as-pandoc: true`, your existing Pandoc, Quarto and Make steps
use Weavon with no other change.

```yaml
- uses: weavon/weavon@v0.1.0
  with:
    as-pandoc: true
```

The container image `ghcr.io/weavon/weavon` has no shell and no TeX, and it
still writes PDF with the built-in engine.

```sh
docker run --rm --user "$(id -u):$(id -g)" -v "$PWD:/data" ghcr.io/weavon/weavon notes.md -o notes.html
```

### Use Weavon as `pandoc`

After a Homebrew, Scoop or Cargo install, or after you unpack a release
archive, one command turns on drop-in mode.

```sh
weavon setup --as-pandoc
```

The command makes a `pandoc` link to `weavon` in the folder of the `weavon`
program. When that folder is not writable, it makes the link in
`~/.local/bin` instead (on Windows, in the folder that `install.ps1` uses),
and `--dir PATH` picks another folder. An unrelated
`pandoc` program stays in place unless you add `--force`.
`weavon setup --unlink` removes the link, but only when the link points to
Weavon. Plain `weavon setup` prints the drop-in status and the commands for
drop-in mode and shell completions.

<details>
<summary>Build from source and install shell completions</summary>

A source build needs Rust 1.99 or later and a C compiler.

```sh
git clone https://github.com/weavon/weavon
cd weavon
cargo build --release -p weavon-cli
```

Weavon writes completion scripts for zsh, bash, fish and PowerShell.

```sh
weavon completions zsh > "${fpath[1]}/_weavon"
weavon completions bash > ~/.local/share/bash-completion/completions/weavon
weavon completions fish > ~/.config/fish/completions/weavon.fish
weavon completions powershell >> $PROFILE
```

</details>

## Quick start

Weavon takes the same arguments as Pandoc, so the commands you already know
work as they are.

```sh
# Convert Markdown to HTML.
weavon notes.md -o notes.html

# Write a PDF with no TeX installation.
weavon notes.md -o notes.pdf --pdf-engine=embedded

# Write a starter weavon.yaml with the profiles web, pdf and llm.
weavon init

# Convert a whole folder in parallel with the web profile.
weavon build docs/ --output-dir site/ --profile web

# Compare two versions as Word tracked changes.
weavon diff contract-v1.docx contract-v2.docx -o redline.docx
```

`weavon init` does not overwrite an existing `weavon.yaml` unless you add
`--force`, and `--dir PATH` writes the file into another folder.
`weavon build` needs an output folder in `--output-dir DIR`, and the output
folder mirrors the input tree.

## Drop-in Pandoc

Start Weavon with the name `pandoc` and it runs in compat mode, which behaves
as Pandoc 3.13. The first line of `pandoc --version` is then `pandoc 3.13`,
and the second line names Weavon. Compat mode reads no configuration file and
makes no network request that Pandoc does not make. Under any other name, the
option `--compat=pandoc-3.13` turns on the same mode.

We check this claim against Pandoc 3.13 itself. These results are the
measurements for Weavon v0.1.0 (2026-11-30), and each test compares Weavon
with Pandoc 3.13.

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

A unit is equal when its output, its warnings and its exit code are equal to
those of Pandoc. The section [Differences from Pandoc](#differences-from-pandoc)
lists each difference that a user can see.

## Performance

The table compares the stripped `dist` build of Weavon v0.1.0 with Pandoc 3.13
on a quiet Apple M1 MacBook Pro (16 GiB memory, macOS 27.0.1, 2026-12-02, load
average 3.15 to 2.25). Each time is the minimum wall time across 21 interleaved
`posix_spawn` runs (3 runs for Pandoc 3.13), so it includes process startup.
Peak RSS comes from `/usr/bin/time -l`. Every conversion output is byte-equal
to Pandoc 3.13.

| Measurement | Weavon (`dist`) | Pandoc 3.13 | Speedup | Weavon peak RSS | Pandoc peak RSS |
| --- | ---: | ---: | ---: | ---: | ---: |
| Stripped ARM64 binary size | 9.38 MB (8.94 MiB, 9.43 MB shipped before strip) | 195.35 MB (186.30 MiB) | 20.8x smaller | | |
| Startup (`--version`) | 2.65 ms | 29.94 ms | 11.3x | 2.5 MiB | 36.7 MiB |
| CommonMark to JSON (1 MB) | 23.88 ms | 718.29 ms | 30.1x | 36.9 MiB | 229.3 MiB |
| HTML to JSON (1 MB) | 18.16 ms | 721.39 ms | 39.7x | 21.3 MiB | 373.2 MiB |
| JSON to JSON (1 MB) | 6.01 ms | 122.21 ms | 20.3x | 10.1 MiB | 141.4 MiB |
| JSON to HTML (1 MB) | 10.06 ms | 232.91 ms | 23.2x | 10.8 MiB | 155.0 MiB |
| JSON to HTML, no highlighting (1 MB) | 7.88 ms | 188.37 ms | 23.9x | 10.0 MiB | 149.3 MiB |
| JSON to LaTeX (1 MB) | 12.54 ms | 211.19 ms | 16.8x | 10.8 MiB | 153.7 MiB |
| JSON to LaTeX, no highlighting (1 MB) | 10.39 ms | 190.91 ms | 18.4x | 10.2 MiB | 151.9 MiB |
| Markdown to HTML (1 MB) | 53.60 ms | 2,264.41 ms | 42.2x | 29.2 MiB | 262.2 MiB |
| Markdown to HTML, no highlighting (1 MB) | 44.72 ms | 2,063.54 ms | 46.1x | 28.2 MiB | 249.5 MiB |
| LaTeX to JSON (1 MB) | 22.02 ms | 559.54 ms | 25.4x | 36.4 MiB | 152.5 MiB |
| DOCX (106 KB) to JSON | 51.27 ms | 1,747.23 ms | 34.1x | 32.9 MiB | 463.2 MiB |

In the same quiet 11-case head-to-head session against Carta 0.0.16 (staged
with its required 4.85 MB `syntax/` directory) and ferrodoc 1.0.1, Weavon won
every conversion benchmark in speed, peak RSS, instructions retired, and exact
Pandoc 3.13 byte parity.

| Tool | Byte-equal to Pandoc 3.13 | Conversion speed vs Weavon | Peak RSS vs Weavon | Stripped ARM64 size | Cold start (`--version`) |
| --- | --- | --- | --- | --- | --- |
| Weavon 0.1.0 (`dist`) | 11 of 11 | Fastest on 11 of 11 | Lowest on 11 of 11 | 9.38 MB self-contained | 2.65 ms, 2.5 MiB |
| Carta 0.0.16 | 4 of 11 default (6 of 11 with `--mathml`) | 1.13x to 1.77x slower (1.22x to 1.67x with `--mathml`) | 1.04x to 3.66x higher | 11.52 MB binary (16.37 MB with `syntax/`) | 2.74 ms, 3.4 MiB |
| ferrodoc 1.0.1 | 3 of 11 (no LaTeX reader) | 1.20x to 3.82x slower on 10 supported cases | 1.04x to 3.00x higher on 10 supported cases | 4.92 MB (omits LaTeX reader, Lua, citeproc, PDF, Office, server) | 2.20 ms, 2.3 MiB |
| Pandoc 3.13 | Reference | 16.8x to 46.1x slower | 4.2x to 17.5x higher | 195.35 MB | 29.94 ms, 36.7 MiB |

On the corpus of 230 real documents (690 conversions in sequence), Weavon
needs 5.82 s of CPU time and Pandoc 3.13 needs 73.73 s. The median peak
memory of one conversion is 7.2 MiB for Weavon and 109.3 MiB for Pandoc.

The `dist` CLI and the published `ghcr.io/weavon/weavon` container image build
with `panic = "abort"` (exit code 62 on internal error, saving about 2.2 MB,
giving a 9.38 MB stripped ARM64 binary and 9.43 MB shipped before `strip`, so
run long-lived servers with `--restart` or behind a supervisor). The `dist-lib`
profile keeps `panic = "unwind"` for the C ABI (`weavon-c`), Python bindings,
and source-built Docker images (`docker build --build-arg WEAVON_SOURCE=source .`)
for in-process `catch_unwind` HTTP 500 recovery. The Node bindings
(`bindings/node`) run the `dist` WebAssembly module, where a panic traps inside
the WebAssembly instance while the Node process continues, and the Vite plugin
resets automatically. For production `weavon server` deployments, see
[`docs/SERVER.md`](docs/SERVER.md).
[`docs/BENCHMARKS.md`](docs/BENCHMARKS.md) gives the full tables, medians,
instruction counts, commands, and raw data.

## Plugins and integrations

Weavon fits into the editors, build tools and pipelines you already use. Most
of them need no change at all, because Weavon answers to the name `pandoc`.
The [integrations guide](docs/INTEGRATIONS.md) gives the full setup for each
one.

- **VS Code.** The extension in [`plugins/vscode`](plugins/vscode/README.md)
  converts the open document, exports a PDF with no TeX, shows lint findings
  in the Problems panel, formats Markdown and writes a redline against an
  older file.
- **Neovim.** The plugin in [`plugins/weavon.nvim`](plugins/weavon.nvim/README.md)
  loads with lazy.nvim. It adds `:WeavonConvert`, `:WeavonPdf`,
  `:WeavonLint`, `:WeavonFmt` and `:WeavonDiff`, and it shows lint findings
  as native diagnostics.
- **pre-commit.** The hooks `weavon-lint`, `weavon-fmt` and
  `weavon-fmt-write` run the `weavon` program on your PATH, so pre-commit
  installs no Python or Node environment for them.
- **Python and pypandoc.** Install with `pip install weavon` (prebuilt wheels
  bundle `libweavon_c` for macOS, Linux, and Windows). Change one import line to
  `from weavon import compat as pypandoc` and the calls stay the same. The
  package in [`bindings/python`](bindings/python/README.md) calls the C ABI
  through `ctypes`, so the conversion runs in the Python process with no
  `pandoc` program and no subprocess.
- **Vite, Rollup and Node.js.** Install with `npm install weavon` on Node.js 22
  or later. The `weavon/vite` plugin turns each Markdown
  or HTML file that you import into an ES module with the HTML, the front
  matter and the source text. The package in
  [`bindings/node`](bindings/node/README.md) bundles the WebAssembly module in
  the process with no npm dependency and no subprocess, and it has TypeScript
  types.
- **WebAssembly.** The `weavon-wasm` crate builds a browser module with an
  ESM wrapper (`crates/weavon-wasm/js/weavon.mjs`). It converts, diffs,
  chunks and checks documents in a sandbox. With the `dist` profile, the core
  bundle for Markdown and HTML is 1.86 MiB (1,952,445 bytes) gzipped
  (4.21 MiB raw) and converts 100 KB Markdown to HTML in 9.62 ms and 100 KB
  CommonMark to HTML in 6.48 ms in Node.js. Adding `--features pdf` writes
  and reads PDF in the browser at 2.04 MiB (2,133,909 bytes) gzipped
  (4.67 MiB raw).
- **Quarto, R Markdown and Make.** These tools run a program named `pandoc`.
  Make finds the drop-in link on the PATH, and Quarto and R Markdown find it
  through an environment variable that the integrations guide names.

The Python and Node.js packages both give a typed Pandoc AST and a `walk`
function, so you can write filters in the host language.

## Pandoc features

Weavon supports these features of Pandoc 3.13.

- Lua 5.4 filters, custom readers and custom writers (`--lua-filter`,
  `-f FILE.lua`, `-t FILE.lua`, `pandoc lua`), with LPeg 1.1.0.
- JSON filters (`--filter`).
- Citations (`--citeproc`) with CSL 1.0.2 styles. Weavon includes its own
  default style and locales, so `--citeproc` works without `--csl`.
- PDF output through the 15 engines of `--pdf-engine`. Native mode adds a
  built-in engine (`--pdf-engine=embedded`) that needs no TeX installation.
- Syntax highlighting for all 194 Pandoc 3.13 built-in languages, using 62
  KDE language definitions (plus the shared Alerts helper) and 132 clean-room
  Rust definitions embedded in `clean-syntaxes.zlib`, with 0 differences
  across 13,986 replay cases.
- A server mode that is compatible with `pandoc-server`. Start it with
  `weavon server`, or run the program as `pandoc-server` or
  `pandoc-server.cgi`.

## Beyond Pandoc

Weavon has two modes. Compat mode is the drop-in Pandoc 3.13 that the section
above describes, and the native features of this section are off in it.
Native mode starts when you run the program as `weavon`. It accepts the same
command line and adds the workflows below.

Each native-only extension has the prefix `x_`, and Pandoc has no extension
with this prefix. [ADR 34](docs/ADR.md#adr-34-developer-wishlist-native-extensions-spanned-diagnostics-llmrag-ingestion-and-semantic-diff)
gives the design.

- **Zero-glue command line.** Weavon finds `weavon.yaml` in the input folder
  or in a parent folder, and named profiles select a target
  (`--profile NAME`). `--print-config` prints each effective value and its
  origin. Keys that run programs or write files apply only from a trusted
  file (`--trust-config`). The `x_include` extension includes other files,
  and it stays inside the project root and stops at cycles and at a size
  budget. `weavon build` and `--output-dir` convert many files in parallel
  (`-j N`), and the workers share file bytes and parsed bibliographies.
  `weavon watch` converts again when a file that the conversion reads
  changes. With `--sandbox`, it watches only the input files and
  `weavon.yaml`. Standard input with no `-f` gets its format from its
  content. An unknown option, format or extension gets a "did you mean?"
  hint, and `--diagnostics=human|json|sarif` selects the diagnostic output
  (SARIF 2.1.0).
- **LLM and RAG ingestion.** `--main-content` keeps only the main article of
  an HTML page, `--clean` removes raw HTML, attributes and wrappers, and
  `--base-url` resolves relative links. `-t llm-markdown` applies these
  settings in one step. `weavon chunk` writes JSON Lines chunks with heading
  breadcrumbs and token estimates for retrieval-augmented generation (RAG).
  `--emit-llms-txt` writes `llms.txt` and `llms-full.txt` for a batch.
- **Semantic diff and Word redlines.** `weavon diff OLD NEW` compares two
  documents block by block and word by word. It writes Word tracked changes
  (native `<w:ins>` and `<w:del>` in DOCX), CriticMarkup, HTML with `<ins>`
  and `<del>`, Markdown or JSON.
- **Obsidian and static site dialects.** `-f obsidian` turns on
  `x_callouts`, `x_alerts`, `x_embeds`, `x_block_refs` and `x_tags`, and
  callouts become canonical HTML5 and DOCX callouts. Five writers produce
  static site Markdown. They are `docusaurus-mdx` (with `x_mdx_safe`),
  `mkdocs-md`, `hugo-md`, `starlight-md` and `myst-md`.
- **Authoring and CI quality.** `x_crossref` numbers figures, tables,
  equations, listings and sections before `--citeproc` runs. `x_diagrams`
  draws Mermaid flowcharts and sequence diagrams, Graphviz DOT and D2 as SVG
  in pure Rust, with no browser and no Graphviz program.
  `--resolve-citations=lockfile` resolves `doi:`, `arxiv:`, `pmid:` and
  `isbn:` keys from `weavon-citations.lock.json` with no network request.
  `weavon lint` checks 10 accessibility and DocOps rules in each input format
  and writes SARIF 2.1.0. `weavon fmt` formats Markdown and refuses output
  whose document tree differs from the input. `weavon inspect` prints the
  format, the extensions and the tree, and `weavon doctor` checks the
  environment. `--preserve-yaml-types` keeps `3.10` as `3.10`. With
  `SOURCE_DATE_EPOCH` set, DOCX, EPUB, ODT and PPTX output is byte-identical
  on each run.
- **Embedded PDF engine.** `--pdf-engine=embedded` writes PDF 1.7 directly
  from the document tree, in pure Rust with no `unsafe` code. It needs no
  TeX Live and runs no external program, so it works with `--sandbox` and
  with an empty `PATH`. The PDF has bookmarks (`/Outlines`), links, tables,
  code blocks, callouts and footnotes, and with `SOURCE_DATE_EPOCH` set, the
  PDF bytes are the same on each run. The engine embeds JPEG and PNG images,
  and it tags each PDF for `PDF/UA` with alt text for figures. It uses the
  standard PDF fonts, so it writes Latin text only (the WinAnsi character
  set). Raw LaTeX gives the warning `W_PDF_UNSUPPORTED_RAW_LATEX`. For other
  text and for raw LaTeX, use an external engine such as
  `--pdf-engine=lualatex`.
- **Native server.** `weavon server` and `weavon-server` add native routes on
  the same address and port. `GET /healthz` gives the health state, and
  `GET /metrics` gives Prometheus counters. `POST /v1/convert`, `/v1/diff`,
  `/v1/chunk` and `/v1/lint` take the raw input bytes and give the raw output
  bytes, with no JSON wrapper and no Base64. With `to=pdf`, the server writes
  PDF in the process. A request deadline or a server stop cancels the
  conversion job. `--compat=pandoc-3.13` turns off the native routes, and
  `pandoc-server` always behaves as Pandoc 3.13. See
  [`docs/SERVER.md`](docs/SERVER.md) for routes, limits, and production build
  profiles.
- **Embedding.** The `weavon-c` crate gives a C ABI (`include/weavon.h`) for
  conversion, diff, chunks and lint, and conversion includes PDF through the
  embedded engine. Each call runs in a sandbox with no files, no network and
  no processes, and with input and output limits of 64 MiB. The `weavon`
  library has one Cargo feature for each group of formats (for example
  `format-markdown`), so an embedder can build only the formats that it
  needs. `PolicyHost` limits the files, URL hosts and programs that a
  conversion can use.
- **SVG math.** `--math-svg` converts TeX math to SVG during HTML
  conversion, so the page needs no MathJax. The server takes `math=svg`.
- **PDF input.** The opt-in Cargo feature `reader-pdf` reads born-digital PDF
  in native mode. A tagged PDF gives its blocks from the structure tree, and
  an untagged page gives headings, paragraphs, lists and tables from the
  layout. The reader does no OCR (optical character recognition). A page
  with images and no text goes to a `PdfPageFallback` hook, or gives the
  warning `W_PDF_SCANNED_PAGE_NEEDS_OCR`.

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
distribution with Weavon, and some features are not complete yet. The table
gives each difference that a user can see, and
[`docs/ISSUES.md`](docs/ISSUES.md) gives all known differences.

| Area | Difference | What to do |
| --- | --- | --- |
| Default citation style | The built-in style and locales are Weavon's own work. Some citations can differ from Pandoc's `default.csl`. | Use `--csl` with the style that you need. |
| DOCX, ODT, FODT, and PPTX styles | Weavon writes its own default styles, because the reference documents of Pandoc are GPL. The output bytes differ. | Use `--reference-doc` with your reference document. |
| EPUB stylesheet | Weavon uses its own default stylesheet. | Use `--css`. |
| Translated labels | Weavon has its own labels (for example "Abstract") for 107 language tags. Some labels differ from Pandoc. | Put translation files in `DATADIR/translations/`. |
| Syntax highlighting | Weavon highlights all 194 built-in Pandoc 3.13 languages using 62 KDE language definitions (plus the shared Alerts helper) and 132 clean-room Rust definitions, with 0 differences across 13,986 replay cases. | Use `--syntax-definition FILE.xml` to add custom languages. |
| `--print-default-data-file` | Templates and some built-in data are available. Pandoc translation files are not. | Get other files from the Pandoc distribution. |
| Shell completion | Weavon makes its own completion scripts. | None. |
| Limits | Weavon stops with an error at limits for nesting depth, input size, table size, and archive size. Pandoc can use all memory or run without end on such input. | None for normal documents. |
| Error messages | Weavon does not print the Haskell call stack lines of Pandoc. Some JSON and YAML error texts differ. | None. |

## Safety

Weavon treats each input as untrusted. Its readers stop at limits instead of
stopping the program with a panic. The Rust code forbids `unsafe` code outside
two crates. The `weavon-lua` crate permits two audited calls to
the Lua C interface, and the unchanged C sources of Lua 5.4.8 and LPeg 1.1.0
are compiled into the program. The C ABI crate, `weavon-c`, permits audited
`unsafe` code only where it reads and writes C pointers.

`--sandbox` restricts file and network access, as in Pandoc. The HTML writer
is not a sanitizer, so raw HTML in the input goes to the output, as in
Pandoc. [`SECURITY.md`](SECURITY.md) tells you how to report a
vulnerability.

## Clean-room implementation

Weavon contains no Pandoc source code and no Pandoc test files, and the
project rules forbid reading the Haskell source of Pandoc. The behaviour comes
from the Pandoc manual, documented interfaces and the output of Pandoc 3.13
as a black box. Pandoc runs only in the test tools, and the `weavon` program
never calls it.

Some libraries that Pandoc uses have permissive licences, and Weavon ports
parts of them, for example `pandoc-types`, `doclayout`, `doctemplates`,
`commonmark-hs`, `citeproc`, `skylighting-core` and `tagsoup`.
[`THIRD_PARTY_NOTICES.md`](THIRD_PARTY_NOTICES.md) lists each item and its
licence.

## Build and test

```sh
cargo build --release -p weavon-cli
scripts/gate.sh
```

[`docs/CONTRIBUTING.md`](docs/CONTRIBUTING.md) gives the rules and the test
tools. [`docs/README.md`](docs/README.md) is the index of the documentation
and the repository, and [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md)
describes the 47 crates.

## Licence

Weavon is available under the [MIT licence](LICENSE-MIT) or the
[Apache License 2.0](LICENSE-APACHE), at your option. Third-party material
keeps its own licence, and
[`THIRD_PARTY_NOTICES.md`](THIRD_PARTY_NOTICES.md) lists each item.

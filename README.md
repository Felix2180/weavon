<p align="center">
  <a href="https://weavon.org/">
    <picture>
      <source media="(prefers-color-scheme: dark)" srcset="assets/weavon-wordmark-dark.png">
      <source media="(prefers-color-scheme: light)" srcset="assets/weavon-wordmark-light.png">
      <img src="assets/weavon-wordmark-light.png" width="740" alt="weavon">
    </picture>
  </a>
</p>

<p align="center">Drop-in <!-- fact:pandoc_version -->Pandoc 3.14<!-- /fact --> in one <!-- fact:binary_size_mb -->8.98 MB<!-- /fact --> Rust binary, with a built-in PDF engine that needs no TeX.</p>

<p align="center"><a href="https://github.com/weavon/weavon/releases/tag/v0.3.0"><img alt="Release v0.3.0" src="https://img.shields.io/badge/release-v0.3.0-0b0b0b"></a> <a href="https://weavon.org/dashboard.html"><img alt="Pandoc 3.14 parity 99.93%" src="https://img.shields.io/badge/Pandoc%203.14%20parity-99.93%25-0b0b0b"></a> <a href="#license"><img alt="License MIT or Apache-2.0" src="https://img.shields.io/badge/license-MIT%20or%20Apache--2.0-262626"></a></p>

```sh
# Convert Markdown to HTML, Word, and PDF. The PDF needs no TeX installation.
weavon notes.md -s -o notes.html
weavon notes.md -o notes.docx
weavon notes.md -o notes.pdf
```

<p align="center"><a href="https://weavon.org/"><strong>Website</strong></a> · <a href="https://weavon.org/playground.html">Playground</a> · <a href="https://weavon.org/benchmarks.html">Benchmarks</a> · <a href="https://weavon.org/dashboard.html">Compatibility</a> · <a href="https://weavon.org/install.html">Install</a> · <a href="docs/NATIVE_FEATURES.md">Native features</a> · <a href="docs/INTEGRATIONS.md">Integrations</a> · <a href="https://github.com/weavon/weavon/tree/main/docs">Docs</a></p>

Weavon is a fast, single-binary document converter and publishing tool written
in Rust. It turns Markdown, Word, HTML, LaTeX, PDF, and dozens of other formats
into each other, and it works as a drop-in replacement for <!-- fact:pandoc_version -->Pandoc 3.14<!-- /fact -->. In
native mode it reads <!-- fact:native_inputs -->56<!-- /fact --> formats and writes <!-- fact:native_outputs -->83<!-- /fact --> (<!-- fact:compat_inputs -->52<!-- /fact --> and <!-- fact:compat_outputs -->77<!-- /fact --> in <!-- fact:pandoc_version -->Pandoc 3.14<!-- /fact -->
compatibility mode).

Version `<!-- fact:weavon_version_v -->v0.3.0<!-- /fact -->` is live today. It matches <!-- fact:conformance_of -->66,073 of 66,119<!-- /fact --> baseline test units
of <!-- fact:pandoc_version -->Pandoc 3.14<!-- /fact --> (<!-- fact:conformance_pct -->99.93%<!-- /fact -->, with <!-- fact:conformance_byte_identical -->65,958<!-- /fact --> byte-identical and 0 regressions). **Every
one of the remaining <!-- fact:conformance_deliberate -->46<!-- /fact --> units (the other <!-- fact:conformance_deliberate_pct -->0.07%<!-- /fact -->) is an intentional difference
where Weavon leaves out GPL-licensed Pandoc files or returns a clean result
instead of reproducing an upstream Haskell crash or stack trace.** Run the binary
as `pandoc` (or pass `--compat=pandoc`) to mirror <!-- fact:pandoc_version -->Pandoc 3.14<!-- /fact -->, or run it
as `weavon` to unlock native features like a built-in PDF engine with no TeX,
HTML books, RAG chunking, semantic diff and Word redlines, redaction, mail
merge, an MCP and HTTP server, exact source spans, bidirectional `1.22` JSON
filters, and sandboxed WebAssembly filters. Weavon is an independent project
under the MIT or Apache 2.0 license, and
[Differences from Pandoc](#differences-from-pandoc) covers every difference in
detail.

## What changed in <!-- fact:weavon_version_v -->v0.3.0<!-- /fact --> (compared with <!-- facts:history-start -->v0.2.0<!-- facts:history-end -->)

Version `<!-- fact:weavon_version_v -->v0.3.0<!-- /fact -->` (released <!-- fact:release_date -->2026-12-07<!-- /fact -->) brings <!-- fact:pandoc_version -->Pandoc 3.14<!-- /fact --> parity, major
upgrades to PDF typesetting and layout-aware PDF reading, new publishing and
mail-merge workflows, bidirectional `1.22` JSON filters, multilingual, CLI, and
security fixes, and Rust <!-- fact:msrv -->1.88<!-- /fact --> support, alongside faster conversions and a
smaller single binary. The [changelog](CHANGELOG.md#030---2026-12-07) lists
every item.

| Area | <!-- facts:history-start -->Weavon v0.2.0<!-- facts:history-end --> | <!-- fact:weavon_release_v -->Weavon v0.3.0<!-- /fact --> |
| --- | --- | --- |
| Pandoc target | <!-- facts:history-start -->Pandoc 3.13 (65,891 of 65,937 units, 99.93%)<!-- facts:history-end --> | <!-- fact:pandoc_version -->Pandoc 3.14<!-- /fact --> (<!-- fact:conformance_of -->66,073 of 66,119<!-- /fact --> units, <!-- fact:conformance_pct -->99.93%<!-- /fact -->, 0 regressions) via `--compat=pandoc` |
| Embedded PDF engine | Croscore fonts, presets, SVG vectors, basic layout | CSS Paged Media, Knuth-Plass line breaking, hyphenation, microtypography, `.ttc` font collections, CID CFF CJK and RTL hardening, PDF merge (`--pdf-prepend`, `--pdf-append`), watermarks, Bates numbers, and built-in PDF/A-2u and PDF/UA-1 checks |
| PDF reader and redaction | Tagged PDF and basic tables | Layout-aware academic multi-column PDF reader and `weavon redact --verify` |
| Publishing and workflows | Batch build, watch, diff, chunk, MCP, LSP, HTML books | Persistent `.weavon-cache`, `weavon merge` mail merge, live Word citation fields (`--docx-live-fields`), CriticMarkup round-trips, Notion (`-f notion`), Confluence (`-f confluence`), and Google Docs HTML import, `x_charts`, expanded Mermaid diagrams, `weavon audit` loss reports, and bidirectional preview scroll sync |
| Filters and source spans | Lua 5.4, JSON 1.23, WebAssembly filters | Bidirectional `1.22` JSON filter support (`--filter-api=1.22`) and exact source spans in `weavon lint` and `weavon lsp` |
| Command line, multilingual, and fixes | Single flat help list, basic script coverage | Grouped `weavon --help` with typo suggestions, `weavon build` `dist/` defaults, proxy and `--from DIR` font setup, CJK, RTL, Thai, Devanagari, and emoji ZWJ hardening, stricter `--sandbox` for Typst and Org includes, LSP, MCP, and RST crash fixes, and macOS APFS `ENOATTR` resilience |
| Bindings, packages, and Rust version | <!-- facts:history-start -->5 release targets, Rust 1.99<!-- facts:history-end -->, Python ctypes, Node.js WASM | <!-- fact:release_targets -->7<!-- /fact --> release targets with static Linux musl, Rust <!-- fact:msrv -->1.88<!-- /fact --> MSRV, `cargo install weavon-cli` on crates.io, prebuilt C ABI archives with cancel and timeout (`weavon_convert_ex`), Python and Node.js timeouts, and `weavon/ast` |
| Conversion speed vs Pandoc | <!-- facts:history-start -->15.3x to 49.7x faster across 11 workloads<!-- facts:history-end --> | <!-- fact:speed_range -->24.0x to 119.0x<!-- /fact --> faster across <!-- fact:wall_count -->11<!-- /fact --> workloads, and <!-- fact:v02_speed_range -->1.10x to 2.71x<!-- /fact --> faster than <!-- facts:history-start -->v0.2.0<!-- facts:history-end --> |
| Stripped ARM64 binary | <!-- facts:history-start -->9.26 MB (9,256,784 B)<!-- facts:history-end --> | <!-- fact:binary_size_mb -->8.98 MB<!-- /fact --> (<!-- fact:binary_size_b -->8,979,200 B<!-- /fact -->), <!-- fact:binary_delta_pct -->3.0%<!-- /fact --> smaller using 10 hot and cold split crates |

In addition to those features and fixes, `<!-- fact:weavon_version_v -->v0.3.0<!-- /fact -->` speeds up every measured
conversion path (cutting Markdown to HTML from <!-- fact:wall.md-html.v02_ms -->62.61 ms<!-- /fact --> to <!-- fact:wall.md-html.weavon_ms -->23.07 ms<!-- /fact --> and DOCX to
JSON from <!-- fact:wall.docx-json.v02_ms -->54.65 ms<!-- /fact --> to <!-- fact:wall.docx-json.weavon_ms -->22.19 ms<!-- /fact -->) while shrinking the shipped macOS ARM64 binary by <!-- fact:binary_delta_kb -->278 KB<!-- /fact -->.
See the [native features guide](docs/NATIVE_FEATURES.md) for syntax and
copy-paste examples.

## Quick install

On macOS and Linux, one line installs the `weavon` program into
`~/.local/bin`.

```sh
curl -fsSL https://weavon.org/install.sh | sh
```

Add `--as-pandoc` to use Weavon as Pandoc right away. The installer then also
makes `~/.local/bin/pandoc` a link to Weavon, so each `pandoc` command runs
Weavon in <!-- fact:pandoc_version -->Pandoc 3.14<!-- /fact --> mode.

```sh
curl -fsSL https://weavon.org/install.sh | sh -s -- --as-pandoc
```

On Windows, run the installer in PowerShell with the first line. Use the
second line in its place to also add a `pandoc` command.

```powershell
irm https://weavon.org/install.ps1 | iex
irm https://weavon.org/install.ps1 | iex; weavon setup --as-pandoc
```

The installers download the prebuilt program of the latest release from the
[release page](https://github.com/weavon/weavon/releases) and check its
SHA-256 checksum before they install it. Prebuilt programs cover these
targets.

- macOS, `aarch64-apple-darwin` and `x86_64-apple-darwin`.
- Linux GNU, `x86_64-unknown-linux-gnu` and `aarch64-unknown-linux-gnu`.
  These programs are built on Ubuntu 22.04 and need `GLIBC_2.35` or newer.
- Static Linux musl, `x86_64-unknown-linux-musl` and
  `aarch64-unknown-linux-musl`. These programs run on Alpine, in scratch
  containers, and on Linux systems with a glibc older than 2.35.
- Windows, `x86_64-pc-windows-msvc`.

`install.sh` picks the musl target on musl Linux, or when `ldd` reports a
glibc older than 2.35. Set `WEAVON_TARGET` to choose a target yourself.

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

### Install from crates.io

Weavon is on [crates.io](https://crates.io/crates/weavon-cli). Cargo builds
the `weavon` program from source, or `cargo binstall` downloads the
prebuilt release archive.

```sh
cargo install --locked weavon-cli
cargo binstall weavon-cli
```

A source install compresses the embedded data with `flate2`, so the build
stays fast. The release workflow sets `WEAVON_ZOPFLI=1` to use Zopfli
compression, which makes a slightly smaller program but takes much longer
to build. Set the same variable if you want the release size from a source
build.

To use Weavon as a Rust library, add the `weavon` crate to your project.
Turn off the default features and select only the formats that you need.

```sh
cargo add weavon --no-default-features --features format-markdown,format-html
```

### GitHub Actions and containers

In GitHub Actions, one step installs Weavon on Linux, macOS and Windows
runners. With `as-pandoc: true`, your existing Pandoc, Quarto and Make steps
use Weavon with no other change.

```yaml
- uses: weavon/weavon@v0.3.0
  with:
    as-pandoc: true
```

The container image is published on GitHub Container Registry at
`ghcr.io/weavon/weavon`. Docker Hub does not have it, and the `weavon/`
namespace on Docker Hub is not related to this project. The image has no shell
and no TeX, and it still writes PDF with the built-in engine.

```sh
docker run --rm --user "$(id -u):$(id -g)" -v "$PWD:/data" ghcr.io/weavon/weavon notes.md -o notes.pdf
```

### Use Weavon as `pandoc`

After a Homebrew, Scoop or Cargo install, or after you unpack a release
archive, one command makes a `pandoc` link to Weavon.

```sh
weavon setup --as-pandoc
```

The command makes the link in the folder of the `weavon` program. When that
folder is not writable, it makes the link in `~/.local/bin` instead (on
Windows, in the folder that `install.ps1` uses). Use `--dir PATH` to pick
another folder. An unrelated `pandoc` program stays in place unless you add
`--force`. `weavon setup --unlink` removes the link, but only when the link
points to Weavon. Plain `weavon setup` prints the drop-in status and the
commands for drop-in mode, font packs, and shell completions. Under the name
`pandoc`, `pandoc notes.md -o notes.pdf` keeps Pandoc's `pdflatex` default and
requires TeX; run `weavon notes.md -o notes.pdf` to use the built-in PDF engine
without TeX.

<details>
<summary>Build from source and install shell completions</summary>

A source build needs Rust <!-- fact:msrv -->1.88<!-- /fact --> or later and a C compiler.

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
# Convert Markdown to a complete HTML page.
weavon notes.md -s -o notes.html

# Write a PDF with no TeX installation.
weavon notes.md -o notes.pdf

# Write a starter weavon.yaml with the profiles web, pdf and llm.
weavon init

# Convert a whole folder in parallel with the web profile.
weavon build docs/ --output-dir site/ --profile web

# Compare two versions as Word tracked changes.
weavon diff contract-v1.docx contract-v2.docx -o redline.docx
```

`weavon --help` lists the commands in groups. `weavon help convert` and
`weavon convert --help` explain the conversion options, and
`weavon --help-all` prints every native and Pandoc option.

`weavon init` does not overwrite an existing `weavon.yaml` unless you add
`--force`, and `--dir PATH` writes the file into another folder.
`weavon build` writes into `dist/` unless you give `--output-dir DIR`, and the
output folder mirrors the input tree. The input walk skips hidden entries,
the output folder, earlier Weavon output folders, and the common build
folders `dist`, `target`, and `node_modules`. So `weavon build .` never reads
its own output.

## Native mode and Pandoc compatibility mode

Weavon has two modes. The name of the program and the `--compat` option
select the mode.

| | Native mode | Pandoc compatibility mode |
| --- | --- | --- |
| How to start it | Run `weavon`. | Run the program as `pandoc`, or pass `--compat=pandoc`. |
| Behavior | Accepts the Pandoc command line and adds the native commands and `x_` extensions. | Behaves as <!-- fact:pandoc_version -->Pandoc 3.14<!-- /fact -->. Native features are off. |
| Configuration | Reads `weavon.yaml` from the input folder or a parent folder. | Reads no configuration file. |
| PDF output | Uses the embedded engine when you give no `--pdf-engine`. | Uses `pdflatex` when you give no `--pdf-engine`, as Pandoc does. |
| HTML math | MathML by default. | MathML by default, as in <!-- fact:pandoc_version -->Pandoc 3.14<!-- /fact -->. |

Versioned `--compat` aliases from earlier releases also remain accepted, so
scripts from <!-- facts:history-start -->v0.2.0<!-- facts:history-end --> keep working. In compatibility mode, the first line of
`pandoc --version` is `pandoc <!-- fact:pandoc_version_num -->3.14<!-- /fact -->`, and the second line names Weavon.
Compatibility mode makes no network request that Pandoc does not make.

If you compare output with Pandoc 3.10 or older, add
`--math-method=plain` for the older `<span>` math.

We compare Weavon with <!-- fact:pandoc_version -->Pandoc 3.14<!-- /fact -->. The table gives the <!-- fact:weavon_version_v -->v0.3.0<!-- /fact --> results.

| Test | Result | Evidence |
| --- | --- | --- |
| Conformance harness (Weavon test cases with Pandoc results) | <!-- fact:conformance_of -->66,073 of 66,119<!-- /fact --> units pass (<!-- fact:conformance_pct -->99.93%<!-- /fact -->, <!-- fact:conformance_byte_identical -->65,958<!-- /fact --> byte-identical), with 0 regressions. <!-- fact:conformance_deliberate -->46<!-- /fact --> units differ on purpose. | [`spec/baseline.json`](spec/baseline.json) |
| Input formats | <!-- fact:input_formats_of -->50 of 52<!-- /fact --> pass, <!-- fact:input_formats_partial -->2<!-- /fact --> partial, 0 fail | [`spec/capabilities.json`](spec/capabilities.json) |
| Output formats | <!-- fact:output_formats_of -->75 of 77<!-- /fact --> pass, <!-- fact:output_formats_partial -->1<!-- /fact --> partial, 0 fail (`pdf` has no oracle comparison) | [`spec/capabilities.json`](spec/capabilities.json) |
| Extensions | <!-- fact:extensions_of -->90 of 90<!-- /fact --> pass | [`spec/capabilities.json`](spec/capabilities.json) |
| Options | <!-- fact:options_of -->99 of 109<!-- /fact --> pass, <!-- fact:options_partial -->9<!-- /fact --> partial, 0 fail | [`spec/capabilities.json`](spec/capabilities.json) |
| Real documents (<!-- fact:corpus_docs -->230<!-- /fact --> open-license documents, <!-- fact:corpus_formats -->3<!-- /fact --> output formats) | <!-- fact:corpus_of -->690 of 690<!-- /fact --> equal | [`spec/corpus.json`](spec/corpus.json) |
| <!-- facts:history-start -->Pandoc 3.13 test suite (run outside this repository, recorded for v0.2.0)<!-- facts:history-end --> | <!-- fact:pandoc_testsuite_of -->2,228 of 2,231<!-- /fact --> pass. The <!-- fact:pandoc_testsuite_failing -->3<!-- /fact --> failures are the shell completion tests, because Pandoc's scripts are GPL text. | [`spec/pandoc-testsuite.json`](spec/pandoc-testsuite.json) |
| Server mode over HTTP and CGI (recorded for <!-- facts:history-start -->v0.2.0<!-- facts:history-end -->) | <!-- fact:server_matrix_of -->67,813 of 67,828<!-- /fact --> units equal (<!-- fact:server_matrix_pct -->99.98%<!-- /fact -->). <!-- fact:server_deliberate -->15<!-- /fact --> units differ on purpose. <!-- fact:server_groups_of -->25 of 25<!-- /fact --> parity groups equal over both transports. | [`tools/server/`](tools/server/) |
| Lua 5.4 API names | <!-- fact:lua_of -->468 of 468<!-- /fact --> equal (<!-- fact:lua_pct -->100%<!-- /fact -->) | [`crates/weavon-lua/MODULES.md`](crates/weavon-lua/MODULES.md) |

A unit is equal when its output, its warnings and its exit code are equal to
those of Pandoc. **None of the remaining gaps in the table are unintended bugs.
All <!-- fact:conformance_deliberate -->46<!-- /fact --> non-matching units in the <!-- fact:conformance_total -->66,119<!-- /fact -->-unit baseline (the remaining <!-- fact:conformance_deliberate_pct -->0.07%<!-- /fact -->),
all <!-- fact:pandoc_testsuite_failing -->3<!-- /fact --> failures in the external Pandoc test suite, and all <!-- fact:server_deliberate -->15<!-- /fact --> non-matching
server units are intentional differences explained in
[Differences from Pandoc](#differences-from-pandoc).**

## PDF without TeX

In native mode, a `.pdf` output file uses the embedded engine. The engine
writes PDF 1.7 from the document tree inside the Weavon process. Local PDF
rendering runs no TeX, no browser, and no external program, so it works with
`--sandbox` and with an empty `PATH`. Fetching remote `https://` images uses
`curl` when network access is allowed (`--offline` disables all remote
fetches; `--sandbox` blocks remote image and secondary resource fetches while
still allowing command-line input URLs, as in Pandoc). These parts make local
rendering possible.

- **Fonts.** The engine embeds a subset of each font that a document uses.
  For Chinese, Japanese, Korean, Arabic, or more math glyphs, install a font
  pack with `weavon setup --fonts cjk`, `arabic`, `math`, or `all`. You can
  also give your own font file, for example `-V mainfont=/fonts/Inter.ttf`.
  TrueType, OpenType CFF, CID-keyed CFF and CFF2 variable fonts and font
  collections (`.ttc` and `.otc`) work.
- **Line breaking and CJK typography.** The engine breaks paragraphs and table
  cells with the Knuth-Plass algorithm, which chooses line breaks for the whole
  block together. It supports hyphenation, microtypography, stretchable
  inter-character CJK spacing, automatic CJK-Latin and CJK-digit spacing
  (`text-autospace`), fullwidth punctuation compression and line-edge trimming
  (`text-spacing-trim`), CLReq/JLReq/KLReq kinsoku rules, `text-emphasis`
  marks, `<ruby>` annotations, and portrait tables with merged columns.
- **Page layout.** The engine reads CSS Paged Media rules, for example
  `@page`, `break-inside`, `target-counter`, and flexbox.
- **Images and math.** The engine draws SVG images and TeX math as PDF
  vector graphics.
- **Accessibility and archiving.** The engine writes tagged PDF claiming
  PDF/A-2u and PDF/UA-1, and `--pdf-check` runs built-in structural compliance
  checks (it does not replace external validators such as veraPDF).

The engine supports a subset of raw LaTeX. A document with TikZ or with a
large LaTeX preamble needs an external engine such as `lualatex`. Two
options help you find these documents before a reader sees a wrong PDF.

```sh
# Stop with an error when the document has LaTeX that the engine cannot typeset.
weavon paper.md -o paper.pdf --pdf-fallback=document

# Stop with an error on any warning, for example in CI.
weavon paper.md -o paper.pdf --fail-if-warnings

# Use an external engine for a document that needs full LaTeX.
weavon paper.md -o paper.pdf --pdf-engine=lualatex
```

## Performance

<!-- fact:weavon_release_v -->Weavon v0.3.0<!-- /fact --> makes the conversion hot paths faster in Markdown, CommonMark,
HTML, LaTeX, Pandoc JSON, syntax highlighting, and DOCX. The table gives the
median wall time in milliseconds and the peak resident set size (RSS) in
mebibytes on Apple Silicon ARM64 with macOS, on a quiet system. RSS is the
memory that the operating system keeps for the process. Text workloads use
<!-- fact:wall_input_text -->1 MB<!-- /fact --> inputs, and `docx-json` uses a <!-- fact:wall_input_docx -->106 KB<!-- /fact --> compressed DOCX file. The suffix
`-nohl` means that syntax highlighting is off.

| Workload | Input | <!-- fact:weavon_release_v -->Weavon v0.3.0<!-- /fact --> | <!-- facts:history-start -->Weavon v0.2.0<!-- facts:history-end --> | <!-- fact:pandoc_version -->Pandoc 3.14<!-- /fact --> | Speedup vs Pandoc |
| --- | ---: | ---: | ---: | ---: | ---: |
| `cm-json` | <!-- fact:wall_input_text -->1 MB<!-- /fact --> | <!-- fact:wall.cm-json.weavon_ms_num -->16.25<!-- /fact --> / <!-- fact:wall.cm-json.weavon_rss_num -->23.6<!-- /fact --> | <!-- fact:wall.cm-json.v02_ms_num -->28.51<!-- /fact --> / <!-- fact:wall.cm-json.v02_rss_num -->27.1<!-- /fact --> | <!-- fact:wall.cm-json.pandoc_ms_num -->1,005.89<!-- /fact --> / <!-- fact:wall.cm-json.pandoc_rss_num -->238.0<!-- /fact --> | <!-- fact:wall.cm-json.speedup_x -->61.9x<!-- /fact --> |
| `html-json` | <!-- fact:wall_input_text -->1 MB<!-- /fact --> | <!-- fact:wall.html-json.weavon_ms_num -->10.81<!-- /fact --> / <!-- fact:wall.html-json.weavon_rss_num -->19.7<!-- /fact --> | <!-- fact:wall.html-json.v02_ms_num -->19.53<!-- /fact --> / <!-- fact:wall.html-json.v02_rss_num -->20.0<!-- /fact --> | <!-- fact:wall.html-json.pandoc_ms_num -->741.71<!-- /fact --> / <!-- fact:wall.html-json.pandoc_rss_num -->351.1<!-- /fact --> | <!-- fact:wall.html-json.speedup_x -->68.6x<!-- /fact --> |
| `json-json` | <!-- fact:wall_input_text -->1 MB<!-- /fact --> | <!-- fact:wall.json-json.weavon_ms_num -->4.98<!-- /fact --> / <!-- fact:wall.json-json.weavon_rss_num -->5.1<!-- /fact --> | <!-- fact:wall.json-json.v02_ms_num -->7.87<!-- /fact --> / <!-- fact:wall.json-json.v02_rss_num -->9.3<!-- /fact --> | <!-- fact:wall.json-json.pandoc_ms_num -->119.32<!-- /fact --> / <!-- fact:wall.json-json.pandoc_rss_num -->138.2<!-- /fact --> | <!-- fact:wall.json-json.speedup_x -->24.0x<!-- /fact --> |
| `json-html` | <!-- fact:wall_input_text -->1 MB<!-- /fact --> | <!-- fact:wall.json-html.weavon_ms_num -->8.39<!-- /fact --> / <!-- fact:wall.json-html.weavon_rss_num -->9.4<!-- /fact --> | <!-- fact:wall.json-html.v02_ms_num -->13.95<!-- /fact --> / <!-- fact:wall.json-html.v02_rss_num -->11.1<!-- /fact --> | <!-- fact:wall.json-html.pandoc_ms_num -->242.75<!-- /fact --> / <!-- fact:wall.json-html.pandoc_rss_num -->141.8<!-- /fact --> | <!-- fact:wall.json-html.speedup_x -->28.9x<!-- /fact --> |
| `json-html-nohl` | <!-- fact:wall_input_text -->1 MB<!-- /fact --> | <!-- fact:wall.json-html-plain.weavon_ms_num -->6.21<!-- /fact --> / <!-- fact:wall.json-html-plain.weavon_rss_num -->8.7<!-- /fact --> | <!-- fact:wall.json-html-plain.v02_ms_num -->9.52<!-- /fact --> / <!-- fact:wall.json-html-plain.v02_rss_num -->10.2<!-- /fact --> | <!-- fact:wall.json-html-plain.pandoc_ms_num -->192.17<!-- /fact --> / <!-- fact:wall.json-html-plain.pandoc_rss_num -->144.2<!-- /fact --> | <!-- fact:wall.json-html-plain.speedup_x -->30.9x<!-- /fact --> |
| `json-latex` | <!-- fact:wall_input_text -->1 MB<!-- /fact --> | <!-- fact:wall.json-latex.weavon_ms_num -->8.53<!-- /fact --> / <!-- fact:wall.json-latex.weavon_rss_num -->9.0<!-- /fact --> | <!-- fact:wall.json-latex.v02_ms_num -->14.41<!-- /fact --> / <!-- fact:wall.json-latex.v02_rss_num -->10.7<!-- /fact --> | <!-- fact:wall.json-latex.pandoc_ms_num -->207.33<!-- /fact --> / <!-- fact:wall.json-latex.pandoc_rss_num -->141.4<!-- /fact --> | <!-- fact:wall.json-latex.speedup_x -->24.3x<!-- /fact --> |
| `json-latex-nohl` | <!-- fact:wall_input_text -->1 MB<!-- /fact --> | <!-- fact:wall.json-latex-plain.weavon_ms_num -->6.77<!-- /fact --> / <!-- fact:wall.json-latex-plain.weavon_rss_num -->8.3<!-- /fact --> | <!-- fact:wall.json-latex-plain.v02_ms_num -->9.89<!-- /fact --> / <!-- fact:wall.json-latex-plain.v02_rss_num -->9.9<!-- /fact --> | <!-- fact:wall.json-latex-plain.pandoc_ms_num -->181.72<!-- /fact --> / <!-- fact:wall.json-latex-plain.pandoc_rss_num -->144.7<!-- /fact --> | <!-- fact:wall.json-latex-plain.speedup_x -->26.8x<!-- /fact --> |
| `md-html` | <!-- fact:wall_input_text -->1 MB<!-- /fact --> | <!-- fact:wall.md-html.weavon_ms_num -->23.07<!-- /fact --> / <!-- fact:wall.md-html.weavon_rss_num -->32.3<!-- /fact --> | <!-- fact:wall.md-html.v02_ms_num -->62.61<!-- /fact --> / <!-- fact:wall.md-html.v02_rss_num -->29.3<!-- /fact --> | <!-- fact:wall.md-html.pandoc_ms_num -->2,643.17<!-- /fact --> / <!-- fact:wall.md-html.pandoc_rss_num -->291.1<!-- /fact --> | <!-- fact:wall.md-html.speedup_x -->114.6x<!-- /fact --> |
| `md-html-nohl` | <!-- fact:wall_input_text -->1 MB<!-- /fact --> | <!-- fact:wall.md-html-plain.weavon_ms_num -->20.37<!-- /fact --> / <!-- fact:wall.md-html-plain.weavon_rss_num -->31.3<!-- /fact --> | <!-- fact:wall.md-html-plain.v02_ms_num -->44.82<!-- /fact --> / <!-- fact:wall.md-html-plain.v02_rss_num -->28.2<!-- /fact --> | <!-- fact:wall.md-html-plain.pandoc_ms_num -->2,423.74<!-- /fact --> / <!-- fact:wall.md-html-plain.pandoc_rss_num -->259.4<!-- /fact --> | <!-- fact:wall.md-html-plain.speedup_x -->119.0x<!-- /fact --> |
| `latex-json` | <!-- fact:wall_input_text -->1 MB<!-- /fact --> | <!-- fact:wall.latex-json.weavon_ms_num -->23.59<!-- /fact --> / <!-- fact:wall.latex-json.weavon_rss_num -->19.7<!-- /fact --> | <!-- fact:wall.latex-json.v02_ms_num -->26.06<!-- /fact --> / <!-- fact:wall.latex-json.v02_rss_num -->27.3<!-- /fact --> | <!-- fact:wall.latex-json.pandoc_ms_num -->823.11<!-- /fact --> / <!-- fact:wall.latex-json.pandoc_rss_num -->180.4<!-- /fact --> | <!-- fact:wall.latex-json.speedup_x -->34.9x<!-- /fact --> |
| `docx-json` | <!-- fact:wall_input_docx -->106 KB<!-- /fact --> | <!-- fact:wall.docx-json.weavon_ms_num -->22.19<!-- /fact --> / <!-- fact:wall.docx-json.weavon_rss_num -->15.2<!-- /fact --> | <!-- fact:wall.docx-json.v02_ms_num -->54.65<!-- /fact --> / <!-- fact:wall.docx-json.v02_rss_num -->35.9<!-- /fact --> | <!-- fact:wall.docx-json.pandoc_ms_num -->1,336.57<!-- /fact --> / <!-- fact:wall.docx-json.pandoc_rss_num -->360.3<!-- /fact --> | <!-- fact:wall.docx-json.speedup_x -->60.2x<!-- /fact --> |

<!-- fact:weavon_release_v -->Weavon v0.3.0<!-- /fact --> runs <!-- fact:speed_range -->24.0x to 119.0x<!-- /fact --> as fast as <!-- fact:pandoc_version -->Pandoc 3.14<!-- /fact --> on these <!-- fact:wall_count -->11<!-- /fact --> workloads,
uses <!-- fact:rss_range -->8.3x to 27.1x<!-- /fact --> lower peak RSS, and writes byte-identical output in all <!-- fact:wall_count -->11<!-- /fact -->
cases under `--compat=pandoc`. On cold start (`--version`), Weavon takes
<!-- fact:cold_start_ms -->5.04 ms<!-- /fact --> and <!-- fact:cold_start_rss_mib -->2.8 MiB<!-- /fact --> RSS against <!-- fact:pandoc_cold_start_ms -->34.28 ms<!-- /fact --> and <!-- fact:pandoc_cold_start_rss_mib -->36.8 MiB<!-- /fact --> for <!-- fact:pandoc_version -->Pandoc 3.14<!-- /fact -->.

The shipped macOS ARM64 `dist` binary is <!-- fact:binary_size_bytes -->8,979,200 bytes<!-- /fact -->
(<!-- fact:binary_size_mb -->8.98 MB<!-- /fact -->, <!-- fact:binary_size_mib -->8.56 MiB<!-- /fact -->). It is <!-- fact:binary_delta_bytes -->277,584 bytes<!-- /fact --> smaller than the <!-- facts:history-start -->9,256,784 byte
v0.2.0<!-- facts:history-end --> binary. On macOS it links only to `/usr/lib/libSystem.B.dylib`. The
WebAssembly module with the `pdf` feature (`weavon_wasm.wasm`) is <!-- fact:wasm.pdf_dist_wasm.raw_mb -->5.97 MB<!-- /fact -->,
or <!-- fact:wasm.pdf_dist_wasm.gzip_mb -->2.58 MB<!-- /fact --> with gzip.

The embedded PDF engine also starts and finishes faster than the other
engines that we measured. Each row gives the median wall time and the
largest RSS of one process.

| Workload | <!-- fact:weavon_release_v -->Weavon v0.3.0<!-- /fact --> (`embedded`) | Tectonic 0.17.0 | <!-- fact:pandoc_version -->Pandoc 3.14<!-- /fact --> with Tectonic |
| --- | ---: | ---: | ---: |
<!-- facts:history-start -->
| Cold start (`--version`) | 9.78 ms / 2.8 MiB | 20.25 ms / 8.5 MiB | 57.82 ms / 36.7 MiB |
| Short note (1 page) | 37.07 ms / 12.7 MiB | 257.45 ms / 228.1 MiB | 1,387.37 ms / 252.5 MiB |
| Technical report (8 sections) | 54.83 ms / 14.4 MiB | 288.30 ms / 229.4 MiB | 1,485.97 ms / 252.7 MiB |
<!-- facts:history-end -->

These PDF rows come from the <!-- fact:release_date -->2026-12-07<!-- /fact --> Apple M1 run with the stripped <!-- fact:weavon_version_v -->v0.3.0<!-- /fact -->
`dist` binary (<!-- facts:history-start -->8,995,752 bytes<!-- facts:history-end -->), Tectonic 0.17.0 with a warm TeX bundle cache,
and <!-- fact:pandoc_version -->Pandoc 3.14<!-- /fact --> (11 interleaved rounds after 2 warm-ups). Typst was not
installed on the measurement host. The earlier 2026-12-05 five-engine table
with Typst 0.15.1 is kept in
[docs/BENCHMARKS.md](docs/BENCHMARKS.md#embedded-pdf-vs-typst-and-tectonic).

See [the full benchmark tables](docs/BENCHMARKS.md#weavon-v030) for each
platform, the release archive sizes, and the method.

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
- **Python and pypandoc.** Install with `pip install weavon`. The prebuilt
  wheels bundle `libweavon_c` for macOS, Windows, and Linux
  (`manylinux_2_28`, which needs glibc 2.28 or newer), alongside a source
  distribution (`sdist`). The `weavon.compat`
  module provides pypandoc-style `convert_text`, `convert_file`,
  `get_pandoc_version`, `get_pandoc_formats`, and `get_pandoc_path`. Its
  `extra_args` accepts `-s` or `--standalone` (for HTML and binary outputs
  such as DOCX), `--toc`, `--mathml`, `--mathjax`, `--katex`, `--math-svg`,
  and `--pdf-engine=embedded`. CLI-only Pandoc flags such as `--citeproc`,
  templates, or custom Lua filters raise `CompatError` and should use the
  `weavon` CLI (or `weavon.parse` and `weavon.render` for Python AST
  filters). `timeout_ms` sets a time limit, and the package raises
  `WeavonCancelledError` or `WeavonTimeoutError` when a conversion stops
  early. You can also build the optional PyO3 extension in
  [`bindings/python/native`](bindings/python/native/).
- **Vite, Rollup and Node.js.** Install with `npm install weavon` on Node.js 22
  or later. The default WebAssembly build covers Markdown (including
  CommonMark and GFM), HTML, JSON, plain text, and embedded PDF in the process
  with no npm dependency and no subprocess, with TypeScript types and the
  `weavon/ast` AST builders. A Worker thread can terminate a WebAssembly job,
  while the optional Node-API addon in `bindings/node/native` supplies all <!-- fact:native_inputs -->56<!-- /fact -->
  input and <!-- fact:native_outputs -->83<!-- /fact --> output formats and in-flight cancellation. The `weavon/vite`
  plugin turns each Markdown or HTML file that you import into an ES module
  with the HTML, the front matter, and the source text. See
  [`bindings/node`](bindings/node/README.md) for details.
- **WebAssembly.** The `weavon-wasm` crate builds a browser module with an
  ESM wrapper (`crates/weavon-wasm/js/weavon.mjs`). It converts, diffs,
  chunks and checks documents in a sandbox. Build with the `pdf` feature
  to read and write PDF in the browser.
- **C and other languages.** The `weavon-c` crate gives a C ABI with the
  header `include/weavon.h`. Each release has prebuilt C library archives.
  `weavon_convert_ex` takes an options struct with a time limit and a cancel
  token.
- **Quarto, R Markdown and Make.** These tools run a program named `pandoc`.
  Make finds the drop-in link on the PATH, and Quarto and R Markdown find it
  through an environment variable that the integrations guide names.

The Python and Node.js packages both give a typed Pandoc AST and a `walk`
function, so you can write filters in the host language.

## Pandoc features

Weavon supports these features of <!-- fact:pandoc_version -->Pandoc 3.14<!-- /fact -->.

- Lua 5.4 filters, custom readers and custom writers (`--lua-filter`,
  `-f FILE.lua`, `-t FILE.lua`, `pandoc lua`), with LPeg 1.1.0.
- JSON filters (`--filter`). Native mode also supports `--filter-api=1.22`
  to send `pandoc-api-version` 1.22.2.1 JSON to legacy Pandoc 2 filters.
- Citations (`--citeproc`) with CSL 1.0.2 styles. Weavon includes its own
  default style and locales, so `--citeproc` works without `--csl`.
- PDF output through the 15 external engines of `--pdf-engine`. Native mode
  adds a built-in engine (`--pdf-engine=embedded`) that needs no TeX
  installation.
- Syntax highlighting for <!-- fact:highlight_languages -->194<!-- /fact --> languages, using <!-- fact:highlight_kde_defs -->62<!-- /fact --> KDE language definitions
  (plus the shared Alerts helper) and <!-- fact:highlight_rust_defs -->132<!-- /fact --> Rust definitions written for
  Weavon, embedded in `clean-syntaxes.zlib`.
- A server mode that is compatible with `pandoc-server`. Start it with
  `weavon server`, or run the program as `pandoc-server` or
  `pandoc-server.cgi`.

## Beyond Pandoc

Native mode starts when you run the program as `weavon`. It accepts the same
command line as compatibility mode and adds the workflows below. Each
native-only extension has the prefix `x_`, and Pandoc has no extension with
this prefix. The [native features guide](docs/NATIVE_FEATURES.md) gives full
syntax and copy-pasteable examples, and
[ADR 34](docs/ADR.md#adr-34-developer-wishlist-native-extensions-spanned-diagnostics-llmrag-ingestion-and-semantic-diff)
gives the design.

- **Zero-glue command line.** Weavon finds `weavon.yaml` in the input folder
  or in a parent folder, and named profiles select a target
  (`--profile NAME`). `--print-config` prints each effective value and its
  origin. Keys that run programs or write files apply only from a trusted
  file (`--trust-config`). The `x_include` extension includes other files,
  and it stays inside the project root and stops at cycles and at a size
  budget. `weavon build` and `--output-dir` convert many files in parallel
  (`-j N`), and the workers share file bytes and parsed bibliographies. The
  persistent `.weavon-cache` folder lets a later build skip the files that
  did not change. `weavon watch` converts again when a file that the
  conversion reads changes. Standard input with no `-f` gets its format from
  its content. `--diagnostics=human|json|sarif` selects the diagnostic
  output (SARIF 2.1.0).
- **Document workflows.** With `--docx-live-fields`, Word output keeps
  citations and cross-references as live fields that Word can update.
  CriticMarkup makes a round trip between Markdown and Word tracked changes.
  `weavon merge` fills a template from rows of data, for example to write
  one letter for each person in a list. Native mode imports Notion exports
  with `-f notion` and Confluence exports with `-f confluence`, and the HTML
  reader (`-f html`) cleans up Google Docs HTML.
- **LLM and RAG ingestion.** `--main-content` keeps only the main article of
  an HTML page, `--clean` removes raw HTML, attributes and wrappers, and
  `--base-url` resolves relative links. `-t llm-markdown` applies these
  settings in one step. `weavon chunk` writes JSON Lines chunks with heading
  breadcrumbs and token estimates for retrieval-augmented generation (RAG).
  `--emit-llms-txt` writes `llms.txt` and `llms-full.txt` for a batch.
- **Semantic diff and Word redlines.** `weavon diff OLD NEW` compares two
  documents block by block and word by word. It writes Word tracked changes
  (native `<w:ins>` and `<w:del>` in DOCX), CriticMarkup, HTML with `<ins>`
  and `<del>`, Markdown, JSON, or PDF.
- **Obsidian and static site dialects.** `-f obsidian` turns on
  `x_callouts`, `x_alerts`, `x_embeds`, `x_block_refs` and `x_tags`, and
  callouts become canonical HTML5 and DOCX callouts. Five writers produce
  static site Markdown. They are `docusaurus-mdx` (with `x_mdx_safe`),
  `mkdocs-md`, `hugo-md`, `starlight-md` and `myst-md`.
- **Authoring and CI quality.** `x_crossref` numbers figures, tables,
  equations, listings and sections before `--citeproc` runs. `x_diagrams`
  draws Mermaid flowcharts, sequence, ER, class, state, and Gantt diagrams,
  Graphviz DOT, and D2 as SVG in pure Rust, with no browser and no Graphviz
  program. `x_charts` draws bar, line, scatter, and area charts from inline
  data or from a CSV, TSV, XLSX, or JSON file. `--resolve-citations=lockfile` resolves `doi:`, `arxiv:`, `pmid:`
  and `isbn:` keys from `weavon-citations.lock.json` with no network
  request. `weavon lint` checks 10 accessibility and DocOps rules in each
  input format and writes SARIF 2.1.0. `weavon audit` and `--loss-report`
  show the content that a conversion drops, degrades or flattens, with the
  source line and column of each element, as text, JSON or SARIF 2.1.0.
  `weavon fmt` formats Markdown and refuses output whose document tree
  differs from the input. `weavon inspect` prints the format, the extensions
  and the tree, and `weavon doctor` checks the environment. With
  `SOURCE_DATE_EPOCH` set, DOCX, EPUB, ODT and PPTX output is byte-identical
  on each run.
- **PDF tools.** With the embedded engine, `--pdf-prepend` and
  `--pdf-append` add existing PDF files before or after the new pages.
  `--pdf-watermark` adds a watermark, and `--pdf-bates` adds Bates numbers.
  `--pdf-check` runs built-in structural compliance checks for PDF/A-2u and
  PDF/UA-1 (not an external veraPDF certification). `weavon redact --verify`
  checks that the redacted text is gone from the output.
- **Editor services.** `weavon lsp` gives editor diagnostics with exact
  source ranges, `weavon preview` shows a live preview that scrolls together
  with the editor, and `weavon mcp` connects tools through the Model Context
  Protocol.
- **Native server.** `weavon server` and `weavon-server` add native routes on
  the same address and port. `GET /healthz` gives the health state, and
  `GET /metrics` gives Prometheus counters. `POST /v1/convert`, `/v1/chunk`,
  and `/v1/lint` take raw input bytes and return raw output bytes, with no
  JSON wrapper and no Base64. `POST /v1/diff` accepts a JSON request body
  (`{"old": "...", "new": "...", "to": "html"}`) and returns the diff output
  directly. With `to=pdf`, the server writes
  PDF in the process. A request deadline or a server stop cancels the
  conversion job. `--compat=pandoc` turns off the native routes, and
  `pandoc-server` always behaves as <!-- fact:pandoc_version -->Pandoc 3.14<!-- /fact -->. See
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
  layout, also for academic papers with columns. The reader does no OCR
  (optical character recognition). A page with images and no text goes to a
  `PdfPageFallback` hook, or gives the warning
  `W_PDF_SCANNED_PAGE_NEEDS_OCR`.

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
weavon paper.md -o paper.pdf
weavon diff old.md new.md -o redline.pdf

# Serve the native routes, then convert raw bytes to PDF over HTTP.
weavon server --port 3030
curl --data-binary @paper.md "http://localhost:3030/v1/convert?to=pdf" -o paper.pdf

# Draw diagrams, number cross-references, and resolve citations offline.
weavon -f markdown+x_diagrams+x_crossref paper.md --citeproc \
  --resolve-citations=lockfile -o paper.html

# Check documents in CI and format Markdown in place.
weavon lint docs/*.md --diagnostics=sarif > lint.sarif
weavon audit paper.md --to docx --format sarif --fail-on degraded > loss.sarif
weavon fmt --check docs/*.md
```

## Differences from Pandoc

**Weavon does not report 100% on the Pandoc conformance suites because it refuses
to copy GPL-licensed assets and refuses to reproduce upstream Haskell crashes
or stack traces just to match byte-for-byte.** Every one of the <!-- fact:conformance_deliberate -->46<!-- /fact --> remaining
units in the <!-- fact:conformance_total -->66,119<!-- /fact -->-unit <!-- fact:pandoc_version -->Pandoc 3.14<!-- /fact --> conformance baseline (the <!-- fact:conformance_deliberate_pct -->0.07%<!-- /fact --> gap) falls
into four intentional categories.

- **21 units use GPL-excluded default Office and EPUB assets.** Pandoc's
  built-in reference DOCX, ODT, FODT, and PPTX templates and its default EPUB
  stylesheet are GPL-licensed. Weavon ships its own styles instead, so raw
  archive bytes differ until you pass `--reference-doc` or `--css`.
- **15 units print GHC stack traces on OS file errors.** When a file path is
  missing, unreadable, or a directory, Pandoc prints raw Haskell `HasCallStack`
  and `withBinaryFile` lines. Weavon prints a short error message without a
  Haskell backtrace.
- **6 units crash Pandoc on extreme JSON numbers.** On three negative-exponent
  JSON number cases (read and end-to-end), <!-- fact:pandoc_version -->Pandoc 3.14<!-- /fact --> aborts inside Haskell's
  `scientific` library with `magnitude: with negative argument`. Weavon handles
  the input without crashing.
- **4 units crash Pandoc's `mdoc` reader.** On four `mdoc` synopsis inputs,
  <!-- fact:pandoc_version -->Pandoc 3.14<!-- /fact --> aborts inside Parsec with `combinator 'many' is applied to a
  parser that accepts an empty string`. Weavon parses them cleanly.

The same rule explains the other two suites in the compatibility table. In the
external Pandoc test suite (<!-- fact:pandoc_testsuite_of -->2,228 of 2,231<!-- /fact --> passing), all <!-- fact:pandoc_testsuite_failing -->3<!-- /fact --> failures are shell
completion tests because Pandoc's bash completion script is GPL text and Weavon
generates its own from its option table. In the server matrix (<!-- fact:server_matrix_of -->67,813 of 67,828<!-- /fact -->
passing, <!-- fact:server_matrix_pct -->99.98%<!-- /fact -->), all <!-- fact:server_deliberate -->15<!-- /fact --> remaining units differ on purpose where Weavon returns
clean HTTP error responses instead of upstream crash behavior.

The table below lists every user-visible difference from Pandoc, and
[`docs/ISSUES.md`](docs/ISSUES.md) tracks the full engineering log.

| Area | Difference | What to do |
| --- | --- | --- |
| Default citation style | The built-in style and locales are Weavon's own work. Some citations can differ from Pandoc's `default.csl`. | Use `--csl` with the style that you need. |
| DOCX, ODT, FODT, and PPTX styles | Weavon writes its own default styles, because the reference documents of Pandoc are GPL. The output bytes differ. | Use `--reference-doc` with your reference document. |
| EPUB stylesheet | Weavon uses its own default stylesheet. | Use `--css`. |
| Translated labels | Weavon has its own labels (for example "Abstract") for <!-- fact:translated_tags -->107<!-- /fact --> language tags. Some labels differ from Pandoc. | Put translation files in `DATADIR/translations/`. |
| Syntax highlighting | Weavon uses <!-- fact:highlight_kde_defs -->62<!-- /fact --> KDE language definitions (plus the shared Alerts helper) and <!-- fact:highlight_rust_defs -->132<!-- /fact --> Rust definitions written for Weavon. | Use `--syntax-definition FILE.xml` to add custom languages. |
| `--print-default-data-file` | Templates and some built-in data are available. Pandoc translation files are not. | Get other files from the Pandoc distribution. |
| Shell completion | Weavon makes its own completion scripts. | None. |
| Limits | Weavon stops with an error at limits for nesting depth, input size, table size, and archive size. Pandoc can use all memory or run without end on such input. | None for normal documents. |
| Error messages | Weavon does not print the Haskell call stack lines of Pandoc. Some JSON and YAML error texts differ. | None. |
| Native Office round trips | Same-format conversion can preserve unchanged package parts. Edited content can require regeneration. Cross-format conversion can lose Office-specific features. | Check the output after a conversion that changes the document. |
| Embedded PDF and PDF input | The embedded engine supports a subset of LaTeX. The PDF reader needs an external optical character recognition (OCR) command for scanned pages. | Use `lualatex` for unsupported LaTeX or `weavon extract --ocr CMD` for scans. |

## Safety

Weavon treats each input as untrusted. Its readers stop at limits instead of
stopping the program with a panic. The workspace has <!-- fact:crates -->61<!-- /fact --> crates, and <!-- fact:crates_published -->60<!-- /fact --> of
them are published on crates.io. Each pure Rust crate sets
`#![forbid(unsafe_code)]`. <!-- fact:crates_unsafe_boundary -->3<!-- /fact --> crates permit audited `unsafe` code at a
boundary.

- `weavon-lua` calls the Lua C interface. The unchanged C sources of Lua
  5.4.8 and LPeg 1.1.0 are compiled into the program.
- `weavon-c` reads and writes C pointers at the C ABI.
- `weavon-wasm` reads and writes linear memory at its WebAssembly ABI.

`--sandbox` restricts file and network access, as in Pandoc. In <!-- fact:weavon_version_v -->v0.3.0<!-- /fact -->, the
sandbox also applies to Typst and Org include directives. The HTML writer is
not a sanitizer, so raw HTML in the input goes to the output, as in Pandoc.
[`SECURITY.md`](SECURITY.md) tells you how to report a vulnerability.

## Implementation and provenance

Weavon is an independent Rust implementation of Pandoc's behavior, built with
heavy use of AI coding tools and written without Pandoc source code or test
files.

The repository contains no Pandoc Haskell source code and no Pandoc test files,
and project rules forbid reading Pandoc's Haskell source. Behavior is developed
against the Pandoc manual, documented interfaces, and <!-- fact:pandoc_version -->Pandoc 3.14<!-- /fact --> run as a
black-box test oracle. Pandoc runs only in the test tools, and the `weavon`
binary never calls it.

Several companion libraries that Pandoc uses have permissive licenses, and
Weavon ports parts of them, including `pandoc-types`, `doclayout`,
`doctemplates`, `commonmark-hs`, `citeproc`, `skylighting-core`, `tagsoup`,
`hslua`, and Pandoc's BSD-3-Clause default templates.
[`THIRD_PARTY_NOTICES.md`](THIRD_PARTY_NOTICES.md) lists each item and its
license. GPL-licensed Pandoc assets, such as reference Office documents and
shell completion scripts, are excluded.

## Build and test

```sh
cargo build --release -p weavon-cli
scripts/gate.sh
```

[`docs/CONTRIBUTING.md`](docs/CONTRIBUTING.md) covers provenance rules, AI
contributions, engineering standards, and verification commands. Contributors
using AI coding tools should also read [`AGENTS.md`](AGENTS.md).
[`docs/README.md`](docs/README.md) indexes the documentation and repository
layout, and [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md) describes the
workspace crates.

## Ideas and feature requests

We would like to hear what you need. Share an idea or a feature request in
[GitHub Discussions](https://github.com/weavon/weavon/discussions/new?category=ideas).
Report a bug in [GitHub Issues](https://github.com/weavon/weavon/issues).

## Acknowledgments

Weavon owes its design to John MacFarlane and the Pandoc contributors. They
created Pandoc, designed the document model, format behavior, and command-line
interface that Weavon targets, and authored the permissively licensed companion
libraries (`pandoc-types`, `doclayout`, `doctemplates`, `commonmark-hs`,
`citeproc`, `skylighting`, and `emojis`) as well as Pandoc's BSD-3-Clause
default templates.

All upstream copyright notices and license texts are preserved in
[`THIRD_PARTY_NOTICES.md`](THIRD_PARTY_NOTICES.md),
[`third_party/licences/`](third_party/licences/), and per-crate `NOTICE.md`
files.

Weavon is an independent project and is not affiliated with or endorsed by John
MacFarlane or the Pandoc project.

## License

Weavon is available under the [MIT license](LICENSE-MIT) or the
[Apache License 2.0](LICENSE-APACHE), at your option. Third-party material
keeps its own license, and
[`THIRD_PARTY_NOTICES.md`](THIRD_PARTY_NOTICES.md) lists each item.

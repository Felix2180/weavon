# Integrations

Weavon fits into the tools you already use. Each section below takes one step, and most of them work with no change to your scripts, because Weavon answers to the name `pandoc` and writes the same output as Pandoc 3.13.

## GitHub Actions

Add one step to a workflow. It installs `weavon` on Linux, macOS and Windows runners and puts it on the PATH for the steps that follow.

```yaml
- uses: weavon/weavon@v0.2.0
  with:
    as-pandoc: true
```

With `as-pandoc: true`, the step also puts a `pandoc` command on the PATH that runs Weavon. Your existing Pandoc, Quarto and Make steps then use Weavon with no other change. The `version` input picks a release, for example `v0.2.0` or `latest`. The step sets two outputs, `version` with the installed version and `path` with the full path of the program.

## Homebrew

Install from the Weavon tap on macOS or Linux. Homebrew also installs the completions for bash, zsh and fish.

```sh
brew install weavon/tap/weavon
```

## Scoop

Add the Weavon bucket and install on Windows.

```powershell
scoop bucket add weavon https://github.com/weavon/scoop-bucket
scoop install weavon/weavon
```

## Docker

The image `ghcr.io/weavon/weavon` holds the program, the system libraries that it needs and the CA certificates. It has no shell and no TeX. It still writes PDF, because Weavon has a built-in PDF engine. Mount the current folder at `/data` and give the usual arguments.

```sh
docker run --rm --user "$(id -u):$(id -g)" -v "$PWD:/data" ghcr.io/weavon/weavon notes.md -o notes.pdf --pdf-engine=embedded
```

The image also has a `pandoc` command, so a script that runs `pandoc` in a container works when you set the entry point.

```sh
docker run --rm --user "$(id -u):$(id -g)" -v "$PWD:/data" --entrypoint pandoc ghcr.io/weavon/weavon notes.md -o notes.html
```

## pre-commit

Add the Weavon hooks to `.pre-commit-config.yaml`. The hooks run the `weavon` program on your PATH, so pre-commit installs no Python or Node environment for them.

```yaml
repos:
  - repo: https://github.com/weavon/weavon
    rev: v0.2.0
    hooks:
      - id: weavon-lint
      - id: weavon-fmt
```

`weavon-lint` checks Markdown, reStructuredText, Org, HTML and LaTeX files. `weavon-fmt` fails when a Markdown file is not in the canonical form. Use `weavon-fmt-write` in place of `weavon-fmt` to format the files in place.

## VS Code

Install the extension from `plugins/vscode`. It adds commands to convert the open document, export a PDF with no TeX, lint the document into the Problems panel, format Markdown, and write a redline against an older file. The [extension README](../plugins/vscode/README.md) has the details.

## Neovim

Add the plugin from `plugins/weavon.nvim` with lazy.nvim. It adds `:WeavonConvert`, `:WeavonPdf`, `:WeavonLint`, `:WeavonFmt` and `:WeavonDiff`, and it shows lint findings as native diagnostics.

```lua
{
  "weavon/weavon",
  config = function(plugin)
    vim.opt.rtp:append(plugin.dir .. "/plugins/weavon.nvim")
    require("weavon").setup({})
  end,
}
```

## Quarto, R Markdown and Make

These tools run a program named `pandoc`. Weavon runs in Pandoc 3.13 mode when you start it with that name, so a link is all you need.

```sh
ln -s "$(command -v weavon)" ~/.local/bin/pandoc
```

Make and plain shell scripts find the link on the PATH. Quarto ships its own Pandoc, so point it at the link with `QUARTO_PANDOC`. R Markdown looks in the folder that `RSTUDIO_PANDOC` names.

```sh
export QUARTO_PANDOC="$HOME/.local/bin/pandoc"
export RSTUDIO_PANDOC="$HOME/.local/bin"
```

The installers make the same link for you with `install.sh --as-pandoc` on Linux and macOS and `install.ps1 -AsPandoc` on Windows.

## Python and pypandoc

Change one import line. The calls stay the same, and the conversion runs in the Python process with no `pandoc` program and no subprocess.

```python
from weavon import compat as pypandoc

html = pypandoc.convert_text("# Hello", "html", format="md")
pypandoc.convert_file("report.md", "docx", outputfile="report.docx")
pypandoc.convert_file("report.md", "pdf", outputfile="report.pdf")
```

`convert_text`, `convert_file` and `get_pandoc_version` match pypandoc, and the output matches Pandoc 3.13. A PDF comes from the built-in engine, so it needs no TeX. The library writes the document body for text formats, so `extra_args` accepts `--pdf-engine=embedded` and, for binary formats such as DOCX, `--standalone`. Any other option raises `CompatError`, which is a `RuntimeError` like the errors of pypandoc. The [Python README](../bindings/python/README.md) shows how to install the package.

## Vite, Rollup and Node.js

Add the plugin to `vite.config.js`. Each Markdown or HTML file that you import becomes an ES module with the HTML, the front matter and the source text.

```js
import { weavonPlugin } from "weavon/vite";

export default { plugins: [weavonPlugin()] };
```

```js
import { html, meta } from "./posts/first.md";

document.querySelector("main").innerHTML = html;
document.title = meta.title;
```

The plugin runs the Weavon WebAssembly module in the build, with no npm dependency. It reads the module from the path in `WEAVON_WASM_PATH`, or from the `wasm` option. The same plugin object works in Rollup. The [Node.js README](../bindings/node/README.md) shows how to get the module and how to use Weavon directly in Node.js.

## Terminal document viewers

Terminal viewers such as `clview` need fast startup and predictable memory so opening a Markdown, Word DOCX, HTML, or LaTeX file feels instant in a pager. On Apple Silicon ARM64, the stripped `weavon` binary starts in 2.65 ms (2.5 MiB peak RSS) and converts a 106 KB DOCX file to Pandoc JSON in 54.65 ms (35.9 MiB peak RSS) or 1 MB of CommonMark to JSON in 28.51 ms (27.1 MiB peak RSS).

Pick the output representation that fits your terminal renderer.

- **Pandoc JSON AST (`-t json`).** Parse once with Weavon and render headings, tables, code blocks, and inline styles directly to ANSI escape sequences in your viewer.
- **Plain text (`-t plain`) or ANSI writer.** Use `-t plain --columns=80` for quick pager previews or pipe into a custom Lua writer (`-t ansi.lua`) when you want styled terminal output without maintaining a separate parser.
- **Clean HTML (`-t html`).** Useful when your viewer wraps an HTML-to-terminal renderer or supports Sixel or Kitty image layouts.

```sh
# Parse DOCX, ODT, EPUB, or LaTeX into a typed Pandoc JSON AST over stdout.
weavon report.docx -t json --sandbox

# Render wrapped plain text sized to the current terminal width.
weavon notes.md -t plain --columns="${COLUMNS:-80}" --sandbox

# Extract clean Markdown from HTML or born-digital PDF for a terminal Markdown viewer.
weavon extract paper.pdf -t markdown
```

For interactive scrolling or multi-file browsing where even 3 ms of subprocess startup matters, link the `weavon` Rust crate directly (enabling only the format feature flags you need, such as `format-markdown` and `format-docx`) or call the `weavon-c` C ABI in process. Every `weavon-c` call runs sandboxed in memory with a 64 MiB buffer limit and spawns no child processes.

## Sandboxed Electron and desktop apps

Desktop apps built on Electron or Tauri (such as `montree`) often export user documents to PDF inside a restricted renderer or utility process with no TeX Live installation, no shell access, and untrusted Markdown input.

Run Weavon in a single process with `--pdf-engine=embedded` and `--sandbox`, and pass an empty `PATH` so the child process cannot launch external tools.

```sh
PATH="" weavon document.md \
  --pdf-engine=embedded \
  --sandbox \
  -V pdf-font=/System/Library/Fonts/PingFang.ttc \
  -o output.pdf
```

Key integration details for sandboxed desktop exports.

- **Zero subprocesses and offline execution.** `--pdf-engine=embedded` renders PDF 1.7, `PDF/A-2u`, and `PDF/UA-1` in pure Rust inside the `weavon` process. It does not invoke TeX, Chromium, or network fetches.
- **Caller-specified fonts and `.ttc` TrueType Collections.** Bundled Croscore Arimo and Cousine subsets cover Latin text out of the box. For CJK or system typography such as macOS `PingFang.ttc`, pass explicit font files via caller CLI variables (`-V pdf-font=/path/to/PingFang.ttc`) or an explicit caller font allowlist rather than shipping multi-megabyte font packs inside your app bundle. TrueType Collection (`.ttc`) containers are parsed directly alongside `.ttf` and `.otf` files. Verify the final caller font allowlist CLI flag name against the upcoming sandbox-font CLI update once merged.
- **Trust boundary between document metadata and caller CLI flags.** Treat YAML front matter inside the user's document as untrusted. Under `--sandbox`, document metadata fields such as `pdf-font` or `pdf-css` must not be allowed to read arbitrary paths from the user's filesystem, while font paths explicitly passed or allowlisted on the command line by the host Electron process remain trusted. Never forward unsanitized user text into `-V` arguments or shell strings. Spawn `weavon` with an argument array (`child_process.execFile`).
- **Deterministic exports.** Pin `SOURCE_DATE_EPOCH` in the child environment when you want identical PDF bytes across repeated exports for caching or snapshot tests.

```js
// Electron main or utility process (no shell, empty PATH, explicit argument array).
import { execFile } from "node:child_process";

export function exportPdf(weavonBin, inputPath, outputPath, fontPath) {
  const args = [
    inputPath,
    "--pdf-engine=embedded",
    "--sandbox",
    "-V",
    `pdf-font=${fontPath}`,
    "-o",
    outputPath,
  ];
  return new Promise((resolve, reject) => {
    execFile(weavonBin, args, { env: { PATH: "", SOURCE_DATE_EPOCH: "1700000000" } }, (err) =>
      err ? reject(err) : resolve(outputPath),
    );
  });
}
```

## Publish a release to the package managers

The Homebrew formula and the Scoop manifest live in `packaging`. After a release, write the version and the checksums of that release into both files.

```sh
gh release download v0.2.0 --pattern SHA256SUMS.txt
python3 packaging/update_manifests.py v0.2.0 SHA256SUMS.txt
```

Then copy `packaging/homebrew/weavon.rb` to the `weavon/homebrew-tap` repository and `packaging/scoop/weavon.json` to the `weavon/scoop-bucket` repository. The container image needs no step, because the Container image workflow builds and pushes it for each tag.

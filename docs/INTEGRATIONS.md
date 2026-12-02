# Integrations

Weavon fits into the tools you already use. Each section below takes one step, and most of them work with no change to your scripts, because Weavon answers to the name `pandoc` and writes the same output as Pandoc 3.13.

## GitHub Actions

Add one step to a workflow. It installs `weavon` on Linux, macOS and Windows runners and puts it on the PATH for the steps that follow.

```yaml
- uses: weavon/weavon@v0.1.0
  with:
    as-pandoc: true
```

With `as-pandoc: true`, the step also puts a `pandoc` command on the PATH that runs Weavon. Your existing Pandoc, Quarto and Make steps then use Weavon with no other change. The `version` input picks a release, for example `v0.1.0` or `latest`. The step sets two outputs, `version` with the installed version and `path` with the full path of the program.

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
    rev: v0.1.0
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

## Publish a release to the package managers

The Homebrew formula and the Scoop manifest live in `packaging`. After a release, write the version and the checksums of that release into both files.

```sh
gh release download v0.1.0 --pattern SHA256SUMS.txt
python3 packaging/update_manifests.py v0.1.0 SHA256SUMS.txt
```

Then copy `packaging/homebrew/weavon.rb` to the `weavon/homebrew-tap` repository and `packaging/scoop/weavon.json` to the `weavon/scoop-bucket` repository. The container image needs no step, because the Container image workflow builds and pushes it for each tag.

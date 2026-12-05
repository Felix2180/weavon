"""The page copy of the Weavon website.

`build_site.py` reads this module. In `answer`, `lede`, FAQ and step text,
`code` in backticks becomes a <code> element in the HTML and plain text in
the JSON-LD. `[[name]]` is a number that `build_site.py` derives from the
receipts. A HowTo step may have a `short` text for the page, and its full
`text` then goes only to the JSON-LD. Section bodies are HTML, and these
markers in a body become a component: `<!--panda-NAME-->`, `<!--icon-NAME-->`,
`<!--rings-->`, `<!--dropin-->`, `<!--compare-->`, `<!--compare-short-->`,
`<!--bars-->`, `<!--svg-efficiency-->`, `<!--svg-coverage-->`,
`<!--svg-speedup-->`, `<!--steps-->` and `<!--install-more-->`. The
homepage sections come from `build_site.py` directly.

The visible copy is short. A paragraph has at most two short sentences, and
cards, tiles, charts, and commands carry the rest. The complete facts stay in
the JSON-LD, `llms.txt`, `llms-full.txt`, and `data/`.

The visible copy follows one punctuation rule. Prose, headings, and labels
use periods, commas, and question marks, and no colons, semicolons, dashes,
or slashes between words. Code, commands, and URLs keep their own syntax.
"""

from __future__ import annotations

import site_data as D
from site_pages_v2 import build_v2_articles


def _code(text: str) -> str:
    """Turns `code` spans of a data string into <code> elements."""
    parts = text.split("`")
    return "".join(f"<code>{part}</code>" if index % 2 else part for index, part in enumerate(parts))


def _tiles(items: list[tuple]) -> str:
    """Stat tiles of (icon, value, label) or (icon, value, label, count_attrs)."""
    cells = []
    for index, item in enumerate(items):
        glyph, value, label = item[0], item[1], item[2]
        attrs = f" {item[3]}" if len(item) > 3 and item[3] else ""
        cells.append(
            f'<li style="--i:{index}"><!--icon-{glyph}-->'
            f'<strong class="metric-value"{attrs}>{value}</strong>'
            f'<span class="metric-label">{_code(label)}</span></li>'
        )
    return f'<ul class="metrics">{"".join(cells)}</ul>'


def _cards(items: list[tuple], klass: str = "features features-compact") -> str:
    """Cards of (icon, title, snippet or None, sentence, link or None)."""
    cells = []
    for index, (glyph, title, snippet, text, href) in enumerate(items):
        heading = f'<a href="{href}">{title}</a>' if href else title
        code = f'<p class="snippet"><code>{snippet}</code></p>' if snippet else ""
        cells.append(f'<li style="--i:{index}"><!--icon-{glyph}--><h3>{heading}</h3>{code}<p>{_code(text)}</p></li>')
    return f'<ul class="{klass}">{"".join(cells)}</ul>'


def _checks(items: list[str]) -> str:
    """A grid of short facts, each with a check mark."""
    cells = "".join(
        f'<li style="--i:{index}"><!--icon-equal-ok--><span>{_code(item)}</span></li>'
        for index, item in enumerate(items)
    )
    return f'<ul class="checks">{cells}</ul>'


def _cmds(items: list[tuple[str, str]]) -> str:
    """Commands or options, each with one short sentence."""
    cells = "".join(
        f'<div style="--i:{index}"><dt><code>{name}</code></dt><dd>{_code(text)}</dd></div>'
        for index, (name, text) in enumerate(items)
    )
    return f'<dl class="cmds">{cells}</dl>'


def _swap(before: tuple[str, str], after: tuple[str, str]) -> str:
    """A before and after pair of command blocks."""
    cells = "".join(
        f'<figure class="swap-{key}"><figcaption>{label}</figcaption><pre><code>{code}</code></pre></figure>'
        for key, (label, code) in (("before", before), ("after", after))
    )
    return f'<div class="swap">{cells}</div>'


def _related(items: list[tuple[str, str, str]]) -> str:
    """Three related guide cards at the end of a guide page."""
    cells = "".join(
        f'<li style="--i:{index}"><a class="related-card" href="{href}">'
        f'<span class="related-title">{title}<!--icon-arrow--></span></a></li>'
        for index, (href, title, _note) in enumerate(items)
    )
    return (
        '<section class="related" id="related" aria-labelledby="related-title">'
        '<h2 id="related-title">Related guides</h2>'
        f'<ul class="related-grid">{cells}</ul>'
        "</section>"
    )


GRAPH_ARTICLE = ["TechArticle", "BreadcrumbList", "FAQPage"]
GRAPH_HOWTO = ["TechArticle", "HowTo", "BreadcrumbList", "FAQPage"]

INSTALL_SH = f"curl -fsSL {D.SITE_URL}/install.sh | sh"
INSTALL_AS_PANDOC = f"curl -fsSL {D.SITE_URL}/install.sh | sh -s -- --as-pandoc"
INSTALL_PS1 = f"irm {D.SITE_URL}/install.ps1 | iex"
INSTALL_PS1_PANDOC = f"& ([scriptblock]::Create((irm {D.SITE_URL}/install.ps1))) -AsPandoc"
CARGO_BINSTALL = f"cargo binstall --git {D.REPO_URL} weavon-cli"
CARGO_BINSTALL_PANDOC = f"{CARGO_BINSTALL} && weavon setup --as-pandoc"
CARGO_INSTALL = f"cargo install --locked --git {D.REPO_URL} weavon-cli"
PANDOC_LINK = 'ln -s "$(command -v weavon)" ~/.local/bin/pandoc'
PYTHON_INSTALL = "pip install weavon"
NODE_INSTALL = "npm install weavon"
BREW_INSTALL = "brew install weavon/tap/weavon"
BREW_INSTALL_PANDOC = f"{BREW_INSTALL} && weavon setup --as-pandoc"
SCOOP_INSTALL = "scoop bucket add weavon https://github.com/weavon/scoop-bucket\nscoop install weavon/weavon"
ACTION_STEP = f"- uses: weavon/weavon@v{D.WEAVON_VERSION}\n  with:\n    as-pandoc: true"
DOCKER_RUN = 'docker run --rm --user "$(id -u):$(id -g)" -v "$PWD:/data" ghcr.io/weavon/weavon notes.md -o notes.pdf --pdf-engine=embedded'
PRE_COMMIT = f"repos:\n  - repo: https://github.com/weavon/weavon\n    rev: v{D.WEAVON_VERSION}\n    hooks:\n      - id: weavon-lint\n      - id: weavon-fmt"
VSCODE_INSTALL = f"cd plugins/vscode\nnpx @vscode/vsce package\ncode --install-extension weavon-{D.WEAVON_VERSION}.vsix"
NEOVIM_SPEC = """{
  "weavon/weavon",
  config = function(plugin)
    vim.opt.rtp:append(plugin.dir .. "/plugins/weavon.nvim")
    require("weavon").setup({})
  end,
}"""

# The install widget: key, tab label, base command, as-pandoc command, note (or None), and OS auto-select.
INSTALL_TABS = [
    ("unix", "Shell", INSTALL_SH, INSTALL_AS_PANDOC, f"Downloads v{D.WEAVON_VERSION}, verifies SHA-256, and installs to `~/.local/bin`.", "unix"),
    ("brew", "Homebrew", BREW_INSTALL, BREW_INSTALL_PANDOC, "Installs from the Weavon tap with bash, zsh, and fish completions.", None),
    ("cargo", "Cargo", CARGO_BINSTALL, CARGO_BINSTALL_PANDOC, "Downloads the prebuilt binary through `cargo-binstall`.", None),
    ("windows", "Windows", INSTALL_PS1, INSTALL_PS1_PANDOC, "Run in PowerShell. Verifies SHA-256 and installs `weavon.exe`.", "windows"),
]

HERO_INSTALL_TABS = INSTALL_TABS

# Extra install commands tucked under the hero "More" disclosure menu.
HERO_INSTALL_MORE = [
    ("Python (ctypes)", PYTHON_INSTALL),
    ("Node.js (WASM)", NODE_INSTALL),
    ("Docker", DOCKER_RUN),
    ("GitHub Actions", f"uses: weavon/weavon@v{D.WEAVON_VERSION}"),
]

# The other install paths on the install page: section id, section title, and
# cards of (id, icon, title, text, command).
INSTALL_MORE = [
    ("packages", "Package managers", [
        ("homebrew", "package", "Homebrew", "Installs from the Weavon tap with bash, zsh, and fish completions.", BREW_INSTALL),
        ("scoop", "windows", "Scoop", "Add the Weavon bucket once, then install on Windows.", SCOOP_INSTALL),
        ("cargo", "package", "Cargo", "Downloads the prebuilt binary. Use `cargo install --locked` to build from source.", CARGO_BINSTALL),
    ]),
    ("ci", "CI and editors", [
        ("github-action", "actions", "GitHub Actions", "Installs Weavon on each runner. `as-pandoc: true` routes Pandoc steps to it.", ACTION_STEP),
        ("docker", "container", "Docker", "Writes PDF with no TeX. Mount your folder at `/data`.", DOCKER_RUN),
        ("pre-commit", "commit", "pre-commit", "Runs `weavon` from PATH with no Python or Node setup.", PRE_COMMIT),
        ("vscode", "editor", "VS Code", "Converts files, exports PDF with no TeX, and reports lint findings via `weavon lsp`.", VSCODE_INSTALL),
        ("neovim", "editor", "Neovim", "Adds `:WeavonConvert`, `:WeavonPdf`, `:WeavonLint`, and `:WeavonDiff` via lazy.nvim.", NEOVIM_SPEC),
    ]),
    ("bindings", "Bindings", [
        ("python", "python", "Python", "Installs the `libweavon_c` wheel (`ctypes`) with a `pypandoc` compat module. Optional zero-copy PyO3 bindings build from source.", PYTHON_INSTALL),
        ("node", "node", "Node.js", "Installs the WebAssembly package with TypeScript AST types and Vite plugin. Optional N-API native bindings build from source.", NODE_INSTALL),
    ]),
]

# --------------------------------------------------------------------------
# Overview

INDEX = {
    "title": "Weavon, Pandoc 3.13 compatible document converter in Rust",
    "description": "Weavon 0.2.0 is a Pandoc 3.13 compatible document converter in Rust. 15.3x to 49.7x faster, 9.26 MB binary, 99.93% parity, embedded PDF, MCP, and LSP.",
    "h1": "Pandoc 3.13 output,<br>[[speed_min]]× to [[speed_max]]× faster.",
    "lede": "Weavon is an independent document converter in Rust. It matches Pandoc 3.13 in [[units_pass]] of [[units_total]] test units and writes PDF without TeX.",
    "faqs": [
        ("What is Weavon?", "Weavon is an independent Rust converter compatible with Pandoc 3.13 under MIT or Apache-2.0. It owes its design to John MacFarlane and the Pandoc contributors, and is not affiliated with or endorsed by Pandoc."),
        ("How was Weavon built?", "Weavon was built with AI coding tools against the Pandoc manual and Pandoc 3.13 as a black-box oracle. The repository holds no Pandoc Haskell source or tests, and tracks permissively licensed companion libraries in `THIRD_PARTY_NOTICES.md`."),
        ("Can Weavon replace Pandoc in existing scripts?", "Yes. Run it as `pandoc` or pass `--compat=pandoc-3.13`, and [[units_pass]] of [[units_total]] conformance units match Pandoc 3.13 output, warnings, and exit codes."),
        ("How fast is Weavon compared with Pandoc and Carta?", "On quiet Apple Silicon medians (1 MB text and JSON, 106 KB DOCX), Weavon 0.2.0 is [[speed_span]] faster than Pandoc 3.13 with 5.6 to 19.2 times lower peak RSS. It beats Carta on 9 of 11 workloads and lowers memory on all 11."),
        ("Does Weavon need TeX to write a PDF?", "No. `--pdf-engine=embedded` writes PDF 1.7, PDF/A-2u, and PDF/UA-1 with bundled Croscore Arimo and Cousine fonts, presets, and SVG vectors, while CJK and Arabic use `weavon setup --fonts`."),
        ("What did Weavon 0.2.0 add beyond conversion?", "Version 0.2.0 adds lossless DOCX and PPTX round-trip, sandboxed `.wasm` filters, Python `ctypes` wheels (optional PyO3) and Node.js WebAssembly (optional N-API), `weavon mcp`, `weavon lsp`, `weavon preview`, `weavon extract`, `weavon redact`, `weavon git-setup`, and 6 project templates."),
        ("Where does the output differ from Pandoc?", "46 conformance units differ on purpose because of GPL data files or oracle crashes, and so do 15 units of the full server matrix. Weavon ships its own citation style, office styles, and EPUB stylesheet."),
    ],
}

# --------------------------------------------------------------------------
# Existing spoke pages (canonical URLs preserved, refreshed for v0.2.0)

BETTER_PANDOC = {
    "title": "Native document workflows in Weavon",
    "description": "Weavon 0.2.0 keeps the Pandoc 3.13 CLI and adds multi-target books, live CSV includes, semantic diff, extract, redact, MCP, LSP, WASM filters, and embedded PDF.",
    "h1": "Native workflows for daily document work",
    "crumb": "Native workflows",
    "graph": GRAPH_HOWTO,
    "art": "diff",
    "answer": "Weavon 0.2.0 keeps the Pandoc 3.13 command line and adds multi-target books, `weavon extract`, `weavon redact`, `weavon mcp`, `weavon lsp`, and embedded PDF.",
    "body": f"""<section id="compat" aria-labelledby="compat-title">
<h2 id="compat-title">Keep every Pandoc command</h2>
<p class="prose">Weavon reads the same 52 input formats and writes the same 77 output formats. Compat mode turns every native feature off so your output stays untouched.</p>
{_checks(["Lua 5.4, JSON, and sandboxed `.wasm` filters", "Templates and defaults files", "`--citeproc` and CSL 1.0.2 styles", "[[units_pct]] of conformance units equal"])}
</section>
<section id="workflows" aria-labelledby="workflows-title">
<h2 id="workflows-title">Built-in workflows beyond single files</h2>
{_cards([
    ("folders", "Project templates", "weavon init --template book", "Six built-in scaffolds for `paper`, `resume`, `book`, `slides`, `invoice`, and `report`.", None),
    ("layers", "Multi-target books", "weavon build -j 8", "Builds `pdf`, `epub`, `docx`, `html`, and `search.json` in parallel with live CSV, TSV, XLSX, and JSON `x_include`.", None),
    ("watch", "Hot-reload preview", "weavon preview notes.md --open", "Updates HTML, slides, or PDF live in your browser on every edit.", "./weavon-lsp.html"),
    ("diff", "Lossless Office diff", "weavon diff OLD NEW", "Lossless DOCX and PPTX round-trip, `--track-changes=accept|reject|all`, and PDF redlines.", "./docx-diff-tracked-changes.html"),
    ("shield", "Extract and redact", "weavon redact doc.docx", "Extracts docs, URLs, and OCR PDFs, and scrubs PII, secrets, and EXIF, PNG, or GIF metadata.", "./markitdown-alternative.html"),
    ("plug", "MCP and LSP servers", "weavon mcp / weavon lsp", "Exposes eight document tools to AI agents and real-time diagnostics to editors.", "./weavon-mcp.html"),
], "features bento")}
</section>
<section id="quality" aria-labelledby="quality-title">
<h2 id="quality-title">Quality checks and authoring tools</h2>
{_cmds([
    ("weavon lint", "Checks 10 accessibility and DocOps rules and writes SARIF 2.1.0."),
    ("weavon fmt", "Formats Markdown and refuses any change to the document tree."),
    ("weavon git-setup", "Configures Git textconv diffs for Word, PowerPoint, and PDF files."),
    ("x_crossref and x_diagrams", "Numbers figures and tables and draws Mermaid, DOT, and D2 as pure-Rust SVG."),
    ("--filter FILE.wasm", "Runs sandboxed WebAssembly filters with fuel, memory, and table budgets."),
    ("SOURCE_DATE_EPOCH", "Makes DOCX, EPUB, ODT, PPTX, and embedded PDF output byte-identical."),
])}
</section>
<section id="safety" aria-labelledby="safety-title">
<h2 id="safety-title">Safer with untrusted input</h2>
<p class="prose">47 of 50 crates forbid <code>unsafe_code</code>, and readers stop at depth, size, table, and archive limits. <code>--sandbox</code> restricts file and network access, as in Pandoc.</p>
</section>
<section id="try" aria-labelledby="try-title">
<h2 id="try-title">Try native mode</h2>
<!--steps-->
</section>
{_related([
    ("./weavon-mcp.html", "Weavon MCP server", "Give AI coding agents eight sandboxed document tools."),
    ("./weavon-lsp.html", "Weavon LSP and preview", "Editor diagnostics, outline, hover, and live browser preview."),
    ("./docx-diff-tracked-changes.html", "Word DOCX diff", "Compare versions and export native tracked changes."),
])}""",
    "howto": {
        "name": "Try the native workflows of Weavon",
        "description": "Install Weavon, scaffold a book or report template, and try semantic diff and CI lint.",
        "time": "PT5M",
        "tools": ["A terminal"],
        "steps": [
            {"id": "step-install", "name": "Install Weavon", "text": "Install the prebuilt command-line program with the one-line installer.", "code": INSTALL_SH},
            {"id": "step-init", "name": "Scaffold a starter project", "text": "Pick one of the six built-in templates such as `report`, `book`, or `resume`.", "code": "weavon init --template report --dir ./quarterly"},
            {"id": "step-diff", "name": "Compare two versions", "text": "Write the changes between two documents as Word tracked changes.", "code": 'weavon diff contract-v1.docx contract-v2.docx --author "Legal" -o redline.docx'},
            {"id": "step-lint", "name": "Check documents in CI", "text": "Write a SARIF 2.1.0 log that code review tools can show.", "code": "weavon lint docs/*.md --diagnostics=sarif > lint.sarif"},
        ],
    },
    "faqs": [
        ("What does native mode add to the Pandoc command line?", "Native mode adds `weavon init --template`, multi-target `weavon build`, `weavon preview`, `weavon extract`, `weavon redact`, `weavon git-setup`, `weavon mcp`, `weavon lsp`, sandboxed `.wasm` filters, and embedded PDF."),
        ("Do native features change Pandoc compatibility?", "No, because native features switch off in compat mode. Run the binary as `pandoc` or pass `--compat=pandoc-3.13` to match Pandoc 3.13."),
        ("What is a native extension?", "A native extension uses the prefix `x_`, such as `x_crossref`, `x_diagrams`, or `x_include`. Pandoc has no extension with that prefix, so names never conflict."),
        ("Can Weavon include live spreadsheet data in books?", "Yes. `x_include` imports live CSV, TSV, XLSX, and JSON tables directly into multi-target book and report builds."),
        ("How does Weavon check documents in CI?", "`weavon lint` checks 10 accessibility and DocOps rules and writes SARIF 2.1.0. `weavon fmt --check` fails when a Markdown file needs formatting."),
        ("Is Weavon safe for untrusted input?", "Readers enforce depth, size, table, and archive limits and never panic. The HTML writer is not a sanitizer, so raw HTML in the input passes through as in Pandoc."),
    ],
}

PANDOC_REPLACEMENT = {
    "title": "Migrate from Pandoc to Weavon without changing scripts",
    "description": "Replace Pandoc with Weavon 0.2.0 and keep your scripts. Link pandoc to weavon and it runs in Pandoc 3.13 compat mode with the same options and output.",
    "h1": "Replace Pandoc without changing your scripts",
    "crumb": "Migration guide",
    "graph": GRAPH_ARTICLE,
    "art": "terminal",
    "answer": "Install Weavon with `--as-pandoc` or run `weavon setup --as-pandoc`, and your scripts, Makefiles, and Lua filters run unchanged.",
    "body": f"""<section id="drop-in" aria-labelledby="drop-in-title">
<h2 id="drop-in-title">One install, same commands</h2>
<!--dropin-->
</section>
<section id="how" aria-labelledby="how-title">
<h2 id="how-title">How compat mode activates</h2>
<p class="prose">Under the name <code>pandoc</code>, or with <code>--compat=pandoc-3.13</code>, Weavon behaves as Pandoc 3.13. It reads no extra config file and makes no extra network request.</p>
{_swap(("Link pandoc to Weavon", "weavon setup --as-pandoc"), ("Verify the link", f"pandoc --version\npandoc {D.PANDOC_VERSION}\nWeavon {D.WEAVON_VERSION} (compatible with Pandoc {D.PANDOC_VERSION})"))}
</section>
<section id="same" aria-labelledby="same-title">
<h2 id="same-title">What stays the same</h2>
{_checks([
    "52 input and 77 output formats",
    "All 90 extensions",
    "Lua 5.4 filters with LPeg 1.1.0",
    "JSON filters with `--filter`",
    "Templates and defaults files",
    "`--citeproc` with CSL 1.0.2",
    "15 engines for `--pdf-engine`",
    "`pandoc-server` and its CGI mode",
])}
</section>
<section id="parity" aria-labelledby="parity-title">
<h2 id="parity-title">Measured parity</h2>
{_tiles([
    ("equal-ok", "[[units_pct]]", "Conformance units equal"),
    ("check", "2,228 of 2,231", "Pandoc tests pass"),
    ("book", "690 of 690", "Real documents equal"),
    ("server", "[[server_pct]]", "Server units equal"),
])}
<p><a class="text-link" href="./dashboard.html">Check every format and option<!--icon-arrow--></a></p>
</section>
<section id="differences" aria-labelledby="differences-title">
<h2 id="differences-title">Where the output can differ</h2>
<p class="prose">Some Pandoc data files are GPL text, so Weavon ships its own citation style, office styles, EPUB stylesheet, and translated labels.</p>
<p class="prose small muted">Weavon defaults to MathML for HTML math to match Pandoc 3.11 through 3.13. Pass <code>--math-method=plain</code> to Weavon for legacy <code>&lt;span&gt;</code> math when comparing against Pandoc 3.10 or earlier.</p>
<details class="fold"><summary>Every user-visible difference and workaround</summary>
<div class="table-scroll"><table id="replacement-differences"><caption class="sr-only">Differences from Pandoc 3.13, and what to do about each one.</caption>
<thead><tr><th scope="col">Area</th><th scope="col">Difference</th><th scope="col">What to do</th></tr></thead>
<tbody>{"".join(f'<tr><th scope="row">{_code(a)}</th><td>{_code(b)}</td><td>{_code(c)}</td></tr>' for a, b, c in D.DIFFERENCES)}</tbody></table></div>
</details>
</section>
{_related([
    ("./pandoc-rust.html", "Pandoc in Rust", "How Weavon compiles Pandoc 3.13 parity into one 9.26 MB binary."),
    ("./pandoc-lua-filters-rust.html", "Lua filters in Rust", "Run all 468 Pandoc Lua 5.4 APIs with bundled LPeg."),
    ("./install.html", "Install Weavon", "One-line installers, Homebrew, Scoop, Docker, and GitHub Actions."),
])}""",
    "faqs": [
        ("How do I switch a machine from Pandoc to Weavon?", "Install Weavon with `--as-pandoc`, or run `weavon setup --as-pandoc`. Under the name `pandoc`, Weavon runs in Pandoc 3.13 mode."),
        ("What does pandoc --version print after switching?", "The first line is `pandoc 3.13`, and the second line names Weavon."),
        ("Do existing Lua filters still work?", "Yes. Weavon bundles Lua 5.4.8 and LPeg 1.1.0, and all 468 Pandoc 3.13 Lua API names match."),
        ("Does compat mode make network requests?", "Compat mode reads no configuration file and makes no network request that Pandoc would not make."),
        ("Where can the output differ from Pandoc?", "It can differ in the default citation style, office reference styles, EPUB stylesheet, and some translated labels, because Pandoc ships GPL data files."),
        ("Does Weavon replace pandoc-server too?", "Yes, run `weavon server` or invoke the binary as `pandoc-server` or `pandoc-server.cgi`. [[server_equal]] of [[server_total]] server matrix units match ([[server_pct]])."),
    ],
}

FASTER_PANDOC = {
    "title": "Weavon performance, speed, and memory results",
    "description": "Weavon 0.2.0 converts 1 MB documents [[speed_span]] faster than Pandoc 3.13 on quiet Apple Silicon ARM64 with 5.6x to 19.2x lower peak memory.",
    "h1": "The same conversions in a fraction of the time",
    "crumb": "Performance",
    "graph": GRAPH_HOWTO,
    "art": "speed",
    "answer": "On quiet Apple Silicon ARM64 medians, Weavon 0.2.0 is [[speed_span]] faster than Pandoc 3.13 and uses 5.6 to 19.2 times lower peak RSS while writing identical bytes.",
    "body": f"""<section id="memory" aria-labelledby="memory-title">
<h2 id="memory-title">Less time, memory, and disk</h2>
{_tiles([
    ("gauge", "44.82 ms", "1 MB Markdown no highlight, Pandoc needs 2,227.26 ms"),
    ("memory", "20.0 MiB", "1 MB HTML to JSON RSS, Pandoc needs 383.2 MiB"),
    ("size", "[[weavon_mb]]", "Stripped ARM64 binary, 120.7 KB smaller than v0.1.0"),
    ("layers", "1.64 s", "690 documents, Pandoc needs 34.00 s"),
])}
</section>
<section id="results" aria-labelledby="results-title">
<h2 id="results-title">Wall time on 1 MB text and 106 KB DOCX</h2>
<p class="prose">Each bar shows the quiet Apple Silicon ARM64 median for Weavon 0.2.0 against Pandoc 3.13, with byte-equal output in all 11 workloads.</p>
<!--bars-->
</section>
<section id="why" aria-labelledby="why-title">
<h2 id="why-title">Why it runs faster</h2>
{_cards([
    ("terminal", "Single dylib startup", None, "A stripped 9.26 MB Rust binary links only `/usr/lib/libSystem.B.dylib` and starts in 2.65 ms.", None),
    ("package", "Deferred data", None, "Abbreviations, translations, and all 194 syntax tables unpack only when needed.", None),
    ("code", "In-process bindings", None, "Python ctypes wheels (optional PyO3), Node.js WebAssembly (optional N-API), and browser WASM skip subprocess startup.", "./pandoc-python-node-bindings.html"),
    ("layers", "Parallel batches", None, "690 conversions across 4 jobs finish in 1.64 s compared with 34.00 s.", "./better-pandoc.html#workflows"),
])}
</section>
<section id="honest" aria-labelledby="honest-title">
<h2 id="honest-title">What the numbers do not hide</h2>
<ul class="caveats">
<li>All numbers come from one quiet Apple Silicon macOS machine, so results on other CPUs will vary.</li>
<li>Weavon 0.2.0 beats Carta 0.0.16 on 9 of 11 workloads and lowers peak RSS on all 11 of 11, while Carta is 1.2 to 3.0 ms faster on highlighted JSON to HTML and JSON to LaTeX because <code>weavon-highlight</code> compiles with <code>opt-level = "z"</code> for binary size.</li>
<li>On cold start (<code>--version</code>), ferrodoc 1.0.1 runs in 2.20 ms compared with 2.65 ms for Weavon because ferrodoc omits the LaTeX reader, Lua 5.4.8, citeproc, PDF, Office, and the HTTP server.</li>
</ul>
<p><a class="text-link" href="./benchmarks.html#compare">Inspect the full multi-tool charts<!--icon-arrow--></a></p>
</section>
<section id="measure" aria-labelledby="measure-title">
<h2 id="measure-title">Measure Weavon on your machine</h2>
<!--steps-->
</section>
{_related([
    ("./benchmarks.html", "Full benchmarks", "Interactive charts, SVG plots, and raw JSON data."),
    ("./weavon-vs-carta.html", "Weavon vs Carta", "Head-to-head table with Carta 0.0.16 across all 11 cases."),
    ("./pandoc-python-node-bindings.html", "Python and Node bindings", "Skip process startup with in-process Python and Node.js bindings."),
])}""",
    "howto": {
        "name": "Measure Weavon against Pandoc on your computer",
        "description": "Build the size-optimized program and compare it with your Pandoc, using the benchmark tool of the repository.",
        "time": "PT15M",
        "tools": ["Rust 1.99 or later", "Python 3.11 or later", "Pandoc 3.13"],
        "steps": [
            {"id": "step-clone", "name": "Get the source", "text": "Clone the repository and go into its folder.", "code": f"git clone {D.REPO_URL}\ncd weavon"},
            {"id": "step-build", "name": "Build the measured program", "text": "Build the `dist` profile, which the published numbers use.", "code": "cargo build --profile dist -p weavon-cli"},
            {"id": "step-run", "name": "Run the comparison", "text": "Run each benchmark 15 times for each program, in alternating order.", "code": 'python3 tools/bench/run.py --program target/dist/weavon \\\n  --compare "$(command -v pandoc)" --runs 15 --out bench.json'},
            {"id": "step-read", "name": "Read the result", "text": "Each comparison row in `bench.json` has the ratio, its bounds, the verdict, and `same_output`."},
        ],
    },
    "faqs": [
        ("How much faster is Weavon than Pandoc?", "On Apple Silicon medians (1 MB text and JSON, 106 KB DOCX), Weavon 0.2.0 is [[speed_span]] faster than Pandoc 3.13. Markdown to HTML without highlighting takes 44.82 ms vs 2,227.26 ms."),
        ("Why is Weavon faster than Pandoc?", "Weavon starts in 2.65 ms compared with 29.94 ms for Pandoc 3.13, defers abbreviations, translations, and syntax tables until needed, and runs batch builds in parallel."),
        ("Does Weavon use less memory than Pandoc?", "Yes, by 5.6 to 19.2 times across the 11 quiet Apple Silicon benchmarks. Peak RSS stays between 9.3 MiB and 35.9 MiB compared with 141.4 MiB to 463.2 MiB for Pandoc 3.13."),
        ("Is the output identical when Weavon is faster?", "Yes. In all [[cases]] timed cases, `--compat=pandoc-3.13` produces the exact same bytes as Pandoc 3.13."),
        ("Where is Carta faster than Weavon 0.2.0?", "Carta 0.0.16 is 3.02 ms faster on highlighted `json-html` (10.93 vs 13.95 ms, skipping MathML by default) and 1.20 ms faster on highlighted `json-latex` (13.21 vs 14.41 ms) because `weavon-highlight` compiles with `opt-level = \"z\"` for size."),
        ("How does Weavon 0.2.0 compare with v0.1.0?", "Version 0.2.0 cuts the stripped binary by 120.7 KB to 9.26 MB, speeds up CommonMark to JSON from 49.37 ms to 28.51 ms, and cuts LaTeX to JSON peak RSS from 36.5 MiB to 27.3 MiB."),
    ],
}

BEST_ALTERNATIVE = {
    "title": "How to choose a document converter alternative to Pandoc",
    "description": "Compare Pandoc alternatives by output parity, format coverage, speed, licence, PDF without TeX, and embedding, and see where Weavon fits.",
    "h1": "Choose a document converter by the output you need",
    "crumb": "Alternatives",
    "graph": ["TechArticle", "ItemList", "BreadcrumbList", "FAQPage"],
    "art": "docs",
    "answer": "If you need Pandoc 3.13 parity, a [[weavon_mb]] binary, and PDF without TeX, Weavon is the closest match.",
    "body": f"""<section id="criteria" aria-labelledby="criteria-title">
<h2 id="criteria-title">Questions to ask first</h2>
{_cards([
    ("equal", "Must the output match Pandoc?", None, "One changed byte can break downstream scripts and snapshot tests.", None),
    ("layers", "Which formats do you need?", None, "Pandoc reads 52 formats and writes 77. Single-format libraries cover one pair.", None),
    ("filter", "Do you run filters?", None, "Lua, JSON, and sandboxed WebAssembly filters operate on the Pandoc AST.", "./pandoc-lua-filters-rust.html"),
    ("shield", "Which licence can you ship?", None, "Pandoc is GPL, while some products require MIT or Apache-2.0.", None),
    ("pdf", "Can you install TeX?", None, "LaTeX PDF pipelines pull in gigabytes of TeX Live packages.", "./markdown-to-pdf-without-latex.html"),
    ("server", "Where does the code run?", None, "CLI, library, HTTP server, MCP, LSP, Python, Node.js, or browser WebAssembly.", "./pandoc-wasm-browser.html"),
], "features bento")}
</section>
<section id="fit" aria-labelledby="fit-title">
<h2 id="fit-title">Where Weavon fits</h2>
<div class="table-scroll"><table id="alternative-fit"><caption class="sr-only">Weavon 0.2.0 against the questions above.</caption>
<thead><tr><th scope="col">Question</th><th scope="col">Weavon 0.2.0</th></tr></thead>
<tbody>
<tr><th scope="row">Output parity</th><td>[[units_pass]] of [[units_total]] conformance units equal to Pandoc 3.13 ([[units_pct]])</td></tr>
<tr><th scope="row">Formats</th><td>[[in_pass]] of [[in_total]] input formats, [[out_pass]] of [[out_total]] output formats, and 194 of 194 highlight languages</td></tr>
<tr><th scope="row">Filters</th><td>Lua 5.4 with LPeg 1.1.0, sandboxed `.wasm` filters, and JSON filters</td></tr>
<tr><th scope="row">Licence</th><td>MIT or Apache-2.0, at your option</td></tr>
<tr><th scope="row">PDF without TeX</th><td><code>--pdf-engine=embedded</code> with bundled Croscore fonts, presets, SVG vectors, PDF/A-2u, and PDF/UA-1</td></tr>
<tr><th scope="row">Where it runs</th><td>CLI, Rust crate, C ABI, Python (ctypes and optional PyO3), Node.js (WASM and optional N-API), browser WebAssembly, HTTP, MCP, and LSP</td></tr>
</tbody></table></div>
</section>
<section id="not-fit" aria-labelledby="not-fit-title">
<h2 id="not-fit-title">When another tool fits better</h2>
<ul class="caveats">
<li>You require the exact GPL Pandoc data files such as <code>default.csl</code> without passing <code>--csl</code>.</li>
<li>You want built-in Python vision or audio plugins, where <a href="./markitdown-alternative.html">MarkItDown</a> fits better.</li>
<li>You only convert Markdown to HTML and want a single-format library with no Pandoc AST.</li>
</ul>
</section>
{_related([
    ("./pandoc-vs-weavon.html", "Compare tools", "Side-by-side table of Pandoc 3.13 and Weavon."),
    ("./weavon-vs-carta.html", "Weavon vs Carta", "Head-to-head comparison against Carta 0.0.16."),
    ("./weavon-vs-ferrodoc.html", "Weavon vs ferrodoc", "Compare Weavon against the smaller ferrodoc binary."),
])}""",
    "faqs": [
        ("How should I pick a Pandoc alternative?", "Start with output parity and format count. Weavon matches 99.93% of Pandoc 3.13 conformance units across 129 formats, while single-pair Markdown libraries can be smaller when you only need HTML."),
        ("Which converter keeps existing Pandoc scripts working?", "Weavon accepts the Pandoc 3.13 CLI, Lua filters, JSON filters, defaults files, and templates. Single-format converters do not accept the Pandoc CLI."),
        ("What licence does Weavon use?", "Weavon is free software under the MIT licence or the Apache License 2.0, at your option."),
        ("Can I embed Weavon inside Python or Node without a subprocess?", "Yes. Weavon 0.2.0 ships prebuilt Python `ctypes` wheels (with an optional PyO3 build from source) and bundled Node.js WebAssembly (with an optional N-API build from source), plus a Rust crate and C ABI."),
        ("Which converter writes PDF without TeX?", "Weavon writes PDF 1.7, PDF/A-2u, and PDF/UA-1 with `--pdf-engine=embedded`, bundled Croscore fonts, and optional `weavon setup --fonts` packs, and calls all 15 external Pandoc engines when needed."),
        ("What should I verify before switching?", "Convert your own corpus with both programs, compare the bytes with `cmp`, and review the compatibility report for partial items and default data file differences."),
    ],
}

VERSUS = {
    "title": "Pandoc vs Weavon side-by-side comparison",
    "description": "Pandoc 3.13, Weavon 0.2.0, Carta, and ferrodoc compared on formats, output parity, speed, memory, binary size, licence, PDF engines, filters, and embedding.",
    "h1": "Pandoc and Weavon, side by side",
    "crumb": "Compare tools",
    "graph": GRAPH_ARTICLE,
    "art": "speed",
    "answer": "Both accept the same command line and write the same bytes for most documents, and Weavon 0.2.0 ships as one [[weavon_mb]] stripped Rust binary.",
    "body": f"""<section id="chart" aria-labelledby="chart-title">
<h2 id="chart-title">Speed, memory, size, and parity</h2>
<p class="prose">Weavon 0.2.0 is [[speed_span]] faster than Pandoc 3.13, uses 5.6 to 19.2 times lower peak RSS, and matches Pandoc bytes in all [[cases]] cases.</p>
<!--compare-short-->
<!--svg-efficiency-->
</section>
<section id="table" aria-labelledby="table-title">
<h2 id="table-title">Feature comparison</h2>
<div class="table-scroll"><table id="versus-table"><caption class="sr-only">Pandoc 3.13 and Weavon [[weavon_version]], with quiet Apple Silicon ARM64 medians.</caption>
<thead><tr><th scope="col">Item</th><th scope="col">Pandoc 3.13</th><th scope="col">Weavon 0.2.0</th></tr></thead>
<tbody>
<tr><th scope="row">Language</th><td>Haskell</td><td>Rust (47 of 50 crates forbid <code>unsafe_code</code>)</td></tr>
<tr><th scope="row">Licence</th><td>GPL</td><td>MIT or Apache-2.0</td></tr>
<tr><th scope="row">Input formats</th><td>52</td><td>52 ([[in_pass]] pass, 2 partial)</td></tr>
<tr><th scope="row">Output formats</th><td>77</td><td>77 ([[out_pass]] pass, 1 partial, PDF not compared)</td></tr>
<tr><th scope="row">Output parity</th><td>Reference</td><td>[[units_pass]] of [[units_total]] units equal ([[units_pct]])</td></tr>
<tr><th scope="row">Stripped binary size</th><td>195.35 MB (186.30 MiB)</td><td>9.26 MB (8.83 MiB, 1 macOS dylib), 21.1x smaller</td></tr>
<tr><th scope="row">Cold start</th><td>29.94 ms, 36.7 MiB</td><td>2.65 ms, 2.5 MiB</td></tr>
<tr><th scope="row">Markdown to HTML, 1 MB</th><td>2,300.01 ms, 262.2 MiB</td><td>62.61 ms, 29.3 MiB (36.7x faster)</td></tr>
<tr><th scope="row">Markdown to HTML, no highlight</th><td>2,227.26 ms, 249.5 MiB</td><td>44.82 ms, 28.2 MiB (49.7x faster)</td></tr>
<tr><th scope="row">DOCX (106 KB) to JSON</th><td>1,805.26 ms, 463.2 MiB</td><td>54.65 ms, 35.9 MiB (33.0x faster)</td></tr>
<tr><th scope="row">Filters</th><td>Lua 5.4 and JSON</td><td>Lua 5.4 (468 of 468 APIs), JSON, and sandboxed <code>.wasm</code> filters</td></tr>
<tr><th scope="row">PDF</th><td>15 external engines</td><td>The same 15 engines, plus <code>--pdf-engine=embedded</code></td></tr>
<tr><th scope="row">Highlighting</th><td>194 built-in languages</td><td>194 built-in languages (62 KDE plus Alerts helper, 132 written for Weavon)</td></tr>
<tr><th scope="row">Servers and editors</th><td><code>pandoc-server</code></td><td><code>weavon server</code> (sandboxed Lua), <code>weavon mcp</code>, <code>weavon lsp</code>, <code>weavon preview</code></td></tr>
<tr><th scope="row">Browser and bindings</th><td>No official WASM or native bindings</td><td>WebAssembly (1.86 MiB gz core), Python ctypes (optional PyO3), Node.js WASM (optional N-API)</td></tr>
<tr><th scope="row">Workflows</th><td>Single-file conversion</td><td><code>diff</code>, <code>chunk</code>, <code>extract</code>, <code>redact</code>, <code>lint</code>, <code>git-setup</code>, <code>init --template</code></td></tr>
</tbody></table></div>
<p class="prose small muted">Weavon defaults to MathML for HTML math to match Pandoc 3.11 through 3.13. Pass <code>--math-method=plain</code> to Weavon for legacy <code>&lt;span&gt;</code> math when comparing with Pandoc 3.10 or earlier.</p>
</section>
<section id="rust-converters" aria-labelledby="rust-converters-title">
<h2 id="rust-converters-title">Weavon, Carta, and ferrodoc at a glance</h2>
<p class="prose">Measured on quiet Apple Silicon ARM64 medians across 11 conversions. Read the full <a href="./weavon-vs-carta.html">Carta comparison</a> or <a href="./weavon-vs-ferrodoc.html">ferrodoc comparison</a> for per-workload notes.</p>
<div class="table-scroll"><table id="rust-versus-table"><caption class="sr-only">Quiet Apple Silicon comparison of Weavon 0.2.0, Carta 0.0.16, and ferrodoc 1.0.1 against Pandoc 3.13.</caption>
<thead><tr><th scope="col">Metric</th><th scope="col">Weavon 0.2.0</th><th scope="col">Carta 0.0.16</th><th scope="col">ferrodoc 1.0.1</th></tr></thead>
<tbody>
<tr><th scope="row">Byte-equal to Pandoc 3.13</th><td>11 of 11 cases</td><td>4 of 11 default</td><td>3 of 6 measured (no LaTeX reader)</td></tr>
<tr><th scope="row">Speed</th><td>Fastest on 9 of 11 vs Carta, 6 of 6 vs ferrodoc</td><td>1.2 to 3.0 ms faster on highlighted json-html and json-latex</td><td>1.15x to 3.11x slower on 6 measured cases</td></tr>
<tr><th scope="row">Peak RSS</th><td>Lowest on 11 of 11 vs Carta, 6 of 6 vs ferrodoc</td><td>1.08x to 3.35x higher than Weavon</td><td>1.05x to 1.75x higher than Weavon</td></tr>
<tr><th scope="row">Stripped binary size</th><td>9.26 MB self-contained</td><td>11.52 MB binary (16.37 MB with syntax folder)</td><td>4.92 MB (omits LaTeX reader, Lua, citeproc, Office, PDF, server)</td></tr>
<tr><th scope="row">Cold start (--version)</th><td>2.65 ms, 2.5 MiB</td><td>2.74 ms, 3.4 MiB</td><td>2.20 ms, 2.3 MiB</td></tr>
</tbody></table></div>
</section>
<section id="choose" aria-labelledby="choose-title">
<h2 id="choose-title">Which one to use</h2>
<div class="choose">
<div class="choose-card"><h3>Use Weavon for</h3>{_checks(["The Pandoc command line 15.3x to 49.7x faster", "Lower memory and a 9.26 MB binary", "All 194 built-in highlight languages", "MIT or Apache-2.0 licensing", "Embedded PDF, MCP, LSP, and native bindings"])}</div>
<div class="choose-card"><h3>Use Pandoc for</h3>{_checks(["The exact GPL Pandoc data files", "Built-in translations matching Pandoc's GPL files", "The Haskell reference implementation itself"])}</div>
</div>
<p class="prose">You can install both side by side and run <code>weavon setup --as-pandoc</code> only when you want Weavon to take over.</p>
</section>
{_related([
    ("./benchmarks.html", "Benchmarks", "Full Apple Silicon tables, competitor runs, and SVG plots."),
    ("./weavon-vs-carta.html", "Weavon vs Carta", "Detailed 11-case comparison against Carta 0.0.16."),
    ("./pandoc-rust.html", "Pandoc in Rust", "Why Weavon ships as one self-contained Rust binary."),
])}""",
    "faqs": [
        ("What is the main difference between Pandoc and Weavon?", "Pandoc is written in Haskell under the GPL. Weavon is an independent Rust implementation under MIT or Apache-2.0, built with AI coding tools against the Pandoc manual and black-box oracle tests."),
        ("Which formats do Pandoc and Weavon support?", "Both cover the 52 input formats and 77 output formats of Pandoc 3.13. Weavon passes 50 input and 75 output formats in full, with JSON reader, JSON writer, and mdoc reader partial."),
        ("Which program is faster?", "Weavon. Across 11 workloads (1 MB text and JSON, 106 KB DOCX), it is [[speed_span]] faster in median wall time, starting in 2.65 ms compared with 29.94 ms for Pandoc 3.13."),
        ("Which program is smaller?", "Weavon. The stripped ARM64 dist binary is 9.26 MB (8.83 MiB), which is 21.1 times smaller than Pandoc 3.13 (195.35 MB) and 120.7 KB smaller than Weavon 0.1.0."),
        ("What does Pandoc include that Weavon omits?", "Pandoc ships its own GPL data files such as `default.csl`, office reference documents, `epub.css`, and translation files. Weavon ships its own replacements for them and highlights all 194 Pandoc 3.13 languages."),
        ("Can I keep Pandoc and Weavon on one machine?", "Yes. Install Weavon as `weavon` while keeping `pandoc`, and run `weavon setup --as-pandoc` only when you are ready."),
    ],
}

EMBEDDED_PDF = {
    "title": "Embedded PDF engine in Weavon without TeX",
    "description": "Write PDF 1.7, PDF/A-2u, and PDF/UA-1 from Markdown with no TeX Live. Bundled Croscore fonts, YAML and CSS presets, SVG to PDF vectors, and 2-column layout in pure Rust.",
    "h1": "Write PDF with no TeX installation",
    "crumb": "Embedded PDF",
    "graph": ["TechArticle", "SoftwareApplication", "HowTo", "BreadcrumbList", "FAQPage"],
    "art": "docs",
    "answer": "In native mode, `--pdf-engine=embedded` writes PDF 1.7, PDF/A-2u, and PDF/UA-1 in pure Rust with bundled Croscore fonts, presets, SVG vector graphics, and zero TeX Live.",
    "body": f"""<section id="what" aria-labelledby="what-title">
<h2 id="what-title">What the v0.2.0 engine writes</h2>
{_swap(("With TeX Live", "pandoc paper.md -o paper.pdf"), ("With embedded PDF", "weavon paper.md --pdf-engine=embedded --pdf-preset=report -o paper.pdf"))}
{_checks([
    "PDF 1.7, PDF/A-2u archival, and PDF/UA-1 accessibility tags",
    "Bundled Croscore Arimo and Cousine TrueType font subsets",
    "Pure-Rust SVG to PDF vector graphics (no raster blur)",
    "Six built-in YAML and CSS presets (`article`, `report`, `book`, `letter`, `resume`, `slides`)",
    "Two-column layout, bookmarks, links, tables, code, callouts, and footnotes",
    "Reproducible bytes with `SOURCE_DATE_EPOCH` and PDF redlines from `weavon diff`",
])}
</section>
<section id="where" aria-labelledby="where-title">
<h2 id="where-title">Where it runs</h2>
<p class="prose">The engine spawns no subprocess, so it works under <code>--sandbox</code> with an empty <code>PATH</code>. It also runs in the HTTP server, MCP, C ABI, Python, Node.js, WebAssembly, and the <a href="./playground.html">playground</a>.</p>
</section>
<section id="limits" aria-labelledby="limits-title">
<h2 id="limits-title">Known limits</h2>
<ul class="caveats">
<li>Bundled Croscore fonts cover Latin text out of the box. For CJK, Arabic, or extended math scripts, install SHA-256 verified font packs with <code>weavon setup --fonts cjk,arabic,math</code> or pass <code>--pdf-engine=lualatex</code>.</li>
<li>Raw LaTeX emits <code>W_PDF_UNSUPPORTED_RAW_LATEX</code>.</li>
<li>Compat mode uses the 15 external Pandoc engines instead.</li>
</ul>
</section>
<section id="reader" aria-labelledby="reader-title">
<h2 id="reader-title">Multi-column XY-cut PDF reader</h2>
<p class="prose">Weavon reads born-digital PDFs in native mode using the structure tree for tagged PDFs and an XY-cut multi-column layout engine for untagged pages. Scanned pages emit <code>W_PDF_SCANNED_PAGE_NEEDS_OCR</code> unless you pass <code>--ocr CMD</code> to <code>weavon extract</code>.</p>
</section>
<section id="steps" aria-labelledby="steps-title">
<h2 id="steps-title">Make a PDF</h2>
<!--steps-->
</section>
{_related([
    ("./markdown-to-pdf-without-latex.html", "PDF without LaTeX", "Compare embedded PDF against LaTeX and browser engines."),
    ("./pdf-to-markdown-rust.html", "PDF to Markdown", "Extract multi-column PDFs back into Markdown or RAG chunks."),
    ("./pandoc-wasm-browser.html", "Browser WebAssembly", "Generate PDF 1.7 right inside the user's browser."),
])}""",
    "howto": {
        "name": "Make a PDF with the Weavon embedded engine",
        "description": "Convert Markdown to PDF 1.7 with a built-in preset, install optional font packs, and make the file reproducible.",
        "time": "PT5M",
        "tools": ["Weavon"],
        "steps": [
            {"id": "step-write", "name": "Write or scaffold a document", "text": "Start from a Markdown file or scaffold a project with `weavon init --template report`.", "code": "weavon init --template report"},
            {"id": "step-pdf", "name": "Convert it to PDF with a preset", "text": "Pick the embedded engine and an optional preset such as `report`, `article`, `book`, `resume`, or `slides`.", "code": "weavon paper.md --pdf-engine=embedded --pdf-preset=report -o paper.pdf"},
            {"id": "step-fonts", "name": "Add CJK or Arabic fonts when needed", "text": "Download SHA-256 verified font packs once into your Weavon data directory.", "code": "weavon setup --fonts cjk,arabic,math"},
            {"id": "step-repro", "name": "Make the bytes reproducible", "text": "Set `SOURCE_DATE_EPOCH`, so that each run writes the same bytes.", "code": "SOURCE_DATE_EPOCH=1700000000 weavon paper.md --pdf-engine=embedded -o paper.pdf"},
        ],
    },
    "faqs": [
        ("How do I make a PDF without LaTeX?", "Run `weavon input.md --pdf-engine=embedded -o output.pdf`. The embedded engine writes PDF 1.7 directly with no TeX Live and no external program."),
        ("Which fonts does the embedded PDF engine use?", "Version 0.2.0 bundles Croscore Arimo and Cousine font subsets for Latin text out of the box. For CJK, Arabic, or extended math scripts, run `weavon setup --fonts cjk,arabic,math` or use `--pdf-engine=lualatex`."),
        ("Does the embedded PDF engine support SVG diagrams and presets?", "Yes. It renders SVG images and diagrams directly to PDF vector paths, supports 2-column layout, and includes six YAML and CSS presets (`article`, `report`, `book`, `letter`, `resume`, `slides`)."),
        ("Is the PDF accessible and archival?", "The engine supports PDF/UA-1 accessibility tagging (including alt text for figures) and PDF/A-2u archival output."),
        ("Is the PDF output reproducible?", "Yes. With `SOURCE_DATE_EPOCH` set, every run writes identical bytes."),
        ("Does the embedded engine work in compat mode?", "No. It is a native feature, and compat mode calls the 15 external engines of `--pdf-engine` just like Pandoc 3.13."),
    ],
}

LLM_RAG = {
    "title": "Documents for LLM and RAG pipelines with Weavon",
    "description": "Turn web pages, office files, and PDF into clean Markdown, redacted text, and token-sized JSON Lines chunks with heading paths for retrieval-augmented generation.",
    "h1": "Turn documents into clean input for LLMs",
    "crumb": "LLM and RAG",
    "graph": GRAPH_HOWTO,
    "art": "docs",
    "answer": "Weavon extracts web pages, office files, and multi-column PDFs into clean Markdown, redacted text, and token-sized JSON Lines chunks for RAG.",
    "body": f"""<section id="clean" aria-labelledby="clean-title">
<h2 id="clean-title">Clean Markdown from any input</h2>
{_cmds([
    ("weavon extract", "Reads DOCX, PPTX, multi-column PDF, HTML, or URLs (`--allow-network`) to Markdown, JSON, or chunks."),
    ("weavon redact", "Scrubs PII, API secrets, and EXIF, PNG, or GIF metadata deterministically before indexing."),
    ("--main-content and --clean", "Keeps the main article and strips navigation bars, raw HTML, and layout wrappers."),
    ("-t llm-markdown", "Applies article cleanup and relative link resolution in one output format."),
])}
<p class="prose">The same pipeline reads DOCX, ODT, EPUB, LaTeX, PDF, and all 52 supported input formats.</p>
</section>
<section id="chunks" aria-labelledby="chunks-title">
<h2 id="chunks-title">Chunks with heading context</h2>
<p class="prose"><code>weavon chunk</code> emits one JSON object per line, keeping the heading breadcrumb above each block.</p>
<pre><code>{{"index":1,"heading_path":["Install","macOS"],"markdown":"## macOS\\n\\nMove the program to a folder on your PATH.","token_estimate":14,"char_count":52,"block_start":2,"block_end":4,"metadata":{{}}}}</code></pre>
<p class="prose small muted">The token count is a fast estimate rather than one specific model tokenizer.</p>
</section>
<section id="llms-txt" aria-labelledby="llms-txt-title">
<h2 id="llms-txt-title">Generate llms.txt in batches</h2>
<p class="prose"><code>--emit-llms-txt</code> writes <code>llms.txt</code> and <code>llms-full.txt</code> for a whole folder, just like this site's <a href="./llms.txt">llms.txt</a>.</p>
</section>
<section id="pipeline" aria-labelledby="pipeline-title">
<h2 id="pipeline-title">Build the pipeline</h2>
<!--steps-->
</section>
{_related([
    ("./markitdown-alternative.html", "MarkItDown alternative", "Compare Weavon extract and redact against Python stacks."),
    ("./weavon-mcp.html", "Weavon MCP server", "Expose extract and chunk directly to AI coding agents."),
    ("./pdf-to-markdown-rust.html", "PDF to Markdown", "How the XY-cut multi-column PDF reader and OCR hook work."),
])}""",
    "howto": {
        "name": "Prepare a web page or PDF for a RAG pipeline with Weavon",
        "description": "Extract clean Markdown, scrub sensitive data, and split into heading-aware chunks for a vector store.",
        "time": "PT5M",
        "tools": ["Weavon"],
        "steps": [
            {"id": "step-extract", "name": "Extract the article", "text": "Keep the main content and write clean Markdown from a local file or URL.", "code": "weavon extract page.html --main-content --clean -o page.md"},
            {"id": "step-redact", "name": "Redact sensitive text", "text": "Optionally scrub PII, secrets, and image metadata before indexing.", "code": "weavon redact page.md --profile all --typed-placeholders -o safe.md"},
            {"id": "step-chunk", "name": "Split it into chunks", "text": "Write chunks of at most 512 estimated tokens as JSON Lines.", "code": "weavon chunk safe.md --max-tokens 512 -o chunks.jsonl"},
        ],
    },
    "faqs": [
        ("How do I convert a web page to Markdown for an LLM?", "Run `weavon extract https://example.com --allow-network --main-content -o page.md` or `weavon page.html --main-content -t llm-markdown -o page.md`."),
        ("What does weavon chunk output?", "It writes JSON Lines. Each chunk contains `heading_path`, `markdown`, `token_estimate`, `char_count`, and its block range."),
        ("How do I control chunk size?", "Pass `--max-tokens N` and optionally `--overlap-tokens M`. The token count is a fast estimate, not one model-specific tokenizer."),
        ("Can Weavon generate llms.txt files?", "Yes. `--emit-llms-txt` writes `llms.txt` and `llms-full.txt` for a batch of documents."),
        ("Can Weavon read PDF files for RAG?", "Yes. Weavon reads tagged and multi-column untagged PDFs natively, and passes scanned pages to `--ocr CMD` when provided."),
        ("Can I chunk documents in Node.js or the browser?", "Yes. The WebAssembly module and N-API bindings expose the same `chunk` operation, and the playground runs it locally."),
    ],
}

PDF_NO_LATEX = {
    "title": "Convert Markdown to PDF without LaTeX using Weavon",
    "description": "Convert Markdown to PDF without installing TeX Live, LaTeX, or headless Chrome. Weavon 0.2.0 writes PDF 1.7, PDF/A-2u, and PDF/UA-1 in one 9.26 MB Rust binary.",
    "h1": "Convert Markdown to PDF without LaTeX",
    "crumb": "PDF without LaTeX",
    "graph": GRAPH_HOWTO,
    "art": "docs",
    "answer": "Run `weavon paper.md --pdf-engine=embedded -o paper.pdf` to write tagged PDF 1.7 with bundled Croscore fonts, presets, SVG vectors, and zero TeX Live.",
    "body": f"""<section id="why" aria-labelledby="why-title">
<h2 id="why-title">Skip gigabytes of TeX Live</h2>
<p class="prose">Traditional Pandoc PDF builds install hundreds of megabytes of TeX packages or a headless browser. Weavon embeds a pure-Rust PDF engine inside the same [[weavon_mb]] binary.</p>
{_swap(("Pandoc plus TeX Live", "apt-get install texlive-xetex\npandoc report.md -o report.pdf"), ("Weavon alone", "weavon report.md --pdf-engine=embedded --pdf-preset=report -o report.pdf"))}
</section>
<section id="compare-engines" aria-labelledby="compare-engines-title">
<h2 id="compare-engines-title">PDF engine tradeoffs</h2>
<div class="table-scroll"><table id="pdf-engine-table"><caption class="sr-only">How Weavon embedded PDF compares with external PDF engines.</caption>
<thead><tr><th scope="col">Engine</th><th scope="col">Extra install</th><th scope="col">Runs in sandbox</th><th scope="col">Best fit</th></tr></thead>
<tbody>
<tr><th scope="row">Weavon <code>embedded</code></th><td>None (9.26 MB total, optional font packs)</td><td>Yes, empty PATH</td><td>CI, Docker, browser WASM, reports, resumes, books, slides</td></tr>
<tr><th scope="row"><code>lualatex</code> or <code>xelatex</code></th><td>TeX Live (hundreds of MB to 4 GB)</td><td>Spawns external process</td><td>Complex raw TeX macros and academic journal classes</td></tr>
<tr><th scope="row"><code>weasyprint</code> or Chrome</th><td>Python plus Cairo or Chromium</td><td>Spawns external process</td><td>Complex CSS paged-media web layouts</td></tr>
</tbody></table></div>
</section>
<section id="included" aria-labelledby="included-title">
<h2 id="included-title">What works out of the box</h2>
{_checks([
    "Bundled Croscore Arimo and Cousine font subsets",
    "Six built-in YAML and CSS presets plus 2-column layout",
    "Pure-Rust SVG to PDF vector graphics and JPEG or PNG images",
    "PDF/A-2u archival and PDF/UA-1 accessibility structure tags",
    "Deterministic bytes via `SOURCE_DATE_EPOCH`",
    "Optional `weavon setup --fonts` packs for CJK, Arabic, and math",
])}
<p class="prose small muted">Raw TeX blocks emit <code>W_PDF_UNSUPPORTED_RAW_LATEX</code>, and non-Latin scripts require <code>weavon setup --fonts</code> or <code>--pdf-engine=lualatex</code>.</p>
</section>
<section id="steps" aria-labelledby="steps-title">
<h2 id="steps-title">Build your first PDF without LaTeX</h2>
<!--steps-->
</section>
{_related([
    ("./embedded-pdf.html", "Embedded PDF reference", "Full feature list, PDF presets, font packs, and known limits."),
    ("./pandoc-wasm-browser.html", "Browser WebAssembly", "Export Markdown to PDF 1.7 completely client-side."),
    ("./install.html", "Install Weavon", "One-line binary install and distroless Docker image."),
])}""",
    "howto": {
        "name": "Convert Markdown to PDF without LaTeX",
        "description": "Install Weavon and generate a reproducible PDF 1.7 file from Markdown without installing TeX Live.",
        "time": "PT2M",
        "tools": ["Weavon"],
        "steps": [
            {"id": "step-install", "name": "Install Weavon", "text": "Install a prebuilt archive (5.96 MB to 6.92 MB compressed) with one shell command.", "code": INSTALL_SH},
            {"id": "step-convert", "name": "Write PDF directly", "text": "Pass `--pdf-engine=embedded` and a preset to render PDF 1.7 in pure Rust.", "code": "weavon report.md --pdf-engine=embedded --pdf-preset=report -o report.pdf"},
            {"id": "step-docker", "name": "Run in CI or Docker", "text": "Use the distroless container image with no TeX layer and deterministic timestamps.", "code": 'SOURCE_DATE_EPOCH=1700000000 docker run --rm -v "$PWD:/data" \\\n  ghcr.io/weavon/weavon report.md --pdf-engine=embedded -o report.pdf'},
        ],
    },
    "faqs": [
        ("Can I convert Markdown to PDF without installing LaTeX?", "Yes, run `weavon report.md --pdf-engine=embedded -o report.pdf`. Weavon renders PDF 1.7 directly in Rust without TeX Live or any external helper."),
        ("Does Weavon still support LaTeX PDF engines when I need them?", "Yes. Weavon supports all 15 external `--pdf-engine` backends from Pandoc 3.13, including `lualatex`, `xelatex`, `pdflatex`, `typst`, and `weasyprint`."),
        ("How does embedded PDF handle CJK or Arabic text?", "Bundled Croscore fonts cover Latin text inside the 9.26 MB binary. Run `weavon setup --fonts cjk,arabic` once to install verified font packs, or pass `--pdf-engine=lualatex`."),
        ("Can I build PDFs inside a minimal Docker image?", "Yes. `ghcr.io/weavon/weavon` contains no shell and no TeX installation, yet generates PDF 1.7 directly."),
    ],
}

LUA_FILTERS = {
    "title": "Run Pandoc Lua filters in Rust with Weavon",
    "description": "Weavon embeds Lua 5.4.8 and LPeg 1.1.0 with 468 of 468 Pandoc 3.13 Lua APIs matching, plus pure-Rust sandboxed WebAssembly filters.",
    "h1": "Run Pandoc Lua and WASM filters in Rust",
    "crumb": "Lua filters",
    "graph": GRAPH_HOWTO,
    "art": "terminal",
    "answer": "Weavon compiles Lua 5.4.8 and LPeg 1.1.0 into the binary, matches all 468 of 468 Pandoc 3.13 Lua API names, and adds sandboxed `.wasm` filters.",
    "body": f"""<section id="parity" aria-labelledby="parity-title">
<h2 id="parity-title">Full Lua 5.4 API parity plus sandboxed WASM filters</h2>
{_tiles([
    ("filter", "468 of 468", "Pandoc 3.13 Lua APIs match"),
    ("gauge", "5.51 ms", "Lua filter startup CPU, Pandoc needs 21.49 ms"),
    ("layers", "782 ms", "1.29 MB filter CPU, Pandoc needs 4,887 ms"),
    ("shield", "WASM filters", "Pure-Rust sandbox with fuel and memory budgets"),
])}
</section>
<section id="example" aria-labelledby="example-title">
<h2 id="example-title">Your existing Lua filters run unchanged</h2>
<p class="prose">Pass <code>--lua-filter</code>, <code>-f reader.lua</code>, or <code>-t writer.lua</code> just as you do in Pandoc. In v0.2.0 you can also run sandboxed <code>.wasm</code> filters and sandboxed Lua inside <code>weavon server</code>.</p>
<pre><code>-- shift-headings.lua
function Header(el)
  el.level = math.min(el.level + 1, 6)
  return el
end</code></pre>
<pre><code>weavon guide.md --lua-filter shift-headings.lua -o guide.html
weavon guide.md --filter rewrite.wasm -o guide.html</code></pre>
</section>
<section id="api-coverage" aria-labelledby="api-coverage-title">
<h2 id="api-coverage-title">What is included in the filter runtime</h2>
{_checks([
    "Full `pandoc` module constructors and AST traversal",
    "`pandoc.utils`, `pandoc.path`, `pandoc.json`, and `pandoc.system`",
    "Bundled LPeg 1.1.0 and `re` grammar library",
    "Custom Lua readers (`-f custom.lua`) and writers (`-t custom.lua`)",
    "Pure-Rust `.wasm` filter engine (`#![forbid(unsafe_code)]`) with fuel, memory, and table limits",
    "Sandboxed Lua 5.4 support on `weavon server` HTTP endpoints",
])}
</section>
<section id="steps" aria-labelledby="steps-title">
<h2 id="steps-title">Test your Lua filters on Weavon</h2>
<!--steps-->
</section>
{_related([
    ("./pandoc-replacement.html", "Migration guide", "Link pandoc to Weavon so Makefiles run unchanged."),
    ("./pandoc-python-node-bindings.html", "Python and Node bindings", "Write typed AST filters directly in Python or TypeScript."),
    ("./pandoc-server-rust.html", "HTTP server", "Run sandboxed Lua filters safely inside `weavon server`."),
])}""",
    "howto": {
        "name": "Run existing Pandoc Lua filters with Weavon",
        "description": "Install Weavon, run an existing Lua filter, and compare output bytes with Pandoc 3.13.",
        "time": "PT3M",
        "tools": ["Weavon"],
        "steps": [
            {"id": "step-run", "name": "Run your Lua filter", "text": "Invoke Weavon with the same `--lua-filter` flag that Pandoc uses.", "code": "weavon doc.md --lua-filter filter.lua -o out.html"},
            {"id": "step-compat", "name": "Check exact Pandoc parity", "text": "Pass `--compat=pandoc-3.13` to verify byte-identical output against Pandoc.", "code": "weavon --compat=pandoc-3.13 doc.md --lua-filter filter.lua -o weavon.html"},
            {"id": "step-wasm", "name": "Run a sandboxed WASM filter", "text": "Load a `.wasm` filter inside Weavon's fuel and memory sandbox.", "code": "weavon doc.md --filter filter.wasm -o out.html"},
        ],
    },
    "faqs": [
        ("How many Pandoc Lua APIs does Weavon support?", "All 468 of 468 Pandoc 3.13 Lua 5.4 API names match, including `pandoc.utils`, `pandoc.path`, `pandoc.json`, `pandoc.mediabag`, and LPeg 1.1.0."),
        ("How fast are Lua filters in Weavon?", "On the 1.29 MB Markdown identity Lua filter benchmark, Weavon takes 782.34 ms CPU compared with 4,887.11 ms in Pandoc 3.13, more than 6 times faster."),
        ("How do WebAssembly filters stay safe?", "The v0.2.0 WASM filter engine is pure Rust with `#![forbid(unsafe_code)]` and enforces strict fuel, memory, and table budgets per run."),
        ("Can I write filters in Python or JavaScript instead of Lua?", "Yes. Both the Python package (`ctypes` or optional PyO3) and the Node.js package (WebAssembly or optional N-API) expose a typed Pandoc AST and a bottom-up `walk` function inside your host process."),
    ],
}

DOCX_DIFF = {
    "title": "Compare Word DOCX files with tracked changes in Weavon",
    "description": "Diff two Word DOCX or Markdown documents from the CLI with weavon diff. Export native Word tracked changes, PDF redlines, HTML, or CriticMarkup.",
    "h1": "Compare Word DOCX files with tracked changes",
    "crumb": "Word DOCX diff",
    "graph": GRAPH_HOWTO,
    "art": "diff",
    "answer": "`weavon diff old.docx new.docx -o redline.docx` compares documents semantically and writes native Word tracked changes, alongside lossless DOCX and PPTX round-trip.",
    "body": f"""<section id="semantic" aria-labelledby="semantic-title">
<h2 id="semantic-title">Semantic document diff, not noisy XML</h2>
<p class="prose">Zip-level XML diffs break whenever Word reorders attributes or splits runs. Weavon parses both files into a document tree and compares them block by block and word by word.</p>
<pre><code>weavon diff contract-v1.docx contract-v2.docx --author "Legal" -o redline.docx</code></pre>
</section>
<section id="outputs" aria-labelledby="outputs-title">
<h2 id="outputs-title">Six redline output formats</h2>
{_cmds([
    ("-o redline.docx", "Writes native Word `<w:ins>` and `<w:del>` tracked changes."),
    ("-o redline.pdf", "Writes a color-coded PDF 1.7 redline with no TeX installation."),
    ("-o redline.html", "Writes semantic HTML with `<ins>` and `<del>` elements."),
    ("-t criticmarkup", "Writes CriticMarkup insertions, deletions, and substitutions."),
    ("-t markdown", "Writes a readable Markdown diff for pull requests."),
    ("-t json", "Writes structured diff operations for automation and audits."),
])}
</section>
<section id="cross-format" aria-labelledby="cross-format-title">
<h2 id="cross-format-title">Compare across formats and languages</h2>
<p class="prose">Because diff operates on the parsed document tree, you can compare Markdown against DOCX, read tracked changes with <code>--track-changes=accept|reject|all</code>, or run <code>weavon.diff()</code> in Python, Node.js, HTTP, or the <a href="./playground.html">browser playground</a>.</p>
<pre><code>import weavon

docx_bytes = weavon.diff(old_md, new_md, "docx", author="Review")
pdf_bytes = weavon.diff(old_md, new_md, "pdf")</code></pre>
</section>
<section id="steps" aria-labelledby="steps-title">
<h2 id="steps-title">Generate a redline in three steps</h2>
<!--steps-->
</section>
{_related([
    ("./docx-to-markdown.html", "DOCX to Markdown", "Convert Word files in 55 ms and configure Git diffs."),
    ("./markdown-to-pdf-without-latex.html", "PDF without LaTeX", "Learn how PDF redlines render with no TeX installed."),
    ("./pandoc-python-node-bindings.html", "Python and Node bindings", "Automate DOCX and PDF redlines inside backend services."),
])}""",
    "howto": {
        "name": "Generate a Word DOCX redline with tracked changes",
        "description": "Compare two document versions with weavon diff and output native Word tracked changes or a PDF redline.",
        "time": "PT2M",
        "tools": ["Weavon"],
        "steps": [
            {"id": "step-docx", "name": "Write Word tracked changes", "text": "Run `weavon diff` with an author name to emit native `<w:ins>` and `<w:del>` elements.", "code": 'weavon diff contract-v1.docx contract-v2.docx --author "Legal" -o redline.docx'},
            {"id": "step-pdf", "name": "Export a PDF redline", "text": "Switch the output extension to `.pdf` for a color redline without TeX.", "code": "weavon diff contract-v1.docx contract-v2.docx -o redline.pdf"},
            {"id": "step-repro", "name": "Pin timestamps for CI", "text": "Set `SOURCE_DATE_EPOCH` so repeated runs produce identical archive bytes.", "code": 'SOURCE_DATE_EPOCH=1700000000 weavon diff old.docx new.docx --author "CI" -o redline.docx'},
        ],
    },
    "faqs": [
        ("Do weavon diff redlines open as real tracked changes in Word?", "Yes. `weavon diff` writes native OOXML `<w:ins>` and `<w:del>` elements with author metadata that Microsoft Word, LibreOffice, and Google Docs display as tracked changes."),
        ("Can I diff two different formats, like Markdown and DOCX?", "Yes. Weavon parses both inputs into the same document tree before computing the block and word diff."),
        ("Can I generate a PDF redline without LaTeX?", "Yes. Pass `-o redline.pdf` and the embedded PDF engine draws insertions and deletions directly in pure Rust."),
        ("Can I try semantic diff in my browser?", "Yes. Open the playground, switch to the Diff tab, and compare documents locally in WebAssembly."),
    ],
}

SERVER_RUST = {
    "title": "Rust pandoc-server replacement for HTTP and CGI",
    "description": "Replace pandoc-server with weavon server. 67,813 of 67,828 server matrix units match over HTTP and CGI, plus sandboxed Lua 5.4 and raw-byte /v1/convert routes.",
    "h1": "Serve document conversions over HTTP and CGI",
    "crumb": "HTTP server",
    "graph": GRAPH_HOWTO,
    "art": "speed",
    "answer": "`weavon server` drops in for `pandoc-server` and `pandoc-server.cgi`, and adds sandboxed Lua 5.4 filters, raw-byte `POST /v1/convert`, health checks, and Prometheus metrics.",
    "body": f"""<section id="server-parity" aria-labelledby="server-parity-title">
<h2 id="server-parity-title">Verified HTTP and CGI parity</h2>
{_tiles([
    ("server", "[[server_pct]]", "Server matrix units equal"),
    ("equal-ok", "25 of 25", "HTTP and CGI parity groups"),
    ("check", "120 of 120", "Contract cases pass"),
    ("size", "[[weavon_mb]]", "Single stripped binary"),
])}
</section>
<section id="routes" aria-labelledby="routes-title">
<h2 id="routes-title">Compatible routes plus fast native endpoints</h2>
<p class="prose">Start the server as <code>pandoc-server</code> for strict compat mode, or run <code>weavon server</code> for raw-byte native routes and sandboxed Lua 5.4 filter execution.</p>
{_cmds([
    ("POST / and /batch", "Full `pandoc-server` JSON API over HTTP and `pandoc-server.cgi`."),
    ("POST /v1/convert", "Takes raw document bytes and returns raw output, including `to=pdf` and sandboxed Lua."),
    ("POST /v1/diff", "Computes semantic diffs and tracked-changes redlines over HTTP."),
    ("POST /v1/chunk", "Returns JSON Lines RAG chunks for uploaded documents."),
    ("POST /v1/lint", "Runs DocOps and accessibility checks and returns JSON or SARIF."),
    ("GET /healthz and /metrics", "Readiness probe and Prometheus counters on the same port."),
])}
</section>
<section id="curl" aria-labelledby="curl-title">
<h2 id="curl-title">Convert raw bytes to PDF over HTTP</h2>
<pre><code>weavon server --port 3030
curl --data-binary @paper.md "http://localhost:3030/v1/convert?to=pdf" -o paper.pdf</code></pre>
<p class="prose">Every request honors deadlines and cancels cleanly on server shutdown. Run <code>dist</code> or <code>ghcr.io/weavon/weavon</code> with <code>--restart</code>, or build with <code>WEAVON_SOURCE=source</code> for <code>dist-lib</code> HTTP 500 panic recovery.</p>
</section>
<section id="steps" aria-labelledby="steps-title">
<h2 id="steps-title">Deploy the server</h2>
<!--steps-->
</section>
{_related([
    ("./weavon-mcp.html", "Weavon MCP server", "Serve eight sandboxed document tools over stdio or Streamable HTTP."),
    ("./pandoc-lua-filters-rust.html", "Lua and WASM filters", "How sandboxed Lua 5.4 and WASM filters execute safely."),
    ("./dashboard.html", "Compatibility report", "Inspect the 15 deliberate server matrix differences."),
])}""",
    "howto": {
        "name": "Run Weavon as a document conversion HTTP server",
        "description": "Start weavon server, send a raw Markdown document to /v1/convert for PDF output, and check Prometheus metrics.",
        "time": "PT2M",
        "tools": ["Weavon", "curl"],
        "steps": [
            {"id": "step-start", "name": "Start the server", "text": "Launch `weavon server` on your chosen port.", "code": "weavon server --port 3030"},
            {"id": "step-convert", "name": "Convert raw bytes to PDF", "text": "Post Markdown directly to `/v1/convert?to=pdf` with no Base64 wrapper.", "code": 'curl --data-binary @paper.md "http://localhost:3030/v1/convert?to=pdf" -o paper.pdf'},
            {"id": "step-health", "name": "Monitor health and metrics", "text": "Wire `/healthz` to your orchestrator and scrape `/metrics` with Prometheus.", "code": "curl -s http://localhost:3030/healthz\ncurl -s http://localhost:3030/metrics | head"},
        ],
    },
    "faqs": [
        ("Is weavon server compatible with pandoc-server?", "Yes. 25 of 25 parity groups match over both HTTP and CGI, and 67,813 of 67,828 server matrix units match Pandoc 3.13 (99.98%)."),
        ("Does weavon server support Lua filters safely?", "Yes. Version 0.2.0 runs Lua 5.4 filters inside a sandboxed virtual environment with memory and execution bounds on `POST /v1/convert`."),
        ("How do native `/v1` routes differ from pandoc-server?", "Native routes accept raw request bytes and return raw output bytes directly, avoiding JSON encoding and Base64 overhead, and support `to=pdf` in-process."),
        ("How do I turn off native routes for strict Pandoc parity?", "Pass `--compat=pandoc-3.13` or invoke the binary as `pandoc-server`, which disables all native routes."),
    ],
}

WASM_BROWSER = {
    "title": "Run Pandoc in the browser with WebAssembly using Weavon",
    "description": "Convert Markdown, HTML, JSON, and PDF right in the browser with weavon-wasm. Zero npm dependencies, 1.86 MiB gzipped core, 2.04 MiB with PDF, and sandboxed execution.",
    "h1": "Convert documents in the browser with WebAssembly",
    "crumb": "Browser WebAssembly",
    "graph": GRAPH_HOWTO,
    "art": "coding",
    "answer": "The `weavon-wasm` crate runs Markdown, HTML, JSON, PDF, diff, chunk, and lint completely client-side with zero npm dependencies.",
    "body": f"""<section id="sizes" aria-labelledby="sizes-title">
<h2 id="sizes-title">Compact bundles with zero dependencies</h2>
{_tiles([
    ("globe", "1.86 MiB", "Core bundle gzipped"),
    ("pdf", "2.04 MiB", "With PDF feature gzipped"),
    ("gauge", "9.62 ms", "100 KB Markdown in Node.js"),
    ("code", "0 deps", "Plain ES module wrapper"),
])}
</section>
<section id="browser-code" aria-labelledby="browser-code-title">
<h2 id="browser-code-title">Load and convert in five lines</h2>
<p class="prose"><code>weavon.mjs</code> uses only standard <code>WebAssembly</code>, <code>TextEncoder</code>, and <code>TextDecoder</code>. It runs in every modern browser, Deno, Bun, and Node.js 22 or later.</p>
<pre><code>import {{ createWeavon }} from "./weavon.mjs";

const weavon = await createWeavon(fetch("./weavon_wasm.wasm"));
const html = weavon.convert({{ input: "# Hello\\n\\n$x^2$", from: "markdown", to: "html", math: "svg" }});
const pdf = weavon.convertBytes({{ input: "# Report", from: "markdown", to: "pdf" }});</code></pre>
<p class="section-link"><a class="text-link" href="./playground.html">Try the live WebAssembly playground<!--icon-arrow--></a></p>
</section>
<section id="ops" aria-labelledby="ops-title">
<h2 id="ops-title">Operations in the browser module</h2>
{_cmds([
    ("convert and convertBytes", "Converts Markdown, CommonMark, GFM, HTML, JSON, plain text, and PDF."),
    ("diff", "Generates HTML, CriticMarkup, Markdown, JSON, DOCX, or PDF redlines."),
    ("chunk", "Splits documents into RAG JSON Lines chunks with heading paths."),
    ("lint", "Checks accessibility and DocOps rules and returns human text, JSON, or SARIF."),
    ("sniffFormat", "Detects the document format from its leading bytes."),
    ("compat mode", "Pass `compat: \"pandoc-3.13\"` for byte-identical Pandoc output."),
])}
</section>
<section id="steps" aria-labelledby="steps-title">
<h2 id="steps-title">Build and load the WASM module</h2>
<!--steps-->
</section>
{_related([
    ("./playground.html", "Live playground", "Run weavon-wasm right now on your own files."),
    ("./pandoc-python-node-bindings.html", "Python and Node bindings", "Use N-API native bindings or WASM in Node.js and Vite."),
    ("./markdown-to-pdf-without-latex.html", "PDF without LaTeX", "See what the embedded PDF 1.7 engine supports."),
])}""",
    "howto": {
        "name": "Run Weavon WebAssembly in a web app",
        "description": "Compile weavon-wasm with the dist profile, copy the ES module wrapper, and call convert in the browser.",
        "time": "PT5M",
        "tools": ["Rust with wasm32-unknown-unknown target"],
        "steps": [
            {"id": "step-target", "name": "Add the WebAssembly target", "text": "Install the `wasm32-unknown-unknown` target with rustup.", "code": "rustup target add wasm32-unknown-unknown"},
            {"id": "step-build", "name": "Build the dist module", "text": "Compile `weavon-wasm` with the `pdf` feature to include client-side PDF output.", "code": "cargo build -p weavon-wasm --target wasm32-unknown-unknown --profile dist --features pdf"},
            {"id": "step-use", "name": "Instantiate in the browser", "text": "Load `weavon_wasm.wasm` through `crates/weavon-wasm/js/weavon.mjs`.", "code": 'import { createWeavon } from "./weavon.mjs";\nconst weavon = await createWeavon(fetch("./weavon_wasm.wasm"));\nconsole.log(weavon.convert({ input: "*Ready*", to: "html" }));'},
        ],
    },
    "faqs": [
        ("How big is the Weavon WebAssembly bundle?", "The dist core bundle is 1.86 MiB gzipped (4.21 MiB raw), and adding `--features pdf` gives 2.04 MiB gzipped (4.67 MiB raw). The `dist-wasm` profile shrinks core to 1.72 MiB gzipped."),
        ("Does it send user files to a server?", "No. Every conversion, diff, chunk, and lint operation executes locally inside WebAssembly linear memory."),
        ("Does the browser module need npm or wasm-bindgen?", "No. `weavon.mjs` is a standalone ES module with zero npm dependencies."),
        ("Which formats does weavon-wasm support?", "It reads Markdown, CommonMark, GFM, HTML, JSON, and born-digital PDF, and writes those formats plus plain text and PDF 1.7."),
    ],
}

PYTHON_NODE = {
    "title": "Python and Node.js bindings for Pandoc conversion without subprocesses",
    "description": "Replace pypandoc and node-pandoc with Weavon 0.2.0. Prebuilt ctypes Python wheels, bundled Node.js WebAssembly, plus optional PyO3 and N-API native builds.",
    "h1": "Convert documents in Python and Node without a subprocess",
    "crumb": "Python and Node",
    "graph": GRAPH_HOWTO,
    "art": "coding",
    "answer": "Weavon 0.2.0 ships prebuilt Python ctypes wheels and bundled Node.js WebAssembly on PyPI and npm, with optional PyO3 and N-API native extensions built from source.",
    "body": f"""<section id="python" aria-labelledby="python-title">
<h2 id="python-title">Python with drop-in pypandoc and optional PyO3</h2>
<p class="prose">The PyPI wheels bundle <code>libweavon_c</code> over <code>ctypes</code> for zero-subprocess conversion, and load the optional zero-copy PyO3 extension automatically when built from <code>bindings/python/native</code>. Switch one import line to replace <code>pypandoc</code>.</p>
<pre><code>from weavon import compat as pypandoc

html = pypandoc.convert_text("# Hello", "html", format="md")
pypandoc.convert_file("report.md", "pdf", outputfile="report.pdf")</code></pre>
<p class="prose">Need native operations? Import <code>weavon</code> directly for <code>diff</code>, <code>chunk</code>, <code>lint</code>, and typed bottom-up AST filters with <code>parse</code>, <code>walk</code>, and <code>render</code>.</p>
</section>
<section id="node" aria-labelledby="node-title">
<h2 id="node-title">Node.js with WebAssembly, optional N-API, and Vite</h2>
<p class="prose">The npm package ships the bundled WebAssembly module on Node.js 22 or later and loads the optional N-API native addon automatically when built from <code>bindings/node/native</code>. The <code>weavon/vite</code> plugin turns Markdown imports into ES modules.</p>
<pre><code>import {{ loadWeavon, walk, strong }} from "weavon";

const weavon = await loadWeavon();
const doc = weavon.parse("Visit *world*.", {{ from: "markdown" }});
const out = weavon.render(walk(doc, {{ inline: (n) => (n.t === "Emph" ? strong(n.c) : undefined) }}), {{ to: "html" }});</code></pre>
<pre><code>// vite.config.js
import {{ weavonPlugin }} from "weavon/vite";
export default {{ plugins: [weavonPlugin()] }};</code></pre>
</section>
<section id="in-process-perf" aria-labelledby="in-process-perf-title">
<h2 id="in-process-perf-title">Why in-process calls matter</h2>
{_tiles([
    ("gauge", "ctypes + PyO3", "Prebuilt libweavon_c wheels plus optional source PyO3 extension"),
    ("code", "WASM + N-API", "Bundled Node 22+ WebAssembly plus optional source N-API addon"),
    ("shield", "64 MiB", "Sandboxed C ABI buffer limit"),
    ("package", "0 deps", "No runtime pip or npm dependencies"),
])}
</section>
<section id="steps" aria-labelledby="steps-title">
<h2 id="steps-title">Install the Python or Node package</h2>
<!--steps-->
</section>
{_related([
    ("./pandoc-wasm-browser.html", "Browser WebAssembly", "Run the exact same WASM module in browsers, Deno, and Bun."),
    ("./llm-rag-pipeline.html", "LLM and RAG", "Use weavon.chunk inside Python and Node AI pipelines."),
    ("./install.html", "Install Weavon", "All package managers, editor plugins, and CI integrations."),
])}""",
    "howto": {
        "name": "Install Weavon for Python or Node.js",
        "description": "Install the Weavon Python package from PyPI or the Node.js package from npm and run an in-process conversion.",
        "time": "PT1M",
        "tools": ["Python 3 or Node.js 22"],
        "steps": [
            {"id": "step-python", "name": "Install the Python package", "text": "Install prebuilt `libweavon_c` (`ctypes`) wheels from PyPI. Build `bindings/python/native` from source for optional PyO3 zero-copy bindings.", "code": PYTHON_INSTALL},
            {"id": "step-node", "name": "Install the Node.js package", "text": "Install `weavon` from npm with bundled WebAssembly for Node.js 22 or later. Build `bindings/node/native` from source for the optional N-API addon.", "code": NODE_INSTALL},
            {"id": "step-filter", "name": "Run a typed filter in process", "text": "Parse, walk, and render without spawning a separate filter executable.", "code": 'python3 -c \'import weavon; print(weavon.convert("*Fast*", "html", "markdown"))\''},
        ],
    },
    "faqs": [
        ("How does Weavon replace pypandoc?", "Change your import to `from weavon import compat as pypandoc`. `convert_text`, `convert_file`, and `get_pandoc_version` run in-process with no `pandoc` binary."),
        ("How do the Python native bindings work in v0.2.0?", "The PyPI package ships `libweavon_c` via `ctypes`. When you build the optional PyO3 extension from source (`bindings/python/native`), Weavon loads it automatically with zero-copy AST traversal."),
        ("How do the Node.js bindings work in v0.2.0?", "The npm package ships the bundled `weavon_wasm.wasm` module on Node.js 22 or later with full TypeScript types. When you build the optional N-API addon from source (`bindings/node/native`), Weavon loads it automatically."),
        ("Can I write Pandoc AST filters in Python or TypeScript?", "Yes. Both bindings provide `parse`, bottom-up `walk`, node constructors, and `render` inside your host process."),
    ],
}

# --------------------------------------------------------------------------
# Core utility pages

_RELEASE_ROWS = "".join(
    f'<tr><th scope="row">{plat}</th><td><code>{target}</code></td>'
    f'<td class="num">{b_bytes / 1e6:.2f} MB ({b_bytes / 2**20:.2f} MiB)</td>'
    f'<td class="num">{a_bytes / 1e6:.2f} MB (<code>{ext}</code>)</td></tr>'
    for plat, target, _, b_bytes, ext, a_bytes in D.RELEASE_BINARY_SIZES
)

INSTALL = {
    "title": "Install Weavon on macOS, Linux, and Windows",
    "description": "Install Weavon 0.2.0 with one line on macOS, Linux, or Windows, link it as pandoc, or install via Homebrew, Scoop, Cargo, Docker, Python, or Node.",
    "h1": "Install Weavon",
    "crumb": "Install",
    "graph": ["HowTo", "BreadcrumbList", "FAQPage"],
    "scripts": ["install.js"],
    "answer": f"Run one line to install v{D.WEAVON_VERSION} (9.32 MB to 13.70 MB across release platforms), and toggle `--as-pandoc` to link the `pandoc` command.",
    "body": f"""<section id="steps" aria-labelledby="steps-title">
<h2 id="steps-title">Command line</h2>
<!--steps-->
</section>
<!--install-more-->
<section id="releases" aria-labelledby="releases-title">
<h2 id="releases-title">Prebuilt binaries</h2>
<p class="prose">Every installer checks the SHA-256 checksum before placing the binary. The benchmarked local macOS ARM64 build is 9.26 MB, and published v{D.WEAVON_VERSION} CI binaries range from 9.32 MB to 13.70 MB.</p>
<p class="prose small muted">Linux GNU archives and 64-bit PyPI wheels require <code>GLIBC_2.35</code> (Ubuntu 22.04 or Debian 12 and newer). Static <code>musl</code> archives for <code>x86_64</code> and <code>aarch64</code> arrive after v0.2.0 for Alpine and older Linux.</p>
<div class="table-scroll"><table id="release-sizes"><caption class="sr-only">Exact stripped binary and compressed archive sizes for all five Weavon v{D.WEAVON_VERSION} release targets.</caption>
<thead><tr><th scope="col">Platform</th><th scope="col">Target</th><th scope="col" class="num">Stripped binary</th><th scope="col" class="num">Archive download</th></tr></thead>
<tbody>{_RELEASE_ROWS}</tbody></table></div>
</section>
<section id="source" aria-labelledby="source-title">
<h2 id="source-title">Build from source</h2>
<p class="prose">Requires Rust 1.99 or later and a C compiler.</p>
<pre><code>git clone https://github.com/weavon/weavon
cd weavon
cargo build --release -p weavon-cli</code></pre>
</section>
<section id="completions" aria-labelledby="completions-title">
<h2 id="completions-title">Shell completions</h2>
<pre><code>weavon completions zsh &gt; "${{fpath[1]}}/_weavon"</code></pre>
</section>""",
    "howto": {
        "name": "Install Weavon and use it as pandoc",
        "description": "Install the prebuilt Weavon command line with one line, check it, and make Weavon the pandoc command.",
        "time": "PT1M",
        "tools": ["A terminal, which is a shell on macOS and Linux or PowerShell on Windows"],
        "steps": [
            {"id": "step-install", "name": "Install Weavon", "text": f"On macOS or Linux, run `{INSTALL_SH}`. On Windows, run `{INSTALL_PS1}` in PowerShell.", "short": "Run on macOS or Linux, or select Windows above.", "code": INSTALL_SH},
            {"id": "step-check", "name": "Check the binary", "text": "Print the version.", "code": "weavon --version"},
            {"id": "step-link", "name": "Use Weavon as pandoc", "text": "Run the installer with `--as-pandoc`, or run `weavon setup --as-pandoc`. Under this name, Weavon behaves as Pandoc 3.13.", "code": INSTALL_AS_PANDOC},
            {"id": "step-verify", "name": "Verify the pandoc link", "text": "The first line is `pandoc 3.13`, and the second line names Weavon.", "code": "pandoc --version"},
        ],
    },
    "faqs": [
        ("Which platforms have prebuilt Weavon binaries?", f"The v{D.WEAVON_VERSION} release ships macOS (ARM64, x86_64), Linux GNU (`GLIBC_2.35`, ARM64, x86_64), and Windows x86_64 binaries (9.32 MB to 13.70 MB). Static Linux `musl` archives (`x86_64` and `aarch64`) are added for releases after v0.2.0 to cover Alpine and older distributions."),
        ("What do I need to build Weavon from source?", "You need Rust 1.99 or later and a C compiler, which compiles the bundled Lua 5.4.8 and LPeg 1.1.0 C sources."),
        ("How do I install the Python package?", "Run `pip install weavon`. Prebuilt wheels bundle `libweavon_c` via `ctypes` for macOS, Linux, and Windows, and the optional zero-copy PyO3 module builds from `bindings/python/native`."),
        ("How do I install the Node package?", "Run `npm install weavon` on Node.js 22 or later. The package bundles `weavon_wasm.wasm` with TypeScript types, and the optional N-API native addon builds from `bindings/node/native`."),
        ("How do I uninstall Weavon?", "Run `weavon setup --unlink` to remove the `pandoc` symlink and delete the `weavon` binary, or run `cargo uninstall weavon-cli` for Cargo installs."),
    ],
}

BENCHMARKS = {
    "title": "Weavon benchmarks against Pandoc 3.13, Carta, and ferrodoc",
    "description": "Quiet Apple Silicon ARM64 medians, peak memory, binary size, and WebAssembly bundle size of Weavon 0.2.0, Weavon 0.1.0, Pandoc 3.13, Carta, and ferrodoc.",
    "h1": "Measured speed, memory, and binary size",
    "crumb": "Benchmarks",
    "graph": ["TechArticle", "Dataset", "BreadcrumbList"],
    "art": "speed",
    "answer": "Every v0.2.0 median comes from one quiet Apple Silicon machine, and Weavon writes identical bytes to Pandoc 3.13 in all 11 conversion workloads.",
}

DASHBOARD = {
    "title": "Weavon compatibility report for Pandoc 3.13",
    "description": "The status of every Pandoc 3.13 input format, output format, extension, and option in Weavon, with conformance, test suite, corpus, and server results.",
    "h1": "How close Weavon is to Pandoc 3.13",
    "crumb": "Compatibility",
    "graph": ["Dataset", "BreadcrumbList"],
    "scripts": ["dashboard.js"],
    "answer": "Weavon passes [[units_pass]] of [[units_total]] conformance units against Pandoc 3.13 ([[units_pct]]). 46 units differ on purpose, and 0 units regress.",
}

PLAYGROUND = {
    "title": "Weavon playground, convert documents in your browser",
    "description": "Convert Markdown and HTML to HTML, Markdown, JSON, or PDF in your browser with the Weavon WebAssembly module, and diff, chunk, lint, and sniff offline.",
    "h1": "Convert documents in your browser",
    "crumb": "Playground",
    "graph": ["WebApplication", "BreadcrumbList"],
    "scripts": ["playground.js"],
    "og_type": "website",
    "answer": "Runs the Weavon WebAssembly module locally on your machine, so no document leaves your browser.",
}

NOT_FOUND = {
    "title": "Page not found, Weavon",
    "description": "The page does not exist. Go to the Weavon overview, the playground, or the compatibility report.",
    "h1": "We could not find that page",
    "text": "The link may be old, or the address may have a typing error. Pick one of the core pages below.",
}

ARTICLES = {
    "better-pandoc.html": BETTER_PANDOC,
    "pandoc-replacement.html": PANDOC_REPLACEMENT,
    "faster-pandoc.html": FASTER_PANDOC,
    "best-pandoc-alternative.html": BEST_ALTERNATIVE,
    "pandoc-vs-weavon.html": VERSUS,
    "llm-rag-pipeline.html": LLM_RAG,
    "markdown-to-pdf-without-latex.html": PDF_NO_LATEX,
    "pandoc-lua-filters-rust.html": LUA_FILTERS,
    "docx-diff-tracked-changes.html": DOCX_DIFF,
    "pandoc-server-rust.html": SERVER_RUST,
    "pandoc-wasm-browser.html": WASM_BROWSER,
    "pandoc-python-node-bindings.html": PYTHON_NODE,
    "install.html": INSTALL,
    **build_v2_articles({
        "tiles": _tiles,
        "cards": _cards,
        "checks": _checks,
        "cmds": _cmds,
        "swap": _swap,
        "related": _related,
        "install_sh": INSTALL_SH,
        "install_as_pandoc": INSTALL_AS_PANDOC,
    }),
}

# --------------------------------------------------------------------------
# LLMs files

LLMS_TXT = f"""# Weavon

> Weavon {D.WEAVON_VERSION} is an independent document converter in Rust compatible with Pandoc 3.13. It reads 52 formats and writes 77 formats, matches 65,891 of 65,937 conformance units (99.93%) byte for byte, builds to a 9.26 MB stripped local dist binary on macOS ARM64 (published v{D.WEAVON_VERSION} CI binaries range from 9.32 MB to 13.70 MB), and adds an embedded PDF engine, lossless DOCX and PPTX round-trip, sandboxed WASM filters, MCP, LSP, live preview, extract, and redact. Weavon was built with AI coding tools against the Pandoc manual and Pandoc 3.13 as a black-box test oracle, holds no Pandoc Haskell source or test files, and tracks permissively licensed companion libraries in `THIRD_PARTY_NOTICES.md`. It owes its design to John MacFarlane and the Pandoc contributors, is free software under MIT or Apache-2.0, and is not affiliated with or endorsed by John MacFarlane or the Pandoc project.

## Direct answers

- [[units_pass]] of [[units_total]] conformance units are equal to Pandoc 3.13 ([[units_pct]]). 46 units differ on purpose, and 0 units regress.
- [[server_equal]] of [[server_total]] server matrix units are equal over HTTP and CGI ([[server_pct]]), and [[server_deliberate]] units differ on purpose.
- [[lua_equal]] of [[lua_total]] Pandoc 3.13 Lua 5.4 API names are equal ([[lua_pct]]).
- [[in_pass]] of [[in_total]] input formats and [[out_pass]] of [[out_total]] output formats pass, and so do [[ext_pass]] of [[ext_total]] extensions and [[opt_pass]] of [[opt_total]] options. No entry fails.
- 47 of 50 workspace crates enforce `#![forbid(unsafe_code)]` (only `weavon-c`, `weavon-lua`, and `weavon-wasm` use audited FFI boundary code).
- Syntax highlighting covers all 194 of 194 Pandoc 3.13 built-in languages using 62 KDE language definitions (plus the shared Alerts helper) and 132 Rust definitions written for Weavon, with 0 differences across 13,986 replay cases.
- On quiet Apple Silicon ARM64 11-workload medians (1 MB inputs, 106 KB DOCX), Weavon {D.WEAVON_VERSION} is [[speed_span]] faster than Pandoc 3.13 and uses 5.6 to 19.2 times lower peak RSS (9.3 MiB to 35.9 MiB vs 141.4 MiB to 463.2 MiB).
- Against Carta 0.0.16, Weavon {D.WEAVON_VERSION} is faster on 9 of 11 workloads, uses lower peak RSS on all 11 of 11 (1.08x to 3.35x lower), and matches Pandoc 3.13 byte for byte on all 11 (Carta matches 4 default). Carta is 1.2 to 3.0 ms faster on highlighted `json-html` and `json-latex` because `weavon-highlight` compiles with `opt-level = "z"` for binary size.
- Against ferrodoc 1.0.1 across the 6 measured core workloads, Weavon {D.WEAVON_VERSION} is faster and uses lower peak RSS on all 6 of 6 while matching Pandoc 3.13 on all 6 (ferrodoc matches 3 and has no LaTeX reader).
- The benchmarked stripped `dist` macOS ARM64 binary is 9,256,784 bytes (9.26 MB, 8.83 MiB), 120.7 KB smaller than v0.1.0 (9,377,520 bytes), 21.1 times smaller than Pandoc 3.13 (195.35 MB), and links only `/usr/lib/libSystem.B.dylib` on macOS. Published v0.2.0 CI release binaries are 9.32 MB on macOS ARM64, 11.92 MB on macOS x86_64, 11.10 MB on Linux ARM64, 13.70 MB on Linux x86_64, and 12.07 MB on Windows x86_64 (5.96 MB to 6.92 MB compressed).
- Weavon defaults to MathML for HTML math to match Pandoc 3.11 through 3.13. Pass `--math-method=plain` to Weavon for legacy `<span>` math when comparing against Pandoc 3.10 or earlier.
- `--pdf-engine=embedded` writes PDF 1.7, PDF/A-2u, and PDF/UA-1 with bundled Croscore Arimo and Cousine font subsets, pure-Rust SVG to PDF vector graphics, 6 YAML and CSS presets, and 2-column layout with zero TeX. CJK, Arabic, and extended math scripts use `weavon setup --fonts`.
- Native v0.2.0 capabilities include lossless DOCX and PPTX round-trip (`--track-changes=accept|reject|all`), pure-Rust sandboxed `.wasm` filters (`#![forbid(unsafe_code)]`), prebuilt Python `ctypes` wheels (optional PyO3 from source) and Node.js WebAssembly (optional N-API from source), sandboxed Lua 5.4 on `weavon server`, `weavon mcp`, `weavon lsp`, `weavon preview`, `weavon extract`, `weavon redact`, `weavon git-setup`, live CSV, TSV, XLSX, and JSON `x_include`, multi-target book builds, and 6 `weavon init --template` scaffolds.
- On Apple M1 (`tools/bench/pdf_engines.py`), Weavon embedded PDF compiles an 8-section Markdown report in 32.59 ms (10.1 MiB RSS), compared with 261.98 ms in Pandoc with Typst and 1,474.02 ms in Pandoc with Tectonic on the same Markdown input, or 132.93 ms in native Typst 0.15.1 (`.typ`) and 283.04 ms in native Tectonic 0.17.0 (`.tex`).
- Install on macOS and Linux with `{INSTALL_SH}` (add `sh -s -- --as-pandoc` to link `pandoc`). On Windows run `{INSTALL_PS1}` in PowerShell. Homebrew uses `{BREW_INSTALL}`, Cargo uses `{CARGO_BINSTALL}`.

## Pages

- [Overview]({D.SITE_URL}/): what Weavon is, live browser workbench, measured parity, speed, native mode, and known limits.
- [Playground]({D.SITE_URL}/playground.html): the WebAssembly module in the browser.
- [Benchmarks]({D.SITE_URL}/benchmarks.html): all 11 v0.2.0 workloads, comparison with v0.1.0, Carta, ferrodoc, and Pandoc 3.13, SVG plots, and method.
- [Compatibility]({D.SITE_URL}/dashboard.html): status of each format, extension, option, and deliberate difference.
- [Install]({D.SITE_URL}/install.html): one-line installers, Homebrew, Scoop, Cargo, GitHub Actions, Docker, pre-commit, Python, Node.js, VS Code, Neovim, and the pandoc link.
- [Pandoc in Rust]({D.SITE_URL}/pandoc-rust.html): Rust architecture, provenance, safety, and drop-in migration.
- [Weavon vs Carta]({D.SITE_URL}/weavon-vs-carta.html): 11-workload head-to-head comparison with Carta 0.0.16.
- [Weavon vs ferrodoc]({D.SITE_URL}/weavon-vs-ferrodoc.html): 6-workload comparison with ferrodoc 1.0.1 and scope tradeoffs.
- [DOCX to Markdown]({D.SITE_URL}/docx-to-markdown.html): fast Word conversion, tracked changes, lossless round-trip, and Git diffs.
- [PDF to Markdown in Rust]({D.SITE_URL}/pdf-to-markdown-rust.html): structure-tree and XY-cut multi-column PDF extraction with optional OCR hook.
- [MarkItDown alternative]({D.SITE_URL}/markitdown-alternative.html): single-binary Rust extraction, chunking, and PII redaction compared with MarkItDown.
- [Weavon MCP server]({D.SITE_URL}/weavon-mcp.html): eight sandboxed document tools over stdio and Streamable HTTP for AI agents.
- [Weavon LSP and preview]({D.SITE_URL}/weavon-lsp.html): editor diagnostics, outline, hover, completion, and live hot-reload preview.
- [Migration guide]({D.SITE_URL}/pandoc-replacement.html): run Weavon as pandoc, and where the output can differ.
- [Performance deep dive]({D.SITE_URL}/faster-pandoc.html): speed and memory results on Apple Silicon ARM64.
- [Native workflows]({D.SITE_URL}/better-pandoc.html): project templates, multi-target books, watch, lint, diagrams, and static site dialects.
- [Compare tools]({D.SITE_URL}/pandoc-vs-weavon.html): side-by-side comparison of Pandoc 3.13, Carta, ferrodoc, and Weavon.
- [Alternatives]({D.SITE_URL}/best-pandoc-alternative.html): how to choose a document converter.
- [PDF without LaTeX]({D.SITE_URL}/markdown-to-pdf-without-latex.html): convert Markdown to PDF 1.7 without TeX Live.
- [Embedded PDF]({D.SITE_URL}/embedded-pdf.html): pure-Rust PDF engine details, presets, font packs, and limits.
- [LLM and RAG]({D.SITE_URL}/llm-rag-pipeline.html): clean Markdown, redaction, and JSON Lines chunks.
- [Lua and WASM filters]({D.SITE_URL}/pandoc-lua-filters-rust.html): Lua 5.4.8, LPeg 1.1.0, 468 of 468 Pandoc Lua APIs, and sandboxed `.wasm` filters.
- [Word DOCX diff]({D.SITE_URL}/docx-diff-tracked-changes.html): semantic diff with native Word tracked changes and PDF redlines.
- [HTTP server]({D.SITE_URL}/pandoc-server-rust.html): drop-in pandoc-server, CGI mode, sandboxed Lua, and raw-byte REST endpoints.
- [Browser WebAssembly]({D.SITE_URL}/pandoc-wasm-browser.html): client-side conversion, diff, chunk, and lint in WebAssembly.
- [Python and Node bindings]({D.SITE_URL}/pandoc-python-node-bindings.html): prebuilt Python ctypes wheels (optional PyO3), bundled Node.js WebAssembly (optional N-API), pypandoc compat, and Vite plugin.

## Data

- [facts.json]({D.SITE_URL}/data/facts.json): key facts with their sources.
- [latest.json]({D.SITE_URL}/data/latest.json): the compatibility report.
- [benchmarks-{D.WEAVON_VERSION}.json]({D.SITE_URL}/data/benchmarks-{D.WEAVON_VERSION}.json): the v{D.WEAVON_VERSION} benchmark tables.
- [llms-full.txt]({D.SITE_URL}/llms-full.txt): the complete reference in one file.

## Optional

- [Source code]({D.REPO_URL})
- [Releases]({D.REPO_URL}/releases)
- [Atom feed]({D.SITE_URL}/feed.xml)
"""


def llms_full(latest: dict, bench: dict) -> str:
    def names(key: str, status: str) -> str:
        return ", ".join(entry["name"] for entry in latest[key] if entry["status"] == status) or "none"

    wall = "\n".join(
        f"| {r['name']} | {r['weavonMs']:,.2f} ms | {r['pandocMs']:,.2f} ms | {r['speedup']:.1f}x | {r['weavonPeakRssMiB']:.1f} MiB | {r['pandocPeakRssMiB']:.1f} MiB |"
        for r in bench["wallTime"]["rows"]
    )
    summary = "\n".join(f"| {r['name']} | {r['weavon']} | {r['pandoc']} | {r['ratio']} |" for r in bench["release"]["summary"])
    comp = bench["competitors"]

    def cell(result: dict, key: str) -> str:
        if not result["supported"]:
            return "not run"
        parity = "reference" if key == "pandoc" else ("same bytes" if result["byteEqual"] else "differs")
        return f"{result['fastestWallMs']:,.2f} ms, {result['peakRssMiB']:g} MiB, {parity}"

    competitors = "\n".join(
        f"| {case['name']}, {case['inputSize']} | " + " | ".join(cell(case["results"][t["key"]], t["key"]) for t in comp["tools"]) + " |"
        for case in comp["cases"]
    )
    competitor_head = " | ".join(f"{t['name']} {t['version']}" for t in comp["tools"])
    differences = "\n".join(f"- {a}. {b}" + ("" if c.startswith("None") else f" To work around it, {c[0].lower()}{c[1:]}") for a, b, c in D.DIFFERENCES)
    inputs = ", ".join(entry["name"] for entry in latest["inputFormats"])
    outputs = ", ".join(entry["name"] for entry in latest["outputFormats"])
    server = latest["summary"]["server"]
    deliberate = "\n".join(f"  - {g['id']} covers {g['units']} units. {g['reason']}" for g in server["deliberateGroups"])
    return f"""# Weavon complete reference

> Weavon is an independent document converter in Rust compatible with Pandoc 3.13. This file describes version {D.WEAVON_VERSION}. Weavon is free software under the MIT licence or the Apache License 2.0. The source is at {D.REPO_URL} and the website is at {D.ORIGIN}. Weavon owes its design to John MacFarlane and the Pandoc contributors, and is not affiliated with or endorsed by John MacFarlane or the Pandoc project.

## What Weavon is

Weavon reads and writes the formats of Pandoc 3.13, and it accepts the same command-line options. For most documents, its output is equal to the output of Pandoc 3.13, byte for byte. Weavon was built with heavy use of AI coding tools against the Pandoc manual, documented interfaces, and Pandoc 3.13 run as a black-box test oracle. The repository contains no Pandoc Haskell source code and no Pandoc test files, and project rules forbid reading Pandoc's Haskell source. Permissively licensed companion libraries are tracked in `THIRD_PARTY_NOTICES.md`, and GPL Pandoc assets are excluded.

## Measured compatibility

These results were measured for Weavon {D.MEASURED_RELEASE} on {D.MEASURED_DATE}. Equal means the same output, the same warnings, and the same exit code.

- In the conformance harness, [[units_pass]] of [[units_total]] units are equal ([[units_pct]]). 65,776 units are byte-identical, 420 units are skipped, 46 units differ on purpose, and 0 units regress. Each deliberate unit has a GPL data part or an oracle crash.
- [[in_pass]] of [[in_total]] input formats pass. The partial ones are {names("inputFormats", "partial")}.
- [[out_pass]] of [[out_total]] output formats pass. The partial ones are {names("outputFormats", "partial")}, and {names("outputFormats", "not_applicable")} has no oracle comparison, because PDF needs an external engine.
- [[ext_pass]] of [[ext_total]] extensions pass.
- [[opt_pass]] of [[opt_total]] options pass. The partial ones are {names("options", "partial")}, and the ones that do not apply are {names("options", "not_applicable")}.
- 2,228 of 2,231 Pandoc 3.13 test suite tests pass. The 3 failures are the shell completion tests, because the Pandoc scripts are GPL text.
- 690 of 690 real-document conversions are equal, over 230 open-licence documents and the 3 output formats html, json, and markdown.
- 120 of 120 server contract cases pass, and 25 of 25 parity groups are equal over HTTP and CGI (50 of 50 checks). The full server matrix has {server["matrixEqual"]:,} of {server["matrixTotal"]:,} equal units, and the {server["deliberate"]} other units are deliberate.
{deliberate}
- 468 of 468 Pandoc 3.13 Lua API names match.
- Syntax highlighting covers all 194 of 194 Pandoc 3.13 built-in languages using 62 KDE language definitions (plus the shared Alerts helper) and 132 Rust definitions written for Weavon, with 0 differences across 13,986 replay cases.

The input formats are {inputs}.

The output formats are {outputs}.

## Differences from Pandoc that a user can see

{differences}

## Compat mode and native mode

- Compat mode starts when you run the program as pandoc through a link, or when you give --compat=pandoc-3.13. Weavon then behaves as Pandoc 3.13 and the native features are off. Compat mode reads no configuration file and makes no network request that Pandoc would not make.
- Native mode starts when you run the program as weavon. Weavon accepts the same command line and adds native workflows. Each native extension has the prefix x_.

## Native subcommands and features

- `weavon init --template NAME` scaffolds complete starter projects (`paper`, `resume`, `book`, `slides`, `invoice`, `report`).
- `weavon build` converts folders or multi-target `weavon.yaml` book projects (`pdf`, `epub`, `docx`, `html`, and `search.json`) in parallel with `-j N`, and supports live CSV, TSV, XLSX, and JSON tables via `x_include`.
- `weavon preview FILE` serves a local hot-reload browser preview for HTML, slides, or PDF, updating automatically when inputs or includes change.
- `weavon extract INPUT` extracts Office files, multi-column PDFs, HTML, or web URLs (`--allow-network`) to Markdown, JSON, or RAG chunks, with an optional `--ocr CMD` hook for scanned PDF pages.
- `weavon redact INPUT` deterministically scrubs PII, API secrets, custom terms, glob patterns, and EXIF, PNG, or GIF image metadata, with text or JSON audit reports.
- `weavon diff OLD NEW` performs semantic block and word diffing into Word tracked changes, PDF redlines, CriticMarkup, HTML, Markdown, or JSON, alongside lossless DOCX and PPTX round-trip (`--track-changes=accept|reject|all`).
- `weavon chunk` writes JSON Lines chunks for RAG, with `heading_path`, `markdown`, `token_estimate`, `char_count`, `block_start`, and `block_end`.
- `weavon lint` checks 10 accessibility and DocOps rules and writes human text, JSON, or SARIF 2.1.0, and `weavon fmt` formats Markdown without changing the parsed AST.
- `weavon mcp` runs the Model Context Protocol server over stdio or Streamable HTTP (`/mcp`) exposing `convert`, `extract`, `chunk`, `diff`, `lint`, `inspect`, `fmt`, and `resolve_citations` with `--root` and `--sandbox` controls.
- `weavon lsp` runs the Language Server Protocol server with diagnostics, outline, definitions, references, hover, completion, formatting, quick fixes, and optional `--preview`.
- `weavon git-setup` configures Git textconv diffs for Office and PDF files.
- `--filter FILE.wasm` executes pure-Rust sandboxed WebAssembly filters (`#![forbid(unsafe_code)]`) with fuel, memory, and table budgets.
- `weavon server` is compatible with `pandoc-server`, supports sandboxed Lua 5.4 filters on `POST /v1/convert`, and serves `GET /healthz`, `GET /metrics`, and raw-byte `/v1/*` routes.

## Embedded PDF engine

`--pdf-engine=embedded` writes PDF 1.7 directly from the document tree, in pure Rust with no unsafe code. It needs no TeX Live and runs no external program, so it works with `--sandbox` and an empty `PATH`. Version 0.2.0 bundles Croscore Arimo and Cousine TrueType font subsets, pure-Rust SVG to PDF vector graphics, PDF/A-2u archival output, PDF/UA-1 accessibility tagging, six YAML and CSS presets (`article`, `report`, `book`, `letter`, `resume`, `slides`), and 2-column layout. With `SOURCE_DATE_EPOCH` set, the bytes are deterministic on each run. For CJK, Arabic, or extended math scripts, install SHA-256 verified font packs with `weavon setup --fonts cjk,arabic,math`, or use an external engine such as `--pdf-engine=lualatex`. Raw LaTeX gives the warning `W_PDF_UNSUPPORTED_RAW_LATEX`.

## PDF reader

Weavon reads born-digital PDFs in native mode. A tagged PDF gives its blocks from the structure tree, and an untagged multi-column page uses an XY-cut layout engine to recover reading order, headings, paragraphs, lists, and tables. Scanned image pages emit `W_PDF_SCANNED_PAGE_NEEDS_OCR` unless you pass `--ocr CMD` to `weavon extract`.

## Bindings and embedding

- Rust uses the `weavon` crate, with Cargo features per format group. `PolicyHost` limits files, URL hosts, and external programs.
- The C ABI is `weavon-c` with `include/weavon.h`, running sandboxed in-memory conversion, diff, chunk, and lint with 64 MiB limits.
- Python installs with `pip install weavon`, shipping `libweavon_c` via `ctypes` and a `pypandoc` compat module (the optional zero-copy PyO3 extension builds from `bindings/python/native`).
- Node.js installs with `npm install weavon`, shipping bundled `weavon_wasm.wasm`, TypeScript AST types, and a Vite plugin (the optional N-API native addon builds from `bindings/node/native`).

## WebAssembly

The `weavon-wasm` crate builds a browser module with an ES module wrapper in `crates/weavon-wasm/js/weavon.mjs` and zero npm dependencies. The operations are `convert`, `convertBytes`, `diff`, `chunk`, `lint`, `sniffFormat`, and `version`. With the `dist` profile, the core bundle is 1,952,445 bytes (1.86 MiB) gzipped (4.21 MiB raw) and converts 100 KB Markdown to HTML in 9.62 ms in Node.js. Adding `--features pdf` gives 2,133,909 bytes (2.04 MiB) gzipped (4.67 MiB raw). The playground at {D.SITE_URL}/playground.html runs it locally.

## Benchmarks

On quiet Apple Silicon ARM64 medians across 11 workloads (1 MB inputs, 106 KB DOCX), Weavon {D.WEAVON_VERSION} is [[speed_span]] faster than Pandoc 3.13 and uses 5.6 to 19.2 times lower peak RSS, with byte-equal output in all 11 cases.

| Conversion | Weavon 0.2.0 | Pandoc 3.13 | Speedup | Weavon peak RSS | Pandoc peak RSS |
| --- | ---: | ---: | ---: | ---: | ---: |
{wall}

The benchmarked stripped Weavon {D.WEAVON_VERSION} `dist` macOS ARM64 binary is 9,256,784 bytes (9.26 MB, 8.83 MiB), 120.7 KB smaller than v0.1.0 (9,377,520 bytes), 21.1 times smaller than Pandoc 3.13 (195,352,064 bytes), and links only `/usr/lib/libSystem.B.dylib` on macOS. Published v{D.WEAVON_VERSION} CI release binaries are 9.32 MB on macOS ARM64, 11.92 MB on macOS x86_64, 11.10 MB on Linux ARM64, 13.70 MB on Linux x86_64, and 12.07 MB on Windows x86_64, with compressed downloads from 5.96 MB to 6.92 MB. Weavon defaults to MathML for HTML math to match Pandoc 3.11 through 3.13, and passing `--math-method=plain` to Weavon emits legacy `<span>` math for comparisons with Pandoc 3.10 or earlier.

## Comparison with Carta and ferrodoc

| Conversion | {competitor_head} |
| --- | --- | --- | --- | --- |
{competitors}

Weavon {D.WEAVON_VERSION} beats Carta 0.0.16 on 9 of 11 workloads, uses lower peak RSS on all 11 of 11 (1.08x to 3.35x lower), and matches Pandoc 3.13 byte for byte in all 11 cases (Carta matches 4 default). Carta 0.0.16 is 3.02 ms faster on highlighted `json-html` (10.93 vs 13.95 ms, skipping MathML by default) and 1.20 ms faster on highlighted `json-latex` (13.21 vs 14.41 ms) because `weavon-highlight` compiles with `opt-level = "z"` for binary size. Against ferrodoc 1.0.1 on the 6 measured core workloads, Weavon {D.WEAVON_VERSION} is faster and uses lower peak RSS on all 6 of 6 while matching Pandoc 3.13 on all 6 (ferrodoc matches 3 and has no LaTeX reader).

This table preserves the release 0.1.0 CPU summary measured on {bench["release"]["method"]["date"]}.

| Measurement | Weavon | Pandoc | Weavon to Pandoc ratio |
| --- | ---: | ---: | ---: |
{summary}

On Apple M1 (`tools/bench/pdf_engines.py`, measured {bench["pdfEngines"]["method"]["date"]}), Weavon embedded PDF compiles an 8-section Markdown report in 32.59 ms (10.1 MiB RSS), compared with 261.98 ms in Pandoc with Typst (113.0 MiB) and 1,474.02 ms in Pandoc with Tectonic (252.8 MiB) on the same Markdown input, or 132.93 ms in native Typst 0.15.1 (`.typ`, 57.0 MiB) and 283.04 ms in native Tectonic 0.17.0 (`.tex`, 229.5 MiB).

## Safety

Weavon treats each input as untrusted. 47 of 50 workspace crates enforce `#![forbid(unsafe_code)]`, and readers enforce strict nesting, size, table, and archive limits without panicking. The `dist` CLI and published container image use `panic = "abort"` (exit code 62 on internal error), while `dist-lib` keeps `panic = "unwind"` for the C ABI, Python bindings, and source-built containers.

## Install

- On macOS and Linux, run `{INSTALL_SH}`, and add `sh -s -- --as-pandoc` to link `pandoc`.
- On Windows PowerShell, run `{INSTALL_PS1}`.
- With Homebrew, run `{BREW_INSTALL}`.
- With Cargo binstall, run `{CARGO_BINSTALL}`.
- For Python, run `{PYTHON_INSTALL}`.
- For Node.js, run `{NODE_INSTALL}`.
"""

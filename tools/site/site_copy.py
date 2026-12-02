"""The page copy of the Weavon website.

`build_site.py` reads this module. In `answer`, `lede`, FAQ and step text,
`code` in backticks becomes a <code> element in the HTML and plain text in
the JSON-LD. `[[name]]` is a number that `build_site.py` derives from the
receipts. A HowTo step may have a `short` text for the page, and its full
`text` then goes only to the JSON-LD. Section bodies are HTML, and these
markers in a body become a component: `<!--panda-NAME-->`, `<!--icon-NAME-->`,
`<!--rings-->`, `<!--dropin-->`, `<!--compare-->`, `<!--compare-short-->`,
`<!--bars-->`, `<!--svg-efficiency-->`, `<!--svg-coverage-->`,
`<!--svg-speedup-->`, `<!--steps-->` and `<!--install-more-->`.

The visible copy is short. A paragraph has at most two short sentences, and
cards, tiles, charts, and commands carry the rest. The complete facts stay in
the JSON-LD, `llms.txt`, `llms-full.txt`, and `data/`.

The visible copy follows one punctuation rule. Prose, headings, and labels
use periods, commas, and question marks, and no colons, semicolons, dashes,
or slashes between words. Code, commands, and URLs keep their own syntax.
"""

from __future__ import annotations

import site_data as D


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
            f'<li style="--i:{index}" data-reveal><!--icon-{glyph}-->'
            f'<strong class="metric-value"{attrs}>{value}</strong>'
            f'<span class="metric-label">{_code(label)}</span></li>'
        )
    return f'<ul class="metrics" data-stagger>{"".join(cells)}</ul>'


def _cards(items: list[tuple], klass: str = "features features-compact") -> str:
    """Cards of (icon, title, snippet or None, sentence, link or None)."""
    cells = []
    for index, (glyph, title, snippet, text, href) in enumerate(items):
        heading = f'<a href="{href}">{title}</a>' if href else title
        code = f'<p class="snippet"><code>{snippet}</code></p>' if snippet else ""
        cells.append(f'<li style="--i:{index}" data-reveal><!--icon-{glyph}--><h3>{heading}</h3>{code}<p>{_code(text)}</p></li>')
    return f'<ul class="{klass}" data-stagger>{"".join(cells)}</ul>'


def _checks(items: list[str]) -> str:
    """A grid of short facts, each with a check mark."""
    cells = "".join(
        f'<li style="--i:{index}" data-reveal><!--icon-equal-ok--><span>{_code(item)}</span></li>'
        for index, item in enumerate(items)
    )
    return f'<ul class="checks" data-stagger>{cells}</ul>'


def _cmds(items: list[tuple[str, str]]) -> str:
    """Commands or options, each with one short sentence."""
    cells = "".join(
        f'<div style="--i:{index}" data-reveal><dt><code>{name}</code></dt><dd>{_code(text)}</dd></div>'
        for index, (name, text) in enumerate(items)
    )
    return f'<dl class="cmds" data-stagger>{cells}</dl>'


def _swap(before: tuple[str, str], after: tuple[str, str]) -> str:
    """A before and after pair of command blocks."""
    cells = "".join(
        f'<figure class="swap-{key}" data-reveal><figcaption>{label}</figcaption><pre><code>{code}</code></pre></figure>'
        for key, (label, code) in (("before", before), ("after", after))
    )
    return f'<div class="swap">{cells}</div>'


def _related(items: list[tuple[str, str, str]]) -> str:
    """Three related guide cards at the end of a guide page."""
    cells = "".join(
        f'<li style="--i:{index}" data-reveal><a class="related-card" href="{href}">'
        f'<span class="related-title">{title}<!--icon-arrow--></span>'
        f'<span class="related-note">{_code(note)}</span></a></li>'
        for index, (href, title, note) in enumerate(items)
    )
    return (
        '<section class="related" id="related" aria-labelledby="related-title">'
        '<h2 id="related-title">Related guides</h2>'
        f'<ul class="related-grid" data-stagger>{cells}</ul>'
        "</section>"
    )


GRAPH_ARTICLE = ["TechArticle", "BreadcrumbList", "FAQPage"]
GRAPH_HOWTO = ["TechArticle", "HowTo", "BreadcrumbList", "FAQPage"]

INSTALL_SH = f"curl -fsSL {D.SITE_URL}/install.sh | sh"
INSTALL_AS_PANDOC = f"curl -fsSL {D.SITE_URL}/install.sh | sh -s -- --as-pandoc"
INSTALL_PS1 = f"irm {D.SITE_URL}/install.ps1 | iex"
CARGO_BINSTALL = f"cargo binstall --git {D.REPO_URL} weavon-cli"
CARGO_INSTALL = f"cargo install --locked --git {D.REPO_URL} weavon-cli"
PANDOC_LINK = 'ln -s "$(command -v weavon)" ~/.local/bin/pandoc'
PYTHON_INSTALL = 'cargo build -p weavon-c --profile dist-lib\npip install ./bindings/python\nexport WEAVON_LIB_PATH="$PWD/target/dist-lib/libweavon_c.dylib"'
NODE_INSTALL = "cargo build -p weavon-wasm --target wasm32-unknown-unknown --profile dist --features pdf\nnpm install ./bindings/node"
BREW_INSTALL = "brew install weavon/tap/weavon"
SCOOP_INSTALL = "scoop bucket add weavon https://github.com/weavon/scoop-bucket\nscoop install weavon/weavon"
ACTION_STEP = "- uses: weavon/weavon@v0.1.0\n  with:\n    as-pandoc: true"
DOCKER_RUN = 'docker run --rm --user "$(id -u):$(id -g)" -v "$PWD:/data" ghcr.io/weavon/weavon notes.md -o notes.pdf --pdf-engine=embedded'
PRE_COMMIT = "repos:\n  - repo: https://github.com/weavon/weavon\n    rev: v0.1.0\n    hooks:\n      - id: weavon-lint\n      - id: weavon-fmt"
VSCODE_INSTALL = "cd plugins/vscode\nnpx @vscode/vsce package\ncode --install-extension weavon-0.1.0.vsix"
NEOVIM_SPEC = """{
  "weavon/weavon",
  config = function(plugin)
    vim.opt.rtp:append(plugin.dir .. "/plugins/weavon.nvim")
    require("weavon").setup({})
  end,
}"""

# The install widget: key, tab label, command, note (or None), and the
# operating system that selects the tab first ("unix", "windows" or None).
INSTALL_TABS = [
    ("unix", "macOS and Linux", INSTALL_SH, "Downloads v0.1.0, verifies SHA-256, and installs to `~/.local/bin`.", "unix"),
    ("pandoc", "Drop-in Pandoc", INSTALL_AS_PANDOC, "Links `pandoc` to Weavon so existing scripts run unchanged.", None),
    ("windows", "Windows", INSTALL_PS1, "Run in PowerShell. Verifies SHA-256 and installs `weavon.exe`.", "windows"),
    ("cargo", "Cargo", CARGO_BINSTALL, "Downloads the prebuilt binary through `cargo-binstall`.", None),
]

# The other install paths on the install page: group key, group label, group
# icon, and cards of (id, icon, title, text, command).
INSTALL_MORE = [
    ("packages", "Package managers", "package", [
        ("homebrew", "package", "Homebrew", "Installs from the Weavon tap with bash, zsh, and fish completions.", BREW_INSTALL),
        ("scoop", "windows", "Scoop", "Add the Weavon bucket once, then install on Windows.", SCOOP_INSTALL),
        ("cargo", "package", "Cargo", "Downloads the prebuilt binary. Use `cargo install --locked` to build from source.", CARGO_BINSTALL),
    ]),
    ("automation", "CI and containers", "workflow", [
        ("github-action", "workflow", "GitHub Actions", "Installs Weavon on each runner. `as-pandoc: true` routes Pandoc steps to it.", ACTION_STEP),
        ("docker", "container", "Docker", "Writes PDF with no TeX. Mount your folder at `/data`.", DOCKER_RUN),
        ("pre-commit", "commit", "pre-commit", "Runs `weavon` from PATH with no Python or Node setup.", PRE_COMMIT),
    ]),
    ("languages", "Languages", "code", [
        ("python", "code", "Python", "Calls `libweavon_c` through `ctypes`, with a `compat` module for pypandoc.", PYTHON_INSTALL),
        ("node", "code", "Node.js", "Runs the WebAssembly module with zero npm dependencies on Node.js 22 or later.", NODE_INSTALL),
    ]),
    ("editors", "Editors", "editor", [
        ("vscode", "editor", "VS Code", "Converts files, exports PDF with no TeX, and reports lint findings in Problems.", VSCODE_INSTALL),
        ("neovim", "editor", "Neovim", "Adds `:WeavonConvert`, `:WeavonPdf`, `:WeavonLint`, and `:WeavonDiff` via lazy.nvim.", NEOVIM_SPEC),
    ]),
]

# --------------------------------------------------------------------------
# Overview

INDEX = {
    "title": "Weavon, Pandoc 3.13 compatible document converter in Rust",
    "description": "Weavon is a clean-room document converter in Rust that matches Pandoc 3.13. Same formats, same options, byte-equal output, and native workflows.",
    "h1": 'The Pandoc command line, <span class="accent">rebuilt in Rust</span>',
    "lede": "Same commands, filters, and output bytes as Pandoc 3.13, in one 9.38 MB binary.",
    "body": f"""<section class="strip" aria-label="Weavon in numbers">
<div class="wrap">
{_tiles([
    ("layers", "[[formats_total]]", "Input and output formats", 'data-count="[[formats_total]]"'),
    ("filter", "[[lua_equal]]", "Lua 5.4 APIs match", 'data-count="[[lua_equal]]"'),
    ("book", "[[corpus_total]]", "Real documents equal", 'data-count="[[corpus_total]]"'),
    ("equal-ok", "[[corpus_pct]]", "Valid corpus parity", 'data-count="100" data-suffix="%"'),
])}
</div>
</section>
<section class="section" id="drop-in" aria-labelledby="drop-in-title">
<div class="wrap">
<div class="section-head" data-reveal>
<h2 id="drop-in-title">Keep every script you already have</h2>
<p>Link <code>pandoc</code> to Weavon, or call <code>weavon</code> directly for native workflows.</p>
</div>
<!--dropin-->
<p class="section-link"><a class="text-link" href="./pandoc-replacement.html">Read the migration guide<!--icon-arrow--></a></p>
</div>
</section>
<section class="section" id="speed" aria-labelledby="speed-title">
<div class="wrap">
<div class="art-head">
<div class="section-head" data-reveal>
<h2 id="speed-title">Fast, and still the same bytes</h2>
<p>[[speed_span]] faster than Pandoc 3.13 on a quiet Apple M1, beating Carta and ferrodoc in every case.</p>
</div>
<div class="section-art art-speed"><!--panda-speed--></div>
</div>
<!--compare-short-->
<p class="section-link"><a class="text-link" href="./benchmarks.html">See all benchmarks and charts<!--icon-arrow--></a></p>
</div>
</section>
<section class="section" id="compatibility" aria-labelledby="compatibility-title">
<div class="wrap split">
<div class="section-head" data-reveal>
<h2 id="compatibility-title">The output you already expect</h2>
<p>Every test compares output bytes, warnings, and exit codes against Pandoc 3.13.</p>
<p><a class="text-link" href="./dashboard.html">Explore the compatibility report<!--icon-arrow--></a></p>
<div class="section-art"><!--panda-docs--></div>
</div>
<!--rings-->
</div>
</section>
<section class="section" id="native" aria-labelledby="native-title">
<div class="wrap">
<div class="art-head">
<div class="section-head" data-reveal>
<h2 id="native-title">More power when you call it weavon</h2>
<p>Call it <code>pandoc</code>, and native extras switch off so existing output never shifts.</p>
</div>
<div class="section-art"><!--panda-diff--></div>
</div>
{_cards([
    ("diff", "Semantic diff", "weavon diff old.docx new.docx", "Writes Word tracked changes, CriticMarkup, HTML, or PDF redlines.", "./docx-diff-tracked-changes.html"),
    ("pdf", "PDF without TeX", "--pdf-engine=embedded", "Writes tagged PDF 1.7 in pure Rust with bookmarks and links.", "./markdown-to-pdf-without-latex.html"),
    ("layers", "Clean input for LLMs", "weavon chunk page.md", "Writes JSON Lines chunks with heading paths and token estimates.", "./llm-rag-pipeline.html"),
    ("folders", "Parallel batch builds", "weavon build -j 8", "Converts whole folders in parallel from one `weavon.yaml` file.", "./better-pandoc.html#workflows"),
    ("shield", "Lint in CI", "weavon lint docs/*.md", "Checks 10 accessibility and DocOps rules and writes SARIF 2.1.0.", "./better-pandoc.html#quality"),
    ("diagram", "Diagrams in pure Rust", "-f markdown+x_diagrams", "Draws Mermaid, Graphviz DOT, and D2 as SVG with no browser.", "./better-pandoc.html#quality"),
], "features bento")}
</div>
</section>
<section class="section band" id="browser" aria-labelledby="browser-title">
<div class="wrap" data-reveal>
<div class="section-head">
<h2 id="browser-title">Run it where your code runs</h2>
<p>One Rust core powers the CLI, server, Python, Node.js, and the browser playground.</p>
</div>
<ul class="runs">
<li><!--icon-terminal-->Command line</li>
<li><!--icon-package-->Rust</li>
<li><!--icon-code-->C ABI</li>
<li><!--icon-code-->Python</li>
<li><!--icon-code-->Node.js</li>
<li><!--icon-globe-->Browser</li>
<li><!--icon-server-->Server</li>
</ul>
<a class="button" href="./playground.html"><!--icon-play--><span>Open the playground</span></a>
</div>
</section>""",
    "faqs": [
        ("What is Weavon?", "Weavon is a clean-room document converter in Rust compatible with Pandoc 3.13. It is free under the MIT licence or Apache License 2.0, and is not affiliated with the Pandoc project."),
        ("Can Weavon replace Pandoc in existing scripts?", "Yes. Run it as `pandoc` or pass `--compat=pandoc-3.13`, and [[units_pass]] of [[units_total]] conformance units match Pandoc 3.13 output, warnings, and exit codes."),
        ("How fast is Weavon compared with Pandoc?", "On 1 MB inputs on a quiet Apple M1, Weavon is [[speed_span]] faster than Pandoc 3.13 (16.8 to 46.1 times on conversions). Cold start takes 2.65 ms compared with 29.94 ms for Pandoc."),
        ("Does Weavon need TeX to write a PDF?", "No. In native mode, `--pdf-engine=embedded` writes PDF 1.7 with no TeX installation, for Latin text in the WinAnsi character set."),
        ("Where does the output differ from Pandoc?", "46 conformance units differ on purpose because of GPL data files or oracle crashes, and so do 15 units of the full server matrix. Weavon ships its own citation style, office styles, and EPUB stylesheet."),
    ],
}

# --------------------------------------------------------------------------
# Existing spoke pages (canonical URLs preserved)

BETTER_PANDOC = {
    "title": "Native document workflows in Weavon",
    "description": "Weavon keeps the Pandoc 3.13 command line and adds project files, parallel batch builds, semantic diff, lint, RAG chunks, diagrams, and PDF without TeX.",
    "h1": "Native workflows for daily document work",
    "crumb": "Native workflows",
    "graph": GRAPH_HOWTO,
    "art": "diff",
    "answer": "Weavon keeps the Pandoc 3.13 command line and adds project files, batch builds, semantic diff, lint, and embedded PDF.",
    "body": f"""<section id="compat" aria-labelledby="compat-title">
<h2 id="compat-title">Keep every Pandoc command</h2>
<p class="prose">Weavon reads the same 52 input formats and writes the same 77 output formats. Compat mode turns every native feature off so your output stays untouched.</p>
{_checks(["Lua 5.4 and JSON filters", "Templates and defaults files", "`--citeproc` and CSL 1.0.2 styles", "[[units_pct]] of conformance units equal"])}
</section>
<section id="workflows" aria-labelledby="workflows-title">
<h2 id="workflows-title">Built-in workflows beyond single files</h2>
{_cards([
    ("folders", "Project files", "weavon.yaml", "Named profiles pick a build target with `--profile NAME`.", None),
    ("layers", "Batch builds", "weavon build -j N", "Converts folders in parallel and shares parsed bibliographies.", None),
    ("gauge", "Live rebuilds", "weavon watch", "Converts again whenever an input or included file changes.", None),
    ("diff", "Semantic diff", "weavon diff OLD NEW", "Writes Word tracked changes, CriticMarkup, HTML, JSON, or PDF redlines.", "./docx-diff-tracked-changes.html"),
    ("book", "Static site dialects", "-f obsidian", "Reads Obsidian notes and writes Docusaurus, MkDocs, Hugo, Starlight, and MyST.", None),
    ("search", "Helpful errors", "--diagnostics=sarif", "Suggests the closest option or format when a flag has a typo.", None),
], "features bento")}
</section>
<section id="quality" aria-labelledby="quality-title">
<h2 id="quality-title">Quality checks and authoring tools</h2>
{_cmds([
    ("weavon lint", "Checks 10 accessibility and DocOps rules and writes SARIF 2.1.0."),
    ("weavon fmt", "Formats Markdown and refuses any change to the document tree."),
    ("x_crossref", "Numbers figures, tables, equations, listings, and sections."),
    ("x_diagrams", "Draws Mermaid, Graphviz DOT, and D2 as SVG with no browser."),
    ("--resolve-citations=lockfile", "Resolves DOI, arXiv, PMID, and ISBN keys offline."),
    ("SOURCE_DATE_EPOCH", "Makes DOCX, EPUB, ODT, PPTX, and embedded PDF output byte-identical."),
])}
</section>
<section id="safety" aria-labelledby="safety-title">
<h2 id="safety-title">Safer with untrusted input</h2>
<p class="prose">Readers stop at depth, size, table, and archive limits and never panic. <code>--sandbox</code> restricts file and network access, as in Pandoc.</p>
</section>
<section id="try" aria-labelledby="try-title">
<h2 id="try-title">Try native mode</h2>
<!--steps-->
</section>
{_related([
    ("./docx-diff-tracked-changes.html", "Word DOCX diff", "Compare versions and export native tracked changes."),
    ("./markdown-to-pdf-without-latex.html", "PDF without LaTeX", "Build PDF 1.7 directly without installing TeX Live."),
    ("./pandoc-replacement.html", "Migration guide", "Run existing Pandoc scripts under Weavon with one link."),
])}""",
    "howto": {
        "name": "Try the native workflows of Weavon",
        "description": "Install Weavon, convert a file as you would with Pandoc, and then try two native workflows.",
        "time": "PT5M",
        "tools": ["A terminal"],
        "steps": [
            {"id": "step-install", "name": "Install Weavon", "text": "Install the prebuilt command-line program with the one-line installer.", "code": INSTALL_SH},
            {"id": "step-convert", "name": "Convert a file as with Pandoc", "text": "Give the same options that you give to Pandoc.", "code": "weavon -f markdown -t html input.md -o output.html"},
            {"id": "step-diff", "name": "Compare two versions", "text": "Write the changes between two documents as Word tracked changes.", "code": 'weavon diff contract-v1.docx contract-v2.docx --author "Legal" -o redline.docx'},
            {"id": "step-lint", "name": "Check documents in CI", "text": "Write a SARIF 2.1.0 log that code review tools can show.", "code": "weavon lint docs/*.md --diagnostics=sarif > lint.sarif"},
        ],
    },
    "faqs": [
        ("What does native mode add to the Pandoc command line?", "Native mode adds `weavon.yaml` profiles, parallel batch builds, `weavon watch`, semantic diff, lint with SARIF output, RAG chunks, pure-Rust diagrams, and an embedded PDF engine."),
        ("Do native features change Pandoc compatibility?", "No, because native features switch off in compat mode. Run the binary as `pandoc` or pass `--compat=pandoc-3.13` to match Pandoc 3.13."),
        ("What is a native extension?", "A native extension uses the prefix `x_`, such as `x_crossref` or `x_diagrams`. Pandoc has no extension with that prefix, so names never conflict."),
        ("Can Weavon draw diagrams without a browser?", "Yes. The `x_diagrams` extension renders Mermaid flowcharts and sequence diagrams, Graphviz DOT, and D2 as SVG in pure Rust."),
        ("How does Weavon check documents in CI?", "`weavon lint` checks 10 accessibility and DocOps rules and writes SARIF 2.1.0. `weavon fmt --check` fails when a Markdown file needs formatting."),
        ("Is Weavon safe for untrusted input?", "Readers enforce depth, size, table, and archive limits and never panic. The HTML writer is not a sanitizer, so raw HTML in the input passes through as in Pandoc."),
    ],
}

PANDOC_REPLACEMENT = {
    "title": "Migrate from Pandoc to Weavon without changing scripts",
    "description": "Replace Pandoc with Weavon and keep your scripts. Link pandoc to weavon and it runs in Pandoc 3.13 compat mode with the same options and output.",
    "h1": "Replace Pandoc without changing your scripts",
    "crumb": "Migration guide",
    "graph": GRAPH_ARTICLE,
    "art": "terminal",
    "answer": "Install Weavon with `--as-pandoc`, and your scripts, Makefiles, and Lua filters run on it unchanged.",
    "body": f"""<section id="drop-in" aria-labelledby="drop-in-title">
<h2 id="drop-in-title">One install, same commands</h2>
<!--dropin-->
</section>
<section id="how" aria-labelledby="how-title">
<h2 id="how-title">How compat mode activates</h2>
<p class="prose">Under the name <code>pandoc</code>, or with <code>--compat=pandoc-3.13</code>, Weavon behaves as Pandoc 3.13. It reads no extra config file and makes no extra network request.</p>
{_swap(("Link pandoc to Weavon", PANDOC_LINK), ("Verify the link", f"pandoc --version\npandoc {D.PANDOC_VERSION}\nWeavon {D.WEAVON_VERSION} (compatible with Pandoc {D.PANDOC_VERSION})"))}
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
<details class="fold"><summary>Every user-visible difference and workaround</summary>
<div class="table-scroll"><table id="replacement-differences"><caption>Differences from Pandoc 3.13, and what to do about each one.</caption>
<thead><tr><th scope="col">Area</th><th scope="col">Difference</th><th scope="col">What to do</th></tr></thead>
<tbody>{"".join(f'<tr><th scope="row">{_code(a)}</th><td>{_code(b)}</td><td>{_code(c)}</td></tr>' for a, b, c in D.DIFFERENCES)}</tbody></table></div>
</details>
</section>
{_related([
    ("./pandoc-lua-filters-rust.html", "Lua filters in Rust", "Run all 468 Pandoc Lua 5.4 APIs with bundled LPeg."),
    ("./pandoc-server-rust.html", "HTTP and CGI server", "Drop-in pandoc-server plus raw-byte native routes."),
    ("./install.html", "Install Weavon", "One-line installers, Homebrew, Scoop, Docker, and GitHub Actions."),
])}""",
    "faqs": [
        ("How do I switch a machine from Pandoc to Weavon?", "Install Weavon with `--as-pandoc`, or link `pandoc` to `weavon` with `ln -s \"$(command -v weavon)\" ~/.local/bin/pandoc`. Under that name, Weavon runs in Pandoc 3.13 mode."),
        ("What does pandoc --version print after switching?", "The first line is `pandoc 3.13`, and the second line names Weavon."),
        ("Do existing Lua filters still work?", "Yes. Weavon bundles Lua 5.4.8 and LPeg 1.1.0, and all 468 Pandoc 3.13 Lua API names match."),
        ("Does compat mode make network requests?", "Compat mode reads no configuration file and makes no network request that Pandoc would not make."),
        ("Where can the output differ from Pandoc?", "It can differ in the default citation style, office reference styles, EPUB stylesheet, and some translated labels, because Pandoc ships GPL data files."),
        ("Does Weavon replace pandoc-server too?", "Yes, run `weavon server` or invoke the binary as `pandoc-server` or `pandoc-server.cgi`. [[server_equal]] of [[server_total]] server matrix units match ([[server_pct]])."),
    ],
}

FASTER_PANDOC = {
    "title": "Weavon performance, speed, and memory results",
    "description": "Weavon converts 1 MB documents [[speed_span]] faster than Pandoc 3.13 on a quiet Apple M1, beating Carta and ferrodoc with byte-equal output.",
    "h1": "The same conversions in a fraction of the time",
    "crumb": "Performance",
    "graph": GRAPH_HOWTO,
    "art": "speed",
    "answer": "On a quiet Apple M1, Weavon is [[speed_span]] faster than Pandoc 3.13 (16.8 to 46.1 times on conversions) while writing the exact same bytes.",
    "body": f"""<section id="memory" aria-labelledby="memory-title">
<h2 id="memory-title">Less time, memory, and disk</h2>
{_tiles([
    ("gauge", "2.65 ms", "Startup, Pandoc needs 29.94 ms"),
    ("memory", "29.2 MiB", "1 MB Markdown RSS, Pandoc needs 262.2 MiB"),
    ("size", "9.38 MB", "Program, Pandoc is 195.35 MB"),
    ("layers", "1.64 s", "690 documents, Pandoc needs 34.00 s"),
])}
</section>
<section id="results" aria-labelledby="results-title">
<h2 id="results-title">Wall time on 1 MB documents</h2>
<p class="prose">Each bar is the minimum of 21 interleaved runs on a quiet Apple M1, and the output is byte-equal to Pandoc 3.13.</p>
<!--bars-->
</section>
<section id="why" aria-labelledby="why-title">
<h2 id="why-title">Why it runs faster</h2>
{_cards([
    ("terminal", "Quick start", None, "A stripped Rust binary starts in 2.65 ms and 2.5 MiB RSS.", None),
    ("package", "Data on demand", None, "Styles, locales, and all 194 syntax tables unpack only when needed.", None),
    ("code", "In-process core", None, "WebAssembly converts 100 KB Markdown to HTML in 9.62 ms in Node.js.", "./pandoc-python-node-bindings.html"),
    ("layers", "Parallel batches", None, "690 conversions across 4 jobs finish in 1.64 s compared with 34.00 s.", "./better-pandoc.html#workflows"),
])}
</section>
<section id="honest" aria-labelledby="honest-title">
<h2 id="honest-title">What the numbers do not hide</h2>
<ul class="caveats">
<li>All numbers come from one quiet Apple M1, so results on other hardware will vary.</li>
<li>Weavon beat Carta 0.0.16 in all [[cases]] conversion cases and ferrodoc 1.0.1 in all [[ferrodoc_ran]] supported cases on wall time, peak RSS, and instructions.</li>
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
    ("./pandoc-vs-weavon.html", "Compare tools", "Pandoc 3.13, Carta, ferrodoc, and Weavon side by side."),
    ("./pandoc-python-node-bindings.html", "Python and Node bindings", "Skip process startup with in-process conversion."),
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
        ("How much faster is Weavon than Pandoc?", "On 1 MB documents on a quiet Apple M1, Weavon is [[speed_span]] faster than Pandoc 3.13 (16.8 to 46.1 times on conversions). Markdown to HTML takes 53.60 ms, and Pandoc needs 2,264.41 ms."),
        ("Why is Weavon faster than Pandoc?", "Weavon starts in 2.65 ms compared with 29.94 ms for Pandoc 3.13, unpacks embedded data only on demand, and runs batch builds in parallel."),
        ("Does Weavon use less memory than Pandoc?", "Yes, by 4.2 to 17.5 times across the 11 quiet M1 benchmarks. On the real-document corpus, one conversion needs a median of 7.2 MiB with Weavon and 109.3 MiB with Pandoc 3.13."),
        ("Is the output identical when Weavon is faster?", "Yes. In all [[cases]] timed cases, `--compat=pandoc-3.13` produces the exact same bytes as Pandoc 3.13."),
        ("Are the timings CPU time or wall time?", "The 1 MB table reports command-line wall time including startup. The 0.1.0 release table reports user plus system CPU time."),
        ("How does Weavon compare with Carta and ferrodoc?", "On a quiet Apple M1, Weavon beat Carta 0.0.16 in all [[cases]] cases (1.13x to 1.77x faster) and ferrodoc 1.0.1 in all [[ferrodoc_ran]] supported cases (1.20x to 3.82x faster) while matching Pandoc 3.13 byte for byte."),
    ],
}

BEST_ALTERNATIVE = {
    "title": "How to choose a document converter alternative to Pandoc",
    "description": "Compare Pandoc alternatives by output parity, format coverage, speed, licence, PDF without TeX, and embedding, and see where Weavon fits.",
    "h1": "Choose a document converter by the output you need",
    "crumb": "Alternatives",
    "graph": ["TechArticle", "ItemList", "BreadcrumbList", "FAQPage"],
    "art": "docs",
    "answer": "If you need Pandoc 3.13 parity, a 9.38 MB binary, and PDF without TeX, Weavon is the closest match.",
    "body": f"""<section id="criteria" aria-labelledby="criteria-title">
<h2 id="criteria-title">Questions to ask first</h2>
{_cards([
    ("equal", "Must the output match Pandoc?", None, "One changed byte can break downstream scripts and snapshot tests.", None),
    ("layers", "Which formats do you need?", None, "Pandoc reads 52 formats and writes 77. Single-format libraries cover one pair.", None),
    ("filter", "Do you run filters?", None, "Lua and JSON filters depend on the Pandoc AST and Lua API.", "./pandoc-lua-filters-rust.html"),
    ("shield", "Which licence can you ship?", None, "Pandoc is GPL, while some products require MIT or Apache-2.0.", None),
    ("pdf", "Can you install TeX?", None, "LaTeX PDF pipelines pull in gigabytes of TeX Live packages.", "./markdown-to-pdf-without-latex.html"),
    ("server", "Where does the code run?", None, "CLI, library, HTTP server, Python, Node.js, or browser WebAssembly.", "./pandoc-wasm-browser.html"),
], "features bento")}
</section>
<section id="fit" aria-labelledby="fit-title">
<h2 id="fit-title">Where Weavon fits</h2>
<div class="table-scroll"><table id="alternative-fit"><caption>Weavon against the questions above.</caption>
<thead><tr><th scope="col">Question</th><th scope="col">Weavon</th></tr></thead>
<tbody>
<tr><th scope="row">Output parity</th><td>[[units_pass]] of [[units_total]] conformance units equal to Pandoc 3.13 ([[units_pct]])</td></tr>
<tr><th scope="row">Formats</th><td>[[in_pass]] of [[in_total]] input formats, [[out_pass]] of [[out_total]] output formats, and 194 of 194 highlight languages</td></tr>
<tr><th scope="row">Filters</th><td>Lua 5.4 with LPeg 1.1.0, 468 of 468 Lua API names, and JSON filters</td></tr>
<tr><th scope="row">Licence</th><td>MIT or Apache-2.0, at your option</td></tr>
<tr><th scope="row">PDF without TeX</th><td><code>--pdf-engine=embedded</code>, PDF 1.7, Latin text only</td></tr>
<tr><th scope="row">Where it runs</th><td>CLI, Rust crate, C ABI, Python, Node.js, WebAssembly, and HTTP server</td></tr>
</tbody></table></div>
</section>
<section id="not-fit" aria-labelledby="not-fit-title">
<h2 id="not-fit-title">When another tool fits better</h2>
<ul class="caveats">
<li>You require the exact GPL Pandoc data files such as <code>default.csl</code>.</li>
<li>You need embedded PDF with Chinese, Japanese, or Arabic text without TeX.</li>
<li>You only convert Markdown to HTML and want a single-format library with no Pandoc AST.</li>
</ul>
</section>
{_related([
    ("./pandoc-vs-weavon.html", "Compare tools", "Side-by-side table of Pandoc 3.13 and Weavon."),
    ("./benchmarks.html", "Benchmarks", "Weavon, Carta, ferrodoc, and Pandoc measured on one M1."),
    ("./dashboard.html", "Compatibility report", "Status of every format, extension, and option."),
])}""",
    "faqs": [
        ("How should I pick a Pandoc alternative?", "Start with output parity and format count. Weavon matches 99.93% of Pandoc 3.13 conformance units across 129 formats, while single-pair Markdown libraries can be smaller when you only need HTML."),
        ("Which converter keeps existing Pandoc scripts working?", "Weavon accepts the Pandoc 3.13 CLI, Lua filters, JSON filters, defaults files, and templates. Single-format converters do not accept the Pandoc CLI."),
        ("What licence does Weavon use?", "Weavon is free software under the MIT licence or the Apache License 2.0, at your option."),
        ("Can I embed Weavon inside Python or Node without a subprocess?", "Yes. Weavon ships a Rust crate, a C ABI (`include/weavon.h`), a Python package over `ctypes`, and a Node package over WebAssembly."),
        ("Which converter writes PDF without TeX?", "Weavon writes PDF 1.7 with `--pdf-engine=embedded` and no TeX installation for Latin text, and calls the 15 external Pandoc engines when needed."),
        ("What should I verify before switching?", "Convert your own corpus with both programs, compare the bytes, and review the compatibility report for partial items and default data file differences."),
    ],
}

VERSUS = {
    "title": "Pandoc vs Weavon side-by-side comparison",
    "description": "Pandoc 3.13, Weavon, Carta, and ferrodoc compared on formats, output parity, speed, memory, binary size, licence, PDF engines, filters, and embedding.",
    "h1": "Pandoc and Weavon, side by side",
    "crumb": "Compare tools",
    "graph": GRAPH_ARTICLE,
    "art": "speed",
    "answer": "Both accept the same command line and write the same bytes for most documents, and Weavon ships as one 9.38 MB stripped Rust binary.",
    "body": f"""<section id="chart" aria-labelledby="chart-title">
<h2 id="chart-title">Speed, memory, size, and parity</h2>
<p class="prose">Weavon is [[speed_span]] faster than Pandoc 3.13, beats Carta and ferrodoc on every conversion, and matches Pandoc in all [[cases]] cases.</p>
<!--compare-short-->
<!--svg-efficiency-->
</section>
<section id="table" aria-labelledby="table-title">
<h2 id="table-title">Feature comparison</h2>
<div class="table-scroll"><table id="versus-table"><caption>Pandoc 3.13 and Weavon [[weavon_version]], with quiet Apple M1 wall-time minimums.</caption>
<thead><tr><th scope="col">Item</th><th scope="col">Pandoc 3.13</th><th scope="col">Weavon</th></tr></thead>
<tbody>
<tr><th scope="row">Language</th><td>Haskell</td><td>Rust</td></tr>
<tr><th scope="row">Licence</th><td>GPL</td><td>MIT or Apache-2.0</td></tr>
<tr><th scope="row">Input formats</th><td>52</td><td>52 ([[in_pass]] pass, 2 partial)</td></tr>
<tr><th scope="row">Output formats</th><td>77</td><td>77 ([[out_pass]] pass, 1 partial, PDF not compared)</td></tr>
<tr><th scope="row">Output parity</th><td>Reference</td><td>[[units_pass]] of [[units_total]] units equal ([[units_pct]])</td></tr>
<tr><th scope="row">Stripped binary size</th><td>195.35 MB (186.30 MiB)</td><td>9.38 MB (8.94 MiB, 9.43 MB shipped before strip), 20.8x smaller</td></tr>
<tr><th scope="row">Cold start</th><td>29.94 ms, 36.7 MiB</td><td>2.65 ms, 2.5 MiB</td></tr>
<tr><th scope="row">Markdown to HTML, 1 MB</th><td>2,264.41 ms, 262.2 MiB</td><td>53.60 ms, 29.2 MiB (42.2x faster)</td></tr>
<tr><th scope="row">DOCX (106 KB) to JSON</th><td>1,747.23 ms, 463.2 MiB</td><td>51.27 ms, 32.9 MiB (34.1x faster)</td></tr>
<tr><th scope="row">Lua filters</th><td>Lua 5.4</td><td>Lua 5.4 with LPeg 1.1.0, 468 of 468 API names</td></tr>
<tr><th scope="row">PDF</th><td>15 external engines</td><td>The same 15 engines, plus <code>--pdf-engine=embedded</code></td></tr>
<tr><th scope="row">Highlighting</th><td>194 built-in languages</td><td>194 built-in languages (62 KDE plus Alerts helper, 132 clean-room)</td></tr>
<tr><th scope="row">Server</th><td><code>pandoc-server</code></td><td>Compatible server plus raw-byte routes like <code>POST /v1/convert</code></td></tr>
<tr><th scope="row">Browser</th><td>No official module</td><td>WebAssembly, 1.86 MiB gzipped core, 2.04 MiB with PDF (9.62 ms for 100 KB Markdown)</td></tr>
<tr><th scope="row">Semantic diff</th><td>No</td><td><code>weavon diff</code> with Word tracked changes</td></tr>
<tr><th scope="row">RAG chunks</th><td>No</td><td><code>weavon chunk</code> to JSON Lines</td></tr>
</tbody></table></div>
</section>
<section id="rust-converters" aria-labelledby="rust-converters-title">
<h2 id="rust-converters-title">Weavon, Carta, and ferrodoc at a glance</h2>
<p class="prose">Measured on one quiet Apple M1 across 11 conversions (21 interleaved runs). Weavon wins every conversion on speed, peak RSS, instructions, and parity.</p>
<div class="table-scroll"><table id="rust-versus-table"><caption>Quiet Apple M1 comparison of Weavon 0.1.0, Carta 0.0.16, and ferrodoc 1.0.1 against Pandoc 3.13.</caption>
<thead><tr><th scope="col">Metric</th><th scope="col">Weavon 0.1.0</th><th scope="col">Carta 0.0.16</th><th scope="col">ferrodoc 1.0.1</th></tr></thead>
<tbody>
<tr><th scope="row">Byte-equal to Pandoc 3.13</th><td>11 of 11 cases</td><td>4 of 11 default (6 of 11 with --mathml)</td><td>3 of 11 (no LaTeX reader)</td></tr>
<tr><th scope="row">Speed vs Weavon</th><td>Fastest on 11 of 11</td><td>1.13x to 1.77x slower (1.22x to 1.67x with --mathml)</td><td>1.20x to 3.82x slower on 10 supported cases</td></tr>
<tr><th scope="row">Peak RSS vs Weavon</th><td>Lowest on 11 of 11</td><td>1.04x to 3.66x higher</td><td>1.04x to 3.00x higher on 10 supported cases</td></tr>
<tr><th scope="row">Stripped binary size</th><td>9.38 MB self-contained</td><td>11.52 MB binary (16.37 MB with required syntax folder)</td><td>4.92 MB (omits LaTeX reader, Lua, citeproc, Office, PDF, server)</td></tr>
<tr><th scope="row">Cold start (--version)</th><td>2.65 ms, 2.5 MiB</td><td>2.74 ms, 3.4 MiB</td><td>2.20 ms, 2.3 MiB</td></tr>
</tbody></table></div>
</section>
<section id="choose" aria-labelledby="choose-title">
<h2 id="choose-title">Which one to use</h2>
<div class="choose">
<div class="choose-card" data-reveal><h3>Use Weavon for</h3>{_checks(["The Pandoc command line in less time", "Lower memory and a 9.38 MB binary", "All 194 built-in highlight languages", "MIT or Apache-2.0 licensing", "PDF without TeX and in-process bindings"])}</div>
<div class="choose-card" data-reveal><h3>Use Pandoc for</h3>{_checks(["The exact GPL Pandoc data files", "Built-in translations matching Pandoc's GPL files", "The Haskell reference implementation itself"])}</div>
</div>
<p class="prose">You can install both side by side and link <code>pandoc</code> only when you want Weavon to take over.</p>
</section>
{_related([
    ("./benchmarks.html", "Benchmarks", "Full M1 tables, competitor runs, and SVG plots."),
    ("./pandoc-replacement.html", "Migration guide", "How compat mode and the pandoc link work."),
    ("./best-pandoc-alternative.html", "Alternatives", "Decision checklist for choosing a converter."),
])}""",
    "faqs": [
        ("What is the main difference between Pandoc and Weavon?", "Pandoc is written in Haskell under the GPL. Weavon is a clean-room Rust implementation under MIT or Apache-2.0, with a native mode that adds extra workflows."),
        ("Which formats do Pandoc and Weavon support?", "Both cover the 52 input formats and 77 output formats of Pandoc 3.13. Weavon passes 50 input and 75 output formats in full, with JSON reader, JSON writer, and mdoc reader partial."),
        ("Which program is faster?", "Weavon. On 1 MB documents it is [[speed_span]] faster in wall time (16.8 to 46.1 times on conversions), starting in 2.65 ms compared with 29.94 ms for Pandoc 3.13."),
        ("Which program is smaller?", "Weavon. The stripped ARM64 dist binary is 9.38 MB (8.94 MiB, 9.43 MB shipped before strip), which is 20.8 times smaller than Pandoc 3.13 (195.35 MB) and 18.6% smaller than Carta 0.0.16 binary alone."),
        ("What does Pandoc include that Weavon omits?", "Pandoc ships its own GPL data files such as `default.csl`, office reference documents, `epub.css`, and translation files. Weavon ships clean-room replacements for them and highlights all 194 Pandoc 3.13 languages."),
        ("Can I keep Pandoc and Weavon on one machine?", "Yes. Install Weavon as `weavon` while keeping `pandoc`, and create the `pandoc` symlink only when you are ready."),
    ],
}

EMBEDDED_PDF = {
    "title": "Embedded PDF engine in Weavon without TeX",
    "description": "Write PDF 1.7 from Markdown with no TeX Live. Weavon --pdf-engine=embedded writes bookmarks, links, tables, images, and PDF/UA tags in pure Rust.",
    "h1": "Write PDF with no TeX installation",
    "crumb": "Embedded PDF",
    "graph": ["TechArticle", "SoftwareApplication", "HowTo", "BreadcrumbList", "FAQPage"],
    "art": "docs",
    "answer": "In native mode, `--pdf-engine=embedded` writes PDF 1.7 in pure Rust with no TeX Live and no external process.",
    "body": f"""<section id="what" aria-labelledby="what-title">
<h2 id="what-title">What the engine writes</h2>
{_swap(("With TeX Live", "pandoc paper.md -o paper.pdf"), ("With embedded PDF", "weavon paper.md --pdf-engine=embedded -o paper.pdf"))}
{_checks([
    "PDF 1.7 with bookmarks and links",
    "Tables, code, callouts, and footnotes",
    "JPEG and PNG images",
    "PDF/UA tags with alt text",
    "Reproducible bytes with `SOURCE_DATE_EPOCH`",
    "PDF redlines from `weavon diff`",
])}
</section>
<section id="where" aria-labelledby="where-title">
<h2 id="where-title">Where it runs</h2>
<p class="prose">The engine spawns no subprocess, so it works under <code>--sandbox</code> with an empty <code>PATH</code>. It also runs in the HTTP server, C ABI, WebAssembly, and the <a href="./playground.html">playground</a>.</p>
</section>
<section id="limits" aria-labelledby="limits-title">
<h2 id="limits-title">Known limits</h2>
<ul class="caveats">
<li>Latin text only, in the WinAnsi character set. Pass <code>--pdf-engine=lualatex</code> for other scripts.</li>
<li>Raw LaTeX emits <code>W_PDF_UNSUPPORTED_RAW_LATEX</code>.</li>
<li>Compat mode uses the 15 external Pandoc engines instead.</li>
</ul>
</section>
<section id="reader" aria-labelledby="reader-title">
<h2 id="reader-title">Read born-digital PDF too</h2>
<p class="prose">The opt-in Cargo feature <code>reader-pdf</code> reads born-digital PDF in native mode. Scanned image pages do no OCR and emit <code>W_PDF_SCANNED_PAGE_NEEDS_OCR</code>.</p>
</section>
<section id="steps" aria-labelledby="steps-title">
<h2 id="steps-title">Make a PDF</h2>
<!--steps-->
</section>
{_related([
    ("./markdown-to-pdf-without-latex.html", "PDF without LaTeX", "Compare embedded PDF against LaTeX and browser engines."),
    ("./pandoc-wasm-browser.html", "Browser WebAssembly", "Generate PDF 1.7 right inside the user's browser."),
    ("./docx-diff-tracked-changes.html", "Word DOCX diff", "Export semantic redlines to DOCX or PDF."),
])}""",
    "howto": {
        "name": "Make a PDF with the Weavon embedded engine",
        "description": "Convert Markdown to PDF 1.7 with no TeX installation, and then make the file reproducible.",
        "time": "PT5M",
        "tools": ["Weavon"],
        "steps": [
            {"id": "step-write", "name": "Write a document", "text": "Write a Markdown file, for example `paper.md`, with headings, a table, and an image."},
            {"id": "step-pdf", "name": "Convert it to PDF", "text": "Pick the embedded engine, and Weavon writes PDF 1.7 directly.", "code": "weavon paper.md --pdf-engine=embedded -o paper.pdf"},
            {"id": "step-repro", "name": "Make the bytes reproducible", "text": "Set `SOURCE_DATE_EPOCH`, so that each run writes the same bytes.", "code": "SOURCE_DATE_EPOCH=1700000000 weavon paper.md --pdf-engine=embedded -o paper.pdf"},
            {"id": "step-redline", "name": "Write a PDF redline", "text": "Compare two versions and write the changes as a PDF.", "code": "weavon diff old.md new.md -o redline.pdf"},
        ],
    },
    "faqs": [
        ("How do I make a PDF without LaTeX?", "Run `weavon input.md --pdf-engine=embedded -o output.pdf`. The embedded engine writes PDF 1.7 directly with no TeX Live and no external program."),
        ("Which fonts does the embedded PDF engine use?", "It uses the standard PDF fonts, so it writes Latin text in the WinAnsi character set only. For other scripts, use an external engine such as `--pdf-engine=lualatex`."),
        ("Does the PDF include bookmarks and links?", "Yes. It writes bookmarks in `/Outlines`, links, tables, code blocks, callouts, footnotes, and JPEG or PNG images."),
        ("Is the PDF accessible?", "The engine tags each PDF for PDF/UA, including alt text for figures."),
        ("Is the PDF output reproducible?", "Yes. With `SOURCE_DATE_EPOCH` set, every run writes identical bytes."),
        ("Does the embedded engine work in compat mode?", "No. It is a native feature, and compat mode calls the 15 external engines of `--pdf-engine` just like Pandoc 3.13."),
    ],
}

LLM_RAG = {
    "title": "Documents for LLM and RAG pipelines with Weavon",
    "description": "Turn web pages, office files, and PDF into clean Markdown and token-sized JSON Lines chunks with heading paths for retrieval-augmented generation.",
    "h1": "Turn documents into clean input for LLMs",
    "crumb": "LLM and RAG",
    "graph": GRAPH_HOWTO,
    "art": "docs",
    "answer": "Weavon converts web pages, office files, and PDF into clean Markdown and token-sized JSON Lines chunks for RAG.",
    "body": f"""<section id="clean" aria-labelledby="clean-title">
<h2 id="clean-title">Clean Markdown from any input</h2>
{_cmds([
    ("--main-content", "Keeps the main article and drops navigation bars and footers."),
    ("--clean", "Removes raw HTML, attributes, and layout wrappers."),
    ("--base-url", "Resolves relative links into full URLs."),
    ("-t llm-markdown", "Applies all three cleanup settings in one option."),
])}
<p class="prose">The same pipeline reads DOCX, ODT, EPUB, LaTeX, and all 52 supported input formats.</p>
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
    ("./pandoc-python-node-bindings.html", "Python and Node bindings", "Call weavon.chunk directly inside your ingestion service."),
    ("./pandoc-server-rust.html", "HTTP server", "Stream raw documents to `POST /v1/chunk` over HTTP."),
    ("./pandoc-wasm-browser.html", "Browser WebAssembly", "Chunk documents client-side in WebAssembly."),
])}""",
    "howto": {
        "name": "Prepare a web page for a RAG pipeline with Weavon",
        "description": "Extract the article of a web page as clean Markdown, and then split it into chunks for a vector store.",
        "time": "PT5M",
        "tools": ["Weavon"],
        "steps": [
            {"id": "step-extract", "name": "Extract the article", "text": "Keep the main content and write clean Markdown.", "code": "weavon page.html --main-content -t llm-markdown -o page.md"},
            {"id": "step-chunk", "name": "Split it into chunks", "text": "Write chunks of at most 512 estimated tokens as JSON Lines.", "code": "weavon chunk page.md --max-tokens 512 -o chunks.jsonl"},
            {"id": "step-load", "name": "Load the chunks", "text": "Read each line of `chunks.jsonl`, embed the `markdown` field, and store `heading_path` with it as metadata."},
        ],
    },
    "faqs": [
        ("How do I convert a web page to Markdown for an LLM?", "Run `weavon page.html --main-content -t llm-markdown -o page.md`. `--main-content` keeps the main article, and `llm-markdown` removes raw HTML and wrappers."),
        ("What does weavon chunk output?", "It writes JSON Lines. Each chunk contains `heading_path`, `markdown`, `token_estimate`, `char_count`, and its block range."),
        ("How do I control chunk size?", "Pass `--max-tokens N` and optionally `--overlap-tokens M`. The token count is a fast estimate, not one model-specific tokenizer."),
        ("Can Weavon generate llms.txt files?", "Yes. `--emit-llms-txt` writes `llms.txt` and `llms-full.txt` for a batch of documents."),
        ("Can Weavon read PDF files for RAG?", "Yes, with the opt-in Cargo feature `reader-pdf` for born-digital PDF. Scanned pages perform no OCR and emit `W_PDF_SCANNED_PAGE_NEEDS_OCR`."),
        ("Can I chunk documents in Node.js or the browser?", "Yes. The WebAssembly module exposes the same `chunk` operation, and the playground runs it locally."),
    ],
}

# --------------------------------------------------------------------------
# Six new high-intent developer guide pages

PDF_NO_LATEX = {
    "title": "Convert Markdown to PDF without LaTeX using Weavon",
    "description": "Convert Markdown to PDF without installing TeX Live, LaTeX, or headless Chrome. Weavon writes tagged PDF 1.7 in one 9.38 MB Rust binary.",
    "h1": "Convert Markdown to PDF without LaTeX",
    "crumb": "PDF without LaTeX",
    "graph": GRAPH_HOWTO,
    "art": "docs",
    "answer": "Run `weavon paper.md --pdf-engine=embedded -o paper.pdf` to write tagged PDF 1.7 with no TeX Live, no Chromium, and no external binaries.",
    "body": f"""<section id="why" aria-labelledby="why-title">
<h2 id="why-title">Skip gigabytes of TeX Live</h2>
<p class="prose">Traditional Pandoc PDF builds install hundreds of megabytes of TeX packages or a headless browser. Weavon embeds a pure-Rust PDF 1.7 writer inside the same 9.38 MB binary.</p>
{_swap(("Pandoc plus TeX Live", "apt-get install texlive-xetex\npandoc report.md -o report.pdf"), ("Weavon alone", "weavon report.md --pdf-engine=embedded -o report.pdf"))}
</section>
<section id="compare-engines" aria-labelledby="compare-engines-title">
<h2 id="compare-engines-title">PDF engine tradeoffs</h2>
<div class="table-scroll"><table id="pdf-engine-table"><caption>How Weavon embedded PDF compares with external PDF engines.</caption>
<thead><tr><th scope="col">Engine</th><th scope="col">Extra install</th><th scope="col">Runs in sandbox</th><th scope="col">Best fit</th></tr></thead>
<tbody>
<tr><th scope="row">Weavon <code>embedded</code></th><td>None (9.38 MB total)</td><td>Yes, empty PATH</td><td>CI, Docker, browser WASM, Latin text reports</td></tr>
<tr><th scope="row"><code>lualatex</code> or <code>xelatex</code></th><td>TeX Live (hundreds of MB to 4 GB)</td><td>Spawns external process</td><td>Complex math macros, CJK, Arabic, academic journals</td></tr>
<tr><th scope="row"><code>weasyprint</code> or Chrome</th><td>Python plus Cairo or Chromium</td><td>Spawns external process</td><td>Complex CSS paged-media layouts</td></tr>
</tbody></table></div>
</section>
<section id="included" aria-labelledby="included-title">
<h2 id="included-title">What works out of the box</h2>
{_checks([
    "Headings and clickable `/Outlines` bookmarks",
    "Tables, fenced code blocks, and footnotes",
    "Embedded JPEG and PNG images with alt text",
    "PDF/UA accessibility structure tags",
    "Deterministic bytes via `SOURCE_DATE_EPOCH`",
    "Docker image `ghcr.io/weavon/weavon` with no TeX",
])}
<p class="prose small muted">Embedded PDF uses standard PDF fonts for Latin text (WinAnsi) and warns with <code>W_PDF_UNSUPPORTED_RAW_LATEX</code> on raw TeX blocks.</p>
</section>
<section id="steps" aria-labelledby="steps-title">
<h2 id="steps-title">Build your first PDF without LaTeX</h2>
<!--steps-->
</section>
{_related([
    ("./embedded-pdf.html", "Embedded PDF reference", "Full feature list, PDF reader support, and known limits."),
    ("./pandoc-wasm-browser.html", "Browser WebAssembly", "Export Markdown to PDF 1.7 completely client-side."),
    ("./install.html", "Install Weavon", "One-line binary install and distroless Docker image."),
])}""",
    "howto": {
        "name": "Convert Markdown to PDF without LaTeX",
        "description": "Install Weavon and generate a reproducible PDF 1.7 file from Markdown without installing TeX Live.",
        "time": "PT2M",
        "tools": ["Weavon"],
        "steps": [
            {"id": "step-install", "name": "Install Weavon", "text": "Download the 9.38 MB binary with one shell command.", "code": INSTALL_SH},
            {"id": "step-convert", "name": "Write PDF directly", "text": "Pass `--pdf-engine=embedded` to render PDF 1.7 in pure Rust.", "code": "weavon report.md --pdf-engine=embedded -o report.pdf"},
            {"id": "step-docker", "name": "Run in CI or Docker", "text": "Use the distroless container image with no TeX layer and deterministic timestamps.", "code": 'SOURCE_DATE_EPOCH=1700000000 docker run --rm -v "$PWD:/data" \\\n  ghcr.io/weavon/weavon report.md --pdf-engine=embedded -o report.pdf'},
        ],
    },
    "faqs": [
        ("Can I convert Markdown to PDF without installing LaTeX?", "Yes, run `weavon report.md --pdf-engine=embedded -o report.pdf`. Weavon renders PDF 1.7 directly in Rust without TeX Live or any external helper."),
        ("Does Weavon still support LaTeX PDF engines when I need them?", "Yes. Weavon supports all 15 external `--pdf-engine` backends from Pandoc 3.13, including `lualatex`, `xelatex`, `pdflatex`, `typst`, and `weasyprint`."),
        ("Why is embedded PDF limited to Latin text?", "The built-in engine writes standard PDF fonts in the WinAnsi character set to keep the binary small and free of bundled font licences. Use `--pdf-engine=lualatex` for non-Latin scripts."),
        ("Can I build PDFs inside a minimal Docker image?", "Yes. `ghcr.io/weavon/weavon` contains no shell and no TeX installation, yet generates PDF 1.7 directly."),
    ],
}

LUA_FILTERS = {
    "title": "Run Pandoc Lua filters in Rust with Weavon",
    "description": "Weavon embeds Lua 5.4.8 and LPeg 1.1.0 with 468 of 468 Pandoc 3.13 Lua API names matching, running Lua filters 6 times faster.",
    "h1": "Run Pandoc Lua filters in Rust",
    "crumb": "Lua filters",
    "graph": GRAPH_HOWTO,
    "art": "terminal",
    "answer": "Weavon compiles Lua 5.4.8 and LPeg 1.1.0 into the binary and matches all 468 of 468 Pandoc 3.13 Lua API names.",
    "body": f"""<section id="parity" aria-labelledby="parity-title">
<h2 id="parity-title">Full Lua 5.4 API parity at Rust speed</h2>
{_tiles([
    ("filter", "468 of 468", "Pandoc 3.13 Lua APIs match"),
    ("gauge", "5.51 ms", "Lua filter startup CPU, Pandoc needs 21.49 ms"),
    ("layers", "782 ms", "1.29 MB filter CPU, Pandoc needs 4,887 ms"),
    ("equal-ok", "LPeg 1.1.0", "Bundled for custom readers"),
])}
</section>
<section id="example" aria-labelledby="example-title">
<h2 id="example-title">Your existing Lua filters run unchanged</h2>
<p class="prose">Pass <code>--lua-filter</code>, <code>-f reader.lua</code>, or <code>-t writer.lua</code> just as you do in Pandoc. You can also run standalone scripts with <code>weavon lua</code>.</p>
<pre><code>-- shift-headings.lua
function Header(el)
  el.level = math.min(el.level + 1, 6)
  return el
end</code></pre>
<pre><code>weavon guide.md --lua-filter shift-headings.lua -o guide.html</code></pre>
</section>
<section id="api-coverage" aria-labelledby="api-coverage-title">
<h2 id="api-coverage-title">What is included in the runtime</h2>
{_checks([
    "Full `pandoc` module constructors and AST traversal",
    "`pandoc.utils`, `pandoc.path`, `pandoc.json`, and `pandoc.system`",
    "Bundled LPeg 1.1.0 and `re` grammar library",
    "Custom Lua readers (`-f custom.lua`) and writers (`-t custom.lua`)",
    "JSON filters (`--filter`) when you need external processes",
    "In-process Python and Node AST `walk` filters without Lua",
])}
</section>
<section id="steps" aria-labelledby="steps-title">
<h2 id="steps-title">Test your Lua filters on Weavon</h2>
<!--steps-->
</section>
{_related([
    ("./pandoc-replacement.html", "Migration guide", "Link pandoc to Weavon so Makefiles run unchanged."),
    ("./pandoc-python-node-bindings.html", "Python and Node bindings", "Write typed AST filters directly in Python or TypeScript."),
    ("./benchmarks.html", "Benchmarks", "See the full Lua filter CPU and memory measurements."),
])}""",
    "howto": {
        "name": "Run existing Pandoc Lua filters with Weavon",
        "description": "Install Weavon, run an existing Lua filter, and compare output bytes with Pandoc 3.13.",
        "time": "PT3M",
        "tools": ["Weavon"],
        "steps": [
            {"id": "step-run", "name": "Run your Lua filter", "text": "Invoke Weavon with the same `--lua-filter` flag that Pandoc uses.", "code": "weavon doc.md --lua-filter filter.lua -o out.html"},
            {"id": "step-compat", "name": "Check exact Pandoc parity", "text": "Pass `--compat=pandoc-3.13` to verify byte-identical output against Pandoc.", "code": "weavon --compat=pandoc-3.13 doc.md --lua-filter filter.lua -o weavon.html"},
            {"id": "step-script", "name": "Run standalone Lua scripts", "text": "Use `weavon lua` or `pandoc lua` for scripts that import the `pandoc` modules.", "code": "weavon lua inspect.lua doc.md"},
        ],
    },
    "faqs": [
        ("How many Pandoc Lua APIs does Weavon support?", "All 468 of 468 Pandoc 3.13 Lua 5.4 API names match, including `pandoc.utils`, `pandoc.path`, `pandoc.json`, `pandoc.mediabag`, and LPeg 1.1.0."),
        ("How fast are Lua filters in Weavon?", "On the 1.29 MB Markdown identity Lua filter benchmark, Weavon takes 782.34 ms CPU compared with 4,887.11 ms in Pandoc 3.13, more than 6 times faster."),
        ("Do custom Lua readers and writers work?", "Yes. Pass `-f custom.lua` for a custom reader or `-t custom.lua` for a custom writer, with LPeg 1.1.0 built in."),
        ("Can I write filters in Python or JavaScript instead of Lua?", "Yes. Both `bindings/python` and `bindings/node` expose a typed Pandoc AST and a bottom-up `walk` function inside your host process."),
    ],
}

DOCX_DIFF = {
    "title": "Compare Word DOCX files with tracked changes in Weavon",
    "description": "Diff two Word DOCX or Markdown documents from the CLI with weavon diff. Export native Word tracked changes, PDF redlines, HTML, or CriticMarkup.",
    "h1": "Compare Word DOCX files with tracked changes",
    "crumb": "Word DOCX diff",
    "graph": GRAPH_HOWTO,
    "art": "diff",
    "answer": "`weavon diff old.docx new.docx -o redline.docx` compares documents semantically and writes native Word tracked changes.",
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
<p class="prose">Because diff operates on the parsed document tree, you can compare Markdown against DOCX or run <code>weavon.diff()</code> inside Python, Node.js, HTTP, or the <a href="./playground.html">browser playground</a>.</p>
<pre><code>import weavon

docx_bytes = weavon.diff(old_md, new_md, "docx", author="Review")
pdf_bytes = weavon.diff(old_md, new_md, "pdf")</code></pre>
</section>
<section id="steps" aria-labelledby="steps-title">
<h2 id="steps-title">Generate a redline in three steps</h2>
<!--steps-->
</section>
{_related([
    ("./better-pandoc.html", "Native workflows", "Combine semantic diff with batch builds and CI linting."),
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
    "description": "Replace pandoc-server with weavon server. 67,813 of 67,828 server matrix units match over HTTP and CGI, plus raw-byte native routes and Prometheus metrics.",
    "h1": "Serve document conversions over HTTP and CGI",
    "crumb": "HTTP server",
    "graph": GRAPH_HOWTO,
    "art": "speed",
    "answer": "`weavon server` drops in for `pandoc-server` and `pandoc-server.cgi`, and adds raw-byte REST endpoints, in-process PDF, health checks, and Prometheus metrics.",
    "body": f"""<section id="server-parity" aria-labelledby="server-parity-title">
<h2 id="server-parity-title">Verified HTTP and CGI parity</h2>
{_tiles([
    ("server", "[[server_pct]]", "Server matrix units equal"),
    ("equal-ok", "25 of 25", "HTTP and CGI parity groups"),
    ("check", "120 of 120", "Contract cases pass"),
    ("size", "9.38 MB", "Single stripped binary"),
])}
</section>
<section id="routes" aria-labelledby="routes-title">
<h2 id="routes-title">Compatible routes plus fast native endpoints</h2>
<p class="prose">Start the server as <code>pandoc-server</code> for strict compat mode, or run <code>weavon server</code> to enable raw-byte native routes with no JSON or Base64 overhead.</p>
{_cmds([
    ("POST / and /batch", "Full `pandoc-server` JSON API over HTTP and `pandoc-server.cgi`."),
    ("POST /v1/convert", "Takes raw document bytes and returns raw output, including `to=pdf`."),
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
    ("./pandoc-replacement.html", "Migration guide", "How compat mode guarantees Pandoc 3.13 responses."),
    ("./markdown-to-pdf-without-latex.html", "PDF without LaTeX", "Generate PDF responses in-process with zero TeX dependencies."),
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
        ("Does it support CGI mode?", "Yes. Run the binary under the name `pandoc-server.cgi`, and it speaks the exact CGI protocol of Pandoc."),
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
    ("./pandoc-python-node-bindings.html", "Python and Node bindings", "Use the same WASM bundle in Node.js, Vite, and Rollup."),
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
    "description": "Replace pypandoc and node-pandoc with Weavon. Call libweavon_c in Python via ctypes or WebAssembly in Node.js 22 and Vite with typed AST filters.",
    "h1": "Convert documents in Python and Node without a subprocess",
    "crumb": "Python and Node",
    "graph": GRAPH_HOWTO,
    "art": "coding",
    "answer": "Weavon runs inside your Python or Node.js process with no `pandoc` binary, no subprocess overhead, and a typed AST for filters.",
    "body": f"""<section id="python" aria-labelledby="python-title">
<h2 id="python-title">Python and drop-in pypandoc</h2>
<p class="prose">The Python package calls <code>libweavon_c</code> through standard <code>ctypes</code> with zero third-party packages. Switch one import line to move existing <code>pypandoc</code> calls into the process.</p>
<pre><code>from weavon import compat as pypandoc

html = pypandoc.convert_text("# Hello", "html", format="md")
pypandoc.convert_file("report.md", "pdf", outputfile="report.pdf")</code></pre>
<p class="prose">Need native operations? Import <code>weavon</code> directly for <code>diff</code>, <code>chunk</code>, <code>lint</code>, and typed bottom-up AST filters with <code>parse</code>, <code>walk</code>, and <code>render</code>.</p>
</section>
<section id="node" aria-labelledby="node-title">
<h2 id="node-title">Node.js, TypeScript, and Vite</h2>
<p class="prose">The Node package runs the WebAssembly module on Node.js 22 or later with zero npm dependencies and full TypeScript AST types. The <code>weavon/vite</code> plugin turns Markdown imports into ES modules.</p>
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
    ("gauge", "9.62 ms", "100 KB Markdown in Node.js"),
    ("code", "6.48 ms", "100 KB CommonMark in Node.js"),
    ("shield", "64 MiB", "Sandboxed C ABI buffer limit"),
    ("package", "0 deps", "No pip or npm dependencies"),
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
        "description": "Build the C library for Python or the WebAssembly module for Node.js and install the local binding package.",
        "time": "PT5M",
        "tools": ["Rust 1.99 or later", "Python 3 or Node.js 22"],
        "steps": [
            {"id": "step-python", "name": "Build and install Python bindings", "text": "Compile `weavon-c`, install `./bindings/python`, and point `WEAVON_LIB_PATH` to the shared library.", "code": PYTHON_INSTALL},
            {"id": "step-node", "name": "Build and install Node.js bindings", "text": "Compile `weavon-wasm` with the `pdf` feature and install `./bindings/node`.", "code": NODE_INSTALL},
            {"id": "step-filter", "name": "Run a typed filter in process", "text": "Parse, walk, and render without spawning a separate filter executable.", "code": 'python3 -c \'import weavon; print(weavon.convert("*Fast*", "html", "markdown"))\''},
        ],
    },
    "faqs": [
        ("How does Weavon replace pypandoc?", "Change your import to `from weavon import compat as pypandoc`. `convert_text`, `convert_file`, and `get_pandoc_version` run in-process via `ctypes` with no `pandoc` binary."),
        ("Does the Python package require compiled Cython or PyO3 wheels?", "No. It uses Python's standard `ctypes` module to call `libweavon_c` with zero third-party Python dependencies."),
        ("Which Node.js version does `bindings/node` require?", "It requires Node.js 22 or later, ships complete TypeScript definitions in `index.d.ts`, and has zero npm dependencies."),
        ("Can I write Pandoc AST filters in Python or TypeScript?", "Yes. Both bindings provide `parse`, bottom-up `walk`, node constructors, and `render` inside your host process."),
    ],
}

# --------------------------------------------------------------------------
# Core utility pages

INSTALL = {
    "title": "Install Weavon on macOS, Linux, and Windows",
    "description": "Install Weavon with one line on macOS, Linux, or Windows, link it as pandoc, or install via Homebrew, Scoop, Cargo, Docker, Python, or Node.",
    "h1": "Install Weavon",
    "crumb": "Install",
    "graph": ["HowTo", "BreadcrumbList", "FAQPage"],
    "scripts": ["index.js"],
    "answer": "Run one line to install v0.1.0, and add `--as-pandoc` to link the `pandoc` command.",
    "body": f"""<section id="steps" aria-labelledby="steps-title">
<h2 id="steps-title">Install the command line</h2>
<!--steps-->
</section>
<section id="more" aria-labelledby="more-title">
<h2 id="more-title">Package managers, CI, and editors</h2>
<!--install-more-->
</section>
<section id="releases" aria-labelledby="releases-title">
<h2 id="releases-title">Prebuilt binaries</h2>
{_checks(["macOS on arm64 and x86_64", "Linux on x86_64 and arm64", "Windows on x86_64", "SHA-256 verification before install"])}
<p class="prose">Installers download from the <a href="https://github.com/weavon/weavon/releases">v0.1.0 release</a>. Run <code>sh install.sh --help</code> for options.</p>
</section>
<section id="source" aria-labelledby="source-title">
<h2 id="source-title">Build from source</h2>
<p class="prose">Requires Rust 1.99 or later and a C compiler for bundled Lua 5.4.8 and LPeg 1.1.0.</p>
<pre><code>git clone https://github.com/weavon/weavon
cd weavon
cargo build --release -p weavon-cli</code></pre>
</section>
<section id="completions" aria-labelledby="completions-title">
<h2 id="completions-title">Shell completions</h2>
<p class="prose">Generate completion scripts for zsh, bash, fish, and PowerShell.</p>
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
            {"id": "step-link", "name": "Use Weavon as pandoc", "text": "Run the installer with `--as-pandoc`, or make a link with the name `pandoc`. Under this name, Weavon behaves as Pandoc 3.13.", "code": INSTALL_AS_PANDOC},
            {"id": "step-verify", "name": "Verify the pandoc link", "text": "The first line is `pandoc 3.13`, and the second line names Weavon.", "code": "pandoc --version"},
        ],
    },
    "faqs": [
        ("Which platforms have prebuilt Weavon binaries?", "The v0.1.0 release provides binaries for macOS (arm64 and x86_64), Linux (x86_64 and arm64), and Windows (x86_64). Installers detect your platform automatically."),
        ("What do I need to build Weavon from source?", "You need Rust 1.99 or later and a C compiler, which compiles the bundled Lua 5.4.8 and LPeg 1.1.0 C sources."),
        ("How do I install the Python package?", "Build the C library with `cargo build -p weavon-c --profile dist-lib`, install with `pip install ./bindings/python`, and set `WEAVON_LIB_PATH`."),
        ("How do I install the Node package?", "Build WebAssembly with `cargo build -p weavon-wasm --target wasm32-unknown-unknown --profile dist --features pdf`, then run `npm install ./bindings/node` on Node.js 22 or later."),
        ("How do I uninstall Weavon?", "Delete the `weavon` binary and the `pandoc` symlink if you created one, or run `cargo uninstall weavon-cli` for Cargo installs."),
    ],
}

BENCHMARKS = {
    "title": "Weavon benchmarks against Pandoc 3.13, Carta, and ferrodoc",
    "description": "Wall time, CPU time, peak memory, binary size, and WebAssembly bundle size of Weavon, Pandoc 3.13, Carta, and ferrodoc on an Apple M1.",
    "h1": "Measured speed, memory, and binary size",
    "crumb": "Benchmarks",
    "graph": ["TechArticle", "Dataset", "BreadcrumbList"],
    "art": "speed",
    "answer": "Every number comes from one Apple M1, and Weavon writes the same bytes as Pandoc 3.13 in every timed case.",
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
}

# --------------------------------------------------------------------------
# LLMs files

LLMS_TXT = f"""# Weavon

> Weavon is a document converter in Rust that is compatible with Pandoc 3.13. It reads and writes the same formats and accepts the same options, and for most documents its output is equal to the output of Pandoc 3.13, byte for byte. It is free software under the MIT licence or the Apache License 2.0, and it is not affiliated with the Pandoc project.

## Direct answers

- [[units_pass]] of [[units_total]] conformance units are equal to Pandoc 3.13 ([[units_pct]]). 46 units differ on purpose, and 0 units regress.
- [[server_equal]] of [[server_total]] server matrix units are equal over HTTP and CGI ([[server_pct]]), and [[server_deliberate]] units differ on purpose.
- [[lua_equal]] of [[lua_total]] Pandoc 3.13 Lua 5.4 API names are equal ([[lua_pct]]).
- [[in_pass]] of [[in_total]] input formats and [[out_pass]] of [[out_total]] output formats pass, and so do [[ext_pass]] of [[ext_total]] extensions and [[opt_pass]] of [[opt_total]] options. No entry fails.
- Syntax highlighting covers all 194 of 194 Pandoc 3.13 built-in languages using 62 KDE language definitions (plus the shared Alerts helper) and 132 clean-room Rust definitions embedded in `clean-syntaxes.zlib`, with 0 differences across 13,986 replay cases.
- On 1 MB inputs and 106 KB DOCX on a quiet Apple M1, Weavon is [[speed_span]] faster than Pandoc 3.13 in wall time (16.8 to 46.1 times on conversions) and uses 4.2 to 17.5 times less peak RSS. Cold start takes 2.65 ms and 2.5 MiB RSS compared with 29.94 ms and 36.7 MiB for Pandoc 3.13.
- In a quiet Apple M1 11-case head-to-head run against Carta 0.0.16, ferrodoc 1.0.1, and Pandoc 3.13 (21 interleaved `posix_spawn` runs), Weavon beat Carta on all 11 cases in speed (1.13x to 1.77x faster default, 1.22x to 1.67x with `--mathml`), peak RSS (1.04x to 3.66x lower), and instructions, beat ferrodoc on all 10 supported cases in speed (1.20x to 3.82x faster), peak RSS (1.04x to 3.00x lower), and instructions, and was the only tool byte-equal to Pandoc 3.13 in all 11 cases (Carta matched 4, ferrodoc matched 3).
- The stripped `dist` ARM64 binary is 9.38 MB (8.94 MiB, 9,377,504 bytes, with 9,432,128 bytes or 9.43 MB shipped before `strip`), which is 20.8 times smaller than Pandoc 3.13 (195.35 MB), 18.6% smaller than Carta 0.0.16 binary alone (11.52 MB), and 42.7% smaller than Carta plus its required `syntax/` directory (16.37 MB).
- The `dist` CLI and the published `ghcr.io/weavon/weavon` container image build with `panic = "abort"` (exit code 62 on internal error, so run long-lived servers with `--restart` or behind a supervisor). The `dist-lib` profile keeps `panic = "unwind"` for the C ABI, Python bindings, and source-built Docker images (`docker build --build-arg WEAVON_SOURCE=source .`) for in-process `catch_unwind` HTTP 500 recovery. The Node bindings run the `dist` WebAssembly module, where a panic traps inside the WebAssembly instance while the Node process continues, and the Vite plugin resets automatically.
- To use Weavon as a drop-in Pandoc, make a link named pandoc with `ln -s "$(command -v weavon)" ~/.local/bin/pandoc`, or give `--compat=pandoc-3.13`.
- `--pdf-engine=embedded` writes PDF 1.7 in pure Rust with no TeX. It uses the standard PDF fonts, so it writes Latin text only (WinAnsi).
- The `weavon-wasm` core bundle (`dist`) is 1.86 MiB (1,952,445 bytes) gzipped (4.21 MiB raw) and converts 100 KB Markdown to HTML in 9.62 ms and 100 KB CommonMark to HTML in 6.48 ms in Node.js, and adding `--features pdf` gives 2.04 MiB (2,133,909 bytes) gzipped (4.67 MiB raw).
- Install on macOS and Linux with `{INSTALL_SH}`, and add `sh -s -- --as-pandoc` to also get a pandoc command. On Windows, run `{INSTALL_PS1}` in PowerShell. Homebrew users run `{BREW_INSTALL}`, and Cargo users run `{CARGO_BINSTALL}`.

## Pages

- [Overview]({D.SITE_URL}/): what Weavon is, measured parity, speed, native mode, and known limits.
- [Playground]({D.SITE_URL}/playground.html): the WebAssembly module in the browser.
- [Benchmarks]({D.SITE_URL}/benchmarks.html): every measurement, the comparison with Carta and ferrodoc, SVG plots, and the method.
- [Compatibility]({D.SITE_URL}/dashboard.html): the status of each format, extension, and option.
- [Install]({D.SITE_URL}/install.html): one-line installers, Homebrew, Scoop, Cargo, GitHub Actions, Docker, pre-commit, Python, Node.js, VS Code, Neovim, and the pandoc link.
- [Migration guide]({D.SITE_URL}/pandoc-replacement.html): run Weavon as pandoc, and where the output can differ.
- [Performance deep dive]({D.SITE_URL}/faster-pandoc.html): speed and memory results on Apple M1.
- [Native workflows]({D.SITE_URL}/better-pandoc.html): project files, batch builds, watch, lint, diagrams, and static site dialects.
- [Compare tools]({D.SITE_URL}/pandoc-vs-weavon.html): side-by-side comparison of Pandoc 3.13, Carta, ferrodoc, and Weavon.
- [Alternatives]({D.SITE_URL}/best-pandoc-alternative.html): how to choose a document converter.
- [PDF without LaTeX]({D.SITE_URL}/markdown-to-pdf-without-latex.html): convert Markdown to PDF 1.7 without TeX Live.
- [Embedded PDF]({D.SITE_URL}/embedded-pdf.html): pure-Rust PDF 1.7 engine details and limits.
- [LLM and RAG]({D.SITE_URL}/llm-rag-pipeline.html): clean Markdown and JSON Lines chunks.
- [Lua filters]({D.SITE_URL}/pandoc-lua-filters-rust.html): Lua 5.4.8, LPeg 1.1.0, and 468 of 468 Pandoc Lua APIs.
- [Word DOCX diff]({D.SITE_URL}/docx-diff-tracked-changes.html): semantic diff with native Word tracked changes and PDF redlines.
- [HTTP server]({D.SITE_URL}/pandoc-server-rust.html): drop-in pandoc-server, CGI mode, and raw-byte REST endpoints.
- [Browser WebAssembly]({D.SITE_URL}/pandoc-wasm-browser.html): client-side conversion, diff, chunk, and lint in WebAssembly.
- [Python and Node bindings]({D.SITE_URL}/pandoc-python-node-bindings.html): in-process pypandoc compat, ctypes C ABI, Node.js 22, and Vite plugin.

## Data

- [facts.json]({D.SITE_URL}/data/facts.json): key facts with their sources.
- [latest.json]({D.SITE_URL}/data/latest.json): the compatibility report.
- [benchmarks-0.1.0.json]({D.SITE_URL}/data/benchmarks-0.1.0.json): the benchmark tables.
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
        f"| {r['name']} | {r['weavonMs']:,.1f} ms | {r['pandocMs']:,.1f} ms | {r['speedup']:.1f}x | {r['weavonPeakRssMiB']:.1f} MiB | {r['pandocPeakRssMiB']:.1f} MiB |"
        for r in bench["wallTime"]["rows"]
    )
    summary = "\n".join(f"| {r['name']} | {r['weavon']} | {r['pandoc']} | {r['ratio']} |" for r in bench["release"]["summary"])
    comp = bench["competitors"]

    def cell(result: dict, key: str) -> str:
        if not result["supported"]:
            return "not run"
        parity = "reference" if key == "pandoc" else ("same bytes" if result["byteEqual"] else "differs")
        return f"{result['fastestWallMs']:,.1f} ms, {result['peakRssMiB']:g} MiB, {parity}"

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

> Weavon is a document converter in Rust that is compatible with Pandoc 3.13. This file describes version {D.WEAVON_VERSION}. Weavon is free software under the MIT licence or the Apache License 2.0. The source is at https://github.com/weavon/weavon and the website is at https://weavon.github.io/weavon/. Weavon is not affiliated with the Pandoc project. The facts in this file are the measurements of the v{D.WEAVON_VERSION} release.

## What Weavon is

Weavon reads and writes the formats of Pandoc 3.13, and it accepts the same command-line options. For most documents, its output is equal to the output of Pandoc 3.13, byte for byte. It is a clean-room implementation, and the project rules forbid reading the Haskell source of Pandoc. The behaviour comes from the Pandoc manual, documented interfaces, and the output of Pandoc 3.13 as a black box. Pandoc runs only in the test tools.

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
- Syntax highlighting covers all 194 of 194 Pandoc 3.13 built-in languages using 62 KDE language definitions (plus the shared Alerts helper) and 132 clean-room Rust definitions embedded in `clean-syntaxes.zlib`, with 0 differences across 13,986 replay cases.

The input formats are {inputs}.

The output formats are {outputs}.

## Differences from Pandoc that a user can see

{differences}

## Compat mode and native mode

- Compat mode starts when you run the program as pandoc through a link, or when you give --compat=pandoc-3.13. Weavon then behaves as Pandoc 3.13 and the native features are off. Compat mode reads no configuration file and makes no network request that Pandoc would not make.
- Native mode starts when you run the program as weavon. Weavon accepts the same command line and adds native workflows. Each native extension has the prefix x_.

## Native subcommands and features

- weavon build and --output-dir convert many files in parallel with -j N, and weavon watch converts again when an input changes.
- weavon.yaml is a project file with named profiles that you pick with --profile NAME. --print-config prints each value and its origin. Keys that run programs or write files apply only from a trusted file with --trust-config, and x_include includes other files inside the project root.
- weavon diff OLD NEW is a semantic diff, block by block and word by word. It writes Word tracked changes (DOCX), CriticMarkup, HTML with ins and del, Markdown, JSON, or a PDF redline.
- weavon chunk writes JSON Lines chunks for RAG, with heading_path, markdown, token_estimate, char_count, block_start, and block_end. --max-tokens N sets the size.
- weavon lint checks 10 accessibility and DocOps rules and writes human text, JSON, or SARIF 2.1.0, which you pick with --diagnostics=human, --diagnostics=json, or --diagnostics=sarif.
- weavon fmt formats Markdown and refuses output whose document tree differs from the input, and weavon fmt --check fails on unformatted files.
- weavon inspect prints the format, the extensions, and the tree, and weavon doctor checks the environment.
- --main-content, --clean, --base-url, and -t llm-markdown make clean Markdown from HTML for LLMs, and --emit-llms-txt writes llms.txt and llms-full.txt for a batch.
- -f obsidian reads callouts, alerts, embeds, block references, and tags. The writers docusaurus-mdx, mkdocs-md, hugo-md, starlight-md, and myst-md write static site dialects.
- x_crossref numbers figures, tables, equations, listings, and sections, and x_diagrams draws Mermaid, Graphviz DOT, and D2 as SVG in pure Rust.
- --resolve-citations=lockfile resolves doi, arxiv, pmid, and isbn keys from weavon-citations.lock.json with no network request.
- --math-svg writes TeX math as SVG in HTML, with no MathJax.
- With SOURCE_DATE_EPOCH set, DOCX, EPUB, ODT, PPTX, and embedded PDF output is byte-identical.
- weavon server is compatible with pandoc-server, and it adds GET /healthz, GET /metrics for Prometheus, and POST /v1/convert, /v1/diff, /v1/chunk, and /v1/lint with raw bytes.

## Embedded PDF engine

--pdf-engine=embedded writes PDF 1.7 directly from the document tree, in pure Rust with no unsafe code. It needs no TeX Live and runs no external program, so it works with --sandbox and with an empty PATH. The PDF has bookmarks (/Outlines), links, tables, code blocks, callouts, and footnotes. The engine embeds JPEG and PNG images and tags each PDF for PDF/UA with alt text for figures. With SOURCE_DATE_EPOCH set, the bytes are the same on each run. The engine uses the standard PDF fonts, so it writes Latin text only, in the WinAnsi character set. Raw LaTeX gives the warning W_PDF_UNSUPPORTED_RAW_LATEX. For other text and for raw LaTeX, use an external engine such as --pdf-engine=lualatex. In compat mode, Weavon uses the 15 external engines of --pdf-engine.

## PDF reader

The opt-in Cargo feature reader-pdf reads born-digital PDF in native mode. A tagged PDF gives its blocks from the structure tree, and an untagged page gives headings, paragraphs, lists, and tables from the layout. The reader does no OCR. A page with images and no text goes to a PdfPageFallback hook, or gives the warning W_PDF_SCANNED_PAGE_NEEDS_OCR.

## Bindings and embedding

- Rust uses the weavon crate, with one Cargo feature for each group of formats, for example format-markdown. PolicyHost limits the files, URL hosts, and programs that a conversion can use.
- The C ABI is the weavon-c crate with `include/weavon.h`, for conversion (also PDF), diff, chunks, and lint. Each call runs in a sandbox with no files, no network, and no processes, with input and output limits of 64 MiB.
- Python uses `bindings/python`, which calls the C ABI through ctypes. To install it, run `cargo build -p weavon-c --profile dist-lib` and `pip install ./bindings/python`, and then set `WEAVON_LIB_PATH`. The `dist-lib` profile keeps `panic = "unwind"` so the C library catches panics without aborting the host process.
- Node.js uses `bindings/node`, which runs the `dist` WebAssembly module and has TypeScript types. It needs Node.js 22 or later. A panic traps inside the WebAssembly instance while the Node process continues, and the Vite plugin resets automatically. To install it, run `cargo build -p weavon-wasm --target wasm32-unknown-unknown --profile dist --features pdf`, and then `npm install ./bindings/node`.
- Both bindings run in the process with no subprocess, and they give a typed Pandoc AST and a walk function for filters in the host language.

## WebAssembly

The weavon-wasm crate builds a browser module with an ES module wrapper in `crates/weavon-wasm/js/weavon.mjs`, and it needs no npm package. The operations are convert, convertBytes, diff, chunk, lint, sniffFormat, and version, and each call runs in a sandbox. With the dist profile, the core bundle for Markdown and HTML is 4,415,781 bytes raw (4.21 MiB) and 1,952,445 bytes (1.86 MiB) gzipped, and converts 100 KB Markdown to HTML in 9.62 ms and 100 KB CommonMark to HTML in 6.48 ms in Node.js v22.23.2. Adding `--features pdf` (PDF writer and PDF reader) gives 4,899,614 bytes raw (4.67 MiB) and 2,133,909 bytes (2.04 MiB) gzipped. With `dist-wasm`, the core bundle shrinks to 1,798,658 bytes (1.72 MiB) gzipped at 1.42 times slower speed. The playground at {D.SITE_URL}/playground.html runs it.

## Benchmarks

On 1 MB inputs and 106 KB DOCX on a quiet Apple M1, Weavon is [[speed_span]] faster than Pandoc 3.13 in wall time (16.8 to 46.1 times on conversions) and uses 4.2 to 17.5 times less peak RSS.

This table gives the wall time of the command-line program on a {bench["wallTime"]["method"]["machine"]} with {bench["wallTime"]["method"]["os"]}, measured on {bench["wallTime"]["method"]["date"]}. Each time is the minimum of 21 interleaved `posix_spawn` runs (3 runs for Pandoc 3.13), and the output is byte-equal to Pandoc 3.13 in all 11 conversion cases.

| Conversion | Weavon | Pandoc 3.13 | Speedup | Weavon peak RSS | Pandoc peak RSS |
| --- | ---: | ---: | ---: | ---: | ---: |
{wall}

This table gives the CPU time of release 0.1.0, measured on {bench["release"]["method"]["date"]}.

| Measurement | Weavon | Pandoc | Weavon to Pandoc ratio |
| --- | ---: | ---: | ---: |
{summary}

The stripped Weavon `dist` ARM64 binary is 9,377,504 bytes (9.38 MB, 8.94 MiB), and the shipped ARM64 binary before `strip` is 9,432,128 bytes (9.43 MB). The stripped binary is 20.8 times smaller than Pandoc 3.13 (195,352,064 bytes, 186.30 MiB), 18.6% smaller than Carta 0.0.16 binary alone (11,523,152 bytes, 11.52 MB), and 42.7% smaller than Carta plus its required 4.85 MB `syntax/` directory (16,372,808 bytes, 16.37 MB).

## Comparison with Carta and ferrodoc

On {comp["method"]["date"]}, Weavon, Carta 0.0.16, ferrodoc 1.0.1, and Pandoc 3.13 ran in one quiet session on the same Apple M1. Each cell gives the minimum wall time across 21 interleaved `posix_spawn` runs, peak RSS from `/usr/bin/time -l` (with 5-run interleaved medians confirming the three tightest memory cases), and whether the output has the same bytes as Pandoc 3.13. {comp["method"]["load"]} Weavon beat Carta 0.0.16 in all [[cases]] cases (1.13x to 1.77x faster default, 1.22x to 1.67x with `--mathml`, 1.04x to 3.66x lower peak RSS) and beat ferrodoc 1.0.1 in all [[ferrodoc_ran]] supported cases (1.20x to 3.82x faster, 1.04x to 3.00x lower peak RSS). Weavon wrote the same bytes as Pandoc in all [[cases]] cases, Carta in [[carta_equal]], and ferrodoc in [[ferrodoc_equal]].

| Conversion | {competitor_head} |
| --- | --- | --- | --- | --- |
{competitors}

## Safety

Weavon treats each input as untrusted. Readers stop at limits, and they never stop the program with a panic. The `dist` CLI and the published `ghcr.io/weavon/weavon` container image build with `panic = "abort"` (exit code 62 on internal error, so run long-lived servers with `--restart` or behind a supervisor). The `dist-lib` profile keeps `panic = "unwind"` for the C ABI, Python bindings, and source-built Docker images (`docker build --build-arg WEAVON_SOURCE=source .`). The Node bindings run the `dist` WebAssembly module, where a panic traps inside the WebAssembly instance while the Node process continues, and the Vite plugin resets automatically. For production `weavon server`, run the `dist` binary behind a supervisor for fail-fast restarts, or build with `--profile dist-lib` or `--release` for in-process `catch_unwind` HTTP 500 recovery. The Rust code forbids unsafe code, with audited exceptions in weavon-lua for two calls to the Lua C interface and in weavon-c for C pointers. --sandbox restricts file and network access, as in Pandoc. The HTML writer is not a sanitizer.

## Install

- On macOS and Linux, run `{INSTALL_SH}`.
- For a drop-in Pandoc, run `{INSTALL_AS_PANDOC}`.
- In Windows PowerShell, run `{INSTALL_PS1}`.
- With Homebrew, run `{BREW_INSTALL}`.
- With Scoop, run `scoop bucket add weavon https://github.com/weavon/scoop-bucket` and then `scoop install weavon/weavon`.
- With Cargo, run `{CARGO_BINSTALL}`, or without cargo-binstall run `{CARGO_INSTALL}`.
- In GitHub Actions, add the step `uses: weavon/weavon@v0.1.0` with the input `as-pandoc: true`.
- With Docker, run the image `ghcr.io/weavon/weavon`, which also has a pandoc command.
- With pre-commit, add the repository https://github.com/weavon/weavon at rev v0.1.0 with the hooks weavon-lint and weavon-fmt.
- The VS Code extension is in `plugins/vscode`, and the Neovim plugin is in `plugins/weavon.nvim`.
- To build from source, run `git clone https://github.com/weavon/weavon` and then `cargo build --release -p weavon-cli`. You need Rust 1.99 or later and a C compiler.
- Prebuilt programs for macOS (arm64 and x86_64), Linux (x86_64 and arm64), and Windows (x86_64) are on https://github.com/weavon/weavon/releases under the v0.1.0 tag, and the installers download them from there.
- To use Weavon as pandoc, run `{PANDOC_LINK}`. Under the name pandoc, the first line of --version is "pandoc 3.13" and the second line names Weavon.
"""

"""The page copy of the Weavon website.

`build_site.py` reads this module. In `answer`, `lede`, FAQ and step text,
`code` in backticks becomes a <code> element in the HTML and plain text in
the JSON-LD. `[[name]]` is a number that `build_site.py` derives from the
receipts. Section bodies are HTML.
"""

from __future__ import annotations

import site_data as D

GRAPH_ARTICLE = ["TechArticle", "BreadcrumbList", "FAQPage"]
GRAPH_HOWTO = ["TechArticle", "HowTo", "BreadcrumbList", "FAQPage"]

INSTALL_SH = "curl -fsSL https://weavon.github.io/weavon/install.sh | sh"
INSTALL_AS_PANDOC = "curl -fsSL https://weavon.github.io/weavon/install.sh | sh -s -- --as-pandoc"
INSTALL_PS1 = "irm https://weavon.github.io/weavon/install.ps1 | iex"
CARGO_BINSTALL = "cargo binstall --git https://github.com/weavon/weavon weavon-cli"
CARGO_INSTALL = "cargo install --locked --git https://github.com/weavon/weavon weavon-cli"
PANDOC_LINK = 'ln -s "$(command -v weavon)" ~/.local/bin/pandoc'
PYTHON_INSTALL = 'cargo build -p weavon-c --release\npip install ./bindings/python\nexport WEAVON_LIB_PATH="$PWD/target/release/libweavon_c.dylib"'
NODE_INSTALL = "cargo build -p weavon-wasm --target wasm32-unknown-unknown --profile dist --features pdf\nnpm install ./bindings/node"

# The install widget: key, tab label, command, note (or None), and the
# operating system that selects the tab first ("unix", "windows" or None).
INSTALL_TABS = [
    ("unix", "macOS / Linux", INSTALL_SH, "Downloads the prebuilt v0.1.0 program for your system, checks its SHA-256 checksum, and installs it into `~/.local/bin`.", "unix"),
    ("pandoc", "Drop-in Pandoc", INSTALL_AS_PANDOC, "Also makes `~/.local/bin/pandoc` a link to Weavon. With this name, Weavon behaves as Pandoc 3.13.", None),
    ("windows", "Windows", INSTALL_PS1, "Run this line in PowerShell. It checks the SHA-256 checksum and installs `weavon.exe` for your user.", "windows"),
    ("cargo", "Cargo", CARGO_BINSTALL, f"No `cargo-binstall`? Build from source with `{CARGO_INSTALL}`.", None),
]
INSTALL_TABS_FULL = INSTALL_TABS + [
    ("python", "Python", PYTHON_INSTALL, "The package calls the Weavon C library through `ctypes`.", None),
    ("node", "Node", NODE_INSTALL, "The package runs the WebAssembly module. It needs Node.js 22 or later.", None),
]

# --------------------------------------------------------------------------
# Overview

INDEX = {
    "title": "Weavon: Pandoc 3.13 compatible document converter in Rust",
    "description": "Weavon converts documents with the Pandoc 3.13 command line. It is written in Rust, gives the same output for most documents, and runs in the browser.",
    "h1": 'The Pandoc command line, <span class="accent">rebuilt in Rust</span>',
    "lede": "Weavon reads and writes the formats of Pandoc 3.13 and accepts its options. For most documents, the output is equal byte for byte.",
    "body": """<section class="section" id="compatibility" aria-labelledby="compatibility-title">
<div class="wrap split">
<div class="section-head">
<h2 id="compatibility-title">The output you already expect</h2>
<p>Weavon accepts the Pandoc 3.13 command line. Each test compares the output, the warnings, and the exit code with Pandoc 3.13 as a black box.</p>
<p><a class="text-link" href="./dashboard.html">Read the compatibility report</a></p>
</div>
<div class="table-scroll"><table id="index-status"><caption>Measured for Weavon v[[weavon_version]] on 2026-11-30.</caption>
<thead><tr><th scope="col">Test</th><th scope="col">Result</th></tr></thead>
<tbody>
<tr><th scope="row">Conformance harness</th><td>[[units_pass]] of [[units_total]] units equal ([[units_pct]])</td></tr>
<tr><th scope="row">Input formats</th><td>[[in_pass]] of [[in_total]] pass, 2 partial, 0 fail</td></tr>
<tr><th scope="row">Output formats</th><td>[[out_pass]] of [[out_total]] pass, 1 partial, 0 fail</td></tr>
<tr><th scope="row">Extensions</th><td>[[ext_pass]] of [[ext_total]] pass</td></tr>
<tr><th scope="row">Options</th><td>[[opt_pass]] of [[opt_total]] pass, 9 partial, 0 fail</td></tr>
<tr><th scope="row">Pandoc 3.13 test suite</th><td>2,228 of 2,231 pass</td></tr>
<tr><th scope="row">Real documents</th><td>690 of 690 equal</td></tr>
<tr><th scope="row">Server over HTTP and CGI</th><td>[[server_equal]] of [[server_total]] units equal ([[server_pct]]), [[server_deliberate]] deliberate</td></tr>
<tr><th scope="row">Lua 5.4 API names</th><td>[[lua_equal]] of [[lua_total]] equal ([[lua_pct]])</td></tr>
</tbody></table></div>
</div>
</section>
<section class="section" id="speed" aria-labelledby="speed-title">
<div class="wrap">
<div class="section-head">
<h2 id="speed-title">Less waiting, less memory</h2>
<p>On 1 MB documents, Weavon is [[speed_span]] faster than Pandoc 3.13 in wall time. Each bar is the median of 15 runs on an Apple M1.</p>
</div>
<!--bars-index-->
<p class="small muted" style="margin-top:1.5rem"><a class="text-link" href="./benchmarks.html">See all benchmarks and the method</a></p>
</div>
</section>
<section class="section" id="native" aria-labelledby="native-title">
<div class="wrap">
<div class="section-head">
<h2 id="native-title">More work done in native mode</h2>
<p>Run the program as <code>weavon</code> to add workflows that Pandoc does not have. Compat mode turns them off.</p>
</div>
<dl class="feature-list">
<div><dt><a href="./better-pandoc.html">Semantic diff and Word redlines</a></dt><dd><code>weavon diff</code> compares two documents block by block and word by word. It writes Word tracked changes, CriticMarkup, HTML, Markdown, JSON, or a PDF redline.</dd></div>
<div><dt><a href="./embedded-pdf.html">PDF with no TeX</a></dt><dd><code>--pdf-engine=embedded</code> writes PDF 1.7 in pure Rust, with bookmarks, links, tables, images, and PDF/UA tags.</dd></div>
<div><dt><a href="./llm-rag-pipeline.html">Clean input for LLMs and RAG</a></dt><dd><code>--main-content</code> keeps the article of a web page. <code>weavon chunk</code> writes JSON Lines with heading paths and token estimates.</dd></div>
<div><dt><a href="./better-pandoc.html#workflows">Project files and batch builds</a></dt><dd><code>weavon.yaml</code> profiles, <code>weavon build -j N</code> for many files in parallel, and <code>weavon watch</code> for live rebuilds.</dd></div>
<div><dt><a href="./better-pandoc.html#quality">Lint and format in CI</a></dt><dd><code>weavon lint</code> checks 10 accessibility and DocOps rules and writes SARIF 2.1.0. <code>weavon fmt --check</code> keeps Markdown tidy.</dd></div>
<div><dt><a href="./better-pandoc.html#quality">Diagrams and cross-references</a></dt><dd><code>x_diagrams</code> draws Mermaid, Graphviz DOT, and D2 as SVG with no browser. <code>x_crossref</code> numbers figures, tables, and equations.</dd></div>
</dl>
</div>
</section>
<section class="section" id="embed" aria-labelledby="embed-title">
<div class="wrap split">
<div class="section-head">
<h2 id="embed-title">Run it where your code runs</h2>
<p>Each interface runs the same Rust code in your process. No interface starts a subprocess.</p>
<p><a class="text-link" href="./install.html">Install instructions</a></p>
</div>
<div class="table-scroll"><table id="index-embed"><caption>Interfaces of Weavon [[weavon_version]].</caption>
<thead><tr><th scope="col">Interface</th><th scope="col">How it runs</th></tr></thead>
<tbody>
<tr><th scope="row">Command line</th><td><code>weavon</code>, or the name <code>pandoc</code> through a link</td></tr>
<tr><th scope="row">Rust library</th><td>The <code>weavon</code> crate, with one Cargo feature for each group of formats</td></tr>
<tr><th scope="row">C ABI</th><td>The <code>weavon-c</code> crate and <code>include/weavon.h</code>, with a sandbox for each call</td></tr>
<tr><th scope="row">Python</th><td><code>bindings/python</code> calls the C ABI through <code>ctypes</code></td></tr>
<tr><th scope="row">Node.js</th><td><code>bindings/node</code> runs the WebAssembly module, with TypeScript types</td></tr>
<tr><th scope="row">Browser</th><td>The <code>weavon-wasm</code> module and its ES module wrapper</td></tr>
<tr><th scope="row">Server</th><td><code>weavon server</code>, compatible with <code>pandoc-server</code></td></tr>
</tbody></table></div>
</div>
</section>
<section class="section band" id="browser" aria-labelledby="browser-title">
<div class="wrap">
<div class="section-head">
<h2 id="browser-title">Convert in your browser</h2>
<p>The playground runs the Weavon WebAssembly module on your computer. The core bundle with PDF is about 2.24 MB gzipped, and no document goes to a server.</p>
</div>
<a class="button" href="./playground.html">Open the playground</a>
</div>
</section>
<section class="section" id="limits" aria-labelledby="limits-title">
<div class="wrap split">
<div class="section-head">
<h2 id="limits-title">Known limits</h2>
<p>These limits are measured and documented. The compatibility report has the full list.</p>
</div>
<ul class="caveats">
<li>The embedded PDF engine uses the standard PDF fonts, so it writes Latin text only (the WinAnsi character set). For other scripts, use an external engine such as <code>--pdf-engine=lualatex</code>.</li>
<li>46 conformance units differ on purpose. Each one has a GPL data part or an oracle crash, for example the Pandoc shell completion scripts.</li>
<li>15 units of the full server matrix differ on purpose. The causes are an oracle crash (6 units), the server nesting limit (8 units), and the version text (1 unit).</li>
<li>Weavon has built-in highlighting for 137 languages. Pandoc lists 194 language names.</li>
<li>The default citation style, reference documents, EPUB stylesheet, and labels are Weavon's own files, because the Pandoc files are GPL text.</li>
<li>The prebuilt programs are for macOS (arm64 and x86_64), Linux (x86_64 and arm64), and Windows (x86_64). On other systems, build Weavon from source with Cargo.</li>
</ul>
</div>
</section>""",
    "faqs": [
        ("What is Weavon?", "Weavon is a document converter written in Rust. It is compatible with Pandoc 3.13. It reads and writes the same formats and accepts the same options. It is free software under the MIT licence or the Apache License 2.0."),
        ("Is Weavon a drop-in replacement for Pandoc?", "For most documents, yes. Make a link with the name `pandoc`, or give `--compat=pandoc-3.13`. In the conformance harness, 65,891 of 65,937 units give the same output, warnings, and exit code as Pandoc 3.13."),
        ("How fast is Weavon compared with Pandoc?", "On 1 MB documents on an Apple M1, Weavon is [[speed_span]] faster than Pandoc 3.13 in wall time. Startup takes 4.4 ms, and Pandoc needs 34.7 ms."),
        ("How large is the Weavon program?", "The stripped v0.1.0 program is 13,360,368 bytes (13.4 MB, 12.74 MiB). The Pandoc 3.13 release binary is 186.3 MiB."),
        ("Does Weavon need TeX to make a PDF?", "No. In native mode, `--pdf-engine=embedded` writes PDF 1.7 directly from the document tree. It uses the standard PDF fonts, so it writes Latin text only. For other scripts, use an external engine such as `--pdf-engine=lualatex`."),
        ("Does Weavon run Lua filters?", "Yes. Weavon runs Lua 5.4 filters, custom readers, and custom writers with LPeg 1.1.0. All 468 Pandoc 3.13 Lua API names match."),
        ("Can I use Weavon in a browser?", "Yes. The `weavon-wasm` module converts, compares, chunks, and checks documents in the browser. The core bundle is about 2.05 MB gzipped, and 2.24 MB with the PDF feature. The playground on this site uses it."),
        ("What are compat mode and native mode?", "In compat mode, Weavon behaves as Pandoc 3.13 and the native features are off. Run the program as `pandoc` or give `--compat=pandoc-3.13`. In native mode, the program name `weavon` adds workflows such as `weavon diff`, `weavon chunk`, and `weavon lint`."),
        ("Where is the output of Weavon different from Pandoc?", "46 conformance units differ on purpose. Each one has a GPL data part or an oracle crash. Users can also see differences in the default citation style, the default office styles, the EPUB stylesheet, some labels, and code highlighting."),
        ("Does Weavon contain Pandoc code?", "No. Weavon is a clean-room implementation. The project rules forbid reading the Haskell source of Pandoc. The behaviour comes from the Pandoc manual, documented interfaces, and the output of Pandoc 3.13 as a black box."),
        ("Is Weavon affiliated with the Pandoc project?", "No. Weavon is an independent project. It is not affiliated with the Pandoc project."),
        ("Which platforms does Weavon support?", "The v0.1.0 release has prebuilt programs for macOS (arm64 and x86_64), Linux (x86_64 and arm64), and Windows (x86_64). Install one with `curl -fsSL https://weavon.github.io/weavon/install.sh | sh` or, on Windows, `irm https://weavon.github.io/weavon/install.ps1 | iex`. You can also build Weavon from source with Rust 1.99 or later and a C compiler."),
    ],
}

# --------------------------------------------------------------------------
# Spoke pages

BETTER_PANDOC = {
    "title": "A better Pandoc: native workflows in Weavon",
    "description": "Weavon keeps the Pandoc 3.13 command line and adds project files, batch builds, semantic diff, lint, RAG chunks, diagrams, and a PDF engine with no TeX.",
    "h1": "A better Pandoc for daily document work",
    "crumb": "Better Pandoc",
    "graph": GRAPH_HOWTO,
    "answer": "Weavon is a better Pandoc for teams that need the Pandoc command line and more. In compat mode, it gives the output of Pandoc 3.13. In native mode, it adds project files, batch builds, semantic diff, lint, RAG chunks, and an embedded PDF engine.",
    "body": """<section id="compat" aria-labelledby="compat-title">
<h2 id="compat-title">Keep every Pandoc command</h2>
<div class="prose">
<p>Weavon accepts the Pandoc 3.13 command line. It reads the same 52 input formats and writes the same 77 output formats. Lua filters, JSON filters, templates, defaults files, and <code>--citeproc</code> work as before.</p>
<p>In the conformance harness, [[units_pass]] of [[units_total]] units give the same output, warnings, and exit code as Pandoc 3.13. Compat mode turns off each native feature, so your output does not change.</p>
</div>
</section>
<section id="workflows" aria-labelledby="workflows-title">
<h2 id="workflows-title">Workflows that Pandoc does not have</h2>
<ul class="prose">
<li><strong>Project files.</strong> Weavon finds <code>weavon.yaml</code> in the input folder or in a parent folder. Named profiles select a target with <code>--profile NAME</code>, and <code>--print-config</code> prints each value and its origin.</li>
<li><strong>Batch builds.</strong> <code>weavon build</code> and <code>--output-dir</code> convert many files in parallel with <code>-j N</code>. The workers share file bytes and parsed bibliographies.</li>
<li><strong>Live rebuilds.</strong> <code>weavon watch</code> converts again when a file that the conversion reads changes.</li>
<li><strong>Semantic diff.</strong> <code>weavon diff OLD NEW</code> compares two documents block by block and word by word. It writes Word tracked changes (native <code>&lt;w:ins&gt;</code> and <code>&lt;w:del&gt;</code>), CriticMarkup, HTML, Markdown, JSON, or a PDF redline.</li>
<li><strong>Static site dialects.</strong> <code>-f obsidian</code> reads callouts, embeds, block references, and tags. Five writers make Docusaurus, MkDocs, Hugo, Starlight, and MyST Markdown.</li>
<li><strong>Helpful errors.</strong> An unknown option, format, or extension gets a "did you mean?" hint. <code>--diagnostics=human|json|sarif</code> selects the diagnostic output.</li>
</ul>
</section>
<section id="quality" aria-labelledby="quality-title">
<h2 id="quality-title">Quality checks and authoring tools</h2>
<ul class="prose">
<li><code>weavon lint</code> checks 10 accessibility and DocOps rules in each input format and writes SARIF 2.1.0, for example a skipped heading level or an image with no alternative text.</li>
<li><code>weavon fmt</code> formats Markdown and refuses output whose document tree differs from the input.</li>
<li><code>x_crossref</code> numbers figures, tables, equations, listings, and sections before <code>--citeproc</code> runs.</li>
<li><code>x_diagrams</code> draws Mermaid flowcharts and sequence diagrams, Graphviz DOT, and D2 as SVG in pure Rust, with no browser and no Graphviz program.</li>
<li><code>--resolve-citations=lockfile</code> resolves <code>doi:</code>, <code>arxiv:</code>, <code>pmid:</code>, and <code>isbn:</code> keys from <code>weavon-citations.lock.json</code> with no network request.</li>
<li>With <code>SOURCE_DATE_EPOCH</code> set, DOCX, EPUB, ODT, PPTX, and embedded PDF output is byte-identical on each run.</li>
</ul>
</section>
<section id="safety" aria-labelledby="safety-title">
<h2 id="safety-title">Safer with untrusted input</h2>
<div class="prose">
<p>Weavon treats each input as untrusted. Readers stop at limits for nesting depth, input size, table size, and archive size, and they do not stop the program with a panic. The Rust code forbids <code>unsafe</code> code, with audited exceptions only at the Lua and C interfaces.</p>
<p><code>--sandbox</code> restricts file and network access, as in Pandoc. The HTML writer is not a sanitizer. Raw HTML in the input goes to the output, as in Pandoc.</p>
</div>
</section>
<section id="try" aria-labelledby="try-title">
<h2 id="try-title">Try native mode</h2>
<!--steps-->
</section>""",
    "howto": {
        "name": "Try the native workflows of Weavon",
        "description": "Install Weavon, convert a file as with Pandoc, then use two native workflows.",
        "time": "PT5M",
        "tools": ["A terminal"],
        "steps": [
            {"id": "step-install", "name": "Install Weavon", "text": "Install the prebuilt command-line program with the one-line installer.", "code": INSTALL_SH},
            {"id": "step-convert", "name": "Convert a file as with Pandoc", "text": "Use the same options that you give to Pandoc.", "code": "weavon -f markdown -t html input.md -o output.html"},
            {"id": "step-diff", "name": "Compare two versions", "text": "Write the changes between two documents as Word tracked changes.", "code": 'weavon diff contract-v1.docx contract-v2.docx --author "Legal" -o redline.docx'},
            {"id": "step-lint", "name": "Check documents in CI", "text": "Write a SARIF 2.1.0 log that code review tools can show.", "code": "weavon lint docs/*.md --diagnostics=sarif > lint.sarif"},
        ],
    },
    "faqs": [
        ("What makes Weavon a better Pandoc?", "Weavon keeps the Pandoc 3.13 command line and adds native workflows. They are `weavon.yaml` profiles, parallel batch builds, `weavon watch`, semantic diff with Word tracked changes, lint with SARIF output, RAG chunks, and an embedded PDF engine. It is also smaller and faster."),
        ("Do the native features change the Pandoc output?", "No. The native features are off in compat mode. Run the program as `pandoc` or give `--compat=pandoc-3.13`, and Weavon behaves as Pandoc 3.13."),
        ("What is a native extension?", "A native extension is a Weavon extension with the prefix `x_`, for example `x_crossref` or `x_diagrams`. Pandoc has no extension with this prefix, so the names cannot conflict."),
        ("Can Weavon draw diagrams without a browser?", "Yes. The `x_diagrams` extension draws Mermaid flowcharts and sequence diagrams, Graphviz DOT, and D2 as SVG in pure Rust. It needs no browser and no Graphviz program."),
        ("How does Weavon check documents in CI?", "`weavon lint` checks 10 accessibility and DocOps rules in each input format and writes SARIF 2.1.0. `weavon fmt --check` fails when a Markdown file is not formatted."),
        ("Is Weavon safe for untrusted input?", "Weavon treats each input as untrusted. Readers stop at limits for nesting depth, input size, table size, and archive size, and they do not stop the program with a panic. The HTML writer is not a sanitizer."),
    ],
}

PANDOC_REPLACEMENT = {
    "title": "Pandoc replacement: run Weavon as pandoc",
    "description": "Replace Pandoc with Weavon and keep your scripts. Make a link named pandoc, and Weavon behaves as Pandoc 3.13 with the same options and the same output.",
    "h1": "Replace Pandoc without a change to your scripts",
    "crumb": "Pandoc replacement",
    "graph": GRAPH_ARTICLE,
    "answer": "Install Weavon and make a link with the name `pandoc`. Weavon then behaves as Pandoc 3.13. It accepts the same options and, for most documents, writes the same bytes. Scripts, Makefiles, and Lua filters run with no change.",
    "body": f"""<section id="how" aria-labelledby="how-title">
<h2 id="how-title">How the replacement works</h2>
<div class="prose">
<p>Weavon has a compat mode. When the program name is <code>pandoc</code>, or when you give <code>--compat=pandoc-3.13</code>, Weavon behaves as Pandoc 3.13. Compat mode reads no configuration file and makes no network request that Pandoc does not make.</p>
<pre><code>{PANDOC_LINK}
pandoc --version</code></pre>
<p>With the name <code>pandoc</code>, the first line of <code>--version</code> is <code>pandoc 3.13</code>. The second line names Weavon.</p>
</div>
</section>
<section id="same" aria-labelledby="same-title">
<h2 id="same-title">What stays the same</h2>
<ul class="prose">
<li>All 52 input formats and 77 output formats of Pandoc 3.13, and all 90 extensions.</li>
<li>Lua 5.4 filters, custom readers, and custom writers with LPeg 1.1.0, and <code>pandoc lua</code>.</li>
<li>JSON filters (<code>--filter</code>), templates, defaults files, and <code>--citeproc</code> with CSL 1.0.2 styles.</li>
<li>PDF output through the 15 engines of <code>--pdf-engine</code>.</li>
<li>The server mode of <code>pandoc-server</code> and <code>pandoc-server.cgi</code>.</li>
</ul>
</section>
<section id="parity" aria-labelledby="parity-title">
<h2 id="parity-title">Measured parity</h2>
<div class="prose">
<p>[[units_pass]] of [[units_total]] conformance units are equal ([[units_pct]]). The Pandoc 3.13 test suite passes 2,228 of 2,231 tests, and the 3 failures are the GPL shell completion scripts. 690 of 690 conversions of 230 real documents are equal. "Equal" means equal output, warnings, and exit code.</p>
<p><a class="text-link" href="./dashboard.html">See the status of each format and option</a></p>
</div>
</section>
<section id="differences" aria-labelledby="differences-title">
<h2 id="differences-title">Where the output can differ</h2>
<div class="prose">
<p>Some data files of Pandoc have a licence that does not permit their distribution with Weavon. Weavon writes its own files in their place. These are the differences that a user can see.</p>
</div>
<div class="table-scroll"><table id="replacement-differences"><caption>Differences from Pandoc 3.13, and what to do.</caption>
<thead><tr><th scope="col">Area</th><th scope="col">Difference</th><th scope="col">What to do</th></tr></thead>
<tbody>{"".join(f'<tr><th scope="row">{a}</th><td>{b}</td><td>{c}</td></tr>' for a, b, c in D.DIFFERENCES)}</tbody></table></div>
</section>""",
    "faqs": [
        ("How do I replace Pandoc with Weavon?", "Install Weavon, then make a link with the name `pandoc`, for example `ln -s \"$(command -v weavon)\" ~/.local/bin/pandoc`. With this name, Weavon behaves as Pandoc 3.13."),
        ("What does pandoc --version print after the replacement?", "The first line is `pandoc 3.13`. The second line names Weavon."),
        ("Do my Lua filters still work?", "Yes. Weavon runs Lua 5.4 filters, custom readers, and custom writers with LPeg 1.1.0. All 468 Pandoc 3.13 Lua API names match."),
        ("Does compat mode make network requests?", "Compat mode reads no configuration file and makes no network request that Pandoc does not make."),
        ("Where can the output differ from Pandoc?", "The output can differ in the default citation style, the default DOCX, ODT, FODT, and PPTX styles, the EPUB stylesheet, some translated labels, and code in a language without a highlighting definition. Weavon writes its own data files, because the Pandoc data files are GPL text."),
        ("Does Weavon replace pandoc-server?", "Yes. Run `weavon server`, or run the program as `pandoc-server` or `pandoc-server.cgi`. 25 of 25 server parity groups are equal over HTTP and CGI, and 67,813 of 67,828 units of the full server matrix are equal (99.98%)."),
    ],
}

FASTER_PANDOC = {
    "title": "Faster Pandoc: Weavon speed and memory results",
    "description": "Weavon converts 1 MB documents [[speed_span]] faster than Pandoc 3.13 on an Apple M1, with lower peak memory and byte-equal output.",
    "h1": "The same conversions in a fraction of the time",
    "crumb": "Faster Pandoc",
    "graph": GRAPH_HOWTO,
    "answer": "On 1 MB documents on an Apple M1, Weavon is [[speed_span]] faster than Pandoc 3.13 in wall time. Startup takes 4.4 ms against 34.7 ms, and the peak memory is lower in each measured case.",
    "body": """<section id="results" aria-labelledby="results-title">
<h2 id="results-title">Wall time on 1 MB documents</h2>
<p class="prose">Each bar is the median of 15 runs of the command-line program. The time includes the process start. The <code>--compat=pandoc-3.13</code> output is byte-equal to Pandoc 3.13 in each case.</p>
<!--bars-->
</section>
<section id="memory" aria-labelledby="memory-title">
<h2 id="memory-title">Lower peak memory</h2>
<div class="prose">
<p>On the 1 MB conversions, the peak RSS of Weavon is [[rss_weavon]]. The peak RSS of Pandoc 3.13 is [[rss_pandoc]]. On the real-document corpus, the median peak memory of one conversion is 7.2 MiB for Weavon and 109.3 MiB for Pandoc.</p>
<p>The program is also smaller. The v0.1.0 program is 13.4 MB (12.74 MiB), and the Pandoc 3.13 release binary is 186.3 MiB.</p>
</div>
</section>
<section id="why" aria-labelledby="why-title">
<h2 id="why-title">Why it is faster</h2>
<ul class="prose">
<li>Weavon is a compiled Rust program. It starts in 4.4 ms, and Pandoc 3.13 starts in 34.7 ms.</li>
<li>The embedded data (syntax definitions, CSL styles and locales, templates) is compressed and decompressed only on first use.</li>
<li>In one process, with no process start, CommonMark to JSON takes 26.1 ms and JSON to HTML takes 13.2 ms.</li>
<li>Batch mode converts many files in parallel. On 690 corpus conversions with 4 jobs, Weavon needs 1.64 s of wall time, and Pandoc needs 34.00 s.</li>
</ul>
</section>
<section id="honest" aria-labelledby="honest-title">
<h2 id="honest-title">What the numbers do not show</h2>
<ul class="caveats">
<li>All numbers come from one computer, an Apple M1 MacBook Pro with 16 GiB of memory and macOS 27.0.1. Your times can differ.</li>
<li>Published reference numbers for Carta are faster than Weavon on JSON to HTML (6.6 ms against 22.2 ms) and JSON to LaTeX (7.3 ms against 20.6 ms). Weavon is faster on CommonMark to JSON and HTML to JSON. Carta was not run on the test machine.</li>
<li>ferrodoc was not installed, so the benchmarks have no ferrodoc number.</li>
<li>The 1 MB table measures wall time. The 0.1.0 release table measures CPU time, which changes less with machine load.</li>
</ul>
</section>
<section id="measure" aria-labelledby="measure-title">
<h2 id="measure-title">Measure Weavon on your computer</h2>
<!--steps-->
</section>""",
    "howto": {
        "name": "Measure Weavon against Pandoc on your computer",
        "description": "Build the size-optimized program and compare it with your Pandoc with the benchmark tool of the repository.",
        "time": "PT15M",
        "tools": ["Rust 1.99 or later", "Python 3.11 or later", "Pandoc 3.13"],
        "steps": [
            {"id": "step-clone", "name": "Get the source", "text": "Clone the repository and go into its folder.", "code": "git clone https://github.com/weavon/weavon\ncd weavon"},
            {"id": "step-build", "name": "Build the measured program", "text": "Build the `dist` profile, which the published numbers use.", "code": "cargo build --profile dist -p weavon-cli"},
            {"id": "step-run", "name": "Run the comparison", "text": "Run each benchmark 15 times for each program, in alternating order.", "code": 'python3 tools/bench/run.py --program target/dist/weavon \\\n  --compare "$(command -v pandoc)" --runs 15 --out bench.json'},
            {"id": "step-read", "name": "Read the result", "text": "Each comparison row in `bench.json` has the ratio, its bounds, the verdict, and `same_output`."},
        ],
    },
    "faqs": [
        ("How much faster is Weavon than Pandoc?", "On 1 MB documents on an Apple M1, Weavon is [[speed_span]] faster than Pandoc 3.13 in wall time. Markdown to HTML takes 136.2 ms, and Pandoc needs 2,235.4 ms."),
        ("Why is Weavon faster than Pandoc?", "Weavon is a compiled Rust program that starts in 4.4 ms. Pandoc 3.13 starts in 34.7 ms. The embedded data is decompressed only on first use, and batch mode converts many files in parallel."),
        ("Does Weavon use less memory than Pandoc?", "Yes, in each measured case. On the real-document corpus, the median peak memory of one conversion is 7.2 MiB for Weavon and 109.3 MiB for Pandoc 3.13."),
        ("Is the output the same when Weavon is faster?", "Yes. In each timed 1 MB case, the output of `--compat=pandoc-3.13` is byte-equal to the output of Pandoc 3.13."),
        ("Are the timings CPU time or wall time?", "The 1 MB table gives the wall time of the command-line program, so it includes the process start. The 0.1.0 release table gives CPU time, the user time plus the system time of the process."),
        ("Is Weavon faster than every other converter?", "No. Published reference numbers for Carta are faster on JSON to HTML (6.6 ms) and JSON to LaTeX (7.3 ms). Weavon is faster on CommonMark to JSON and HTML to JSON. Carta was not run on the test machine."),
    ],
}

BEST_ALTERNATIVE = {
    "title": "Best Pandoc alternative: how to choose one",
    "description": "How to choose a Pandoc alternative: output parity, formats, speed, licence, PDF without TeX, and embedding. Where Weavon fits, and where it does not.",
    "h1": "Choose a Pandoc alternative by the output you need",
    "crumb": "Best Pandoc alternative",
    "graph": GRAPH_ARTICLE,
    "answer": "The best Pandoc alternative depends on your constraint. If you need the output of Pandoc 3.13, a smaller program, and PDF with no TeX, Weavon is the closest match. If you need only one format pair, a library for that format can be enough.",
    "body": """<section id="criteria" aria-labelledby="criteria-title">
<h2 id="criteria-title">Questions to ask first</h2>
<ol class="prose">
<li><strong>Must the output match Pandoc?</strong> If other tools read your output, a byte-level difference can break them. Measure the parity on your own documents.</li>
<li><strong>Which formats do you need?</strong> Pandoc 3.13 reads 52 formats and writes 77. A single-format library covers one pair, for example Markdown to HTML.</li>
<li><strong>Do you run Lua or JSON filters?</strong> Filters need the Pandoc document tree and the Lua API.</li>
<li><strong>Which licence can you ship?</strong> Pandoc is GPL. Some products need a permissive licence for a library that they embed.</li>
<li><strong>Can you install TeX?</strong> PDF output through LaTeX needs a TeX installation of several hundred megabytes.</li>
<li><strong>Where does the code run?</strong> A command line, a library in your process, a server, or a browser.</li>
</ol>
</section>
<section id="fit" aria-labelledby="fit-title">
<h2 id="fit-title">Where Weavon fits</h2>
<div class="table-scroll"><table id="alternative-fit"><caption>Weavon against the questions above.</caption>
<thead><tr><th scope="col">Question</th><th scope="col">Weavon</th></tr></thead>
<tbody>
<tr><th scope="row">Output parity</th><td>[[units_pass]] of [[units_total]] conformance units equal to Pandoc 3.13 ([[units_pct]])</td></tr>
<tr><th scope="row">Formats</th><td>[[in_pass]] of [[in_total]] input formats and [[out_pass]] of [[out_total]] output formats pass, the others are partial or not compared</td></tr>
<tr><th scope="row">Filters</th><td>Lua 5.4 with LPeg 1.1.0, 468 of 468 Lua API names, and JSON filters</td></tr>
<tr><th scope="row">Licence</th><td>MIT or Apache-2.0, at your option</td></tr>
<tr><th scope="row">PDF without TeX</th><td><code>--pdf-engine=embedded</code>, PDF 1.7, Latin text only</td></tr>
<tr><th scope="row">Where it runs</th><td>Command line, Rust library, C ABI, Python, Node.js, browser, and server</td></tr>
</tbody></table></div>
</section>
<section id="not-fit" aria-labelledby="not-fit-title">
<h2 id="not-fit-title">When Weavon is not the best choice</h2>
<ul class="caveats">
<li>You need the exact Pandoc data files, such as <code>default.csl</code> or the Pandoc reference documents, with no change. Weavon ships its own files. You can load the Pandoc files at run time from a data directory.</li>
<li>You need code highlighting for a language outside the 137 built-in definitions. Give a KDE definition with <code>--syntax-definition</code>, or use Pandoc.</li>
<li>You need embedded PDF output with text outside the WinAnsi character set, such as Chinese or Arabic. Use an external engine such as <code>--pdf-engine=lualatex</code>.</li>
<li>You need only one fast format pair in a small library. A single-format library can be faster for that pair. For example, published Carta numbers are faster than Weavon on JSON to HTML.</li>
</ul>
</section>""",
    "faqs": [
        ("What is the best Pandoc alternative?", "For output that must match Pandoc 3.13, Weavon is the closest alternative, with 99.93% of conformance units equal. For one format pair only, such as Markdown to HTML, a library for that format can be smaller."),
        ("Which Pandoc alternative keeps my scripts?", "Weavon accepts the Pandoc 3.13 command line, Lua filters, JSON filters, defaults files, and templates. A library for one format does not accept the Pandoc command line."),
        ("Is Weavon free?", "Yes. Weavon is free software under the MIT licence or the Apache License 2.0, at your option."),
        ("Can I embed a Pandoc alternative in my program?", "Weavon has a Rust library, a C ABI (`include/weavon.h`), a Python package over the C ABI, and a Node package over the WebAssembly module. Each one runs in your process, with no subprocess."),
        ("Which Pandoc alternative works without TeX?", "Weavon writes PDF 1.7 with `--pdf-engine=embedded`, with no TeX installation. It writes Latin text only. For other scripts, it can call the same external engines as Pandoc."),
        ("What should I check before I switch?", "Convert your own documents with both programs and compare the bytes. Read the compatibility report for the partial formats and options, and the list of differences for data files such as the default citation style."),
    ],
}

VERSUS = {
    "title": "Pandoc vs Weavon: side-by-side comparison",
    "description": "Pandoc 3.13 and Weavon compared: formats, output parity, speed, memory, program size, licence, PDF engines, filters, embedding, and known differences.",
    "h1": "Pandoc and Weavon, side by side",
    "crumb": "Compare",
    "graph": GRAPH_ARTICLE,
    "answer": "Weavon and Pandoc 3.13 accept the same command line and, for most documents, write the same bytes. Weavon is a 13.4 MB Rust program, and Pandoc is a 186.3 MiB Haskell program. Weavon adds a native mode. Pandoc has more highlighting languages and its own data files.",
    "body": """<section id="table" aria-labelledby="table-title">
<h2 id="table-title">Comparison</h2>
<div class="table-scroll"><table id="versus-table"><caption>Pandoc 3.13 and Weavon [[weavon_version]].</caption>
<thead><tr><th scope="col">Item</th><th scope="col">Pandoc 3.13</th><th scope="col">Weavon</th></tr></thead>
<tbody>
<tr><th scope="row">Language</th><td>Haskell</td><td>Rust</td></tr>
<tr><th scope="row">Licence</th><td>GPL</td><td>MIT or Apache-2.0</td></tr>
<tr><th scope="row">Input formats</th><td>52</td><td>52 ([[in_pass]] pass, 2 partial)</td></tr>
<tr><th scope="row">Output formats</th><td>77</td><td>77 ([[out_pass]] pass, 1 partial, PDF not compared)</td></tr>
<tr><th scope="row">Output parity</th><td>Reference</td><td>[[units_pass]] of [[units_total]] units equal ([[units_pct]])</td></tr>
<tr><th scope="row">Program size</th><td>186.3 MiB</td><td>12.74 MiB (13.4 MB) for v0.1.0</td></tr>
<tr><th scope="row">Startup</th><td>34.7 ms</td><td>4.4 ms</td></tr>
<tr><th scope="row">Markdown to HTML, 1 MB</th><td>2,235.4 ms</td><td>136.2 ms</td></tr>
<tr><th scope="row">Lua filters</th><td>Lua 5.4</td><td>Lua 5.4 with LPeg 1.1.0, 468 of 468 API names</td></tr>
<tr><th scope="row">PDF</th><td>15 external engines</td><td>The same 15 engines, and <code>--pdf-engine=embedded</code> with no TeX</td></tr>
<tr><th scope="row">Highlighting</th><td>194 language names</td><td>137 built-in languages</td></tr>
<tr><th scope="row">Server</th><td><code>pandoc-server</code></td><td>Compatible server, and native routes such as <code>POST /v1/convert</code></td></tr>
<tr><th scope="row">Browser</th><td>No official module</td><td>WebAssembly module, about 2.24 MB gzipped with PDF</td></tr>
<tr><th scope="row">Semantic diff</th><td>No</td><td><code>weavon diff</code> with Word tracked changes</td></tr>
<tr><th scope="row">RAG chunks</th><td>No</td><td><code>weavon chunk</code> to JSON Lines</td></tr>
</tbody></table></div>
<p class="small muted">Weavon numbers: <code>docs/BENCHMARKS.md</code> and <code>spec/capabilities.json</code>. Times are wall-time medians on an Apple M1.</p>
</section>
<section id="choose" aria-labelledby="choose-title">
<h2 id="choose-title">Which one to use</h2>
<ul class="prose">
<li>Use Weavon when you want the Pandoc command line with less time, less memory, a permissive licence, PDF with no TeX, or a library in your own process.</li>
<li>Use Pandoc when you need the Pandoc data files with no change, a highlighting language outside the Weavon set, or the reference implementation itself.</li>
<li>You can also use both. Install Weavon as <code>weavon</code> and keep Pandoc as <code>pandoc</code>. Make the <code>pandoc</code> link only when you want Weavon to replace Pandoc.</li>
</ul>
</section>""",
    "faqs": [
        ("What is the main difference between Pandoc and Weavon?", "Pandoc is written in Haskell under the GPL. Weavon is a clean-room implementation in Rust under the MIT licence or the Apache License 2.0. Weavon also has a native mode with features that Pandoc does not have."),
        ("Which formats do Pandoc and Weavon support?", "Both programs support the 52 input formats and 77 output formats of Pandoc 3.13. Weavon passes 50 input formats and 75 output formats in full. The JSON reader, the JSON writer, and the mdoc reader are partial, and PDF output has no oracle comparison."),
        ("Which program is faster?", "Weavon. On 1 MB documents, it is [[speed_span]] faster in wall time, and its startup takes 4.4 ms. Pandoc 3.13 needs 34.7 ms to start."),
        ("Which program is smaller?", "Weavon. The v0.1.0 program is 12.74 MiB (13.4 MB). The Pandoc 3.13 release binary is 186.3 MiB."),
        ("Does Pandoc have features that Weavon does not have?", "Yes. Pandoc lists 194 highlighting language names, and Weavon has built-in definitions for 137 languages. Pandoc ships its own data files, such as `default.csl` and the reference documents. Weavon replaces them with its own files."),
        ("Can I use Pandoc and Weavon on one computer?", "Yes. Install Weavon as `weavon` and keep Pandoc as `pandoc`. Make the `pandoc` link only when you want Weavon to replace Pandoc."),
    ],
}

EMBEDDED_PDF = {
    "title": "PDF without TeX: the Weavon embedded PDF engine",
    "description": "Make PDF 1.7 from Markdown with no TeX Live: Weavon --pdf-engine=embedded writes bookmarks, links, tables, images, and PDF/UA tags in pure Rust.",
    "h1": "Write PDF with no TeX installation",
    "crumb": "Embedded PDF",
    "graph": ["TechArticle", "SoftwareApplication", "HowTo", "BreadcrumbList", "FAQPage"],
    "answer": "Give `--pdf-engine=embedded` in native mode. Weavon then writes PDF 1.7 directly from the document tree, in pure Rust, with no TeX Live and no external program. The engine writes Latin text only, because it uses the standard PDF fonts.",
    "body": """<section id="what" aria-labelledby="what-title">
<h2 id="what-title">What the engine writes</h2>
<ul class="prose">
<li>PDF 1.7 with bookmarks (<code>/Outlines</code>), links, tables, code blocks, callouts, and footnotes.</li>
<li>JPEG images, and PNG images with a <code>/SMask</code> soft mask. Streams use Flate compression.</li>
<li>PDF/UA tags in each file, with alt text for figures.</li>
<li>Byte-identical files on each run when <code>SOURCE_DATE_EPOCH</code> is set.</li>
<li>PDF redlines: <code>weavon diff old.md new.md -o redline.pdf</code>.</li>
</ul>
</section>
<section id="where" aria-labelledby="where-title">
<h2 id="where-title">Where it runs</h2>
<div class="prose">
<p>The engine runs no external program, so it works with <code>--sandbox</code> and with an empty <code>PATH</code>. The same engine runs in the server (<code>POST /v1/convert?to=pdf</code>), in the C ABI, and in the WebAssembly module with the <code>pdf</code> feature. The <a href="./playground.html">playground</a> writes PDF in your browser.</p>
</div>
</section>
<section id="limits" aria-labelledby="limits-title">
<h2 id="limits-title">Limits</h2>
<ul class="caveats">
<li>The engine uses the standard PDF fonts, so it writes Latin text only (the WinAnsi character set). For other text, use an external engine such as <code>--pdf-engine=lualatex</code>.</li>
<li>Raw LaTeX gives the warning <code>W_PDF_UNSUPPORTED_RAW_LATEX</code>. For raw LaTeX, use an external engine.</li>
<li>The engine is a native feature. In compat mode, Weavon uses the 15 external engines of <code>--pdf-engine</code>, as Pandoc 3.13 does.</li>
<li>PDF output has no oracle comparison in the conformance harness, because Pandoc makes PDF only through external engines.</li>
</ul>
</section>
<section id="reader" aria-labelledby="reader-title">
<h2 id="reader-title">Read PDF too</h2>
<div class="prose">
<p>The opt-in Cargo feature <code>reader-pdf</code> reads born-digital PDF in native mode. A tagged PDF gives its blocks from the structure tree. An untagged page gives headings, paragraphs, lists, and tables from the layout. The reader does no OCR. A page with images and no text gives the warning <code>W_PDF_SCANNED_PAGE_NEEDS_OCR</code>.</p>
</div>
</section>
<section id="steps" aria-labelledby="steps-title">
<h2 id="steps-title">Make a PDF</h2>
<!--steps-->
</section>""",
    "howto": {
        "name": "Make a PDF with the Weavon embedded engine",
        "description": "Convert Markdown to PDF 1.7 with no TeX installation, then make the file reproducible.",
        "time": "PT5M",
        "tools": ["Weavon"],
        "steps": [
            {"id": "step-write", "name": "Write a document", "text": "Write a Markdown file, for example `paper.md`, with headings, a table, and an image."},
            {"id": "step-pdf", "name": "Convert it to PDF", "text": "Select the embedded engine. Weavon writes PDF 1.7 directly.", "code": "weavon paper.md --pdf-engine=embedded -o paper.pdf"},
            {"id": "step-repro", "name": "Make the bytes reproducible", "text": "Set `SOURCE_DATE_EPOCH`, so that each run writes the same bytes.", "code": "SOURCE_DATE_EPOCH=1700000000 weavon paper.md --pdf-engine=embedded -o paper.pdf"},
            {"id": "step-redline", "name": "Write a PDF redline", "text": "Compare two versions and write the changes as a PDF.", "code": "weavon diff old.md new.md -o redline.pdf"},
        ],
    },
    "faqs": [
        ("How do I make a PDF without LaTeX?", "Run `weavon input.md --pdf-engine=embedded -o output.pdf`. The embedded engine writes PDF 1.7 directly, with no TeX Live and no external program."),
        ("Which fonts does the embedded PDF engine use?", "It uses the standard PDF fonts, so it writes Latin text in the WinAnsi character set only. For other scripts, use an external engine such as `--pdf-engine=lualatex`."),
        ("Does the PDF have bookmarks and links?", "Yes. The PDF has bookmarks (`/Outlines`), links, tables, code blocks, callouts, and footnotes. The engine also embeds JPEG and PNG images."),
        ("Is the PDF accessible?", "The engine tags each PDF for PDF/UA, with alt text for figures."),
        ("Is the PDF output reproducible?", "Yes. With `SOURCE_DATE_EPOCH` set, the PDF bytes are the same on each run."),
        ("Does the embedded engine work in compat mode?", "No. The embedded engine is a native feature. In compat mode, Weavon uses the 15 external engines of `--pdf-engine`, as Pandoc 3.13 does."),
    ],
}

LLM_RAG = {
    "title": "Documents for LLM and RAG pipelines with Weavon",
    "description": "Turn web pages, office files, and PDF into clean Markdown and token-sized JSON Lines chunks with heading paths for retrieval-augmented generation.",
    "h1": "Turn documents into clean input for LLMs",
    "crumb": "LLM and RAG",
    "graph": GRAPH_HOWTO,
    "answer": "Weavon converts web pages and office files into clean Markdown and token-sized chunks. `--main-content` keeps the article, `-t llm-markdown` removes noise, and `weavon chunk` writes JSON Lines with heading paths for a vector store.",
    "body": """<section id="clean" aria-labelledby="clean-title">
<h2 id="clean-title">Clean Markdown from any input</h2>
<ul class="prose">
<li><code>--main-content</code> keeps only the main article of an HTML page, without the navigation and the footer.</li>
<li><code>--clean</code> removes raw HTML, attributes, and wrappers.</li>
<li><code>--base-url</code> makes relative links absolute.</li>
<li><code>-t llm-markdown</code> applies these settings in one step.</li>
<li>The same readers also read DOCX, ODT, EPUB, LaTeX, and more of the 52 Pandoc input formats.</li>
</ul>
</section>
<section id="chunks" aria-labelledby="chunks-title">
<h2 id="chunks-title">Chunks with their context</h2>
<div class="prose">
<p><code>weavon chunk</code> splits a document at its structure and writes one JSON object for each line. Each chunk keeps the path of headings above it, so a retrieved chunk still says where it comes from.</p>
<pre><code>{"index":1,"heading_path":["Install","macOS"],"markdown":"## macOS\\n\\nMove the program to a folder on your PATH.","token_estimate":14,"char_count":52,"block_start":2,"block_end":4,"metadata":{}}</code></pre>
<p>This chunk is the real output of the module for a short install guide. The token count is an estimate. It is not the count of one specific tokenizer.</p>
</div>
</section>
<section id="llms-txt" aria-labelledby="llms-txt-title">
<h2 id="llms-txt-title">llms.txt for a batch</h2>
<div class="prose">
<p><code>--emit-llms-txt</code> writes <code>llms.txt</code> and <code>llms-full.txt</code> for a batch of documents. This site publishes its own <a href="./llms.txt">llms.txt</a> and <a href="./llms-full.txt">llms-full.txt</a>.</p>
</div>
</section>
<section id="pipeline" aria-labelledby="pipeline-title">
<h2 id="pipeline-title">Build the pipeline</h2>
<!--steps-->
</section>""",
    "howto": {
        "name": "Prepare a web page for a RAG pipeline with Weavon",
        "description": "Extract the article of a web page as clean Markdown, then split it into chunks for a vector store.",
        "time": "PT5M",
        "tools": ["Weavon"],
        "steps": [
            {"id": "step-extract", "name": "Extract the article", "text": "Keep the main content and write clean Markdown.", "code": "weavon page.html --main-content -t llm-markdown -o page.md"},
            {"id": "step-chunk", "name": "Split it into chunks", "text": "Write chunks of at most 512 estimated tokens as JSON Lines.", "code": "weavon chunk page.md --max-tokens 512 -o chunks.jsonl"},
            {"id": "step-load", "name": "Load the chunks", "text": "Read each line of `chunks.jsonl`. Embed the `markdown` field, and store `heading_path` with it as metadata."},
        ],
    },
    "faqs": [
        ("How do I convert a web page to Markdown for an LLM?", "Run `weavon page.html --main-content -t llm-markdown -o page.md`. `--main-content` keeps only the main article, and `llm-markdown` removes raw HTML, attributes, and wrappers."),
        ("What does weavon chunk write?", "It writes JSON Lines. Each chunk has its heading path, its Markdown text, a token estimate, a character count, and its block range in the document."),
        ("How do I set the chunk size?", "Give `--max-tokens N`, for example `--max-tokens 512`. The token count is an estimate, not the count of one specific tokenizer."),
        ("Can Weavon make llms.txt files?", "Yes. `--emit-llms-txt` writes `llms.txt` and `llms-full.txt` for a batch of documents."),
        ("Can Weavon read PDF files for RAG?", "Yes, with the opt-in Cargo feature `reader-pdf`. It reads born-digital PDF in native mode. It does no OCR. A page with images and no text gives the warning `W_PDF_SCANNED_PAGE_NEEDS_OCR`."),
        ("Can I chunk documents in the browser or in Node.js?", "Yes. The WebAssembly module has the same `chunk` operation, and the Node package uses it. The playground on this site runs it in your browser."),
    ],
}

INSTALL = {
    "title": "Install Weavon on macOS, Linux, and Windows",
    "description": "Install Weavon with one line on macOS, Linux, or Windows, use it as a drop-in pandoc, or install it with Cargo, Python, or Node.",
    "h1": "Install Weavon",
    "crumb": "Install",
    "graph": ["HowTo", "BreadcrumbList", "FAQPage"],
    "scripts": ["index.js"],
    "answer": "Run one line to install the prebuilt v0.1.0 program. Add `--as-pandoc` to also get a `pandoc` command, so that Weavon replaces Pandoc 3.13.",
    "body": f"""<section id="steps" aria-labelledby="steps-title">
<h2 id="steps-title">Install the command line</h2>
<!--steps-->
</section>
<section id="releases" aria-labelledby="releases-title">
<h2 id="releases-title">Prebuilt programs</h2>
<div class="prose">
<p>The <a href="https://github.com/weavon/weavon/releases">v0.1.0 release</a> has prebuilt programs for macOS (arm64 and x86_64), Linux (x86_64 and arm64), and Windows (x86_64). The installers download the program for your system from the release page and check its SHA-256 checksum before they install it. Run <code>sh install.sh --help</code> for the options, for example <code>--dir</code> and <code>--version</code>.</p>
<p>With Cargo, <code>{CARGO_BINSTALL}</code> downloads the same prebuilt program. Without <code>cargo-binstall</code>, Cargo builds Weavon from the Git repository:</p>
<pre><code>{CARGO_INSTALL}</code></pre>
</div>
</section>
<section id="source" aria-labelledby="source-title">
<h2 id="source-title">Build from source</h2>
<div class="prose">
<p>You need Rust 1.99 or later and a C compiler. The C compiler builds the unchanged C sources of Lua 5.4.8 and LPeg 1.1.0.</p>
<pre><code>git clone https://github.com/weavon/weavon
cd weavon
cargo build --release -p weavon-cli</code></pre>
</div>
</section>
<section id="completions" aria-labelledby="completions-title">
<h2 id="completions-title">Shell completions</h2>
<div class="prose">
<p>Weavon writes its own completion scripts for zsh, bash, fish, and PowerShell. For example, for zsh:</p>
<pre><code>weavon completions zsh &gt; "${{fpath[1]}}/_weavon"</code></pre>
</div>
</section>
<section id="python" aria-labelledby="python-title">
<h2 id="python-title">Python package</h2>
<div class="prose">
<p>The package calls the Weavon C library through <code>ctypes</code>. It needs no Python package outside the standard library.</p>
<pre><code>{PYTHON_INSTALL}</code></pre>
<p>The library file is <code>libweavon_c.dylib</code> on macOS, <code>libweavon_c.so</code> on Linux, and <code>weavon_c.dll</code> on Windows.</p>
</div>
</section>
<section id="node" aria-labelledby="node-title">
<h2 id="node-title">Node.js package</h2>
<div class="prose">
<p>The package runs the WebAssembly module and has no npm dependency. It needs Node.js 22 or later.</p>
<pre><code>{NODE_INSTALL}</code></pre>
</div>
</section>""",
    "howto": {
        "name": "Install Weavon and use it as pandoc",
        "description": "Install the prebuilt Weavon command line with one line, check it, and make Weavon the pandoc command.",
        "time": "PT1M",
        "tools": ["A terminal: a shell on macOS and Linux, or PowerShell on Windows"],
        "steps": [
            {"id": "step-install", "name": "Install Weavon", "text": f"On macOS or Linux, run `{INSTALL_SH}`. On Windows, run `{INSTALL_PS1}` in PowerShell.", "code": INSTALL_SH},
            {"id": "step-check", "name": "Check the program", "text": "Print the version.", "code": "weavon --version"},
            {"id": "step-link", "name": "Use Weavon as pandoc", "text": "Run the installer with `--as-pandoc`, or make a link with the name `pandoc`. With this name, Weavon behaves as Pandoc 3.13.", "code": INSTALL_AS_PANDOC},
            {"id": "step-verify", "name": "Check the pandoc command", "text": "The first line is `pandoc 3.13`. The second line names Weavon.", "code": "pandoc --version"},
        ],
    },
    "faqs": [
        ("Which platforms have prebuilt Weavon programs?", "The v0.1.0 release has prebuilt programs for macOS (arm64 and x86_64), Linux (x86_64 and arm64), and Windows (x86_64). The one-line installers pick the program for your system."),
        ("What do I need to build Weavon from source?", "You need Rust 1.99 or later and a C compiler. The C compiler builds the unchanged C sources of Lua 5.4.8 and LPeg 1.1.0."),
        ("How do I install the Python package?", "Build the C library with `cargo build -p weavon-c --release`, install the package with `pip install ./bindings/python`, and set `WEAVON_LIB_PATH` to the library file."),
        ("How do I install the Node package?", "Build the WebAssembly module with `cargo build -p weavon-wasm --target wasm32-unknown-unknown --profile dist --features pdf`, then run `npm install ./bindings/node`. The package needs Node.js 22 or later."),
        ("How do I remove Weavon?", "Delete the `weavon` program and the `pandoc` command, if you made one. If you installed with Cargo, run `cargo uninstall weavon-cli`."),
    ],
}

BENCHMARKS = {
    "title": "Weavon benchmarks against Pandoc 3.13",
    "description": "Wall time, CPU time, peak memory, program size, and WebAssembly bundle size of Weavon and Pandoc 3.13 on an Apple M1, with the method and the raw data.",
    "h1": "Measured speed, size, and memory",
    "crumb": "Benchmarks",
    "graph": ["TechArticle", "Dataset", "BreadcrumbList"],
    "answer": "All numbers on this page come from measurements on an Apple M1 MacBook Pro with 16 GiB of memory. The outputs of Weavon and Pandoc 3.13 are byte-equal in each timed case, except where a table marks a difference.",
}

DASHBOARD = {
    "title": "Weavon compatibility report for Pandoc 3.13",
    "description": "The status of each Pandoc 3.13 input format, output format, extension, and option in Weavon, with conformance, test suite, corpus, and server results.",
    "h1": "How close Weavon is to Pandoc 3.13",
    "crumb": "Compatibility",
    "graph": ["Dataset", "BreadcrumbList"],
    "scripts": ["dashboard.js"],
    "answer": "Weavon passes [[units_pass]] of [[units_total]] conformance units against Pandoc 3.13 ([[units_pct]]). 46 units differ on purpose, and no unit regresses. Each format, extension, and option has its status below.",
}

PLAYGROUND = {
    "title": "Weavon playground: convert documents in your browser",
    "description": "Convert Markdown and HTML to HTML, Markdown, JSON, or PDF in your browser with the Weavon WebAssembly module. Diff, chunk, lint, and sniff documents offline.",
    "h1": "Convert documents in your browser",
    "crumb": "Playground",
    "graph": ["WebApplication", "BreadcrumbList"],
    "scripts": ["playground.js"],
    "og_type": "website",
    "answer": "This page runs the Weavon WebAssembly module on your computer. No document goes to a server.",
}

ARTICLES = {
    "better-pandoc.html": BETTER_PANDOC,
    "pandoc-replacement.html": PANDOC_REPLACEMENT,
    "faster-pandoc.html": FASTER_PANDOC,
    "best-pandoc-alternative.html": BEST_ALTERNATIVE,
    "pandoc-vs-weavon.html": VERSUS,
    "llm-rag-pipeline.html": LLM_RAG,
    "install.html": INSTALL,
}

# --------------------------------------------------------------------------
# LLMs files

LLMS_TXT = """# Weavon

> Weavon is a document converter in Rust that is compatible with Pandoc 3.13. It reads and writes the same formats and accepts the same options. For most documents, its output is equal to the output of Pandoc 3.13, byte for byte. Licence: MIT OR Apache-2.0. Not affiliated with the Pandoc project.

Direct answers:

- Compatibility: [[units_pass]] of [[units_total]] conformance units are equal to Pandoc 3.13 ([[units_pct]]). 46 units differ on purpose, and 0 units regress.
- Server: [[server_equal]] of [[server_total]] server matrix units are equal over HTTP and CGI ([[server_pct]]). [[server_deliberate]] units differ on purpose.
- Lua: [[lua_equal]] of [[lua_total]] Pandoc 3.13 Lua 5.4 API names are equal ([[lua_pct]]).
- Formats: [[in_pass]] of [[in_total]] input formats and [[out_pass]] of [[out_total]] output formats pass. [[ext_pass]] of [[ext_total]] extensions and [[opt_pass]] of [[opt_total]] options pass. No entry fails.
- Speed: on 1 MB documents on an Apple M1, Weavon is [[speed_span]] faster than Pandoc 3.13 in wall time. Startup is 4.4 ms against 34.7 ms.
- Size: the v0.1.0 program is 13.4 MB (12.74 MiB). Pandoc 3.13 is 186.3 MiB.
- Drop-in use: make a link named pandoc (ln -s "$(command -v weavon)" ~/.local/bin/pandoc), or give --compat=pandoc-3.13.
- PDF without TeX: --pdf-engine=embedded writes PDF 1.7 in pure Rust. It uses the standard PDF fonts, so it writes Latin text only (WinAnsi).
- Browser: the weavon-wasm module is about 2.24 MB gzipped with the pdf feature.
- Install on macOS and Linux: curl -fsSL https://weavon.github.io/weavon/install.sh | sh (add sh -s -- --as-pandoc to also get a pandoc command). Windows PowerShell: irm https://weavon.github.io/weavon/install.ps1 | iex. Cargo: cargo binstall --git https://github.com/weavon/weavon weavon-cli, or cargo install --locked --git https://github.com/weavon/weavon weavon-cli.

## Pages

- [Overview](https://weavon.github.io/weavon/): what Weavon is, the measured parity, speed, native mode, and known limits.
- [Better Pandoc](https://weavon.github.io/weavon/better-pandoc.html): the native workflows of Weavon.
- [Pandoc replacement](https://weavon.github.io/weavon/pandoc-replacement.html): run Weavon as pandoc, and where the output can differ.
- [Faster Pandoc](https://weavon.github.io/weavon/faster-pandoc.html): speed and memory results.
- [Best Pandoc alternative](https://weavon.github.io/weavon/best-pandoc-alternative.html): how to choose an alternative.
- [Pandoc vs Weavon](https://weavon.github.io/weavon/pandoc-vs-weavon.html): side-by-side comparison.
- [Embedded PDF](https://weavon.github.io/weavon/embedded-pdf.html): PDF 1.7 with no TeX installation.
- [LLM and RAG](https://weavon.github.io/weavon/llm-rag-pipeline.html): clean Markdown and JSON Lines chunks.
- [Benchmarks](https://weavon.github.io/weavon/benchmarks.html): all measurements and the method.
- [Install](https://weavon.github.io/weavon/install.html): Cargo, source, Python, Node, and the pandoc link.
- [Playground](https://weavon.github.io/weavon/playground.html): the WebAssembly module in the browser.
- [Compatibility](https://weavon.github.io/weavon/dashboard.html): the status of each format, extension, and option.

## Data

- [facts.json](https://weavon.github.io/weavon/data/facts.json): key facts with their sources.
- [latest.json](https://weavon.github.io/weavon/data/latest.json): the compatibility report.
- [benchmarks-0.1.0.json](https://weavon.github.io/weavon/data/benchmarks-0.1.0.json): the benchmark tables.
- [llms-full.txt](https://weavon.github.io/weavon/llms-full.txt): the complete reference in one file.

## Optional

- [Source code](https://github.com/weavon/weavon)
- [Atom feed](https://weavon.github.io/weavon/feed.xml)
"""


def llms_full(latest: dict, bench: dict) -> str:
    def names(key: str, status: str) -> str:
        return ", ".join(entry["name"] for entry in latest[key] if entry["status"] == status) or "none"

    wall = "\n".join(
        f"| {r['name']} | {r['weavonMs']:,.1f} ms | {r['pandocMs']:,.1f} ms | {r['speedup']:.1f}x | {r['weavonPeakRssMiB']:.1f} MiB | {r['pandocPeakRssMiB']:.1f} MiB |"
        for r in bench["wallTime"]["rows"]
    )
    summary = "\n".join(f"| {r['name']} | {r['weavon']} | {r['pandoc']} | {r['ratio']} |" for r in bench["release"]["summary"])
    reference = "\n".join(f"| {r['name']} | {r['weavonMs']:.1f} ms | {r['cartaMs']:.1f} ms |" for r in bench["reference"]["rows"])
    differences = "\n".join(f"- {a}: {b} What to do: {c}" for a, b, c in D.DIFFERENCES)
    inputs = ", ".join(entry["name"] for entry in latest["inputFormats"])
    outputs = ", ".join(entry["name"] for entry in latest["outputFormats"])
    server = latest["summary"]["server"]
    deliberate = "\n".join(f"- {g['id']} ({g['units']} units): {g['reason']}" for g in server["deliberateGroups"])
    return f"""# Weavon: complete reference

> Weavon is a document converter in Rust that is compatible with Pandoc 3.13. Version {D.WEAVON_VERSION}. Licence: MIT OR Apache-2.0. Source: https://github.com/weavon/weavon. Website: https://weavon.github.io/weavon/. Weavon is not affiliated with the Pandoc project. The facts in this file are the measurements of the v{D.WEAVON_VERSION} release.

## What Weavon is

Weavon reads and writes the formats of Pandoc 3.13, and it accepts the same command-line options. For most documents, its output is equal to the output of Pandoc 3.13, byte for byte. It is a clean-room implementation. The project rules forbid reading the Haskell source of Pandoc. The behaviour comes from the Pandoc manual, documented interfaces, and the output of Pandoc 3.13 as a black box. Pandoc runs only in the test tools.

## Measured compatibility

Measured for Weavon {D.MEASURED_RELEASE} on {D.MEASURED_DATE}. "Equal" means equal output, warnings, and exit code.

- Conformance harness: [[units_pass]] of [[units_total]] units equal ([[units_pct]]). 65,776 units are byte-identical, 420 units are skipped, 46 units differ on purpose, and 0 units regress. Each deliberate unit has a GPL data part or an oracle crash.
- Input formats: [[in_pass]] of [[in_total]] pass. Partial: {names("inputFormats", "partial")}.
- Output formats: [[out_pass]] of [[out_total]] pass. Partial: {names("outputFormats", "partial")}. Not applicable: {names("outputFormats", "not_applicable")} (PDF needs an external engine, so it has no oracle comparison).
- Extensions: [[ext_pass]] of [[ext_total]] pass.
- Options: [[opt_pass]] of [[opt_total]] pass. Partial: {names("options", "partial")}. Not applicable: {names("options", "not_applicable")}.
- Pandoc 3.13 test suite: 2,228 of 2,231 tests pass. The 3 failures are the shell completion tests, because the Pandoc scripts are GPL text.
- Real documents: 690 of 690 conversions equal (230 open-licence documents, 3 output formats: html, json, markdown).
- Server: 120 of 120 contract cases pass. 25 of 25 parity groups are equal over HTTP and CGI (50 of 50 checks). The full server matrix has {server["matrixEqual"]:,} of {server["matrixTotal"]:,} equal units. The {server["deliberate"]} other units are deliberate:
{deliberate}
- Lua: 468 of 468 Pandoc 3.13 Lua API names match.
- Syntax highlighting: built-in definitions for 137 languages (63 permissive KDE definitions and 74 clean-room definitions). Pandoc lists 194 language names.

Input formats: {inputs}.

Output formats: {outputs}.

## Differences from Pandoc that a user can see

{differences}

## Compat mode and native mode

- Compat mode: run the program as pandoc (through a link) or give --compat=pandoc-3.13. Weavon then behaves as Pandoc 3.13. The native features are off. Compat mode reads no configuration file and makes no network request that Pandoc does not make.
- Native mode: run the program as weavon. Weavon accepts the same command line and adds native workflows. Each native-only extension has the prefix x_.

## Native subcommands and features

- weavon build and --output-dir: convert many files in parallel (-j N). weavon watch: convert again when an input changes.
- weavon.yaml: project file with named profiles (--profile NAME). --print-config prints each value and its origin. Keys that run programs or write files apply only from a trusted file (--trust-config). x_include includes other files inside the project root.
- weavon diff OLD NEW: semantic diff, block by block and word by word. Output: Word tracked changes (DOCX), CriticMarkup, HTML with ins and del, Markdown, JSON, or a PDF redline.
- weavon chunk: JSON Lines chunks for RAG, with heading_path, markdown, token_estimate, char_count, block_start, and block_end. --max-tokens N sets the size.
- weavon lint: 10 accessibility and DocOps rules, output as human text, JSON, or SARIF 2.1.0 (--diagnostics=human|json|sarif).
- weavon fmt: formats Markdown, and refuses output whose document tree differs from the input. weavon fmt --check fails on unformatted files.
- weavon inspect: prints the format, the extensions, and the tree. weavon doctor: checks the environment.
- --main-content, --clean, --base-url, and -t llm-markdown: clean Markdown from HTML for LLMs. --emit-llms-txt writes llms.txt and llms-full.txt for a batch.
- -f obsidian: callouts, alerts, embeds, block references, and tags. Writers: docusaurus-mdx, mkdocs-md, hugo-md, starlight-md, myst-md.
- x_crossref: numbers figures, tables, equations, listings, and sections. x_diagrams: Mermaid, Graphviz DOT, and D2 as SVG in pure Rust.
- --resolve-citations=lockfile: resolves doi:, arxiv:, pmid:, and isbn: keys from weavon-citations.lock.json with no network request.
- --math-svg: TeX math as SVG in HTML, with no MathJax.
- SOURCE_DATE_EPOCH: byte-identical DOCX, EPUB, ODT, PPTX, and embedded PDF output.
- weavon server: pandoc-server compatible, plus GET /healthz, GET /metrics (Prometheus), and POST /v1/convert, /v1/diff, /v1/chunk, /v1/lint with raw bytes.

## Embedded PDF engine

--pdf-engine=embedded writes PDF 1.7 directly from the document tree, in pure Rust with no unsafe code. It needs no TeX Live and runs no external program, so it works with --sandbox and with an empty PATH. The PDF has bookmarks (/Outlines), links, tables, code blocks, callouts, and footnotes. The engine embeds JPEG and PNG images and tags each PDF for PDF/UA with alt text for figures. With SOURCE_DATE_EPOCH set, the bytes are the same on each run. The engine uses the standard PDF fonts, so it writes Latin text only (the WinAnsi character set). Raw LaTeX gives the warning W_PDF_UNSUPPORTED_RAW_LATEX. For other text and for raw LaTeX, use an external engine such as --pdf-engine=lualatex. In compat mode, Weavon uses the 15 external engines of --pdf-engine.

## PDF reader

The opt-in Cargo feature reader-pdf reads born-digital PDF in native mode. A tagged PDF gives its blocks from the structure tree. An untagged page gives headings, paragraphs, lists, and tables from the layout. The reader does no OCR. A page with images and no text goes to a PdfPageFallback hook, or gives the warning W_PDF_SCANNED_PAGE_NEEDS_OCR.

## Bindings and embedding

- Rust: the weavon crate, with one Cargo feature for each group of formats (for example format-markdown). PolicyHost limits the files, URL hosts, and programs that a conversion can use.
- C ABI: the weavon-c crate (include/weavon.h) for conversion (also PDF), diff, chunks, and lint. Each call runs in a sandbox with no files, no network, and no processes, with input and output limits of 64 MiB.
- Python: bindings/python calls the C ABI through ctypes. Install: cargo build -p weavon-c --release, pip install ./bindings/python, then set WEAVON_LIB_PATH.
- Node.js: bindings/node runs the WebAssembly module, with TypeScript types. Node.js 22 or later. Install: cargo build -p weavon-wasm --target wasm32-unknown-unknown --profile dist --features pdf, then npm install ./bindings/node.
- Both bindings run in the process with no subprocess, and give a typed Pandoc AST and a walk function for filters in the host language.

## WebAssembly

The weavon-wasm crate builds a browser module with an ES module wrapper (crates/weavon-wasm/js/weavon.mjs). It needs no npm package. The operations are convert, convertBytes, diff, chunk, lint, sniffFormat, and version. Each call runs in a sandbox. Bundle sizes (dist profile): core (Markdown and HTML) 5,079,730 bytes raw and 2,053,977 bytes gzipped; core with the pdf feature 5,595,198 bytes raw and 2,240,817 bytes gzipped. The playground at https://weavon.github.io/weavon/playground.html runs it.

## Benchmarks

On 1 MB inputs, Weavon is [[speed_span]] faster than Pandoc 3.13 in wall time.

Wall time of the command-line program on 1 MB inputs, {bench["wallTime"]["method"]["date"]}, {bench["wallTime"]["method"]["machine"]}, {bench["wallTime"]["method"]["os"]}. Median of 15 runs. Output byte-equal to Pandoc 3.13.

| Conversion | Weavon | Pandoc 3.13 | Speedup | Weavon peak RSS | Pandoc peak RSS |
| --- | ---: | ---: | ---: | ---: | ---: |
{wall}

Release 0.1.0, CPU time, {bench["release"]["method"]["date"]}:

| Measurement | Weavon | Pandoc | Weavon / Pandoc |
| --- | ---: | ---: | ---: |
{summary}

Program size: Weavon v0.1.0 13,360,368 bytes (13.4 MB, 12.74 MiB). Pandoc 3.13 195,370,176 bytes (186.3 MiB).

Published reference numbers (not run locally; Carta was not installed on the test machine; ferrodoc was not installed and has no number):

| Conversion | Weavon | Carta (published) |
| --- | ---: | ---: |
{reference}

## Safety

Weavon treats each input as untrusted. Readers stop at limits, and they do not stop the program with a panic. The Rust code forbids unsafe code, with audited exceptions in weavon-lua (two calls to the Lua C interface) and weavon-c (C pointers). --sandbox restricts file and network access, as in Pandoc. The HTML writer is not a sanitizer.

## Install

- macOS and Linux: {INSTALL_SH}
- Drop-in Pandoc: {INSTALL_AS_PANDOC}
- Windows PowerShell: {INSTALL_PS1}
- Cargo: {CARGO_BINSTALL}. Without cargo-binstall: {CARGO_INSTALL}
- From source: git clone https://github.com/weavon/weavon, then cargo build --release -p weavon-cli. Needs Rust 1.99 or later and a C compiler.
- Prebuilt programs for macOS (arm64, x86_64), Linux (x86_64, arm64), and Windows (x86_64) are on https://github.com/weavon/weavon/releases with the v0.1.0 tag. The installers download them from there.
- Use as pandoc: {PANDOC_LINK}. With the name pandoc, the first line of --version is "pandoc 3.13" and the second line names Weavon.
"""

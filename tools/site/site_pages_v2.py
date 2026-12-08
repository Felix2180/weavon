"""Eight landing and comparison pages of weavon.org.

Imported by `site_copy.py` so every page shares the exact same component
helpers, token replacement, JSON-LD builders, and copy rules.
"""

from __future__ import annotations

import site_data as D

V = D.WEAVON_VERSION
P = D.PANDOC_VERSION
# The labels of the four-tool run that the Carta and ferrodoc pages show.
CW = D.COMPETITOR_WEAVON
CP = D.COMPETITOR_PANDOC
RUN = D.COMPETITOR_METHOD["date"]
_WALL_BY_NAME = {name: (w_ms, p_ms, w_rss, p_rss) for name, w_ms, p_ms, w_rss, p_rss in D.WALL_ROWS}
_JH_W, _, _, _ = _WALL_BY_NAME["JSON to HTML"]
_JL_W, _, _, _ = _WALL_BY_NAME["JSON to LaTeX"]
_LATEX_W, _, _, _ = _WALL_BY_NAME["LaTeX to JSON"]
_DOCX_W, _DOCX_P, _DOCX_WR, _DOCX_PR = _WALL_BY_NAME["DOCX (106 KB) to JSON"]
_DOCX_SPEED = f"{_DOCX_P / _DOCX_W:.1f}"
_DOCX_RSS_RATIO = f"{_DOCX_PR / _DOCX_WR:.1f}"

GRAPH_ARTICLE = ["TechArticle", "BreadcrumbList", "FAQPage"]
GRAPH_HOWTO = ["TechArticle", "HowTo", "BreadcrumbList", "FAQPage"]


def build_v2_articles(helpers: dict) -> dict[str, dict]:
    _tiles = helpers["tiles"]
    _cards = helpers["cards"]
    _checks = helpers["checks"]
    _cmds = helpers["cmds"]
    _swap = helpers["swap"]
    _related = helpers["related"]
    INSTALL_SH = helpers["install_sh"]
    INSTALL_AS_PANDOC = helpers["install_as_pandoc"]

    pandoc_rust = {
        "title": f"Pandoc in Rust, fast and Pandoc {P} compatible",
        "description": f"Weavon is an independent Pandoc {P} document converter in Rust. One [[weavon_mb]] binary, [[speed_min]]x to [[speed_max]]x faster, matching [[units_pass]] of [[units_total]] test units.",
        "h1": f"Pandoc {P} rewritten in Rust",
        "crumb": "Pandoc in Rust",
        "graph": GRAPH_HOWTO,
        "art": "terminal",
        "answer": f"Weavon is an independent Pandoc {P} converter in Rust that matches [[units_pass]] of [[units_total]] test units ([[units_pct]]) and runs [[speed_span]] faster.",
        "body": f"""<section id="numbers" aria-labelledby="numbers-title">
<h2 id="numbers-title">One Rust binary with no Haskell runtime</h2>
{_tiles([
    ("gauge", "[[speed_min]]x to [[speed_max]]x", f"Faster than Pandoc {P} (1 MB text, 106 KB DOCX)"),
    ("size", "[[weavon_mb]]", "Stripped ARM64 binary, 1 macOS dylib"),
    ("equal-ok", "[[units_pct]]", "[[units_pass]] of [[units_total]] conformance units equal"),
    ("shield", "[[crates_forbid]] of [[crates]]", "Workspace crates forbid unsafe code"),
])}
<p class="prose">Weavon compiles {D.NATIVE_INPUT_FORMATS} native readers ({D._REPO["inputFormats"]["total"]} in compat mode), {D.NATIVE_OUTPUT_FORMATS} native writers ({D._REPO["outputFormats"]["total"]} in compat mode), Lua 5.4.8, LPeg 1.1.0, CSL 1.0.2, and all {D.HIGHLIGHT_LANGUAGES} syntax definitions into one [[weavon_mb]] binary.</p>
</section>
<section id="architecture" aria-labelledby="architecture-title">
<h2 id="architecture-title">Built in Rust for memory safety and speed</h2>
{_checks([
    "MIT or Apache-2.0 codebase with zero Pandoc Haskell source or GPL assets",
    "[[crates_forbid]] of [[crates]] crates enforce `#![forbid(unsafe_code)]`",
    "Links only `/usr/lib/libSystem.B.dylib` on macOS ARM64",
    "Bounded parser limits stop runaway memory on untrusted input",
    "Embedded PDF engine, MCP, LSP, and WASM filters in native mode",
    f"Drop-in `--compat=pandoc-{P}` mode keeps existing Makefiles working",
])}
</section>
<section id="when-pandoc" aria-labelledby="when-pandoc-title">
<h2 id="when-pandoc-title">When to keep Haskell Pandoc</h2>
<ul class="caveats">
<li>You require exact GPL Pandoc data files such as <code>default.csl</code> or Pandoc office reference styles without passing <code>--csl</code> or <code>--reference-doc</code>.</li>
<li>You depend on the {D.CONFORMANCE["deliberate"]} deliberate conformance differences or the {D._REPO["inputFormats"]["partial"]} partial input formats (<code>json</code>, <code>mdoc</code>).</li>
<li>You compile custom Haskell filters directly against the upstream Pandoc library.</li>
</ul>
</section>
<section id="steps" aria-labelledby="steps-title">
<h2 id="steps-title">Try Pandoc in Rust on your own files</h2>
<!--steps-->
</section>
{_related([
    ("./pandoc-vs-weavon.html", "Compare tools", f"Side-by-side feature table of Pandoc {P} and Weavon."),
    ("./weavon-vs-carta.html", "Weavon vs Carta", "Head-to-head medians against Carta 0.0.16 on Apple Silicon."),
    ("./dashboard.html", "Compatibility report", "Every format, extension, option, and deliberate difference."),
])}""",
        "howto": {
            "name": "Install Weavon and compare bytes against Pandoc",
            "description": f"Install the Rust binary, run it in Pandoc {P} compat mode, and compare the output bytes on your own document.",
            "time": "PT2M",
            "tools": ["A terminal"],
            "steps": [
                {"id": "step-install", "name": "Install Weavon", "text": "Install the stripped Rust binary with one shell command.", "code": INSTALL_SH},
                {"id": "step-cmp", "name": "Verify byte equality", "text": "Run both converters on your own Markdown file and compare with `cmp`.", "code": f"cmp <(pandoc README.md -t html) <(weavon --compat=pandoc-{P} README.md -t html) && echo same"},
                {"id": "step-link", "name": "Enable drop-in mode", "text": "Link `pandoc` to `weavon` when you are ready for scripts to switch.", "code": "weavon setup --as-pandoc"},
            ],
        },
        "faqs": [
            ("Is Weavon a port of Pandoc's Haskell source code?", f"No. Weavon was built with AI coding tools from the Pandoc manual, documented interfaces, and black-box Pandoc {P} tests, with companion library notices in `THIRD_PARTY_NOTICES.md`."),
            (f"How compatible is Weavon with Pandoc {P}?", f"[[units_pass]] of [[units_total]] conformance units match Pandoc {P} output, warnings, and exit codes ([[units_pct]]). {D.CONFORMANCE['deliberate']} units differ on purpose because of GPL data files or oracle crashes."),
            ("How much smaller is the Rust binary than Pandoc?", f"The stripped ARM64 Weavon {V} binary is [[weavon_mb]] ([[weavon_mib]]), which is [[size_ratio]] times smaller than the [[pandoc_mb]] Pandoc {P} release binary."),
            ("Does Weavon use unsafe Rust?", "[[crates_forbid]] of [[crates]] workspace crates set `#![forbid(unsafe_code)]`. Only the three FFI and WebAssembly boundary crates (`weavon-c`, `weavon-lua`, `weavon-wasm`) use audited `unsafe` blocks."),
        ],
    }

# facts:history-start
    vs_carta = {
        "title": "Weavon vs Carta 0.0.16 head-to-head comparison",
        "description": f"The {RUN} Apple Silicon run of Weavon {CW} and Carta 0.0.16 on 11 conversion workloads, peak RSS, binary size, and Pandoc {CP} byte parity.",
        "h1": "Weavon and Carta, compared head to head",
        "crumb": "Weavon vs Carta",
        "graph": GRAPH_ARTICLE,
        "art": "speed",
        "answer": f"In the {RUN} run, Weavon {CW} is faster than Carta 0.0.16 on 9 of 11 workloads, uses lower peak memory on all 11, and matches Pandoc {CP} bytes in all 11 cases compared with 4 for default Carta.",
        "body": f"""<section id="summary" aria-labelledby="summary-title">
<h2 id="summary-title">Eleven workloads on Apple Silicon ARM64</h2>
{_tiles([
    ("gauge", "9 of 11", "Workloads where Weavon beats Carta on median time"),
    ("memory", "11 of 11", "Workloads where Weavon uses lower peak RSS"),
    ("equal-ok", "11 vs 4", f"Byte-equal cases against Pandoc {CP} by default"),
    ("size", "[[weavon_mb]] vs 16.37 MB", f"Weavon {V} binary vs Carta plus syntax folder"),
])}
<p class="prose">These rows come from the {RUN} run of Weavon {CW}, Carta 0.0.16, and Pandoc {CP}. The results of Weavon {V} against Pandoc {P} are on the <a href="./benchmarks.html#wall-time">benchmarks page</a>.</p>
<div class="table-scroll"><table id="carta-table"><caption class="sr-only">Quiet Apple Silicon ARM64 medians for Weavon {CW} and Carta 0.0.16 across 11 workloads (1 MB inputs, 106 KB DOCX), measured on {RUN}.</caption>
<thead><tr><th scope="col">Workload</th><th scope="col" class="num">Weavon {CW}</th><th scope="col" class="num">Carta 0.0.16</th><th scope="col" class="num">Weavon RSS</th><th scope="col" class="num">Carta RSS</th><th scope="col">Pandoc parity</th></tr></thead>
<tbody>
<tr><th scope="row">CommonMark to JSON</th><td class="num">28.51 ms</td><td class="num">50.32 ms</td><td class="num">27.1 MiB</td><td class="num">49.4 MiB</td><td>Both exact</td></tr>
<tr><th scope="row">HTML to JSON</th><td class="num">19.53 ms</td><td class="num">25.17 ms</td><td class="num">20.0 MiB</td><td class="num">39.6 MiB</td><td>Weavon exact, Carta duplicates classes</td></tr>
<tr><th scope="row">JSON to JSON</th><td class="num">7.87 ms</td><td class="num">9.71 ms</td><td class="num">9.3 MiB</td><td class="num">11.2 MiB</td><td>Both exact</td></tr>
<tr><th scope="row">JSON to HTML</th><td class="num">13.95 ms</td><td class="num">10.93 ms</td><td class="num">11.1 MiB</td><td class="num">12.0 MiB</td><td>Weavon exact, Carta skips MathML</td></tr>
<tr><th scope="row">JSON to HTML, no highlight</th><td class="num">9.52 ms</td><td class="num">10.79 ms</td><td class="num">10.2 MiB</td><td class="num">11.6 MiB</td><td>Weavon exact, Carta skips MathML</td></tr>
<tr><th scope="row">JSON to LaTeX</th><td class="num">14.41 ms</td><td class="num">13.21 ms</td><td class="num">10.7 MiB</td><td class="num">12.5 MiB</td><td>Both exact</td></tr>
<tr><th scope="row">JSON to LaTeX, no highlight</th><td class="num">9.89 ms</td><td class="num">14.20 ms</td><td class="num">9.9 MiB</td><td class="num">12.2 MiB</td><td>Both exact</td></tr>
<tr><th scope="row">Markdown to HTML</th><td class="num">62.61 ms</td><td class="num">62.97 ms</td><td class="num">29.3 MiB</td><td class="num">51.1 MiB</td><td>Weavon exact, Carta footnote link differs</td></tr>
<tr><th scope="row">Markdown to HTML, no highlight</th><td class="num">44.82 ms</td><td class="num">63.91 ms</td><td class="num">28.2 MiB</td><td class="num">50.8 MiB</td><td>Weavon exact, Carta footnote link differs</td></tr>
<tr><th scope="row">LaTeX to JSON</th><td class="num">26.06 ms</td><td class="num">41.28 ms</td><td class="num">27.3 MiB</td><td class="num">37.9 MiB</td><td>Weavon exact, Carta drops caret</td></tr>
<tr><th scope="row">DOCX (106 KB) to JSON</th><td class="num">54.65 ms</td><td class="num">95.48 ms</td><td class="num">35.9 MiB</td><td class="num">120.1 MiB</td><td>Weavon exact, Carta drops link title</td></tr>
</tbody></table></div>
</section>
<section id="scope" aria-labelledby="scope-title">
<h2 id="scope-title">Deployment and feature scope</h2>
<div class="table-scroll"><table id="carta-scope"><caption class="sr-only">Packaging and built-in capabilities of Weavon {V} and Carta 0.0.16.</caption>
<thead><tr><th scope="col">Area</th><th scope="col">Weavon {V}</th><th scope="col">Carta 0.0.16</th></tr></thead>
<tbody>
<tr><th scope="row">Install footprint</th><td>[[weavon_mb]] single stripped binary, zero extra files</td><td>11.52 MB binary plus 4.85 MB required <code>syntax/</code> folder (16.37 MB)</td></tr>
<tr><th scope="row">Highlight languages</th><td>[[highlight_langs]] built-in languages compressed inside the binary</td><td>External KDE XML files loaded from <code>syntax/</code></td></tr>
<tr><th scope="row">Embedded PDF</th><td>Pure-Rust PDF 1.7 with Croscore fonts, presets, PDF/A-2u, PDF/UA-1</td><td>Requires external PDF engine</td></tr>
<tr><th scope="row">Native tools</th><td>MCP, LSP, live preview, extract, redact, diff, chunk, lint, WASM filters</td><td>Converter focused on Pandoc CLI workflows</td></tr>
</tbody></table></div>
</section>
<section id="where-carta-wins" aria-labelledby="where-carta-wins-title">
<h2 id="where-carta-wins-title">Where Carta is the better choice</h2>
<ul class="caveats">
<li>In the {RUN} run, highlighted JSON to HTML (10.93 ms vs 13.95 ms) and highlighted JSON to LaTeX (13.21 ms vs 14.41 ms) ran 1.2 to 3.0 ms faster in Carta than in Weavon {CW} because <code>weavon-highlight</code> compiled with <code>opt-level = "z"</code> for binary size, and Carta writes math spans instead of MathML by default. In Weavon {V} ({D.WALL_METHOD["date"]}), hot and cold crate splitting lowered those same workloads to {_JH_W:.2f} ms and {_JL_W:.2f} ms while shrinking the binary to [[weavon_mb]].</li>
<li>Carta keeps syntax XML files unpacked on disk in a separate <code>syntax/</code> directory, which is convenient if you prefer editing those XML files directly instead of passing <code>--syntax-definition</code>.</li>
<li>If you want to benchmark multiple Rust converters against your own documents, run both side by side and diff the output with <code>cmp</code>.</li>
</ul>
</section>
{_related([
    ("./benchmarks.html", "Full benchmarks", "All 11 workloads, peak memory, binary size, and raw JSON."),
    ("./weavon-vs-ferrodoc.html", "Weavon vs ferrodoc", "Compare Weavon against the smaller ferrodoc binary."),
    ("./pandoc-vs-weavon.html", "Pandoc vs Weavon", f"Full side-by-side comparison with Pandoc {P}."),
])}""",
        "faqs": [
            ("Why was Carta faster on highlighted JSON to HTML and JSON to LaTeX in v0.2.0?", f"In v{CW}, `weavon-highlight` used `opt-level = \"z\"` and Carta skipped MathML. In v{V} ({D.WALL_METHOD['date']}), hot and cold crates cut those to {_JH_W:.2f} ms and {_JL_W:.2f} ms inside [[weavon_mb]]."),
            ("Does Weavon need an external syntax directory like Carta?", "No. Weavon compresses all [[highlight_langs]] built-in syntax definitions inside the single [[weavon_mb]] binary and unpacks them on first use."),
            ("Which converter uses less memory?", f"In the {RUN} run, Weavon {CW} uses lower peak RSS than Carta 0.0.16 on all 11 measured workloads, from 1.08x lower on JSON to HTML to 3.35x lower on DOCX to JSON (35.9 MiB vs 120.1 MiB)."),
            (f"Which converter matches Pandoc {CP} bytes more often?", f"Weavon {CW} matches Pandoc {CP} byte for byte in all 11 timed cases, while default Carta 0.0.16 matches in 4 of 11 cases."),
        ],
    }

    vs_ferrodoc = {
        "title": "Weavon vs ferrodoc 1.0.1 head-to-head comparison",
        "description": f"The {RUN} Apple Silicon run of Weavon {CW} and ferrodoc 1.0.1 on speed and peak RSS, plus binary size, format scope, and Pandoc {CP} parity.",
        "h1": "Weavon and ferrodoc, compared head to head",
        "crumb": "Weavon vs ferrodoc",
        "graph": GRAPH_ARTICLE,
        "art": "speed",
        "answer": f"In the {RUN} run, Weavon {CW} beats ferrodoc 1.0.1 on speed and peak memory in all 6 measured workloads while shipping all {D._REPO['inputFormats']['total'] + D._REPO['outputFormats']['total']} Pandoc formats, Lua 5.4, embedded PDF, and MCP.",
        "body": f"""<section id="results" aria-labelledby="results-title">
<h2 id="results-title">Six measured core workloads on Apple Silicon</h2>
{_tiles([
    ("gauge", "6 of 6", "Measured workloads where Weavon beats ferrodoc"),
    ("memory", "6 of 6", "Measured workloads with lower peak RSS in Weavon"),
    ("equal-ok", "6 vs 3", f"Byte-equal Pandoc {CP} outputs across those 6 cases"),
    ("size", "[[weavon_mb]] vs 4.92 MB", f"Full {D._REPO['inputFormats']['total'] + D._REPO['outputFormats']['total']}-format Weavon {V} vs narrower subset binary"),
])}
<p class="prose">These rows come from the {RUN} run of Weavon {CW}, ferrodoc 1.0.1, and Pandoc {CP}. The results of Weavon {V} against Pandoc {P} are on the <a href="./benchmarks.html#wall-time">benchmarks page</a>.</p>
<div class="table-scroll"><table id="ferrodoc-table"><caption class="sr-only">Quiet Apple Silicon ARM64 medians for Weavon {CW} and ferrodoc 1.0.1 on the 6 workloads measured in the {RUN} run.</caption>
<thead><tr><th scope="col">Workload (1 MB input)</th><th scope="col" class="num">Weavon {CW}</th><th scope="col" class="num">ferrodoc 1.0.1</th><th scope="col" class="num">Weavon RSS</th><th scope="col" class="num">ferrodoc RSS</th><th scope="col">Pandoc parity</th></tr></thead>
<tbody>
<tr><th scope="row">CommonMark to JSON</th><td class="num">28.51 ms</td><td class="num">44.59 ms</td><td class="num">27.1 MiB</td><td class="num">47.3 MiB</td><td>Weavon exact, ferrodoc API header differs</td></tr>
<tr><th scope="row">JSON to JSON</th><td class="num">7.87 ms</td><td class="num">12.36 ms</td><td class="num">9.3 MiB</td><td class="num">11.1 MiB</td><td>Both exact</td></tr>
<tr><th scope="row">JSON to HTML</th><td class="num">13.95 ms</td><td class="num">33.43 ms</td><td class="num">11.1 MiB</td><td class="num">14.8 MiB</td><td>Weavon exact, ferrodoc has no MathML</td></tr>
<tr><th scope="row">JSON to HTML, no highlight</th><td class="num">9.52 ms</td><td class="num">29.56 ms</td><td class="num">10.2 MiB</td><td class="num">14.6 MiB</td><td>Weavon exact, ferrodoc has no MathML</td></tr>
<tr><th scope="row">JSON to LaTeX</th><td class="num">14.41 ms</td><td class="num">16.60 ms</td><td class="num">10.7 MiB</td><td class="num">11.2 MiB</td><td>Both exact</td></tr>
<tr><th scope="row">JSON to LaTeX, no highlight</th><td class="num">9.89 ms</td><td class="num">16.12 ms</td><td class="num">9.9 MiB</td><td class="num">11.0 MiB</td><td>Both exact</td></tr>
</tbody></table></div>
</section>
<section id="scope" aria-labelledby="scope-title">
<h2 id="scope-title">Format and runtime scope</h2>
<div class="table-scroll"><table id="ferrodoc-scope"><caption class="sr-only">Capabilities included in Weavon {V} and ferrodoc 1.0.1.</caption>
<thead><tr><th scope="col">Capability</th><th scope="col">Weavon {V}</th><th scope="col">ferrodoc 1.0.1</th></tr></thead>
<tbody>
<tr><th scope="row">Stripped ARM64 binary</th><td>[[weavon_mb]] ([[weavon_mib]])</td><td>4.92 MB (4.69 MiB)</td></tr>
<tr><th scope="row">Cold start (--version), {RUN} run</th><td>2.65 ms, 2.5 MiB RSS for Weavon {CW}</td><td>2.20 ms, 2.3 MiB RSS</td></tr>
<tr><th scope="row">LaTeX reader</th><td>Included ({_LATEX_W:.2f} ms for 1 MB)</td><td>Not supported</td></tr>
<tr><th scope="row">Lua 5.4 and citeproc</th><td>Included ([[lua_equal]] of [[lua_total]] Lua APIs, CSL 1.0.2)</td><td>Omitted</td></tr>
<tr><th scope="row">Embedded PDF, Office, server</th><td>All built into the single binary</td><td>Omitted</td></tr>
</tbody></table></div>
</section>
<section id="where-ferrodoc-wins" aria-labelledby="where-ferrodoc-wins-title">
<h2 id="where-ferrodoc-wins-title">Where ferrodoc is the better choice</h2>
<ul class="caveats">
<li>The ferrodoc binary is 4.92 MB compared with [[weavon_mb]] for Weavon {V} because it leaves out the LaTeX reader, Lua 5.4, citeproc, PDF, Office writers, and HTTP server.</li>
<li>In the {RUN} run, cold process startup for <code>--version</code> took 2.20 ms in ferrodoc compared with 2.65 ms in Weavon {CW}.</li>
<li>If you strictly need a smaller binary for a narrow set of Markdown, HTML, and JSON conversions and do not need MathML, LaTeX input, or Lua filters, ferrodoc keeps the footprint smaller.</li>
</ul>
</section>
{_related([
    ("./weavon-vs-carta.html", "Weavon vs Carta", "Compare Weavon against Carta 0.0.16 on all 11 workloads."),
    ("./benchmarks.html", "Full benchmarks", "Interactive multi-tool charts and raw JSON data."),
    ("./best-pandoc-alternative.html", "Alternatives", "Decision checklist for picking a document converter."),
])}""",
        "faqs": [
            ("Why is ferrodoc smaller on disk than Weavon?", "ferrodoc 1.0.1 is 4.92 MB because it omits the LaTeX reader, Lua 5.4.8, citeproc, embedded PDF, Office writers, MCP, LSP, and HTTP server. Weavon includes all of them in [[weavon_mb]]."),
            ("Does ferrodoc convert LaTeX input?", f"No. ferrodoc 1.0.1 has no LaTeX reader, while Weavon {V} parses 1 MB of LaTeX to Pandoc JSON in {_LATEX_W:.2f} ms."),
            ("Which tool is faster on CommonMark and JSON conversions?", f"In the {RUN} run, Weavon {CW} is 1.15x to 3.11x faster than ferrodoc 1.0.1 across all 6 measured workloads and uses lower peak RSS in every case."),
            ("Does ferrodoc emit Pandoc MathML?", "No. ferrodoc writes math as HTML spans with no MathML option, while Weavon matches the MathML bytes of Pandoc."),
        ],
    }

# facts:history-end

    docx_to_md = {
        "title": "Convert Word DOCX to Markdown fast in Rust with Weavon",
        "description": f"Weavon reads a 106 KB Word DOCX file in {_DOCX_W:.2f} ms, {_DOCX_SPEED}x faster than Pandoc {P}, and writes Markdown with lossless round-trip, tracked changes, and Git diffs.",
        "h1": "Convert Word DOCX to Markdown with a fast Rust reader",
        "crumb": "DOCX to Markdown",
        "graph": GRAPH_HOWTO,
        "art": "diff",
        "answer": f"Weavon {V} reads a 106 KB Word DOCX file into the Pandoc document tree in {_DOCX_W:.2f} ms and {_DOCX_WR:.1f} MiB RSS, {_DOCX_SPEED} times faster than Pandoc {P}, and writes Markdown from that tree.",
        "body": f"""<section id="speed" aria-labelledby="speed-title">
<h2 id="speed-title">Fast DOCX parsing with low memory use</h2>
{_tiles([
    ("gauge", f"{_DOCX_W:.2f} ms", f"106 KB DOCX to JSON median, Pandoc needs {_DOCX_P:,.2f} ms"),
    ("memory", f"{_DOCX_WR:.1f} MiB", f"Peak RSS, Pandoc needs {_DOCX_PR:.1f} MiB"),
    ("bolt", f"{_DOCX_SPEED}x", f"Faster than Pandoc {P} with identical bytes"),
    ("diff", "Lossless", "Round-trip DOCX and PPTX preservation"),
])}
<p class="prose">Weavon reads styles, tables, footnotes, comments, and embedded media directly from OOXML in pure Rust. The benchmark reads the file to Pandoc JSON with {_DOCX_RSS_RATIO} times less peak memory than Pandoc {P}.</p>
</section>
<section id="track-changes" aria-labelledby="track-changes-title">
<h2 id="track-changes-title">Tracked changes, lossless round-trip, and Git diffs</h2>
{_cmds([
    ("--track-changes=accept", "Apply all Word insertions and deletions into clean Markdown."),
    ("--track-changes=reject", "Discard pending Word revisions and keep the original text."),
    ("--track-changes=all", "Preserve insertions, deletions, and reviewer comments in output."),
    ("weavon extract doc.docx", "Produce clean LLM Markdown or JSON Lines chunks in one step."),
    ("weavon git-setup", "Configure Git textconv so `git diff` renders readable Word changes."),
    ("Lossless round-trip", "Preserve OOXML structure and styles across DOCX and PPTX edits."),
])}
</section>
<section id="limits" aria-labelledby="limits-title">
<h2 id="limits-title">Known limits for Word conversion</h2>
<ul class="caveats">
<li>When writing new DOCX files from Markdown without <code>--reference-doc</code>, Weavon uses its own default styles instead of Pandoc's GPL reference template.</li>
<li>Complex Word macros and ActiveX controls are ignored by design for safety.</li>
</ul>
</section>
<section id="steps" aria-labelledby="steps-title">
<h2 id="steps-title">Convert Word files from the terminal</h2>
<!--steps-->
</section>
{_related([
    ("./docx-diff-tracked-changes.html", "Word DOCX diff", "Compare two Word files and export native tracked changes."),
    ("./pdf-to-markdown-rust.html", "PDF to Markdown", "Extract multi-column PDFs into clean Markdown in Rust."),
    ("./llm-rag-pipeline.html", "LLM and RAG", "Chunk Word handbooks into JSON Lines with heading breadcrumbs."),
])}""",
        "howto": {
            "name": "Convert Word DOCX files to Markdown and enable Git diffs",
            "description": "Convert a Word document to Markdown, control tracked changes, and enable Git textconv diffs with Weavon.",
            "time": "PT2M",
            "tools": ["Weavon"],
            "steps": [
                {"id": "step-convert", "name": "Convert DOCX to Markdown", "text": "Convert a Word document to clean GitHub Flavored Markdown and extract media.", "code": "weavon proposal.docx -t gfm --extract-media=./media -o proposal.md"},
                {"id": "step-track", "name": "Choose tracked changes mode", "text": "Pass `--track-changes=accept`, `reject`, or `all` when reviewing edited contracts.", "code": "weavon contract.docx --track-changes=all -t markdown -o review.md"},
                {"id": "step-git", "name": "Enable Git diffs for Office files", "text": "Run `weavon git-setup` once so `git diff` shows readable changes for `.docx`, `.pptx`, and `.pdf`.", "code": "weavon git-setup"},
            ],
        },
        "faqs": [
            ("How fast is Weavon at reading DOCX files?", f"On the 106 KB DOCX to JSON benchmark on Apple M1, Weavon {V} takes {_DOCX_W:.2f} ms and {_DOCX_WR:.1f} MiB peak RSS compared with {_DOCX_P:,.2f} ms and {_DOCX_PR:.1f} MiB for Pandoc {P}, {_DOCX_SPEED} times faster."),
            ("Does Weavon support Word tracked changes?", "Yes. Pass `--track-changes=accept`, `--track-changes=reject`, or `--track-changes=all` when reading DOCX, or use `weavon diff` to generate new tracked changes."),
            ("Can Weavon diff Word files inside Git?", "Yes. Run `weavon git-setup` to configure Git textconv filters for DOCX, PPTX, and PDF files automatically."),
            ("Does Weavon work with Python or Node for batch DOCX conversion?", "Yes. Install `pip install weavon` (or build the optional Node.js N-API native addon) to convert DOCX files in process with zero subprocesses."),
        ],
    }

    pdf_to_md = {
        "title": "Convert PDF to Markdown in Rust with Weavon",
        "description": "Extract born-digital and multi-column PDF files to Markdown, JSON, or RAG chunks in pure Rust using Weavon's structure-tree and XY-cut reader plus optional OCR hook.",
        "h1": "Convert PDF to Markdown in pure Rust",
        "crumb": "PDF to Markdown",
        "graph": GRAPH_HOWTO,
        "art": "docs",
        "answer": "Weavon extracts born-digital and multi-column PDFs into clean Markdown, JSON, or RAG chunks using a structure tree and XY-cut layout engine with an optional OCR hook.",
        "body": f"""<section id="how-reader-works" aria-labelledby="how-reader-works-title">
<h2 id="how-reader-works-title">Structure trees first, XY-cut columns second</h2>
{_cards([
    ("tree", "Tagged PDF tree", None, "Reads `/StructTreeRoot` headings, lists, paragraphs, and tables directly when present.", None),
    ("layers", "Multi-column XY-cut", None, "Splits multi-column academic and report layouts into natural reading order on untagged PDFs.", None),
    ("chunk", "Direct RAG chunks", "weavon extract --format chunks", "Emits JSON Lines records with `heading_path` and token estimates in one pass.", "./llm-rag-pipeline.html"),
    ("search", "Optional OCR hook", "--ocr CMD", "Pipes scanned image pages to your local OCR command with page metadata env vars.", None),
])}
</section>
<section id="extract-cli" aria-labelledby="extract-cli-title">
<h2 id="extract-cli-title">Extract PDFs, Office docs, and URLs with one command</h2>
<pre><code>weavon extract paper.pdf --format markdown -o paper.md
weavon extract paper.pdf --format chunks --max-tokens 512 -o paper.jsonl
weavon extract scan.pdf --ocr "tesseract stdin stdout" -o scan.md</code></pre>
<p class="prose">The same <code>weavon extract</code> command reads PDF, DOCX, PPTX, HTML, EPUB, LaTeX, and remote URLs when you pass <code>--allow-network</code>.</p>
</section>
<section id="limits" aria-labelledby="limits-title">
<h2 id="limits-title">Known limits for PDF extraction</h2>
<ul class="caveats">
<li>Weavon does not bundle an embedded OCR neural model inside the [[weavon_mb]] binary. Scanned image pages emit <code>W_PDF_SCANNED_PAGE_NEEDS_OCR</code> unless you pass <code>--ocr CMD</code>.</li>
<li>Complex rotated tables and handwritten annotations may need a dedicated vision pipeline.</li>
</ul>
</section>
<section id="steps" aria-labelledby="steps-title">
<h2 id="steps-title">Extract Markdown from a PDF</h2>
<!--steps-->
</section>
{_related([
    ("./embedded-pdf.html", "Embedded PDF writer", "Generate PDF 1.7, PDF/A-2u, and PDF/UA-1 without TeX."),
    ("./markitdown-alternative.html", "MarkItDown alternative", "Compare Weavon extract against Python ingestion tools."),
    ("./llm-rag-pipeline.html", "LLM and RAG", "Build clean retrieval pipelines with heading metadata."),
])}""",
        "howto": {
            "name": "Convert a PDF file to Markdown or RAG chunks with Weavon",
            "description": "Use weavon extract to turn born-digital or scanned PDF files into Markdown or JSON Lines chunks.",
            "time": "PT2M",
            "tools": ["Weavon"],
            "steps": [
                {"id": "step-md", "name": "Extract clean Markdown", "text": "Run `weavon extract` on a born-digital PDF to get heading-structured Markdown.", "code": "weavon extract report.pdf --format markdown -o report.md"},
                {"id": "step-chunks", "name": "Emit RAG JSON Lines", "text": "Switch `--format` to `chunks` for token-bounded retrieval records.", "code": "weavon extract report.pdf --format chunks --max-tokens 512 -o chunks.jsonl"},
                {"id": "step-ocr", "name": "Add an OCR command for scans", "text": "Pass `--ocr CMD` when processing image-only scanned PDF pages.", "code": 'weavon extract scanned.pdf --ocr "tesseract stdin stdout" -o scanned.md'},
            ],
        },
        "faqs": [
            ("How does Weavon handle multi-column PDFs?", "When a PDF is tagged, Weavon reads the logical structure tree. For untagged PDFs, Weavon applies an XY-cut layout pass to reconstruct multi-column reading order."),
            ("Does Weavon do OCR on scanned PDFs?", "Weavon does not bundle an OCR model in the [[weavon_mb]] binary. Pass `--ocr CMD` to `weavon extract` to run Tesseract or another local recognizer on scanned pages."),
            ("Can I convert PDFs to Markdown in the browser?", "Yes. The `weavon-wasm` build with `--features pdf` reads born-digital PDFs locally in the playground with no file upload."),
            ("What output formats does weavon extract support?", "`weavon extract` writes `markdown`, `json` (Pandoc AST), or `chunks` (JSON Lines for RAG)."),
        ],
    }

    markitdown_alt = {
        "title": "Weavon as a fast Rust alternative to MarkItDown",
        "description": f"Compare Weavon {V} and Microsoft MarkItDown for converting Office files, PDFs, HTML, and URLs to Markdown, RAG chunks, and redacted text with zero Python runtime.",
        "h1": "A single-binary Rust alternative to MarkItDown",
        "crumb": "MarkItDown alternative",
        "graph": GRAPH_HOWTO,
        "art": "docs",
        "answer": "Weavon replaces Python document ingestion stacks with one [[weavon_mb]] binary that extracts Office files, PDFs, HTML, and URLs into clean Markdown, RAG chunks, and redacted text.",
        "body": f"""<section id="compare" aria-labelledby="compare-title">
<h2 id="compare-title">Weavon and MarkItDown side by side</h2>
<div class="table-scroll"><table id="markitdown-table"><caption class="sr-only">Architectural comparison between Weavon {V} and Microsoft MarkItDown.</caption>
<thead><tr><th scope="col">Dimension</th><th scope="col">Weavon {V}</th><th scope="col">MarkItDown</th></tr></thead>
<tbody>
<tr><th scope="row">Runtime</th><td>Single [[weavon_mb]] stripped Rust binary, 1 macOS dylib</td><td>Python runtime plus pip dependencies</td></tr>
<tr><th scope="row">Cold start</th><td>[[cold_weavon]]</td><td>Python interpreter plus library import time</td></tr>
<tr><th scope="row">Document formats</th><td>{D.NATIVE_INPUT_FORMATS} native readers ({D._REPO["inputFormats"]["total"]} compat), {D.NATIVE_OUTPUT_FORMATS} native writers ({D._REPO["outputFormats"]["total"]} compat), full Pandoc AST</td><td>Office, PDF, HTML, audio, images, ZIP via Python plugins</td></tr>
<tr><th scope="row">URL and HTML cleanup</th><td><code>weavon extract URL --allow-network --main-content</code></td><td>Built-in HTTP and BeautifulSoup converters</td></tr>
<tr><th scope="row">RAG chunking</th><td>Built-in <code>weavon chunk</code> with heading paths</td><td>External chunker needed</td></tr>
<tr><th scope="row">PII and secret redaction</th><td>Built-in deterministic <code>weavon redact</code> plus EXIF scrub</td><td>External redaction tool needed</td></tr>
<tr><th scope="row">MCP server</th><td>Built-in <code>weavon mcp</code> (stdio and Streamable HTTP)</td><td>Separate <code>markitdown-mcp</code> Python package</td></tr>
<tr><th scope="row">Bindings</th><td>CLI, Rust, C ABI, Python ctypes (optional PyO3), Node.js WASM (optional N-API), browser WASM</td><td>Python native</td></tr>
</tbody></table></div>
</section>
<section id="redact" aria-labelledby="redact-title">
<h2 id="redact-title">Extract, chunk, and redact before sending to an LLM</h2>
<pre><code>weavon extract https://example.com/post --allow-network --main-content -o post.md
weavon redact contract.docx --profile all --typed-placeholders --report json -o safe.md
weavon chunk safe.md --max-tokens 512 -o chunks.jsonl</code></pre>
<p class="prose"><code>weavon redact</code> scrubs PII, API secrets, custom terms, and EXIF, PNG, or GIF image metadata deterministically with an audit report.</p>
</section>
<section id="where-markitdown-wins" aria-labelledby="where-markitdown-wins-title">
<h2 id="where-markitdown-wins-title">Where MarkItDown is the better choice</h2>
<ul class="caveats">
<li>MarkItDown integrates directly with Azure Document Intelligence, audio transcription, and vision-model image captioning inside Python.</li>
<li>Teams that rely on MarkItDown's Python plugin ecosystem for proprietary media formats can drop in custom Python converters without leaving Python.</li>
<li>Weavon focuses on deterministic, sandboxed text, Office, markup, and born-digital PDF extraction at native Rust speed.</li>
</ul>
</section>
<section id="steps" aria-labelledby="steps-title">
<h2 id="steps-title">Switch an ingestion pipeline to Weavon</h2>
<!--steps-->
</section>
{_related([
    ("./pdf-to-markdown-rust.html", "PDF to Markdown", "How Weavon reads multi-column and tagged PDFs."),
    ("./weavon-mcp.html", "Weavon MCP server", "Expose extract, chunk, and convert directly to AI agents."),
    ("./llm-rag-pipeline.html", "LLM and RAG", "Heading-aware JSON Lines chunks and llms.txt generation."),
])}""",
        "howto": {
            "name": "Extract and redact documents for LLMs with Weavon",
            "description": "Install Weavon, extract clean Markdown from a DOCX or PDF file, and redact PII and secrets before chunking.",
            "time": "PT2M",
            "tools": ["Weavon"],
            "steps": [
                {"id": "step-install", "name": "Install the single binary", "text": "Install Weavon with zero Python dependencies.", "code": INSTALL_SH},
                {"id": "step-extract", "name": "Extract clean Markdown", "text": "Extract Office, PDF, or HTML documents with one command.", "code": "weavon extract handbook.docx --clean --format markdown -o handbook.md"},
                {"id": "step-redact", "name": "Redact sensitive fields", "text": "Scrub PII, secrets, and image metadata deterministically before indexing.", "code": "weavon redact handbook.md --profile all --typed-placeholders -o clean.md"},
            ],
        },
        "faqs": [
            ("Can Weavon extract web URLs like MarkItDown?", "Yes. Run `weavon extract https://example.com --allow-network --main-content` to fetch a web page and write clean Markdown."),
            ("Does Weavon work from Python if my app is written in Python?", "Yes. Run `pip install weavon` for native in-process bindings without spawning a subprocess."),
            ("What does weavon redact remove?", "`weavon redact` removes PII, API secrets, literal terms, glob patterns, and document or EXIF, PNG, and GIF metadata, and writes a text or JSON audit report."),
            ("When should I keep MarkItDown instead?", "Keep MarkItDown if you need built-in audio transcription, image captioning via vision LLMs, or Azure Document Intelligence inside a Python stack."),
        ],
    }

    weavon_mcp = {
        "title": "Weavon MCP server for AI coding agents and document tools",
        "description": "Run weavon mcp over stdio or Streamable HTTP to give Claude, Cursor, and MCP agents 8 sandboxed local tools for convert, extract, chunk, diff, lint, and citations.",
        "h1": "Connect AI agents to documents with weavon mcp",
        "crumb": "Weavon MCP",
        "graph": GRAPH_HOWTO,
        "art": "coding",
        "answer": "Run `weavon mcp` to expose eight sandboxed document tools over stdio or Streamable HTTP so Claude, Cursor, and MCP clients convert, extract, chunk, diff, and lint locally.",
        "body": f"""<section id="tools" aria-labelledby="tools-title">
<h2 id="tools-title">Eight local document tools in one MCP server</h2>
{_cmds([
    ("convert", f"Convert between {D.NATIVE_INPUT_FORMATS} input formats and {D.NATIVE_OUTPUT_FORMATS} output formats in native mode ({D._REPO['inputFormats']['total']} and {D._REPO['outputFormats']['total']} in compat mode), including embedded PDF."),
    ("extract", "Extract Office, PDF, HTML, or allowed URLs to clean Markdown or chunks."),
    ("chunk", "Split long documents into heading-aware JSON Lines retrieval chunks."),
    ("diff", "Compare two document versions semantically into redlines or JSON."),
    ("lint", "Run accessibility and DocOps lint checks with structured diagnostics."),
    ("inspect", "Inspect detected format, enabled extensions, and document AST summary."),
    ("fmt", "Format Markdown while refusing any change to the parsed AST."),
    ("resolve_citations", "Resolve DOI, arXiv, PMID, and ISBN keys into a citation lockfile."),
])}
</section>
<section id="security" aria-labelledby="security-title">
<h2 id="security-title">Sandboxed by default over stdio or HTTP</h2>
<p class="prose">By default <code>weavon mcp</code> restricts file reads to <code>--root DIR</code>, disables disk writes and network fetches, and enforces a 30-second tool timeout.</p>
<pre><code>{{
  "mcpServers": {{
    "weavon": {{
      "command": "weavon",
      "args": ["mcp", "--root", "/path/to/docs"]
    }}
  }}
}}</code></pre>
<p class="prose">Pass <code>--http 127.0.0.1:8808 --token SECRET</code> for Streamable HTTP at <code>/mcp</code> with Bearer authentication, or <code>--sandbox</code> for inline input only.</p>
</section>
<section id="limits" aria-labelledby="limits-title">
<h2 id="limits-title">Known limits for MCP mode</h2>
<ul class="caveats">
<li>Disk writes stay disabled until you pass <code>--allow-write</code>, and remote URL fetches stay disabled until you pass <code>--allow-network</code>.</li>
<li>Streamable HTTP binds to loopback addresses by default and requires explicit bearer token configuration when exposed to local services.</li>
</ul>
</section>
<section id="steps" aria-labelledby="steps-title">
<h2 id="steps-title">Start weavon mcp in three steps</h2>
<!--steps-->
</section>
{_related([
    ("./weavon-lsp.html", "Weavon LSP server", "Editor diagnostics, outline, hover, and live hot-reload preview."),
    ("./markitdown-alternative.html", "MarkItDown alternative", "Fast single-binary extraction, chunking, and PII redaction."),
    ("./pandoc-server-rust.html", "HTTP server", "REST and pandoc-server endpoints with sandboxed Lua."),
])}""",
        "howto": {
            "name": "Connect Weavon MCP to an AI agent",
            "description": "Start weavon mcp over stdio for desktop agents or over Streamable HTTP with a bearer token.",
            "time": "PT2M",
            "tools": ["Weavon", "An MCP client"],
            "steps": [
                {"id": "step-install", "name": "Install Weavon", "text": "Install the single Weavon binary on macOS, Linux, or Windows.", "code": INSTALL_SH},
                {"id": "step-stdio", "name": "Run over stdio", "text": "Point your MCP client at `weavon mcp --root .` to limit file reads to one project folder.", "code": "weavon mcp --root ."},
                {"id": "step-http", "name": "Or serve Streamable HTTP", "text": "Bind to loopback with a bearer token for browser or container clients.", "code": 'WEAVON_MCP_TOKEN="dev-token" weavon mcp --http 127.0.0.1:8808 --root .'},
            ],
        },
        "faqs": [
            ("Which MCP transports does weavon mcp support?", "`weavon mcp` serves standard stdio by default and Streamable HTTP at `/mcp` when you pass `--http ADDR`."),
            ("Can an AI agent read files outside my project folder?", "No. `--root DIR` restricts file paths to the chosen folder, and `--sandbox` disables filesystem access altogether."),
            ("Which tools are exposed by weavon mcp?", "It exposes `convert`, `extract`, `chunk`, `diff`, `lint`, `inspect`, `fmt`, and `resolve_citations`."),
            ("Does weavon mcp require Node.js or Python?", "No. The MCP server is compiled directly into the single [[weavon_mb]] Weavon Rust binary."),
        ],
    }

    weavon_lsp = {
        "title": "Weavon LSP server and live hot-reload document preview",
        "description": "Run weavon lsp and weavon preview for Markdown diagnostics, outline, hover, completion, formatting, and hot-reload HTML, slides, or PDF preview.",
        "h1": "Real-time diagnostics and live preview with weavon lsp",
        "crumb": "Weavon LSP",
        "graph": GRAPH_HOWTO,
        "art": "coding",
        "answer": "Weavon ships a native Language Server Protocol server and hot-reload browser preview for Markdown and technical docs with diagnostics, outline, hover, completion, and formatting.",
        "body": f"""<section id="features" aria-labelledby="features-title">
<h2 id="features-title">Eight editor features from one binary</h2>
{_checks([
    "Live accessibility and DocOps diagnostics as you type",
    "Document symbol outline across headings and sections",
    "Go-to-definition for labels, citations, and includes",
    "Find references across cross-references and anchors",
    "Hover previews for citation keys and reference links",
    "Completions for citations, cross-refs, and extensions",
    "AST-safe document formatting and quick fixes",
    "Integrated live preview (`weavon lsp --preview`)",
])}
</section>
<section id="preview" aria-labelledby="preview-title">
<h2 id="preview-title">Hot-reload preview for HTML, slides, and PDF</h2>
<p class="prose">Run <code>weavon preview</code> standalone or pass <code>--preview</code> to <code>weavon lsp</code>. Every save of the file or an <code>x_include</code> dependency updates the browser tab automatically.</p>
<pre><code>weavon preview paper.md --format html --open
weavon preview deck.md --format slides --port 4000
weavon lsp --preview --format pdf</code></pre>
</section>
<section id="limits" aria-labelledby="limits-title">
<h2 id="limits-title">Known limits for LSP and preview</h2>
<ul class="caveats">
<li><code>weavon lsp</code> provides document structure, citation, cross-reference, and lint intelligence rather than programming-language type checking inside fenced code blocks.</li>
<li>PDF preview relies on your browser's PDF viewer or embedded PDF rendering.</li>
</ul>
</section>
<section id="steps" aria-labelledby="steps-title">
<h2 id="steps-title">Enable weavon lsp and preview</h2>
<!--steps-->
</section>
{_related([
    ("./weavon-mcp.html", "Weavon MCP server", "Give AI coding agents eight sandboxed document tools."),
    ("./better-pandoc.html", "Native workflows", "Multi-target books, live CSV includes, and starter templates."),
    ("./install.html", "Install Weavon", "CLI installers, VS Code extension, and Neovim plugin."),
])}""",
        "howto": {
            "name": "Start live preview and LSP diagnostics with Weavon",
            "description": "Launch hot-reload browser preview on a Markdown document and wire weavon lsp into your editor.",
            "time": "PT2M",
            "tools": ["Weavon", "VS Code or Neovim"],
            "steps": [
                {"id": "step-preview", "name": "Start hot-reload preview", "text": "Open a local live-reloading browser view for any Markdown, LaTeX, or Org document.", "code": "weavon preview README.md --open"},
                {"id": "step-lsp", "name": "Start the LSP server", "text": "Point your editor LSP client at `weavon lsp --stdio`.", "code": "weavon lsp --stdio"},
                {"id": "step-combined", "name": "Combine LSP with live preview", "text": "Pass `--preview` so editor edits stream straight to a browser preview.", "code": "weavon lsp --preview --format html"},
            ],
        },
        "faqs": [
            ("What does weavon lsp provide inside an editor?", "`weavon lsp` provides live diagnostics, document outline, definitions, references, hover, completion, AST-safe formatting, and quick fixes over stdio."),
            ("Which preview formats does weavon preview support?", "Pass `--format html`, `--format slides`, or `--format pdf` to `weavon preview` or `weavon lsp --preview`."),
            ("Does live preview track included files?", "Yes. Changes to the root document or any file pulled in via `x_include` trigger an automatic reload."),
            ("Does weavon lsp work with Neovim and VS Code?", "Yes. Any editor supporting standard Language Server Protocol over stdio can run `weavon lsp --stdio`."),
        ],
    }

    return {
        "pandoc-rust.html": pandoc_rust,
        "weavon-vs-carta.html": vs_carta,
        "weavon-vs-ferrodoc.html": vs_ferrodoc,
        "docx-to-markdown.html": docx_to_md,
        "pdf-to-markdown-rust.html": pdf_to_md,
        "markitdown-alternative.html": markitdown_alt,
        "weavon-mcp.html": weavon_mcp,
        "weavon-lsp.html": weavon_lsp,
    }

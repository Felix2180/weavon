#!/usr/bin/env python3
"""Build the static Weavon website in `site/` from one source.

Usage:
    python3 tools/site/build_site.py            write the generated files
    python3 tools/site/build_site.py --check    exit 1 when a file differs
    python3 tools/site/build_site.py --png      also render the PNG images

The script writes each HTML page, the data files, the crawler files, the
SVG assets of the site, and the brand marks in `assets/` at the repository
root. `--png` renders `site/assets/og-card.png` and `assets/weavon-avatar.png`
with headless Chrome. `styles.css` and the `*.js` files are hand-written. The shared
head, header and footer, and the JSON-LD of each page, come from one place,
so the visible FAQ text and the JSON-LD text cannot drift apart.
"""

from __future__ import annotations

import argparse
import json
import math
import re
import shutil
import subprocess
import sys
import tempfile
from html import escape
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

import brand  # noqa: E402
import icons  # noqa: E402
import site_copy  # noqa: E402
import site_data as D  # noqa: E402

ROOT = Path(__file__).resolve().parents[2]
SITE = ROOT / "site"
ASSETS = ROOT / "assets"
SITE_URL = D.SITE_URL
ORIGIN = D.ORIGIN
REPO = D.REPO_URL
RELEASES = f"{REPO}/releases"
INTEGRATIONS = f"{REPO}/blob/main/docs/INTEGRATIONS.md"
OG_IMAGE = f"{ORIGIN}assets/og-card.png"
OG_ALT = "The Weavon panda, a minimalist black and white panda head on warm off-white, beside the headline Drop-in Pandoc 3.13 in Rust."
LICENSES = ["https://spdx.org/licenses/MIT.html", "https://spdx.org/licenses/Apache-2.0.html"]
INDEXNOW_KEY = "a8d3f6c2e9417b50d4f8c1e3a6b9072d"
GSC_FILE = "google2f74e80c9b2d96cd.html"
CHROME = "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome"

NAV = [
    ("./", "Overview", "index.html"),
    ("./playground.html", "Playground", "playground.html"),
    ("./benchmarks.html", "Benchmarks", "benchmarks.html"),
    ("./dashboard.html", "Compatibility", "dashboard.html"),
    ("./install.html", "Install", "install.html"),
]

# The installers at the repository root. The site serves a copy of each, so
# that `curl -fsSL https://weavon.github.io/weavon/install.sh | sh` works.
INSTALLERS = ["install.sh", "install.ps1"]

FOOTER_PRIMARY = [
    ("./", "Overview"),
    ("./playground.html", "Playground"),
    ("./benchmarks.html", "Benchmarks"),
    ("./dashboard.html", "Compatibility"),
    ("./install.html", "Install"),
    (REPO, "GitHub"),
    (RELEASES, "Releases"),
    (INTEGRATIONS, "Integrations"),
]

FOOTER_MORE = [
    ("./pandoc-replacement.html", "Migration guide"),
    ("./faster-pandoc.html", "Performance deep dive"),
    ("./better-pandoc.html", "Native workflows"),
    ("./pandoc-vs-weavon.html", "Compare tools"),
    ("./best-pandoc-alternative.html", "Alternatives"),
    ("./markdown-to-pdf-without-latex.html", "PDF without LaTeX"),
    ("./embedded-pdf.html", "Embedded PDF"),
    ("./llm-rag-pipeline.html", "LLM and RAG"),
    ("./pandoc-lua-filters-rust.html", "Lua filters"),
    ("./docx-diff-tracked-changes.html", "Word DOCX diff"),
    ("./pandoc-server-rust.html", "HTTP server"),
    ("./pandoc-wasm-browser.html", "Browser WebAssembly"),
    ("./pandoc-python-node-bindings.html", "Python and Node"),
    ("./llms.txt", "LLMs.txt"),
    ("./feed.xml", "Atom feed"),
]

FOOTER = FOOTER_PRIMARY + FOOTER_MORE

# --------------------------------------------------------------------------
# Numbers derived from the receipts


def load_json(relative: str) -> dict:
    return json.loads((ROOT / relative).read_text(encoding="utf-8"))


def fmt_int(value: int) -> str:
    return f"{value:,}"


def fmt_ms(value: float) -> str:
    return f"{value:,.1f} ms"


def speedups() -> list[float]:
    return [pandoc / weavon for _, weavon, pandoc, _, _ in D.WALL_ROWS]


def speed_span() -> str:
    values = speedups()
    return f"{min(values):.1f} to {max(values):.1f} times"


def competitor_counts() -> dict[str, int]:
    """Counts the byte-equal cases of each tool, and the cases where a tool is faster than Weavon."""
    counts: dict[str, int] = {}
    for key, *_ in D.COMPETITOR_TOOLS:
        equal = faster = ran = 0
        for _, _, _, cells in D.COMPETITOR_CASES:
            cell = cells[key]
            if cell[0] == D.UNSUPPORTED:
                continue
            ran += 1
            equal += cell[2] is None
            faster += cell[0] < cells["weavon"][0]
        counts[f"{key}_equal"], counts[f"{key}_faster"], counts[f"{key}_ran"] = equal, faster, ran
    return counts


def facts_tokens() -> dict[str, str]:
    conversions = D.WALL_ROWS[1:]
    weavon_rss = [row[3] for row in conversions]
    pandoc_rss = [row[4] for row in conversions]
    caps = capabilities_summary()
    comp = competitor_counts()
    corpus = load_json("spec/corpus.json")["totals"]
    return {
        "speed_span": speed_span(),
        "rss_weavon": f"{min(weavon_rss):.1f} MiB to {max(weavon_rss):.1f} MiB",
        "rss_pandoc": f"{min(pandoc_rss):.1f} MiB to {max(pandoc_rss):.1f} MiB",
        "units_pass": fmt_int(D.CONFORMANCE["passing"]),
        "units_total": fmt_int(D.CONFORMANCE["total"]),
        "units_pct": f"{100 * D.CONFORMANCE['passing'] / D.CONFORMANCE['total']:.2f}%",
        "in_pass": str(caps["inputFormats"]["passing"]),
        "in_total": str(caps["inputFormats"]["total"]),
        "out_pass": str(caps["outputFormats"]["passing"]),
        "out_total": str(caps["outputFormats"]["total"]),
        "opt_pass": str(caps["options"]["passing"]),
        "opt_total": str(caps["options"]["total"]),
        "ext_pass": str(caps["extensions"]["passing"]),
        "ext_total": str(caps["extensions"]["total"]),
        "server_equal": fmt_int(D.SERVER["matrixEqual"]),
        "server_total": fmt_int(D.SERVER["matrixTotal"]),
        "server_pct": f"{100 * D.SERVER['matrixEqual'] / D.SERVER['matrixTotal']:.2f}%",
        "server_deliberate": str(D.SERVER["deliberate"]),
        "lua_equal": fmt_int(D.LUA["equal"]),
        "lua_total": fmt_int(D.LUA["total"]),
        "lua_pct": f"{100 * D.LUA['equal'] / D.LUA['total']:.0f}%",
        "weavon_version": D.WEAVON_VERSION,
        "cases": str(len(D.COMPETITOR_CASES)),
        "weavon_equal": str(comp["weavon_equal"]),
        "carta_equal": str(comp["carta_equal"]),
        "ferrodoc_equal": str(comp["ferrodoc_equal"]),
        "carta_faster": str(comp["carta_faster"]),
        "ferrodoc_faster": str(comp["ferrodoc_faster"]),
        "ferrodoc_ran": str(comp["ferrodoc_ran"]),
        "formats_total": str(caps["inputFormats"]["total"] + caps["outputFormats"]["total"]),
        "weavon_mb": f"{D.BINARY_SIZES[0][1] / 1e6:.2f} MB",
        "corpus_pct": f"{100 * corpus['pass'] / corpus['units']:.0f}%",
        "corpus_total": fmt_int(corpus["units"]),
        "highlight_langs": str(D.HIGHLIGHT_LANGUAGES),
    }


# The cases of the comparison chart on the overview and the comparison page.
SHORT_CASES = ["md-html", "cm-json", "html-json", "json-html", "latex-json", "docx-json"]


def fill(text: str) -> str:
    tokens = facts_tokens()
    blocks = {
        "<!--bars-->": lambda: bars_html(D.WALL_ROWS),
        "<!--compare-->": lambda: compare_chart("compare-chart"),
        "<!--compare-short-->": lambda: compare_chart("compare-chart", SHORT_CASES),
        "<!--svg-efficiency-->": efficiency_plot_svg,
        "<!--svg-coverage-->": binary_coverage_svg,
        "<!--svg-speedup-->": workload_speedup_svg,
        "<!--svg-memory-->": lambda: memory_svg(compact=True),
        "<!--svg-speedup-compact-->": lambda: workload_speedup_svg(compact=True),
        "<!--pipeline-->": pipeline_html,
        "<!--league-->": league_html,
        "<!--rings-->": parity_rings,
        "<!--dropin-->": dropin_html,
        "<!--swap-->": swap_html,
        "<!--race-->": race_html,
        "<!--workflows-->": workflows_html,
        "<!--checked-->": checked_html,
        "<!--feature-matrix-->": feature_matrix_html,
        "<!--panda-speed-fx-->": lambda: panda_fx("speed", "panda--fast", PANDA_SPEED_FX),
        "<!--install-more-->": install_more,
    }
    for marker, make in blocks.items():
        if marker in text:
            text = text.replace(marker, make())

    def replace(match: re.Match[str]) -> str:
        return tokens[match.group(1)]

    text = re.sub(r"\[\[([a-z_]+)\]\]", replace, text)
    text = re.sub(r"<!--panda-([a-z0-9]+)-->", lambda m: panda(m.group(1)), text)
    return re.sub(r"<!--icon-([a-z-]+)-->", lambda m: icons.icon(m.group(1)), text)


# --------------------------------------------------------------------------
# Components


PANDA_CODING_FX = (
    '<svg class="panda-fx" viewBox="0 0 512 512" aria-hidden="true" focusable="false">'
    '<text class="pfx-glyph" x="442" y="192" style="--d:0s">{ }</text>'
    '<text class="pfx-glyph" x="462" y="114" style="--d:1.3s">&lt;/&gt;</text>'
    '<text class="pfx-glyph" x="500" y="218" style="--d:2.6s">#</text>'
    '<g transform="translate(64 78)"><path class="pfx-spark" style="--d:0.8s" d="M0-24C2.4-7 7-2.4 24 0C7 2.4 2.4 7 0 24C-2.4 7-7 2.4-24 0C-7-2.4-2.4-7 0-24Z"/></g>'
    "</svg>"
)

PANDA_SWAP_FX = (
    '<svg class="panda-fx" viewBox="0 0 512 512" aria-hidden="true" focusable="false">'
    '<g transform="translate(68 88)"><path class="pfx-spark" style="--d:0.3s" d="M0-22C2.2-6.5 6.5-2.2 22 0C6.5 2.2 2.2 6.5 0 22C-2.2 6.5-6.5 2.2-22 0C-6.5-2.2-2.2-6.5 0-22Z"/></g>'
    '<g transform="translate(442 114)"><path class="pfx-spark" style="--d:1.5s" d="M0-22C2.2-6.5 6.5-2.2 22 0C6.5 2.2 2.2 6.5 0 22C-2.2 6.5-6.5 2.2-22 0C-6.5-2.2-2.2-6.5 0-22Z"/></g>'
    "</svg>"
)

PANDA_DOCS_FX = (
    '<svg class="panda-fx" viewBox="0 0 512 512" aria-hidden="true" focusable="false">'
    '<circle class="pfx-ring" cx="412" cy="410" r="46"/>'
    '<circle class="pfx-ring" cx="412" cy="410" r="46" style="--d:1.4s"/>'
    '<g transform="translate(76 92)"><path class="pfx-spark" style="--d:0.7s" d="M0-22C2.2-6.5 6.5-2.2 22 0C6.5 2.2 2.2 6.5 0 22C-2.2 6.5-6.5 2.2-22 0C-6.5-2.2-2.2-6.5 0-22Z"/></g>'
    "</svg>"
)

PANDA_SPEED_FX = (
    '<svg class="panda-fx" viewBox="0 0 512 512" aria-hidden="true" focusable="false">'
    '<line class="pfx-streak" x1="-64" y1="186" x2="54" y2="186" style="--d:0s"/>'
    '<line class="pfx-streak" x1="-92" y1="286" x2="36" y2="286" style="--d:0.55s"/>'
    '<line class="pfx-streak" x1="-48" y1="378" x2="66" y2="378" style="--d:1.1s"/>'
    '<g transform="translate(328 54)"><path class="pfx-spark" style="--d:0.4s" d="M0-22C2.2-6.5 6.5-2.2 22 0C6.5 2.2 2.2 6.5 0 22C-2.2 6.5-6.5 2.2-22 0C-6.5-2.2-2.2-6.5 0-22Z"/></g>'
    "</svg>"
)


def panda(name: str, extra: str = "") -> str:
    """Returns a transparent panda scene. CSS shows the light or the dark image for the theme.

    Both images load lazily, so the browser never fetches the image of the other theme.
    """
    images = "".join(
        f'<img class="panda-{tone}" src="./assets/panda-{name}{suffix}.png" alt="" width="512" height="512" loading="lazy" decoding="async">'
        for tone, suffix in (("light", ""), ("dark", "-dark"))
    )
    klass = f"panda-scene panda-{name}" + (f" {extra}" if extra else "")
    return f'<span class="{klass}" aria-hidden="true"><span class="panda-motion">{images}</span></span>'


def panda_fx(name: str, extra: str, fx_svg: str) -> str:
    """Returns a transparent panda scene paired with subtle theme-colored SVG accents."""
    images = "".join(
        f'<img class="panda-{tone}" src="./assets/panda-{name}{suffix}.png" alt="" width="512" height="512" loading="lazy" decoding="async">'
        for tone, suffix in (("light", ""), ("dark", "-dark"))
    )
    klass = f"panda-scene panda-{name}" + (f" {extra}" if extra else "")
    return f'<span class="{klass}" aria-hidden="true"><span class="panda-motion">{images}</span>{fx_svg}</span>'


def peek() -> str:
    """The terminal panda, cut at the top edge of its own window, so it peeks over a card."""
    return f'<span class="peek" aria-hidden="true">{panda("terminal")}</span>'


def swap_html() -> str:
    """The animated drop-in diagram modeled on Wefti: unchanged files, rolling command, checked features."""
    tools = ["52 readers", "77 writers", "Lua 5.4", "Embedded PDF"]
    tool_items = "".join(
        f'<li class="swap-tool" style="--k:{idx}">'
        '<svg class="i" viewBox="0 0 20 20" aria-hidden="true"><path class="draw-path" pathLength="1" d="M5 10.5l3.2 3.2L15 6.5"/></svg>'
        f"<span>{label}</span></li>"
        for idx, label in enumerate(tools)
    )
    return f"""<section class="band swap-band" id="drop-in" aria-labelledby="swap-title">
<div class="container">
<h2 class="band-title" id="swap-title" data-reveal>Drop-in when you already use Pandoc</h2>
<figure class="swap" id="swap-widget" data-animate data-loop data-reveal aria-label="The same Markdown and Lua files run unchanged when pandoc becomes weavon. Readers, writers, Lua 5.4, and embedded PDF keep working.">
<div class="swap-files" aria-hidden="true">
<div class="swap-file">
<div class="swap-file-head"><span>paper.md</span><span class="swap-diff">+0 -0</span></div>
<pre class="swap-code"><b>---</b>
<b>title</b>: Field Notes
<b>bibliography</b>: refs.bib
<b>---</b></pre>
</div>
<div class="swap-file">
<div class="swap-file-head"><span>filter.lua</span><span class="swap-diff">+0 -0</span></div>
<pre class="swap-code"><b>function</b> Header(el)
  <b>return</b> pandoc.Strong(el.content)
<b>end</b></pre>
</div>
</div>
<svg class="swap-link" viewBox="0 0 72 16" style="--d:0s" aria-hidden="true"><line x1="6" y1="8" x2="66" y2="8"/><circle cx="8" cy="8" r="3"/></svg>
<div class="swap-core" aria-hidden="true">
{panda_fx("terminal", "panda--dropin", PANDA_SWAP_FX)}
<div class="swap-cmd"><span class="term-prompt">$ </span><span class="swap-word"><span class="swap-roll"><span class="is-pandoc">pandoc</span><span class="is-weavon">weavon</span></span></span> paper.md --citeproc -o paper.html</div>
</div>
<svg class="swap-link" viewBox="0 0 72 16" style="--d:1.6s" aria-hidden="true"><line x1="6" y1="8" x2="66" y2="8"/><circle cx="8" cy="8" r="3"/></svg>
<ul class="swap-tools" aria-hidden="true">{tool_items}</ul>
</figure>
</div>
</section>"""


def race_html() -> str:
    """Dual-terminal comparison window comparing Pandoc 3.13 and Weavon using quiet Apple M1 receipts."""
    by_slug = {slug: (label, size, cells) for slug, label, size, cells in D.COMPETITOR_CASES}
    modes = [
        ("md-html", "Markdown to HTML", "doc.md -t html -o doc.html"),
        ("latex-json", "LaTeX to JSON", "paper.tex -t json -o paper.json"),
        ("docx-json", "DOCX to JSON", "report.docx -t json -o report.json"),
    ]
    payload = {}
    for slug, label, args in modes:
        _, size, cells = by_slug[slug]
        w_ms, w_rss, _ = cells["weavon"]
        p_ms, p_rss, _ = cells["pandoc"]
        c_ms = cells["carta"][0]
        f_cell = cells["ferrodoc"]
        if f_cell[0] == D.UNSUPPORTED:
            comp_note = f"Carta 0.0.16 takes {c_ms:.1f} ms (output differs), and ferrodoc 1.0.1 has no LaTeX reader."
        else:
            comp_note = f"Carta 0.0.16 takes {c_ms:.1f} ms (output differs) and ferrodoc 1.0.1 takes {f_cell[0]:.1f} ms (output differs)."
        caption = f"{size} {label}, byte-equal to Pandoc 3.13. {comp_note}"
        speedup = p_ms / w_ms
        field = []
        for key, name, version, _ in D.COMPETITOR_TOOLS:
            cell = cells[key]
            if cell[0] == D.UNSUPPORTED:
                field.append({"key": key, "name": f"{name} {version}", "ms": None, "mark": "skip"})
                continue
            mark = "reference" if cell[2] == D.REFERENCE else ("equal" if cell[2] is None else "differs")
            field.append({"key": key, "name": f"{name} {version}", "ms": round(cell[0], 2), "mark": mark})
        for row in field:
            glyph, text = RACE_MARKS[row["mark"]]
            row["markHtml"] = f"{icons.icon(glyph)}<span>{text}</span>"
        payload[slug] = {
            "field": field,
            "label": label,
            "size": size,
            "pandocCmd": f"pandoc {args}",
            "weavonCmd": f"weavon --compat=pandoc-3.13 {args}",
            "pandocMs": round(p_ms, 1),
            "weavonMs": round(w_ms, 1),
            "pandocRss": p_rss,
            "weavonRss": w_rss,
            "speedup": round(speedup, 1),
            "caption": caption,
        }
    first = payload["md-html"]
    ratio = round(first["weavonMs"] / first["pandocMs"], 4)
    buttons = "".join(
        f'<button type="button" aria-pressed="{"true" if idx == 0 else "false"}" data-race-mode="{slug}">{escape(label)}</button>'
        for idx, (slug, label, _) in enumerate(modes)
    )
    data_attr = escape(json.dumps(payload, separators=(",", ":")))
    return f"""<section class="showcase" aria-label="Weavon, Carta, ferrodoc, and Pandoc 3.13 on the same document">
<div class="container">
<figure class="race window" id="race-widget" data-animate data-reveal data-race="{data_attr}" aria-label="Real-time wall-time comparison of Weavon 0.1.0, Carta 0.0.16, ferrodoc 1.0.1, and Pandoc 3.13 on the same document.">
<div class="window-bar">
<span class="window-dots" aria-hidden="true"><i></i><i></i><i></i></span>
<div class="seg" role="group" aria-label="Comparison modes" id="race-modes">{buttons}</div>
<button type="button" class="icon-btn" id="race-replay" aria-label="Replay comparison">{icons.icon("replay", "icon")}</button>
</div>
<div class="race-lanes">
<div class="race-lane">
<div class="race-lane-head">pandoc {D.PANDOC_VERSION}</div>
<div class="race-lane-cmd" id="race-cmd-pandoc"><span class="term-prompt">$ </span>{escape(first["pandocCmd"])}</div>
<ol class="race-lines" id="race-lines-pandoc">
<li style="--line-idx:0"># {escape(first["size"])} input, quiet Apple M1</li>
<li style="--line-idx:1"># Peak RSS {first["pandocRss"]:.1f} MiB</li>
<li style="--line-idx:2"># Reference output written</li>
</ol>
<div class="race-bar-wrap" id="race-bar-pandoc">
<div class="bar-track"><div class="bar-fill is-pandoc" style="--v:1"></div></div>
<div class="race-bar-meta"><span class="dim">pandoc {D.PANDOC_VERSION}</span><span class="dim" data-race-ms="pandoc">{first["pandocMs"]:,.1f} ms</span></div>
</div>
</div>
<div class="race-lane is-weavon">
<div class="race-lane-head">weavon {D.WEAVON_VERSION}</div>
<div class="race-lane-cmd" id="race-cmd-weavon"><span class="term-prompt">$ </span>{escape(first["weavonCmd"])}</div>
<ol class="race-lines" id="race-lines-weavon">
<li style="--line-idx:0"># {escape(first["size"])} input, quiet Apple M1</li>
<li style="--line-idx:1"># Peak RSS {first["weavonRss"]:.1f} MiB</li>
<li style="--line-idx:2"># Byte-equal output written<span class="race-cursor" aria-hidden="true"></span></li>
</ol>
<div class="race-bar-wrap" id="race-bar-weavon">
<div class="bar-track"><div class="bar-fill is-weavon" style="--v:{ratio:.4f}"></div></div>
<div class="race-bar-meta"><span class="muted">weavon</span><span class="st-pass" data-race-ms="weavon">{first["weavonMs"]:,.1f} ms ({first["speedup"]:.1f}x faster)</span></div>
</div>
</div>
</div>
{race_field(payload["md-html"]["field"])}
<p class="race-foot" id="race-caption">{escape(first["caption"])}</p>
</figure>
</div>
</section>"""


RACE_MARKS = {"equal": ("equal-ok", "Exact"), "differs": ("differs", "Differs"), "reference": ("equal", "Reference"), "skip": ("skip", "Not run")}


def race_field(field: list[dict]) -> str:
    """The four tools on one clock. `index.js` replays the bars in real time, so a 2.3 s Pandoc run takes 2.3 s."""
    longest = max(row["ms"] for row in field if row["ms"] is not None)
    rows = []
    for row in field:
        glyph, text = RACE_MARKS[row["mark"]]
        value = "None" if row["ms"] is None else fmt_ms(row["ms"])
        share = 0 if row["ms"] is None else max(row["ms"] / longest, 0.004)
        rows.append(
            f'<li class="race-row race-row-{row["key"]}" style="--v:{share:.4f}">'
            f'<span class="race-row-name">{escape(row["name"])}</span>'
            f'<span class="race-row-track"><span class="race-row-fill"></span></span>'
            f'<span class="race-row-ms">{value}</span>'
            f'<span class="race-row-mark is-{row["mark"]}">{icons.icon(glyph)}<span>{text}</span></span></li>'
        )
    return (
        '<div class="race-field" id="race-field">'
        f'<div class="race-field-head">{icons.icon("gauge")}<span>Same clock, real time</span><span class="race-clock" id="race-clock">{fmt_ms(longest)}</span></div>'
        f'<ol class="race-rows" id="race-rows">{"".join(rows)}</ol></div>'
    )


def pipeline_html() -> str:
    """The animated architecture diagram: readers flow into one core, and the core fans out to writers and workflows.

    The nodes are HTML, so the labels stay sharp at each width. `index.js`
    draws the wires between the nodes as SVG and animates packets along them.
    Without JavaScript, the three columns still read from left to right.
    """
    caps = capabilities_summary()
    readers, writers = caps["inputFormats"]["total"], caps["outputFormats"]["total"]
    inputs = [
        ("markdown", "Markdown"), ("latex", "LaTeX"), ("docx", "Word DOCX"), ("html", "HTML"),
        ("epub", "EPUB"), ("jupyter", "Jupyter"), ("org", "Org"), ("rst", "reStructuredText"), ("typst", "Typst"),
    ]
    inputs.append(("more", f"{readers - len(inputs)} more readers"))
    outputs = [("html", "HTML"), ("docx", "Word DOCX"), ("latex", "LaTeX"), ("epub", "EPUB"), ("slides", "PowerPoint")]
    outputs.append(("more", f"{writers - len(outputs)} more writers"))
    workflows = [
        ("pdf", "Embedded PDF 1.7", "./embedded-pdf.html"),
        ("diff", "Semantic diff", "./docx-diff-tracked-changes.html"),
        ("chunk", "RAG chunks", "./llm-rag-pipeline.html"),
        ("build", "Parallel build", "./better-pandoc.html#workflows"),
        ("lint", "SARIF lint", "./better-pandoc.html#quality"),
        ("diagram", "SVG diagrams", "./better-pandoc.html#quality"),
        ("server", "HTTP server", "./pandoc-server-rust.html"),
        ("plug", "Python, Node, WASM, C", "./pandoc-python-node-bindings.html"),
    ]
    modules = [
        ("filter", "Lua 5.4 and LPeg filters"),
        ("quote", "CSL 1.0.2 citations"),
        ("brush", f"{D.HIGHLIGHT_LANGUAGES} highlight languages"),
        ("lock", "Safe Rust, input limits"),
    ]

    def node(glyph: str, label: str, side: str, index: int, href: str | None = None) -> str:
        body = f'{icons.icon(glyph)}<span>{escape(label)}</span>'
        inner = f'<a class="pipe-node" href="{href}">{body}</a>' if href else f'<span class="pipe-node">{body}</span>'
        return f'<li data-pipe-{side}="{index}" style="--k:{index}">{inner}</li>'

    in_html = "".join(node(g, label, "in", i) for i, (g, label) in enumerate(inputs))
    out_html = "".join(node(g, label, "out", i) for i, (g, label) in enumerate(outputs))
    wf_html = "".join(node(g, label, "out", i + len(outputs), href) for i, (g, label, href) in enumerate(workflows))
    mod_html = "".join(f'<li style="--k:{i}">{icons.icon(g)}<span>{escape(label)}</span></li>' for i, (g, label) in enumerate(modules))
    size = f"{D.BINARY_SIZES[0][1] / 1e6:.2f} MB"
    return f"""<section class="band" id="pipeline" aria-labelledby="pipeline-title">
<div class="container">
<h2 class="band-title" id="pipeline-title" data-reveal>One Rust core, {readers + writers} formats</h2>
<figure class="pipe" id="pipeline-widget" data-pipe data-loop data-reveal aria-label="{readers} readers feed one Weavon document tree. It feeds {writers} writers and 8 native workflows.">
<svg class="pipe-wires" aria-hidden="true" focusable="false"></svg>
<div class="pipe-col pipe-in">
<h3 class="pipe-head">{icons.icon("layers")}<span>{readers} readers</span></h3>
<ul class="pipe-list">{in_html}</ul>
</div>
<div class="pipe-core" data-pipe-core>
<div class="pipe-core-head"><span class="pipe-core-mark">{INLINE_MARK}</span><span class="pipe-core-name">Weavon core</span><span class="pipe-core-size">{size}</span></div>
<div class="pipe-tree">{icons.icon("tree")}<span>One document tree, the Pandoc AST</span></div>
<ul class="pipe-mods">{mod_html}</ul>
</div>
<div class="pipe-col pipe-out">
<h3 class="pipe-head">{icons.icon("layers")}<span>{writers} writers</span></h3>
<ul class="pipe-list">{out_html}</ul>
<h3 class="pipe-head pipe-head-native">{icons.icon("sparkle")}<span>Native workflows</span></h3>
<ul class="pipe-list pipe-list-native">{wf_html}</ul>
</div>
</figure>
</div>
</section>"""


def _wf_pdf() -> str:
    lines = "".join(f'<span class="pv-line" style="--w:{w}%;--k:{k}"></span>' for k, w in enumerate((96, 88, 93, 61)))
    lines2 = "".join(f'<span class="pv-line" style="--w:{w}%;--k:{k + 7}"></span>' for k, w in enumerate((90, 72)))
    cells = "".join(
        f'<span class="pv-cell{" is-head" if r == 0 else ""}" style="--k:{4 + r}">{c}</span>'
        for r, row in enumerate((("Region", "Q3", "Q4"), ("North", "410", "452"), ("South", "388", "437")))
        for c in row
    )
    marks = "".join(
        f'<li class="{klass}" style="--k:{k}">{icons.icon("chevron")}<span>{label}</span></li>'
        for k, (klass, label) in enumerate((("is-on", "1 Summary"), ("", "2 Method"), ("is-sub", "2.1 Data"), ("", "3 Results")))
    )
    return f"""<div class="pv" aria-hidden="true">
<div class="pv-bar">{icons.icon("pdf")}<span>report.pdf</span><span class="pv-bar-meta">PDF 1.7</span></div>
<div class="pv-body">
<ol class="pv-marks">{marks}</ol>
<div class="pv-page">
<span class="pv-title">Quarterly report</span>
{lines}
<span class="pv-h2">1 Summary</span>
<span class="pv-table">{cells}</span>
{lines2}
<span class="pv-foot">1</span>
</div>
</div>
</div>"""


def _wf_diff() -> str:
    return f"""<div class="rl" aria-hidden="true">
<div class="rl-page">
<span class="rl-title">Service agreement</span>
<span class="rl-para is-changed" style="--k:0">Payment is due within <del>30 days</del> <ins>45 days</ins> of the invoice date.</span>
<span class="rl-para is-changed" style="--k:1">Either party may end this agreement with <ins>written</ins> notice.</span>
<span class="rl-para is-changed" style="--k:2">The supplier keeps <del>all</del> rights to its own tools.</span>
</div>
<div class="rl-notes">
<span class="rl-note is-ins" style="--k:0"><span class="rl-who"><span class="rl-face">L</span>Legal</span><span>Inserted 45 days</span></span>
<span class="rl-note is-del" style="--k:1"><span class="rl-who"><span class="rl-face">L</span>Legal</span><span>Deleted 30 days</span></span>
<span class="rl-note is-ins" style="--k:2"><span class="rl-who"><span class="rl-face">L</span>Legal</span><span>Inserted written</span></span>
<span class="rl-note is-del" style="--k:3"><span class="rl-who"><span class="rl-face">L</span>Legal</span><span>Deleted all</span></span>
</div>
</div>"""


def _wf_chunks() -> str:
    cards = [
        (["Handbook", "Leave", "Parental leave"], 391, 4, 9),
        (["Handbook", "Leave", "Sick leave"], 276, 9, 13),
        (["Handbook", "Travel"], 488, 13, 21),
    ]
    items = []
    for k, (path, tokens, start, end) in enumerate(cards):
        crumbs = icons.icon("chevron").join(f"<span>{escape(part)}</span>" for part in path)
        items.append(
            f'<li class="ck-card" style="--k:{k};--v:{tokens / 512:.3f}">'
            f'<span class="ck-path">{crumbs}</span>'
            f'<span class="ck-meter"><span></span></span>'
            f'<span class="ck-stats"><span>{tokens} tokens</span><span>Blocks {start} to {end}</span></span></li>'
        )
    record = (
        '{\n  "index": 0,\n  "heading_path": ["Handbook", "Leave", "Parental leave"],\n'
        '  "markdown": "## Parental leave\\n\\nEach parent gets ...",\n'
        '  "token_estimate": 391,\n  "char_count": 1630,\n  "block_start": 4,\n  "block_end": 9,\n'
        '  "metadata": {"title": "Handbook"}\n}'
    )
    return (
        '<div class="ck" aria-hidden="true">'
        f'<ol class="ck-cards">{"".join(items)}</ol>'
        '<div class="ck-json-wrap"><span class="ck-json-head">Chunk 0 record, markdown excerpt</span>'
        f'<pre class="ck-json"><code>{escape(record, quote=False)}</code></pre></div>'
        "</div>"
    )


def _wf_build() -> str:
    files = ["intro.md", "install.md", "api.rst", "guide.tex", "faq.md", "notes.ipynb", "spec.docx", "changes.org"]
    lanes = "".join(
        f'<li style="--k:{k};--t:{dur:.2f}s"><span class="bd-id">job {k + 1}</span>'
        f'<span class="bd-track"><span class="bd-fill"></span></span><span class="bd-file">{name}</span></li>'
        for k, (name, dur) in enumerate(zip(files, (1.1, 1.6, 0.9, 1.9, 0.8, 1.4, 1.7, 1.2)))
    )
    rows = [(program, jobs, wall) for mode, jobs, program, _, wall, *_ in D.CORPUS_ROWS]
    rows.sort(key=lambda row: row[2])
    longest = max(row[2] for row in rows)
    bars = "".join(
        f'<li class="bd-run{" is-weavon" if program == "Weavon" else ""}" style="--k:{k};--v:{max(wall / longest, 0.02):.4f}">'
        f'<span class="bd-run-name">{program}, {jobs} {"job" if jobs == 1 else "jobs"}</span>'
        f'<span class="bd-run-track"><span></span></span><span class="bd-run-val">{wall:.2f} s</span></li>'
        for k, (program, jobs, wall) in enumerate(rows)
    )
    total = int(D.CORPUS_ROWS[0][7].split("/")[1])
    return f"""<div class="bd">
<ol class="bd-lanes" aria-hidden="true">{lanes}</ol>
<figure class="bd-runs" aria-label="{total} corpus conversions on Apple M1, wall time.">
<span class="bd-runs-head">{icons.icon("gauge")}<span>{total} corpus conversions, wall time</span></span>
<ol>{bars}</ol>
</figure>
</div>"""


def _wf_lint() -> str:
    src = [
        ("# Install guide", ""),
        ("", ""),
        ("### Requirements", "W001"),
        ("", ""),
        ("![](setup.png)", "W002"),
        ("", ""),
        ("Read [](https://weavon.github.io) first.", "W003"),
    ]
    lines = "".join(
        f'<li class="{"has-issue" if code else "lt-plain"}"><span class="ln" aria-hidden="true">{n}</span><code>{escape(text, quote=False) or " "}</code></li>'
        for n, (text, code) in enumerate(src, start=1)
    )
    diags = [
        ("W001", "3:5", 'heading level skips from H1 to H3: "Requirements"'),
        ("W002", "5:5", "the image setup.png has no alternative text"),
        ("W003", "7:7", "the link to https://weavon.github.io has no text"),
    ]
    diag_html = "".join(
        f'<li style="--k:{k}">{icons.icon("differs")}<code class="lt-code">{code}</code><samp>{escape(msg, quote=False)}</samp><code class="lt-loc">{loc}</code></li>'
        for k, (code, loc, msg) in enumerate(diags)
    )
    return f"""<div class="lt" role="region" aria-label="Example lint diagnostics for guide.md">
<div class="lt-head">{icons.icon("markdown")}<span>guide.md</span><span class="lt-sarif">SARIF 2.1.0</span></div>
<ol class="lt-src">{lines}</ol>
<ol class="lt-diags">{diag_html}</ol>
</div>"""


def _wf_diagrams() -> str:
    source = "```mermaid\nflowchart LR\n  A[Markdown] --> B[Weavon]\n  B --> C[HTML]\n  B --> D[PDF]\n```"
    boxes = [(14, 72, "Markdown", ""), (128, 72, "Weavon", " is-core"), (242, 26, "HTML", ""), (242, 118, "PDF", "")]
    box_svg = "".join(
        f'<g class="dg-box{extra}" style="--k:{k}"><rect x="{x}" y="{y}" width="84" height="36" rx="8"/>'
        f'<text x="{x + 42}" y="{y + 23}" text-anchor="middle">{label}</text></g>'
        for k, (x, y, label, extra) in enumerate(boxes)
    )
    edges = [
        "M100 90H125",
        "M214 82C228 82 224 44 239 44",
        "M214 98C228 98 224 136 239 136",
    ]
    tips = [(126, 90), (240, 44), (240, 136)]
    edge_svg = "".join(
        f'<path class="dg-edge" style="--k:{k}" pathLength="1" d="{d}"/>'
        f'<path class="dg-tip" style="--k:{k}" d="M{x - 7} {y - 4}L{x} {y}L{x - 7} {y + 4}"/>'
        for k, (d, (x, y)) in enumerate(zip(edges, tips))
    )
    return f"""<div class="dg" aria-hidden="true">
<pre class="dg-src"><code>{escape(source, quote=False)}</code></pre>
<svg class="dg-out" viewBox="0 0 340 180" focusable="false">{edge_svg}{box_svg}</svg>
</div>"""


WORKFLOWS = [
    ("pdf", "PDF without TeX", "pdf", "weavon report.md --pdf-engine=embedded -o report.pdf",
     ["No TeX Live", "Bookmarks and links", "PDF/UA tags", "Deterministic with SOURCE_DATE_EPOCH"],
     "Embedded PDF guide", "./embedded-pdf.html", _wf_pdf),
    ("diff", "Word diff", "diff", 'weavon diff contract-v1.docx contract-v2.docx --author "Legal" -o redline.docx',
     ["Native tracked changes", "Paragraphs, tables, lists", "DOCX, PDF, HTML, JSON"],
     "Word DOCX diff guide", "./docx-diff-tracked-changes.html", _wf_diff),
    ("chunk", "RAG chunks", "chunk", "weavon chunk handbook.docx --max-tokens 512 -o chunks.jsonl",
     ["Split at headings", "Heading path on each chunk", "JSON Lines output"],
     "LLM and RAG guide", "./llm-rag-pipeline.html", _wf_chunks),
    ("build", "Parallel build", "build", "weavon build docs/ --output-dir dist -j 8",
     ["Whole folders in parallel", "Shared bibliography cache", "Watch mode rebuilds"],
     "Native workflows guide", "./better-pandoc.html#workflows", _wf_build),
    ("lint", "Lint and format", "lint", "weavon lint docs/*.md --diagnostics=sarif > lint.sarif",
     ["10 accessibility and DocOps rules", "SARIF 2.1.0 for code scanning", "Safe Markdown formatter"],
     "Quality checks guide", "./better-pandoc.html#quality", _wf_lint),
    ("diagrams", "Diagrams", "diagram", "weavon spec.md -f markdown+x_diagrams -o spec.html",
     ["Mermaid, Graphviz DOT, D2", "Inline SVG output", "No browser or Node"],
     "Authoring tools guide", "./better-pandoc.html#quality", _wf_diagrams),
]


def tokens(cmd: str) -> str:
    """Wraps each word of a command, so a narrow screen breaks the line only at spaces."""
    return " ".join(f'<span class="tok">{escape(word, quote=False)}</span>' for word in cmd.split(" "))


def workflows_html() -> str:
    """The native workflows. Each tab pairs a copyable command with a rendered preview of its result."""
    buttons, panels = [], []
    for idx, (key, label, glyph, cmd, facts, link_label, href, visual) in enumerate(WORKFLOWS):
        selected = "true" if idx == 0 else "false"
        buttons.append(
            f'<button type="button" role="tab" id="wf-tab-{key}" aria-controls="wf-panel-{key}" aria-selected="{selected}">'
            f"{icons.icon(glyph)}<span>{escape(label)}</span></button>"
        )
        fact_html = "".join(f'<li style="--k:{n}">{icons.icon("check")}<span>{escape(fact)}</span></li>' for n, fact in enumerate(facts))
        panels.append(
            f'<div role="tabpanel" class="wf-panel" id="wf-panel-{key}" aria-labelledby="wf-tab-{key}">'
            f'<p class="panel-label">{escape(label)}</p>'
            '<div class="wf-copy">'
            f'<div class="command wf-cmd"><pre class="term-panel"><span class="term-prompt" aria-hidden="true">$ </span><code>{tokens(cmd)}</code></pre>'
            f'<button type="button" class="copy-button copy-btn" data-copy aria-label="Copy the {escape(label)} command">{ICON_COPY}{ICON_CHECK}<span class="visually-hidden copy-label">Copy</span></button></div>'
            f'<ul class="wf-facts">{fact_html}</ul>'
            f'<a class="text-link" href="{href}"><span>{escape(link_label)}</span>{icons.icon("arrow", "icon")}</a>'
            "</div>"
            f'<div class="wf-visual wf-visual-{key}">{visual()}</div>'
            "</div>"
        )
    return f"""<section class="band" id="workflows" aria-labelledby="workflows-title">
<div class="container">
<div class="weaver-head" data-reveal>
<h2 class="band-title" id="workflows-title">More than a converter</h2>
{panda("diff", "panda--inspect")}
</div>
<div class="window wf-window" id="workflows-widget" data-reveal>
<div class="window-bar">
<span class="window-dots" aria-hidden="true"><i></i><i></i><i></i></span>
<div class="seg tab-list" role="tablist" aria-label="Native workflows">{"".join(buttons)}</div>
</div>
<div class="wf-body">{"".join(panels)}</div>
</div>
</div>
</section>"""


def memory_svg(compact: bool = False) -> str:
    """Paired bars of peak memory, Weavon against Pandoc 3.13, on each measured workload."""
    rows = [(name, weavon, pandoc) for name, _, _, weavon, pandoc in D.WALL_ROWS[1:]]
    width = 520 if compact else 760
    x0, x1, scale = (232.0, 412.0, 560.0) if compact else (236.0, 640.0, 560.0)
    legend_gap = 170 if compact else 180
    legend_x = 24.0 if compact else x0
    row_h, top = 40.0, 22.0
    height = int(top + len(rows) * row_h + 40)
    out = []
    for idx, (name, weavon, pandoc) in enumerate(rows):
        cy = top + idx * row_h + row_h / 2
        wp = (pandoc / scale) * (x1 - x0)
        ww = max((weavon / scale) * (x1 - x0), 2)
        out.append(
            f'<g class="svg-bar-row" style="--i:{idx}" tabindex="0">'
            f"<title>{escape(name)}. Weavon {weavon:g} MiB, Pandoc {pandoc:g} MiB, {pandoc / weavon:.1f} times less memory.</title>"
            f'<text x="{x0 - 12:.0f}" y="{cy + 4:.1f}" text-anchor="end" font-size="12.5" class="svg-bar-name">{escape(name)}</text>'
            f'<rect x="{x0:.0f}" y="{cy - 10:.1f}" width="{wp:.1f}" height="8" rx="4" class="svg-bar-pandoc"/>'
            f'<text x="{x0 + wp + 8:.1f}" y="{cy - 3:.1f}" font-size="11" class="svg-tick">{pandoc:g}</text>'
            f'<rect x="{x0:.0f}" y="{cy + 2:.1f}" width="{ww:.1f}" height="8" rx="4" class="svg-bar-fill"/>'
            f'<text x="{x0 + ww + 8:.1f}" y="{cy + 9:.1f}" font-size="11" class="svg-bar-val">{weavon:g}</text>'
            f'<text x="{width - 4}" y="{cy + 5:.1f}" text-anchor="end" font-size="13" class="svg-factor">{pandoc / weavon:.1f}x less</text>'
            "</g>"
        )
    legend_y = height - 12
    return (
        '<figure class="svg-card" data-reveal>'
        '<div class="svg-scroll">'
        f'<svg class="bench-svg" viewBox="0 0 {width} {height}" role="img" aria-labelledby="svg-mem-title svg-mem-desc">'
        '<title id="svg-mem-title">Peak memory of Weavon and Pandoc 3.13 on each workload</title>'
        '<desc id="svg-mem-desc">Paired bars of peak RSS in MiB on 1 MB inputs. Weavon uses 4.2 to 17.5 times less memory than Pandoc 3.13.</desc>'
        f'<line x1="{x0:.0f}" y1="{top - 6:.0f}" x2="{x0:.0f}" y2="{top + len(rows) * row_h:.0f}" class="svg-axis"/>'
        f'{"".join(out)}'
        f'<rect x="{legend_x:.0f}" y="{legend_y - 8}" width="14" height="8" rx="4" class="svg-bar-fill"/><text x="{legend_x + 20:.0f}" y="{legend_y}" font-size="12" class="svg-axis-title">Weavon peak RSS, MiB</text>'
        f'<rect x="{legend_x + legend_gap:.0f}" y="{legend_y - 8}" width="14" height="8" rx="4" class="svg-bar-pandoc"/><text x="{legend_x + legend_gap + 20:.0f}" y="{legend_y}" font-size="12" class="svg-axis-title">Pandoc 3.13 peak RSS, MiB</text>'
        "</svg></div>"
        "<figcaption>Peak RSS on 1 MB inputs (106 KB DOCX), Apple M1.</figcaption>"
        "</figure>"
    )


def league_html() -> str:
    """Binary size against format coverage and parity, beside time against memory."""
    return f"""<section class="band" id="league" aria-labelledby="league-title">
<div class="container">
<div class="weaver-head" data-reveal>
<h2 class="band-title" id="league-title">Everything in one small binary</h2>
{panda("terminal", "panda--watch")}
</div>
<div class="league-chart">
{binary_coverage_svg()}
</div>
</div>
</section>"""


def gauge(share: float, label: str) -> str:
    """A radial gauge that draws its arc when it scrolls into view."""
    return (
        f'<div class="gauge" style="--p:{share:.4f}" aria-hidden="true">'
        '<svg viewBox="0 0 120 120" focusable="false"><circle class="gauge-track" cx="60" cy="60" r="52" pathLength="100"/>'
        '<circle class="gauge-value" cx="60" cy="60" r="52" pathLength="100"/></svg>'
        f'<span class="gauge-label">{label}</span></div>'
    )


def checked_html() -> str:
    """Wefti-style verification snapshot driven by live repository receipts."""
    caps = capabilities_summary()
    corpus = load_json("spec/corpus.json")["totals"]
    suite = load_json("spec/pandoc-testsuite.json")["totals"]
    c_pass, c_total = D.CONFORMANCE["passing"], D.CONFORMANCE["total"]
    c_pct = f"{100 * c_pass / c_total:.2f}%"
    in_p, in_t = caps["inputFormats"]["passing"], caps["inputFormats"]["total"]
    out_p, out_t = caps["outputFormats"]["passing"], caps["outputFormats"]["total"]
    hl = D.HIGHLIGHT_LANGUAGES
    formats_total = in_t + out_t
    weavon_mb = f"{D.BINARY_SIZES[0][1] / 1e6:.2f} MB"
    strips = [
        ("Input formats", f"{in_p} of {in_t} pass", in_p / in_t, "2 partial, 0 fail"),
        ("Output formats", f"{out_p} of {out_t} pass", out_p / out_t, "1 partial, PDF uncompared, 0 fail"),
        ("Highlight languages", f"{hl} of {hl} pass", 1.0, "0 replay diffs"),
    ]
    strip_html = "".join(
        f'<figure class="os-strip" aria-label="{name}, {label}, {detail}.">'
        f'<div class="os-head"><span class="os-name">{name}<span class="os-arch">{detail}</span></span>'
        f'<span class="os-val"><span>{label}</span><span class="st st-pass">{icons.icon("check", "icon")}</span></span></div>'
        f'<div class="bar-track" aria-hidden="true"><div class="bar-fill is-pass" style="--v:{ratio:.4f}"></div></div></figure>'
        for name, label, ratio, detail in strips
    )
    tiles = [
        (f'{fmt_int(corpus["pass"])}<span class="tile-total"> / {fmt_int(corpus["units"])}</span>', "Real documents", "230 files, 3 targets"),
        (f'{fmt_int(D.LUA["equal"])}<span class="tile-total"> / {fmt_int(D.LUA["total"])}</span>', "Lua 5.4 APIs", "plus LPeg 1.1.0"),
        (f'{fmt_int(D.SERVER["matrixEqual"])}<span class="tile-total"> / {fmt_int(D.SERVER["matrixTotal"])}</span>', "Server matrix", "15 deliberate"),
        (f'{fmt_int(suite["pass"])}<span class="tile-total"> / {fmt_int(suite["run"])}</span>', "Pandoc test suite", "3 GPL completions"),
    ]
    tile_html = "".join(
        f'<figure class="tile">'
        f'<div class="tile-num">{num}</div>'
        f'<figcaption class="tile-label">{label}</figcaption>'
        f'<div class="tile-foot"><span class="st st-pass">{icons.icon("check", "icon")}<span>{foot}</span></span></div>'
        "</figure>"
        for num, label, foot in tiles
    )
    return f"""<section class="band" id="checked" aria-labelledby="checked-title">
<div class="container">
<div class="weaver-head" data-reveal>
<h2 class="band-title" id="checked-title">Checked against Pandoc {D.PANDOC_VERSION}</h2>
{panda_fx("docs", "panda--verified", PANDA_DOCS_FX)}
</div>
<div class="card verify" data-animate data-reveal>
<div class="verify-os">
<div class="verify-top">{gauge(c_pass / c_total, c_pct)}<div class="big-stat"><div class="big-num">{fmt_int(c_pass)} / {fmt_int(c_total)}</div><div class="big-cap">Conformance units equal, {c_pct}</div></div></div>
<div class="os-strips">{strip_html}</div>
</div>
<div class="tiles">{tile_html}</div>
</div>
<div class="stat-row" data-reveal>
<figure class="big-stat">{icons.icon("layers")}<div class="big-num">{formats_total}</div><figcaption class="big-cap">Input and output formats</figcaption></figure>
<figure class="big-stat">{icons.icon("size")}<div class="big-num">{weavon_mb}</div><figcaption class="big-cap">Stripped ARM64 binary</figcaption></figure>
<figure class="big-stat">{icons.icon("shield")}<div class="big-num">0</div><figcaption class="big-cap">Regressions</figcaption></figure>
</div>
<div class="band-cta" data-reveal>
<a class="btn btn-soft" href="./dashboard.html"><span>Full compatibility report</span>{icons.icon("arrow", "icon")}</a>
</div>
</div>
</section>"""


def feature_matrix_html() -> str:
    """Wefti-style filterable comparison table plus native subcommands and ecosystem cards."""
    check = f'<span class="st-pass">{icons.icon("check", "icon")}<span class="visually-hidden">yes</span></span>'
    gap = f'<span class="dim">{icons.icon("minus", "icon")}<span class="visually-hidden">not available</span></span>'
    rows = [
        ("same", True, "52 input and 77 output formats", check, check),
        ("same", True, "Lua 5.4 filters, LPeg, and custom writers", check, check),
        ("same", False, "Citations with <code>--citeproc</code> and CSL 1.0.2", check, check),
        ("same", False, "All 194 built-in syntax highlighting languages", check, check),
        ("same", False, "HTTP and CGI server (<code>pandoc-server</code>)", check, check),
        ("weavon-only", True, "Embedded PDF 1.7 engine with no TeX", "<code>--pdf-engine=embedded</code>", gap),
        ("weavon-only", True, "Semantic diff with Word tracked changes", "<code>weavon diff</code>", gap),
        ("weavon-only", True, "JSON Lines chunks for RAG pipelines", "<code>weavon chunk</code>", gap),
        ("weavon-only", True, "Parallel project builds and watch mode", "<code>weavon build</code>, <code>watch</code>", gap),
        ("weavon-only", False, "Linter with SARIF 2.1.0 and safe Markdown formatter", "<code>lint</code>, <code>fmt</code>", gap),
        ("weavon-only", False, "Mermaid, Graphviz DOT, and D2 diagrams as SVG", "<code>+x_diagrams</code>", gap),
        ("weavon-only", True, "WebAssembly, C ABI, Python, and Node.js bindings", "1.86 MiB gzipped core WASM", gap),
        ("different", False, "Single release binary size (ARM64)", "9.38 MB stripped", '<span class="muted">195.4 MB</span>'),
        ("different", False, "Written in", "Rust", '<span class="muted">Haskell</span>'),
    ]
    tr_html = "".join(
        f'<tr data-group="{group}"{" data-hl" if hl else ""}>'
        f'<th scope="row">{feat}</th><td class="cmp-cell">{weav}</td><td class="cmp-cell">{pand}</td></tr>'
        for group, hl, feat, weav, pand in rows
    )
    subcommands = [
        ("weavon convert", "./pandoc-replacement.html"),
        ("weavon diff", "./docx-diff-tracked-changes.html"),
        ("weavon chunk", "./llm-rag-pipeline.html"),
        ("weavon build", "./better-pandoc.html#workflows"),
        ("weavon watch", "./better-pandoc.html#workflows"),
        ("weavon lint", "./better-pandoc.html#quality"),
        ("weavon fmt", "./better-pandoc.html#quality"),
        ("weavon server", "./pandoc-server-rust.html"),
        ("weavon lua", "./pandoc-lua-filters-rust.html"),
        ("weavon doctor", "./install.html"),
    ]
    ecosystems = [
        ("terminal", "Command line", "./install.html"),
        ("rust", "Rust crate", "./install.html"),
        ("python", "Python", "./pandoc-python-node-bindings.html"),
        ("node", "Node.js 22", "./pandoc-python-node-bindings.html"),
        ("wasm", "Browser WebAssembly", "./pandoc-wasm-browser.html"),
        ("plug", "C ABI", "./install.html"),
        ("container", "Docker", "./install.html#docker"),
        ("actions", "GitHub Actions", "./install.html#github-action"),
        ("server", "HTTP server", "./pandoc-server-rust.html"),
        ("editor", "VS Code and Neovim", "./install.html#vscode"),
    ]
    sub_links = "".join(f'<li><a href="{href}">{icons.icon("terminal")}<code>{label}</code></a></li>' for label, href in subcommands)
    eco_links = "".join(f'<li><a href="{href}">{icons.icon(glyph)}<span>{label}</span></a></li>' for glyph, label, href in ecosystems)
    return f"""<section class="band" id="compare" aria-labelledby="compare-title">
<div class="container">
<div class="band-head-row" data-reveal>
<div class="weaver-inline">
<h2 class="band-title" id="compare-title">Same commands, more tools</h2>
{panda("diff", "panda--inline")}
</div>
<div class="seg" role="group" aria-label="Filter comparison rows" id="cmp-filter">
<button type="button" aria-pressed="true" data-cmp-group="highlights">Highlights</button>
<button type="button" aria-pressed="false" data-cmp-group="all">All</button>
<button type="button" aria-pressed="false" data-cmp-group="weavon-only">Weavon only</button>
<button type="button" aria-pressed="false" data-cmp-group="same">Same as Pandoc</button>
</div>
</div>
<div class="card table-card" id="cmp-panel" data-filter="highlights" data-reveal>
<table class="cmp-table">
<thead><tr><th scope="col">Feature</th><th scope="col" class="cmp-col">Weavon</th><th scope="col" class="cmp-col">Pandoc {D.PANDOC_VERSION}</th></tr></thead>
<tbody>{tr_html}</tbody>
</table>
</div>
<div class="gl-grid" data-reveal>
<div class="card gl-card">
<h3 class="card-title">Native subcommands</h3>
<ul class="gl-list" aria-label="Native subcommands">{sub_links}</ul>
</div>
<div class="card gl-card">
<h3 class="card-title">Runs where you work</h3>
<ul class="gl-list" aria-label="Runs where you work">{eco_links}</ul>
</div>
</div>
</div>
</section>"""


def compare_value(metric: str, cell: tuple) -> float:
    return cell[0] if metric == "speed" else cell[1]


def compare_axis(scale: float, unit: str) -> str:
    """Returns subtle numeric scale ticks aligned with the horizontal bar track."""
    ticks = []
    for fraction in (0, 0.25, 0.5, 0.75, 1.0):
        val = scale * fraction
        if unit == "ms":
            label = "0" if fraction == 0 else (f"{val:,.0f} ms" if val >= 100 else f"{val:.1f} ms")
        elif unit == "MiB":
            label = "0" if fraction == 0 else f"{val:.0f} MiB"
        elif unit == "MB":
            label = "0" if fraction == 0 else f"{val:.0f} MB"
        else:
            label = "0" if fraction == 0 else f"{val:.0f}"
        ticks.append(f"<span>{label}</span>")
    return f'<div class="cbar-axis" aria-hidden="true">{"".join(ticks)}</div>'


def compare_bar(key: str, name: str, value: float, scale: float, text: str, mark: str, note: str) -> str:
    kinds = {"equal": ("equal-ok", "Exact"), "differs": ("differs", "Differs"), "reference": ("equal", "Reference"), "skip": ("skip", "Not run")}
    mark_html = ""
    if mark in kinds:
        glyph, label = kinds[mark]
        mark_html = f'<span class="cbar-mark is-{mark}">{icons.icon(glyph)}<span>{label}</span></span>'
    return (
        f'<li class="cbar cbar-{key}" style="--v:{max(value / scale, 0.012):.4f}" tabindex="0">'
        f'<span class="cbar-name">{escape(name)}</span>'
        f'<span class="cbar-track"><span class="cbar-fill"></span></span>'
        f'<span class="cbar-value">{text}</span>{mark_html}'
        f'<span class="cbar-note" role="tooltip">{escape(note)}</span></li>'
    )


def compare_group(metric: str, case: tuple) -> str:
    slug, label, size, cells = case
    values = [compare_value(metric, cell) for cell in cells.values() if cell[0] != D.UNSUPPORTED]
    scale = max(values)
    pandoc = cells["pandoc"]
    bars = []
    for key, name, _, _ in D.COMPETITOR_TOOLS:
        cell = cells[key]
        if cell[0] == D.UNSUPPORTED:
            bars.append(compare_bar(key, name, 0, 1, "None", "skip", cell[1]))
            continue
        value = compare_value(metric, cell)
        text = fmt_ms(value) if metric == "speed" else f"{value:g} MiB"
        if cell[2] == D.REFERENCE:
            mark, note = "reference", "Pandoc 3.13 reference output."
        else:
            mark = "equal" if cell[2] is None else "differs"
            if cell[2] is None:
                relation = f"{pandoc[0] / value:.1f}x faster than Pandoc." if metric == "speed" else f"{100 * value / pandoc[1]:.0f}% of Pandoc memory."
                note = f"Byte-equal to Pandoc 3.13. {relation}"
            else:
                note = cell[2]
        bars.append(compare_bar(key, name, value, scale, text, mark, note))
    unit = "ms" if metric == "speed" else "MiB"
    return (
        f'<div class="compare-group" data-case="{slug}"><h3 class="compare-title">{escape(label)}, {escape(size)} input</h3>'
        f'<ul class="cbars">{"".join(bars)}</ul>{compare_axis(scale, unit)}</div>'
    )


def compare_chart(chart_id: str, cases: list[str] | None = None) -> str:
    """Returns the metric switcher chart of Weavon, Carta, ferrodoc, and Pandoc.

    The static HTML shows each bar at its full length. With JavaScript, the
    tabs pick one metric, the select picks one case, and the bars grow when
    the chart scrolls into view.
    """
    chosen = [case for case in D.COMPETITOR_CASES if cases is None or case[0] in cases]
    if cases:
        chosen.sort(key=lambda case: cases.index(case[0]))
    else:
        chosen.sort(key=lambda case: case[0] != "md-html")
    counts = competitor_counts()
    total = len(D.COMPETITOR_CASES)
    size_scale = max(size for *_, size in D.COMPETITOR_TOOLS)
    size_bars = "".join(
        compare_bar(key, name, size, size_scale, f"{size / 1e6:.1f} MB", "plain",
                    f"{name} {version}, {fmt_int(size)} bytes.")
        for key, name, version, size in D.COMPETITOR_TOOLS
    )
    parity_bars = "".join(
        compare_bar(key, name, total if key == "pandoc" else counts[f"{key}_equal"], total,
                    "Reference" if key == "pandoc" else f'{counts[f"{key}_equal"]} of {total}',
                    "reference" if key == "pandoc" else ("equal" if counts[f"{key}_equal"] == total else "differs"),
                    "Pandoc 3.13 reference output." if key == "pandoc"
                    else f'{counts[f"{key}_equal"]} of {total} cases match Pandoc 3.13 byte for byte.')
        for key, name, _, _ in D.COMPETITOR_TOOLS
    )
    metrics = [
        ("speed", "Speed", "gauge", "".join(compare_group("speed", case) for case in chosen), True),
        ("memory", "Peak Memory", "memory", "".join(compare_group("memory", case) for case in chosen), True),
        ("size", "Binary Size", "size", f'<div class="compare-group"><h3 class="compare-title">Release binary size</h3><ul class="cbars">{size_bars}</ul>{compare_axis(size_scale / 1e6, "MB")}</div>', False),
        ("parity", "Pandoc Parity", "equal", f'<div class="compare-group"><h3 class="compare-title">Byte-equal cases against Pandoc 3.13</h3><ul class="cbars">{parity_bars}</ul>{compare_axis(total, "count")}</div>', False),
    ]
    tabs, panels = [], []
    for index, (key, label, glyph, body, by_case) in enumerate(metrics):
        selected = "true" if index == 0 else "false"
        cased = ' data-by-case=""' if by_case else ""
        tabs.append(
            f'<button type="button" role="tab" id="{chart_id}-tab-{key}" aria-controls="{chart_id}-{key}" aria-selected="{selected}"{cased}>'
            f'{icons.icon(glyph)}<span>{label}</span></button>'
        )
        panels.append(
            f'<div role="tabpanel" class="compare-panel" id="{chart_id}-{key}" aria-labelledby="{chart_id}-tab-{key}">'
            f'<p class="panel-label">{label}</p>{body}</div>'
        )
    options = "".join(f'<option value="{case[0]}">{escape(case[1])}</option>' for case in chosen)

    def legend_status(key: str) -> str:
        if key == "pandoc":
            return "Reference"
        eq = counts[f"{key}_equal"]
        return f"{eq} of {total} exact" if eq == total else f"{eq} of {total}"

    legend = "".join(
        f'<li class="legend-{key}"><span class="legend-name">{escape(name)} {escape(version)}</span>'
        f'<span class="legend-parity">{legend_status(key)}</span></li>'
        for key, name, version, _ in D.COMPETITOR_TOOLS
    )
    return (
        f'<figure class="compare" id="{chart_id}" data-compare data-reveal>'
        f'<div class="compare-head"><div class="seg tab-list compare-tabs" role="tablist" aria-label="Metric">{"".join(tabs)}</div>'
        f'<label class="field compare-case"><span>Conversion</span><select data-compare-case>{options}</select></label></div>'
        f'<ul class="compare-legend">{legend}</ul>'
        f'{"".join(panels)}'
        '<figcaption>Apple M1 measurements. Shorter bars win for speed, memory, and size.</figcaption></figure>'
    )


def efficiency_plot_svg() -> str:
    """Inline SVG scatter plot of 1 MB Markdown to HTML time (log ms) vs peak RSS (MiB)."""
    md_case = next(case for case in D.COMPETITOR_CASES if case[0] == "md-html")
    cells = md_case[3]
    counts = competitor_counts()
    total = len(D.COMPETITOR_CASES)
    x0, x1, y0, y1 = 84.0, 718.0, 44.0, 292.0
    min_ms, max_ms = 30.0, 4000.0
    max_rss = 300.0

    def sx(ms: float) -> float:
        return x0 + (math.log10(ms) - math.log10(min_ms)) / (math.log10(max_ms) - math.log10(min_ms)) * (x1 - x0)

    def sy(rss: float) -> float:
        return y1 - (rss / max_rss) * (y1 - y0)

    vgrid = []
    for tick in (30, 60, 125, 250, 500, 1000, 2000, 4000):
        px = sx(tick)
        label = f"{tick:,}"
        vgrid.append(
            f'<line x1="{px:.1f}" y1="{y0:.0f}" x2="{px:.1f}" y2="{y1:.0f}" class="svg-grid"/>'
            f'<text x="{px:.1f}" y="{y1 + 20:.0f}" text-anchor="middle" font-size="12" class="svg-tick">{label}</text>'
        )
    hgrid = []
    for tick in (0, 75, 150, 225, 300):
        py = sy(tick)
        hgrid.append(
            f'<line x1="{x0:.0f}" y1="{py:.1f}" x2="{x1:.0f}" y2="{py:.1f}" class="svg-grid"/>'
            f'<text x="{x0 - 12:.0f}" y="{py + 4:.1f}" text-anchor="end" font-size="12" class="svg-tick">{tick}</text>'
        )

    zone_w = sx(180) - x0
    zone_h = y1 - sy(125)
    zone = (
        f'<rect x="{x0:.0f}" y="{sy(125):.1f}" width="{zone_w:.1f}" height="{zone_h:.1f}" rx="8" class="svg-zone"/>'
        f'<text x="{x0 + 12:.0f}" y="{sy(125) + 19:.1f}" font-size="12" class="svg-zone-label">Faster and leaner</text>'
    )

    label_offsets = {
        "weavon": (16, 4, "start"),
        "carta": (0, -22, "middle"),
        "ferrodoc": (14, -2, "start"),
        "pandoc": (-16, 4, "end"),
    }
    colors = {
        "weavon": "var(--accent)",
        "carta": "var(--bar-carta)",
        "ferrodoc": "var(--bar-ferrodoc)",
        "pandoc": "var(--bar-pandoc)",
    }
    points = []
    for key, name, version, _ in D.COMPETITOR_TOOLS:
        ms, rss, diff = cells[key]
        px, py = sx(ms), sy(rss)
        dx, dy, anchor = label_offsets[key]
        col = colors[key]
        if key == "weavon":
            marker = (
                f'<circle cx="{px:.1f}" cy="{py:.1f}" r="14" fill="{col}" fill-opacity="0.18" class="svg-pulse"/>'
                f'<circle cx="{px:.1f}" cy="{py:.1f}" r="7.5" fill="{col}" stroke="var(--surface)" stroke-width="2.5"/>'
            )
            sub = f"{ms:.0f} ms, {rss:g} MiB, {counts['weavon_equal']} of {total} exact"
        elif key == "pandoc":
            marker = f'<rect x="{px - 6.5:.1f}" y="{py - 6.5:.1f}" width="13" height="13" rx="3" fill="{col}" stroke="var(--surface)" stroke-width="2"/>'
            sub = f"{ms:,.0f} ms, {rss:g} MiB, reference"
        else:
            marker = (
                f'<circle cx="{px:.1f}" cy="{py:.1f}" r="11" fill="none" stroke="{col}" stroke-width="1.5" stroke-dasharray="3 2.5"/>'
                f'<circle cx="{px:.1f}" cy="{py:.1f}" r="6" fill="{col}" stroke="var(--surface)" stroke-width="2"/>'
            )
            sub = f"{ms:.0f} ms, {rss:g} MiB, {counts[f'{key}_equal']} of {total} exact"
        points.append(
            f'<g class="svg-point svg-point-{key}">{marker}'
            f'<text x="{px + dx:.1f}" y="{py + dy:.1f}" text-anchor="{anchor}" font-size="13.5" class="svg-label">{escape(name)}</text>'
            f'<text x="{px + dx:.1f}" y="{py + dy + 15:.1f}" text-anchor="{anchor}" font-size="11.5" class="svg-sublabel">{escape(sub)}</text></g>'
        )

    return (
        '<figure class="svg-card" data-reveal>'
        '<div class="svg-scroll">'
        '<svg class="bench-svg" viewBox="0 0 760 360" role="img" aria-labelledby="svg-eff-title svg-eff-desc">'
        '<title id="svg-eff-title">1 MB Markdown to HTML conversion time against peak memory</title>'
        '<desc id="svg-eff-desc">Scatter plot comparing Weavon, Carta, ferrodoc, and Pandoc 3.13 on 1 MB Markdown to HTML wall time and peak RSS.</desc>'
        f'{zone}{"".join(vgrid)}{"".join(hgrid)}'
        f'<line x1="{x0:.0f}" y1="{y1:.0f}" x2="{x1:.0f}" y2="{y1:.0f}" class="svg-axis"/>'
        f'<line x1="{x0:.0f}" y1="{y0:.0f}" x2="{x0:.0f}" y2="{y1:.0f}" class="svg-axis"/>'
        f'<text x="{(x0 + x1) / 2:.0f}" y="346" text-anchor="middle" font-size="12.5" class="svg-axis-title">Wall time in ms, log scale (lower is faster)</text>'
        f'<text x="22" y="{(y0 + y1) / 2:.0f}" text-anchor="middle" font-size="12.5" transform="rotate(-90 22 {(y0 + y1) / 2:.0f})" class="svg-axis-title">Peak RSS in MiB (lower is leaner)</text>'
        f'{"".join(points)}'
        "</svg></div>"
        "<figcaption>1 MB Markdown to HTML on Apple M1. Dashed rings mark tools whose output differs from Pandoc 3.13.</figcaption>"
        "</figure>"
    )


def binary_coverage_svg() -> str:
    """Inline SVG scatter plot of release binary size (log MB) against Pandoc parity cases."""
    counts = competitor_counts()
    total = len(D.COMPETITOR_CASES)
    x0, x1, y0, y1 = 84.0, 718.0, 44.0, 276.0
    min_mb, max_mb = 4.0, 256.0

    def sx(mb: float) -> float:
        return x0 + (math.log10(mb) - math.log10(min_mb)) / (math.log10(max_mb) - math.log10(min_mb)) * (x1 - x0)

    def sy(cases: float) -> float:
        return y1 - (cases / (total + 1)) * (y1 - y0)

    vgrid = []
    for tick in (4, 8, 16, 32, 64, 128, 256):
        px = sx(tick)
        vgrid.append(
            f'<line x1="{px:.1f}" y1="{y0:.0f}" x2="{px:.1f}" y2="{y1:.0f}" class="svg-grid"/>'
            f'<text x="{px:.1f}" y="{y1 + 20:.0f}" text-anchor="middle" font-size="12" class="svg-tick">{tick} MB</text>'
        )
    hgrid = []
    for tick in (0, 3, 6, 9, 11):
        py = sy(tick)
        hgrid.append(
            f'<line x1="{x0:.0f}" y1="{py:.1f}" x2="{x1:.0f}" y2="{py:.1f}" class="svg-grid"/>'
            f'<text x="{x0 - 12:.0f}" y="{py + 4:.1f}" text-anchor="end" font-size="12" class="svg-tick">{tick}</text>'
        )

    zone_w = sx(28) - x0
    zone_h = sy(8.5) - y0
    zone = (
        f'<rect x="{x0:.0f}" y="{y0:.0f}" width="{zone_w:.1f}" height="{zone_h:.1f}" rx="8" class="svg-zone"/>'
        f'<text x="{x0 + 12:.0f}" y="{y0 + zone_h - 12:.0f}" font-size="12" class="svg-zone-label">Compact and exact</text>'
    )

    colors = {
        "weavon": "var(--accent)",
        "carta": "var(--bar-carta)",
        "ferrodoc": "var(--bar-ferrodoc)",
        "pandoc": "var(--bar-pandoc)",
    }
    offsets = {
        "weavon": (16, -2, "start"),
        "carta": (14, -4, "start"),
        "ferrodoc": (14, 14, "start"),
        "pandoc": (-16, -2, "end"),
    }
    points = []
    for key, name, _, size in D.COMPETITOR_TOOLS:
        mb = size / 1e6
        eq = total if key == "pandoc" else counts[f"{key}_equal"]
        px, py = sx(mb), sy(eq)
        dx, dy, anchor = offsets[key]
        col = colors[key]
        if key == "weavon":
            marker = (
                f'<circle cx="{px:.1f}" cy="{py:.1f}" r="14" fill="{col}" fill-opacity="0.18" class="svg-pulse"/>'
                f'<circle cx="{px:.1f}" cy="{py:.1f}" r="7.5" fill="{col}" stroke="var(--surface)" stroke-width="2.5"/>'
            )
            sub = f"{mb:.2f} MB, 129 formats, {eq} of {total} exact"
        elif key == "pandoc":
            marker = f'<rect x="{px - 6.5:.1f}" y="{py - 6.5:.1f}" width="13" height="13" rx="3" fill="{col}" stroke="var(--surface)" stroke-width="2"/>'
            sub = f"{mb:.1f} MB, 129 formats, reference"
        else:
            marker = f'<circle cx="{px:.1f}" cy="{py:.1f}" r="6.5" fill="{col}" stroke="var(--surface)" stroke-width="2"/>'
            extra = ", no LaTeX reader" if key == "ferrodoc" else ""
            sub = f"{mb:.2f} MB, {eq} of {total} exact{extra}"
        points.append(
            f'<g class="svg-point svg-point-{key}">{marker}'
            f'<text x="{px + dx:.1f}" y="{py + dy:.1f}" text-anchor="{anchor}" font-size="13.5" class="svg-label">{escape(name)}</text>'
            f'<text x="{px + dx:.1f}" y="{py + dy + 15:.1f}" text-anchor="{anchor}" font-size="11.5" class="svg-sublabel">{escape(sub)}</text></g>'
        )

    return (
        '<figure class="svg-card" data-reveal>'
        '<div class="svg-scroll">'
        '<svg class="bench-svg" viewBox="0 0 760 340" role="img" aria-labelledby="svg-cov-title svg-cov-desc">'
        '<title id="svg-cov-title">Release binary size against byte-equal Pandoc parity</title>'
        '<desc id="svg-cov-desc">Scatter plot comparing binary size in megabytes and byte-equal Pandoc parity for Weavon, Carta, ferrodoc, and Pandoc 3.13.</desc>'
        f'{zone}{"".join(vgrid)}{"".join(hgrid)}'
        f'<line x1="{x0:.0f}" y1="{y1:.0f}" x2="{x1:.0f}" y2="{y1:.0f}" class="svg-axis"/>'
        f'<line x1="{x0:.0f}" y1="{y0:.0f}" x2="{x0:.0f}" y2="{y1:.0f}" class="svg-axis"/>'
        f'<text x="{(x0 + x1) / 2:.0f}" y="326" text-anchor="middle" font-size="12.5" class="svg-axis-title">Release binary size in MB, log scale (smaller is leaner)</text>'
        f'<text x="24" y="{(y0 + y1) / 2:.0f}" text-anchor="middle" font-size="12.5" transform="rotate(-90 24 {(y0 + y1) / 2:.0f})" class="svg-axis-title">Byte-equal cases out of 11 (higher is better)</text>'
        f'{"".join(points)}'
        "</svg></div>"
        "<figcaption>Weavon combines a 9.38 MB stripped binary with 129 formats and 11 of 11 byte-equal cases.</figcaption>"
        "</figure>"
    )


def workload_speedup_svg(compact: bool = False) -> str:
    """Inline SVG horizontal speedup bar chart across all measured 1 MB wall-time workloads.

    The compact chart is narrower, so its text stays legible in a half-width card.
    """
    rows = [(name, pandoc / weavon, weavon, pandoc) for name, weavon, pandoc, _, _ in D.WALL_ROWS]
    max_x = 50.0
    width = 520 if compact else 760
    x0, x1 = (232.0, 476.0) if compact else (236.0, 686.0)
    row_h, top_pad = 34.0, 26.0
    height = int(top_pad + len(rows) * row_h + 44)
    y1 = top_pad + len(rows) * row_h

    grid = []
    for tick in (0, 10, 20, 30, 40, 50):
        px = x0 + (tick / max_x) * (x1 - x0)
        grid.append(
            f'<line x1="{px:.1f}" y1="{top_pad - 6:.0f}" x2="{px:.1f}" y2="{y1:.0f}" class="svg-grid"/>'
            f'<text x="{px:.1f}" y="{y1 + 20:.0f}" text-anchor="middle" font-size="12" class="svg-tick">{tick}x</text>'
        )

    bars = []
    for idx, (name, factor, w_ms, p_ms) in enumerate(rows):
        cy = top_pad + idx * row_h + row_h / 2
        bw = (factor / max_x) * (x1 - x0)
        bars.append(
            f'<g class="svg-bar-row" style="--i:{idx}" tabindex="0">'
            f"<title>{escape(name)}. Weavon {w_ms:,.2f} ms, Pandoc {p_ms:,.2f} ms, {factor:.1f} times faster.</title>"
            f'<text x="{x0 - 12:.0f}" y="{cy + 4:.1f}" text-anchor="end" font-size="12.5" class="svg-bar-name">{escape(name)}</text>'
            f'<rect x="{x0:.0f}" y="{cy - 9:.1f}" width="{x1 - x0:.0f}" height="18" rx="5" class="svg-bar-track"/>'
            f'<rect x="{x0:.0f}" y="{cy - 9:.1f}" width="{bw:.1f}" height="18" rx="5" class="svg-bar-fill"/>'
            f'<text x="{x0 + bw + 8:.1f}" y="{cy + 4:.1f}" font-size="12.5" class="svg-bar-val">{factor:.1f}x</text>'
            "</g>"
        )

    return (
        '<figure class="svg-card" data-reveal>'
        '<div class="svg-scroll">'
        f'<svg class="bench-svg" viewBox="0 0 {width} {height}" role="img" aria-labelledby="svg-spd-title svg-spd-desc">'
        '<title id="svg-spd-title">Weavon speedup over Pandoc 3.13 across workloads</title>'
        '<desc id="svg-spd-desc">Horizontal bar chart showing Weavon wall-time speedup over Pandoc 3.13 from 11.3x to 46.1x on Apple M1.</desc>'
        f'{"".join(grid)}'
        f'<line x1="{x0:.0f}" y1="{top_pad - 6:.0f}" x2="{x0:.0f}" y2="{y1:.0f}" class="svg-axis"/>'
        f'{"".join(bars)}'
        f'<text x="{(x0 + x1) / 2:.0f}" y="{height - 6}" text-anchor="middle" font-size="12.5" class="svg-axis-title">Wall-time speedup over Pandoc 3.13 (higher is faster)</text>'
        "</svg></div>"
        "<figcaption>Minimum wall time on Apple M1 (21 interleaved runs for Weavon, 3 for Pandoc 3.13). Conversions use 1 MB inputs (106 KB DOCX) and match Pandoc bytes, while Cold start runs --version.</figcaption>"
        "</figure>"
    )


RINGS = [
    ("Conformance units", D.CONFORMANCE["passing"], D.CONFORMANCE["total"]),
    ("Lua 5.4 API names", D.LUA["equal"], D.LUA["total"]),
    ("Server units", D.SERVER["matrixEqual"], D.SERVER["matrixTotal"]),
    ("Real documents", None, None),
]


def parity_rings() -> str:
    """Returns the four parity rings. Each ring is drawn at its value without JavaScript."""
    corpus = load_json("spec/corpus.json")["totals"]
    items = []
    for index, (label, equal, total) in enumerate(RINGS):
        if equal is None:
            equal, total = corpus["pass"], corpus["units"]
        share = equal / total
        pct = "100%" if equal == total else f"{100 * share:.2f}%"
        items.append(
            f'<li class="ring" style="--p:{share:.4f};--i:{index}"><svg viewBox="0 0 120 120" aria-hidden="true" focusable="false">'
            '<circle class="ring-track" cx="60" cy="60" r="52" pathLength="100"/>'
            '<circle class="ring-value" cx="60" cy="60" r="52" pathLength="100"/></svg>'
            f'<span class="ring-pct">{pct}</span><span class="ring-label">{label}</span>'
            f'<span class="ring-count">{fmt_int(equal)} of {fmt_int(total)} equal</span></li>'
        )
    return f'<ul class="rings" data-reveal data-stagger>{"".join(items)}</ul>'


def _format_term_line(kind: str, text: str) -> str:
    if kind == "out":
        return f'<span class="t-out">{escape(text, quote=False)}</span>'
    if kind == "comment":
        return f'<span class="t-comment">{escape(text, quote=False)}</span>'
    if kind == "cursor":
        return f'<span class="t-prompt" aria-hidden="true">$ </span>{escape(text, quote=False)}<span class="t-cursor" aria-hidden="true"></span>'
    parts = text.split(" ")
    colored = []
    for idx, token in enumerate(parts):
        esc = escape(token, quote=False)
        if idx == 0:
            colored.append(f'<span class="t-cmd">{esc}</span>')
        elif token.startswith("-"):
            colored.append(f'<span class="t-flag">{esc}</span>')
        else:
            colored.append(esc)
    return '<span class="t-prompt" aria-hidden="true">$ </span>' + " ".join(colored)


def dropin_html() -> str:
    """The interactive drop-in showcase. Four proof points beside a 4-tab terminal."""
    proof = [
        ("filter", "Lua 5.4 filters", f"All {D.LUA['total']} Pandoc Lua APIs plus LPeg 1.1.0."),
        ("book", "Citations", "`--citeproc` with CSL 1.0.2 styles."),
        ("server", "HTTP and CGI server", "Drops in for `pandoc-server` and adds `/v1/convert`."),
        ("equal-ok", "Same output", f"{fmt_int(D.CONFORMANCE['passing'])} of {fmt_int(D.CONFORMANCE['total'])} conformance units equal."),
    ]
    items = "".join(
        f'<li style="--i:{index}" data-reveal>{icons.icon(glyph)}<div><h3>{title}</h3><p>{inline(text)}</p></div></li>'
        for index, (glyph, title, text) in enumerate(proof)
    )
    sessions = [
        (
            "pandoc",
            "Drop-in Pandoc",
            "terminal",
            [
                ("cmd", "pandoc --version"),
                ("out", f"pandoc {D.PANDOC_VERSION}"),
                ("comment", f"Weavon {D.WEAVON_VERSION} (compatible with Pandoc {D.PANDOC_VERSION})"),
                ("cmd", "pandoc paper.md --citeproc -o paper.html"),
                ("out", "Wrote paper.html in 54 ms (byte-equal to Pandoc 3.13)"),
                ("cursor", "pandoc notes.md --lua-filter count.lua -o notes.docx"),
            ],
        ),
        (
            "pdf",
            "Embedded PDF",
            "pdf",
            [
                ("cmd", "weavon report.md --pdf-engine=embedded -o report.pdf"),
                ("out", "Wrote report.pdf (PDF 1.7, PDF/UA tagged, 0 external tools)"),
                ("comment", "# Reproducible bytes in CI and Docker with no TeX Live"),
                ("cmd", "SOURCE_DATE_EPOCH=1700000000 weavon report.md --pdf-engine=embedded -o report.pdf"),
                ("cursor", "weavon doctor"),
            ],
        ),
        (
            "diff",
            "Semantic Diff",
            "diff",
            [
                ("cmd", 'weavon diff contract-v1.docx contract-v2.docx --author "Legal" -o redline.docx'),
                ("out", "Compared 48 blocks, wrote native <w:ins> and <w:del> tracked changes"),
                ("comment", "# Or render a color PDF redline with no TeX"),
                ("cmd", "weavon diff contract-v1.docx contract-v2.docx -o redline.pdf"),
                ("cursor", "weavon diff old.md new.md -t criticmarkup"),
            ],
        ),
        (
            "server",
            "Lua and Server",
            "server",
            [
                ("cmd", "weavon server --port 3030"),
                ("out", "Listening on 127.0.0.1:3030 (pandoc-server + /v1/* + /metrics)"),
                ("cmd", 'curl --data-binary @paper.md "http://localhost:3030/v1/convert?to=pdf" -o paper.pdf'),
                ("out", "HTTP 200 application/pdf (28.4 KB in 14 ms)"),
                ("cursor", "weavon lua inspect.lua paper.md"),
            ],
        ),
    ]
    tabs, panels = [], []
    for index, (key, label, glyph, lines) in enumerate(sessions):
        selected = "true" if index == 0 else "false"
        tabs.append(
            f'<button type="button" role="tab" id="term-tab-{key}" aria-controls="term-panel-{key}" aria-selected="{selected}">'
            f'{icons.icon(glyph)}<span>{escape(label)}</span></button>'
        )
        code = "\n".join(_format_term_line(kind, text) for kind, text in lines)
        panels.append(
            f'<div role="tabpanel" class="terminal-panel" id="term-panel-{key}" aria-labelledby="term-tab-{key}">'
            f'<p class="panel-label">{escape(label)}</p>'
            f'<pre aria-label="Terminal example for {escape(label)}"><code>{code}</code></pre></div>'
        )
    return (
        '<div class="dropin">'
        f'<ul class="proof" data-stagger>{items}</ul>'
        f'<div class="terminal terminal-switcher" data-reveal>{peek()}'
        '<div class="terminal-head">'
        '<div class="terminal-dots" aria-hidden="true"><span></span><span></span><span></span></div>'
        f'<div class="tab-list terminal-tabs" role="tablist" aria-label="Workflow">{"".join(tabs)}</div>'
        "</div>"
        f'{"".join(panels)}'
        "</div></div>"
    )


def install_more() -> str:
    """Every other install path, in four groups. Only one group shows at a time with JavaScript."""
    groups = []
    for index, (key, label, glyph, cards) in enumerate(site_copy.INSTALL_MORE):
        body = "".join(
            f'<article class="install-card" id="{card_id}">'
            f'<h3>{icons.icon(card_glyph)}<span>{escape(title)}</span></h3><p>{inline(text)}</p>{code_block(code)}</article>'
            for card_id, card_glyph, title, text, code in cards
        )
        groups.append((key, label, glyph, body, index == 0))
    tabs = "".join(
        f'<button type="button" role="tab" id="more-tab-{key}" aria-controls="more-{key}" aria-selected="{"true" if first else "false"}">{icons.icon(glyph)}<span>{label}</span></button>'
        for key, label, glyph, _, first in groups
    )
    panels = "".join(
        f'<div role="tabpanel" class="install-group" id="more-{key}" aria-labelledby="more-tab-{key}"><p class="panel-label">{label}</p>{body}</div>'
        for key, label, _, body, _ in groups
    )
    return f'<div class="install-more"><div class="seg tab-list" role="tablist" aria-label="Install group">{tabs}</div>{panels}</div>'


# --------------------------------------------------------------------------
# Data files


STATUS = {
    "passing": ("pass", "Pass"),
    "partial": ("partial", "Partial"),
    "failing": ("fail", "Fail"),
    "not_applicable": ("na", "Not applicable"),
    "not_started": ("fail", "Not started"),
}


def entries(section: dict) -> list[dict]:
    rows = []
    for name in sorted(section):
        entry = section[name]
        checks = [
            {"kind": kind, "passing": value["passing"], "total": value["total"]}
            for kind, value in sorted(entry.items())
            if isinstance(value, dict) and {"passing", "total"} <= value.keys()
        ]
        row = {"name": name, "status": entry["status"], "checks": checks}
        if "reason" in entry:
            row["reason"] = entry["reason"]
        rows.append(row)
    return rows


def count(rows: list[dict]) -> dict:
    result = {"passing": 0, "partial": 0, "failing": 0, "notApplicable": 0, "total": len(rows)}
    keys = {"passing": "passing", "partial": "partial", "failing": "failing", "not_started": "failing", "not_applicable": "notApplicable"}
    for row in rows:
        result[keys[row["status"]]] += 1
    return result


def capabilities_summary() -> dict:
    caps = load_json("spec/capabilities.json")
    return {
        "inputFormats": count(entries(caps["input_formats"])),
        "outputFormats": count(entries(caps["output_formats"])),
        "extensions": count(entries(caps["extensions"])),
        "options": count(entries(caps["options"])),
    }


def latest_json() -> dict:
    caps = load_json("spec/capabilities.json")
    corpus = load_json("spec/corpus.json")
    suite = load_json("spec/pandoc-testsuite.json")
    units = caps["summary"]["units"]
    if (units["passing"], units["total"]) != (D.CONFORMANCE["passing"], D.CONFORMANCE["total"]):
        raise SystemExit("spec/capabilities.json units differ from site_data.CONFORMANCE")
    sections = {
        "inputFormats": entries(caps["input_formats"]),
        "outputFormats": entries(caps["output_formats"]),
        "extensions": entries(caps["extensions"]),
        "options": entries(caps["options"]),
    }
    return {
        "$schema": "./dashboard.schema.json",
        "schema": 1,
        "weavonVersion": D.WEAVON_VERSION,
        "pandocVersion": D.PANDOC_VERSION,
        "siteCommit": D.SITE_COMMIT,
        "measuredRelease": D.MEASURED_RELEASE,
        "measuredDate": D.MEASURED_DATE,
        "generatedDate": D.SITE_DATE,
        "sources": [
            "spec/capabilities.json",
            "spec/baseline.json",
            "spec/corpus.json",
            "spec/pandoc-testsuite.json",
            "PROGRESS.md",
        ],
        "summary": {
            "conformance": D.CONFORMANCE,
            **{key: count(rows) for key, rows in sections.items()},
            "pandocTestSuite": {
                "passing": suite["totals"]["pass"],
                "failing": suite["totals"]["fail"],
                "total": suite["totals"]["run"],
                "note": "The 3 failures are the shell completion tests, because the Pandoc scripts are GPL text.",
            },
            "corpus": {
                "passing": corpus["totals"]["pass"],
                "total": corpus["totals"]["units"],
                "documents": corpus["totals"]["units"] // len(corpus["by_target"]),
                "formats": sorted(corpus["by_target"]),
            },
            "server": D.SERVER,
            "lua": D.LUA,
            "highlightLanguages": D.HIGHLIGHT_LANGUAGES,
        },
        **sections,
    }


def benchmarks_json() -> dict:
    return {
        "schema": 1,
        "weavonVersion": D.WEAVON_VERSION,
        "pandocVersion": D.PANDOC_VERSION,
        "siteCommit": D.SITE_COMMIT,
        "source": "docs/BENCHMARKS.md",
        "wallTime": {
            "method": D.WALL_METHOD,
            "unit": "ms",
            "rows": [
                {"name": name, "weavonMs": weavon, "pandocMs": pandoc, "weavonPeakRssMiB": w_rss, "pandocPeakRssMiB": p_rss, "speedup": round(pandoc / weavon, 1)}
                for name, weavon, pandoc, w_rss, p_rss in D.WALL_ROWS
            ],
        },
        "binarySize": [{"name": name, "bytes": size, "mib": round(size / 2**20, 2)} for name, size in D.BINARY_SIZES],
        "inProcess": [{"name": name, "inProcessMs": inner, "commandLineMs": cli} for name, inner, cli in D.IN_PROCESS_ROWS],
        "wasm": [{"name": name, "rawBytes": raw, "gzipBytes": gz} for name, raw, gz in D.WASM_BUNDLES],
        "release": {
            "method": D.RELEASE_METHOD,
            "summary": [{"name": a, "weavon": b, "pandoc": c, "ratio": d} for a, b, c, d in D.RELEASE_SUMMARY],
            "conversions": [
                {
                    "name": name,
                    "inputBytes": size,
                    "weavonMedianCpuMs": weavon,
                    "pandocMedianCpuMs": pandoc,
                    "ratio": ratio,
                    "weavonPeakMiB": w_peak,
                    "pandocPeakMiB": p_peak,
                    "equalOutput": equal,
                }
                for name, size, weavon, pandoc, ratio, w_peak, p_peak, equal in D.RELEASE_ROWS
            ],
            "notes": D.RELEASE_NOTES,
            "corpus": [
                {"mode": mode, "jobs": jobs, "program": program, "cpuSeconds": cpu, "wallSeconds": wall, "documentsPerSecond": rate, "maxPeakMiB": peak, "equalOutputs": equal}
                for mode, jobs, program, cpu, wall, rate, peak, equal in D.CORPUS_ROWS
            ],
            "corpusNote": D.CORPUS_NOTE,
        },
        "competitors": {
            "method": D.COMPETITOR_METHOD,
            "unit": "ms",
            "tools": [{"key": key, "name": name, "version": version, "programBytes": size} for key, name, version, size in D.COMPETITOR_TOOLS],
            "cases": [
                {
                    "key": slug,
                    "name": label,
                    "inputSize": size,
                    "results": {
                        key: (
                            {"supported": False, "note": cell[1]}
                            if cell[0] == D.UNSUPPORTED
                            else {"supported": True, "fastestWallMs": cell[0], "peakRssMiB": cell[1], "byteEqual": cell[2] in (None, D.REFERENCE), **({"difference": cell[2]} if cell[2] not in (None, D.REFERENCE) else {})}
                        )
                        for key, cell in cells.items()
                    },
                }
                for slug, label, size, cells in D.COMPETITOR_CASES
            ],
            "notes": D.COMPETITOR_NOTES,
        },
    }


def facts_json() -> dict:
    t = facts_tokens()
    return {
        "name": "Weavon",
        "description": "A document converter in Rust that is compatible with Pandoc 3.13.",
        "url": ORIGIN,
        "repository": REPO,
        "version": D.WEAVON_VERSION,
        "release": f"{RELEASES}/tag/v{D.WEAVON_VERSION}",
        "compatibleWith": f"Pandoc {D.PANDOC_VERSION}",
        "language": "Rust",
        "license": "MIT OR Apache-2.0",
        "affiliation": "Not affiliated with the Pandoc project.",
        "siteCommit": D.SITE_COMMIT,
        "updated": D.SITE_DATE,
        "facts": [
            {"claim": f"{t['units_pass']} of {t['units_total']} conformance units give the same output, warnings, and exit code as Pandoc 3.13 ({t['units_pct']}).", "source": "spec/baseline.json"},
            {"claim": "46 conformance units differ on purpose, and 0 units regress. Each deliberate unit has a GPL data part or an oracle crash.", "source": "PROGRESS.md"},
            {"claim": f"{t['in_pass']} of {t['in_total']} input formats and {t['out_pass']} of {t['out_total']} output formats pass. No format fails.", "source": "spec/capabilities.json"},
            {"claim": f"{t['ext_pass']} of {t['ext_total']} extensions and {t['opt_pass']} of {t['opt_total']} options pass.", "source": "spec/capabilities.json"},
            {"claim": "2,228 of 2,231 Pandoc 3.13 test suite tests pass. The 3 failures are the GPL shell completion scripts.", "source": "spec/pandoc-testsuite.json"},
            {"claim": "690 of 690 real-document conversions (230 documents, 3 output formats) are equal.", "source": "spec/corpus.json"},
            {"claim": "25 of 25 server parity groups are equal over HTTP and CGI. The full server matrix has 67,813 of 67,828 equal units, and the 15 other units are deliberate.", "source": "PROGRESS.md"},
            {"claim": "468 of 468 Pandoc 3.13 Lua API names match.", "source": "PROGRESS.md"},
            {"claim": f"On 1 MB inputs and 106 KB DOCX on a quiet Apple M1, Weavon is {t['speed_span']} faster than Pandoc 3.13 in wall time (16.8 to 46.1 times on conversions) and uses 4.2 to 17.5 times less peak RSS.", "source": "docs/BENCHMARKS.md"},
            {"claim": "The stripped ARM64 dist binary is 9,377,504 bytes (9.38 MB, 8.94 MiB, with 9,432,128 bytes or 9.43 MB shipped before strip), which is 20.8 times smaller than Pandoc 3.13 (195.35 MB) and 18.6% smaller than Carta 0.0.16 binary alone (42.7% smaller with Carta's syntax directory).", "source": "docs/BENCHMARKS.md"},
            {"claim": "The WebAssembly core bundle (dist) is 1,952,445 bytes (1.86 MiB) gzipped (4.21 MiB raw) and converts 100 KB Markdown to HTML in 9.62 ms in Node.js, and adding --features pdf gives 2,133,909 bytes (2.04 MiB) gzipped (4.67 MiB raw).", "source": "docs/BENCHMARKS.md"},
            {"claim": "--pdf-engine=embedded writes PDF 1.7 with no TeX installation. It uses the standard PDF fonts, so it writes Latin text only (WinAnsi).", "source": "README.md"},
            {"claim": "Syntax highlighting covers all 194 built-in Pandoc 3.13 languages using 62 KDE language definitions (plus the shared Alerts helper) and 132 clean-room Rust definitions, with 0 differences across 13,986 replay cases.", "source": "README.md"},
            {"claim": f"In a quiet Apple M1 four-tool comparison, Weavon beat Carta 0.0.16 in all {t['cases']} cases and ferrodoc 1.0.1 in all {t['ferrodoc_ran']} supported cases on speed, peak RSS, and instructions, while matching Pandoc 3.13 byte for byte in all {t['cases']} cases (Carta matched {t['carta_equal']}, ferrodoc matched {t['ferrodoc_equal']}).", "source": "docs/BENCHMARKS.md"},
        ],
        "pages": [canonical(page) for page in PAGES],
        "data": {
            "compatibility": f"{ORIGIN}data/latest.json",
            "benchmarks": f"{ORIGIN}data/benchmarks-{D.WEAVON_VERSION}.json",
            "llms": f"{ORIGIN}llms.txt",
            "llmsFull": f"{ORIGIN}llms-full.txt",
            "sitemap": f"{ORIGIN}sitemap.xml",
        },
    }


def dashboard_schema() -> dict:
    counts = {
        "type": "object",
        "required": ["passing", "partial", "failing", "notApplicable", "total"],
        "properties": {key: {"type": "integer", "minimum": 0} for key in ("passing", "partial", "failing", "notApplicable", "total")},
        "additionalProperties": False,
    }
    entry = {
        "type": "object",
        "required": ["name", "status", "checks"],
        "properties": {
            "name": {"type": "string", "minLength": 1},
            "status": {"enum": list(STATUS)},
            "checks": {
                "type": "array",
                "items": {
                    "type": "object",
                    "required": ["kind", "passing", "total"],
                    "properties": {
                        "kind": {"type": "string"},
                        "passing": {"type": "integer", "minimum": 0},
                        "total": {"type": "integer", "minimum": 0},
                    },
                    "additionalProperties": False,
                },
            },
            "reason": {"type": "string"},
        },
        "additionalProperties": False,
    }
    return {
        "$schema": "https://json-schema.org/draft/2020-12/schema",
        "$id": f"{ORIGIN}data/dashboard.schema.json",
        "title": "Weavon compatibility report",
        "description": "The format of data/latest.json: the parity of Weavon with Pandoc 3.13.",
        "type": "object",
        "required": [
            "schema", "weavonVersion", "pandocVersion", "siteCommit", "measuredRelease", "measuredDate",
            "generatedDate", "sources", "summary", "inputFormats", "outputFormats", "extensions", "options",
        ],
        "properties": {
            "$schema": {"type": "string"},
            "schema": {"const": 1},
            "weavonVersion": {"type": "string", "pattern": "^[0-9]+\\.[0-9]+\\.[0-9]+$"},
            "pandocVersion": {"type": "string"},
            "siteCommit": {"type": "string", "pattern": "^[0-9a-f]{7,40}$"},
            "measuredRelease": {"type": "string", "pattern": "^v[0-9]+\\.[0-9]+\\.[0-9]+$"},
            "measuredDate": {"type": "string", "pattern": "^[0-9]{4}-[0-9]{2}-[0-9]{2}$"},
            "generatedDate": {"type": "string", "pattern": "^[0-9]{4}-[0-9]{2}-[0-9]{2}$"},
            "sources": {"type": "array", "items": {"type": "string"}},
            "summary": {
                "type": "object",
                "required": ["conformance", "inputFormats", "outputFormats", "extensions", "options", "pandocTestSuite", "corpus", "server", "lua", "highlightLanguages"],
                "properties": {
                    "inputFormats": counts,
                    "outputFormats": counts,
                    "extensions": counts,
                    "options": counts,
                    "conformance": {
                        "type": "object",
                        "required": ["passing", "total", "deliberate", "regressions"],
                        "properties": {
                            "passing": {"type": "integer", "minimum": 0},
                            "total": {"type": "integer", "minimum": 1},
                            "deliberate": {"type": "integer", "minimum": 0},
                            "regressions": {"type": "integer", "minimum": 0},
                        },
                    },
                    "highlightLanguages": {"type": "integer", "minimum": 0},
                },
            },
            "inputFormats": {"type": "array", "items": entry},
            "outputFormats": {"type": "array", "items": entry},
            "extensions": {"type": "array", "items": entry},
            "options": {"type": "array", "items": entry},
        },
    }


def dump(data: object) -> str:
    return json.dumps(data, indent=2, ensure_ascii=False) + "\n"


# --------------------------------------------------------------------------
# SVG assets


def weave_paths(count: int, first: float, pitch: float, start: float, end: float, gap: float) -> tuple[str, str]:
    """Returns the horizontal and the vertical strands of a plain weave.

    At crossing (i, j) the vertical strand is on top when i + j is even. The
    strand below has a gap of `gap` on each side of the strand above.
    """
    lines = [first + index * pitch for index in range(count)]

    def strand(fixed: float, horizontal: bool, cuts: list[float]) -> str:
        parts = []
        position = start
        for cut in cuts:
            parts.append((position, cut - gap))
            position = cut + gap
        parts.append((position, end))
        out = []
        for a, b in parts:
            if b <= a:
                continue
            if horizontal:
                out.append(f"M{a:g} {fixed:g}H{b:g}")
            else:
                out.append(f"M{fixed:g} {a:g}V{b:g}")
        return "".join(out)

    horizontal = "".join(
        strand(y, True, [x for i, x in enumerate(lines) if (i + j) % 2 == 0]) for j, y in enumerate(lines)
    )
    vertical = "".join(
        strand(x, False, [y for j, y in enumerate(lines) if (i + j) % 2 == 1]) for i, x in enumerate(lines)
    )
    return horizontal, vertical


INLINE_MARK = (
    '<svg class="mark" viewBox="0 0 32 32" aria-hidden="true" focusable="false">'
    + brand.head_body(brand.THEMED)
    + "</svg>"
)

def field_svg(strand: str, accent: str) -> str:
    h, v = weave_paths(4, 21, 42, 0, 168, 9)
    return (
        '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 168 168" width="168" height="168">'
        f'<g fill="none" stroke-width="10"><path d="{h}" stroke="{strand}"/><path d="{v}" stroke="{accent}"/></g></svg>\n'
    )


def og_svg() -> str:
    font = "-apple-system, BlinkMacSystemFont, ui-sans-serif, system-ui, Helvetica, Arial, sans-serif"
    mark = brand.head_body(brand.DARK)
    panda_badge = brand.mascot_badge_body(brand.DARK)
    grid_v = "".join(f'<line x1="{x}" y1="0" x2="{x}" y2="630"/>' for x in range(48, 1200, 48))
    grid_h = "".join(f'<line x1="0" y1="{y}" x2="1200" y2="{y}"/>' for y in range(48, 630, 48))
    return f"""<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1200 630" width="1200" height="630">
<title>Weavon, the fast document toolchain in Rust</title>
<defs>
<radialGradient id="og-glow-a" cx="0.5" cy="0.5" r="0.5"><stop offset="0" stop-color="#22c3b2" stop-opacity="0.22"/><stop offset="1" stop-color="#22c3b2" stop-opacity="0"/></radialGradient>
<radialGradient id="og-glow-b" cx="0.5" cy="0.5" r="0.5"><stop offset="0" stop-color="#d99b43" stop-opacity="0.14"/><stop offset="1" stop-color="#d99b43" stop-opacity="0"/></radialGradient>
</defs>
<rect width="1200" height="630" fill="#0e0e0f"/>
<g stroke="#f4f1ea" stroke-opacity="0.045" stroke-width="1">{grid_v}{grid_h}</g>
<circle cx="905" cy="315" r="300" fill="url(#og-glow-a)"/>
<circle cx="340" cy="180" r="260" fill="url(#og-glow-b)"/>
<g transform="translate(756 167) scale(1.16)">{panda_badge}</g>
<g transform="translate(80 76) scale(1.65)">{mark}</g>
<text x="148" y="118" fill="#f4f1ea" font-family="{font}" font-size="44" font-weight="700" letter-spacing="-1.6">Weavon</text>
<text font-family="{font}" font-size="64" font-weight="700" letter-spacing="-2.4" fill="#f4f1ea"><tspan x="76" y="274">The fast document</tspan><tspan x="76" y="348">toolchain <tspan fill="#22c3b2">in Rust.</tspan></tspan></text>
<text x="80" y="454" fill="#aeaba4" font-family="{font}" font-size="27" font-weight="500">Up to 46x faster than Pandoc · PDF, diff, lint, chunks</text>
<text x="80" y="544" fill="#9f9c95" font-family="{font}" font-size="23">MIT or Apache-2.0 · 9.38 MB binary · weavon.github.io/weavon</text>
</svg>
"""


# --------------------------------------------------------------------------
# HTML helpers


def inline(text: str) -> str:
    """Escapes text and turns `code` spans into <code> elements."""
    parts = text.split("`")
    if len(parts) % 2 == 0:
        raise SystemExit(f"unbalanced backticks: {text}")
    return "".join(code_span(part) if index % 2 else escape(part, quote=False) for index, part in enumerate(parts))


def code_span(text: str) -> str:
    """Short code stays on one line. Long code, such as a full command, may wrap."""
    klass = ' class="long"' if len(text) > 28 else ""
    return f"<code{klass}>{escape(text)}</code>"


def code_paths(text: str) -> str:
    """Escapes text and shows file paths, such as `crates/a/b.rs`, as code."""
    parts = re.split(r"(\S*[A-Za-z]/[A-Za-z0-9_.-]*[A-Za-z0-9_-])", text)
    return "".join(f"<code>{escape(part)}</code>" if index % 2 else escape(part, quote=False) for index, part in enumerate(parts))


def plain(text: str) -> str:
    return text.replace("`", "")


def code_block(text: str, label: str | None = None) -> str:
    aria = f' aria-label="{escape(label)}"' if label else ""
    return f'<pre{aria}><code>{escape(text.strip(), quote=False)}</code></pre>'


def canonical(page: str) -> str:
    return ORIGIN if page == "index.html" else f"{ORIGIN}{page}"


def json_ld(graph: list[dict]) -> str:
    payload = {"@context": "https://schema.org", "@graph": graph}
    text = json.dumps(payload, indent=2, ensure_ascii=False).replace("</", "<\\/")
    return f'<script type="application/ld+json">\n{text}\n</script>'


THEME_SCRIPT = (
    "<script>(function(){var t=null;try{t=localStorage.getItem(\"weavon-theme\")}catch(e){}"
    "if(t!==\"light\"&&t!==\"dark\"){t=window.matchMedia&&matchMedia(\"(prefers-color-scheme: light)\").matches?\"light\":\"dark\"}"
    "var r=document.documentElement;r.setAttribute(\"data-theme\",t);r.classList.add(\"js\")})();</script>"
)

ICON_REPO = icons.icon("github")
ICON_MOON = icons.icon("moon", "icon theme-moon")
ICON_SUN = icons.icon("sun", "icon theme-sun")
ICON_COPY = icons.icon("copy", "icon icon-copy")
ICON_CHECK = icons.icon("check", "icon icon-check")


INSTALL_ICONS = {"unix": "terminal", "pandoc": "link", "windows": "windows", "cargo": "package", "brew": "package"}


def install_widget(widget_id: str, tabs: list[tuple], *, hero_peek: bool = False) -> str:
    """Returns the tabbed install commands. `index.js` selects the tab of the visitor's system."""
    buttons, panels = [], []
    for index, (key, label, code, note, system) in enumerate(tabs):
        selected = "true" if index == 0 else "false"
        os_attr = f' data-os="{system}"' if system else ""
        buttons.append(
            f'<button type="button" role="tab" id="{widget_id}-tab-{key}" aria-controls="{widget_id}-{key}" aria-selected="{selected}"{os_attr}>'
            f'{escape(label)}</button>'
        )
        note_html = f'<p class="panel-note">{inline(note)}</p>' if note and not hero_peek else ""
        prompt = "PS&gt; " if key == "windows" else "$ "
        panels.append(
            f'<div role="tabpanel" class="install-panel" id="{widget_id}-{key}" aria-labelledby="{widget_id}-tab-{key}">'
            f'<p class="panel-label">{escape(label)}</p>'
            f'<div class="command install-cmd"><pre class="term-panel"><span class="term-prompt" aria-hidden="true">{prompt}</span><code>{escape(code.strip(), quote=False)}</code></pre>'
            f'<button type="button" class="copy-button copy-btn" data-copy aria-label="Copy the {escape(label)} command">{ICON_COPY}{ICON_CHECK}<span class="visually-hidden copy-label">Copy</span></button></div>'
            f"{note_html}</div>"
        )
    peek_art = panda_fx("coding", "panda--peek", PANDA_CODING_FX) if hero_peek else ""
    klass = "install-widget install" if hero_peek else "install-widget"
    return (
        f'<div class="{klass}" id="{widget_id}" data-install>'
        f'{peek_art}'
        f'<div class="seg tab-list" role="tablist" aria-label="Install method">{"".join(buttons)}</div>'
        f'{"".join(panels)}</div>'
    )


def header(page: str) -> str:
    links = []
    for href, label, target in NAV:
        current = ' aria-current="page"' if target == page else ""
        extra = ' class="opt-overview"' if target == "index.html" else ""
        links.append(f'<a href="{href}"{extra}{current}>{label}</a>')
    return f"""<a class="skip-link" href="#main">Skip to content</a>
<div class="page-loader" aria-hidden="true"></div>
<div class="scroll-progress" aria-hidden="true"></div>
<header class="topbar site-header">
<div class="topbar-inner">
<a class="brand" href="./" aria-label="Weavon home">{INLINE_MARK}<span>Weavon</span></a>
<nav class="nav site-nav" aria-label="Main">{"".join(links)}</nav>
<div class="topbar-actions">
<a class="icon-btn" href="{REPO}" aria-label="Weavon source code on GitHub">{ICON_REPO}</a>
<button class="theme-toggle theme-switch" type="button" role="switch" aria-checked="true" aria-label="Dark theme is on" data-theme-switch><span class="theme-knob" aria-hidden="true"></span>{ICON_MOON}{ICON_SUN}</button>
</div>
</div>
</header>"""


def footer() -> str:
    primary = "".join(f'<a href="{escape(href)}">{escape(label)}</a>' for href, label in FOOTER_PRIMARY)
    more = "".join(f'<a href="{escape(href)}">{escape(label)}</a>' for href, label in FOOTER_MORE)
    return f"""<footer class="footer site-footer">
<div class="container footer-inner">
<p class="brand brand-sm">{INLINE_MARK}<span>Weavon</span></p>
<nav class="footer-nav" aria-label="Footer">{primary}</nav>
<details class="footer-more fold">
<summary>Guides and feeds</summary>
<nav class="footer-more-nav" aria-label="Guides and feeds">{more}</nav>
</details>
</div>
<div class="container footer-legal">
<span>Weavon {D.WEAVON_VERSION}. MIT or Apache-2.0. Not affiliated with the Pandoc project.</span>
</div>
</footer>"""


def head(page: str, title: str, description: str, og_type: str, graph: list[dict] | None, scripts: list[str], robots: str = "index,follow,max-image-preview:large,max-snippet:-1", base: str | None = None) -> str:
    url = canonical(page)
    title, description = fill(title), fill(description)
    base_tag = f'<base href="{base}">\n' if base else ""
    module_tags = "\n".join(f'<script type="module" src="./{name}"></script>' for name in ["app.js", *scripts])
    ld = f"\n{json_ld(graph)}" if graph else ""
    t, d = escape(title), escape(description)
    return f"""<!doctype html>
<html lang="en" data-theme="dark">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
{base_tag}<title>{t}</title>
<meta name="description" content="{d}">
<meta name="robots" content="{robots}">
<meta name="color-scheme" content="dark light">
<meta name="theme-color" content="#0e0e0f" media="(prefers-color-scheme: dark)">
<meta name="theme-color" content="#f7f5f0" media="(prefers-color-scheme: light)">
<link rel="canonical" href="{url}">
<link rel="alternate" type="text/markdown" href="{SITE_URL}/llms.txt" title="LLMs.txt">
<link rel="alternate" type="text/markdown" href="{SITE_URL}/llms-full.txt" title="LLMs full reference">
<link rel="alternate" type="application/json" href="./data/facts.json" title="Weavon facts">
<link rel="alternate" type="application/atom+xml" href="./feed.xml" title="Weavon releases">
<link rel="manifest" href="./manifest.webmanifest">
<link rel="icon" type="image/svg+xml" href="./assets/favicon.svg">
<link rel="stylesheet" href="./styles.css">
<meta property="og:site_name" content="Weavon">
<meta property="og:type" content="{og_type}">
<meta property="og:title" content="{t}">
<meta property="og:description" content="{d}">
<meta property="og:url" content="{url}">
<meta property="og:image" content="{OG_IMAGE}">
<meta property="og:image:type" content="image/png">
<meta property="og:image:width" content="1200">
<meta property="og:image:height" content="630">
<meta property="og:image:alt" content="{escape(OG_ALT)}">
<meta property="og:locale" content="en_US">
<meta name="twitter:card" content="summary_large_image">
<meta name="twitter:title" content="{t}">
<meta name="twitter:description" content="{d}">
<meta name="twitter:image" content="{OG_IMAGE}">
<meta name="twitter:image:alt" content="{escape(OG_ALT)}">
{THEME_SCRIPT}{ld}
{module_tags}
</head>"""


TOOL_PAGES = {"playground.html", "dashboard.html"}


def page_html(page: str, spec: dict, main: str, graph: list[dict]) -> str:
    return (
        head(page, spec["title"], spec["description"], spec.get("og_type", "article"), graph, spec.get("scripts", []))
        + "\n<body>\n"
        + header(page)
        + f'\n<main id="main">\n{main}\n</main>\n'
        + footer()
        + "\n</body>\n</html>\n"
    )


def faq_html(faqs: list[tuple[str, str]], title: str = "Common questions") -> str:
    items = "\n".join(
        f'<details class="faq-item"><summary>{inline(fill(question))}</summary>'
        f'<div class="faq-answer"><div class="faq-inner"><p>{inline(fill(answer))}</p></div></div></details>'
        for question, answer in faqs
    )
    return f'<section class="band" id="faq" aria-labelledby="faq-title">\n<h2 class="band-title" id="faq-title" data-reveal>{title}</h2>\n<div class="faq-list faq" data-stagger>\n{items}\n</div>\n</section>'


def steps_html(steps: list[dict]) -> str:
    items = []
    for step in steps:
        code = code_block(step["code"]) if step.get("code") else ""
        text = step.get("short", step["text"])
        items.append(f'<li id="{step["id"]}"><h3>{inline(step["name"])}</h3><p>{inline(text)}</p>{code}</li>')
    return '<ol class="steps">\n' + "\n".join(items) + "\n</ol>"


# --------------------------------------------------------------------------
# JSON-LD


ORG_ID = f"{ORIGIN}#organization"
SITE_ID = f"{ORIGIN}#website"
SOFTWARE_ID = f"{ORIGIN}#software"


def organization() -> dict:
    return {
        "@type": "Organization",
        "@id": ORG_ID,
        "name": "Weavon",
        "url": ORIGIN,
        "logo": f"{ORIGIN}assets/weavon-mark.svg",
        "sameAs": [REPO],
    }


def website() -> dict:
    return {
        "@type": "WebSite",
        "@id": SITE_ID,
        "name": "Weavon",
        "url": ORIGIN,
        "description": site_copy.INDEX["description"],
        "inLanguage": "en",
        "publisher": {"@id": ORG_ID},
    }


def software() -> dict:
    return {
        "@type": "SoftwareApplication",
        "@id": SOFTWARE_ID,
        "name": "Weavon",
        "url": ORIGIN,
        "description": "A document converter in Rust that is compatible with Pandoc 3.13. It reads and writes the same formats and accepts the same options.",
        "applicationCategory": "DeveloperApplication",
        "operatingSystem": "macOS, Linux, Windows",
        "softwareVersion": D.WEAVON_VERSION,
        "programmingLanguage": "Rust",
        "license": LICENSES,
        "downloadUrl": RELEASES,
        "installUrl": f"{ORIGIN}install.html",
        "codeRepository": REPO,
        "isAccessibleForFree": True,
        "offers": {"@type": "Offer", "price": "0", "priceCurrency": "USD"},
        "publisher": {"@id": ORG_ID},
        "featureList": [
            "Pandoc 3.13 compatible command line (compat mode)",
            "52 input formats and 77 output formats",
            "194 of 194 Pandoc 3.13 built-in syntax highlighting languages",
            "Lua 5.4 filters, custom readers, and custom writers",
            "Embedded PDF 1.7 engine with no TeX installation",
            "Semantic diff with Word tracked changes",
            "JSON Lines chunks for retrieval-augmented generation",
            "Lint with SARIF 2.1.0 output",
            "WebAssembly module (1.86 MiB gzipped core, 2.04 MiB with PDF) for browsers and Node.js",
        ],
        "sameAs": [REPO],
    }


def breadcrumbs(page: str, name: str) -> dict:
    return {
        "@type": "BreadcrumbList",
        "itemListElement": [
            {"@type": "ListItem", "position": 1, "name": "Overview", "item": ORIGIN},
            {"@type": "ListItem", "position": 2, "name": name, "item": canonical(page)},
        ],
    }


def faq_page(page: str, faqs: list[tuple[str, str]]) -> dict:
    return {
        "@type": "FAQPage",
        "@id": f"{canonical(page)}#faq",
        "mainEntity": [
            {"@type": "Question", "name": plain(fill(q)), "acceptedAnswer": {"@type": "Answer", "text": plain(fill(a))}} for q, a in faqs
        ],
    }


def tech_article(page: str, spec: dict) -> dict:
    return {
        "@type": "TechArticle",
        "@id": f"{canonical(page)}#article",
        "headline": fill(spec["title"]),
        "description": fill(spec["description"]),
        "url": canonical(page),
        "mainEntityOfPage": canonical(page),
        "inLanguage": "en",
        "datePublished": D.SITE_DATE,
        "dateModified": D.SITE_DATE,
        "author": {"@id": ORG_ID},
        "publisher": {"@id": ORG_ID},
        "isPartOf": {"@id": SITE_ID},
        "about": {"@id": SOFTWARE_ID},
        "mentions": [{"@id": SOFTWARE_ID}],
        "image": OG_IMAGE,
        "speakable": {"@type": "SpeakableSpecification", "cssSelector": ["h1", ".direct-answer"]},
    }


def how_to(page: str, spec: dict) -> dict:
    howto = spec["howto"]
    return {
        "@type": "HowTo",
        "@id": f"{canonical(page)}#howto",
        "name": howto["name"],
        "description": howto["description"],
        "totalTime": howto["time"],
        "tool": [{"@type": "HowToTool", "name": name} for name in howto["tools"]],
        "step": [
            {"@type": "HowToStep", "position": index, "name": plain(step["name"]), "text": plain(step["text"]), "url": f"{canonical(page)}#{step['id']}"}
            for index, step in enumerate(howto["steps"], start=1)
        ],
    }


def dataset(page: str, name: str, description: str, files: list[str], measured: list[str]) -> dict:
    return {
        "@type": "Dataset",
        "@id": f"{canonical(page)}#dataset",
        "name": name,
        "description": description,
        "url": canonical(page),
        "license": LICENSES,
        "isAccessibleForFree": True,
        "creator": {"@id": ORG_ID},
        "publisher": {"@id": ORG_ID},
        "dateModified": D.SITE_DATE,
        "version": D.WEAVON_VERSION,
        "keywords": ["Pandoc", "Weavon", "document conversion", "benchmark", "compatibility"],
        "variableMeasured": measured,
        "distribution": [
            {"@type": "DataDownload", "encodingFormat": "application/json", "contentUrl": f"{ORIGIN}{path}"} for path in files
        ],
        "isBasedOn": REPO,
    }


def item_list(page: str, name: str, items: list[tuple[str, str]]) -> dict:
    return {
        "@type": "ItemList",
        "@id": f"{canonical(page)}#list",
        "name": name,
        "itemListElement": [
            {"@type": "ListItem", "position": index, "name": label, "url": url}
            for index, (label, url) in enumerate(items, start=1)
        ],
    }


# --------------------------------------------------------------------------
# Pages


def article_main(spec: dict, body: str) -> str:
    faqs = faq_html(spec["faqs"]) if spec.get("faqs") else ""
    if "widget" in spec:
        # The install page: the commands come first, and the panda peeks over them.
        return f"""<div class="wrap">
<header class="page-head install-head">
<h1>{spec["h1"]}</h1>
<p class="direct-answer">{inline(fill(spec["answer"]))}</p>
<div class="install-stage">{peek()}{install_widget("install-widget", spec["widget"])}</div>
</header>
<div class="article">
{body}
{faqs}
</div>
</div>"""
    art = f'<div class="page-art">{panda(spec["art"])}</div>' if spec.get("art") else ""
    klass = "page-head has-art" if art else "page-head"
    return f"""<div class="wrap">
<header class="{klass}">
<div class="page-head-copy">
<h1>{spec["h1"]}</h1>
<p class="direct-answer">{inline(fill(spec["answer"]))}</p>
</div>
{art}
</header>
<div class="article">
{body}
{faqs}
</div>
</div>"""


def render_article(page: str, spec: dict) -> str:
    body = fill(spec.get("body", ""))
    if "howto" in spec:
        body = body.replace("<!--steps-->", steps_html(spec["howto"]["steps"]))
    graph: list[dict] = []
    for kind in spec["graph"]:
        if kind == "TechArticle":
            graph.append(tech_article(page, spec))
        elif kind == "HowTo":
            graph.append(how_to(page, spec))
        elif kind == "BreadcrumbList":
            graph.append(breadcrumbs(page, spec["crumb"]))
        elif kind == "FAQPage":
            graph.append(faq_page(page, spec["faqs"]))
        elif kind == "SoftwareApplication":
            graph.append(spec["software"])
        elif kind == "Dataset":
            graph.append(spec["dataset"])
        elif kind == "WebApplication":
            graph.append(spec["webapp"])
        elif kind == "ItemList":
            graph.append(
                item_list(
                    page,
                    "Document converters compared with Pandoc 3.13",
                    [
                        ("Weavon", ORIGIN),
                        ("Pandoc 3.13", "https://pandoc.org/"),
                        ("Carta", "https://github.com/mfkrause/carta"),
                        ("ferrodoc", "https://github.com/alexgaoth/ferrodoc"),
                    ],
                )
            )
        else:
            raise SystemExit(f"unknown graph type {kind}")
    main = spec["main"] if "main" in spec else article_main(spec, body)
    return page_html(page, spec, main, graph)


def bars_html(rows: list[tuple]) -> str:
    items = []
    for name, weavon, pandoc, *_ in rows:
        share = weavon / pandoc
        items.append(
            f'<li class="bar-row"><span class="bar-name">{escape(name)}</span><div class="bar-pair">'
            f'<div class="bar bar-weavon"><span class="bar-track"><span class="bar-fill" style="--w:{share:.3f}"></span></span>'
            f'<span class="bar-value">{fmt_ms(weavon)}</span></div>'
            f'<div class="bar bar-pandoc"><span class="bar-track"><span class="bar-fill" style="--w:1"></span></span>'
            f'<span class="bar-value">{fmt_ms(pandoc)}</span></div></div></li>'
        )
    legend = '<ul class="legend"><li class="legend-weavon">Weavon</li><li>Pandoc 3.13</li></ul>'
    return legend + '\n<ul class="bars" data-reveal>\n' + "\n".join(items) + "\n</ul>"


def table(table_id: str, caption: str, headers: list[tuple[str, bool]], rows: list[list[str]], attrs: str = "") -> str:
    num_class = ' class="num"'
    head_cells = "".join(f'<th scope="col"{num_class if num else ""}>{escape(h)}</th>' for h, num in headers)
    body_rows = []
    for row in rows:
        cells = []
        for index, (cell, (_, num)) in enumerate(zip(row, headers)):
            klass = ' class="num"' if num else ""
            tag = "th" if index == 0 else "td"
            scope = ' scope="row"' if index == 0 else ""
            cells.append(f"<{tag}{scope}{klass}>{cell}</{tag}>")
        body_rows.append("<tr>" + "".join(cells) + "</tr>")
    return (
        f'<div class="table-scroll"><table id="{table_id}"{attrs}><caption>{caption}</caption>'
        f"<thead><tr>{head_cells}</tr></thead><tbody>" + "".join(body_rows) + "</tbody></table></div>"
    )


def competitor_rows(data: dict) -> list[list[str]]:
    rows = []
    for case in data["competitors"]["cases"]:
        cells = [f'{escape(case["name"])}, {escape(case["inputSize"])}']
        for tool in data["competitors"]["tools"]:
            result = case["results"][tool["key"]]
            if not result["supported"]:
                cells.append("Not run")
                continue
            parity = "reference" if tool["key"] == "pandoc" else ("same bytes" if result["byteEqual"] else "differs")
            cells.append(f'{fmt_ms(result["fastestWallMs"])}, {result["peakRssMiB"]:g} MiB, {parity}')
        rows.append(cells)
    return rows


def benchmarks_body(data: dict) -> str:
    wall = data["wallTime"]["rows"]
    wall_rows = [
        [escape(r["name"]), fmt_ms(r["weavonMs"]), fmt_ms(r["pandocMs"]), f'{r["speedup"]:.1f}x', f'{r["weavonPeakRssMiB"]:.1f} MiB', f'{r["pandocPeakRssMiB"]:.1f} MiB']
        for r in wall
    ]
    size_rows = [[escape(r["name"]), fmt_int(r["bytes"]), f'{r["mib"]:.2f}'] for r in data["binarySize"]]
    proc_rows = [[escape(r["name"]), fmt_ms(r["inProcessMs"]), fmt_ms(r["commandLineMs"])] for r in data["inProcess"]]
    wasm_rows = [[escape(r["name"]), fmt_int(r["rawBytes"]), fmt_int(r["gzipBytes"])] for r in data["wasm"]]
    rel = data["release"]
    summary_rows = [[escape(r["name"]), r["weavon"], r["pandoc"], r["ratio"]] for r in rel["summary"]]
    conv_rows = [
        [
            f'<code>{r["name"]}</code>', fmt_int(r["inputBytes"]), f'{r["weavonMedianCpuMs"]:.2f}', f'{r["pandocMedianCpuMs"]:.2f}',
            r["ratio"], r["weavonPeakMiB"], r["pandocPeakMiB"], "Yes" if r["equalOutput"] else "No",
        ]
        for r in rel["conversions"]
    ]
    corpus_rows = [
        [escape(r["mode"]), str(r["jobs"]), r["program"], f'{r["cpuSeconds"]:.2f}', f'{r["wallSeconds"]:.2f}', f'{r["documentsPerSecond"]:.2f}', f'{r["maxPeakMiB"]:.1f}', r["equalOutputs"]]
        for r in rel["corpus"]
    ]
    comp = data["competitors"]
    comp_headers = [("Conversion", False)] + [(f'{t["name"]} {t["version"]}', False) for t in comp["tools"]]
    m = data["wallTime"]["method"]
    rm = rel["method"]
    cm = comp["method"]
    notes = "".join(f"<li>{inline(note)}</li>" for note in rel["notes"])
    comp_notes = "".join(f"<li>{inline(note)}</li>" for note in comp["notes"])
    sizes = {r["name"]: r for r in data["binarySize"]}
    weavon_size = data["binarySize"][0]
    wasm_core = data["wasm"][0]
    wasm_pdf = data["wasm"][1]
    tiles = site_copy._tiles([
        ("size", f'{weavon_size["bytes"] / 1e6:.2f} MB', "Weavon stripped binary (9.43 MB before strip)"),
        ("package", f'{sizes["Pandoc 3.13 release binary"]["mib"]:.1f} MiB', "Pandoc program"),
        ("globe", f'{wasm_core["gzipBytes"] / 2**20:.2f} MiB', "Core browser bundle, gzipped"),
        ("pdf", f'{wasm_pdf["gzipBytes"] / 2**20:.2f} MiB', "Browser bundle with PDF, gzipped"),
    ])
    return f"""<section id="compare" aria-labelledby="compare-title">
<h2 id="compare-title">Weavon, Carta, ferrodoc, and Pandoc on one computer</h2>
<p class="prose">Weavon was faster and used less peak memory than Carta 0.0.16 in all [[cases]] cases and ferrodoc 1.0.1 in all [[ferrodoc_ran]] supported cases, while matching Pandoc 3.13 byte for byte.</p>
<!--compare-->
<div class="svg-charts is-wide">
<!--svg-efficiency-->
<!--svg-coverage-->
</div>
<details class="fold"><summary>Full table and method</summary>
<p class="prose">All four programs ran in one quiet session on the same Apple M1, and each output was compared with Pandoc byte for byte. Carta matched Pandoc in [[carta_equal]] cases, and ferrodoc 1.0.1 in [[ferrodoc_equal]].</p>
{table("bench-competitors", f"Fastest wall time, peak RSS, and parity with Pandoc 3.13 on {escape(cm['date'])}.", comp_headers, competitor_rows(data))}
<ul class="prose small muted">{comp_notes}<li>{escape(cm["runner"])} {escape(cm["load"])}</li><li>{escape(cm["binaries"])}</li></ul>
</details>
</section>
<section id="wall-time" aria-labelledby="wall-time-title">
<h2 id="wall-time-title">Wall time on 1 MB documents</h2>
<p class="prose">Weavon is [[speed_span]] faster than Pandoc 3.13 across 21 interleaved runs on a quiet Apple M1, with process start included.</p>
<!--svg-speedup-->
{bars_html(D.WALL_ROWS)}
<details class="fold"><summary>Table and method</summary>
{table("bench-wall", f"Wall time and peak memory on {escape(m['date'])}. Peak RSS includes the shared libraries on macOS.", [("Conversion", False), ("Weavon", True), ("Pandoc 3.13", True), ("Speedup", True), ("Weavon peak RSS", True), ("Pandoc peak RSS", True)], wall_rows)}
<ul class="prose small muted"><li>The computer is a {escape(m["machine"])}, with {escape(m["os"])}.</li><li>{escape(m["weavonBuild"])}</li><li>The Pandoc program is {escape(m["pandoc"])}.</li><li>{inline(m["runs"])}</li><li>{inline(m["binaryLocation"])} {inline(m["output"])}</li><li>Cold start (--version) takes 2.65 ms minimum (2.85 ms median) and 2.5 MiB RSS, beating Carta 0.0.16 (2.74 ms, 3.4 MiB) and Pandoc 3.13 (29.94 ms, 36.7 MiB).</li></ul>
</details>
</section>
<section id="size" aria-labelledby="size-title">
<h2 id="size-title">Program and bundle size</h2>
{tiles}
<details class="fold"><summary>Exact sizes</summary>
{table("bench-size", "Size of the stripped ARM64 program.", [("Build", False), ("Bytes", True), ("MiB", True)], size_rows)}
<p class="prose">The embedded data, including all 194 syntax definitions, CSL styles, locales, and templates, is compressed inside the program and unpacked on first use. The dist CLI and the published Docker image set panic abort (exit code 62 on internal error), dist-lib keeps panic unwind for the C ABI, Python bindings, and source-built Docker images, and Node bindings run the dist WebAssembly module.</p>
{table("bench-wasm", "WebAssembly bundles (core Markdown and HTML, plus PDF), measured on 2026-12-02.", [("Bundle", False), ("Raw bytes", True), ("gzip -9 bytes", True)], wasm_rows)}
<p class="prose">In Node.js v22.23.2, the dist WebAssembly core bundle converts 100 KB Markdown to HTML in 9.62 ms and 100 KB CommonMark to HTML in 6.48 ms, while adding the pdf feature gives 2.04 MiB gzipped.</p>
</details>
</section>
<section id="in-process" aria-labelledby="in-process-title">
<h2 id="in-process-title">Conversion in one process</h2>
<p class="prose">Paired library calls of <code>weavon::pipeline::convert_bytes</code> from 2026-12-01 show about 9 ms of process-start and file-read overhead avoided in process.</p>
{table("bench-process", "Median of 15 paired library calls and command-line runs on 1 MB inputs (2026-12-01 baseline).", [("Conversion", False), ("In one process", True), ("Command line", True)], proc_rows)}
</section>
<section id="release" aria-labelledby="release-title">
<h2 id="release-title">Release 0.1.0 measurement in CPU time</h2>
<p class="prose">CPU time is the user time plus the system time, and it changes less than wall time on a busy machine.</p>
{table("bench-release-summary", f"Release 0.1.0 summary, {escape(rm['date'])}.", [("Measurement", False), ("Weavon", True), ("Pandoc", True), ("Weavon to Pandoc ratio", True)], summary_rows)}
<details class="fold"><summary>Each benchmark and the corpus</summary>
<p class="prose">{escape(rm["load"])} Each benchmark has at least 15 timed runs of each program in alternating order. The input <code>doc-xN</code> repeats one Markdown section N times, and the tool reports a ratio with its 95% confidence interval only when the two outputs are equal.</p>
{table("bench-release", "Release 0.1.0 conversion benchmarks, with CPU time in ms and peak memory in MiB.", [("Benchmark", False), ("Input bytes", True), ("Weavon median CPU", True), ("Pandoc median CPU", True), ("Weavon to Pandoc ratio (95% CI)", True), ("Weavon peak MiB, median and max", True), ("Pandoc peak MiB, median and max", True), ("Equal output", False)], conv_rows)}
<ul class="prose small muted">{notes}</ul>
{table("bench-corpus", "The real-document corpus of 230 documents and 3 output formats, with 690 conversions in each pass.", [("Mode", False), ("Jobs", True), ("Program", False), ("CPU seconds", True), ("Elapsed wall seconds", True), ("Documents per second", True), ("Max peak MiB", True), ("Equal outputs", True)], corpus_rows)}
<p class="prose small muted">{escape(rel["corpusNote"])}</p>
</details>
</section>
<section id="method" aria-labelledby="method-title">
<h2 id="method-title">Run the benchmarks yourself</h2>
<p class="prose"><code>docs/BENCHMARKS.md</code> has the commands, the statistics, and the raw data.</p>
{code_block('''python3 tools/bench/make_inputs.py --oracle "$WEAVON_ORACLE_PANDOC" --out-dir BENCH/inputs
cp benchmarks/launch.toml BENCH/launch.toml
cargo build --profile dist -p weavon-cli
env -u GHCRTS python3 tools/bench/run.py --program target/dist/weavon \\
  --compare "$WEAVON_ORACLE_PANDOC" --expect-equal --runs 15 --max-runs 30 \\
  --benchmarks BENCH/launch.toml --out benchmarks/results/0.1.0-macos-arm64.json''', "Benchmark commands")}
<noscript><p class="noscript-note">Every chart and table on this page is static HTML. JavaScript only adds the metric tabs and the theme switch.</p></noscript>
</section>"""


def dashboard_body(latest: dict) -> str:
    s = latest["summary"]

    def figure(label: str, value: str) -> str:
        return f"<div><dt>{escape(label)}</dt><dd>{value}</dd></div>"

    def ratio(c: dict, key: str = "passing") -> str:
        return f'{fmt_int(c[key])} of {fmt_int(c["total"])}'

    figures = "".join(
        [
            figure("Conformance units", ratio(s["conformance"])),
            figure("Input formats", ratio(s["inputFormats"])),
            figure("Output formats", ratio(s["outputFormats"])),
            figure("Extensions", ratio(s["extensions"])),
            figure("Options", ratio(s["options"])),
            figure("Pandoc test suite", ratio(s["pandocTestSuite"])),
            figure("Real documents", ratio(s["corpus"])),
            figure("Server matrix units", f'{fmt_int(s["server"]["matrixEqual"])} of {fmt_int(s["server"]["matrixTotal"])}'),
            figure("Lua API names", f'{s["lua"]["equal"]} of {s["lua"]["total"]}'),
        ]
    )

    def checks(entry: dict) -> str:
        if not entry["checks"]:
            return code_paths(entry.get("reason", ""))
        text = ", ".join(f'{c["kind"].replace("_", " ")} {fmt_int(c["passing"])} of {fmt_int(c["total"])}' for c in entry["checks"])
        return escape(text)

    def section(key: str, title: str, caption: str) -> str:
        rows = latest[key]
        body = []
        for entry in rows:
            slug, label = STATUS[entry["status"]]
            body.append(
                f'<tr data-status="{slug}"><th scope="row"><code>{escape(entry["name"])}</code></th>'
                f'<td class="status status-{slug}">{label}</td><td>{checks(entry)}</td></tr>'
            )
        c = s[key]
        detail = f'{c["passing"]} pass, {c["partial"]} partial, {c["failing"]} fail, {c["notApplicable"]} not applicable.'
        return (
            f'<section id="{key}" aria-labelledby="{key}-title"><h2 id="{key}-title">{title}</h2>'
            f'<p class="prose muted">{detail}</p>'
            f'<div class="table-scroll"><table id="table-{key}" data-filterable><caption>{caption}</caption>'
            '<thead><tr><th scope="col">Name</th><th scope="col">Status</th><th scope="col">Units equal to Pandoc 3.13</th></tr></thead>'
            f'<tbody>{"".join(body)}</tbody></table></div></section>'
        )

    server = s["server"]
    server_rows = "".join(
        f'<li><code>{g["id"]}</code> covers {g["units"]} {"unit" if g["units"] == 1 else "units"}. {escape(g["reason"])}</li>'
        for g in server["deliberateGroups"]
    )
    diff_rows = [[inline(a), inline(b), inline(c)] for a, b, c in D.DIFFERENCES]
    return f"""<section id="summary" aria-labelledby="summary-title">
<h2 id="summary-title">Summary</h2>
<!--rings-->
<dl class="summary-figures">{figures}</dl>
<p class="prose muted small">Measured for Weavon {latest["measuredRelease"]} on {latest["measuredDate"]}. Equal means the same output, the same warnings, and the same exit code. The data is in <a href="./data/latest.json">latest.json</a>, and its schema is in <a href="./data/dashboard.schema.json">dashboard.schema.json</a>.</p>
</section>
<section id="filter" aria-labelledby="filter-title">
<h2 id="filter-title">Filter the tables</h2>
<div class="filters">
<label class="field"><span>Name or text</span><input id="filter-text" type="search" placeholder="docx" autocomplete="off"></label>
<label class="field"><span>Status</span><select id="filter-status"><option value="all">All</option><option value="pass">Pass</option><option value="partial">Partial</option><option value="na">Not applicable</option></select></label>
<p id="filter-count" class="filter-count" aria-live="polite"></p>
</div>
<noscript><p class="noscript-note">The filter needs JavaScript. All tables below are complete static HTML.</p></noscript>
</section>
{section("inputFormats", "Input formats", "Readers of Pandoc 3.13 and their parity units.")}
{section("outputFormats", "Output formats", "Writers of Pandoc 3.13 and their parity units.")}
{section("extensions", "Extensions", "Pandoc 3.13 extensions and their parity units.")}
{section("options", "Options", "Command-line options and their parity units.")}
<section id="deliberate" aria-labelledby="deliberate-title">
<h2 id="deliberate-title">Deliberate differences</h2>
<p class="prose">{D.CONFORMANCE["deliberate"]} conformance units differ on purpose, and {D.CONFORMANCE["regressions"]} units regress. Each deliberate unit has a GPL data part or an oracle crash. For example, the 4 shell completion units differ because the Pandoc scripts are GPL text, so Weavon writes its own.</p>
<p class="prose">The full server matrix has {fmt_int(server["matrixEqual"])} of {fmt_int(server["matrixTotal"])} equal units. The {server["deliberate"]} other units are deliberate, and they fall into three groups.</p>
<ul class="prose">{server_rows}</ul>
{table("table-differences", "Differences that a user can see, and what to do.", [("Area", False), ("Difference", False), ("What to do", False)], diff_rows)}
</section>"""


def playground_main() -> str:
    tabs = [("convert", "Convert"), ("diff", "Diff"), ("chunk", "Chunk"), ("lint", "Lint"), ("sniff", "Sniff")]
    tab_html = "".join(
        f'<button type="button" role="tab" id="pg-tab-{key}" data-mode="{key}" aria-controls="pg-opt-{key}" aria-selected="{"true" if index == 0 else "false"}">{label}</button>'
        for index, (key, label) in enumerate(tabs)
    )
    return f"""<div class="wrap">
<header class="tool-head">
<div class="tool-head-copy">
<h1>{site_copy.PLAYGROUND["h1"]}</h1>
<p class="direct-answer">{inline(site_copy.PLAYGROUND["answer"])}</p>
</div>
{panda("coding", "tool-panda")}
</header>
<noscript><p class="noscript-note">The playground needs JavaScript and WebAssembly. <a href="./install.html">Install Weavon</a> to run the same conversions on the command line, or read the <a href="./dashboard.html">compatibility report</a>.</p></noscript>
<div class="tool" id="playground">
<div class="toolbar">
<div class="tab-list" role="tablist" id="pg-modes" aria-label="Operation">{tab_html}</div>
<label class="field"><span>Example</span><select id="pg-preset"></select></label>
<label class="check"><input id="pg-auto" type="checkbox" checked> Auto-run</label>
<button id="pg-run" class="button" type="button" disabled aria-keyshortcuts="Control+Enter Meta+Enter">Run</button>
<p id="pg-status" class="tool-status" role="status" aria-live="polite">The playground needs JavaScript.</p>
</div>
<div class="options" role="tabpanel" id="pg-opt-convert" aria-labelledby="pg-tab-convert">
<label class="field"><span>From</span><select id="pg-from">
<option value="markdown">Pandoc Markdown</option><option value="commonmark">CommonMark</option><option value="gfm">GitHub Markdown</option><option value="commonmark_x">CommonMark with extensions</option><option value="html">HTML</option><option value="json">Pandoc JSON</option><option value="pdf" data-native="true">PDF (open a file)</option><option value="auto" data-native="true">Detect the format</option>
</select></label>
<label class="field"><span>To</span><select id="pg-to">
<option value="html">HTML (MathML)</option><option value="html-svg" data-native="true">HTML with SVG math</option><option value="markdown">Pandoc Markdown</option><option value="commonmark">CommonMark</option><option value="gfm">GitHub Markdown</option><option value="plain">Plain text</option><option value="json">Pandoc JSON</option><option value="pdf" data-native="true">PDF 1.7</option>
</select></label>
<label class="check"><input id="pg-standalone" type="checkbox"> Standalone</label>
<label class="check"><input id="pg-main" type="checkbox" data-native="true"> Main content only</label>
<label class="check"><input id="pg-compat" type="checkbox"> Pandoc 3.13 compat mode</label>
</div>
<div class="options" role="tabpanel" id="pg-opt-diff" aria-labelledby="pg-tab-diff">
<label class="field"><span>Output</span><select id="pg-diff-to"><option value="html">HTML with ins and del</option><option value="criticmarkup">CriticMarkup</option><option value="markdown">Markdown</option><option value="json">JSON</option><option value="pdf">PDF redline</option></select></label>
</div>
<div class="options" role="tabpanel" id="pg-opt-chunk" aria-labelledby="pg-tab-chunk">
<label class="field"><span>Maximum tokens</span><input id="pg-max-tokens" type="number" min="8" max="8192" value="512"></label>
<label class="field"><span>Overlap tokens</span><input id="pg-overlap" type="number" min="0" max="4096" value="0"></label>
</div>
<div class="options" role="tabpanel" id="pg-opt-lint" aria-labelledby="pg-tab-lint">
<label class="field"><span>Format</span><select id="pg-lint-format"><option value="human">Human</option><option value="sarif">SARIF 2.1.0</option><option value="json">JSON</option></select></label>
</div>
<div class="options" role="tabpanel" id="pg-opt-sniff" aria-labelledby="pg-tab-sniff">
<p class="small muted">Weavon reads the first bytes and names the input format.</p>
</div>
<div class="panes">
<section class="pane" id="pg-pane-single" aria-labelledby="pg-input-title">
<div class="pane-head"><h2 id="pg-input-title">Input</h2>
<div class="pane-actions">
<button type="button" class="pane-button" id="pg-open">Open file</button>
<button type="button" class="pane-button" id="pg-clear">Clear</button>
<input id="pg-file" type="file" accept=".md,.markdown,.html,.htm,.json,.txt,.pdf" hidden>
</div></div>
<div class="drop-zone" data-drop="pg-input"><textarea id="pg-input" class="code" spellcheck="false" aria-labelledby="pg-input-title" aria-describedby="pg-drop-hint"></textarea>
<p class="drop-hint" id="pg-drop-hint">Drop a Markdown, HTML, JSON, text, or PDF file here.</p></div>
</section>
<section class="pane" id="pg-pane-pair" aria-labelledby="pg-pair-title" hidden>
<div class="pane-head"><h2 id="pg-pair-title">Old and new</h2></div>
<div class="pane-split">
<div class="drop-zone" data-drop="pg-old"><textarea id="pg-old" class="code" spellcheck="false" aria-label="Old document"></textarea></div>
<div class="drop-zone" data-drop="pg-new"><textarea id="pg-new" class="code" spellcheck="false" aria-label="New document"></textarea></div>
</div>
</section>
<section class="pane" id="pg-pane-output" aria-labelledby="pg-output-title">
<div class="pane-head"><h2 id="pg-output-title">Output</h2>
<div class="tab-list" role="tablist" id="pg-views" aria-label="Output view" hidden><button type="button" role="tab" id="pg-view-source" aria-controls="pg-out-source" aria-selected="true">Source</button><button type="button" role="tab" id="pg-view-preview" aria-controls="pg-out-preview" aria-selected="false">Preview</button></div>
<div class="pane-actions">
<button type="button" class="pane-button" id="pg-swap" hidden>Swap</button>
<button type="button" class="pane-button" id="pg-copy" disabled><span class="copy-label">Copy output</span></button>
<a id="pg-download" class="pane-button" download="weavon-output.html" href="#" aria-disabled="true">Download</a>
</div></div>
<div class="output-body">
<div role="tabpanel" id="pg-out-source" aria-labelledby="pg-view-source"><pre><code id="pg-code"></code></pre></div>
<div role="tabpanel" id="pg-out-preview" aria-labelledby="pg-view-preview">
<iframe id="pg-frame-html" title="HTML preview" sandbox="" hidden></iframe>
<iframe id="pg-frame-pdf" title="PDF preview" hidden></iframe>
</div>
</div>
<p class="pane-foot"><span id="pg-meta" class="meta" aria-live="polite"></span></p>
</section>
</div>
<p class="small muted">The module is the <code>weavon-wasm</code> crate with the <code>pdf</code> feature. It reads Markdown, HTML, JSON, and PDF, and it writes these formats and plain text. Other formats need the <a href="./install.html">command line</a>. Press Ctrl+Enter or Command+Enter to run.</p>
</div>
</div>"""


def hero_lines(h1: str) -> str:
    """Wraps each line of the headline, so the lines rise one after the other."""
    return " ".join(
        f'<span class="h1-line" style="--k:{index}"><span>{line.strip()}</span></span>'
        for index, line in enumerate(h1.split("<br>"))
    )


def index_main(spec: dict) -> str:
    return f"""<section class="hero" aria-labelledby="hero-title">
<div class="hero-glow" aria-hidden="true"><span class="glow-a"></span><span class="glow-b"></span></div>
<div class="container hero-inner">
<h1 class="hero-title" id="hero-title">{hero_lines(spec["h1"])}</h1>
<p class="hero-sub">{inline(fill(spec["lede"]))}</p>
<div class="hero-actions">
<a class="btn btn-primary" href="./playground.html">{icons.icon("play", "icon")}<span>Try in browser</span></a>
</div>
{install_widget("install", site_copy.INSTALL_TABS, hero_peek=True)}
<noscript><p class="noscript-note">Each install method is shown in full. JavaScript only adds the tabs and the copy buttons.</p></noscript>
</div>
</section>
{fill(spec["body"])}
<div class="container narrow">
{faq_html(spec["faqs"])}
</div>"""


def render_index() -> str:
    spec = site_copy.INDEX
    graph = [organization(), website(), software(), faq_page("index.html", spec["faqs"])]
    return page_html("index.html", {**spec, "og_type": "website", "scripts": ["index.js"]}, index_main(spec), graph)


def render_benchmarks(data: dict) -> str:
    spec = dict(site_copy.BENCHMARKS)
    spec["body"] = benchmarks_body(data)
    spec["dataset"] = dataset(
        "benchmarks.html",
        "Weavon 0.1.0 benchmarks against Pandoc 3.13",
        "Wall time, CPU time, peak memory, program size, and WebAssembly bundle size of Weavon and Pandoc 3.13 on an Apple M1.",
        [f"data/benchmarks-{D.WEAVON_VERSION}.json"],
        ["wall time", "CPU time", "peak resident set size", "binary size", "gzip bundle size"],
    )
    return render_article("benchmarks.html", spec)


def render_dashboard(latest: dict) -> str:
    spec = dict(site_copy.DASHBOARD)
    spec["body"] = dashboard_body(latest)
    spec["dataset"] = dataset(
        "dashboard.html",
        "Weavon compatibility report for Pandoc 3.13",
        "The parity status of each Pandoc 3.13 input format, output format, extension, and option in Weavon, with conformance, test suite, corpus, and server results.",
        ["data/latest.json"],
        ["conformance units", "input formats", "output formats", "extensions", "options"],
    )
    return render_article("dashboard.html", spec)


def render_playground() -> str:
    spec = dict(site_copy.PLAYGROUND)
    spec["main"] = playground_main()
    spec["webapp"] = {
        "@type": "WebApplication",
        "@id": f"{ORIGIN}playground.html#app",
        "name": "Weavon playground",
        "url": f"{ORIGIN}playground.html",
        "description": spec["description"],
        "applicationCategory": "DeveloperApplication",
        "operatingSystem": "Any",
        "browserRequirements": "Requires JavaScript and WebAssembly.",
        "softwareVersion": D.WEAVON_VERSION,
        "isAccessibleForFree": True,
        "offers": {"@type": "Offer", "price": "0", "priceCurrency": "USD"},
        "publisher": {"@id": ORG_ID},
        "isBasedOn": {"@id": SOFTWARE_ID},
    }
    return render_article("playground.html", spec)


def render_embedded_pdf() -> str:
    spec = dict(site_copy.EMBEDDED_PDF)
    spec["software"] = {
        "@type": "SoftwareApplication",
        "@id": f"{ORIGIN}embedded-pdf.html#engine",
        "name": "Weavon embedded PDF engine",
        "description": "A PDF 1.7 writer in pure Rust inside Weavon. It needs no TeX installation and runs no external program.",
        "applicationCategory": "DeveloperApplication",
        "operatingSystem": "macOS, Linux, Windows",
        "softwareVersion": D.WEAVON_VERSION,
        "license": LICENSES,
        "isAccessibleForFree": True,
        "offers": {"@type": "Offer", "price": "0", "priceCurrency": "USD"},
        "isPartOf": {"@id": SOFTWARE_ID},
        "publisher": {"@id": ORG_ID},
    }
    return render_article("embedded-pdf.html", spec)


def render_404() -> str:
    links = "".join(f'<li><a href="{href}">{label}</a></li>' for href, label in FOOTER_PRIMARY[:5] + FOOTER_MORE[:6])
    copy = site_copy.NOT_FOUND
    main = f"""<div class="container not-found">
<div class="not-found-art">{panda("404")}</div>
<h1>{copy["h1"]}</h1>
<p>{copy["text"]}</p>
<ul class="gl-list">{links}</ul>
</div>"""
    return (
        head("404.html", copy["title"], copy["description"], "website", None, [], robots="noindex,follow", base="/weavon/")
        + "\n<body>\n"
        + header("404.html")
        + f'\n<main id="main">\n{main}\n</main>\n'
        + footer()
        + "\n</body>\n</html>\n"
    )


# --------------------------------------------------------------------------
# Crawler and feed files


PAGES = [
    "index.html",
    "better-pandoc.html",
    "pandoc-replacement.html",
    "faster-pandoc.html",
    "best-pandoc-alternative.html",
    "pandoc-vs-weavon.html",
    "embedded-pdf.html",
    "llm-rag-pipeline.html",
    "markdown-to-pdf-without-latex.html",
    "pandoc-lua-filters-rust.html",
    "docx-diff-tracked-changes.html",
    "pandoc-server-rust.html",
    "pandoc-wasm-browser.html",
    "pandoc-python-node-bindings.html",
    "benchmarks.html",
    "install.html",
    "playground.html",
    "dashboard.html",
]

CRAWLERS = [
    "Googlebot", "Bingbot", "DuckDuckBot", "DuckAssistBot", "Applebot", "Applebot-Extended", "OAI-SearchBot", "GPTBot",
    "ChatGPT-User", "ClaudeBot", "Claude-SearchBot", "Claude-User", "PerplexityBot", "Perplexity-User", "Google-Extended",
    "Meta-ExternalAgent", "Amazonbot", "YouBot", "MistralAI-User", "Cohere-ai", "Bravebot", "KagiBot", "ExaBot",
    "PhindBot", "TavilyBot",
]


def robots_txt() -> str:
    lines = [
        "# Weavon website. All crawlers and AI agents may read every page.",
        f"# Short reference for language models: {ORIGIN}llms.txt",
        f"# Full reference in one file: {ORIGIN}llms-full.txt",
        f"# Release feed: {ORIGIN}feed.xml",
        "",
        "User-agent: *",
        "Allow: /",
        "",
    ]
    for bot in CRAWLERS:
        lines += [f"User-agent: {bot}", "Allow: /", ""]
    lines.append(f"Sitemap: {ORIGIN}sitemap.xml")
    return "\n".join(lines) + "\n"


def sitemap_xml() -> str:
    urls = "".join(
        f"  <url>\n    <loc>{canonical(page)}</loc>\n    <lastmod>{D.SITE_DATE}</lastmod>\n  </url>\n" for page in PAGES
    )
    return f'<?xml version="1.0" encoding="UTF-8"?>\n<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">\n{urls}</urlset>\n'


def feed_xml() -> str:
    t = facts_tokens()
    entry_text = (
        f"Weavon {D.WEAVON_VERSION} is a document converter in Rust that is compatible with Pandoc 3.13. "
        f"{t['units_pass']} of {t['units_total']} conformance units are equal to Pandoc 3.13. "
        f"On 1 MB inputs it is {t['speed_span']} faster in wall time. Install it with one line on macOS, Linux, or Windows."
    )
    site_text = "The Weavon website has a live WebAssembly playground, interactive multi-tool benchmarks, the compatibility report, and developer guides for PDF without LaTeX, Lua filters, Word DOCX diff, HTTP server, WebAssembly, and Python and Node bindings."
    return f"""<?xml version="1.0" encoding="utf-8"?>
<feed xmlns="http://www.w3.org/2005/Atom">
  <title>Weavon releases</title>
  <subtitle>Releases and measurements of Weavon, a Pandoc 3.13 compatible document converter in Rust.</subtitle>
  <id>{ORIGIN}</id>
  <link rel="self" type="application/atom+xml" href="{ORIGIN}feed.xml"/>
  <link rel="alternate" type="text/html" href="{ORIGIN}"/>
  <updated>{D.SITE_DATE}T00:00:00Z</updated>
  <author><name>Weavon</name><uri>{REPO}</uri></author>
  <icon>{ORIGIN}assets/favicon.svg</icon>
  <rights>MIT OR Apache-2.0</rights>
  <entry>
    <title>Weavon {D.WEAVON_VERSION}</title>
    <id>{ORIGIN}#release-{D.WEAVON_VERSION}</id>
    <link rel="alternate" type="text/html" href="{ORIGIN}"/>
    <updated>{D.SITE_DATE}T00:00:00Z</updated>
    <published>{D.MEASURED_DATE}T00:00:00Z</published>
    <summary>{escape(entry_text)}</summary>
  </entry>
  <entry>
    <title>Website, playground, and benchmarks</title>
    <id>{ORIGIN}#site-{D.SITE_DATE}</id>
    <link rel="alternate" type="text/html" href="{ORIGIN}playground.html"/>
    <updated>{D.SITE_DATE}T00:00:00Z</updated>
    <published>{D.SITE_DATE}T00:00:00Z</published>
    <summary>{escape(site_text)}</summary>
  </entry>
</feed>
"""


def manifest() -> str:
    return dump(
        {
            "name": "Weavon",
            "short_name": "Weavon",
            "description": site_copy.INDEX["description"],
            "start_url": "./",
            "scope": "./",
            "display": "standalone",
            "background_color": "#0e0e0f",
            "theme_color": "#0e0e0f",
            "icons": [
                {"src": "./assets/favicon.svg", "sizes": "any", "type": "image/svg+xml", "purpose": "any"},
                {"src": "./assets/weavon-avatar.png", "sizes": "512x512", "type": "image/png", "purpose": "any maskable"},
            ],
        }
    )


# --------------------------------------------------------------------------
# Main


def outputs() -> dict[str, str | bytes]:
    latest = latest_json()
    bench = benchmarks_json()
    files: dict[str, str | bytes] = {
        "index.html": render_index(),
        "benchmarks.html": render_benchmarks(bench),
        "dashboard.html": render_dashboard(latest),
        "playground.html": render_playground(),
        "embedded-pdf.html": render_embedded_pdf(),
        "404.html": render_404(),
    }
    for page, spec in site_copy.ARTICLES.items():
        if page == "install.html":
            spec = {**spec, "widget": site_copy.INSTALL_TABS}
        files[page] = render_article(page, spec)
    files.update(
        {
            "data/latest.json": dump(latest),
            f"data/benchmarks-{D.WEAVON_VERSION}.json": dump(bench),
            "data/facts.json": dump(facts_json()),
            "data/dashboard.schema.json": dump(dashboard_schema()),
            "llms.txt": fill(site_copy.LLMS_TXT),
            "llms-full.txt": fill(site_copy.llms_full(latest, bench)),
            "robots.txt": robots_txt(),
            "sitemap.xml": sitemap_xml(),
            "feed.xml": feed_xml(),
            "manifest.webmanifest": manifest(),
            f"{INDEXNOW_KEY}.txt": INDEXNOW_KEY,
            GSC_FILE: f"google-site-verification: {GSC_FILE}",
            "assets/favicon.svg": brand.head_svg(brand.DARK),
            "assets/weavon-mark.svg": brand.head_svg(brand.LIGHT),
            "assets/weavon-mark-dark.svg": brand.head_svg(brand.DARK),
            "assets/weavon-mascot.svg": brand.themed_mascot_svg(),
            "assets/weave-field.svg": field_svg("#f4f1ea", "#22c3b2"),
            "assets/weave-field-light.svg": field_svg("#141416", "#0c7a6e"),
            "assets/og-card.svg": og_svg(),
            "wasm/weavon.mjs": (ROOT / "crates/weavon-wasm/js/weavon.mjs").read_bytes(),
        }
    )
    for name in INSTALLERS:
        if (ROOT / name).is_file():
            files[name] = (ROOT / name).read_bytes()
    missing = set(PAGES) - files.keys()
    if missing:
        raise SystemExit(f"pages without a renderer: {sorted(missing)}")
    return files


def repo_outputs() -> dict[str, str]:
    """Returns the brand marks in `assets/` at the repository root."""
    return {
        "weavon-logo.svg": brand.mascot_svg(brand.LIGHT),
        "weavon-logo-dark.svg": brand.mascot_svg(brand.DARK),
        "weavon-avatar.svg": brand.avatar_svg(),
    }


def render_png(svg: Path, out: Path, width: int, height: int) -> None:
    """Renders an SVG file to a PNG file of the same size with headless Chrome."""
    if not Path(CHROME).exists():
        raise SystemExit(f"Chrome is not at {CHROME}")
    with tempfile.TemporaryDirectory() as folder:
        page = Path(folder) / "page.html"
        page.write_text(
            f"<!doctype html><meta charset=utf-8><style>html,body{{margin:0;width:{width}px;height:{height}px;overflow:hidden;background:transparent}}"
            "svg{display:block}</style>" + svg.read_text(encoding="utf-8"),
            encoding="utf-8",
        )
        shot = Path(folder) / "shot.png"
        subprocess.run(
            [CHROME, "--headless=new", "--disable-gpu", "--hide-scrollbars", "--force-device-scale-factor=1",
             "--default-background-color=00000000", f"--window-size={width},{height}", f"--screenshot={shot}", page.as_uri()],
            capture_output=True,
        )
        if not shot.is_file():
            raise SystemExit(f"Chrome did not render {svg}")
        shutil.copyfile(shot, out)


def render_pngs() -> None:
    render_png(SITE / "assets/og-card.svg", SITE / "assets/og-card.png", 1200, 630)
    render_png(ASSETS / "weavon-avatar.svg", ASSETS / "weavon-avatar.png", 512, 512)
    shutil.copyfile(ASSETS / "weavon-avatar.png", SITE / "assets/weavon-avatar.png")


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--check", action="store_true", help="exit 1 when a generated file differs from site/")
    parser.add_argument("--png", action="store_true", help="render the PNG images with headless Chrome")
    args = parser.parse_args()
    stale = []
    targets = [(SITE, relative, content) for relative, content in outputs().items()]
    targets += [(ASSETS, relative, content) for relative, content in repo_outputs().items()]
    for base, relative, content in sorted(targets, key=lambda item: (str(item[0]), item[1])):
        path = base / relative
        data = content.encode("utf-8") if isinstance(content, str) else content
        if path.exists() and path.read_bytes() == data:
            continue
        if args.check:
            stale.append(str(path.relative_to(ROOT)))
            continue
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(data)
    if stale:
        print("These files differ from the generator. Run tools/site/build_site.py:", *stale, sep="\n  ")
        return 1
    if args.png:
        render_pngs()
    return 0


if __name__ == "__main__":
    sys.exit(main())

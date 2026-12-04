#!/usr/bin/env python3
"""Build the static Weavon website in `site/` from one source.

Usage:
    python3 tools/site/build_site.py            write the generated files
    python3 tools/site/build_site.py --check    exit 1 when a file differs
    python3 tools/site/build_site.py --png      render site/assets/og-card.png

The script writes each HTML page, CNAME, data files, crawler files, and SVG
assets of the site. `styles.css` and the `*.js` files are hand-written. The
shared head, header, footer, and JSON-LD of each page come from one place,
so visible FAQ text and JSON-LD cannot drift apart.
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
OG_ALT = "Weavon v0.2.0 monochrome black and white panda head in profile on obsidian, beside Pandoc 3.13 in 9.26 MB Rust, 15-50x faster, and weavon.org."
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

# The installers at the repository root. The site serves a normalized copy of
# each pointing at https://weavon.org so `curl -fsSL https://weavon.org/install.sh | sh` works.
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
    ("./pandoc-rust.html", "Pandoc in Rust"),
    ("./weavon-vs-carta.html", "Weavon vs Carta"),
    ("./weavon-vs-ferrodoc.html", "Weavon vs ferrodoc"),
    ("./docx-to-markdown.html", "DOCX to Markdown"),
    ("./pdf-to-markdown-rust.html", "PDF to Markdown"),
    ("./markitdown-alternative.html", "MarkItDown alternative"),
    ("./weavon-mcp.html", "Weavon MCP"),
    ("./weavon-lsp.html", "Weavon LSP"),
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
    return f"{value:,.2f} ms" if value < 100 else f"{value:,.1f} ms"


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
    weavon_rss = [row[3] for row in D.WALL_ROWS]
    pandoc_rss = [row[4] for row in D.WALL_ROWS]
    rss_ratios = [row[4] / row[3] for row in D.WALL_ROWS]
    vals = speedups()
    caps = capabilities_summary()
    comp = competitor_counts()
    corpus = load_json("spec/corpus.json")["totals"]
    return {
        "speed_span": speed_span(),
        "speed_min": f"{min(vals):.1f}",
        "speed_max": f"{max(vals):.1f}",
        "rss_min": f"{min(rss_ratios):.1f}",
        "rss_max": f"{max(rss_ratios):.1f}",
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
        "<!--rings-->": parity_rings,
        "<!--dropin-->": dropin_html,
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


def panda(name: str, extra: str = "", fx: str = "") -> str:
    """Returns a lazy-loaded transparent panda illustration."""
    klass = f"panda-scene panda-{name}" + (f" {extra}" if extra else "")
    image = f'<img src="./assets/panda-{name}.png" alt="" width="512" height="512" loading="lazy" decoding="async">'
    return f'<span class="{klass}" aria-hidden="true"><span class="panda-motion">{image}</span>{fx}</span>'


def peek() -> str:
    """The terminal panda peeking over the install card on the install page."""
    return f'<span class="peek" aria-hidden="true">{panda("terminal")}</span>'


def ornament(name: str) -> str:
    return icons.ornament(name)


def press_rule() -> str:
    """A printer's double hairline rule with a fleuron, visible immediately."""
    return f'<div class="press-rule" aria-hidden="true">{ornament("fleuron")}<span class="press-rule-line"></span></div>'


def section_head(slug: str, title: str, lede: str = "") -> str:
    """The press rule and heading of a section, with at most one short line."""
    line = f'<p class="lede">{lede}</p>' if lede else ""
    return f'{press_rule()}<div class="section-head"><h2 id="{slug}-title">{title}</h2>{line}</div>'


def chapter_nav(chapters: list[tuple[str, str]]) -> str:
    """Sticky chapter bar for long report and install subpages."""
    links = "".join(f'<a href="#{slug}">{escape(label)}</a>' for slug, label in chapters)
    return f'<nav class="chapter-nav" aria-label="On this page"><div class="container chapter-nav-inner"><div class="chapter-links">{links}</div></div></nav>'


BENCH_CHAPTERS = [("compare", "Compare"), ("wall-time", "Wall time"), ("corpus", "Corpus"), ("memory", "Memory"), ("size", "Binary size")]
INSTALL_CHAPTERS = [("steps", "Command line"), ("packages", "Package managers"), ("ci", "CI and editors"), ("bindings", "Bindings")]


def tokens(cmd: str) -> str:
    return " ".join(f'<span class="tok">{escape(word, quote=False)}</span>' for word in cmd.split(" "))


def command(cmd: str, label: str, klass: str = "") -> str:
    extra = f" {klass}" if klass else ""
    return (
        f'<div class="command{extra}"><pre class="term-panel"><span class="term-prompt" aria-hidden="true">$ </span>'
        f"<code>{tokens(cmd)}</code></pre>"
        f'<button type="button" class="copy-button copy-btn" data-copy aria-label="Copy the {escape(label)} command">'
        f'{ICON_COPY}{ICON_CHECK}<span class="visually-hidden copy-label">Copy</span></button></div>'
    )


# --------------------------------------------------------------------------
# Hero race chart (5-second proof beside H1)


def hero_race_html() -> str:
    """Static linear race chart for 1 MB Markdown to HTML, with click-to-replay."""
    md = next(c for c in D.COMPETITOR_CASES if c[0] == "md-html")
    cells = md[3]
    v020_ms, v020_rss, _ = cells["weavon"]
    carta_ms, carta_rss, _ = cells["carta"]
    pandoc_ms, pandoc_rss, _ = cells["pandoc"]
    ratio = pandoc_ms / v020_ms
    rows = [
        ("Weavon 0.2.0", v020_ms, v020_rss, "weavon", "exact", "Same bytes"),
        ("Carta 0.0.16", carta_ms, carta_rss, "rival", "differs", "Differs"),
        (f"Pandoc {D.PANDOC_VERSION}", pandoc_ms, pandoc_rss, "rival", "reference", "Reference"),
    ]
    max_ms = max(r[1] for r in rows)
    items = []
    for name, ms, rss, kind, status, badge_text in rows:
        share = max(ms / max_ms, 0.008)
        items.append(
            f'<li class="race-row is-{kind}" data-ms="{ms:.2f}" style="--v:{share:.4f}">'
            f'<span class="race-head"><span class="race-name">{escape(name)}</span>'
            f'<span class="race-nums"><data class="race-ms" value="{ms:.2f}">{fmt_ms(ms)}</data>'
            f'<span class="race-rss">{rss:.1f} MiB</span></span></span>'
            f'<span class="race-bar-row"><span class="race-track"><span class="race-bar"></span></span>'
            f'<span class="race-status is-{status}">{escape(badge_text)}</span></span></li>'
        )
    table_rows = "".join(
        f"<tr><th scope=\"row\">{escape(name)}</th><td>{fmt_ms(ms)}</td><td>{rss:.1f} MiB</td><td>{escape(badge_text)}</td></tr>"
        for name, ms, rss, _, _, badge_text in rows
    )
    return f"""<figure class="hero-race" id="hero-race" aria-labelledby="hero-race-title">
<div class="race-top">
<div class="race-caption">
<p class="race-title" id="hero-race-title">Markdown to HTML, 1 MB input</p>
<p class="race-claim"><data value="{ratio:.1f}">{ratio:.1f}×</data> faster than Pandoc {D.PANDOC_VERSION}</p>
</div>
<span class="race-watch" id="hero-race-watch" aria-live="off">{max_ms / 1000:.3f} s</span>
</div>
<ol class="race-bars" id="hero-race-bars">{"".join(items)}</ol>
<div class="visually-hidden"><table><caption>1 MB Markdown to HTML median wall time and peak RSS on Apple Silicon ARM64.</caption>
<thead><tr><th>Tool</th><th>Median wall time</th><th>Peak RSS</th><th>Pandoc parity</th></tr></thead>
<tbody>{table_rows}</tbody></table></div>
<div class="race-foot">
<button type="button" class="btn btn-soft race-replay" id="hero-race-replay">{icons.icon("replay")}<span>Replay at real speed</span></button>
<p class="small race-meta">Apple Silicon ARM64. <a href="./benchmarks.html">Method and data</a></p>
</div>
</figure>"""


def receipts_strip_html() -> str:
    """Four clickable proof receipts directly below the hero."""
    t = facts_tokens()
    size_ratio = D.BINARY_SIZES[-1][1] / D.BINARY_SIZES[0][1]
    items = [
        (f"{t['units_pass']} of {t['units_total']} units", f"Equal to Pandoc {D.PANDOC_VERSION}", "./dashboard.html"),
        (f"{t['weavon_mb']} binary", f"{size_ratio:.1f}× smaller than Pandoc", "./benchmarks.html#size"),
        (f"{t['rss_min']}× to {t['rss_max']}× less memory", "Lower peak RSS on 1 MB", "./benchmarks.html#memory"),
        ("Embedded PDF 1.7", "Built in with zero TeX", "./embedded-pdf.html"),
    ]
    links = "".join(
        f'<li><a href="{href}"><span class="receipt-copy"><span class="receipt-val">{escape(val)}</span>'
        f'<span class="receipt-sub">{escape(sub)}</span></span>{icons.icon("arrow")}</a></li>'
        for val, sub, href in items
    )
    return f'<ul class="receipts" aria-label="Verified receipts">{links}</ul>'


def hero_html(spec: dict) -> str:
    more_items = "".join(
        f'<div class="install-more-row"><span>{escape(label)}</span>'
        f'<div class="command install-more-cmd"><pre class="term-panel"><code>{escape(cmd, quote=False)}</code></pre>'
        f'<button type="button" class="copy-button copy-btn" data-copy aria-label="Copy the {escape(label)} command">'
        f'{ICON_COPY}{ICON_CHECK}<span class="visually-hidden copy-label">Copy</span></button></div></div>'
        for label, cmd in site_copy.HERO_INSTALL_MORE
    )
    return f"""<section class="hero" aria-labelledby="hero-title">
<div class="container">
<div class="hero-grid">
<div class="hero-copy">
<h1 class="hero-title" id="hero-title">{hero_lines(fill(spec["h1"]))}</h1>
<p class="hero-sub">{inline(fill(spec["lede"]))}</p>
<div class="hero-start">
{install_widget("install", site_copy.HERO_INSTALL_TABS, compact=True, extra_menu=more_items)}
<div class="hero-actions">
<a class="btn btn-primary hero-cta" href="#workbench">{icons.icon("play", "icon")}<span>Try it on this page</span></a>
<a class="text-link quiet-link" href="./playground.html"><span>Full playground</span>{icons.icon("arrow")}</a>
</div>
</div>
</div>
{hero_race_html()}
</div>
{receipts_strip_html()}
<noscript><p class="noscript-note">Every command, benchmark, and output sample on this page is static HTML. JavaScript adds interactive tabs, copy buttons, replay, and local WebAssembly conversion.</p></noscript>
</div>
</section>"""


# --------------------------------------------------------------------------
# Section 2: Embedded live WebAssembly workbench


def workbench_html() -> str:
    """Pre-rendered live workbench on the homepage. Loads weavon-wasm lazily on first intent."""
    preview_doc = (
        "<!doctype html><meta charset=\"utf-8\">"
        "<meta http-equiv=\"Content-Security-Policy\" content=\"default-src 'none'; style-src 'unsafe-inline'; img-src data:; font-src data:;\">"
        "<style>body{font:15px/1.65 -apple-system,BlinkMacSystemFont,'Segoe UI',sans-serif;margin:1.15rem 1.35rem;color:#161513;background:#fff;font-variant-numeric:tabular-nums}"
        "h1{font:400 1.45rem/1.2 Georgia,'Iowan Old Style',serif;letter-spacing:-.02em;margin:0 0 .55rem}p{margin:0 0 .85rem;color:#3f3b35}"
        "table{border-collapse:collapse;margin:.65rem 0 .9rem;font-size:.9rem;min-width:13rem}"
        "th,td{border-bottom:1px solid #e4ddd1;padding:.35rem .85rem .35rem .25rem;text-align:left}"
        "thead th{border-bottom:1.5px solid #c5bdb0;color:#544f46;font-weight:600}"
        "pre{background:#f7f4ee;border:1px solid #e8e3d8;padding:.7rem .9rem;border-radius:6px;overflow:auto;font:13px/1.55 ui-monospace,'SF Mono',Menlo,monospace;margin:.75rem 0 0}"
        "@media (prefers-color-scheme:dark){body{color:#eee9e0;background:#1c1b19}p{color:#c4bdb1}"
        "th,td{border-bottom-color:#2e2b27}thead th{border-bottom-color:#45413b;color:#a39c8f}"
        "pre{background:#131211;border-color:#2a2824}}</style>"
        + D.WORKBENCH_SAMPLE_HTML
    )
    out_tabs = [
        ("preview", "Preview", True),
        ("html", "HTML", False),
        ("json", "JSON AST", False),
        ("chunks", "Chunks", False),
        ("lint", "Lint", False),
    ]
    out_buttons = "".join(
        f'<button type="button" role="tab" id="wb-out-tab-{k}" data-wb-out="{k}" aria-controls="wb-out-panel" aria-selected="{"true" if on else "false"}">{label}</button>'
        for k, label, on in out_tabs
    )
    return f"""<section class="band home-band" id="workbench" aria-labelledby="workbench-title">
<div class="container">
{section_head("workbench", "Convert in your browser. Nothing leaves this page.", "Pre-rendered by Weavon 0.2.0. Edit the text or drop a file to run WebAssembly locally.")}
<div class="wb-sheet" data-workbench>
<div class="wb-bar">
<div class="wb-bar-group">
<label class="wb-field"><span>Input</span>
<span class="select-wrap"><select id="wb-from" aria-label="Input format">
<option value="markdown" selected>Pandoc Markdown</option>
<option value="commonmark">CommonMark</option>
<option value="gfm">GitHub Markdown</option>
<option value="html">HTML</option>
<option value="json">Pandoc JSON</option>
</select>{icons.icon("chevron", "icon select-chevron")}</span></label>
<button type="button" class="pane-button" id="wb-open">Open file</button>
<input id="wb-file" type="file" accept=".md,.markdown,.html,.htm,.json,.txt,.pdf" hidden>
</div>
<div class="seg tab-list wb-out-tabs" role="tablist" id="wb-out-tabs" aria-label="Output view">{out_buttons}</div>
</div>
<div class="wb-panes">
<div class="wb-pane wb-pane-in drop-zone" data-wb-drop>
<textarea id="wb-input" class="code" spellcheck="false" aria-label="Document input">{escape(D.WORKBENCH_SAMPLE_MD, quote=False)}</textarea>
</div>
<div class="wb-pane wb-pane-out" id="wb-out-panel" role="tabpanel" aria-labelledby="wb-out-tab-preview">
<iframe id="wb-preview" title="Rendered HTML preview" sandbox="" srcdoc="{escape(preview_doc)}"></iframe>
<pre id="wb-code-wrap" hidden><code id="wb-code">{escape(D.WORKBENCH_SAMPLE_HTML, quote=False)}</code></pre>
</div>
</div>
<div class="wb-foot">
<p class="wb-status" id="wb-status" role="status" aria-live="polite">Pre-rendered output. Focus or edit to load weavon-wasm locally.</p>
<div class="wb-cli-wrap">
<div class="command wb-cli-cmd"><pre class="term-panel"><span class="term-prompt" aria-hidden="true">$ </span><code id="wb-cli">weavon -f markdown -t html</code></pre>
<button type="button" class="copy-button copy-btn" data-copy aria-label="Copy the equivalent CLI command">{ICON_COPY}{ICON_CHECK}<span class="visually-hidden copy-label">Copy</span></button></div>
<a class="text-link" href="./playground.html"><span>Diff and PDF playground</span>{icons.icon("arrow")}</a>
</div>
</div>
</div>
</div>
</section>"""


# --------------------------------------------------------------------------
# The press desk: six v0.2.0 native workflows, each with a clear output specimen


def _src(name: str, code: str) -> str:
    return f'<figure class="spec-src"><figcaption class="spec-name">{name}</figcaption><pre class="spec-code"><code>{code}</code></pre></figure>'


def _arrow() -> str:
    return f'<span class="spec-arrow" aria-hidden="true">{icons.icon("arrow")}</span>'


def _desk_pdf() -> str:
    code = "<b>---</b>\ntitle: Quarterly report\npdf-preset: report\n<b>---</b>\n\n<b>## Summary</b>\n\n| Region | Q3  | Q4  |\n|--------|-----|-----|\n| North  | 410 | 452 |\n| South  | 388 | 437 |\n\nFigures include renewals."
    marks = "".join(
        f'<li class="{klass}" style="--k:{k}"><span class="pdf-num">{num}</span><span>{label}</span></li>'
        for k, (klass, num, label) in enumerate((("is-on", "1", "Summary"), ("", "2", "SVG chart")))
    )
    cells = "".join(
        f'<span class="pdf-row ty" style="--k:{2 + r}">' + "".join(f"<span>{c}</span>" for c in row) + "</span>"
        for r, row in enumerate((("Region", "Q3", "Q4"), ("North", "410", "452"), ("South", "388", "437")))
    )
    return (
        f'<div class="spec-two">{_src("report.md", code)}{_arrow()}'
        '<figure class="spec-out"><figcaption class="spec-name">report.pdf, PDF 1.7, PDF/A-2u, PDF/UA-1</figcaption>'
        f'<div class="pdf-sheet"><ol class="pdf-marks">{marks}</ol><div class="pdf-page">'
        '<span class="pdf-title ty" style="--k:0">Quarterly report</span><span class="pdf-h ty" style="--k:1">1 Summary</span>'
        f'<span class="pdf-table">{cells}</span>'
        '<span class="pdf-copy ty" style="--k:5">Bundled Croscore Arimo and Cousine fonts, vector SVG, zero TeX.</span>'
        '<span class="pdf-folio">1</span></div></div></figure></div>'
    )


def _desk_diff() -> str:
    paras = [
        'Payment is due within <del style="--k:0">30 days</del> <ins style="--k:0">45 days</ins> of the invoice date.',
        'Either party may end this agreement with <ins style="--k:1">written</ins> notice.',
        'The supplier keeps <del style="--k:2">all</del> rights to its own tools.',
    ]
    notes = [("is-ins", "Inserted 45 days", 0), ("is-del", "Deleted 30 days", 0), ("is-ins", "Inserted written", 1), ("is-del", "Deleted all", 2)]
    para_html = "".join(f'<span class="rl-p">{text}</span>' for text in paras)
    note_html = "".join(
        f'<li class="{klass}" style="--k:{k}"><span class="rl-face">L</span><span><b>Legal</b>{text}</span></li>' for klass, text, k in notes
    )
    return (
        '<div class="spec-redline"><figure class="rl-doc"><figcaption class="spec-name">redline.docx</figcaption>'
        f'<span class="rl-title">Service agreement</span>{para_html}</figure>'
        f'<ul class="rl-notes">{note_html}</ul></div>'
    )


def _desk_mcp() -> str:
    cfg = '{\n  "mcpServers": {\n    "weavon": {\n      "command": "weavon",\n      "args": ["mcp", "--root", "./docs"]\n    }\n  }\n}'
    diags = [
        ("mcp", "8 tools", "convert, extract, chunk, diff, lint, inspect, fmt, resolve_citations"),
        ("lsp", "stdio", "diagnostics, outline, definitions, references, hover, completion, fmt"),
        ("preview", "live", "hot-reload browser preview for html, slides, and pdf"),
    ]
    rows = "".join(
        f'<li style="--k:{k}"><code class="lt-loc">{a}</code><code class="lt-rule">{b}</code><samp>{escape(c, quote=False)}</samp></li>'
        for k, (a, b, c) in enumerate(diags)
    )
    return (
        f'<div class="spec-two">{_src("mcp.json", escape(cfg, quote=False))}{_arrow()}'
        f'<figure class="spec-out"><figcaption class="spec-name">Local agent and editor endpoints</figcaption><ol class="lt-diags">{rows}</ol></figure></div>'
    )


def _desk_redact() -> str:
    src = [
        ("Contact: ", ("alice@acme.example", 0)),
        ("Token: ", ("sk_live_99a4f21c", 1)),
        ("Photo: ", ("EXIF GPS stripped", 2)),
    ]
    rows = []
    for n, (head, mark) in enumerate(src, start=1):
        body = escape(head, quote=False) + f'<span class="sq" style="--k:{mark[1]}">{escape(mark[0], quote=False)}</span>'
        rows.append(f'<li><span class="ln" aria-hidden="true">{n}</span><code>{body}</code></li>')
    diags = [
        ("PII", "EMAIL", "Replaced with [REDACTED:EMAIL] deterministically"),
        ("SEC", "KEY", "Replaced with [REDACTED:SECRET] before LLM indexing"),
        ("META", "EXIF", "Stripped EXIF, PNG, and GIF metadata chunks"),
    ]
    diag_html = "".join(
        f'<li style="--k:{k}"><code class="lt-loc">{loc}</code><code class="lt-rule">{rule}</code><samp>{escape(msg, quote=False)}</samp></li>'
        for k, (loc, rule, msg) in enumerate(diags)
    )
    return (
        '<div class="spec-two"><figure class="spec-src"><figcaption class="spec-name">contract.docx</figcaption>'
        f'<ol class="lt-src">{"".join(rows)}</ol></figure>{_arrow()}'
        f'<figure class="spec-out"><figcaption class="spec-name">safe.md plus audit report</figcaption><ol class="lt-diags">{diag_html}</ol></figure></div>'
    )


def _desk_book() -> str:
    files = ["book.pdf", "book.epub", "book.docx", "site/index.html", "site/search.json", "tables/q4.csv"]
    times = (0.72, 0.88, 0.96, 0.62, 0.54, 0.44)
    lanes = "".join(
        f'<li style="--k:{k};--t:{t:.2f}s"><span class="bd-job">target {k + 1}</span><code class="bd-file">{name}</code>'
        f'<span class="bd-track"><span class="bd-fill"></span></span><span class="bd-done">{icons.icon("check")}</span></li>'
        for k, (name, t) in enumerate(zip(files, times))
    )
    return f'<div class="spec-build"><ol class="bd-lanes">{lanes}</ol><p class="bd-sum"><code>Multi-target book build with live CSV, TSV, XLSX, and JSON x_include</code></p></div>'


def _desk_wasm() -> str:
    code = "weavon doc.md --filter rewrite.wasm -o doc.html\n\n# Python (ctypes wheel; optional PyO3 native extension from source)\nimport weavon\nhtml = weavon.convert(\"# Hello\", \"html\", \"markdown\")\n\n# Node.js (WebAssembly bundle; optional N-API native addon from source)\nimport { loadWeavon } from \"weavon\";"
    diags = [
        ("WASM", "safe", "Pure-Rust sandbox (#![forbid(unsafe_code)]), fuel and memory caps"),
        ("PyO3", "Python", "Zero-copy native wheels with automatic ctypes fallback"),
        ("N-API", "Node", "Native addon with automatic WebAssembly fallback"),
    ]
    diag_html = "".join(
        f'<li style="--k:{k}"><code class="lt-loc">{loc}</code><code class="lt-rule">{rule}</code><samp>{escape(msg, quote=False)}</samp></li>'
        for k, (loc, rule, msg) in enumerate(diags)
    )
    return (
        f'<div class="spec-two">{_src("filters and bindings", escape(code, quote=False))}{_arrow()}'
        f'<figure class="spec-out"><figcaption class="spec-name">In-process execution with zero subprocesses</figcaption><ol class="lt-diags">{diag_html}</ol></figure></div>'
    )


DESK = [
    ("pdf", "Embedded PDF 1.7", "pdf", "weavon report.md --pdf-engine=embedded --pdf-preset=report -o report.pdf",
     "Zero TeX. Bundled Croscore fonts, presets, SVG vectors, PDF/A-2u, and PDF/UA-1.", "Embedded PDF guide", "./embedded-pdf.html", _desk_pdf),
    ("diff", "Lossless Office diff", "diff", 'weavon diff contract-v1.docx contract-v2.docx --author "Legal" -o redline.docx',
     "Lossless DOCX and PPTX round-trip, --track-changes, and native Word redlines.", "Word DOCX diff guide", "./docx-diff-tracked-changes.html", _desk_diff),
    ("mcp", "MCP and LSP", "plug", "weavon mcp --root ./docs",
     "Eight sandboxed MCP tools over stdio or HTTP plus LSP diagnostics and live preview.", "Weavon MCP guide", "./weavon-mcp.html", _desk_mcp),
    ("redact", "Extract and redact", "shield", "weavon redact contract.docx --profile all --typed-placeholders -o safe.md",
     "Extract docs, URLs, and OCR PDFs, and scrub PII, secrets, and EXIF metadata.", "MarkItDown alternative", "./markitdown-alternative.html", _desk_redact),
    ("book", "Multi-target books", "book", "weavon init --template book && weavon build -j 8",
     "Six starter templates plus live CSV, TSV, XLSX, and JSON x_include tables.", "Native workflows guide", "./better-pandoc.html#workflows", _desk_book),
    ("wasm", "WASM and bindings", "wasm", "weavon doc.md --filter rewrite.wasm -o doc.html",
     "Sandboxed WebAssembly filters, Python and Node.js bindings, and Lua HTTP server.", "Python and Node bindings", "./pandoc-python-node-bindings.html", _desk_wasm),
]


def press_desk_html() -> str:
    tabs, panels = [], []
    for idx, (key, label, glyph, cmd, note, link_label, href, visual) in enumerate(DESK):
        selected = "true" if idx == 0 else "false"
        tabs.append(
            f'<button type="button" role="tab" id="desk-tab-{key}" aria-controls="desk-panel-{key}" aria-selected="{selected}">'
            f"{icons.icon(glyph)}<span>{escape(label)}</span></button>"
        )
        panels.append(
            f'<div role="tabpanel" class="desk-panel" id="desk-panel-{key}" aria-labelledby="desk-tab-{key}" data-desk="{key}">'
            f'<p class="panel-label">{escape(label)}</p>'
            f"{command(cmd, label, 'desk-cmd')}"
            f'<div class="desk-out desk-out-{key}">{visual()}</div>'
            f'<div class="desk-foot"><p class="desk-note">{escape(note)}</p>'
            f'<a class="text-link" href="{href}" aria-label="{escape(link_label)}"><span>Guide</span>{icons.icon("arrow")}</a></div>'
            "</div>"
        )
    return f"""<div class="desk" id="desk">
<div class="desk-tabs" role="tablist" aria-label="Native workflows" aria-orientation="vertical">{"".join(tabs)}</div>
<div class="desk-stage">
<div class="desk-sheet">{"".join(panels)}</div>
</div>
</div>"""


def modes_and_workflows_html() -> str:
    t = facts_tokens()
    mode_rows = [
        ("How to activate", "Run as <code>pandoc</code> or pass <code>--compat=pandoc-3.13</code>", "Default when run as <code>weavon</code>"),
        ("Output parity", f"Matches Pandoc {D.PANDOC_VERSION} in {t['units_pass']} of {t['units_total']} units ({t['units_pct']}, 65,776 byte-identical)", "Clean native defaults with <code>x_</code> extensions"),
        ("PDF generation", "Calls all 15 external Pandoc PDF engines", "<code>--pdf-engine=embedded</code> with bundled Croscore fonts and presets"),
        ("Filters", "Lua 5.4 (468 of 468 APIs) and JSON filters", "Adds sandboxed <code>.wasm</code> filters and sandboxed server Lua"),
        ("Extra commands", "None", "<code>init</code>, <code>build</code>, <code>preview</code>, <code>extract</code>, <code>redact</code>, <code>diff</code>, <code>chunk</code>, <code>lint</code>, <code>mcp</code>, <code>lsp</code>, <code>git-setup</code>"),
    ]
    tr_html = "".join(
        f'<tr><th scope="row">{label}</th><td>{compat}</td><td>{native}</td></tr>'
        for label, compat, native in mode_rows
    )
    cmd_items = "".join(
        f'<li><a href="{href}"><code>{escape(cmd)}</code><span>{inline(desc)}</span></a></li>'
        for cmd, desc, href in D.COMMANDS
    )
    bindings = "".join(
        f'<div class="bind-item"><span class="bind-label">{escape(label)}</span>'
        f'<div class="command bind-cmd"><pre class="term-panel"><code>{escape(cmd)}</code></pre>'
        f'<button type="button" class="copy-button copy-btn" data-copy aria-label="Copy {escape(label)}">{ICON_COPY}{ICON_CHECK}<span class="visually-hidden copy-label">Copy</span></button></div></div>'
        for label, cmd in (("Python (PyO3)", "pip install weavon"), ("Node.js (N-API)", "npm install weavon"), ("Cargo CLI", site_copy.CARGO_BINSTALL))
    )
    return f"""<section class="band home-band" id="workflows" aria-labelledby="workflows-title">
<div class="container">
{section_head("workflows", "Pandoc mode for your scripts. Native mode for new work.", "52 input formats and 77 output formats in one 9.26 MB Rust binary.")}
<div class="table-scroll modes-table-wrap"><table id="modes-table"><caption>Pandoc compatibility mode compared with native Weavon mode.</caption>
<thead><tr><th scope="col">Area</th><th scope="col">Pandoc mode</th><th scope="col">Native mode</th></tr></thead>
<tbody>{tr_html}</tbody></table></div>
{press_desk_html()}
<div class="cmd-index" aria-labelledby="cmd-index-title">
<h3 id="cmd-index-title">Verified v{D.WEAVON_VERSION} command index</h3>
<ul class="cmd-grid">{cmd_items}</ul>
<div class="bind-strip">{bindings}</div>
</div>
</div>
</section>"""


# --------------------------------------------------------------------------
# The benchmark ledger: Weavon 0.2.0, Weavon 0.1.0 ghost, Carta, ferrodoc, Pandoc


LEDGER_CASES = [
    ("md-html", "Markdown to HTML"),
    ("md-html-plain", "Markdown to HTML, no highlight"),
    ("cm-json", "CommonMark to JSON"),
    ("html-json", "HTML to JSON"),
    ("docx-json", "DOCX to JSON"),
    ("latex-json", "LaTeX to JSON"),
    ("json-html", "JSON to HTML"),
    ("json-latex", "JSON to LaTeX"),
]
LEDGER_MARKS = {"exact": ("equal-ok", "Same bytes"), "differs": ("differs", "Differs"), "reference": ("equal", "Reference"), "none": ("skip", "Not run"), "scope": ("size", ""), "ghost": ("equal-ok", "v0.1.0")}


def _ledger_noun(label: str, size: str) -> str:
    source = label.split(" to ")[0]
    return f"a {size} {source} file" if size.endswith("KB") else f"{size} of {source}"


def ledger_data() -> dict:
    """The rows of each view of the ledger, with the labels `index.js` shows."""
    tools = {key: f"{name} {version}" for key, name, version, _ in D.COMPETITOR_TOOLS}
    by_slug = {slug: (label, size, cells) for slug, label, size, cells in D.COMPETITOR_CASES}
    cases = {}
    for slug, label in LEDGER_CASES:
        _, size, cells = by_slug[slug]
        v010_ms, v010_rss = D.V010_WALL_BY_SLUG[slug]
        rows = []
        w = cells["weavon"]
        rows.append({"tool": tools["weavon"], "win": True, "ghost": False, "time": w[0], "mem": w[1], "timeLabel": fmt_ms(w[0]), "memLabel": f"{w[1]:.1f} MiB", "mark": "exact"})
        rows.append({"tool": "Weavon 0.1.0", "win": False, "ghost": True, "time": v010_ms, "mem": v010_rss, "timeLabel": fmt_ms(v010_ms), "memLabel": f"{v010_rss:.1f} MiB", "mark": "ghost"})
        for key in ("carta", "ferrodoc", "pandoc"):
            cell = cells[key]
            if cell[0] == D.UNSUPPORTED:
                missing = "No LaTeX reader" if slug == "latex-json" and key == "ferrodoc" else "Not measured"
                rows.append({"tool": tools[key], "win": False, "ghost": False, "time": None, "mem": None, "timeLabel": missing, "memLabel": missing, "mark": "none"})
                continue
            mark = "reference" if cell[2] == D.REFERENCE else ("exact" if cell[2] is None else "differs")
            rows.append({"tool": tools[key], "win": False, "ghost": False, "time": cell[0], "mem": cell[1], "timeLabel": fmt_ms(cell[0]), "memLabel": f"{cell[1]:.1f} MiB", "mark": mark})
        p = cells["pandoc"]
        noun = _ledger_noun(label, size)
        target = label.split(" to ")[1]
        cases[slug] = {
            "label": label,
            "claimTime": f"Weavon 0.2.0 converts {noun} to {target} {p[0] / w[0]:.1f}× faster than Pandoc {D.PANDOC_VERSION}.",
            "claimMem": f"Weavon 0.2.0 uses {p[1] / w[1]:.1f}× less peak memory than Pandoc {D.PANDOC_VERSION} for {noun}.",
            "rows": rows,
        }
    corpus = {(program, jobs): (wall, peak) for _, jobs, program, _, wall, _, peak, _ in D.CORPUS_ROWS}
    corpus_raw = load_json("spec/corpus.json")
    total = corpus_raw["totals"]["units"]
    corpus_docs = corpus_raw["documents"]
    corpus_rows = []
    for program, jobs in (("Weavon", 4), ("Weavon", 1), ("Pandoc", 4), ("Pandoc", 1)):
        wall, peak = corpus[(program, jobs)]
        name = tools["weavon" if program == "Weavon" else "pandoc"]
        corpus_rows.append({
            "tool": f"{name}, {jobs} {'job' if jobs == 1 else 'jobs'}", "win": program == "Weavon" and jobs == 4, "ghost": False,
            "time": wall * 1000, "mem": peak, "timeLabel": f"{wall:.2f} s", "memLabel": f"{peak:.1f} MiB",
            "mark": "exact" if program == "Weavon" else "reference",
            "note": "645 equal, 45 errors" if program == "Weavon" else None,
        })
    w4, p4 = corpus[("Weavon", 4)], corpus[("Pandoc", 4)]
    cases["corpus"] = {
        "label": f"{total}-conversion corpus",
        "claimTime": f"Weavon builds {total} real conversions in {w4[0]:.2f} s on 4 jobs, {p4[0] / w4[0]:.1f}× faster than Pandoc {D.PANDOC_VERSION}.",
        "claimMem": f"Weavon uses {p4[1] / w4[1]:.1f}× less peak memory than Pandoc {D.PANDOC_VERSION} on the {total}-conversion corpus.",
        "foot": f"Apple Silicon ARM64. {corpus_docs} real documents, {total} conversions, 645 equal and 45 matching parse errors.",
        "rows": corpus_rows,
    }
    sizes = {key: size for key, _, _, size in D.COMPETITOR_TOOLS}
    v010_size = D.BINARY_SIZES[1][1]
    carta_full = D.BINARY_SIZES[3][1]
    caps = capabilities_summary()
    size_rows = [
        {"tool": tools["weavon"], "win": True, "ghost": False, "size": sizes["weavon"] / 1e6, "ext": None,
         "sizeLabel": f"{sizes['weavon'] / 1e6:.2f} MB", "mark": "scope", "note": f"{caps['inputFormats']['total']} readers, {caps['outputFormats']['total']} writers"},
        {"tool": "Weavon 0.1.0", "win": False, "ghost": True, "size": v010_size / 1e6, "ext": None,
         "sizeLabel": f"{v010_size / 1e6:.2f} MB", "mark": "ghost", "note": "120.7 KB larger"},
        {"tool": tools["carta"], "win": False, "ghost": False, "size": sizes["carta"] / 1e6, "ext": carta_full / 1e6,
         "sizeLabel": f"{sizes['carta'] / 1e6:.2f} MB", "mark": "scope", "note": "16.37 MB with syntax dir"},
        {"tool": tools["ferrodoc"], "win": False, "ghost": False, "size": sizes["ferrodoc"] / 1e6, "ext": None,
         "sizeLabel": f"{sizes['ferrodoc'] / 1e6:.2f} MB", "mark": "scope", "note": "Narrower scope"},
        {"tool": tools["pandoc"], "win": False, "ghost": False, "size": sizes["pandoc"] / 1e6, "ext": None,
         "sizeLabel": f"{sizes['pandoc'] / 1e6:.2f} MB", "mark": "reference", "note": "Reference"},
    ]
    return {
        "cases": cases,
        "size": {
            "claim": f"Weavon 0.2.0 is {sizes['pandoc'] / sizes['weavon']:.1f}× smaller than Pandoc {D.PANDOC_VERSION} and 120.7 KB smaller than v0.1.0.",
            "rows": size_rows,
            "foot": f"Stripped ARM64 builds (1 dynamic library on macOS). Carta needs {carta_full / 1e6:.2f} MB with its syntax directory.",
        },
        "foot": "Apple Silicon ARM64 quiet medians across 11 workloads (1 MB inputs, 106 KB DOCX).",
    }


def ledger_mark(mark: str, note: str | None = None) -> str:
    glyph, text = LEDGER_MARKS[mark]
    return f'<span class="lg-mark is-{mark}">{icons.icon(glyph)}<span>{escape(note or text)}</span></span>'


def ledger_rows(rows: list[dict]) -> str:
    longest = max(row["time"] for row in rows if row["time"] is not None)
    out = []
    for row in rows:
        share = 0 if row["time"] is None else max(row["time"] / longest, 0.008)
        klass = (
            "lg-row"
            + (" is-win" if row["win"] else "")
            + (" is-ghost" if row.get("ghost") else "")
            + (" is-none" if row["time"] is None else "")
        )
        out.append(
            f'<li class="{klass}" style="--v:{share:.4f}"><span class="lg-tool">{escape(row["tool"])}</span>'
            f'<span class="lg-track"><span class="lg-bar"></span></span><span class="lg-val">{row["timeLabel"]}</span>{ledger_mark(row["mark"], row.get("note"))}</li>'
        )
    return "".join(out)


def ledger_html() -> str:
    data = ledger_data()
    first = data["cases"]["md-html"]
    metrics = [("time", "Wall time"), ("mem", "Peak memory"), ("size", "Binary size")]
    cases = [*LEDGER_CASES, ("corpus", data["cases"]["corpus"]["label"])]
    radios = "".join(
        f'<button type="button" role="radio" aria-checked="{"true" if i == 0 else "false"}" tabindex="{0 if i == 0 else -1}" data-metric="{key}">{escape(label)}</button>'
        for i, (key, label) in enumerate(metrics)
    )
    options = "".join(f'<option value="{key}">{escape(label)}</option>' for key, label in cases)
    payload = escape(json.dumps(data, separators=(",", ":")))
    marks = {key: f"{icons.icon(glyph)}" for key, (glyph, _) in LEDGER_MARKS.items()}
    icon_payload = escape(json.dumps(marks, separators=(",", ":")))
    return f"""<section class="band home-band" id="benchmarks" aria-labelledby="benchmarks-title">
<div class="container">
{section_head("benchmarks", "Measured against Pandoc 3.13, Carta, and ferrodoc.", f"Lower is better. Weavon 0.2.0 writes identical bytes to Pandoc {D.PANDOC_VERSION} in all {len(D.COMPETITOR_CASES)} workloads.")}
<div class="ledger" id="ledger" data-ledger="{payload}" data-marks="{icon_payload}">
<div class="lg-controls">
<div class="seg" role="radiogroup" aria-label="Metric" id="lg-metric">{radios}</div>
<div class="lg-case"><select id="lg-case-select" aria-label="Workload">{options}</select>{icons.icon("chevron", "icon lg-case-icon")}</div>
<div class="lg-replay">
<span class="lg-watch" id="lg-watch" aria-hidden="true">2.300 s</span>
<button type="button" class="btn btn-soft" id="lg-replay">{icons.icon("replay")}<span>Replay</span></button>
</div>
</div>
<div class="lg-head">
<div class="lg-claim-wrap"><p class="lg-claim" id="lg-claim">{escape(first["claimTime"])}</p><span class="lg-speed small" id="lg-speed" aria-live="polite"></span></div>
</div>
<ol class="lg-rows" id="lg-rows">{ledger_rows(first["rows"])}</ol>
<p class="small lg-honest">Weavon 0.2.0 beats Carta 0.0.16 on 9 of 11 workloads and uses lower peak RSS on all 11. Carta is 1.2 to 3.0 ms faster on highlighted JSON to HTML and JSON to LaTeX because <code>weavon-highlight</code> compiles for size.</p>
<div class="lg-foot">
<p class="small" id="lg-foot">{escape(data["foot"])}</p>
<div class="lg-links">
<a class="text-link" href="./data/benchmarks-{D.WEAVON_VERSION}.json"><span>Raw JSON</span>{icons.icon("arrow")}</a>
<a class="text-link" href="./benchmarks.html"><span>All 11 benchmarks</span>{icons.icon("arrow")}</a>
</div>
</div>
</div>
</div>
</section>"""


# --------------------------------------------------------------------------
# Verified parity and honest Known Limits (equal weight)


def checked_and_limits_html() -> str:
    caps = capabilities_summary()
    corpus = load_json("spec/corpus.json")["totals"]
    suite = load_json("spec/pandoc-testsuite.json")["totals"]
    c_pass, c_total = D.CONFORMANCE["passing"], D.CONFORMANCE["total"]
    share = c_pass / c_total
    in_p, in_t = caps["inputFormats"]["passing"], caps["inputFormats"]["total"]
    out_p, out_t = caps["outputFormats"]["passing"], caps["outputFormats"]["total"]
    hl = D.HIGHLIGHT_LANGUAGES
    facts = [
        (f"{fmt_int(c_pass)} / {fmt_int(c_total)}", "Conformance units equal Pandoc 3.13"),
        (f"{fmt_int(corpus['pass'])} / {fmt_int(corpus['units'])}", "Real-document conversions equal"),
        (f"{fmt_int(D.LUA['equal'])} / {fmt_int(D.LUA['total'])}", "Pandoc Lua 5.4 API names"),
        (f"{hl} / {hl}", "Built-in highlight languages"),
        (f"{fmt_int(suite['pass'])} / {fmt_int(suite['run'])}", "Pandoc test suite cases"),
        (f"{D.CRATES_FORBID_UNSAFE} / {D.CRATES}", "Workspace crates forbid unsafe_code"),
    ]
    fact_html = "".join(
        f'<div><dt class="num">{val}</dt><dd>{label}</dd></div>'
        for val, label in facts
    )
    limits_html = "".join(
        f'<li><h3>{escape(title)}</h3><p>{inline(body)}</p>'
        f'<a class="text-link" href="{href}"><span>{escape(link_label)}</span>{icons.icon("arrow")}</a></li>'
        for title, body, href, link_label in D.KNOWN_LIMITS
    )
    return f"""<section class="band home-band" id="checked" aria-labelledby="checked-title">
<div class="container">
{section_head("checked", "How Weavon is built, and where it stops.", f"Measured against Pandoc {D.PANDOC_VERSION} itself, with every deliberate difference listed up front.")}
<div class="trust-split">
<div class="trust-proof">
<div class="parity-head">
<div class="par-ring" style="--p:{share:.4f}">
<svg viewBox="0 0 240 240" aria-hidden="true" focusable="false">
<circle class="par-ticks" cx="120" cy="120" r="113" pathLength="100"/>
<circle class="par-ticks is-major" cx="120" cy="120" r="113" pathLength="100"/>
<circle class="par-track" cx="120" cy="120" r="98" pathLength="100"/>
<circle class="par-value" cx="120" cy="120" r="98" pathLength="100"/>
</svg>
<div class="par-read"><span class="par-pct">{100 * share:.2f}%</span><span class="par-cap">conformance units equal</span></div>
</div>
<p class="small par-note">{in_p} of {in_t} readers and {out_p} of {out_t} writers pass every test, with 0 regressions and 1 dynamic library on macOS (<code>{D.DYNAMIC_LIBS_MACOS[0]}</code>).</p>
</div>
<dl class="par-facts">{fact_html}</dl>
<a class="text-link" href="./dashboard.html"><span>Full compatibility report</span>{icons.icon("arrow")}</a>
</div>
<div class="trust-limits" id="limits" aria-labelledby="limits-title">
<h3 class="limits-heading" id="limits-title">Known limits</h3>
<ul class="limits-list">{limits_html}</ul>
</div>
</div>
</div>
</section>"""


# --------------------------------------------------------------------------
# Closing cmp byte-equality proof and colophon panda


def closing_proof_html() -> str:
    cmp_script = (
        f"curl -fsSL {SITE_URL}/install.sh | sh -s -- --as-pandoc\n"
        "make docs\n"
        "cmp <(pandoc README.md -t html) <(weavon --compat=pandoc-3.13 README.md -t html) && echo same"
    )
    return f"""<section class="band home-band" id="try" aria-labelledby="try-title">
<div class="container">
{section_head("try", "Test it on your own repository.", "If you keep Pandoc installed beside Weavon, line 3 proves byte equality on your own Markdown file.")}
<div class="closing-grid">
<div class="closing-terminal">
<div class="command closing-cmd"><pre class="term-panel"><code>{escape(cmp_script, quote=False)}</code></pre>
<button type="button" class="copy-button copy-btn" data-copy aria-label="Copy the verification commands">{ICON_COPY}{ICON_CHECK}<span class="visually-hidden copy-label">Copy</span></button></div>
<div class="closing-links">
<a class="btn btn-primary" href="./install.html"><span>All install methods</span></a>
<a class="text-link" href="./playground.html"><span>Playground</span>{icons.icon("arrow")}</a>
<a class="text-link" href="./benchmarks.html"><span>Benchmarks</span>{icons.icon("arrow")}</a>
<a class="text-link" href="./dashboard.html"><span>Compatibility</span>{icons.icon("arrow")}</a>
</div>
</div>
<div class="closing-colophon">
{panda("colophon", "panda--colophon")}
</div>
</div>
</div>
</section>"""


# --------------------------------------------------------------------------
# Subpage comparison charts (single accent vermilion + single rival warm gray)


def compare_value(metric: str, cell: tuple) -> float:
    return cell[0] if metric == "speed" else cell[1]


def compare_axis(scale: float, unit: str) -> str:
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
    skip_attr = ' data-skip=""' if mark == "skip" else ""
    return (
        f'<li class="cbar cbar-{key}" style="--v:{max(value / scale, 0.012):.4f}"{skip_attr} tabindex="0">'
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
    """Interactive metric switcher chart, rendered at full bar widths with zero scroll hiding."""
    chosen = [case for case in D.COMPETITOR_CASES if cases is None or case[0] in cases]
    if cases:
        chosen.sort(key=lambda case: cases.index(case[0]))
    else:
        chosen.sort(key=lambda case: case[0] != "md-html")
    counts = competitor_counts()
    total = len(D.COMPETITOR_CASES)
    size_scale = max(size for *_, size in D.COMPETITOR_TOOLS)
    size_bars = "".join(
        compare_bar(key, name, size, size_scale, f"{size / 1e6:.2f} MB", "plain",
                    f"{name} {version}, {fmt_int(size)} bytes.")
        for key, name, version, size in D.COMPETITOR_TOOLS
    )
    parity_bars = "".join(
        compare_bar(key, name, total if key == "pandoc" else counts[f"{key}_equal"], total,
                    "Reference" if key == "pandoc" else f'{counts[f"{key}_equal"]} of {counts[f"{key}_ran"]}',
                    "reference" if key == "pandoc" else ("equal" if counts[f"{key}_equal"] == total else "differs"),
                    "Pandoc 3.13 reference output." if key == "pandoc"
                    else f'{counts[f"{key}_equal"]} of {counts[f"{key}_ran"]} measured cases match Pandoc 3.13 byte for byte.')
        for key, name, _, _ in D.COMPETITOR_TOOLS
    )
    metrics = [
        ("speed", "Speed", "gauge", "".join(compare_group("speed", case) for case in chosen), True),
        ("memory", "Peak memory", "memory", "".join(compare_group("memory", case) for case in chosen), True),
        ("size", "Binary size", "size", f'<div class="compare-group"><h3 class="compare-title">Release binary size</h3><ul class="cbars">{size_bars}</ul>{compare_axis(size_scale / 1e6, "MB")}</div>', False),
        ("parity", "Pandoc parity", "equal", f'<div class="compare-group"><h3 class="compare-title">Byte-equal cases against Pandoc 3.13</h3><ul class="cbars">{parity_bars}</ul>{compare_axis(total, "count")}</div>', False),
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
        ran = counts[f"{key}_ran"]
        return f"{eq} of {ran} exact" if eq == ran else f"{eq} of {ran}"

    legend = "".join(
        f'<li class="legend-{key}"><span class="legend-name">{escape(name)} {escape(version)}</span>'
        f'<span class="legend-parity">{legend_status(key)}</span></li>'
        for key, name, version, _ in D.COMPETITOR_TOOLS
    )
    return (
        f'<figure class="compare" id="{chart_id}" data-compare>'
        f'<div class="compare-head"><div class="seg tab-list compare-tabs" role="tablist" aria-label="Metric">{"".join(tabs)}</div>'
        f'<label class="field compare-case"><span>Conversion</span><span class="select-wrap"><select data-compare-case>{options}</select>{icons.icon("chevron", "icon select-chevron")}</span></label></div>'
        f'<ul class="compare-legend">{legend}</ul>'
        f'{"".join(panels)}'
        '<figcaption>Apple Silicon ARM64 medians. Shorter bars win for speed, memory, and size.</figcaption></figure>'
    )


def efficiency_plot_svg() -> str:
    """Inline SVG scatter plot of 1 MB CommonMark to JSON time vs peak RSS (all 4 tools measured)."""
    cm_case = next(case for case in D.COMPETITOR_CASES if case[0] == "cm-json")
    cells = cm_case[3]
    counts = competitor_counts()
    x0, x1, y0, y1 = 84.0, 718.0, 44.0, 292.0
    min_ms, max_ms = 20.0, 1200.0
    max_rss = 260.0

    def sx(ms: float) -> float:
        return x0 + (math.log10(ms) - math.log10(min_ms)) / (math.log10(max_ms) - math.log10(min_ms)) * (x1 - x0)

    def sy(rss: float) -> float:
        return y1 - (rss / max_rss) * (y1 - y0)

    vgrid = []
    for tick in (20, 40, 80, 160, 320, 640, 1000):
        px = sx(tick)
        vgrid.append(
            f'<line x1="{px:.1f}" y1="{y0:.0f}" x2="{px:.1f}" y2="{y1:.0f}" class="svg-grid"/>'
            f'<text x="{px:.1f}" y="{y1 + 20:.0f}" text-anchor="middle" font-size="12" class="svg-tick">{tick:,}</text>'
        )
    hgrid = []
    for tick in (0, 65, 130, 195, 260):
        py = sy(tick)
        hgrid.append(
            f'<line x1="{x0:.0f}" y1="{py:.1f}" x2="{x1:.0f}" y2="{py:.1f}" class="svg-grid"/>'
            f'<text x="{x0 - 12:.0f}" y="{py + 4:.1f}" text-anchor="end" font-size="12" class="svg-tick">{tick}</text>'
        )

    zone_w = sx(90) - x0
    zone_h = y1 - sy(90)
    zone = (
        f'<rect x="{x0:.0f}" y="{sy(90):.1f}" width="{zone_w:.1f}" height="{zone_h:.1f}" rx="6" class="svg-zone"/>'
        f'<text x="{x0 + 12:.0f}" y="{sy(90) + 19:.1f}" font-size="12" class="svg-zone-label">Faster and leaner</text>'
    )

    label_offsets = {
        "weavon": (16, 4, "start"),
        "carta": (14, -18, "start"),
        "ferrodoc": (14, 18, "start"),
        "pandoc": (-16, 4, "end"),
    }
    points = []
    for key, name, _, _ in D.COMPETITOR_TOOLS:
        ms, rss, _ = cells[key]
        px, py = sx(ms), sy(rss)
        dx, dy, anchor = label_offsets[key]
        col = "var(--press)" if key == "weavon" else "var(--bar-rival)"
        if key == "weavon":
            marker = f'<circle cx="{px:.1f}" cy="{py:.1f}" r="8" fill="{col}" stroke="var(--paper)" stroke-width="2.5"/>'
            sub = f"{ms:.1f} ms, {rss:g} MiB, {counts['weavon_equal']} of 11 exact"
        elif key == "pandoc":
            marker = f'<rect x="{px - 6.5:.1f}" y="{py - 6.5:.1f}" width="13" height="13" rx="3" fill="{col}" stroke="var(--paper)" stroke-width="2"/>'
            sub = f"{ms:,.1f} ms, {rss:g} MiB, reference"
        else:
            marker = (
                f'<circle cx="{px:.1f}" cy="{py:.1f}" r="10.5" fill="none" stroke="{col}" stroke-width="1.5" stroke-dasharray="3 2.5"/>'
                f'<circle cx="{px:.1f}" cy="{py:.1f}" r="6" fill="{col}" stroke="var(--paper)" stroke-width="2"/>'
            )
            sub = f"{ms:.1f} ms, {rss:g} MiB, {counts[f'{key}_equal']} of {counts[f'{key}_ran']} exact"
        points.append(
            f'<g class="svg-point svg-point-{key}">{marker}'
            f'<text x="{px + dx:.1f}" y="{py + dy:.1f}" text-anchor="{anchor}" font-size="13.5" class="svg-label">{escape(name)}</text>'
            f'<text x="{px + dx:.1f}" y="{py + dy + 15:.1f}" text-anchor="{anchor}" font-size="11.5" class="svg-sublabel">{escape(sub)}</text></g>'
        )

    return (
        '<figure class="svg-card">'
        '<div class="svg-scroll">'
        '<svg class="bench-svg" viewBox="0 0 760 360" role="img" aria-labelledby="svg-eff-title svg-eff-desc">'
        '<title id="svg-eff-title">1 MB CommonMark to JSON median time against peak memory</title>'
        '<desc id="svg-eff-desc">Scatter plot comparing Weavon 0.2.0, Carta 0.0.16, ferrodoc 1.0.1, and Pandoc 3.13 on 1 MB CommonMark to JSON wall time and peak RSS.</desc>'
        f'{zone}{"".join(vgrid)}{"".join(hgrid)}'
        f'<line x1="{x0:.0f}" y1="{y1:.0f}" x2="{x1:.0f}" y2="{y1:.0f}" class="svg-axis"/>'
        f'<line x1="{x0:.0f}" y1="{y0:.0f}" x2="{x0:.0f}" y2="{y1:.0f}" class="svg-axis"/>'
        f'<text x="{(x0 + x1) / 2:.0f}" y="346" text-anchor="middle" font-size="12.5" class="svg-axis-title">Median wall time in ms, log axis for scatter readability (lower is faster)</text>'
        f'<text x="22" y="{(y0 + y1) / 2:.0f}" text-anchor="middle" font-size="12.5" transform="rotate(-90 22 {(y0 + y1) / 2:.0f})" class="svg-axis-title">Peak RSS in MiB (lower is leaner)</text>'
        f'{"".join(points)}'
        "</svg></div>"
        "<figcaption>1 MB CommonMark to JSON on Apple Silicon ARM64, the workload where all four tools ran in v0.2.0.</figcaption>"
        "</figure>"
    )


def binary_coverage_svg() -> str:
    """Inline SVG scatter plot of release binary size against byte-equal Pandoc parity."""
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
        f'<rect x="{x0:.0f}" y="{y0:.0f}" width="{zone_w:.1f}" height="{zone_h:.1f}" rx="6" class="svg-zone"/>'
        f'<text x="{x0 + 12:.0f}" y="{y0 + zone_h - 12:.0f}" font-size="12" class="svg-zone-label">Compact and exact</text>'
    )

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
        col = "var(--press)" if key == "weavon" else "var(--bar-rival)"
        if key == "weavon":
            marker = f'<circle cx="{px:.1f}" cy="{py:.1f}" r="8" fill="{col}" stroke="var(--paper)" stroke-width="2.5"/>'
            sub = f"{mb:.2f} MB, 52 readers, 77 writers, {eq} of {total} exact"
        elif key == "pandoc":
            marker = f'<rect x="{px - 6.5:.1f}" y="{py - 6.5:.1f}" width="13" height="13" rx="3" fill="{col}" stroke="var(--paper)" stroke-width="2"/>'
            sub = f"{mb:.1f} MB, 52 readers, 77 writers, reference"
        else:
            marker = f'<circle cx="{px:.1f}" cy="{py:.1f}" r="6.5" fill="{col}" stroke="var(--paper)" stroke-width="2"/>'
            extra = ", no LaTeX reader" if key == "ferrodoc" else ", +4.85 MB syntax dir"
            sub = f"{mb:.2f} MB, {eq} of {counts[f'{key}_ran']} exact{extra}"
        points.append(
            f'<g class="svg-point svg-point-{key}">{marker}'
            f'<text x="{px + dx:.1f}" y="{py + dy:.1f}" text-anchor="{anchor}" font-size="13.5" class="svg-label">{escape(name)}</text>'
            f'<text x="{px + dx:.1f}" y="{py + dy + 15:.1f}" text-anchor="{anchor}" font-size="11.5" class="svg-sublabel">{escape(sub)}</text></g>'
        )

    return (
        '<figure class="svg-card">'
        '<div class="svg-scroll">'
        '<svg class="bench-svg" viewBox="0 0 760 340" role="img" aria-labelledby="svg-cov-title svg-cov-desc">'
        '<title id="svg-cov-title">Release binary size against byte-equal Pandoc parity</title>'
        '<desc id="svg-cov-desc">Scatter plot comparing binary size in megabytes and byte-equal Pandoc parity for Weavon 0.2.0, Carta 0.0.16, ferrodoc 1.0.1, and Pandoc 3.13.</desc>'
        f'{zone}{"".join(vgrid)}{"".join(hgrid)}'
        f'<line x1="{x0:.0f}" y1="{y1:.0f}" x2="{x1:.0f}" y2="{y1:.0f}" class="svg-axis"/>'
        f'<line x1="{x0:.0f}" y1="{y0:.0f}" x2="{x0:.0f}" y2="{y1:.0f}" class="svg-axis"/>'
        f'<text x="{(x0 + x1) / 2:.0f}" y="326" text-anchor="middle" font-size="12.5" class="svg-axis-title">Release binary size in MB (smaller is leaner)</text>'
        f'<text x="24" y="{(y0 + y1) / 2:.0f}" text-anchor="middle" font-size="12.5" transform="rotate(-90 24 {(y0 + y1) / 2:.0f})" class="svg-axis-title">Byte-equal cases (higher is better)</text>'
        f'{"".join(points)}'
        "</svg></div>"
        "<figcaption>Weavon 0.2.0 pairs a 9.26 MB stripped binary (1 macOS dylib) with 52 readers, 77 writers, and 11 of 11 byte-equal cases.</figcaption>"
        "</figure>"
    )


def workload_speedup_svg(compact: bool = False) -> str:
    """Inline SVG linear horizontal speedup bar chart across all 11 v0.2.0 workloads."""
    rows = [(name, pandoc / weavon, weavon, pandoc) for name, weavon, pandoc, _, _ in D.WALL_ROWS]
    max_x = 55.0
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
            f'<rect x="{x0:.0f}" y="{cy - 9:.1f}" width="{x1 - x0:.0f}" height="18" rx="4" class="svg-bar-track"/>'
            f'<rect x="{x0:.0f}" y="{cy - 9:.1f}" width="{bw:.1f}" height="18" rx="4" class="svg-bar-fill"/>'
            f'<text x="{x0 + bw + 8:.1f}" y="{cy + 4:.1f}" font-size="12.5" class="svg-bar-val">{factor:.1f}x</text>'
            "</g>"
        )

    return (
        '<figure class="svg-card">'
        '<div class="svg-scroll">'
        f'<svg class="bench-svg" viewBox="0 0 {width} {height}" role="img" aria-labelledby="svg-spd-title svg-spd-desc">'
        '<title id="svg-spd-title">Weavon 0.2.0 speedup over Pandoc 3.13 across 11 workloads</title>'
        f'<desc id="svg-spd-desc">Linear horizontal bar chart showing Weavon 0.2.0 median wall-time speedup over Pandoc 3.13 from {min(speedups()):.1f}x to {max(speedups()):.1f}x on Apple Silicon ARM64.</desc>'
        f'{"".join(grid)}'
        f'<line x1="{x0:.0f}" y1="{top_pad - 6:.0f}" x2="{x0:.0f}" y2="{y1:.0f}" class="svg-axis"/>'
        f'{"".join(bars)}'
        f'<text x="{(x0 + x1) / 2:.0f}" y="{height - 6}" text-anchor="middle" font-size="12.5" class="svg-axis-title">Median wall-time speedup over Pandoc 3.13 (higher is faster)</text>'
        "</svg></div>"
        "<figcaption>Quiet Apple Silicon ARM64 medians across 11 workloads (1 MB inputs, 106 KB DOCX). Every output matches Pandoc 3.13 byte for byte.</figcaption>"
        "</figure>"
    )


RINGS = [
    ("Conformance units", D.CONFORMANCE["passing"], D.CONFORMANCE["total"]),
    ("Lua 5.4 API names", D.LUA["equal"], D.LUA["total"]),
    ("Server units", D.SERVER["matrixEqual"], D.SERVER["matrixTotal"]),
    ("Real documents", None, None),
]


def parity_rings() -> str:
    """Returns the four parity rings, drawn at full value immediately."""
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
    return f'<ul class="rings">{"".join(items)}</ul>'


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
    """The interactive drop-in showcase on the migration guide."""
    proof = [
        ("filter", "Lua 5.4 and WASM filters", f"All {D.LUA['total']} Pandoc Lua APIs plus sandboxed `.wasm` filters."),
        ("book", "Citations", "`--citeproc` with CSL 1.0.2 styles."),
        ("server", "HTTP, MCP, and LSP", "Drops in for `pandoc-server` and adds `weavon mcp` and `weavon lsp`."),
        ("equal-ok", "Same output", f"{fmt_int(D.CONFORMANCE['passing'])} of {fmt_int(D.CONFORMANCE['total'])} conformance units equal."),
    ]
    items = "".join(
        f'<li style="--i:{index}">{icons.icon(glyph)}<div><h3>{title}</h3><p>{inline(text)}</p></div></li>'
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
                ("out", "Wrote paper.html in 62.6 ms (byte-equal to Pandoc 3.13)"),
                ("cursor", "pandoc notes.md --lua-filter count.lua -o notes.docx"),
            ],
        ),
        (
            "pdf",
            "Embedded PDF",
            "pdf",
            [
                ("cmd", "weavon report.md --pdf-engine=embedded --pdf-preset=report -o report.pdf"),
                ("out", "Wrote report.pdf (PDF 1.7, PDF/A-2u, PDF/UA-1, Croscore fonts)"),
                ("comment", "# Reproducible bytes in CI and Docker with no TeX Live"),
                ("cmd", "SOURCE_DATE_EPOCH=1700000000 weavon report.md --pdf-engine=embedded -o report.pdf"),
                ("cursor", "weavon setup --fonts cjk,arabic"),
            ],
        ),
        (
            "diff",
            "Semantic Diff",
            "diff",
            [
                ("cmd", 'weavon diff contract-v1.docx contract-v2.docx --author "Legal" -o redline.docx'),
                ("out", "Compared 48 blocks, wrote native <w:ins> and <w:del> tracked changes"),
                ("comment", "# Or configure Git diffs for Office and PDF files"),
                ("cmd", "weavon git-setup"),
                ("cursor", "weavon diff old.md new.md -o redline.pdf"),
            ],
        ),
        (
            "server",
            "Server and MCP",
            "server",
            [
                ("cmd", "weavon server --port 3030"),
                ("out", "Listening on 127.0.0.1:3030 (pandoc-server + /v1/* + sandboxed Lua)"),
                ("cmd", 'curl --data-binary @paper.md "http://localhost:3030/v1/convert?to=pdf" -o paper.pdf'),
                ("out", "HTTP 200 application/pdf (28.4 KB)"),
                ("cursor", "weavon mcp --root ./docs"),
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
        f'<ul class="proof">{items}</ul>'
        f'<div class="terminal terminal-switcher">{peek()}'
        '<div class="terminal-head">'
        '<div class="terminal-dots" aria-hidden="true"><span></span><span></span><span></span></div>'
        f'<div class="tab-list terminal-tabs" role="tablist" aria-label="Workflow">{"".join(tabs)}</div>'
        "</div>"
        f'{"".join(panels)}'
        "</div></div>"
    )


def install_more() -> str:
    sections = []
    for key, label, cards in site_copy.INSTALL_MORE:
        body = "".join(
            f'<article class="install-card" id="{card_id}">'
            f'<h3>{icons.icon(card_glyph)}<span>{escape(title)}</span></h3><p>{inline(text)}</p>{code_block(code)}</article>'
            for card_id, card_glyph, title, text, code in cards
        )
        sections.append(
            f'<section id="{key}" aria-labelledby="{key}-title"><h2 id="{key}-title">{escape(label)}</h2>'
            f'<div class="install-group">{body}</div></section>'
        )
    return "\n".join(sections)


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
        "coldStart": D.COLD_START,
        "wallTime": {
            "method": D.WALL_METHOD,
            "unit": "ms",
            "rows": [
                {"name": name, "weavonMs": weavon, "pandocMs": pandoc, "weavonPeakRssMiB": w_rss, "pandocPeakRssMiB": p_rss, "speedup": round(pandoc / weavon, 1)}
                for name, weavon, pandoc, w_rss, p_rss in D.WALL_ROWS
            ],
        },
        "v010Comparison": {slug: {"medianMs": ms, "peakRssMiB": rss} for slug, (ms, rss) in D.V010_WALL_BY_SLUG.items()},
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
        "description": "An independent document converter in Rust compatible with Pandoc 3.13.",
        "url": ORIGIN,
        "repository": REPO,
        "version": D.WEAVON_VERSION,
        "release": f"{RELEASES}/tag/v{D.WEAVON_VERSION}",
        "compatibleWith": f"Pandoc {D.PANDOC_VERSION}",
        "language": "Rust",
        "license": "MIT OR Apache-2.0",
        "affiliation": "Independent project. Not affiliated with or endorsed by John MacFarlane or the Pandoc project.",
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
            {"claim": f"On quiet Apple Silicon ARM64 medians across 11 workloads (1 MB inputs, 106 KB DOCX), Weavon 0.2.0 is {t['speed_span']} faster than Pandoc 3.13 and uses 5.6 to 19.2 times lower peak RSS.", "source": "docs/BENCHMARKS.md"},
            {"claim": "The stripped ARM64 dist binary is 9,256,784 bytes (9.26 MB, 8.83 MiB), 120.7 KB smaller than v0.1.0, 21.1 times smaller than Pandoc 3.13 (195.35 MB), and links only /usr/lib/libSystem.B.dylib on macOS.", "source": "docs/BENCHMARKS.md"},
            {"claim": "Weavon 0.2.0 beats Carta 0.0.16 on 9 of 11 workloads, uses lower peak RSS on all 11 of 11, and matches Pandoc 3.13 byte for byte in all 11 cases (Carta matches 4 default; Carta is 1.2 to 3.0 ms faster on highlighted json-html and json-latex).", "source": "docs/BENCHMARKS.md"},
            {"claim": "47 of 50 workspace crates enforce #![forbid(unsafe_code)], and v0.2.0 adds embedded PDF presets and Croscore fonts, lossless DOCX and PPTX round-trip, sandboxed WASM filters, PyO3 and N-API bindings, MCP, LSP, preview, extract, and redact.", "source": "README.md"},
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
    """Type-foundry proof-sheet Open Graph card on warm archival paper."""
    serif = "Georgia, 'Iowan Old Style', 'Times New Roman', serif"
    sans = "-apple-system, BlinkMacSystemFont, ui-sans-serif, system-ui, Helvetica, Arial, sans-serif"
    mono = "ui-monospace, 'SF Mono', Menlo, Consolas, monospace"
    mark = brand.head_body(brand.LIGHT)
    t = facts_tokens()
    return f"""<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1200 630" width="1200" height="630">
<title>Weavon {D.WEAVON_VERSION}, Pandoc 3.13 output {t["speed_min"]}x to {t["speed_max"]}x faster</title>
<rect width="1200" height="630" fill="#f7f4ee"/>
<line x1="76" y1="146" x2="1124" y2="146" stroke="#161513" stroke-opacity="0.16" stroke-width="1"/>
<line x1="76" y1="518" x2="1124" y2="518" stroke="#161513" stroke-opacity="0.16" stroke-width="1"/>
<g transform="translate(76 74) scale(1.65)">{mark}</g>
<text x="144" y="114" fill="#161513" font-family="{serif}" font-size="40" font-weight="600" letter-spacing="-1">Weavon</text>
<text x="1124" y="112" text-anchor="end" fill="#544f46" font-family="{mono}" font-size="22">v{D.WEAVON_VERSION} · Pandoc {D.PANDOC_VERSION} compatible</text>
<text font-family="{serif}" font-size="68" font-weight="400" letter-spacing="-2.2" fill="#161513"><tspan x="76" y="246">Pandoc 3.13 output,</tspan><tspan x="76" y="324" fill="#a93220">{t["speed_min"]}x to {t["speed_max"]}x faster.</tspan></text>
<text x="76" y="392" fill="#3f3b35" font-family="{sans}" font-size="24">65,891 of 65,937 test units equal · 9.26 MB binary · PDF without TeX</text>
<text x="76" y="454" fill="#161513" font-family="{sans}" font-size="18" font-weight="600">Weavon 0.2.0</text>
<rect x="230" y="438" width="22" height="20" rx="3" fill="#a93220"/>
<text x="266" y="454" fill="#161513" font-family="{mono}" font-size="18" font-weight="600">62.6 ms</text>
<text x="76" y="492" fill="#544f46" font-family="{sans}" font-size="18">Pandoc 3.13</text>
<rect x="230" y="476" width="730" height="20" rx="3" fill="#8a8478"/>
<text x="974" y="492" fill="#544f46" font-family="{mono}" font-size="18">2,300.0 ms</text>
<text x="76" y="572" fill="#544f46" font-family="{sans}" font-size="22">MIT or Apache-2.0 · 47 of 50 crates forbid unsafe_code</text>
<text x="1124" y="572" text-anchor="end" fill="#a93220" font-family="{mono}" font-size="24" font-weight="600">weavon.org</text>
</svg>
"""


# --------------------------------------------------------------------------
# HTML helpers


def inline(text: str) -> str:
    parts = text.split("`")
    if len(parts) % 2 == 0:
        raise SystemExit(f"unbalanced backticks: {text}")
    return "".join(code_span(part) if index % 2 else escape(part, quote=False) for index, part in enumerate(parts))


def code_span(text: str) -> str:
    klass = ' class="long"' if len(text) > 28 else ""
    return f"<code{klass}>{escape(text)}</code>"


def code_paths(text: str) -> str:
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


# Zero-flash theme and JS-marker inline script. Runs synchronously after CSS
# so the saved or OS color theme applies before the first paint.
JS_SCRIPT = (
    '<script>(function(){var r=document.documentElement;r.classList.add("js");'
    'try{var t=localStorage.getItem("weavon-theme");'
    'if(t==="dark"||t==="light"){r.dataset.theme=t;}'
    'else if(matchMedia("(prefers-color-scheme:dark)").matches){r.dataset.theme="dark";}'
    'else{r.dataset.theme="light";}}catch(e){r.dataset.theme="light";}})()</script>'
)

FONTS = ["newsreader-latin.woff2", "instrument-sans-latin.woff2"]

ICON_REPO = icons.icon("github")
ICON_COPY = icons.icon("copy", "icon icon-copy")
ICON_CHECK = icons.icon("check", "icon icon-check")
ICON_SUN = icons.icon("sun", "icon icon-sun")
ICON_MOON = icons.icon("moon", "icon icon-moon")


def install_widget(widget_id: str, tabs: list[tuple], *, compact: bool = False, extra_menu: str = "") -> str:
    """OS-aware tabbed install pill with `--as-pandoc` toggle and optional More menu."""
    buttons, panels = [], []
    for index, (key, label, base_cmd, pandoc_cmd, note, system) in enumerate(tabs):
        selected = "true" if index == 0 else "false"
        os_attr = f' data-os="{system}"' if system else ""
        buttons.append(
            f'<button type="button" role="tab" id="{widget_id}-tab-{key}" aria-controls="{widget_id}-{key}" aria-selected="{selected}"{os_attr}>'
            f'{escape(label)}</button>'
        )
        note_html = f'<p class="panel-note">{inline(note)}</p>' if note and not compact else ""
        prompt = "PS&gt; " if key == "windows" else "$ "
        panels.append(
            f'<div role="tabpanel" class="install-panel" id="{widget_id}-{key}" aria-labelledby="{widget_id}-tab-{key}">'
            f'<p class="panel-label">{escape(label)}</p>'
            f'<div class="command install-cmd" data-base-cmd="{escape(base_cmd)}" data-pandoc-cmd="{escape(pandoc_cmd)}">'
            f'<pre class="term-panel"><span class="term-prompt" aria-hidden="true">{prompt}</span><code>{escape(base_cmd.strip(), quote=False)}</code></pre>'
            f'<button type="button" class="copy-button copy-btn" data-copy aria-label="Copy the {escape(label)} command">{ICON_COPY}{ICON_CHECK}<span class="visually-hidden copy-label">Copy</span></button></div>'
            f"{note_html}</div>"
        )
    toggle_id = f"{widget_id}-as-pandoc"
    more_html = (
        f'<details class="fold install-more-menu"><summary>More methods</summary><div class="install-more-panel">{extra_menu}</div></details>'
        if extra_menu
        else ""
    )
    klass = "install-widget install" if compact else "install-widget"
    return (
        f'<div class="{klass}" id="{widget_id}" data-install>'
        f'<div class="install-head"><div class="seg tab-list" role="tablist" aria-label="Install method">{"".join(buttons)}</div></div>'
        f'{"".join(panels)}'
        f'<div class="install-foot"><label class="check install-pandoc-toggle" for="{toggle_id}">'
        f'<input id="{toggle_id}" type="checkbox" data-as-pandoc><span>Also install as <code>pandoc</code></span></label>{more_html}</div>'
        f'<noscript><p class="panel-note">Drop-in Pandoc install <code>{escape(site_copy.INSTALL_AS_PANDOC, quote=False)}</code></p></noscript>'
        "</div>"
    )


def header(page: str) -> str:
    links = []
    for href, label, target in NAV:
        current = ' aria-current="page"' if target == page else ""
        extra = ' class="opt-overview"' if target == "index.html" else ""
        links.append(f'<a href="{href}"{extra}{current}>{label}</a>')
    return f"""<a class="skip-link" href="#main">Skip to content</a>
<div class="scroll-progress" aria-hidden="true"></div>
<header class="topbar site-header">
<div class="topbar-inner">
<a class="brand" href="./" aria-label="Weavon home">{INLINE_MARK}<span>Weavon</span></a>
<nav class="nav site-nav" aria-label="Main">{"".join(links)}</nav>
<div class="topbar-actions">
<a class="icon-btn" href="{REPO}" aria-label="Weavon source code on GitHub">{ICON_REPO}</a>
<button type="button" class="icon-btn theme-switch" id="theme-toggle" aria-label="Switch color theme" aria-pressed="false">{ICON_MOON}{ICON_SUN}</button>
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
<span>Weavon {D.WEAVON_VERSION}. MIT or Apache-2.0. Independent project, not affiliated with or endorsed by John MacFarlane or the Pandoc project.</span>
<span>Weavon owes its design to John MacFarlane and the Pandoc contributors. Upstream notices live in <code>THIRD_PARTY_NOTICES.md</code>.</span>
</div>
</footer>"""


def head(page: str, title: str, description: str, og_type: str, graph: list[dict] | None, scripts: list[str], robots: str = "index,follow,max-image-preview:large,max-snippet:-1", base: str | None = None) -> str:
    url = canonical(page)
    title, description = fill(title), fill(description)
    base_tag = f'<base href="{base}">\n' if base else ""
    module_tags = "\n".join(f'<script type="module" src="./{name}"></script>' for name in ["app.js", *scripts])
    ld = f"\n{json_ld(graph)}" if graph else ""
    t, d = escape(title), escape(description)
    preload = "".join(f'<link rel="preload" href="./assets/fonts/{name}" as="font" type="font/woff2" crossorigin>\n' for name in FONTS)
    return f"""<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
{base_tag}<title>{t}</title>
<meta name="description" content="{d}">
<meta name="robots" content="{robots}">
<meta name="color-scheme" content="light dark">
<meta name="theme-color" content="#f7f4ee" media="(prefers-color-scheme: light)">
<meta name="theme-color" content="#131211" media="(prefers-color-scheme: dark)">
<link rel="canonical" href="{url}">
<link rel="alternate" type="text/markdown" href="{SITE_URL}/llms.txt" title="LLMs.txt">
<link rel="alternate" type="text/markdown" href="{SITE_URL}/llms-full.txt" title="LLMs full reference">
<link rel="alternate" type="application/json" href="./data/facts.json" title="Weavon facts">
<link rel="alternate" type="application/atom+xml" href="./feed.xml" title="Weavon releases">
<link rel="manifest" href="./manifest.webmanifest">
<link rel="icon" type="image/svg+xml" href="./assets/favicon.svg">
{preload}<link rel="stylesheet" href="./styles.css">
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
{JS_SCRIPT}{ld}
{module_tags}
</head>"""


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
    return f'<section class="band" id="faq" aria-labelledby="faq-title">\n<h2 class="band-title" id="faq-title">{title}</h2>\n<div class="faq-list faq">\n{items}\n</div>\n</section>'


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
        "description": "An independent document converter in Rust compatible with Pandoc 3.13. It reads 52 formats, writes 77 formats, and adds embedded PDF, MCP, LSP, and WASM filters.",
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
            "Lua 5.4 filters (468 of 468 APIs) and pure-Rust sandboxed WebAssembly filters",
            "Embedded PDF 1.7, PDF/A-2u, and PDF/UA-1 engine with bundled Croscore fonts and presets",
            "Lossless DOCX and PPTX round-trip and semantic tracked-changes diff",
            "Native MCP server (weavon mcp), LSP server (weavon lsp), and hot-reload preview",
            "Native weavon extract, deterministic weavon redact, and weavon git-setup",
            "Zero-copy PyO3 Python, N-API Node.js, and client-side WebAssembly bindings",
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
    chapters = chapter_nav(spec["chapters"]) if spec.get("chapters") else ""
    if "widget" in spec:
        head_html = f"""<header class="page-head install-head">
<h1>{spec["h1"]}</h1>
<p class="direct-answer">{inline(fill(spec["answer"]))}</p>
<div class="install-stage">{peek()}{install_widget("install-widget", spec["widget"])}</div>
</header>"""
    else:
        art = f'<div class="page-art">{panda(spec["art"])}</div>' if spec.get("art") else ""
        klass = "page-head has-art" if art else "page-head"
        head_html = f"""<header class="{klass}">
<div class="page-head-copy">
<h1>{spec["h1"]}</h1>
<p class="direct-answer">{inline(fill(spec["answer"]))}</p>
</div>
{art}
</header>"""
    if chapters:
        return f"""<div class="wrap">
{head_html}
</div>
{chapters}
<div class="wrap">
<div class="article">
{body}
{faqs}
</div>
</div>"""
    return f"""<div class="wrap">
{head_html}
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
        share = max(weavon / pandoc, 0.008)
        items.append(
            f'<li class="bar-row"><span class="bar-name">{escape(name)}</span><div class="bar-pair">'
            f'<div class="bar bar-weavon"><span class="bar-track"><span class="bar-fill" style="--w:{share:.3f}"></span></span>'
            f'<span class="bar-value">{fmt_ms(weavon)}</span></div>'
            f'<div class="bar bar-pandoc"><span class="bar-track"><span class="bar-fill" style="--w:1"></span></span>'
            f'<span class="bar-value">{fmt_ms(pandoc)}</span></div></div></li>'
        )
    legend = '<ul class="legend"><li class="legend-weavon">Weavon 0.2.0</li><li>Pandoc 3.13</li></ul>'
    return legend + '\n<ul class="bars">\n' + "\n".join(items) + "\n</ul>"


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
        ("size", f'{weavon_size["bytes"] / 1e6:.2f} MB', "Weavon 0.2.0 stripped binary (120.7 KB smaller than v0.1.0)"),
        ("package", f'{sizes["Pandoc 3.13 release binary"]["mib"]:.1f} MiB', "Pandoc 3.13 release binary"),
        ("globe", f'{wasm_core["gzipBytes"] / 2**20:.2f} MiB', "Core browser bundle, gzipped"),
        ("pdf", f'{wasm_pdf["gzipBytes"] / 2**20:.2f} MiB', "Browser bundle with PDF, gzipped"),
    ])
    return f"""<section id="compare" aria-labelledby="compare-title">
<h2 id="compare-title">Weavon 0.2.0, Carta, ferrodoc, and Pandoc on one computer</h2>
<p class="prose">Weavon 0.2.0 matches Pandoc 3.13 bytes in all 11 workloads, lowers peak RSS against every rival, and beats Carta on 9 of 11 workloads.</p>
<!--compare-->
<details class="fold"><summary>Full table and method</summary>
<p class="prose">All tools ran in one quiet Apple Silicon ARM64 session, and each output was compared byte for byte against Pandoc 3.13. Carta matched Pandoc in [[carta_equal]] of 11 cases, and ferrodoc matched in [[ferrodoc_equal]] of [[ferrodoc_ran]] measured cases.</p>
{table("bench-competitors", f"Median wall time, peak RSS, and parity with Pandoc 3.13 on {escape(cm['date'])}.", comp_headers, competitor_rows(data))}
<ul class="prose small muted">{comp_notes}<li>{escape(cm["runner"])} {escape(cm["load"])}</li><li>{escape(cm["binaries"])}</li></ul>
</details>
</section>
<section id="wall-time" aria-labelledby="wall-time-title">
<h2 id="wall-time-title">Wall time on 1 MB documents</h2>
<p class="prose">Weavon 0.2.0 is [[speed_span]] faster than Pandoc 3.13 in median wall time, with process start included.</p>
<!--svg-speedup-->
{bars_html(D.WALL_ROWS)}
<details class="fold"><summary>Table and method</summary>
{table("bench-wall", f"Median wall time and peak memory on {escape(m['date'])}. Peak RSS includes the shared libraries on macOS.", [("Conversion", False), ("Weavon 0.2.0", True), ("Pandoc 3.13", True), ("Speedup", True), ("Weavon peak RSS", True), ("Pandoc peak RSS", True)], wall_rows)}
<ul class="prose small muted"><li>The computer is a {escape(m["machine"])}, with {escape(m["os"])}.</li><li>{inline(m["weavonBuild"])}</li><li>The Pandoc program is {escape(m["pandoc"])}.</li><li>{inline(m["runs"])}</li><li>{inline(m["binaryLocation"])} {inline(m["output"])}</li><li>Cold start (--version) takes 2.65 ms and 2.5 MiB RSS, beating Carta 0.0.16 (2.74 ms, 3.4 MiB) and Pandoc 3.13 (29.94 ms, 36.7 MiB).</li></ul>
</details>
</section>
<section id="corpus" aria-labelledby="corpus-title">
<h2 id="corpus-title">Real-document corpus</h2>
<p class="prose">230 real documents in 3 formats, built in parallel and checked byte for byte.</p>
{table("bench-corpus", "The real-document corpus of 230 documents and 3 output formats, with 690 conversions in each pass.", [("Mode", False), ("Jobs", True), ("Program", False), ("CPU seconds", True), ("Elapsed wall seconds", True), ("Documents per second", True), ("Max peak MiB", True), ("Equal outputs", True)], corpus_rows)}
<details class="fold"><summary>How the corpus counts errors</summary>
<p class="prose small muted">{escape(rel["corpusNote"])}</p>
</details>
</section>
<section id="memory" aria-labelledby="memory-title">
<h2 id="memory-title">Peak memory</h2>
<p class="prose">Weavon 0.2.0 uses [[rss_weavon]] of peak memory on 1 MB inputs, and Pandoc uses [[rss_pandoc]].</p>
<div class="svg-charts is-wide">
<!--svg-efficiency-->
</div>
</section>
<section id="size" aria-labelledby="size-title">
<h2 id="size-title">Program and bundle size</h2>
{tiles}
<div class="svg-charts is-wide">
<!--svg-coverage-->
</div>
<details class="fold"><summary>Exact sizes</summary>
{table("bench-size", "Size of the stripped ARM64 program.", [("Build", False), ("Bytes", True), ("MiB", True)], size_rows)}
<p class="prose">The stripped ARM64 v0.2.0 binary is 9,256,784 bytes (9.26 MB, 8.83 MiB), 120.7 KB smaller than v0.1.0, and links only <code>/usr/lib/libSystem.B.dylib</code> on macOS.</p>
{table("bench-wasm", "WebAssembly bundles (core Markdown and HTML, plus PDF).", [("Bundle", False), ("Raw bytes", True), ("gzip -9 bytes", True)], wasm_rows)}
<p class="prose">In Node.js v22.23.2, the dist WebAssembly core bundle converts 100 KB Markdown to HTML in 9.62 ms and 100 KB CommonMark to HTML in 6.48 ms, while adding the pdf feature gives 2.04 MiB gzipped.</p>
</details>
</section>
<section id="in-process" aria-labelledby="in-process-title">
<h2 id="in-process-title">Conversion in one process</h2>
<p class="prose">Paired library calls of <code>weavon::pipeline::convert_bytes</code> show about 9 ms of process-start and file-read overhead avoided inside a host process.</p>
{table("bench-process", "Median of 15 paired library calls and command-line runs on 1 MB inputs.", [("Conversion", False), ("In one process", True), ("Command line", True)], proc_rows)}
</section>
<section id="release" aria-labelledby="release-title">
<h2 id="release-title">Historical release 0.1.0 CPU baseline</h2>
<p class="prose">CPU time is user plus system time from the 0.1.0 release dataset, preserved here for longitudinal comparison.</p>
{table("bench-release-summary", f"Release 0.1.0 summary, {escape(rm['date'])}.", [("Measurement", False), ("Weavon", True), ("Pandoc", True), ("Weavon to Pandoc ratio", True)], summary_rows)}
<details class="fold"><summary>Each benchmark</summary>
<p class="prose">{escape(rm["load"])} Each benchmark has at least 15 timed runs of each program in alternating order. The input <code>doc-xN</code> repeats one Markdown section N times, and the tool reports a ratio with its 95% confidence interval only when the two outputs are equal.</p>
{table("bench-release", "Release 0.1.0 conversion benchmarks, with CPU time in ms and peak memory in MiB.", [("Benchmark", False), ("Input bytes", True), ("Weavon median CPU", True), ("Pandoc median CPU", True), ("Weavon to Pandoc ratio (95% CI)", True), ("Weavon peak MiB, median and max", True), ("Pandoc peak MiB, median and max", True), ("Equal output", False)], conv_rows)}
<ul class="prose small muted">{notes}</ul>
</details>
</section>
<section id="method" aria-labelledby="method-title">
<h2 id="method-title">Run the benchmarks yourself</h2>
<p class="prose"><code>docs/BENCHMARKS.md</code> has the commands, statistics, and raw data, and <a href="./data/benchmarks-{D.WEAVON_VERSION}.json">benchmarks-{D.WEAVON_VERSION}.json</a> holds the machine-readable tables.</p>
{code_block(f'''python3 tools/bench/make_inputs.py --oracle "$WEAVON_ORACLE_PANDOC" --out-dir BENCH/inputs
cp benchmarks/launch.toml BENCH/launch.toml
cargo build --profile dist -p weavon-cli
env -u GHCRTS python3 tools/bench/run.py --program target/dist/weavon \\
  --compare "$WEAVON_ORACLE_PANDOC" --expect-equal --runs 15 --max-runs 30 \\
  --benchmarks BENCH/launch.toml --out benchmarks/results/{D.WEAVON_VERSION}-macos-arm64.json''', "Benchmark commands")}
<noscript><p class="noscript-note">Every chart and table on this page is static HTML. JavaScript adds the metric tabs and the theme switch.</p></noscript>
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
<p class="prose muted small">Measured for Weavon {latest["measuredRelease"]} on {latest["measuredDate"]}. Equal means the same output, warnings, and exit code. Data lives in <a href="./data/latest.json">latest.json</a> and <a href="./data/dashboard.schema.json">dashboard.schema.json</a>.</p>
</section>
<section id="filter" aria-labelledby="filter-title">
<h2 id="filter-title">Filter the tables</h2>
<div class="filters">
<label class="field"><span>Name or text</span><input id="filter-text" type="search" placeholder="docx" autocomplete="off"></label>
<label class="field"><span>Status</span><span class="select-wrap"><select id="filter-status"><option value="all">All</option><option value="pass">Pass</option><option value="partial">Partial</option><option value="na">Not applicable</option></select>{icons.icon("chevron", "icon select-chevron")}</span></label>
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
<p class="prose">{D.CONFORMANCE["deliberate"]} conformance units differ on purpose, and {D.CONFORMANCE["regressions"]} units regress. Each deliberate unit has a GPL data part or an oracle crash.</p>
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
    chevron = icons.icon("chevron", "icon select-chevron")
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
<div class="tool-controls">
<div class="toolbar">
<div class="tab-list" role="tablist" id="pg-modes" aria-label="Operation">{tab_html}</div>
<label class="field"><span>Example</span><span class="select-wrap"><select id="pg-preset"></select>{chevron}</span></label>
<label class="check"><input id="pg-auto" type="checkbox" checked> Auto-run</label>
<button id="pg-run" class="button btn-primary" type="button" disabled aria-keyshortcuts="Control+Enter Meta+Enter">Run</button>
</div>
<div class="options" role="tabpanel" id="pg-opt-convert" aria-labelledby="pg-tab-convert">
<label class="field"><span>From</span><span class="select-wrap"><select id="pg-from">
<option value="markdown">Pandoc Markdown</option><option value="commonmark">CommonMark</option><option value="gfm">GitHub Markdown</option><option value="commonmark_x">CommonMark with extensions</option><option value="html">HTML</option><option value="json">Pandoc JSON</option><option value="pdf" data-native="true">PDF (open a file)</option><option value="auto" data-native="true">Detect the format</option>
</select>{chevron}</span></label>
<label class="field"><span>To</span><span class="select-wrap"><select id="pg-to">
<option value="html">HTML (MathML)</option><option value="html-svg" data-native="true">HTML with SVG math</option><option value="markdown">Pandoc Markdown</option><option value="commonmark">CommonMark</option><option value="gfm">GitHub Markdown</option><option value="plain">Plain text</option><option value="json">Pandoc JSON</option><option value="pdf" data-native="true">PDF 1.7</option>
</select>{chevron}</span></label>
<label class="check"><input id="pg-standalone" type="checkbox"> Standalone</label>
<label class="check"><input id="pg-main" type="checkbox" data-native="true"> Main content only</label>
<label class="check"><input id="pg-compat" type="checkbox"> Pandoc 3.13 compat mode</label>
</div>
<div class="options" role="tabpanel" id="pg-opt-diff" aria-labelledby="pg-tab-diff">
<label class="field"><span>Output</span><span class="select-wrap"><select id="pg-diff-to"><option value="html">HTML with ins and del</option><option value="criticmarkup">CriticMarkup</option><option value="markdown">Markdown</option><option value="json">JSON</option><option value="pdf">PDF redline</option></select>{chevron}</span></label>
</div>
<div class="options" role="tabpanel" id="pg-opt-chunk" aria-labelledby="pg-tab-chunk">
<label class="field"><span>Maximum tokens</span><input id="pg-max-tokens" type="number" min="8" max="8192" value="512"></label>
<label class="field"><span>Overlap tokens</span><input id="pg-overlap" type="number" min="0" max="4096" value="0"></label>
</div>
<div class="options" role="tabpanel" id="pg-opt-lint" aria-labelledby="pg-tab-lint">
<label class="field"><span>Format</span><span class="select-wrap"><select id="pg-lint-format"><option value="human">Human</option><option value="sarif">SARIF 2.1.0</option><option value="json">JSON</option></select>{chevron}</span></label>
</div>
<div class="options" role="tabpanel" id="pg-opt-sniff" aria-labelledby="pg-tab-sniff">
<p class="small muted">Weavon reads the first bytes and names the input format.</p>
</div>
<div class="tool-status-bar"><p id="pg-status" class="tool-status" role="status" aria-live="polite">The playground needs JavaScript.</p></div>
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
<p class="drop-hint" id="pg-drop-hint">Drop a Markdown, HTML, JSON, text, or PDF file here. Your file stays in this tab.</p></div>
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
<p class="small muted">The module is the <code>weavon-wasm</code> crate with the <code>pdf</code> feature. It reads Markdown, HTML, JSON, and PDF, and writes those formats plus plain text and PDF 1.7. Press Ctrl+Enter or Command+Enter to run.</p>
</div>
</div>"""


def hero_lines(h1: str) -> str:
    return "<br>".join(line.strip() for line in h1.split("<br>"))


def index_main(spec: dict) -> str:
    """The Show HN homepage: claim plus race chart, workbench, benchmarks, workflows, parity plus known limits, cmp proof, FAQ."""
    return f"""{hero_html(spec)}
{workbench_html()}
{ledger_html()}
{modes_and_workflows_html()}
{checked_and_limits_html()}
{closing_proof_html()}
<div class="container home-faq">
{press_rule()}
{faq_html(spec["faqs"], "Common questions.")}
</div>"""


def render_index() -> str:
    spec = site_copy.INDEX
    graph = [organization(), website(), software(), faq_page("index.html", spec["faqs"])]
    return page_html("index.html", {**spec, "og_type": "website", "scripts": ["index.js"]}, index_main(spec), graph)


def render_benchmarks(data: dict) -> str:
    spec = dict(site_copy.BENCHMARKS)
    spec["body"] = benchmarks_body(data)
    spec["chapters"] = BENCH_CHAPTERS
    spec["dataset"] = dataset(
        "benchmarks.html",
        f"Weavon {D.WEAVON_VERSION} benchmarks against Pandoc 3.13",
        "Quiet Apple Silicon ARM64 medians, peak memory, binary size, and WebAssembly bundle size of Weavon 0.2.0, Weavon 0.1.0, Pandoc 3.13, Carta, and ferrodoc.",
        [f"data/benchmarks-{D.WEAVON_VERSION}.json"],
        ["median wall time", "CPU time", "peak resident set size", "binary size", "gzip bundle size"],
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
        "description": "A PDF 1.7, PDF/A-2u, and PDF/UA-1 writer in pure Rust inside Weavon with bundled Croscore fonts, presets, and SVG vectors.",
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
    links = "".join(f'<li><a href="{href}">{label}</a></li>' for href, label in FOOTER_PRIMARY[:5] + FOOTER_MORE[:8])
    copy = site_copy.NOT_FOUND
    main = f"""<div class="container not-found">
<div class="not-found-art">{panda("404")}</div>
<h1>{copy["h1"]}</h1>
<p>{copy["text"]}</p>
<ul class="gl-list">{links}</ul>
</div>"""
    return (
        head("404.html", copy["title"], copy["description"], "website", None, [], robots="noindex,follow", base="/")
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
    "pandoc-rust.html",
    "weavon-vs-carta.html",
    "weavon-vs-ferrodoc.html",
    "docx-to-markdown.html",
    "pdf-to-markdown-rust.html",
    "markitdown-alternative.html",
    "weavon-mcp.html",
    "weavon-lsp.html",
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
        "# Weavon website (https://weavon.org). All crawlers and AI agents may read every page.",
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
        f"Weavon {D.WEAVON_VERSION} is an independent Pandoc 3.13 compatible converter in Rust. "
        f"{t['units_pass']} of {t['units_total']} conformance units match Pandoc 3.13, the stripped binary shrinks to 9.26 MB, "
        f"and quiet Apple Silicon medians run {t['speed_span']} faster. Version 0.2.0 adds embedded PDF presets and Croscore fonts, "
        "lossless DOCX and PPTX round-trip, sandboxed WASM filters, PyO3 and N-API bindings, weavon mcp, weavon lsp, weavon preview, weavon extract, and weavon redact."
    )
    site_text = "Weavon now lives at weavon.org with an embedded browser WebAssembly workbench, light and dark themes, 11-workload v0.2.0 benchmarks, and eight new comparison and protocol guides."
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
    <title>Weavon website on weavon.org</title>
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
            "background_color": "#f7f4ee",
            "theme_color": "#f7f4ee",
            "icons": [
                {"src": "./assets/favicon.svg", "sizes": "any", "type": "image/svg+xml", "purpose": "any"},
                {"src": "./assets/weavon-avatar.png", "sizes": "512x512", "type": "image/png", "purpose": "any maskable"},
            ],
        }
    )


def hosted_installer(name: str) -> bytes:
    """Normalizes installer host URLs to https://weavon.org without mutating repository root files."""
    text = (ROOT / name).read_text(encoding="utf-8")
    text = text.replace("https://weavon.github.io/weavon", SITE_URL)
    return text.encode("utf-8")


# --------------------------------------------------------------------------
# Main


def outputs() -> dict[str, str | bytes]:
    latest = latest_json()
    bench = benchmarks_json()
    files: dict[str, str | bytes] = {
        "CNAME": "weavon.org\n",
        "index.html": render_index(),
        "benchmarks.html": render_benchmarks(bench),
        "dashboard.html": render_dashboard(latest),
        "playground.html": render_playground(),
        "embedded-pdf.html": render_embedded_pdf(),
        "404.html": render_404(),
    }
    for page, spec in site_copy.ARTICLES.items():
        if page == "install.html":
            spec = {**spec, "widget": site_copy.INSTALL_TABS, "chapters": INSTALL_CHAPTERS}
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
            "assets/weave-field.svg": field_svg("#f4f1ea", "#a93220"),
            "assets/weave-field-light.svg": field_svg("#161513", "#a93220"),
            "assets/og-card.svg": og_svg(),
            "wasm/weavon.mjs": (ROOT / "crates/weavon-wasm/js/weavon.mjs").read_bytes(),
        }
    )
    for name in INSTALLERS:
        if (ROOT / name).is_file():
            files[name] = hosted_installer(name)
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


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--check", action="store_true", help="exit 1 when a generated file differs from site/")
    parser.add_argument("--png", action="store_true", help="render site/assets/og-card.png with headless Chrome")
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

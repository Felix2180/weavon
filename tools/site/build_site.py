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
import re
import shutil
import subprocess
import sys
import tempfile
from html import escape
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

import brand  # noqa: E402
import site_copy  # noqa: E402
import site_data as D  # noqa: E402

ROOT = Path(__file__).resolve().parents[2]
SITE = ROOT / "site"
ASSETS = ROOT / "assets"
ORIGIN = "https://weavon.github.io/weavon/"
REPO = "https://github.com/weavon/weavon"
RELEASES = f"{REPO}/releases"
OG_IMAGE = f"{ORIGIN}assets/og-card.png"
OG_ALT = "The Weavon panda, a minimalist black and white panda head, beside the text: The Pandoc command line, rebuilt in Rust."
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

FOOTER = [
    ("./", "Overview"),
    ("./better-pandoc.html", "Better Pandoc"),
    ("./pandoc-replacement.html", "Pandoc replacement"),
    ("./faster-pandoc.html", "Faster Pandoc"),
    ("./best-pandoc-alternative.html", "Best Pandoc alternative"),
    ("./pandoc-vs-weavon.html", "Compare"),
    ("./embedded-pdf.html", "Embedded PDF"),
    ("./llm-rag-pipeline.html", "LLM and RAG"),
    ("./benchmarks.html", "Benchmarks"),
    ("./install.html", "Install"),
    ("./playground.html", "Playground"),
    ("./dashboard.html", "Compatibility"),
    ("./llms.txt", "LLMs.txt"),
    ("./llms-full.txt", "LLMs full"),
    ("./feed.xml", "Atom feed"),
    (REPO, "GitHub"),
]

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


def facts_tokens() -> dict[str, str]:
    conversions = D.WALL_ROWS[1:]
    weavon_rss = [row[3] for row in conversions]
    pandoc_rss = [row[4] for row in conversions]
    caps = capabilities_summary()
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
    }


INDEX_BARS = [0, 1, 2, 3, 5]


def fill(text: str) -> str:
    tokens = facts_tokens()
    text = text.replace("<!--bars-->", bars_html(D.WALL_ROWS))
    text = text.replace("<!--bars-index-->", bars_html([D.WALL_ROWS[i] for i in INDEX_BARS]))

    def replace(match: re.Match[str]) -> str:
        return tokens[match.group(1)]

    return re.sub(r"\[\[([a-z_]+)\]\]", replace, text)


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
        "reference": {
            "note": "The Carta numbers are published reference numbers. Carta was not installed and not run on the test machine. ferrodoc was not installed, and this page has no ferrodoc number.",
            "rows": [{"name": name, "weavonMs": weavon, "cartaMs": carta} for name, weavon, carta in D.REFERENCE_ROWS],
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
            {"claim": f"On 1 MB inputs, Weavon is {t['speed_span']} faster than Pandoc 3.13 in wall time on an Apple M1.", "source": "docs/BENCHMARKS.md"},
            {"claim": "The v0.1.0 program is 13,360,368 bytes (13.4 MB, 12.74 MiB). Pandoc 3.13 is 186.3 MiB.", "source": "docs/BENCHMARKS.md"},
            {"claim": "The WebAssembly core bundle is 2,053,977 bytes gzipped. With the pdf feature it is 2,240,817 bytes gzipped.", "source": "docs/BENCHMARKS.md"},
            {"claim": "--pdf-engine=embedded writes PDF 1.7 with no TeX installation. It uses the standard PDF fonts, so it writes Latin text only (WinAnsi).", "source": "README.md"},
            {"claim": "Syntax highlighting has built-in definitions for 137 languages. Pandoc lists 194 language names.", "source": "README.md"},
        ],
        "data": {
            "compatibility": f"{ORIGIN}data/latest.json",
            "benchmarks": f"{ORIGIN}data/benchmarks-{D.WEAVON_VERSION}.json",
            "llms": f"{ORIGIN}llms.txt",
            "llmsFull": f"{ORIGIN}llms-full.txt",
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
            "siteCommit": {"type": "string", "pattern": "^[0-9a-f]{40}$"},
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

# The full mascot inside a page. The CSS of the page gives the colors, so the
# panda follows the theme switch.
INLINE_MASCOT = (
    '<svg class="mascot" viewBox="0 0 256 256" aria-hidden="true" focusable="false">'
    + brand.mascot_body(brand.THEMED)
    + "</svg>"
)


def field_svg(strand: str, accent: str) -> str:
    h, v = weave_paths(4, 21, 42, 0, 168, 9)
    return (
        '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 168 168" width="168" height="168">'
        f'<g fill="none" stroke-width="10"><path d="{h}" stroke="{strand}"/><path d="{v}" stroke="{accent}"/></g></svg>\n'
    )


def og_svg() -> str:
    # A plain weave fills the right half of the card, under the panda.
    h, v = weave_paths(8, 42, 84, 0, 672, 16)
    font = "ui-sans-serif, system-ui, -apple-system, Helvetica, Arial, sans-serif"
    mark = brand.head_body(brand.DARK)
    panda = brand.mascot_body(brand.DARK)
    return f"""<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1200 630" width="1200" height="630">
<title>Weavon: the Pandoc command line, rebuilt in Rust</title>
<defs><radialGradient id="og-halo" cx="0.5" cy="0.5" r="0.5"><stop offset="0" stop-color="#1ec2b3" stop-opacity="0.22"/><stop offset="1" stop-color="#1ec2b3" stop-opacity="0"/></radialGradient>
<linearGradient id="og-fade" x1="0" x2="1" y1="0" y2="0"><stop offset="0" stop-color="#0b0f14"/><stop offset="0.35" stop-color="#0b0f14" stop-opacity="0"/></linearGradient></defs>
<rect width="1200" height="630" fill="#0b0f14"/>
<g transform="translate(560 -21)" fill="none" stroke-width="18" opacity="0.10"><path d="{h}" stroke="#eef2f6"/><path d="{v}" stroke="#1ec2b3"/></g>
<rect x="560" width="640" height="630" fill="url(#og-fade)"/>
<circle cx="900" cy="315" r="270" fill="url(#og-halo)"/>
<g transform="translate(708 123) scale(1.5)">{panda}</g>
<g transform="translate(80 78) scale(1.75)">{mark}</g>
<text x="152" y="120" fill="#eef2f6" font-family="{font}" font-size="50" font-weight="800" letter-spacing="-2">weavon</text>
<text font-family="{font}" font-size="64" font-weight="800" letter-spacing="-2.4" fill="#eef2f6"><tspan x="76" y="262">The Pandoc</tspan><tspan x="76" y="336">command line,</tspan><tspan x="76" y="410" fill="#1ec2b3">rebuilt in Rust</tspan></text>
<text x="80" y="520" fill="#c3ccd7" font-family="{font}" font-size="29" font-weight="600">16x faster Markdown to HTML · 13.4 MB binary</text>
<text x="80" y="562" fill="#96a3b3" font-family="{font}" font-size="24">MIT/Apache-2.0 · Pandoc 3.13 compatible · weavon.github.io/weavon</text>
</svg>
"""


# --------------------------------------------------------------------------
# HTML helpers


def inline(text: str) -> str:
    """Escapes text and turns `code` spans into <code> elements."""
    parts = text.split("`")
    if len(parts) % 2 == 0:
        raise SystemExit(f"unbalanced backticks: {text}")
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

ICON_REPO = (
    '<svg viewBox="0 0 24 24" aria-hidden="true" focusable="false" fill="none" stroke="currentColor" '
    'stroke-width="1.8" stroke-linecap="round"><circle cx="6" cy="5" r="2.2"/><circle cx="6" cy="19" r="2.2"/>'
    '<circle cx="18" cy="8" r="2.2"/><path d="M6 7.2v9.6M18 10.2c0 4.3-5.2 3.4-10.4 6.9"/></svg>'
)
ICON_MOON = (
    '<svg class="icon-moon" viewBox="0 0 24 24" aria-hidden="true" focusable="false" fill="none" stroke="currentColor" '
    'stroke-width="1.8" stroke-linejoin="round"><path d="M19.5 14.6A8 8 0 0 1 9.4 4.5a8 8 0 1 0 10.1 10.1Z"/></svg>'
)
ICON_SUN = (
    '<svg class="icon-sun" viewBox="0 0 24 24" aria-hidden="true" focusable="false" fill="none" stroke="currentColor" '
    'stroke-width="1.8" stroke-linecap="round"><circle cx="12" cy="12" r="4"/>'
    '<path d="M12 2.5v2M12 19.5v2M2.5 12h2M19.5 12h2M5.3 5.3l1.4 1.4M17.3 17.3l1.4 1.4M5.3 18.7l1.4-1.4M17.3 6.7l1.4-1.4"/></svg>'
)


ICON_COPY = (
    '<svg class="icon-copy" viewBox="0 0 24 24" aria-hidden="true" focusable="false" fill="none" stroke="currentColor" '
    'stroke-width="1.8" stroke-linejoin="round"><rect x="8.5" y="8.5" width="11" height="11" rx="2.5"/>'
    '<path d="M15.5 8.5v-2a2 2 0 0 0-2-2h-7a2 2 0 0 0-2 2v7a2 2 0 0 0 2 2h2"/></svg>'
)
ICON_CHECK = (
    '<svg class="icon-check" viewBox="0 0 24 24" aria-hidden="true" focusable="false" fill="none" stroke="currentColor" '
    'stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M5 12.5l4.5 4.5L19 7.5"/></svg>'
)


def install_widget(widget_id: str, tabs: list[tuple]) -> str:
    """Returns the tabbed install commands. `index.js` selects the tab of the visitor's system."""
    buttons, panels = [], []
    for index, (key, label, code, note, system) in enumerate(tabs):
        selected = "true" if index == 0 else "false"
        os_attr = f' data-os="{system}"' if system else ""
        buttons.append(
            f'<button type="button" role="tab" id="{widget_id}-tab-{key}" aria-controls="{widget_id}-{key}" aria-selected="{selected}"{os_attr}>{escape(label)}</button>'
        )
        note_html = f'<p class="panel-note">{inline(note)}</p>' if note else ""
        panels.append(
            f'<div role="tabpanel" id="{widget_id}-{key}" aria-labelledby="{widget_id}-tab-{key}">'
            f'<p class="panel-label">{escape(label)}</p>'
            f'<div class="command">{code_block(code)}'
            f'<button type="button" class="copy-button" data-copy aria-label="Copy the {escape(label)} command">{ICON_COPY}{ICON_CHECK}<span class="copy-label">Copy</span></button></div>'
            f"{note_html}</div>"
        )
    return (
        f'<div class="install-widget" id="{widget_id}" data-install>'
        f'<div class="tab-list" role="tablist" aria-label="Install method">{"".join(buttons)}</div>'
        f'{"".join(panels)}</div>'
    )


def header(page: str) -> str:
    links = []
    for href, label, target in NAV:
        current = ' aria-current="page"' if target == page else ""
        extra = ' class="nav-home"' if target == "index.html" else ""
        links.append(f'<a href="{href}"{extra}{current}>{label}</a>')
    return f"""<a class="skip-link" href="#main">Skip to content</a>
<header class="site-header">
<div class="wrap header-bar">
<a class="brand" href="./">{INLINE_MARK}<span>weavon</span></a>
<nav class="site-nav" aria-label="Main">{"".join(links)}</nav>
<div class="header-tools">
<a class="icon-button" href="{REPO}" aria-label="Weavon source code on GitHub">{ICON_REPO}</a>
<button class="icon-button theme-switch" type="button" role="switch" aria-checked="true" aria-label="Dark theme is on" data-theme-switch>{ICON_MOON}{ICON_SUN}</button>
</div>
</div>
</header>"""


def footer() -> str:
    items = "".join(f'<li><a href="{escape(href)}">{escape(label)}</a></li>' for href, label in FOOTER)
    return f"""<footer class="site-footer">
<div class="wrap footer-grid">
<div class="footer-brand">
<p class="brand">{INLINE_MARK}<span>weavon</span></p>
<p>Weavon {D.WEAVON_VERSION}. MIT or Apache-2.0. Not affiliated with the Pandoc project.</p>
</div>
<nav aria-label="Site map"><ul class="footer-links">{items}</ul></nav>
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
<meta name="theme-color" content="#0b0f14" media="(prefers-color-scheme: dark)">
<meta name="theme-color" content="#f7f9fb" media="(prefers-color-scheme: light)">
<link rel="canonical" href="{url}">
<link rel="alternate" type="text/plain" href="./llms.txt" title="LLMs.txt">
<link rel="alternate" type="text/plain" href="./llms-full.txt" title="LLMs full reference">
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
    # Tool pages open into their workspace, with no decorative field.
    field = "" if page in TOOL_PAGES else '<div class="weave-field" aria-hidden="true"></div>\n'
    return (
        head(page, spec["title"], spec["description"], spec.get("og_type", "article"), graph, spec.get("scripts", []))
        + "\n<body>\n"
        + header(page)
        + f'\n<main id="main">\n{field}{main}\n</main>\n'
        + footer()
        + "\n</body>\n</html>\n"
    )


def faq_html(faqs: list[tuple[str, str]], title: str = "Questions and answers") -> str:
    items = "\n".join(
        f"<details><summary>{inline(fill(question))}</summary><p>{inline(fill(answer))}</p></details>" for question, answer in faqs
    )
    return f'<section id="faq" aria-labelledby="faq-title">\n<h2 id="faq-title">{title}</h2>\n<div class="faq">\n{items}\n</div>\n</section>'


def steps_html(steps: list[dict]) -> str:
    items = []
    for step in steps:
        code = code_block(step["code"]) if step.get("code") else ""
        items.append(f'<li id="{step["id"]}"><h3>{inline(step["name"])}</h3><p>{inline(step["text"])}</p>{code}</li>')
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
            "Lua 5.4 filters, custom readers, and custom writers",
            "Embedded PDF 1.7 engine with no TeX installation",
            "Semantic diff with Word tracked changes",
            "JSON Lines chunks for retrieval-augmented generation",
            "Lint with SARIF 2.1.0 output",
            "WebAssembly module for browsers and Node.js",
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


# --------------------------------------------------------------------------
# Pages


def article_main(spec: dict, body: str) -> str:
    faqs = faq_html(spec["faqs"]) if spec.get("faqs") else ""
    if "widget" in spec:
        # The install page: the commands come first, next to the panda.
        return f"""<div class="wrap">
<header class="page-head has-art">
<div class="page-head-copy">
<h1>{spec["h1"]}</h1>
<p class="direct-answer">{inline(fill(spec["answer"]))}</p>
{install_widget("install-widget", spec["widget"])}
</div>
<div class="page-art">{INLINE_MASCOT}</div>
</header>
<div class="article">
{body}
{faqs}
</div>
</div>"""
    return f"""<div class="wrap">
<header class="page-head">
<h1>{spec["h1"]}</h1>
<p class="direct-answer">{inline(fill(spec["answer"]))}</p>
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
        else:
            raise SystemExit(f"unknown graph type {kind}")
    main = spec["main"] if "main" in spec else article_main(spec, body)
    return page_html(page, spec, main, graph)


def bars_html(rows: list[tuple]) -> str:
    items = []
    for name, weavon, pandoc, *_ in rows:
        share = 100 * weavon / pandoc
        items.append(
            f'<li class="bar-row"><span class="bar-name">{escape(name)}</span><div class="bar-pair">'
            f'<div class="bar bar-weavon"><span class="bar-track"><span class="bar-fill" style="--w:{share:.1f}%"></span></span>'
            f'<span class="bar-value">{fmt_ms(weavon)}</span></div>'
            f'<div class="bar bar-pandoc"><span class="bar-track"><span class="bar-fill" style="--w:100%"></span></span>'
            f'<span class="bar-value">{fmt_ms(pandoc)}</span></div></div></li>'
        )
    legend = '<ul class="legend"><li class="legend-weavon">Weavon</li><li>Pandoc 3.13</li></ul>'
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
    ref_rows = [[escape(r["name"]), fmt_ms(r["weavonMs"]), fmt_ms(r["cartaMs"])] for r in data["reference"]["rows"]]
    m = data["wallTime"]["method"]
    rm = rel["method"]
    notes = "".join(f"<li>{inline(note)}</li>" for note in rel["notes"])
    return f"""<section id="wall-time" aria-labelledby="wall-time-title">
<h2 id="wall-time-title">Wall time on 1 MB documents</h2>
<p class="prose">These are the measurements of the v0.1.0 command-line program. Weavon is [[speed_span]] faster than Pandoc 3.13. Each bar is the median of 15 runs, so the time includes the process start.</p>
{bars_html(D.WALL_ROWS)}
{table("bench-wall", f"Wall time and peak memory, {escape(m['date'])}. Peak RSS includes the shared libraries on macOS.", [("Conversion", False), ("Weavon", True), ("Pandoc 3.13", True), ("Speedup", True), ("Weavon peak RSS", True), ("Pandoc peak RSS", True)], wall_rows)}
<ul class="prose small muted"><li>Computer: {escape(m["machine"])}. {escape(m["os"])}.</li><li>Weavon: {escape(m["weavonBuild"])}</li><li>Pandoc: {escape(m["pandoc"])}.</li><li>Runs: {escape(m["runs"])}</li><li>{escape(m["binaryLocation"])} {escape(m["output"])}</li><li>The startup is 0.4 ms slower than before the size work, because the size-optimized code touches more memory pages at start. A second pass with another program order gave 3.9 ms.</li></ul>
</section>
<section id="size" aria-labelledby="size-title">
<h2 id="size-title">Program and bundle size</h2>
{table("bench-size", "Size of the stripped program.", [("Build", False), ("Bytes", True), ("MiB", True)], size_rows)}
<p class="prose">The embedded data (syntax definitions, CSL styles and locales, templates) is compressed in the program and decompressed on first use.</p>
{table("bench-wasm", "WebAssembly bundles, built with the dist profile.", [("Bundle", False), ("Raw bytes", True), ("gzip -9 bytes", True)], wasm_rows)}
</section>
<section id="in-process" aria-labelledby="in-process-title">
<h2 id="in-process-title">Conversion in one process</h2>
<p class="prose">The library has no process start. These are medians of 15 calls of <code>weavon::pipeline::convert_bytes</code> in a <code>release</code> build, without the file read. The command line adds the process start, the file read and write, and the first use of each memory page.</p>
{table("bench-process", "Library call and command line, 1 MB inputs.", [("Conversion", False), ("In one process", True), ("Command line", True)], proc_rows)}
</section>
<section id="release" aria-labelledby="release-title">
<h2 id="release-title">Release 0.1.0 measurement in CPU time</h2>
<p class="prose">The release measurement uses CPU time (user plus system time of the child process), not wall time. CPU time changes less with machine load. {escape(rm["load"])}</p>
{table("bench-release-summary", f"Release 0.1.0 summary, {escape(rm['date'])}.", [("Measurement", False), ("Weavon", True), ("Pandoc", True), ("Weavon / Pandoc", True)], summary_rows)}
<p class="prose">Each benchmark has at least 15 timed runs of each program in alternating order. The input <code>doc-xN</code> repeats one Markdown section N times. The ratio has its 95% confidence interval, and the tool gives a ratio only when the two outputs are equal.</p>
{table("bench-release", "Release 0.1.0 conversion benchmarks (CPU time in ms, peak memory in MiB).", [("Benchmark", False), ("Input bytes", True), ("Weavon median CPU", True), ("Pandoc median CPU", True), ("Weavon / Pandoc (95% CI)", True), ("Weavon peak MiB (median / max)", True), ("Pandoc peak MiB (median / max)", True), ("Equal output", False)], conv_rows)}
<ul class="prose small muted">{notes}</ul>
{table("bench-corpus", "Real-document corpus: 230 documents and 3 output formats, 690 conversions in each pass.", [("Mode", False), ("Jobs", True), ("Program", False), ("CPU (s)", True), ("Elapsed wall (s)", True), ("Documents/s", True), ("Max peak MiB", True), ("Equal outputs", True)], corpus_rows)}
<p class="prose small muted">{escape(rel["corpusNote"])}</p>
</section>
<section id="reference" aria-labelledby="reference-title">
<h2 id="reference-title">Published reference numbers</h2>
<p class="prose">The Carta column has published reference numbers, not local runs. Carta was not installed on the test machine, so the two columns do not come from one run. ferrodoc was also not installed, and this page has no ferrodoc number. Weavon is faster on the two reader paths and slower on the two writer paths.</p>
{table("bench-reference", "Weavon v0.1.0 wall time and published Carta numbers, 1 MB inputs.", [("Conversion", False), ("Weavon", True), ("Carta (published)", True)], ref_rows)}
</section>
<section id="method" aria-labelledby="method-title">
<h2 id="method-title">Run the benchmarks yourself</h2>
<p class="prose"><code>docs/BENCHMARKS.md</code> in the repository gives the commands, the statistics, and the raw data. The release commands are:</p>
{code_block('''python3 tools/bench/make_inputs.py --oracle "$WEAVON_ORACLE_PANDOC" --out-dir BENCH/inputs
cp benchmarks/launch.toml BENCH/launch.toml
cargo build --profile dist -p weavon-cli
env -u GHCRTS python3 tools/bench/run.py --program target/dist/weavon \\
  --compare "$WEAVON_ORACLE_PANDOC" --expect-equal --runs 15 --max-runs 30 \\
  --benchmarks BENCH/launch.toml --out benchmarks/results/0.1.0-macos-arm64.json''', "Benchmark commands")}
<noscript><p class="noscript-note">All tables on this page are static HTML. JavaScript only switches the theme.</p></noscript>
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
            return escape(entry.get("reason", ""))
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
        f'<li><code>{g["id"]}</code>: {g["units"]} {"unit" if g["units"] == 1 else "units"}. {escape(g["reason"])}</li>'
        for g in server["deliberateGroups"]
    )
    diff_rows = [[escape(a), escape(b), escape(c)] for a, b, c in D.DIFFERENCES]
    return f"""<section id="summary" aria-labelledby="summary-title">
<h2 id="summary-title">Summary</h2>
<dl class="summary-figures">{figures}</dl>
<p class="prose muted small">Measured for Weavon {latest["measuredRelease"]} on {latest["measuredDate"]}. "Equal" means equal output, warnings, and exit code. The data is in <a href="./data/latest.json">latest.json</a>, and its schema is <a href="./data/dashboard.schema.json">dashboard.schema.json</a>.</p>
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
<p class="prose">{D.CONFORMANCE["deliberate"]} conformance units differ on purpose, and {D.CONFORMANCE["regressions"]} units regress. Each deliberate unit also has a GPL data part or an oracle crash. For example, the 4 shell completion units differ because the Pandoc scripts are GPL text.</p>
<p class="prose">The full server matrix has {fmt_int(server["matrixEqual"])} of {fmt_int(server["matrixTotal"])} equal units. The {server["deliberate"]} other units are deliberate:</p>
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
<h1>{site_copy.PLAYGROUND["h1"]}</h1>
<p class="direct-answer">{inline(site_copy.PLAYGROUND["answer"])}</p>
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
<section class="pane" aria-labelledby="pg-output-title">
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


def index_main(spec: dict) -> str:
    return f"""<section class="hero wrap" aria-labelledby="hero-title">
<div class="hero-grid">
<div class="hero-copy">
<h1 id="hero-title">{spec["h1"]}</h1>
<p class="hero-lede">{inline(fill(spec["lede"]))}</p>
{install_widget("install", site_copy.INSTALL_TABS)}
<div class="hero-actions">
<a class="button" href="./playground.html">Try in browser</a>
<a class="text-link" href="./install.html">More install options</a>
<a class="text-link" href="./dashboard.html">Compatibility report</a>
</div>
</div>
<div class="hero-art">{INLINE_MASCOT}</div>
</div>
<ul class="jump-links" aria-label="On this page">
<li><a href="#compatibility">Compatibility</a></li><li><a href="#speed">Speed</a></li><li><a href="#native">Native mode</a></li><li><a href="#embed">Embedding</a></li><li><a href="#limits">Known limits</a></li><li><a href="#faq">Questions</a></li>
</ul>
<noscript><p class="noscript-note">Each install method is shown in full. JavaScript only adds the tabs and the copy buttons.</p></noscript>
</section>
{fill(spec["body"])}
<div class="wrap section">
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
    links = "".join(f'<li><a href="{href}">{label}</a></li>' for href, label in FOOTER[:12])
    main = f"""<div class="wrap not-found">
<h1>This page does not exist</h1>
<p>The address can be old or have a typing error. These pages exist:</p>
<ul>{links}</ul>
</div>"""
    return (
        head("404.html", "Page not found | Weavon", "The page does not exist. Go to the Weavon overview, the playground, or the compatibility report.", "website", None, [], robots="noindex,follow", base="/weavon/")
        + "\n<body>\n"
        + header("404.html")
        + f'\n<main id="main">\n<div class="weave-field" aria-hidden="true"></div>\n{main}\n</main>\n'
        + footer()
        + "\n</body>\n</html>\n"
    )


# --------------------------------------------------------------------------
# Crawler and feed files


PAGES = [
    "index.html", "better-pandoc.html", "pandoc-replacement.html", "faster-pandoc.html", "best-pandoc-alternative.html",
    "pandoc-vs-weavon.html", "embedded-pdf.html", "llm-rag-pipeline.html", "benchmarks.html", "install.html",
    "playground.html", "dashboard.html",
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
    site_text = "The Weavon website has a live WebAssembly playground, the benchmarks, and the compatibility report."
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
            "background_color": "#0b0f14",
            "theme_color": "#0b0f14",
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
            spec = {**spec, "widget": site_copy.INSTALL_TABS_FULL}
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
            "assets/weave-field.svg": field_svg("#eef2f6", "#1ec2b3"),
            "assets/weave-field-light.svg": field_svg("#0f172a", "#0b8075"),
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

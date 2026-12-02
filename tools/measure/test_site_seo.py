"""The gate of the static website in `site/`.

Run it from the repository root:

    python3 -m unittest tools/measure/test_site_seo.py -v

It checks the page inventory, the head metadata, the JSON-LD graphs, the
parity of the visible FAQ text with the JSON-LD text, the shared footer, the
crawler and feed files, the data files against the repository receipts, the
benchmark and compatibility tables against the data, the copy rules, the
brand marks, the hosted installers, and that the site loads nothing from
another origin.
"""

from __future__ import annotations

import importlib.util
import html
import json
import re
import struct
import sys
import zlib
import unittest
import xml.etree.ElementTree as ET
from datetime import date, datetime
from html.parser import HTMLParser
from pathlib import Path
from urllib.parse import urljoin, urlparse

ROOT = Path(__file__).resolve().parents[2]
SITE = ROOT / "site"
ORIGIN = "https://weavon.github.io/weavon/"
REPO = "https://github.com/weavon/weavon"
OG_IMAGE = f"{ORIGIN}assets/og-card.png"
ROBOTS = "index,follow,max-image-preview:large,max-snippet:-1"
INDEXNOW_KEY = "a8d3f6c2e9417b50d4f8c1e3a6b9072d"
GSC_FILE = "google2f74e80c9b2d96cd.html"
LICENSES = ["https://spdx.org/licenses/MIT.html", "https://spdx.org/licenses/Apache-2.0.html"]

EXPECTED_PAGES = {
    "index.html": "Weavon, Pandoc 3.13 compatible document converter in Rust",
    "better-pandoc.html": "Native document workflows in Weavon",
    "pandoc-replacement.html": "Migrate from Pandoc to Weavon without changing scripts",
    "faster-pandoc.html": "Weavon performance, speed, and memory results",
    "best-pandoc-alternative.html": "How to choose a document converter alternative to Pandoc",
    "pandoc-vs-weavon.html": "Pandoc vs Weavon side-by-side comparison",
    "embedded-pdf.html": "Embedded PDF engine in Weavon without TeX",
    "llm-rag-pipeline.html": "Documents for LLM and RAG pipelines with Weavon",
    "markdown-to-pdf-without-latex.html": "Convert Markdown to PDF without LaTeX using Weavon",
    "pandoc-lua-filters-rust.html": "Run Pandoc Lua filters in Rust with Weavon",
    "docx-diff-tracked-changes.html": "Compare Word DOCX files with tracked changes in Weavon",
    "pandoc-server-rust.html": "Rust pandoc-server replacement for HTTP and CGI",
    "pandoc-wasm-browser.html": "Run Pandoc in the browser with WebAssembly using Weavon",
    "pandoc-python-node-bindings.html": "Python and Node.js bindings for Pandoc conversion without subprocesses",
    "benchmarks.html": "Weavon benchmarks against Pandoc 3.13, Carta, and ferrodoc",
    "install.html": "Install Weavon on macOS, Linux, and Windows",
    "playground.html": "Weavon playground, convert documents in your browser",
    "dashboard.html": "Weavon compatibility report for Pandoc 3.13",
}

EXPECTED_GRAPHS = {
    "index.html": ["WebSite", "Organization", "SoftwareApplication", "FAQPage"],
    "better-pandoc.html": ["TechArticle", "HowTo", "BreadcrumbList", "FAQPage"],
    "pandoc-replacement.html": ["TechArticle", "BreadcrumbList", "FAQPage"],
    "faster-pandoc.html": ["TechArticle", "HowTo", "BreadcrumbList", "FAQPage"],
    "best-pandoc-alternative.html": ["TechArticle", "ItemList", "BreadcrumbList", "FAQPage"],
    "pandoc-vs-weavon.html": ["TechArticle", "BreadcrumbList", "FAQPage"],
    "embedded-pdf.html": ["TechArticle", "SoftwareApplication", "HowTo", "BreadcrumbList", "FAQPage"],
    "llm-rag-pipeline.html": ["TechArticle", "HowTo", "BreadcrumbList", "FAQPage"],
    "markdown-to-pdf-without-latex.html": ["TechArticle", "HowTo", "BreadcrumbList", "FAQPage"],
    "pandoc-lua-filters-rust.html": ["TechArticle", "HowTo", "BreadcrumbList", "FAQPage"],
    "docx-diff-tracked-changes.html": ["TechArticle", "HowTo", "BreadcrumbList", "FAQPage"],
    "pandoc-server-rust.html": ["TechArticle", "HowTo", "BreadcrumbList", "FAQPage"],
    "pandoc-wasm-browser.html": ["TechArticle", "HowTo", "BreadcrumbList", "FAQPage"],
    "pandoc-python-node-bindings.html": ["TechArticle", "HowTo", "BreadcrumbList", "FAQPage"],
    "benchmarks.html": ["TechArticle", "Dataset", "BreadcrumbList"],
    "install.html": ["HowTo", "BreadcrumbList", "FAQPage"],
    "playground.html": ["WebApplication", "BreadcrumbList"],
    "dashboard.html": ["Dataset", "BreadcrumbList"],
}

FAQ_COUNTS = {
    "index.html": 5,
    "better-pandoc.html": 6,
    "pandoc-replacement.html": 6,
    "faster-pandoc.html": 6,
    "best-pandoc-alternative.html": 6,
    "pandoc-vs-weavon.html": 6,
    "embedded-pdf.html": 6,
    "llm-rag-pipeline.html": 6,
    "markdown-to-pdf-without-latex.html": 4,
    "pandoc-lua-filters-rust.html": 4,
    "docx-diff-tracked-changes.html": 4,
    "pandoc-server-rust.html": 4,
    "pandoc-wasm-browser.html": 4,
    "pandoc-python-node-bindings.html": 4,
    "install.html": 5,
}

GUIDE_PAGES = (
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
)

FOOTER = [
    ("./", "Overview"),
    ("./playground.html", "Playground"),
    ("./benchmarks.html", "Benchmarks"),
    ("./dashboard.html", "Compatibility"),
    ("./install.html", "Install"),
    (REPO, "GitHub"),
    (f"{REPO}/releases", "Releases"),
    (f"{REPO}/blob/main/docs/INTEGRATIONS.md", "Integrations"),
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

HEADER_NAV = [
    ("./", "Overview"), ("./playground.html", "Playground"), ("./benchmarks.html", "Benchmarks"),
    ("./dashboard.html", "Compatibility"), ("./install.html", "Install"),
]

ALTERNATES = {
    ("text/markdown", f"{ORIGIN}llms.txt"),
    ("text/markdown", f"{ORIGIN}llms-full.txt"),
    ("application/json", "./data/facts.json"),
    ("application/atom+xml", "./feed.xml"),
}

CRAWLERS = (
    "*", "Googlebot", "Bingbot", "DuckDuckBot", "DuckAssistBot", "Applebot", "Applebot-Extended", "OAI-SearchBot",
    "GPTBot", "ChatGPT-User", "ClaudeBot", "Claude-SearchBot", "Claude-User", "PerplexityBot", "Perplexity-User",
    "Google-Extended", "Meta-ExternalAgent", "Amazonbot", "YouBot", "MistralAI-User", "Cohere-ai", "Bravebot",
    "KagiBot", "ExaBot", "PhindBot", "TavilyBot",
)

NOSCRIPT_PAGES = ("index.html", "benchmarks.html", "playground.html", "dashboard.html")

FORBIDDEN_CHARACTERS = {"—": "em dash", "–": "en dash", "‘": "curly quote", "’": "curly quote", "“": "curly quote", "”": "curly quote"}
HYPE = re.compile(
    r"\b(seamless(ly)?|revolutionary|revolutioni[sz]e|elevate[sd]?|blazing(ly)?|game[- ]chang(ing|er)|cutting[- ]edge|"
    r"unleash|supercharge|effortless(ly)?|world[- ]class|best[- ]in[- ]class|next[- ]gen(eration)?|delve|turbocharge|"
    r"lightning[- ]fast|mind[- ]blowing|groundbreaking|reimagined)\b",
    re.IGNORECASE,
)
STALE = re.compile(r"randoc|dvgyl|vertir", re.IGNORECASE)
# Internal commit names and work labels that must not reach a visitor.
INTERNAL = re.compile(r"be09f85|dce45b3|\bWave [A-Z]|not published yet")
INSTALLERS = ("install.sh", "install.ps1")
TRACKERS = re.compile(r"googletagmanager|google-analytics|gtag\(|plausible|matomo|segment\.com|hotjar|clarity\.ms|fonts\.googleapis|cdn\.|unpkg|jsdelivr", re.IGNORECASE)
TEXT_SUFFIXES = {".html", ".css", ".js", ".mjs", ".json", ".txt", ".xml", ".svg", ".webmanifest"}


def normalize(text: str) -> str:
    return " ".join(text.split())


def site_files() -> list[Path]:
    return sorted(
        path for path in SITE.rglob("*")
        if path.is_file() and not path.name.startswith("._") and path.name != ".DS_Store"
    )


def text_files() -> list[Path]:
    return [path for path in site_files() if path.suffix in TEXT_SUFFIXES]


class Page(HTMLParser):
    """Collects the facts of one page that the tests check."""

    def __init__(self) -> None:
        super().__init__(convert_charrefs=True)
        self.html_attrs: dict[str, str] = {}
        self.title = ""
        self.metas: dict[str, list[str]] = {}
        self.links: list[dict[str, str]] = []
        self.scripts: list[dict[str, str]] = []
        self.jsonld: list[str] = []
        self.ids: set[str] = set()
        self.refs: list[tuple[str, str]] = []
        self.footer_links: list[tuple[str, str]] = []
        self.nav_links: list[tuple[str, str, bool]] = []
        self.h1_count = 0
        self.h1_text = ""
        self.faq: list[tuple[str, str]] = []
        self.noscript: list[str] = []
        self.direct_answers: list[str] = []
        self.tables: dict[str, list[list[str]]] = {}
        self.classes: set[str] = set()
        self.head_order: list[str] = []
        self.inline_scripts: list[str] = []
        self._stack: list[str] = []
        self._capture: list[list] = []
        self._in_head = False
        self._in_footer = 0
        self._in_nav = False
        self._anchor: dict | None = None
        self._script: dict | None = None
        self._details: dict | None = None
        self._table: str | None = None
        self._in_tbody = False
        self._row: list[str] | None = None
        self._cell: list[str] | None = None
        self._h1: list[str] | None = None
        self._title = False
        self._noscript: list[str] | None = None
        self._answer: list[str] | None = None

    def handle_starttag(self, tag: str, attrs: list[tuple[str, str | None]]) -> None:
        a = {key: value or "" for key, value in attrs}
        for name in a.get("class", "").split():
            self.classes.add(name)
        if "id" in a:
            self.ids.add(a["id"])
        for key in ("href", "src"):
            if key in a:
                self.refs.append((tag, a[key]))
        if tag == "html":
            self.html_attrs = a
        elif tag == "head":
            self._in_head = True
        elif tag == "title" and self._in_head:
            self._title = True
        elif tag == "meta":
            key = a.get("name") or a.get("property")
            if key:
                self.metas.setdefault(key, []).append(a.get("content", ""))
                if key == "theme-color":
                    self.metas.setdefault("theme-color-media", []).append(a.get("media", ""))
        elif tag == "link":
            self.links.append(a)
            if self._in_head:
                self.head_order.append(f"link:{a.get('rel', '')}")
        elif tag == "script":
            self._script = {**a, "text": ""}
            if self._in_head:
                self.head_order.append("script:" + (a.get("type") or "classic"))
        elif tag == "footer":
            self._in_footer += 1
        elif tag == "nav" and a.get("aria-label") == "Main":
            self._in_nav = True
        elif tag == "a":
            self._anchor = {"href": a.get("href", ""), "text": [], "current": a.get("aria-current") == "page"}
        elif tag == "h1":
            self.h1_count += 1
            self._h1 = []
        elif tag == "details" and "fold" not in a.get("class", "").split():
            # A fold holds method notes and tables, not a question and its answer.
            self._details = {"summary": None, "answer": None, "mode": None, "buffer": []}
        elif tag == "summary" and self._details is not None:
            self._details["mode"] = "summary"
            self._details["buffer"] = []
        elif tag == "p" and self._details is not None and self._details["summary"] is not None:
            self._details["mode"] = "answer"
            self._details["buffer"] = []
        elif tag == "p" and "direct-answer" in a.get("class", "").split():
            self._answer = []
        elif tag == "noscript":
            self._noscript = []
        elif tag == "table":
            self._table = a.get("id", "")
            self.tables[self._table] = []
        elif tag == "tbody":
            self._in_tbody = True
        elif tag == "tr" and self._in_tbody:
            self._row = []
        elif tag in ("td", "th") and self._row is not None:
            self._cell = []

    def handle_endtag(self, tag: str) -> None:
        if tag == "head":
            self._in_head = False
        elif tag == "title":
            self._title = False
        elif tag == "script" and self._script is not None:
            script = self._script
            self.scripts.append(script)
            if script.get("type") == "application/ld+json":
                self.jsonld.append(script["text"])
            elif "src" not in script:
                self.inline_scripts.append(script["text"])
            self._script = None
        elif tag == "footer":
            self._in_footer -= 1
        elif tag == "nav":
            self._in_nav = False
        elif tag == "a" and self._anchor is not None:
            text = normalize("".join(self._anchor["text"]))
            if self._in_footer:
                self.footer_links.append((self._anchor["href"], text))
            if self._in_nav:
                self.nav_links.append((self._anchor["href"], text, self._anchor["current"]))
            self._anchor = None
        elif tag == "h1" and self._h1 is not None:
            self.h1_text = normalize("".join(self._h1))
            self._h1 = None
        elif tag == "summary" and self._details is not None:
            self._details["summary"] = normalize("".join(self._details["buffer"]))
            self._details["mode"] = None
        elif tag == "p" and self._details is not None and self._details["mode"] == "answer":
            self._details["answer"] = normalize("".join(self._details["buffer"]))
            self._details["mode"] = None
        elif tag == "p" and self._answer is not None:
            self.direct_answers.append(normalize("".join(self._answer)))
            self._answer = None
        elif tag == "details" and self._details is not None:
            self.faq.append((self._details["summary"], self._details["answer"]))
            self._details = None
        elif tag == "noscript" and self._noscript is not None:
            self.noscript.append(normalize("".join(self._noscript)))
            self._noscript = None
        elif tag == "table":
            self._table = None
        elif tag == "tbody":
            self._in_tbody = False
        elif tag in ("td", "th") and self._cell is not None and self._row is not None:
            self._row.append(normalize("".join(self._cell)))
            self._cell = None
        elif tag == "tr" and self._row is not None and self._table is not None:
            self.tables[self._table].append(self._row)
            self._row = None

    def handle_data(self, data: str) -> None:
        if self._title:
            self.title += data
        if self._script is not None:
            self._script["text"] += data
        if self._anchor is not None:
            self._anchor["text"].append(data)
        if self._h1 is not None:
            self._h1.append(data)
        if self._details is not None and self._details["mode"]:
            self._details["buffer"].append(data)
        if self._answer is not None:
            self._answer.append(data)
        if self._noscript is not None:
            self._noscript.append(data)
        if self._cell is not None:
            self._cell.append(data)


_CACHE: dict[str, tuple[str, Page]] = {}


def parse(name: str) -> tuple[str, Page]:
    if name not in _CACHE:
        raw = (SITE / name).read_text(encoding="utf-8")
        page = Page()
        page.feed(raw)
        page.close()
        _CACHE[name] = (raw, page)
    return _CACHE[name]


def graph(name: str) -> list[dict]:
    _, page = parse(name)
    return json.loads(page.jsonld[0])["@graph"]


def node(name: str, kind: str) -> dict:
    return next(item for item in graph(name) if item["@type"] == kind)


def canonical(name: str) -> str:
    return ORIGIN if name == "index.html" else f"{ORIGIN}{name}"


def local_path(url: str, base: str) -> Path | None:
    """Returns the file of a same-site URL, or None for another origin."""
    absolute = urljoin(base, url)
    parsed = urlparse(absolute)
    if absolute.startswith(ORIGIN):
        relative = parsed.path[len(urlparse(ORIGIN).path):]
    elif parsed.scheme in ("", "file") and not parsed.netloc:
        relative = parsed.path.lstrip("/")
    else:
        return None
    if relative == "" or relative.endswith("/"):
        relative += "index.html"
    return SITE / relative


def load(relative: str) -> dict:
    return json.loads((SITE / relative).read_text(encoding="utf-8"))


def load_repo(relative: str) -> dict:
    return json.loads((ROOT / relative).read_text(encoding="utf-8"))


def validate(instance: object, schema: dict, path: str = "$") -> list[str]:
    """A small JSON Schema check: type, const, enum, pattern, minimum,
    minLength, required, properties, additionalProperties and items."""
    errors: list[str] = []
    types = {"object": dict, "array": list, "string": str, "integer": int, "number": (int, float), "boolean": bool}
    kind = schema.get("type")
    if kind and (not isinstance(instance, types[kind]) or (kind in ("integer", "number") and isinstance(instance, bool))):
        return [f"{path}: expected {kind}"]
    if "const" in schema and instance != schema["const"]:
        errors.append(f"{path}: expected {schema['const']!r}")
    if "enum" in schema and instance not in schema["enum"]:
        errors.append(f"{path}: {instance!r} is not in the enum")
    if isinstance(instance, str):
        if "pattern" in schema and not re.search(schema["pattern"], instance):
            errors.append(f"{path}: {instance!r} does not match {schema['pattern']}")
        if len(instance) < schema.get("minLength", 0):
            errors.append(f"{path}: too short")
    if isinstance(instance, (int, float)) and "minimum" in schema and instance < schema["minimum"]:
        errors.append(f"{path}: below {schema['minimum']}")
    if isinstance(instance, dict):
        for key in schema.get("required", []):
            if key not in instance:
                errors.append(f"{path}: missing {key}")
        properties = schema.get("properties", {})
        for key, value in instance.items():
            if key in properties:
                errors += validate(value, properties[key], f"{path}.{key}")
            elif schema.get("additionalProperties") is False:
                errors.append(f"{path}: unexpected key {key}")
    if isinstance(instance, list) and "items" in schema:
        for index, item in enumerate(instance):
            errors += validate(item, schema["items"], f"{path}[{index}]")
    return errors


def luminance(color: str) -> float:
    value = color.lstrip("#")
    channels = [int(value[i:i + 2], 16) / 255 for i in (0, 2, 4)]
    linear = [c / 12.92 if c <= 0.04045 else ((c + 0.055) / 1.055) ** 2.4 for c in channels]
    return 0.2126 * linear[0] + 0.7152 * linear[1] + 0.0722 * linear[2]


def contrast(a: str, b: str) -> float:
    high, low = sorted((luminance(a), luminance(b)), reverse=True)
    return (high + 0.05) / (low + 0.05)


PANDAS = ("coding", "speed", "terminal", "docs", "diff", "404", "press", "weaver", "loupe", "colophon")
PANDA_PAGES = {
    "index.html": ("press", "speed", "weaver", "loupe", "colophon"),
    "pandoc-replacement.html": ("terminal",),
    "install.html": ("terminal",),
    "benchmarks.html": ("speed",),
    "pandoc-vs-weavon.html": ("speed",),
    "embedded-pdf.html": ("docs",),
    "markdown-to-pdf-without-latex.html": ("docs",),
    "pandoc-lua-filters-rust.html": ("terminal",),
    "docx-diff-tracked-changes.html": ("diff",),
    "pandoc-server-rust.html": ("speed",),
    "pandoc-wasm-browser.html": ("coding",),
    "pandoc-python-node-bindings.html": ("coding",),
    "better-pandoc.html": ("diff",),
    "playground.html": ("coding",),
    "404.html": ("404",),
}


def png_corner_alpha(data: bytes) -> int:
    """Returns the alpha of the top left pixel of an 8-bit RGBA PNG.

    Each filter type predicts 0 for the first pixel of the first row, so the
    raw bytes after the filter byte are the pixel itself.
    """
    chunks, position = [], 8
    while position < len(data):
        length, kind = struct.unpack(">I4s", data[position:position + 8])
        if kind == b"IDAT":
            chunks.append(data[position + 8:position + 8 + length])
        position += 12 + length
    row = zlib.decompressobj().decompress(b"".join(chunks), 8)
    return row[4]


def escape_html(text: str) -> str:
    return text.replace("&", "&amp;").replace("<", "&lt;").replace(">", "&gt;")


class VisibleText(HTMLParser):
    """Collects the text that a visitor reads: the body text, alt text, and labels.

    It skips code, preformatted text, scripts, styles, SVG, the head, and
    number cells of tables.
    """

    SKIP = {"code", "pre", "script", "style", "svg", "head", "kbd", "samp"}
    VOID = {"area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "source", "track", "wbr"}

    def __init__(self) -> None:
        super().__init__(convert_charrefs=True)
        self.parts: list[str] = []
        self._stack: list[bool] = []

    def handle_starttag(self, tag: str, attrs: list[tuple[str, str | None]]) -> None:
        a = {key: value or "" for key, value in attrs}
        skipping = bool(self._stack and self._stack[-1])
        if not skipping:
            for key in ("aria-label", "alt", "placeholder"):
                if a.get(key):
                    self.parts.append(a[key])
        if tag in self.VOID:
            return
        self._stack.append(skipping or tag in self.SKIP or "num" in a.get("class", "").split())

    def handle_endtag(self, tag: str) -> None:
        if tag not in self.VOID and self._stack:
            self._stack.pop()

    def handle_data(self, data: str) -> None:
        if not (self._stack and self._stack[-1]):
            self.parts.append(data)


def visible_text(raw: str) -> str:
    parser = VisibleText()
    parser.feed(raw)
    parser.close()
    return "\n".join(part for part in parser.parts if part.strip())


def llms_prose(text: str) -> str:
    """Returns the prose lines of an llms file, without code, tables, and link syntax."""
    lines = []
    for line in text.splitlines():
        if line.startswith("|"):
            continue
        line = re.sub(r"^\s*(- |> )", "", line)
        line = re.sub(r"`[^`]*`", "", line)
        line = re.sub(r"\]\([^)]*\): ", "] ", line)
        line = re.sub(r"https?://\S+", "", line)
        lines.append(line)
    return "\n".join(lines)


ALLOWED_SLASH_TERMS = ("PDF/UA", "PDF/A", "I/O")


def punctuation_problems(text: str) -> list[str]:
    problems = []
    for line in text.splitlines():
        clean = line
        for term in ALLOWED_SLASH_TERMS:
            clean = clean.replace(term, "")
        checks = [
            (";", ";" in clean),
            ("colon", re.search(r"(?<!\d):(?!\d)", clean) is not None),
            ("word slash", re.search(r"[A-Za-z]/[A-Za-z]|[A-Za-z] / [A-Za-z]", clean) is not None),
            ("spaced hyphen", " - " in clean),
            ("ampersand or arrow", re.search(r"&|→|->", clean) is not None),
        ]
        problems += [f"{label}: {line.strip()}" for label, bad in checks if bad]
    return problems


class SiteSeoTests(unittest.TestCase):
    maxDiff = None

    # Inventory and head ------------------------------------------------

    def test_page_inventory(self) -> None:
        html = {path.name for path in SITE.glob("*.html") if not path.name.startswith("._")}
        self.assertEqual(html, set(EXPECTED_PAGES) | {"404.html", GSC_FILE})
        for name, title in EXPECTED_PAGES.items():
            with self.subTest(page=name):
                _, page = parse(name)
                self.assertEqual(normalize(page.title), title)
                self.assertEqual(page.h1_count, 1, "each page has one h1")
                self.assertTrue(page.h1_text)

    def test_head_metadata_and_social_tags(self) -> None:
        for name, title in EXPECTED_PAGES.items():
            with self.subTest(page=name):
                raw, page = parse(name)
                url = canonical(name)
                self.assertTrue(raw.startswith("<!doctype html>"))
                self.assertEqual(page.html_attrs.get("lang"), "en")
                self.assertEqual(page.html_attrs.get("data-theme"), "light")
                description = page.metas["description"][0]
                self.assertTrue(60 <= len(description) <= 170, f"description length {len(description)}")
                self.assertEqual(page.metas["robots"], [ROBOTS])
                self.assertEqual(page.metas["color-scheme"], ["light"])
                self.assertEqual(page.metas["theme-color"], ["#f7f4ee"])
                self.assertEqual(page.metas["theme-color-media"], [""])
                rels = {}
                for link in page.links:
                    rels.setdefault(link.get("rel"), []).append(link)
                self.assertEqual([link["href"] for link in rels["canonical"]], [url])
                self.assertEqual({(link["type"], link["href"]) for link in rels["alternate"]}, ALTERNATES)
                self.assertEqual([link["href"] for link in rels["manifest"]], ["./manifest.webmanifest"])
                self.assertEqual([(link["type"], link["href"]) for link in rels["icon"]], [("image/svg+xml", "./assets/favicon.svg")])
                self.assertEqual([link["href"] for link in rels["stylesheet"]], ["./styles.css"])
                expected = {
                    "og:site_name": ["Weavon"],
                    "og:title": [title],
                    "og:description": [description],
                    "og:url": [url],
                    "og:image": [OG_IMAGE],
                    "og:image:type": ["image/png"],
                    "og:image:width": ["1200"],
                    "og:image:height": ["630"],
                    "twitter:card": ["summary_large_image"],
                    "twitter:title": [title],
                    "twitter:description": [description],
                    "twitter:image": [OG_IMAGE],
                }
                for key, value in expected.items():
                    self.assertEqual(page.metas.get(key), value, key)
                self.assertIn(page.metas["og:type"][0], ("website", "article"))
                self.assertTrue(page.metas["og:image:alt"][0])
                self.assertEqual(page.metas["og:image:alt"], page.metas["twitter:image:alt"])

    def test_zero_flash_theme_script(self) -> None:
        """The site has one light theme. The only inline script marks the page for motion before the first paint."""
        for name in [*EXPECTED_PAGES, "404.html"]:
            with self.subTest(page=name):
                _, page = parse(name)
                self.assertEqual(page.html_attrs.get("data-theme"), "light")
                self.assertEqual(len(page.inline_scripts), 1)
                script = page.inline_scripts[0]
                self.assertIn('classList.add("js")', script)
                for needle in ("localStorage", "prefers-color-scheme", "dark"):
                    self.assertNotIn(needle, script)
                order = page.head_order
                self.assertLess(order.index("link:stylesheet"), order.index("script:classic"))
                self.assertLess(order.index("script:classic"), order.index("script:module"))

    def test_og_card_png_is_1200_by_630(self) -> None:
        data = (SITE / "assets/og-card.png").read_bytes()
        self.assertEqual(data[:8], b"\x89PNG\r\n\x1a\n")
        self.assertEqual(data[12:16], b"IHDR")
        self.assertEqual(struct.unpack(">II", data[16:24]), (1200, 630))
        for asset in ("favicon.svg", "weavon-mark.svg", "weavon-mark-dark.svg", "og-card.svg"):
            root = ET.fromstring((SITE / "assets" / asset).read_text(encoding="utf-8"))
            self.assertEqual(root.tag, "{http://www.w3.org/2000/svg}svg", asset)
        og_raw = (SITE / "assets/og-card.svg").read_text(encoding="utf-8")
        og = ET.fromstring(og_raw)
        self.assertEqual((og.get("width"), og.get("height")), ("1200", "630"))
        self.assertIn("MIT or Apache-2.0", og_raw)
        self.assertNotIn("MIT/Apache-2.0", og_raw)

    def test_404_page(self) -> None:
        _, page = parse("404.html")
        self.assertEqual(page.metas["robots"], ["noindex,follow"])
        self.assertEqual(page.footer_links, FOOTER)
        self.assertEqual(page.jsonld, [])
        base = next(link for link in page.refs if link[0] == "base")
        self.assertEqual(base[1], "/weavon/")

    # JSON-LD ---------------------------------------------------------------

    def test_jsonld_graphs(self) -> None:
        for name, types in EXPECTED_GRAPHS.items():
            with self.subTest(page=name):
                _, page = parse(name)
                self.assertEqual(len(page.jsonld), 1)
                payload = json.loads(page.jsonld[0])
                self.assertEqual(payload["@context"], "https://schema.org")
                nodes = payload["@graph"]
                self.assertCountEqual([item["@type"] for item in nodes], types)
                url = canonical(name)
                by_type = {item["@type"]: item for item in nodes}
                if "BreadcrumbList" in by_type:
                    crumbs = by_type["BreadcrumbList"]["itemListElement"]
                    self.assertEqual([crumb["position"] for crumb in crumbs], [1, 2])
                    self.assertEqual([crumb["item"] for crumb in crumbs], [ORIGIN, url])
                if "HowTo" in by_type:
                    steps = by_type["HowTo"]["step"]
                    self.assertGreaterEqual(len(steps), 3)
                    for position, step in enumerate(steps, start=1):
                        self.assertEqual(step["position"], position)
                        base, _, fragment = step["url"].partition("#")
                        self.assertEqual(base, url)
                        self.assertIn(fragment, page.ids)
                        self.assertTrue(step["name"] and step["text"])
                if "TechArticle" in by_type:
                    article = by_type["TechArticle"]
                    self.assertEqual(article["headline"], EXPECTED_PAGES[name])
                    self.assertEqual(article["publisher"], {"@id": f"{ORIGIN}#organization"})
                    self.assertEqual(article["isPartOf"], {"@id": f"{ORIGIN}#website"})
                    self.assertIn({"@id": f"{ORIGIN}#software"}, article["mentions"])
                    self.assertEqual(article["speakable"]["cssSelector"], ["h1", ".direct-answer"])
                    self.assertEqual(article["image"], OG_IMAGE)
                    date.fromisoformat(article["dateModified"])
                    self.assertTrue(page.direct_answers and all(page.direct_answers))
                if "Dataset" in by_type:
                    dataset = by_type["Dataset"]
                    self.assertEqual(dataset["license"], LICENSES)
                    self.assertIs(dataset["isAccessibleForFree"], True)
                    for download in dataset["distribution"]:
                        self.assertEqual(download["encodingFormat"], "application/json")
                        self.assertTrue(local_path(download["contentUrl"], url).is_file())
                for item in nodes:
                    if item["@type"] in ("SoftwareApplication", "WebApplication"):
                        self.assertEqual(item["offers"]["price"], "0")
                        self.assertNotIn("aggregateRating", item)
                for found in re.findall(r'"(https://weavon\.github\.io/weavon/[^"#]*)', page.jsonld[0]):
                    self.assertTrue(local_path(found, url).is_file(), found)

    def test_index_graph_links_one_knowledge_graph(self) -> None:
        nodes = {item["@type"]: item for item in graph("index.html")}
        self.assertEqual(nodes["Organization"]["@id"], f"{ORIGIN}#organization")
        self.assertEqual(nodes["WebSite"]["@id"], f"{ORIGIN}#website")
        app = nodes["SoftwareApplication"]
        self.assertEqual(app["@id"], f"{ORIGIN}#software")
        self.assertEqual(app["license"], LICENSES)
        self.assertEqual(app["softwareVersion"], load("data/latest.json")["weavonVersion"])
        self.assertEqual(app["codeRepository"], REPO)

    def test_visible_faq_matches_jsonld_word_for_word(self) -> None:
        for name in EXPECTED_PAGES:
            with self.subTest(page=name):
                _, page = parse(name)
                expected = FAQ_COUNTS.get(name, 0)
                nodes = {item["@type"]: item for item in graph(name)}
                self.assertEqual("FAQPage" in nodes, expected > 0)
                self.assertEqual(len(page.faq), expected)
                entities = nodes.get("FAQPage", {}).get("mainEntity", [])
                self.assertEqual(len(entities), expected)
                self.assertEqual(len({question for question, _ in page.faq}), expected, "questions are unique")
                for entity, (question, answer) in zip(entities, page.faq):
                    self.assertEqual(entity["@type"], "Question")
                    self.assertEqual(entity["acceptedAnswer"]["@type"], "Answer")
                    self.assertTrue(question and answer)
                    self.assertEqual(normalize(entity["name"]), question)
                    self.assertEqual(normalize(entity["acceptedAnswer"]["text"]), answer)

    # Navigation and links ------------------------------------------------

    def test_footer_is_identical_on_each_page(self) -> None:
        for name in [*EXPECTED_PAGES, "404.html"]:
            with self.subTest(page=name):
                _, page = parse(name)
                self.assertEqual(page.footer_links, FOOTER)

    def test_header_navigation(self) -> None:
        for name in EXPECTED_PAGES:
            with self.subTest(page=name):
                _, page = parse(name)
                self.assertEqual([(href, text) for href, text, _ in page.nav_links], HEADER_NAV)
                current = [href for href, _, flag in page.nav_links if flag]
                target = {"index.html": "./", "playground.html": "./playground.html", "benchmarks.html": "./benchmarks.html", "dashboard.html": "./dashboard.html", "install.html": "./install.html"}
                self.assertEqual(current, [target[name]] if name in target else [])
                self.assertNotIn("theme-switch", page.classes, "the site is light only")

    def test_internal_links_resolve(self) -> None:
        for name in [*EXPECTED_PAGES, "404.html"]:
            with self.subTest(page=name):
                _, page = parse(name)
                base = f"{ORIGIN}" if name == "404.html" else canonical(name)
                for tag, ref in page.refs:
                    if tag == "base" or ref.startswith(("mailto:", "data:")):
                        continue
                    if ref.startswith("#"):
                        if ref != "#":
                            self.assertIn(ref[1:], page.ids, ref)
                        continue
                    path = local_path(ref, base)
                    if path is None:
                        continue
                    self.assertTrue(path.is_file(), f"{name}: {ref}")
                    fragment = urlparse(ref).fragment
                    if fragment and path.suffix == ".html":
                        self.assertIn(fragment, parse(path.name)[1].ids, f"{name}: {ref}")

    def test_noscript_fallbacks(self) -> None:
        for name in NOSCRIPT_PAGES:
            with self.subTest(page=name):
                _, page = parse(name)
                self.assertTrue(page.noscript and all(page.noscript))

    def test_no_external_resources_or_trackers(self) -> None:
        for name in [*EXPECTED_PAGES, "404.html"]:
            with self.subTest(page=name):
                raw, page = parse(name)
                for script in page.scripts:
                    if "src" in script:
                        self.assertTrue(script["src"].startswith("./"), script["src"])
                        self.assertEqual(script.get("type"), "module")
                for link in page.links:
                    if link.get("rel") == "canonical":
                        continue
                    if link.get("rel") == "alternate" and link["href"].startswith(ORIGIN):
                        continue
                    self.assertFalse(re.match(r"^(https?:)?//", link["href"]), link["href"])
                for tag, ref in page.refs:
                    if tag in ("img", "iframe", "script", "source", "video", "audio"):
                        self.assertFalse(re.match(r"^(https?:)?//", ref), ref)
                self.assertIsNone(TRACKERS.search(raw))
        css = (SITE / "styles.css").read_text(encoding="utf-8")
        self.assertNotIn("@import", css)
        # Fonts are self-hosted WOFF2 files. No font, image, or style comes from another origin.
        faces = re.findall(r"@font-face\s*\{([^}]*)\}", css)
        self.assertEqual(len(faces), 3)
        for face in faces:
            self.assertIn("font-display: swap", face)
            for url in re.findall(r"url\(([^)]*)\)", face):
                path = url.strip("\"'")
                self.assertRegex(path, r"^\./assets/fonts/[a-z0-9-]+\.woff2$")
                self.assertTrue((SITE / path).is_file(), path)
        for url in re.findall(r"url\(([^)]*)\)", css):
            value = url.strip("\"'")
            self.assertFalse(re.match(r"^(https?:)?//", value), value)
            self.assertTrue(value.startswith("./"), url)
        for path in [*(p for p in SITE.glob("*.js") if not p.name.startswith("._")), SITE / "wasm/weavon.mjs"]:
            source = path.read_text(encoding="utf-8")
            self.assertIsNone(TRACKERS.search(source), path.name)
            for spec in re.findall(r"^\s*import\b[^\"']*[\"']([^\"']+)[\"']", source, re.MULTILINE):
                self.assertTrue(spec.startswith("./"), f"{path.name}: {spec}")

    # Copy rules ---------------------------------------------------------

    def test_no_dashes_curly_quotes_or_hype(self) -> None:
        for path in text_files():
            text = path.read_text(encoding="utf-8")
            relative = path.relative_to(SITE)
            for char, label in FORBIDDEN_CHARACTERS.items():
                self.assertNotIn(char, text, f"{relative} has an {label}")
            if path.suffix in (".html", ".txt", ".xml", ".json", ".js"):
                match = HYPE.search(text)
                self.assertIsNone(match, f"{relative}: {match.group(0) if match else ''}")
        for name in EXPECTED_PAGES:
            payload = parse(name)[1].jsonld[0]
            for char in FORBIDDEN_CHARACTERS:
                self.assertNotIn(char, payload)

    def test_no_stale_project_names(self) -> None:
        for path in site_files():
            data = path.read_bytes()
            text = data.decode("utf-8", errors="ignore") if path.suffix != ".wasm" else ""
            self.assertIsNone(STALE.search(text), str(path.relative_to(SITE)))
            self.assertIsNone(STALE.search(path.name))
        for path in (p for p in (ROOT / "tools/site").glob("*.py") if not p.name.startswith("._")):
            self.assertIsNone(STALE.search(path.read_text(encoding="utf-8")), path.name)

    def test_design_rules(self) -> None:
        css = (SITE / "styles.css").read_text(encoding="utf-8")
        self.assertNotRegex(css, r"transition\s*:\s*all|transition-property\s*:\s*all")
        self.assertIn("@media (prefers-reduced-motion: reduce)", css)
        self.assertIn("tabular-nums", css)
        for name in [*EXPECTED_PAGES, "404.html"]:
            _, page = parse(name)
            self.assertFalse(page.classes & {"eyebrow", "kicker", "badge", "chip", "pill", "tag"}, name)
        # One light palette: warm archival paper, printer's ink, press vermilion, and panda jade.
        palettes = []
        for selector, body in re.findall(r"(:root[^{]*)\{([^{}]*)\}", css):
            tokens = dict(re.findall(r"--([a-z0-9-]+)\s*:\s*(#[0-9a-fA-F]{6})", body))
            if "bg" in tokens:
                palettes.append((selector.strip(), tokens))
        self.assertEqual([selector for selector, _ in palettes], [":root"], "one light theme")
        self.assertNotIn('data-theme="dark"', css)
        self.assertNotIn("prefers-color-scheme", css)
        tokens = palettes[0][1]
        self.assertEqual(tokens["bg"].lower(), "#f7f4ee")
        self.assertEqual(tokens["accent"].lower(), "#096958")
        self.assertEqual(tokens["press"].lower(), "#a93220")
        for surface in ("bg", "s1", "s2", "s3", "paper"):
            for ink in ("ink", "ink-2", "ink-3", "accent", "press", "pass", "partial", "fail"):
                with self.subTest(pair=(ink, surface)):
                    self.assertGreaterEqual(contrast(tokens[ink], tokens[surface]), 4.5)
        self.assertGreaterEqual(contrast(tokens["accent-ink"], tokens["accent"]), 4.5)
        self.assertGreaterEqual(contrast(tokens["press-ink"], tokens["press"]), 4.5)

    # Crawler, feed and verification files -----------------------------------

    def test_robots_txt(self) -> None:
        text = (SITE / "robots.txt").read_text(encoding="utf-8")
        groups: dict[str, list[str]] = {}
        agent = None
        for line in text.splitlines():
            if not line or line.startswith("#"):
                continue
            key, _, value = line.partition(":")
            key, value = key.strip().lower(), value.strip()
            if key == "user-agent":
                agent = value
                groups[agent] = []
            elif key in ("allow", "disallow"):
                groups[agent].append(f"{key}:{value}")
        self.assertEqual(list(groups), list(CRAWLERS))
        for bot, rules in groups.items():
            self.assertEqual(rules, ["allow:/"], bot)
        self.assertIn(f"Sitemap: {ORIGIN}sitemap.xml", text.splitlines())
        comments = "\n".join(line for line in text.splitlines() if line.startswith("#"))
        for name in ("llms.txt", "llms-full.txt", "feed.xml"):
            self.assertIn(f"{ORIGIN}{name}", comments)

    def test_sitemap_xml(self) -> None:
        root = ET.parse(SITE / "sitemap.xml").getroot()
        ns = {"sm": "http://www.sitemaps.org/schemas/sitemap/0.9"}
        self.assertEqual(root.tag, "{http://www.sitemaps.org/schemas/sitemap/0.9}urlset")
        urls = [item.findtext("sm:loc", namespaces=ns) for item in root.findall("sm:url", ns)]
        self.assertEqual(sorted(urls), sorted(canonical(name) for name in EXPECTED_PAGES))
        for item in root.findall("sm:url", ns):
            date.fromisoformat(item.findtext("sm:lastmod", namespaces=ns))

    def test_atom_feed(self) -> None:
        ns = {"a": "http://www.w3.org/2005/Atom"}
        root = ET.parse(SITE / "feed.xml").getroot()
        self.assertEqual(root.tag, "{http://www.w3.org/2005/Atom}feed")
        for field in ("a:id", "a:title", "a:updated", "a:author/a:name"):
            self.assertTrue(root.findtext(field, namespaces=ns), field)
        datetime.fromisoformat(root.findtext("a:updated", namespaces=ns).replace("Z", "+00:00"))
        self.assertIn(f"{ORIGIN}feed.xml", [link.get("href") for link in root.findall("a:link", ns) if link.get("rel") == "self"])
        entries = root.findall("a:entry", ns)
        self.assertGreaterEqual(len(entries), 1)
        ids = set()
        for entry in entries:
            for field in ("a:id", "a:title", "a:updated", "a:summary"):
                self.assertTrue(entry.findtext(field, namespaces=ns), field)
            datetime.fromisoformat(entry.findtext("a:updated", namespaces=ns).replace("Z", "+00:00"))
            link = entry.find("a:link", ns)
            self.assertTrue(local_path(link.get("href"), ORIGIN).is_file())
            ids.add(entry.findtext("a:id", namespaces=ns))
        self.assertEqual(len(ids), len(entries))
        version = load("data/latest.json")["weavonVersion"]
        self.assertIn(f"Weavon {version}", [entry.findtext("a:title", namespaces=ns) for entry in entries])

    def test_verification_files(self) -> None:
        self.assertRegex(INDEXNOW_KEY, r"^[0-9a-f]{32}$")
        self.assertEqual((SITE / f"{INDEXNOW_KEY}.txt").read_bytes(), INDEXNOW_KEY.encode())
        self.assertEqual((SITE / GSC_FILE).read_bytes(), f"google-site-verification: {GSC_FILE}".encode())
        keys = [path for path in SITE.glob("*.txt") if re.fullmatch(r"[0-9a-f]{32}\.txt", path.name)]
        self.assertEqual([path.name for path in keys], [f"{INDEXNOW_KEY}.txt"])

    def test_manifest(self) -> None:
        manifest = json.loads((SITE / "manifest.webmanifest").read_text(encoding="utf-8"))
        self.assertEqual(manifest["name"], "Weavon")
        self.assertEqual(manifest["start_url"], "./")
        self.assertEqual(manifest["theme_color"], "#f7f4ee")
        self.assertEqual(manifest["background_color"], "#f7f4ee")
        for icon in manifest["icons"]:
            self.assertTrue((SITE / icon["src"]).is_file())

    def test_llms_files(self) -> None:
        short = (SITE / "llms.txt").read_text(encoding="utf-8")
        full = (SITE / "llms-full.txt").read_text(encoding="utf-8")
        self.assertTrue(short.startswith("# Weavon\n\n> "))
        self.assertTrue(full.startswith("# Weavon"))
        for name in EXPECTED_PAGES:
            self.assertIn(f"({canonical(name)})", short, name)
        for link in re.findall(r"\]\((https://weavon\.github\.io/weavon/[^)]*)\)", short):
            self.assertTrue(local_path(link, ORIGIN).is_file(), link)
        for heading in ("## Measured compatibility", "## Compat mode and native mode", "## Native subcommands and features",
                        "## Embedded PDF engine", "## PDF reader", "## Bindings and embedding", "## WebAssembly",
                        "## Benchmarks", "## Safety", "## Install", "## Differences from Pandoc that a user can see"):
            self.assertIn(heading, full)
        for caveat in ("WinAnsi", "46 units differ on purpose", "15 other units are deliberate", "Carta 0.0.16", "ferrodoc 1.0.1", "install.sh | sh", "brew install weavon/tap/weavon"):
            self.assertIn(caveat, full)
        self.assertIn("WinAnsi", short)

    # Data and receipts ----------------------------------------------------

    def test_data_files_are_valid_and_match_receipts(self) -> None:
        for path in (SITE / "data").glob("*.json"):
            if not path.name.startswith("._"):
                json.loads(path.read_text(encoding="utf-8"))
        latest = load("data/latest.json")
        schema = load("data/dashboard.schema.json")
        self.assertEqual(validate(latest, schema), [])
        caps = load_repo("spec/capabilities.json")
        corpus = load_repo("spec/corpus.json")
        suite = load_repo("spec/pandoc-testsuite.json")
        summary = latest["summary"]
        self.assertEqual(summary["conformance"]["passing"], caps["summary"]["units"]["passing"])
        self.assertEqual(summary["conformance"]["total"], caps["summary"]["units"]["total"])
        keys = {"inputFormats": "input_formats", "outputFormats": "output_formats", "extensions": "extensions", "options": "options"}
        for key, source in keys.items():
            self.assertEqual([entry["name"] for entry in latest[key]], sorted(caps[source]))
            self.assertEqual([entry["status"] for entry in latest[key]], [caps[source][name]["status"] for name in sorted(caps[source])])
            self.assertEqual(summary[key]["passing"], caps["summary"][source]["passing"])
            self.assertEqual(summary[key]["partial"], caps["summary"][source].get("partial", 0))
            self.assertEqual(summary[key]["notApplicable"], caps["summary"][source].get("not_applicable", 0))
            self.assertEqual(summary[key]["total"], len(caps[source]))
        self.assertEqual((summary["corpus"]["passing"], summary["corpus"]["total"]), (corpus["totals"]["pass"], corpus["totals"]["units"]))
        self.assertEqual((summary["pandocTestSuite"]["passing"], summary["pandocTestSuite"]["total"]), (suite["totals"]["pass"], suite["totals"]["run"]))
        server = summary["server"]
        self.assertEqual(sum(group["units"] for group in server["deliberateGroups"]), server["deliberate"])
        self.assertEqual(server["matrixTotal"] - server["matrixEqual"], server["deliberate"])
        self.assertRegex(latest["siteCommit"], r"^[0-9a-f]{7,40}$")

        facts = load("data/facts.json")
        self.assertEqual(facts["version"], latest["weavonVersion"])
        self.assertEqual(facts["siteCommit"], latest["siteCommit"])
        for url in facts["data"].values():
            self.assertTrue(local_path(url, ORIGIN).is_file(), url)
        for fact in facts["facts"]:
            self.assertTrue((ROOT / fact["source"]).is_file(), fact["source"])

        bench = load(f"data/benchmarks-{latest['weavonVersion']}.json")
        self.assertEqual(bench["weavonVersion"], latest["weavonVersion"])
        self.assertEqual(bench["siteCommit"], latest["siteCommit"])
        raw = load_repo("benchmarks/results/0.1.0-macos-arm64.json")
        results = raw["results"]
        for row in bench["release"]["conversions"]:
            with self.subTest(benchmark=row["name"]):
                for program, field in (("program", "weavonMedianCpuMs"), ("reference", "pandocMedianCpuMs")):
                    median = results[program][row["name"]]["summary"]["cpu"]["median"] * 1000
                    self.assertAlmostEqual(row[field], round(median, 2), places=2)
        self.assertEqual(len(bench["release"]["conversions"]), len(results["program"]))

    def test_benchmark_tables_match_data(self) -> None:
        bench = load("data/benchmarks-0.1.0.json")
        _, page = parse("benchmarks.html")

        def ms(value: float) -> str:
            return f"{value:,.1f} ms"

        wall = [
            [r["name"], ms(r["weavonMs"]), ms(r["pandocMs"]), f"{r['speedup']:.1f}x", f"{r['weavonPeakRssMiB']:.1f} MiB", f"{r['pandocPeakRssMiB']:.1f} MiB"]
            for r in bench["wallTime"]["rows"]
        ]
        self.assertEqual(page.tables["bench-wall"], wall)
        release = [
            [r["name"], f"{r['inputBytes']:,}", f"{r['weavonMedianCpuMs']:.2f}", f"{r['pandocMedianCpuMs']:.2f}", r["ratio"], r["weavonPeakMiB"], r["pandocPeakMiB"], "Yes" if r["equalOutput"] else "No"]
            for r in bench["release"]["conversions"]
        ]
        self.assertEqual(page.tables["bench-release"], release)
        self.assertEqual(page.tables["bench-size"], [[r["name"], f"{r['bytes']:,}", f"{r['mib']:.2f}"] for r in bench["binarySize"]])
        self.assertEqual(page.tables["bench-wasm"], [[r["name"], f"{r['rawBytes']:,}", f"{r['gzipBytes']:,}"] for r in bench["wasm"]])
        comp = bench["competitors"]

        def cell(result: dict, key: str) -> str:
            if not result["supported"]:
                return "Not run"
            parity = "reference" if key == "pandoc" else ("same bytes" if result["byteEqual"] else "differs")
            return f"{ms(result['fastestWallMs'])}, {result['peakRssMiB']:g} MiB, {parity}"

        self.assertEqual(
            page.tables["bench-competitors"],
            [[f"{case['name']}, {case['inputSize']}"] + [cell(case["results"][t["key"]], t["key"]) for t in comp["tools"]] for case in comp["cases"]],
        )
        # The competitor run of 2026-12-01: Weavon is byte-equal in all 11
        # cases, Carta in 4, and ferrodoc in 3. ferrodoc has no LaTeX reader.
        equal = {t["key"]: sum(1 for case in comp["cases"] if case["results"][t["key"]].get("byteEqual")) for t in comp["tools"]}
        self.assertEqual(len(comp["cases"]), 11)
        self.assertEqual((equal["weavon"], equal["carta"], equal["ferrodoc"]), (11, 4, 3))
        self.assertEqual([case["key"] for case in comp["cases"] if not case["results"]["ferrodoc"]["supported"]], ["latex-json"])
        for case in comp["cases"]:
            self.assertNotIn("difference", case["results"]["weavon"])
        self.assertEqual(len(page.tables["bench-corpus"]), len(bench["release"]["corpus"]))
        for row in bench["wallTime"]["rows"]:
            self.assertAlmostEqual(row["speedup"], round(row["pandocMs"] / row["weavonMs"], 1))
            self.assertLess(row["weavonPeakRssMiB"], row["pandocPeakRssMiB"])
        speedups = [row["pandocMs"] / row["weavonMs"] for row in bench["wallTime"]["rows"]]
        span = f"{min(speedups):.1f} to {max(speedups):.1f} times"
        for name in ("benchmarks.html", "index.html", "faster-pandoc.html", "pandoc-vs-weavon.html", "llms.txt", "llms-full.txt"):
            self.assertIn(span, (SITE / name).read_text(encoding="utf-8"), name)
        for name in ("benchmarks.html", "faster-pandoc.html"):
            text = (SITE / name).read_text(encoding="utf-8")
            self.assertIn("Carta 0.0.16", text, name)
            self.assertIn("ferrodoc 1.0.1", text, name)

    def test_dashboard_tables_match_data(self) -> None:
        latest = load("data/latest.json")
        _, page = parse("dashboard.html")
        labels = {"passing": "Pass", "partial": "Partial", "failing": "Fail", "not_applicable": "Not applicable", "not_started": "Not started"}
        for key in ("inputFormats", "outputFormats", "extensions", "options"):
            with self.subTest(table=key):
                rows = page.tables[f"table-{key}"]
                self.assertEqual([row[:2] for row in rows], [[entry["name"], labels[entry["status"]]] for entry in latest[key]])
        text = (SITE / "dashboard.html").read_text(encoding="utf-8")
        for needle in ("46 conformance units differ on purpose", "The 15 other units are deliberate", "I-JSON-01", "I-SERVER-04", "I-CLI-09"):
            self.assertIn(needle, text)

    def test_honest_caveats_are_visible(self) -> None:
        checks = {
            "index.html": ("WinAnsi", "46 conformance units differ on purpose", "15 units of the full server matrix"),
            "embedded-pdf.html": ("WinAnsi", "W_PDF_UNSUPPORTED_RAW_LATEX"),
            "faster-pandoc.html": ("ferrodoc 1.0.1 runs in 2.20 ms", "Carta 0.0.16"),
            "install.html": ("SHA-256", "Rust 1.99 or later"),
        }
        for name, needles in checks.items():
            text = (SITE / name).read_text(encoding="utf-8")
            for needle in needles:
                self.assertIn(needle, text, name)

    def test_no_internal_commit_names(self) -> None:
        for path in text_files():
            text = path.read_text(encoding="utf-8")
            match = INTERNAL.search(text)
            self.assertIsNone(match, f"{path.relative_to(SITE)}: {match.group(0) if match else ''}")

    # Brand ----------------------------------------------------------------

    def test_panda_brand_marks(self) -> None:
        svgs = {
            SITE / "assets/weavon-mark.svg": "0 0 32 32",
            SITE / "assets/weavon-mark-dark.svg": "0 0 32 32",
            SITE / "assets/favicon.svg": "0 0 32 32",
            SITE / "assets/weavon-mascot.svg": "0 0 256 256",
            ROOT / "assets/weavon-logo.svg": "0 0 256 256",
            ROOT / "assets/weavon-logo-dark.svg": "0 0 256 256",
            ROOT / "assets/weavon-avatar.svg": "0 0 512 512",
        }
        for path, view_box in svgs.items():
            with self.subTest(asset=path.name):
                root = ET.fromstring(path.read_text(encoding="utf-8"))
                self.assertEqual(root.tag, "{http://www.w3.org/2000/svg}svg")
                self.assertEqual(root.get("viewBox"), view_box)
                self.assertTrue(root.findtext("{http://www.w3.org/2000/svg}title"))
        light = (ROOT / "assets/weavon-logo.svg").read_text(encoding="utf-8")
        dark = (ROOT / "assets/weavon-logo-dark.svg").read_text(encoding="utf-8")
        # Both logos place the charcoal and ivory panda head on a warm off-white backdrop.
        self.assertIn('fill="#13171d"', light)
        self.assertIn('fill="#fcfbf8"', light)
        self.assertIn('fill="#f3efe6"', light)
        self.assertIn('fill="#13171d"', dark)
        self.assertIn('fill="#f3efe6"', dark)
        self.assertIn('fill="#f3efe6"', (ROOT / "assets/weavon-avatar.svg").read_text(encoding="utf-8"))
        # The panda is the minimalist head only: no mascot body, collar or mouth.
        brand_text = [light, dark, *(p.read_text(encoding="utf-8") for p in svgs)]
        for word in ("collar", "mask", "#0b8075", "#1ec2b3", "#0c7a6e", "#22c3b2"):
            for text in brand_text:
                self.assertNotIn(word, text)
        # The mascot file follows the light or dark setting of the viewer.
        self.assertIn("prefers-color-scheme: dark", (SITE / "assets/weavon-mascot.svg").read_text(encoding="utf-8"))
        for path, size in ((ROOT / "assets/weavon-avatar.png", (512, 512)), (SITE / "assets/weavon-avatar.png", (512, 512)), (SITE / "assets/og-card.png", (1200, 630))):
            with self.subTest(png=path.name):
                data = path.read_bytes()
                self.assertEqual(data[:8], b"\x89PNG\r\n\x1a\n")
                self.assertEqual(struct.unpack(">II", data[16:24]), size)
        self.assertEqual((ROOT / "assets/weavon-avatar.png").read_bytes(), (SITE / "assets/weavon-avatar.png").read_bytes())
        # The header and the footer draw the panda head inline, in theme colors.
        for name in [*EXPECTED_PAGES, "404.html"]:
            raw = (SITE / name).read_text(encoding="utf-8")
            self.assertGreaterEqual(raw.count('<svg class="mark"'), 2, name)
            self.assertIn("var(--panda-ink)", raw, name)
        for name in EXPECTED_PAGES:
            alt = parse(name)[1].metas["og:image:alt"][0]
            self.assertIn("panda head", alt, name)
            self.assertNotIn("sitting", alt, name)

    def test_readme_uses_the_brand_marks(self) -> None:
        readme = (ROOT / "README.md").read_text(encoding="utf-8")
        for needle in ('srcset="assets/weavon-logo-dark.svg"', 'src="assets/weavon-logo.svg"', "install.sh | sh", "install.ps1 | iex"):
            self.assertIn(needle, readme)
        self.assertIsNone(INTERNAL.search(readme))
        for char, label in FORBIDDEN_CHARACTERS.items():
            self.assertNotIn(char, readme, f"README.md has an {label}")

    # Pandas, charts, and motion -------------------------------------------

    def test_panda_illustrations(self) -> None:
        """Each panda is one transparent PNG on the light paper, and each page shows its pandas."""
        for name in PANDAS:
            path = SITE / f"assets/panda-{name}.png"
            with self.subTest(png=path.name):
                data = path.read_bytes()
                self.assertEqual(data[:8], b"\x89PNG\r\n\x1a\n")
                self.assertEqual(struct.unpack(">II", data[16:24]), (512, 512))
                self.assertEqual((data[24], data[25]), (8, 6), "8-bit RGBA")
                self.assertEqual(png_corner_alpha(data), 0, "the corner is transparent")
        used = set()
        for page, names in PANDA_PAGES.items():
            raw = (SITE / page).read_text(encoding="utf-8")
            for name in names:
                with self.subTest(page=page, panda=name):
                    self.assertIn(f'class="panda-scene panda-{name}', raw)
                    self.assertIn(f'src="./assets/panda-{name}.png"', raw)
                used.add(name)
        self.assertEqual(used, set(PANDAS))
        for page in [*EXPECTED_PAGES, "404.html"]:
            raw = (SITE / page).read_text(encoding="utf-8")
            for tag in re.findall(r"<img [^>]*panda-[^>]*>", raw):
                with self.subTest(page=page, img=tag):
                    self.assertIn('alt=""', tag)
                    self.assertIn('loading="lazy"', tag)
                    self.assertIn('width="512" height="512"', tag)
            for scene in re.findall(r'<span class="panda-scene[^"]*"([^>]*)>', raw):
                self.assertIn('aria-hidden="true"', scene, page)
            self.assertNotIn("-dark.png", raw, page)
        css = (SITE / "styles.css").read_text(encoding="utf-8")
        self.assertNotIn("panda-dark", css)
        for animation in ("panda-float 4.6s ease-in-out infinite", "@keyframes stamp", "@keyframes zoom-rail", "@keyframes rock", "@keyframes lean", "@keyframes steam"):
            self.assertIn(animation, css)

    def test_parity_rings(self) -> None:
        latest = load("data/latest.json")
        s = latest["summary"]
        expected = [
            f"{s['conformance']['passing']:,} of {s['conformance']['total']:,} equal",
            f"{s['lua']['equal']:,} of {s['lua']['total']:,} equal",
            f"{s['server']['matrixEqual']:,} of {s['server']['matrixTotal']:,} equal",
            f"{s['corpus']['passing']:,} of {s['corpus']['total']:,} equal",
        ]
        for page in ("dashboard.html",):
            raw = (SITE / page).read_text(encoding="utf-8")
            with self.subTest(page=page):
                self.assertEqual(raw.count('<li class="ring"'), 4)
                self.assertEqual(re.findall(r'<span class="ring-count">([^<]*)</span>', raw), expected)
                for share in re.findall(r'class="ring" style="--p:([0-9.]+)', raw):
                    self.assertTrue(0.99 <= float(share) <= 1.0, share)

    def test_index_keeps_the_parity_table_on_the_dashboard(self) -> None:
        latest = load("data/latest.json")
        s = latest["summary"]
        raw = (SITE / "index.html").read_text(encoding="utf-8")
        match = re.search(r'<section [^>]*id="checked".*?</section>', raw, re.DOTALL)
        self.assertIsNotNone(match)
        section = match.group(0)
        self.assertIn('href="./dashboard.html"', section)
        self.assertIn('class="par-ring"', section)
        share = s["conformance"]["passing"] / s["conformance"]["total"]
        self.assertIn(f'style="--p:{share:.4f}"', section)

        def receipt(passing: int, total: int) -> str:
            return f'<span data-count>{passing:,}</span> / {total:,}'

        expected_receipts = [
            f"{100 * share:.2f}%",
            receipt(s["conformance"]["passing"], s["conformance"]["total"]),
            receipt(s["corpus"]["passing"], s["corpus"]["total"]),
            receipt(s["lua"]["equal"], s["lua"]["total"]),
            receipt(s["highlightLanguages"], s["highlightLanguages"]),
            receipt(s["pandocTestSuite"]["passing"], s["pandocTestSuite"]["total"]),
            f"{s['inputFormats']['passing']} of {s['inputFormats']['total']} readers and {s['outputFormats']['passing']} of {s['outputFormats']['total']} writers pass every test",
            f"{s['conformance']['deliberate']} units differ on purpose",
            "0 regressions",
        ]
        for needle in expected_receipts:
            self.assertIn(needle, section, needle)
        self.assertNotIn('id="table-inputFormats"', raw)
        self.assertIn('<table id="table-inputFormats"', (SITE / "dashboard.html").read_text(encoding="utf-8"))

    def test_paragraphs_are_short(self) -> None:
        """A visible paragraph has at most two sentences and 40 words. Folds may hold method notes."""
        for page in ("index.html", "install.html", "benchmarks.html", *(name for name in FAQ_COUNTS if name != "index.html")):
            raw = (SITE / page).read_text(encoding="utf-8")
            raw = re.sub(r'<details class="fold">.*?</details>|<noscript>.*?</noscript>|<footer.*?</footer>', "", raw, flags=re.DOTALL)
            for match in re.finditer(r"<p\b[^>]*>(.*?)</p>", raw, re.DOTALL):
                text = normalize(re.sub(r"<[^>]+>", "", match.group(1)))
                sentences = [part for part in re.split(r"(?<=[.?!])\s+(?=[A-Z0-9])", text) if part]
                with self.subTest(page=page, paragraph=text[:60]):
                    self.assertLessEqual(len(sentences), 2)
                    self.assertLessEqual(len(text.split()), 40)
        lede = visible_text(re.search(r'<p class="hero-sub">.*?</p>', (SITE / "index.html").read_text(encoding="utf-8")).group(0))
        self.assertLess(len(lede.split()), 18, lede)

    def test_comparison_charts(self) -> None:
        for page in ("benchmarks.html", "pandoc-vs-weavon.html"):
            raw = (SITE / page).read_text(encoding="utf-8")
            with self.subTest(page=page):
                self.assertEqual(raw.count("data-compare data-reveal"), 1)
                for metric in ("speed", "memory", "size", "parity"):
                    self.assertIn(f'id="compare-chart-tab-{metric}"', raw)
                for value in re.findall(r'class="cbar cbar-[a-z]+" style="--v:([0-9.]+)"', raw):
                    self.assertTrue(0 < float(value) <= 1, value)
                for label in ("11 of 11 exact", "4 of 11", "3 of 11", "ferrodoc has no LaTeX reader."):
                    if label.startswith("ferrodoc") and page != "benchmarks.html" and "latex-json" not in raw:
                        continue
                    self.assertIn(label, raw)
                self.assertIn('class="cbar-axis"', raw)
        benchmarks = (SITE / "benchmarks.html").read_text(encoding="utf-8")
        self.assertEqual(benchmarks.count('class="compare-group" data-case='), 22, "11 speed and 11 memory groups")
        self.assertEqual(benchmarks.count('class="bench-svg"'), 3, "efficiency, binary coverage, and speedup SVG charts")
        for svg_str in re.findall(r'<svg class="bench-svg".*?</svg>', benchmarks, re.DOTALL):
            root = ET.fromstring(svg_str)
            self.assertEqual(root.tag, "svg")
            self.assertTrue(root.get("viewBox"))
        css = (SITE / "styles.css").read_text(encoding="utf-8")
        self.assertIn(".reveal-ready .compare-group:not(.is-drawn) .cbar-fill", css)
        self.assertIn(".reveal-ready .rings:not(.is-revealed) .ring-value", css)

    def test_homepage_benchmark_ledger_matches_data(self) -> None:
        """The homepage has one benchmark section. Its ledger data comes from the benchmark receipts."""
        raw = (SITE / "index.html").read_text(encoding="utf-8")
        self.assertEqual(raw.count('id="ledger"'), 1)
        self.assertEqual(raw.count("data-compare"), 0, "the full comparison chart stays on the benchmark pages")
        ledger = json.loads(html.unescape(re.search(r'data-ledger="([^"]*)"', raw).group(1)))
        bench = load(f"data/benchmarks-{load('data/latest.json')['weavonVersion']}.json")
        cases = {case["key"]: case for case in bench["competitors"]["cases"]}
        names = {tool["key"]: f'{tool["name"]} {tool["version"]}' for tool in bench["competitors"]["tools"]}
        self.assertEqual(list(ledger["cases"]), ["md-html", "docx-json", "latex-json", "html-json", "corpus"])
        for slug, view in ledger["cases"].items():
            if slug == "corpus":
                continue
            with self.subTest(case=slug):
                results = cases[slug]["results"]
                for row, key in zip(view["rows"], ("weavon", "carta", "ferrodoc", "pandoc")):
                    self.assertEqual(row["tool"], names[key])
                    result = results[key]
                    if result.get("fastestWallMs") is None:
                        self.assertIsNone(row["time"])
                        self.assertEqual(row["mark"], "none")
                        continue
                    self.assertEqual(row["time"], result["fastestWallMs"])
                    self.assertEqual(row["mem"], result["peakRssMiB"])
                speedup = results["pandoc"]["fastestWallMs"] / results["weavon"]["fastestWallMs"]
                self.assertIn(f"{speedup:.1f}x faster than Pandoc 3.13", view["claimTime"])
                self.assertEqual(view["rows"][0]["mark"], "exact")
                self.assertEqual(view["rows"][3]["mark"], "reference")
        corpus = {(row["program"], row["jobs"]): row for row in bench["release"]["corpus"]}
        weavon4 = corpus[("Weavon", 4)]
        self.assertEqual(ledger["cases"]["corpus"]["rows"][0]["timeLabel"], f'{weavon4["wallSeconds"]:.2f} s')
        sizes = {tool["key"]: tool["programBytes"] for tool in bench["competitors"]["tools"]}
        self.assertEqual([row["sizeLabel"] for row in ledger["size"]["rows"]], [f"{sizes[k] / 1e6:.2f} MB" for k in ("weavon", "carta", "ferrodoc", "pandoc")])
        self.assertIn("Apple M1. 21 interleaved runs for each Rust tool and 3 for Pandoc 3.13.", raw)
        self.assertIn('href="./benchmarks.html"', raw)
        for metric in ("time", "mem", "size"):
            self.assertIn(f'data-metric="{metric}"', raw)
        first = re.findall(r'<li class="lg-row[^"]*" style="--v:([0-9.]+)"', raw)
        self.assertEqual(len(first), 4)
        self.assertTrue(all(0 < float(v) <= 1 for v in first), first)

    def test_no_raw_seo_clutter_and_clean_footer(self) -> None:
        """Homepage, header nav, and disclosure footer stay free of raw keyword-stuffed labels."""
        raw_keywords = ("Better Pandoc", "Faster Pandoc", "Best Pandoc alternative", "Pandoc replacement")
        for page in [*EXPECTED_PAGES, "404.html"]:
            raw, parsed = parse(page)
            self.assertEqual(raw.count('class="footer-more fold"'), 1, page)
            for _, label in parsed.footer_links:
                for kw in raw_keywords:
                    self.assertNotEqual(label.lower(), kw.lower(), f"{page} footer: {label}")
            for _, label, _ in parsed.nav_links:
                for kw in raw_keywords:
                    self.assertNotEqual(label.lower(), kw.lower(), f"{page} nav: {label}")
        index_visible = visible_text((SITE / "index.html").read_text(encoding="utf-8")).lower()
        for kw in raw_keywords:
            self.assertNotIn(kw.lower(), index_visible, f"index.html visible text contains {kw}")

    def test_homepage_interactive_showcase_and_counters(self) -> None:
        raw = (SITE / "index.html").read_text(encoding="utf-8")
        self.assertIn('class="scroll-progress"', raw)
        self.assertIn('class="page-loader"', raw)
        for widget in ('id="install"', 'id="desk"', 'id="ledger"', 'id="atlas"', 'id="checked"', 'id="faq"'):
            self.assertEqual(raw.count(widget), 1, widget)
        tabs = re.findall(r'id="desk-tab-([a-z]+)"[^>]*>.*?<span>([^<]+)</span>', raw)
        self.assertEqual([label for _, label in tabs], ["Embedded PDF 1.7", "Word redline", "RAG JSONL", "Parallel build", "SARIF lint", "SVG diagrams"])
        for needle in ("weavon build docs/ --output-dir dist -j 8", "3:5", "5:5", "7:7", "W001", "W002", "W003",
                       "Deterministic with SOURCE_DATE_EPOCH", "Chunk 0 record, markdown excerpt", "--pdf-engine=embedded"):
            self.assertIn(escape_html(needle) if "<" in needle else needle, re.sub(r"</?span[^>]*>", "", raw), needle)
        self.assertGreaterEqual(raw.count("data-count"), 6, "animated counters")
        self.assertGreaterEqual(raw.count("data-draw-rule"), 4, "press rules draw on scroll")
        self.assertEqual(raw.count('data-node="in"'), 6)
        self.assertEqual(raw.count('data-node="out"'), 6)
        self.assertEqual(raw.count('data-node="wf"'), 6)
        workflows = re.findall(r'<li data-node="wf"[^>]*><a href="([^"]+)"', raw)
        self.assertEqual(len(workflows), 6)
        self.assertTrue(all(href.startswith("./") and href.split("#")[0].endswith(".html") for href in workflows))
        hero = re.search(r'<section class="hero".*?</section>', raw, re.DOTALL).group(0)
        self.assertEqual(hero.count('class="btn btn-primary'), 1, "one primary action in the hero")
        self.assertIn('href="./playground.html"', hero)
        for label in ("macOS and Linux", "Drop-in Pandoc", "Windows", "Cargo"):
            self.assertIn(f">{label}</button>", hero)
        self.assertNotIn('id="desk"', hero, "the press desk is a chapter of its own")
        chapters = re.search(r'<nav class="chapter-nav" aria-label="On this page">.*?</nav>', raw, re.DOTALL).group(0)
        self.assertEqual(re.findall(r'href="#([a-z-]+)"', chapters), ["workflows", "formats", "benchmarks", "checked", "faq"])
        order = [raw.index(f'id="{slug}"') for slug in ("workflows", "formats", "benchmarks", "checked", "faq")]
        self.assertEqual(order, sorted(order), "the chapters follow the order of the chapter bar")
        for page in GUIDE_PAGES:
            guide_raw = (SITE / page).read_text(encoding="utf-8")
            self.assertEqual(guide_raw.count('class="related-card"'), 3, f"{page} should have 3 related guides")

    def test_install_paths(self) -> None:
        raw = (SITE / "install.html").read_text(encoding="utf-8")
        commands = (
            "curl -fsSL https://weavon.github.io/weavon/install.sh | sh",
            "install.sh | sh -s -- --as-pandoc",
            "irm https://weavon.github.io/weavon/install.ps1 | iex",
            "brew install weavon/tap/weavon",
            "scoop install weavon/weavon",
            "cargo binstall --git https://github.com/weavon/weavon weavon-cli",
            "- uses: weavon/weavon@v0.1.0",
            "ghcr.io/weavon/weavon",
            "id: weavon-lint",
            "pip install weavon",
            "npm install weavon",
            "code --install-extension weavon-0.1.0.vsix",
            "/plugins/weavon.nvim",
        )
        for command in commands:
            self.assertIn(escape_html(command), raw, command)
        self.assertEqual(raw.count('class="install-group"'), 3)
        chapters = re.search(r'<nav class="chapter-nav" aria-label="On this page">.*?</nav>', raw, re.DOTALL).group(0)
        self.assertEqual(re.findall(r'href="#([a-z-]+)"', chapters), ["steps", "packages", "ci", "bindings"])
        self.assertIn('class="peek"', raw)

    def test_icons_and_motion(self) -> None:
        for page in [*EXPECTED_PAGES, "404.html"]:
            raw = (SITE / page).read_text(encoding="utf-8")
            for tag in re.findall(r'<svg class="icon[^"]*"[^>]*>', raw):
                with self.subTest(page=page):
                    self.assertIn('stroke-width="1.75"', tag)
                    self.assertIn('aria-hidden="true"', tag)
            # The reveal class comes only from app.js, so content shows without JavaScript.
            self.assertNotIn("reveal-ready", raw, page)
            self.assertNotIn("is-revealed", raw, page)
        css = (SITE / "styles.css").read_text(encoding="utf-8")
        self.assertIn(".reveal-ready [data-reveal]:not(.is-revealed)", css)
        self.assertIn(".reveal-ready [data-draw-rule]:not(.is-revealed) .press-rule-line", css)
        self.assertIn("cubic-bezier(0.22, 1, 0.36, 1)", css)
        reduced = css[css.index("@media (prefers-reduced-motion: reduce)"):]
        for needle in ("animation-duration: 0.01ms", "transition-duration: 0.01ms"):
            self.assertIn(needle, reduced)
        app = (SITE / "app.js").read_text(encoding="utf-8")
        self.assertIn("prefers-reduced-motion: reduce", app)
        self.assertIn("IntersectionObserver", app)

    def test_visible_copy_punctuation(self) -> None:
        """The visible copy uses plain punctuation. Code, commands, URLs, and numbers keep their own syntax."""
        for page in [*EXPECTED_PAGES, "404.html"]:
            text = visible_text((SITE / page).read_text(encoding="utf-8"))
            with self.subTest(page=page):
                problems = punctuation_problems(text)
                self.assertEqual(problems, [], page)
        for name in ("llms.txt", "llms-full.txt"):
            with self.subTest(file=name):
                self.assertEqual(punctuation_problems(llms_prose((SITE / name).read_text(encoding="utf-8"))), [], name)

    # Install --------------------------------------------------------------

    def test_hosted_installers(self) -> None:
        for name in INSTALLERS:
            with self.subTest(installer=name):
                source = ROOT / name
                if not source.is_file():
                    self.skipTest(f"{name} is not in the repository yet")
                self.assertTrue((SITE / name).is_file(), f"site/{name} is missing. Run tools/site/build_site.py")
                self.assertEqual((SITE / name).read_bytes(), source.read_bytes())
        for name in ("index.html", "install.html"):
            raw = (SITE / name).read_text(encoding="utf-8")
            for command in ("curl -fsSL https://weavon.github.io/weavon/install.sh | sh", "irm https://weavon.github.io/weavon/install.ps1 | iex", "--as-pandoc", "cargo binstall --git https://github.com/weavon/weavon weavon-cli"):
                self.assertIn(command, raw, name)
            self.assertIn('data-os="windows"', raw, name)
            self.assertIn('data-os="unix"', raw, name)
        howto = {item["@type"]: item for item in graph("install.html")}["HowTo"]
        self.assertEqual(howto["totalTime"], "PT1M")
        self.assertIn("curl -fsSL https://weavon.github.io/weavon/install.sh | sh", howto["step"][0]["text"])

    # Build products -------------------------------------------------------

    def test_wasm_wrapper_is_an_exact_copy(self) -> None:
        self.assertEqual((SITE / "wasm/weavon.mjs").read_bytes(), (ROOT / "crates/weavon-wasm/js/weavon.mjs").read_bytes())
        source = (SITE / "playground.js").read_text(encoding="utf-8")
        self.assertIn('from "./wasm/weavon.mjs"', source)
        self.assertIn('fetch("./wasm/weavon_wasm.wasm")', source)
        wasm = SITE / "wasm/weavon_wasm.wasm"
        if wasm.exists():
            self.assertEqual(wasm.read_bytes()[:4], b"\0asm")

    def test_generator_output_is_in_sync(self) -> None:
        spec = importlib.util.spec_from_file_location("build_site", ROOT / "tools/site/build_site.py")
        module = importlib.util.module_from_spec(spec)
        sys.modules.setdefault("build_site", module)
        spec.loader.exec_module(module)
        stale = []
        targets = [(SITE / relative, content) for relative, content in module.outputs().items()]
        targets += [(ROOT / "assets" / relative, content) for relative, content in module.repo_outputs().items()]
        for path, content in targets:
            data = content.encode("utf-8") if isinstance(content, str) else content
            if not path.is_file() or path.read_bytes() != data:
                stale.append(str(path.relative_to(ROOT)))
        self.assertEqual(stale, [], "run python3 tools/site/build_site.py")


if __name__ == "__main__":
    unittest.main()

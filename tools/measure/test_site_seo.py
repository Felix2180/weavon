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
import json
import re
import struct
import sys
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
    "index.html": "Weavon: Pandoc 3.13 compatible document converter in Rust",
    "better-pandoc.html": "A better Pandoc: native workflows in Weavon",
    "pandoc-replacement.html": "Pandoc replacement: run Weavon as pandoc",
    "faster-pandoc.html": "Faster Pandoc: Weavon speed and memory results",
    "best-pandoc-alternative.html": "Best Pandoc alternative: how to choose one",
    "pandoc-vs-weavon.html": "Pandoc vs Weavon: side-by-side comparison",
    "embedded-pdf.html": "PDF without TeX: the Weavon embedded PDF engine",
    "llm-rag-pipeline.html": "Documents for LLM and RAG pipelines with Weavon",
    "benchmarks.html": "Weavon benchmarks against Pandoc 3.13",
    "install.html": "Install Weavon on macOS, Linux, and Windows",
    "playground.html": "Weavon playground: convert documents in your browser",
    "dashboard.html": "Weavon compatibility report for Pandoc 3.13",
}

EXPECTED_GRAPHS = {
    "index.html": ["WebSite", "Organization", "SoftwareApplication", "FAQPage"],
    "better-pandoc.html": ["TechArticle", "HowTo", "BreadcrumbList", "FAQPage"],
    "pandoc-replacement.html": ["TechArticle", "BreadcrumbList", "FAQPage"],
    "faster-pandoc.html": ["TechArticle", "HowTo", "BreadcrumbList", "FAQPage"],
    "best-pandoc-alternative.html": ["TechArticle", "BreadcrumbList", "FAQPage"],
    "pandoc-vs-weavon.html": ["TechArticle", "BreadcrumbList", "FAQPage"],
    "embedded-pdf.html": ["TechArticle", "SoftwareApplication", "HowTo", "BreadcrumbList", "FAQPage"],
    "llm-rag-pipeline.html": ["TechArticle", "HowTo", "BreadcrumbList", "FAQPage"],
    "benchmarks.html": ["TechArticle", "Dataset", "BreadcrumbList"],
    "install.html": ["HowTo", "BreadcrumbList", "FAQPage"],
    "playground.html": ["WebApplication", "BreadcrumbList"],
    "dashboard.html": ["Dataset", "BreadcrumbList"],
}

FAQ_COUNTS = {
    "index.html": 12,
    "better-pandoc.html": 6,
    "pandoc-replacement.html": 6,
    "faster-pandoc.html": 6,
    "best-pandoc-alternative.html": 6,
    "pandoc-vs-weavon.html": 6,
    "embedded-pdf.html": 6,
    "llm-rag-pipeline.html": 6,
    "install.html": 5,
}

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

HEADER_NAV = [
    ("./", "Overview"), ("./playground.html", "Playground"), ("./benchmarks.html", "Benchmarks"),
    ("./dashboard.html", "Compatibility"), ("./install.html", "Install"),
]

ALTERNATES = {
    ("text/plain", "./llms.txt"),
    ("text/plain", "./llms-full.txt"),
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
        elif tag == "title":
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
        elif tag == "details":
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
                self.assertEqual(page.html_attrs.get("data-theme"), "dark")
                description = page.metas["description"][0]
                self.assertTrue(60 <= len(description) <= 170, f"description length {len(description)}")
                self.assertEqual(page.metas["robots"], [ROBOTS])
                self.assertEqual(page.metas["theme-color"], ["#0b0f14", "#f7f9fb"])
                self.assertEqual(page.metas["theme-color-media"], ["(prefers-color-scheme: dark)", "(prefers-color-scheme: light)"])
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
        for name in [*EXPECTED_PAGES, "404.html"]:
            with self.subTest(page=name):
                _, page = parse(name)
                self.assertEqual(len(page.inline_scripts), 1)
                script = page.inline_scripts[0]
                for needle in ("localStorage", "prefers-color-scheme", "data-theme"):
                    self.assertIn(needle, script)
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
        og = ET.fromstring((SITE / "assets/og-card.svg").read_text(encoding="utf-8"))
        self.assertEqual((og.get("width"), og.get("height")), ("1200", "630"))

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
                self.assertIn("theme-switch", page.classes)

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
                    if link.get("rel") not in ("canonical",):
                        self.assertFalse(re.match(r"^(https?:)?//", link["href"]), link["href"])
                for tag, ref in page.refs:
                    if tag in ("img", "iframe", "script", "source", "video", "audio"):
                        self.assertFalse(re.match(r"^(https?:)?//", ref), ref)
                self.assertIsNone(TRACKERS.search(raw))
        css = (SITE / "styles.css").read_text(encoding="utf-8")
        self.assertNotIn("@import", css)
        self.assertNotIn("@font-face", css)
        for url in re.findall(r"url\(([^)]*)\)", css):
            self.assertTrue(url.strip("\"'").startswith("./"), url)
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
        # Only the three body sizes, except the h1 and the wordmark.
        for selector, body in re.findall(r"([^{}]+)\{([^{}]*)\}", css):
            for value in re.findall(r"font-size\s*:\s*([^;]+);", body):
                if value.strip() in ("var(--text-lg)", "var(--text-md)", "var(--text-sm)", "inherit"):
                    continue
                self.assertRegex(selector.strip(), r"(^|\s|,)(h1|\.hero h1|\.brand)$", f"{selector.strip()}: {value}")
        for name in [*EXPECTED_PAGES, "404.html"]:
            _, page = parse(name)
            self.assertFalse(page.classes & {"eyebrow", "kicker", "badge", "chip", "pill", "tag"}, name)
        themes = {}
        for selector, body in re.findall(r"(:root[^{]*)\{([^{}]*)\}", css):
            tokens = dict(re.findall(r"--([a-z-]+)\s*:\s*(#[0-9a-fA-F]{6})", body))
            if "bg" in tokens:
                themes["light" if "light" in selector else "dark"] = tokens
        self.assertEqual(themes["dark"]["bg"].lower(), "#0b0f14")
        self.assertEqual(themes["dark"]["accent"].lower(), "#1ec2b3")
        self.assertEqual(themes["light"]["bg"].lower(), "#f7f9fb")
        self.assertEqual(themes["light"]["accent"].lower(), "#0b8075")
        for theme, tokens in themes.items():
            for surface in ("bg", "surface"):
                for ink in ("text", "muted", "accent"):
                    with self.subTest(theme=theme, pair=(ink, surface)):
                        self.assertGreaterEqual(contrast(tokens[ink], tokens[surface]), 4.5)
            self.assertGreaterEqual(contrast(tokens["accent-ink"], tokens["accent"]), 4.5)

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
        self.assertEqual(manifest["theme_color"], "#0b0f14")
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
        for caveat in ("WinAnsi", "46 units differ on purpose", "15 other units are deliberate", "Carta was not installed", "ferrodoc was not installed", "install.sh | sh"):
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
        self.assertRegex(latest["siteCommit"], r"^[0-9a-f]{40}$")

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
        self.assertEqual(page.tables["bench-reference"], [[r["name"], ms(r["weavonMs"]), ms(r["cartaMs"])] for r in bench["reference"]["rows"]])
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
            self.assertIn("Carta was not", text, name)
            self.assertIn("ferrodoc was", text, name)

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
            "faster-pandoc.html": ("Published reference numbers for Carta",),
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
        # The light logo is ink on white. The dark logo keeps the white face and
        # adds a light edge, so the black ears show on a dark background.
        self.assertIn('fill="#0b0f14"', light)
        self.assertIn('fill="#ffffff"', light)
        self.assertNotIn("#f8fafc", light)
        self.assertIn('fill="#0b0f14"', dark)
        self.assertIn('stroke="#f8fafc"', dark)
        self.assertIn('fill="#f8fafc"', (ROOT / "assets/weavon-avatar.svg").read_text(encoding="utf-8"))
        # The panda is the minimalist head only: no mascot body, collar or mouth.
        brand_text = [light, dark, *(p.read_text(encoding="utf-8") for p in svgs)]
        for word in ("collar", "mask", "#0b8075", "#1ec2b3"):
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
        for name in ("index.html", "install.html"):
            self.assertIn('<svg class="mascot"', (SITE / name).read_text(encoding="utf-8"), name)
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

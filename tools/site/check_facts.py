#!/usr/bin/env python3
"""Single-source facts verifier and inventory lister for the Weavon repository.

Reads every authoritative source through `site_data.load_repo_facts` and checks
manifests, packaging, documentation, and site files against those sources.

Usage (normally invoked through `tools/site/build_site.py`):
    python3 -B tools/site/check_facts.py
    python3 -B tools/site/check_facts.py --list
    python3 -B tools/site/check_facts.py --list --fact crates
    python3 -B tools/site/check_facts.py --root /path/to/copy
"""

from __future__ import annotations

import argparse
import fnmatch
import html
import json
import os
import re
import subprocess
import sys
import tomllib
from dataclasses import dataclass
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

import site_data as D  # noqa: E402

ROOT = D.ROOT

# English number words (0..99) so variant prose spellings like "fifty-one crates"
# or "five release targets" are caught alongside digits.
_ONES = {
    "zero": 0, "one": 1, "two": 2, "three": 3, "four": 4, "five": 5,
    "six": 6, "seven": 7, "eight": 8, "nine": 9, "ten": 10, "eleven": 11,
    "twelve": 12, "thirteen": 13, "fourteen": 14, "fifteen": 15, "sixteen": 16,
    "seventeen": 17, "eighteen": 18, "nineteen": 19,
}
_TENS = {
    "twenty": 20, "thirty": 30, "forty": 40, "fifty": 50,
    "sixty": 60, "seventy": 70, "eighty": 80, "ninety": 90,
}


def _build_word_numbers() -> dict[str, int]:
    words = dict(_ONES)
    for t_word, t_val in _TENS.items():
        words[t_word] = t_val
        for o_word, o_val in _ONES.items():
            if 1 <= o_val <= 9:
                words[f"{t_word}-{o_word}"] = t_val + o_val
                words[f"{t_word} {o_word}"] = t_val + o_val
    return words


WORD_NUMBERS = _build_word_numbers()
_WORD_NUM_ALT = "|".join(re.escape(w) for w in sorted(WORD_NUMBERS, key=len, reverse=True))
NUM_TOKEN = rf"(?:\d+(?:,\d{{3}})*|\b(?:{_WORD_NUM_ALT})\b)"


def parse_number(token: str) -> int | None:
    cleaned = token.strip().lower()
    if cleaned in WORD_NUMBERS:
        return WORD_NUMBERS[cleaned]
    digits = re.sub(r"[, .\u00a0\u2009\u202f]", "", cleaned)
    return int(digits) if digits.isdigit() else None


_INLINE_HTML_RE = re.compile(r"</?(?:b|strong|em|i|code|span|a|small|mark|sub|sup|u)\b[^>]*>", re.IGNORECASE)
_CELL_CLOSE_RE = re.compile(r"</(?:td|th)>", re.IGNORECASE)
_ANY_TAG_RE = re.compile(r"<[^>]+>")
_MARKUP_SUFFIXES = frozenset({".html", ".htm", ".svg", ".xml"})


_HISTORY_BLOCK_RE = re.compile(
    r"<!--\s*facts:history-(start|end)\s*-->|/\*\s*facts:history-(start|end)\s*\*/|#\s*facts:history-(start|end)\b"
)


def _split_history_segments(raw_line: str, in_block: bool) -> tuple[list[tuple[str, bool]], bool]:
    """Splits a line into (text, is_in_history_block) spans using explicit start/end markers."""
    if "facts:history-" not in raw_line:
        return [(raw_line, in_block)], in_block
    segments: list[tuple[str, bool]] = []
    pos = 0
    cur = in_block
    for m in _HISTORY_BLOCK_RE.finditer(raw_line):
        if m.start() > pos:
            segments.append((raw_line[pos : m.start()], cur))
        kind = m.group(1) or m.group(2) or m.group(3)
        cur = kind == "start"
        pos = m.end()
    if pos < len(raw_line):
        segments.append((raw_line[pos:], cur))
    return segments, cur


def normalize_line(raw: str, is_markup: bool) -> str:
    """Normalizes HTML inline tags, table cells, entities, spaces, and multiplication signs."""
    text = raw
    if is_markup and ("<" in text or "&" in text):
        text = _INLINE_HTML_RE.sub("", text)
        text = _CELL_CLOSE_RE.sub(" | ", text)
        text = _ANY_TAG_RE.sub(" ", text)
        text = html.unescape(text)
    if "\u00a0" in text or "\u2009" in text or "\u202f" in text or "\u00d7" in text:
        text = text.replace("\u00a0", " ").replace("\u2009", " ").replace("\u202f", " ").replace("\u00d7", "x")
    return text


@dataclass(frozen=True)
class Finding:
    fact: str
    path: str
    line: int
    found: str
    expected: str
    source: str
    status: str  # "ok", "history", "stale"
    reason: str = ""

    def format_error(self) -> str:
        return (
            f"{self.path}:{self.line}: fact '{self.fact}' has stale value {self.found!r}, "
            f"expected {self.expected!r} (source: {self.source})"
        )


@dataclass(frozen=True)
class HistoryRule:
    facts: tuple[str, ...]
    path_glob: str
    line_regex: str
    reason: str


# Short, reviewed list of permitted historical mentions. Every entry explains
# why an older value is valid in that specific file and context.
PERMITTED_HISTORY: tuple[HistoryRule, ...] = (
    # Explicit block-delimited history (`<!-- facts:history-start -->`..`<!-- facts:history-end -->` or `# facts:history-start`..`# facts:history-end`).
    HistoryRule(
        ("weavon_version", "pandoc_version", "msrv", "crates", "release_targets",
         "conformance_units", "speed_vs_pandoc", "rss_vs_pandoc", "binary_size", "cold_start",
         "install_urls", "wall_workloads", "v02_vs_v03_speed", "binary_delta", "wasm_sizes", "wasm_speed",
         "format_counts", "highlight_languages", "lua_names", "server_matrix"),
        "*",
        r"__HISTORY_BLOCK__",
        "Explicitly delimited history block (facts:history-start .. facts:history-end).",
    ),
    # Historical release sections in CHANGELOG.md (below the current release).
    HistoryRule(
        ("weavon_version", "pandoc_version", "msrv", "crates", "release_targets",
         "conformance_units", "speed_vs_pandoc", "rss_vs_pandoc", "binary_size", "cold_start",
         "install_urls", "wall_workloads", "v02_vs_v03_speed", "binary_delta", "wasm_sizes", "wasm_speed"),
        "CHANGELOG.md",
        r"__CHANGELOG_OLD_SECTION__",
        "Historical release section in CHANGELOG.md.",
    ),
    # Backward-compatible --compat=pandoc-3.13 token (never exempts a line merely for containing the word 'alias').
    HistoryRule(
        ("pandoc_version", "weavon_version"),
        "*",
        r"--compat=pandoc-3\.13|\"pandoc-3\.13\"|`pandoc-3\.13`|PANDOC_3_13|scripts\s+from\s+v0\.2\.0|v0\.2\.0\s+scripts",
        "Documents backward-compatible --compat=pandoc-3.13 alias for v0.2.0 scripts.",
    ),
    # Historical v0.2.0 vs v0.3.0 comparison tables, headings, and deltas.
    HistoryRule(
        ("weavon_version", "pandoc_version", "msrv", "crates", "release_targets",
         "conformance_units", "speed_vs_pandoc", "rss_vs_pandoc", "binary_size"),
        "README.md",
        r"compared with v0\.2\.0|Weavon v0\.2\.0|than v0\.2\.0|9,256,784 byte|v0\.2\.0 binary|Pandoc 3\.13 \(65,891|5 release targets, Rust 1\.99",
        "Explicit v0.2.0 vs v0.3.0 comparison in README.md.",
    ),
    HistoryRule(
        ("pandoc_version",),
        "spec/server-summary.json",
        r'"oracle":\s*"Pandoc 3\.13"',
        "Server matrix receipt explicitly records recordedFor=v0.2.0 against Pandoc 3.13.",
    ),
    # Recorded v0.2.0 Pandoc 3.13 test suite and server matrix results.
    HistoryRule(
        ("weavon_version", "pandoc_version"),
        "*",
        r"recorded for v0\.2\.0|when this was recorded for v0\.2\.0|Pandoc 3\.13 test suite|external test suite of Pandoc 3\.13|Pandoc 3\.13's external test suite|test suite of Pandoc 3\.13|tag 3\.13|source tree of tag 3\.13|recorded Pandoc 3\.13 run|against Pandoc 3\.13",
        "Results recorded for v0.2.0 against Pandoc 3.13 (explicitly labelled).",
    ),
    # Static Linux musl note in install.sh and docs/BENCHMARKS.md.
    HistoryRule(
        ("weavon_version",),
        "*",
        r"releases after `?v0\.2\.0`?",
        "Explains that static Linux musl archives started after v0.2.0.",
    ),
    # SECURITY.md note on when Lua resource caps were introduced.
    HistoryRule(
        ("weavon_version",),
        "SECURITY.md",
        r"as of v0\.2\.0",
        "Records that Lua CPU and memory limits became active in v0.2.0.",
    ),
    # Historical sections of docs/BENCHMARKS.md (v0.2.0, v0.1.0, 2026-12-05 Typst run, v0.3.0 vs v0.2.0 delta, and 0.1.0 oracle.json note).
    HistoryRule(
        ("weavon_version", "pandoc_version", "release_targets", "speed_vs_pandoc",
         "rss_vs_pandoc", "binary_size", "cold_start"),
        "docs/BENCHMARKS.md",
        r"__BENCHMARKS_HISTORICAL__|Weavon v0\.2\.0|than the v0\.2\.0|pre-v0\.3\.0|oracle\.json` \(Pandoc 3\.13\)",
        "Historical v0.2.0/v0.1.0/2026-12-05 benchmark sections and v0.3.0 vs v0.2.0 comparison in docs/BENCHMARKS.md.",
    ),
    # Historical engineering logs and decision records (section-scoped, never whole-file).
    HistoryRule(
        ("weavon_version", "pandoc_version", "crates", "binary_size", "conformance_units"),
        "docs/ADR.md",
        r"__ADR_HISTORY_SECTION__",
        "Historical pre-v0.3.0 Architecture Decision Record section (ADR 1..36).",
    ),
    HistoryRule(
        ("weavon_version", "pandoc_version", "crates"),
        "docs/ISSUES.md",
        r"__ISSUES_HISTORY_SECTION__",
        "Historical section in docs/ISSUES.md (## Changes in v0.2.0 or ## Closed rows).",
    ),
    HistoryRule(
        ("pandoc_version",),
        "docs/DATA_FILES_LICENCES.md",
        r".*",
        "Data file licence audit explicitly states it audited Pandoc 3.13.",
    ),
    HistoryRule(
        ("pandoc_version",),
        "docs/PRIOR_ART.md",
        r".*",
        "Prior-art table records exact upstream versions audited (Pandoc 3.13 data).",
    ),
    HistoryRule(
        ("pandoc_version",),
        "THIRD_PARTY_NOTICES.md",
        r".*",
        "Third-party attribution table records exact upstream versions ported (Pandoc 3.13 templates/data).",
    ),
    HistoryRule(
        ("pandoc_version",),
        "crates/*/NOTICE.md",
        r".*",
        "Crate attribution notice records exact upstream versions ported (Pandoc 3.13 templates/data).",
    ),
    HistoryRule(
        ("pandoc_version",),
        "crates/weavon-data/data/templates/LICENSE",
        r".*",
        "Upstream licence record for Pandoc 3.13 template snapshot.",
    ),
    HistoryRule(
        ("pandoc_version",),
        "crates/*/tools/*",
        r".*",
        "Crate-local Pandoc 3.13 probe/generator script (oracle migration owned by fix/pandoc-3.14-proof).",
    ),
    HistoryRule(
        ("pandoc_version",),
        "crates/weavon-lua/MODULES.md",
        r"with Pandoc 3\.13",
        "Lua interface header owned by fix/pandoc-3.14-proof.",
    ),
    HistoryRule(
        ("pandoc_version",),
        "crates/weavon-lua/src/*.lua",
        r".*",
        "Embedded Lua probe/prelude comment referencing Pandoc 3.13 (owned by fix/pandoc-3.14-proof).",
    ),
    HistoryRule(
        ("pandoc_version",),
        "crates/weavon-latex-reader/COMMANDS.md",
        r"Pandoc 3\.13",
        "LaTeX command inventory header recorded against Pandoc 3.13.",
    ),
    HistoryRule(
        ("pandoc_version",),
        "crates/weavon-math/tests/oracle_wave3.py",
        r".*",
        "Math oracle test script (owned by fix/pandoc-3.14-proof).",
    ),
    HistoryRule(
        ("pandoc_version",),
        "crates/weavon-typst/tests/known-differences.txt",
        r".*",
        "Typst oracle known-differences file recorded against Pandoc 3.13.",
    ),
    HistoryRule(
        ("pandoc_version",),
        "crates/weavon-layout/tests/vectors.lua",
        r".*",
        "Layout test vector generated from Pandoc 3.13.",
    ),
    HistoryRule(
        ("pandoc_version",),
        "crates/weavon-wasm/tests/smoke.mjs",
        r"pandoc-3\.13|Pandoc 3\.13",
        "WASM smoke test verifying backward-compatible pandoc-3.13 compat alias.",
    ),
    HistoryRule(
        ("binary_size",),
        "CHANGELOG.md",
        r"from 9,256,784 bytes|in v0\.2\.0 to 8,995,752",
        "Changelog v0.2.0 to v0.3.0 binary size comparison.",
    ),
    HistoryRule(
        ("binary_size",),
        "README.md",
        r"9\.26 MB \(9,256,784 B\)",
        "README v0.2.0 to v0.3.0 comparison row.",
    ),
    HistoryRule(
        ("pandoc_version",),
        "docs/README.md",
        r"Pandoc 3\.13|DATA_FILES_LICENCES|PANDOC_TESTSUITE|pandoc-testsuite",
        "Documentation index notes which legacy audit and test-suite docs target Pandoc 3.13.",
    ),
    HistoryRule(
        ("pandoc_version",),
        "docs/CITATIONS.md",
        r"used with Pandoc 3\.13",
        "Documents optional fetch-csl-locales.sh script targeting Pandoc 3.13 data.",
    ),
    HistoryRule(
        ("pandoc_version",),
        "docs/csl/author-date-behaviour.md",
        r".*",
        "Recorded Pandoc 3.13 CSL probe report.",
    ),
    # Site generated and source files: explicit v0.2.0 comparison, 2026-12-04 Carta/ferrodoc run,
    # 2026-11-30 release 0.1.0 CPU baseline, 2026-12-05 Typst PDF run, and historical Atom feed entries.
    HistoryRule(
        ("weavon_version", "pandoc_version", "msrv", "release_targets",
         "conformance_units", "speed_vs_pandoc", "rss_vs_pandoc", "binary_size", "cold_start"),
        "site/feed.xml",
        r"__FEED_OLD_ENTRY__",
        "Historical release entry in Atom feed (site/feed.xml).",
    ),
    HistoryRule(
        ("weavon_version", "pandoc_version", "msrv", "release_targets",
         "conformance_units", "speed_vs_pandoc", "rss_vs_pandoc", "binary_size", "cold_start"),
        "site/*",
        r"2026-12-04|2026-11-30|2026-12-05|release 0\.1\.0|v0\.2 vs v0\.3|Carta 0\.0\.16|ferrodoc|pre-v0\.3\.0|smaller than (?:v0\.2|Weavon 0\.2\.0)|faster than (?:v0\.2|Weavon 0\.2\.0)|from 9\.26 MB|site-2026-12-04|bench-v02-v03|bench-size|bench-competitors|svg-cov-title|svg-eff-desc|3 of 6 measured",
        "Explicitly labelled historical comparison (v0.2 vs v0.3, 2026-12-04 Carta/ferrodoc run, 2026-11-30 v0.1.0 CPU baseline, or 2026-12-05 Typst run).",
    ),
    HistoryRule(
        ("weavon_version", "pandoc_version", "msrv", "release_targets",
         "conformance_units", "speed_vs_pandoc", "rss_vs_pandoc", "binary_size", "cold_start"),
        "site/data/*",
        r"2026-12-04|2026-11-30|2026-12-05|0\.2\.0|0\.1\.0|3\.13|v02|v01|9256784|9377520|195352064|9,256,784|9,377,520|9\.26 MB|9\.38 MB|15\.3x|49\.7x|2\.65 ms|29\.94 ms|pre-v0\.3\.0|9,437,664",
        "Structured historical comparison fields in generated site JSON data.",
    ),
    HistoryRule(
        ("weavon_version", "pandoc_version", "msrv", "release_targets",
         "conformance_units", "speed_vs_pandoc", "rss_vs_pandoc", "binary_size", "cold_start"),
        "tools/site/*",
        r"2026-12-04|2026-11-30|2026-12-05|0\.2\.0|0\.1\.0|3\.13|v0\.2|V02|V01|v02|v01|COMPETITOR_|RELEASE_|PDF_ENGINES_EARLIER|FEED_HISTORY|Carta 0\.0\.16|ferrodoc 1\.0\.1|Pandoc 3\.11|Pandoc 3\.10|pre-v|9,256,784|9256784|9,377,520|9377520|195352064|9,437,664|9\.26 MB|9\.38 MB|15\.3x|49\.7x|2\.65 ms|29\.94 ms|smaller than v\{CW\}|for Weavon \{CW\}|in Weavon \{CW\}|Weavon \{CW\}|in v\{CW\}|5 release targets, Rust 1\.99",
        "Site generator historical comparison datasets and labels (v0.2 vs v0.3, Carta/ferrodoc, v0.1.0 baseline, Atom feed history).",
    ),
    # Historical Pandoc MathML comparison advice (Pandoc 3.10 / 3.11+).
    HistoryRule(
        ("pandoc_version",),
        "*",
        r"Pandoc 3\.1[01]\s+or\s+(?:older|earlier|later)|Pandoc 3\.11 and later",
        "Explains --math-method=plain for Pandoc 3.10/3.11+ MathML change.",
    ),
    # Four exact scripts whose Pandoc 3.13 -> 3.14 oracle migration is owned by branch fix/pandoc-3.14-proof.
    HistoryRule(
        ("pandoc_version",),
        "tools/fetch-csl-locales.sh",
        r"Pandoc 3\.13",
        "Oracle migration owned by branch fix/pandoc-3.14-proof.",
    ),
    HistoryRule(
        ("pandoc_version",),
        "tools/math-parity/make_audit_golden.py",
        r"Pandoc 3\.13",
        "Oracle migration owned by branch fix/pandoc-3.14-proof.",
    ),
    HistoryRule(
        ("pandoc_version",),
        "tools/math-parity/make_golden.py",
        r"Pandoc 3\.13",
        "Oracle migration owned by branch fix/pandoc-3.14-proof.",
    ),
    HistoryRule(
        ("pandoc_version",),
        "tools/math-parity/starmath_rows.py",
        r"Pandoc 3\.13",
        "Oracle migration owned by branch fix/pandoc-3.14-proof.",
    ),
    HistoryRule(
        ("release_targets",),
        "tools/bench/pdf_engines.py",
        r"five release targets",
        "Frozen PDF benchmark input fixture strings (934 B Markdown, 977 B Typst, 1,216 B LaTeX).",
    ),
    # Cargo.toml profile comment recording the 2026-12-02 WASM experiment.
    HistoryRule(
        ("speed_vs_pandoc", "binary_size"),
        "Cargo.toml",
        r"2026-12-02|dist-wasm",
        "Historical 2026-12-02 dist-wasm measurement note in Cargo.toml.",
    ),
)

# Skipped directories with explicit reasons:
# - conformance/: recorded oracle test fixtures and expected outputs (black-box test corpus)
# - third_party/: vendored third-party files with their own upstream metadata
# - benchmarks/results/, benchmarks/inputs/: machine-written raw JSON result receipts and input corpora
# - crates/*/data/, crates/*/tests/replay/, crates/weavon-cli/tests/data/: frozen replay test fixtures
SKIP_PREFIXES = (
    "conformance/",
    "third_party/",
    "benchmarks/results/",
    "benchmarks/inputs/",
    "crates/weavon-highlight/data/",
    "crates/weavon-lua/tests/replay/",
    "crates/weavon-cli/tests/data/",
    "crates/weavon-latex/tests/replay/",
)

# Skipped individual files with explicit reasons:
# - Cargo.lock: machine-generated dependency lockfiles
# - docs/csl/probe-log.tsv, tools/measure/licence-allow.tsv: machine-generated probe/licence logs
# - check_facts.py and unit test suites: contain deliberate synthetic/planted stale strings for testing
SKIP_EXACT = {
    "Cargo.lock",
    "bindings/node/native/Cargo.lock",
    "bindings/python/native/Cargo.lock",
    "docs/csl/probe-log.tsv",
    "tools/measure/licence-allow.tsv",
    "tools/site/check_facts.py",
    "tools/measure/test_facts.py",
    "tools/measure/test_installers.py",
    "tools/measure/test_ecosystem.py",
    "tools/measure/test_site_seo.py",
    "tools/bench/test_pdf_engines.py",
    "tools/bench/test_run.py",
    "tools/corpus/test_corpus.py",
    "tools/test_verify_versions.py",
    "tools/test_check_notices.py",
    "scripts/hooks/test_commit_msg.py",
}

# Binary file formats that cannot hold plain-text fact statements.
BINARY_SUFFIXES = {
    ".png", ".jpg", ".jpeg", ".gif", ".webp", ".ico", ".woff2", ".woff", ".ttf", ".otf",
    ".ttc", ".wasm", ".pdf", ".docx", ".pptx", ".xlsx", ".epub", ".odt", ".zip", ".gz",
    ".tar", ".icc", ".zlib", ".bin", ".sqlite",
}

# Rust doc-comment compatibility claims checked in `.rs` `//!` and `///` lines.
_RS_PANDOC_COMPAT_RE = re.compile(
    r"(?:compatible\s+with\s+Pandoc|Pandoc\s+3\.\d+\s+(?:compatible|mode|compat\b)|"
    r"(?:targets?|drop-in|supports?|built\s+for)\s+Pandoc)\b",
    re.IGNORECASE,
)


# Machine-generated oracle replay fixtures and golden test matrices (not user-facing prose or code).
_REPLAY_FIXTURE_RE = re.compile(
    r"^(?:crates/[^/]+/tests/(?:replay/|data/|.*(?:replay|oracle|golden|changed)\.(?:json|jsonl|tsv|txt)$)"
    r"|crates/weavon-html/src/[^/]+\.jsonl$"
    r"|tools/commonmark-cases/matrices\.json$"
    r"|spec/baseline\.json$)"
)


def _is_text_candidate(rel: str) -> bool:
    if rel in SKIP_EXACT or rel.startswith(SKIP_PREFIXES) or _REPLAY_FIXTURE_RE.match(rel):
        return False
    p = Path(rel)
    if p.suffix.lower() in BINARY_SUFFIXES:
        return False
    # Binding unit tests hold synthetic version strings; crate/binding `.rs` files are scanned on `//!` and `///` comments.
    if rel.startswith("bindings/") and "/tests/" in rel:
        return False
    return True


def list_tracked_files(root: Path) -> list[str]:
    """Lists tracked and non-ignored text candidate files, falling back to os.walk for temp copies."""
    if (root / ".git").exists():
        out = subprocess.check_output(
            ["git", "-C", str(root), "ls-files", "--cached", "--others", "--exclude-standard"],
            text=True,
        )
        files = out.splitlines()
    else:
        files = []
        skip_top = {".git", "__pycache__", "target"}
        for dirpath, dirnames, filenames in os.walk(root):
            rel_dir = Path(dirpath).relative_to(root).as_posix()
            rel_prefix = "" if rel_dir == "." else f"{rel_dir}/"
            dirnames[:] = [
                d
                for d in dirnames
                if d not in skip_top
                and not d.startswith("._")
                and not f"{rel_prefix}{d}/".startswith(SKIP_PREFIXES)
            ]
            for name in filenames:
                if name.startswith("._"):
                    continue
                files.append(f"{rel_prefix}{name}")
    return sorted(rel for rel in files if _is_text_candidate(rel) and (root / rel).is_file())


def _is_permitted_history(fact: str, rel: str, line: str, extra_marker: str = "") -> str | None:
    haystack = f"{extra_marker}\n{line}" if extra_marker else line
    for rule in PERMITTED_HISTORY:
        if fact not in rule.facts:
            continue
        if not fnmatch.fnmatch(rel, rule.path_glob):
            continue
        if re.search(rule.line_regex, haystack):
            return rule.reason
    return None


def _check_structured(root: Path, repo: dict) -> list[Finding]:
    """Structured checks on manifests, packaging, workflows, docs/ARCHITECTURE.md, and docs/BENCHMARKS.md."""
    findings: list[Finding] = []
    ver = repo["weavonVersion"]
    tag = f"v{ver}"
    rel_date = repo["releaseDate"]
    msrv = repo["msrv"]
    toolchain = repo["rustToolchain"]

    def check_regex(rel: str, pattern: str, expected: str, fact: str, source: str, group: int = 1) -> None:
        path = root / rel
        if not path.is_file():
            return
        for line_no, line in enumerate(path.read_text(encoding="utf-8").splitlines(), start=1):
            m = re.search(pattern, line)
            if not m:
                continue
            found = m.group(group)
            status = "ok" if found == expected else "stale"
            findings.append(Finding(fact, rel, line_no, found, expected, source, status))

    # 1. Cargo.toml workspace dependencies
    cargo_path = root / "Cargo.toml"
    for line_no, line in enumerate(cargo_path.read_text(encoding="utf-8").splitlines(), start=1):
        m = re.match(r'^(weavon[-\w]*)\s*=\s*\{[^}]*version\s*=\s*"=?([^"]+)"', line)
        if m:
            found = m.group(2)
            findings.append(
                Finding("weavon_version", "Cargo.toml", line_no, found, ver, "Cargo.toml", "ok" if found == ver else "stale")
            )

    # 2. All crate Cargo.toml manifests must inherit or match workspace version and rust-version
    for member in repo["workspaceMembers"]:
        rel = f"crates/{member}/Cargo.toml"
        p = root / rel
        if not p.is_file():
            continue
        for line_no, line in enumerate(p.read_text(encoding="utf-8").splitlines(), start=1):
            m = re.match(r'^(version|rust-version)\s*=\s*"([^"]+)"', line)
            if m:
                key, found = m.group(1), m.group(2)
                expected = ver if key == "version" else msrv
                fact = "weavon_version" if key == "version" else "msrv"
                findings.append(Finding(fact, rel, line_no, found, expected, "Cargo.toml", "ok" if found == expected else "stale"))

    # 3. Binding & plugin manifests
    check_regex("bindings/python/pyproject.toml", r'^version\s*=\s*"([^"]+)"', ver, "weavon_version", "Cargo.toml")
    check_regex("bindings/python/native/Cargo.toml", r'^version\s*=\s*"([^"]+)"', ver, "weavon_version", "Cargo.toml")
    check_regex("bindings/python/native/Cargo.toml", r'^rust-version\s*=\s*"([^"]+)"', msrv, "msrv", "Cargo.toml")
    check_regex("bindings/node/package.json", r'^\s*"version"\s*:\s*"([^"]+)"', ver, "weavon_version", "Cargo.toml")
    check_regex("bindings/node/native/Cargo.toml", r'^version\s*=\s*"([^"]+)"', ver, "weavon_version", "Cargo.toml")
    check_regex("bindings/node/native/Cargo.toml", r'^rust-version\s*=\s*"([^"]+)"', msrv, "msrv", "Cargo.toml")
    check_regex("plugins/vscode/package.json", r'^\s*"version"\s*:\s*"([^"]+)"', ver, "weavon_version", "Cargo.toml")

    # 4. CITATION.cff, Dockerfile, action.yml
    check_regex("CITATION.cff", r"^version:\s*(\S+)\s*$", ver, "weavon_version", "Cargo.toml")
    check_regex("CITATION.cff", r'^date-released:\s*"?(\d{4}-\d{2}-\d{2})"?\s*$', rel_date, "release_date", "CHANGELOG.md")
    check_regex("Dockerfile", r"^ARG WEAVON_VERSION=(\S+)\s*$", tag, "weavon_version", "Cargo.toml")
    check_regex("Dockerfile", r"^ARG RUST_VERSION=(\S+)\s*$", toolchain, "rust_toolchain", "rust-toolchain.toml")
    check_regex("action.yml", r"^\s*default:\s*(v\d+\.\d+\.\d+)\s*$", tag, "weavon_version", "Cargo.toml")

    # 5. Packaging manifests
    check_regex("packaging/homebrew/weavon.rb", r'^\s*version\s+"([^"]+)"', ver, "weavon_version", "Cargo.toml")
    check_regex("packaging/homebrew-core/weavon.rb", r'/tags/(v\d+\.\d+\.\d+)\.tar\.gz"', tag, "install_urls", "Cargo.toml")
    check_regex("packaging/scoop/weavon.json", r'^\s*"version"\s*:\s*"([^"]+)"', ver, "weavon_version", "Cargo.toml")
    check_regex("packaging/scoop/weavon.json", r'"extract_dir"\s*:\s*"weavon-(v\d+\.\d+\.\d+)-', tag, "install_urls", "Cargo.toml")
    check_regex("packaging/winget/Weavon.Weavon.yaml", r"^PackageVersion:\s*(\S+)\s*$", ver, "weavon_version", "Cargo.toml")
    check_regex("packaging/winget/Weavon.Weavon.installer.yaml", r"^PackageVersion:\s*(\S+)\s*$", ver, "weavon_version", "Cargo.toml")
    check_regex("packaging/winget/Weavon.Weavon.installer.yaml", r"^ReleaseDate:\s*(\d{4}-\d{2}-\d{2})\s*$", rel_date, "release_date", "CHANGELOG.md")
    check_regex("packaging/winget/Weavon.Weavon.installer.yaml", r"RelativeFilePath:\s*weavon-(v\d+\.\d+\.\d+)-", tag, "install_urls", "Cargo.toml")
    check_regex("packaging/winget/Weavon.Weavon.locale.en-US.yaml", r"^PackageVersion:\s*(\S+)\s*$", ver, "weavon_version", "Cargo.toml")

    # 6. CI MSRV job
    check_regex(".github/workflows/ci.yml", r"rustup toolchain install (\d+\.\d+)", msrv, "msrv", "Cargo.toml")
    check_regex(".github/workflows/ci.yml", r"cargo \+(\d+\.\d+) check", msrv, "msrv", "Cargo.toml")

    # 7. docs/ARCHITECTURE.md crate table matches Cargo.toml workspace members
    arch_path = root / "docs/ARCHITECTURE.md"
    if arch_path.is_file():
        arch_text = arch_path.read_text(encoding="utf-8")
        listed = re.findall(r"^\|\s*\[`(weavon[^`]*)`\]", arch_text, re.M)
        expected_set = set(repo["workspaceMembers"])
        actual_set = set(listed)
        heading_line = 1
        for ln, l in enumerate(arch_text.splitlines(), 1):
            if l.startswith("## Workspace crates"):
                heading_line = ln
                break
        if actual_set != expected_set or len(listed) != len(expected_set):
            missing = sorted(expected_set - actual_set)
            extra = sorted(actual_set - expected_set)
            findings.append(
                Finding(
                    "crates",
                    "docs/ARCHITECTURE.md",
                    heading_line,
                    f"{len(listed)} rows (missing={missing}, extra={extra})",
                    f"{len(expected_set)} workspace crates",
                    "Cargo.toml",
                    "stale",
                )
            )
        else:
            findings.append(
                Finding("crates", "docs/ARCHITECTURE.md", heading_line, f"{len(listed)} crate rows", f"{len(expected_set)} crate rows", "Cargo.toml", "ok")
            )

    # 8. docs/BENCHMARKS.md current release section matches site_data.WALL_ROWS & RELEASE_BINARY_SIZES
    bench_path = root / "docs/BENCHMARKS.md"
    if bench_path.is_file():
        bench_lines = bench_path.read_text(encoding="utf-8").splitlines()
        in_current = False
        slug_to_wall = {
            slug: (w_ms, p_ms, w_rss, p_rss)
            for slug, (_, w_ms, p_ms, w_rss, p_rss) in zip(repo["wallSlugs"], repo["wallRows"])
        }
        # Map docs/BENCHMARKS.md slug aliases (-nohl vs -plain)
        alias_to_slug = {
            "json-html-nohl": "json-html-plain",
            "json-latex-nohl": "json-latex-plain",
            "md-html-nohl": "md-html-plain",
        }
        rel_by_target = {target: (b_bytes, a_bytes) for _, target, _, b_bytes, _, a_bytes in repo["releaseBinarySizes"]}
        for line_no, line in enumerate(bench_lines, start=1):
            if line.startswith(f"## Weavon {tag}"):
                in_current = True
                continue
            if in_current and re.match(r"^## ", line):
                in_current = False
            if not in_current:
                continue
            # Wall time rows: | `cm-json` | 1 MB | 16.25 / 23.6 | 28.51 / 27.1 | 1,005.89 / 238.0 | 61.9x |
            wm = re.match(
                r"^\|\s*`([^`]+)`\s*\|\s*[^|]+\|\s*([\d,.]+)\s*/\s*([\d.]+)\s*\|\s*[^|]+\|\s*([\d,.]+)\s*/\s*([\d.]+)\s*\|\s*([\d.]+)x\s*\|",
                line,
            )
            if wm:
                raw_slug = wm.group(1)
                slug = alias_to_slug.get(raw_slug, raw_slug)
                if slug in slug_to_wall:
                    w_ms, p_ms, w_rss, p_rss = slug_to_wall[slug]
                    got = f"{wm.group(2)} / {wm.group(3)} vs {wm.group(4)} / {wm.group(5)} ({wm.group(6)}x)"
                    exp = f"{w_ms:.2f} / {w_rss:.1f} vs {p_ms:,.2f} / {p_rss:.1f} ({p_ms / w_ms:.1f}x)"
                    ok = (
                        wm.group(2).replace(",", "") == f"{w_ms:.2f}"
                        and wm.group(3) == f"{w_rss:.1f}"
                        and wm.group(4).replace(",", "") == f"{p_ms:.2f}"
                        and wm.group(5) == f"{p_rss:.1f}"
                        and wm.group(6) == f"{p_ms / w_ms:.1f}"
                    )
                    findings.append(
                        Finding("wall_workloads", "docs/BENCHMARKS.md", line_no, got, exp, D.RESULT_FILES["wall"], "ok" if ok else "stale")
                    )
            # Release binary rows: | macOS ARM64 | `aarch64-apple-darwin` | `weavon` | 8,979,200 B ... | `.tar.gz` | 6,019,291 B ... |
            rm = re.match(
                r"^\|\s*[^|]+\|\s*`([^`]+)`\s*\|\s*`[^`]+`\s*\|\s*([\d,]+)\s*B\b[^|]*\|\s*`[^`]+`\s*\|\s*([\d,]+)\s*B\b",
                line,
            )
            if rm and rm.group(1) in rel_by_target:
                exp_b, exp_a = rel_by_target[rm.group(1)]
                got_b, got_a = int(rm.group(2).replace(",", "")), int(rm.group(3).replace(",", ""))
                ok = (got_b, got_a) == (exp_b, exp_a)
                findings.append(
                    Finding(
                        "binary_size",
                        "docs/BENCHMARKS.md",
                        line_no,
                        f"{got_b:,} B / {got_a:,} B",
                        f"{exp_b:,} B / {exp_a:,} B",
                        D.RESULT_FILES["release_assets"],
                        "ok" if ok else "stale",
                    )
                )

    # 9. Generated site JSON data files and feed.xml match authoritative sources
    facts_json_path = root / "site/data/facts.json"
    if facts_json_path.is_file():
        facts_doc = json.loads(facts_json_path.read_text(encoding="utf-8"))
        for key, expected, fact, source in (
            ("version", ver, "weavon_version", "Cargo.toml"),
            ("compatibleWith", f"Pandoc {repo['pandocVersion']}", "pandoc_version", "spec/inventory/oracle.json"),
            ("updated", rel_date, "release_date", "CHANGELOG.md"),
        ):
            got = str(facts_doc.get(key, ""))
            findings.append(Finding(fact, "site/data/facts.json", 1, got, expected, source, "ok" if got == expected else "stale"))

    feed_xml_path = root / "site/feed.xml"
    if feed_xml_path.is_file():
        feed_lines = feed_xml_path.read_text(encoding="utf-8").splitlines()
        cur_entry_ver: str | None = None
        seen_entries = 0
        for ln, fline in enumerate(feed_lines, 1):
            if "<entry>" in fline:
                seen_entries += 1
                cur_entry_ver = None
            id_m = re.search(r"#release-(\d+\.\d+\.\d+)</id>", fline)
            if id_m:
                cur_entry_ver = id_m.group(1)
            dm = re.search(r"<updated>(\d{4}-\d{2}-\d{2})T", fline)
            if dm:
                got = dm.group(1)
                if seen_entries == 0:
                    findings.append(Finding("release_date", "site/feed.xml", ln, got, rel_date, "CHANGELOG.md", "ok" if got == rel_date else "stale"))
                elif cur_entry_ver and cur_entry_ver in repo["releaseDates"]:
                    exp_d = repo["releaseDates"][cur_entry_ver]
                    findings.append(Finding("release_date", "site/feed.xml", ln, got, exp_d, "CHANGELOG.md", "ok" if got == exp_d else "stale"))

    latest_json_path = root / "site/data/latest.json"
    if latest_json_path.is_file():
        latest_doc = json.loads(latest_json_path.read_text(encoding="utf-8"))
        summary = latest_doc.get("summary", {})
        for got, expected, fact, source in (
            (str(latest_doc.get("weavonVersion", "")), ver, "weavon_version", "Cargo.toml"),
            (str(latest_doc.get("pandocVersion", "")), repo["pandocVersion"], "pandoc_version", "spec/inventory/oracle.json"),
            (f"{summary.get('lua', {}).get('equal')} of {summary.get('lua', {}).get('total')}", f"{repo['lua']['equal']} of {repo['lua']['total']}", "lua_names", "crates/weavon-lua/MODULES.md"),
            (f"{summary.get('server', {}).get('matrixEqual')} of {summary.get('server', {}).get('matrixTotal')}", f"{repo['server']['matrixEqual']} of {repo['server']['matrixTotal']}", "server_matrix", "docs/SERVER.md"),
            (str(summary.get("highlightLanguages", "")), str(repo["highlightLanguages"]), "highlight_languages", "spec/inventory/highlight-languages.json"),
        ):
            findings.append(Finding(fact, "site/data/latest.json", 1, got, expected, source, "ok" if got == expected else "stale"))

    return findings


def _scan_text_patterns(root: Path, repo: dict) -> list[Finding]:
    """Pattern scans across every tracked text file to catch unregistered and variant claims."""
    findings: list[Finding] = []
    ver = repo["weavonVersion"]
    tag = f"v{ver}"
    rel_date = repo["releaseDate"]
    pandoc_ver = repo["pandocVersion"]
    msrv = repo["msrv"]
    toolchain = repo["rustToolchain"]
    crates_total = repo["crates"]
    crates_pub = repo["cratesPublished"]
    crates_forbid = repo["cratesForbidUnsafe"]
    targets = repo["releaseTargetCount"]
    conf = repo["conformance"]
    units_pass, units_total, units_delib = conf["passing"], conf["total"], conf["deliberate"]
    units_pct = f"{100 * units_pass / units_total:.2f}%"
    byte_ident = conf["byteIdentical"]
    in_pass, in_total, native_in = repo["inputFormats"]["passing"], repo["inputFormats"]["total"], repo["inputFormats"]["nativeTotal"]
    out_pass, out_total, native_out = repo["outputFormats"]["passing"], repo["outputFormats"]["total"], repo["outputFormats"]["nativeTotal"]
    formats_total = in_total + out_total
    ext_pass, ext_total = repo["extensions"]["passing"], repo["extensions"]["total"]
    opt_pass, opt_total = repo["options"]["passing"], repo["options"]["total"]
    hl_langs = repo["highlightLanguages"]
    translated_tags = repo["translatedLanguageTags"]
    lua_eq, lua_tot = repo["lua"]["equal"], repo["lua"]["total"]
    corpus_pass, corpus_tot, corpus_docs = repo["corpus"]["passing"], repo["corpus"]["total"], repo["corpus"]["documents"]
    suite_pass, suite_tot = repo["pandocTestSuite"]["passing"], repo["pandocTestSuite"]["total"]
    srv = repo["server"]
    srv_eq, srv_tot = srv["matrixEqual"], srv["matrixTotal"]
    srv_grp_eq, srv_grp_tot = srv["parityGroupsEqual"], srv["parityGroups"]
    srv_cnt_eq, srv_cnt_tot = srv["contractCasesEqual"], srv["contractCases"]

    wall_rows = repo["wallRows"]
    cold_start = repo["coldStart"]
    binary_bytes = repo["binaryBytes"]
    rel_bin_sizes = repo["releaseBinarySizes"]

    speeds = [p / w for _, w, p, _, _ in wall_rows]
    rss_ratios = [p_r / w_r for _, _, _, w_r, p_r in wall_rows]
    speed_min, speed_max = f"{min(speeds):.1f}", f"{max(speeds):.1f}"
    rss_min, rss_max = f"{min(rss_ratios):.1f}", f"{max(rss_ratios):.1f}"
    wall_by_name = {name: (w, p, wr, pr) for name, w, p, wr, pr in wall_rows}
    docx_w, docx_p, docx_wr, docx_pr = wall_by_name["DOCX (106 KB) to JSON"]
    latex_w = wall_by_name["LaTeX to JSON"][0]
    weavon_bytes = repo["headlineBinaryBytes"]
    bench_bytes = repo["benchmarkedBinaryBytes"]
    weavon_mb = f"{weavon_bytes / 1e6:.2f}"
    weavon_mib = f"{weavon_bytes / 2**20:.2f}"
    bench_mb = f"{bench_bytes / 1e6:.2f}"
    pandoc_bytes = binary_bytes["pandoc"]
    pandoc_mb = f"{pandoc_bytes / 1e6:.2f}"
    size_ratio = f"{pandoc_bytes / weavon_bytes:.1f}"
    cold_w_ms = f"{cold_start['weavonMs']:.2f}"
    cold_p_ms = f"{cold_start['pandocMs']:.2f}"
    rel_bins_mb = [row[3] / 1e6 for row in rel_bin_sizes]
    rel_arch_mb = [row[5] / 1e6 for row in rel_bin_sizes]
    rel_bin_range = f"{min(rel_bins_mb):.2f} MB to {max(rel_bins_mb):.2f} MB"
    rel_arch_range = f"{min(rel_arch_mb):.2f} MB to {max(rel_arch_mb):.2f} MB"

    weavon_mb_1 = f"{weavon_bytes / 1e6:.1f}"
    bench_mib = f"{bench_bytes / 2**20:.2f}"
    other_target_bytes = {row[3] for row in rel_bin_sizes if row[1] != repo["headlineTarget"]}
    other_target_mbs = {f"{b / 1e6:.2f}" for b in other_target_bytes} | {f"{row[5] / 1e6:.2f}" for row in rel_bin_sizes}
    v02_bytes = binary_bytes["weavon-0.2.0"]
    headline_delta_b = v02_bytes - weavon_bytes
    bench_delta_b = v02_bytes - bench_bytes
    headline_delta_kb_1 = f"{headline_delta_b / 1000:.1f}"
    headline_delta_kb_0 = f"{headline_delta_b / 1000:.0f}"
    bench_delta_kb_1 = f"{bench_delta_b / 1000:.1f}"
    bench_delta_kb_0 = f"{bench_delta_b / 1000:.0f}"

    slug_to_wall = {
        slug: (w_ms, p_ms, w_rss, p_rss)
        for slug, (_, w_ms, p_ms, w_rss, p_rss) in zip(repo["wallSlugs"], wall_rows)
    }
    alias_to_slug = {
        "json-html-nohl": "json-html-plain",
        "json-latex-nohl": "json-latex-plain",
        "md-html-nohl": "md-html-plain",
    }
    v02_speedups = [D.V020_WALL_BY_SLUG[slug][0] / w_ms for slug, (_, w_ms, _, _, _) in zip(repo["wallSlugs"], wall_rows)]
    v02_speed_min = f"{min(v02_speedups):.2f}"
    v02_speed_max = f"{max(v02_speedups):.2f}"
    md_v03_ms = f"{slug_to_wall['md-html'][0]:.2f}"
    md_v02_ms = f"{D.V020_WALL_BY_SLUG['md-html'][0]:.2f}"
    docx_v02_ms = f"{D.V020_WALL_BY_SLUG['docx-json'][0]:.2f}"
    valid_wall_rss = {f"{w_rss:.1f}" for _, _, _, w_rss, _ in wall_rows} | {f"{p_rss:.1f}" for _, _, _, _, p_rss in wall_rows}
    valid_wasm_mb = {f"{raw / 1e6:.2f}" for _, raw, _ in repo["wasmBundles"]} | {f"{gz / 1e6:.2f}" for _, _, gz in repo["wasmBundles"]}
    valid_wasm_mib = {f"{raw / 2**20:.2f}" for _, raw, _ in repo["wasmBundles"]} | {f"{gz / 2**20:.2f}" for _, _, gz in repo["wasmBundles"]}
    valid_wasm_bytes = {raw for _, raw, _ in repo["wasmBundles"]} | {gz for _, _, gz in repo["wasmBundles"]}
    ws = repo["wasmSpeed"]
    valid_wasm_ms = {
        f"{ws['markdownToHtmlMinMs']:.2f}",
        f"{ws['markdownToHtmlMedianMs']:.2f}",
        f"{ws['commonmarkToHtmlMinMs']:.2f}",
        f"{ws['commonmarkToHtmlMedianMs']:.2f}",
        f"{ws['instantiateMs']:.1f}",
        f"{ws['instantiateMs']:.2f}",
    }

    def record(fact: str, rel: str, line_no: int, line: str, found: str, expected: str, source: str, ok: bool, extra_marker: str = "") -> None:
        if ok:
            findings.append(Finding(fact, rel, line_no, found, expected, source, "ok"))
            return
        reason = _is_permitted_history(fact, rel, line, extra_marker)
        if reason is not None:
            findings.append(Finding(fact, rel, line_no, found, expected, source, "history", reason))
        else:
            findings.append(Finding(fact, rel, line_no, found, expected, source, "stale"))

    # Compiled patterns (applied after normalize_line)
    g5 = r"(?:6\d[, .]\d{3}|6\d{4})"
    g7 = r"(?:\d{1,3}(?:[, .]\d{3}){2}|\d{7,8})"
    rx_weavon_ver = re.compile(
        r"(?:\bWeavon\s+v?|(?<![-\w])Version\s+`?v?|for example\s+(?:--version\s+|-Version\s+)?v?|such as\s+v?|must look like\s+v?|\brev:\s*v?)(0\.\d+\.\d+)\b",
    )
    rx_install_pin = re.compile(
        r"(?:weavon/weavon@v|releases/(?:download|tag)/v|img\.shields\.io/badge/release-v|weavon-v)(\d+\.\d+\.\d+)(?:[-/\s\"'`)]|$)"
        r"|weavon-(\d+\.\d+\.\d+)\.vsix\b"
    )
    rx_rel_date = re.compile(
        r"(?:(?:Weavon|Version)\s+`?v?(0\.\d+\.\d+)`?\s*\(released\s+(\d{4}-\d{2}-\d{2})\)"
        r"|(?:release\s+date|released\s+on)\s*[:=]?\s*(\d{4}-\d{2}-\d{2}))",
        re.IGNORECASE,
    )
    rx_pandoc_ver = re.compile(r"\bPandoc\s+(3\.\d+)\b")
    rx_msrv = re.compile(
        r"(?:\bRust\s+(1\.\d+)(?:\s+or\s+later|\s+MSRV|\s+support)|minimum supported Rust version is\s+(1\.\d+))"
    )
    rx_toolchain = re.compile(r"pins\s+Rust\s+(1\.\d+\.\d+)")
    rx_crates_pair = re.compile(
        rf"({NUM_TOKEN})\s+of\s+({NUM_TOKEN})\s+(?:workspace\s+|Rust\s+)?crates\b",
        re.IGNORECASE,
    )
    rx_crates_single = re.compile(
        rf"(?:\b({NUM_TOKEN})\s+(?:(?:workspace|Rust|published)\s+)?crates\b"
        rf"|\bWorkspace crates\s*\((\d+)\))",
        re.IGNORECASE,
    )
    rx_crates_pub = re.compile(
        rf"({NUM_TOKEN})\s+crates\s+are\s+published\s+on\s+crates\.io",
        re.IGNORECASE,
    )
    rx_targets = re.compile(
        rf"(?:all\s+)?({NUM_TOKEN})\s+(?:supported\s+)?(?:release\s+)?targets\b",
        re.IGNORECASE,
    )
    rx_units_pair = re.compile(
        rf"\b({g5})\s+of\s+({g5})\s+(?:conformance|baseline|test|non-skipped\s+baseline)?\s*units\b",
        re.IGNORECASE,
    )
    rx_units_standalone = re.compile(
        rf"\b({g5})\s+(?:conformance|baseline|test|passing)?\s*units\b"
        rf"|\b({g5})-unit\b",
        re.IGNORECASE,
    )
    rx_units_unformatted = re.compile(r"\b(6\d[ .]\d{3}|6\d{4})\b")
    rx_byte_ident = re.compile(rf"\b({g5})\s+(?:of them are\s+|units are\s+)?byte-identical\b")
    rx_parity_pct = re.compile(r"(?:parity[^0-9\n]{0,15}|units\s+(?:pass|equal)\s*\()(\d{2}\.\d{2}%)")
    rx_formats_in_out = re.compile(
        r"\b(\d+)\s+of\s+(\d+)\s+(input|output)\s+formats\b",
        re.IGNORECASE,
    )
    rx_formats_table = re.compile(
        r"(?:^|\|)\s*(Input|Output)\s+formats\s*\|\s*(\d+)(?:\s*(?:\||$))",
        re.IGNORECASE,
    )
    rx_native_formats = re.compile(
        r"reads\s+(\d+)\s+(?:input\s+)?formats\s+and\s+writes\s+(\d+)"
        r"|\b(\d+)\s+input\s+(?:formats\s+)?and\s+(\d+)\s+output\s+formats\s+in\s+native\s+mode"
        r"|\b(\d+)\s+native\s+readers\s*(?:·|,|\s+and)\s*(\d+)\s+native\s+writers",
        re.IGNORECASE,
    )
    rx_in_out_chip = re.compile(r"\b(\d+)\s+in\s*[·|,/]\s*(\d+)\s+out\b", re.IGNORECASE)
    rx_formats_any = re.compile(
        r"\b(\d+)\s+(?:(?:native|compat|input|output|document|supported|Pandoc)\s+)*formats\b",
        re.IGNORECASE,
    )
    rx_ext = re.compile(r"\b(\d+)\s+of\s+(\d+)\s+extensions\b", re.IGNORECASE)
    rx_opt = re.compile(r"\b(\d+)\s+of\s+(\d+)\s+options\b", re.IGNORECASE)
    rx_hl = re.compile(
        r"\b(\d{3})\s+(?:(?:built-in|Pandoc\s+3\.\d+|syntax|highlight(?:ing)?|supported|programming)\s+)*languages?\b(?!\s+tags?)",
        re.IGNORECASE,
    )
    rx_tags = re.compile(r"(?<!BCP\s)\b(\d+)\s+language\s+tags\b", re.IGNORECASE)
    rx_lua = re.compile(
        r"\b(\d+)\s+of\s+(\d+)\s+(?:Pandoc\s+)?Lua(?:\s+5\.4)?\s+API(?:\s+names|s)?\b"
        r"|\ball\s+(\d+)\s+Pandoc\s+Lua(?:\s+5\.4)?\s+API"
        r"|\b(\d+)\s+of\s+(46\d)\b",
        re.IGNORECASE,
    )
    rx_corpus = re.compile(r"\b(\d+)\s+of\s+(\d+)\s+real-document\s+conversions\b", re.IGNORECASE)
    rx_corpus_docs = re.compile(r"\b(\d+)\s+open-licen[cs]e\s+documents\b", re.IGNORECASE)
    rx_suite = re.compile(
        r"\b(\d[, .]?\d{3})\s+of\s+(\d[, .]?\d{3})\s+(?:tests\s+of\s+the\s+Pandoc|Pandoc\s+3\.\d+\s+test)",
        re.IGNORECASE,
    )
    rx_server_units = re.compile(rf"\b({g5})\s+of\s+({g5})\s+(?:equal\s+|server\s+matrix\s+|units\s+match)", re.IGNORECASE)
    rx_server_groups = re.compile(r"\b(\d+)\s+of\s+(\d+)\s+(?:server\s+|HTTP and CGI\s+)?parity\s+groups\b", re.IGNORECASE)
    rx_server_contracts = re.compile(r"\b(\d+)\s+of\s+(\d+)\s+(?:server\s+)?contract\s+cases\b", re.IGNORECASE)
    rx_speed_span = re.compile(
        r"\b(\d+(?:\.\d+)?)(?:x)?\s+to\s+(\d+(?:\.\d+)?)(?:x|\s+times)\s+(?:as\s+)?fast(?:er)?\b",
        re.IGNORECASE,
    )
    rx_speed_single = re.compile(
        r"\b(\d+\.\d+)(?:x|\s+times)\s+(?:as\s+)?fast(?:er)?\b",
        re.IGNORECASE,
    )
    valid_workload_speedups = {f"{p / w:.1f}" for _, w, p, _, _ in wall_rows}
    rx_rss_span = re.compile(
        r"\b(\d+(?:\.\d+)?)(?:x)?\s+to\s+(\d+(?:\.\d+)?)(?:x|\s+times)\s+lower\s+peak\s+RSS\b",
        re.IGNORECASE,
    )
    rx_docx_speed = re.compile(
        r"(?:Convert Word files in\s+|reads a 106 KB Word DOCX file(?:\s+into the Pandoc document tree)?\s+in\s+|DOCX file to Pandoc JSON in\s+)(\d+(?:\.\d+)?)\s*ms\b",
        re.IGNORECASE,
    )
    rx_latex_speed = re.compile(
        r"(?:parses 1 MB of LaTeX to Pandoc JSON in\s+|LaTeX reader\s*\|\s*Included \()(\d+(?:\.\d+)?)\s*ms\b",
        re.IGNORECASE,
    )
    rx_cold_start = re.compile(
        r"(?:cold\s+start\s+\(`?--version`?\)[^0-9\n]{0,40}(?:takes?\s+|Weavon[^0-9\n]{0,20}takes?\s+)|`weavon` binary starts in\s+)(\d+\.\d+)\s*ms",
        re.IGNORECASE,
    )
    rx_binary_mb = re.compile(
        r"(?:(?:about|roughly|nearly|~)\s+(\d+\.\d{1,2})\s*MB\b"
        r"|(?:in one\s+|in\s+|builds to a\s+|stripped\s+(?:macOS\s+ARM64\s+)?(?:`?dist`?\s+)?binary(?:\s+of\s+Weavon\s+\S+)?\s+is\s+(?:[\d,]+\s+bytes\s+\()?)"
        r"(\d+\.\d{1,2})\s*MB\b(?:\s+of\s+Rust|\s+Rust\s+binary|\s+stripped|\s+single|,)"
        r"|\b(\d+\.\d{1,2})\s*MB\s+(?:(?:Rust|stripped|single|shipped|prebuilt|macOS\s+ARM64)\s+)*binary\b)",
        re.IGNORECASE,
    )
    rx_binary_mib = re.compile(r"\b(\d+\.\d{2})\s*MiB\b")
    rx_binary_bytes = re.compile(rf"\b({g7})\s*(?:bytes?\b|B\b)")
    rx_size_ratio = re.compile(
        r"\b(\d+\.\d+)(?:x|\s+times)\s+smaller\s+than\s+Pandoc\b",
        re.IGNORECASE,
    )
    rx_archive_range = re.compile(
        r"(\d+\.\d{2}\s*MB\s+to\s+\d+\.\d{2}\s*MB)\s+compressed",
        re.IGNORECASE,
    )
    rx_archive_from = re.compile(
        r"compressed downloads from\s+(\d+\.\d{2}\s*MB\s+to\s+\d+\.\d{2}\s*MB)",
        re.IGNORECASE,
    )
    rx_release_bin_range = re.compile(
        r"binaries\s+\((\d+\.\d{2}\s*MB\s+to\s+\d+\.\d{2}\s*MB)\)",
        re.IGNORECASE,
    )
    rx_wall_table_row = re.compile(
        r"^\|\s*`([^`]+)`\s*\|\s*[^|]+\|\s*([\d,.]+)\s*/\s*([\d.]+)\s*\|\s*([\d,.]+)\s*/\s*([\d.]+)\s*\|\s*([\d,.]+)\s*/\s*([\d.]+)\s*\|\s*([\d.]+)x\s*\|"
    )
    rx_v02_speed = re.compile(
        r"(?:(\d+\.\d+)x\s+to\s+|up\s+to\s+)(\d+\.\d+)x\s+faster\s+than\s+v0\.2(?:\.0)?\b",
        re.IGNORECASE,
    )
    rx_md_drop = re.compile(
        r"Markdown\s+to\s+HTML\s+(?:drops?\s+from|from)\s+(\d+\.\d{2})\s*ms\s+to\s+(\d+\.\d{2})\s*ms",
        re.IGNORECASE,
    )
    rx_docx_drop = re.compile(
        r"DOCX\s+to\s+JSON\s+(?:drops?\s+from|from)\s+(\d+\.\d{2})\s*ms\s+to\s+(\d+\.\d{2})\s*ms",
        re.IGNORECASE,
    )
    rx_workload_rss = re.compile(
        r"(?:json-latex(?:-nohl|-plain)?|md-html(?:-nohl|-plain)?|cm-json|html-json|json-json|json-html(?:-nohl|-plain)?|latex-json|docx-json|JSON\s+to\s+LaTeX|Markdown\s+to\s+HTML|CommonMark\s+to\s+JSON|LaTeX\s+to\s+JSON|DOCX\s+to\s+JSON)"
        r"[^.\n]{0,40}?(\d+\.\d+)\s*MiB(?:\s+(?:peak\s+)?RSS)?",
        re.IGNORECASE,
    )
    rx_binary_delta_kb = re.compile(
        r"(?:(\d+(?:\.\d+)?)\s*KB\s+smaller|shrink(?:s|ing)\s+[^.\n]{0,50}?\bby\s+(\d+(?:\.\d+)?)\s*KB)",
        re.IGNORECASE,
    )
    rx_binary_delta_bytes = re.compile(
        r"\b(\d{1,3},\d{3})\s+bytes\s*(?:\(\d+\.\d+%\)\s*)?smaller\s+than\s+(?:the\s+[\d,]+\s+byte\s+)?v0\.2",
        re.IGNORECASE,
    )
    rx_wasm_mb_mib = re.compile(r"\b(\d+\.\d{2})\s*(MB|MiB)\b")
    rx_wasm_bytes = re.compile(r"\b(\d,\d{3},\d{3})\s*(?:bytes?\b|B\b)")
    rx_wasm_ms = re.compile(r"(?:in\s+|median\s+|min\s+|instantiate[^0-9\n]{0,20}|\()(\d+\.\d{1,2})\s*ms\b", re.IGNORECASE)
    rx_release_bin_range_to = re.compile(
        r"release binaries across all (?:seven|7) targets range from\s+(\d+\.\d{2}\s*MB\s+to\s+\d+\.\d{2}\s*MB)",
        re.IGNORECASE,
    )

    valid_format_counts = {
        in_pass, in_total, native_in, out_pass, out_total, native_out,
        formats_total, native_in + native_out,
    }
    valid_input_counts = {in_pass, in_total, native_in}
    valid_output_counts = {out_pass, out_total, native_out}

    for rel in list_tracked_files(root):
        text = (root / rel).read_text(encoding="utf-8", errors="ignore")
        lines = text.splitlines()
        suffix = Path(rel).suffix.lower()
        is_rs = suffix == ".rs"
        is_markup = suffix in _MARKUP_SUFFIXES
        is_json = suffix == ".json"
        in_old_changelog = False
        in_hist_benchmarks = False
        in_old_feed_entry = False
        in_issues_history = False
        in_adr_history = False
        in_history_block = False
        feed_entries_seen = 0
        for line_no, raw_line in enumerate(lines, start=1):
            if is_rs:
                stripped_rs = raw_line.lstrip()
                if not (stripped_rs.startswith("//!") or stripped_rs.startswith("///")):
                    continue
                segments, in_history_block = _split_history_segments(stripped_rs[3:], in_history_block)
            else:
                if rel == "CHANGELOG.md":
                    hm = re.match(r"^## \[([^\]]+)\]", raw_line)
                    if hm:
                        in_old_changelog = hm.group(1) not in ("Unreleased", ver)
                elif rel == "docs/BENCHMARKS.md":
                    if re.match(r"^## (?:Weavon v0\.[12]\.0|Size and speed of v0\.1\.0|First 0\.1\.0 measurement)", raw_line):
                        in_hist_benchmarks = True
                    elif re.match(r"^## ", raw_line):
                        in_hist_benchmarks = False
                elif rel == "docs/ISSUES.md":
                    if re.match(r"^## (?:Changes in v0\.2\.0|Closed rows)\s*$", raw_line):
                        in_issues_history = True
                    elif re.match(r"^## ", raw_line):
                        in_issues_history = False
                elif rel == "docs/ADR.md":
                    adr_m = re.match(r"^## ADR (\d+):", raw_line)
                    if adr_m:
                        in_adr_history = int(adr_m.group(1)) <= 36
                    elif re.match(r"^## ", raw_line):
                        in_adr_history = False
                elif rel == "site/feed.xml":
                    if "<entry>" in raw_line:
                        feed_entries_seen += 1
                        in_old_feed_entry = feed_entries_seen > 1
                segments, in_history_block = _split_history_segments(raw_line, in_history_block)

            for seg_raw, seg_in_block in segments:
                line = normalize_line(seg_raw, is_markup and not is_rs)

                extra_marker = ""
                if seg_in_block:
                    extra_marker = "__HISTORY_BLOCK__"
                elif in_old_changelog:
                    extra_marker = "__CHANGELOG_OLD_SECTION__"
                elif in_hist_benchmarks:
                    extra_marker = "__BENCHMARKS_HISTORICAL__"
                elif in_issues_history:
                    extra_marker = "__ISSUES_HISTORY_SECTION__"
                elif in_adr_history:
                    extra_marker = "__ADR_HISTORY_SECTION__"
                elif in_old_feed_entry:
                    extra_marker = "__FEED_OLD_ENTRY__"

                # Record helper bound to this segment's raw text so block markers apply per span, never per whole line.
                seg_raw_line = seg_raw
                lower = line.lower()

                # 1. Weavon version
                if "0." in line:
                    for m in rx_weavon_ver.finditer(line):
                        found = m.group(1)
                        record("weavon_version", rel, line_no, seg_raw_line, found, ver, "Cargo.toml", found == ver, extra_marker)

                # 2. Install URLs / action / badge / VSIX pins
                if "weavon" in lower or "releases/" in lower or "badge/release" in lower:
                    for m in rx_install_pin.finditer(line):
                        found = m.group(1) or m.group(2)
                        record("install_urls", rel, line_no, line, found, ver, "Cargo.toml", found == ver, extra_marker)

                # 3. Release dates in prose (current and historical versions from CHANGELOG.md)
                if "release" in lower:
                    for m in rx_rel_date.finditer(line):
                        if m.group(1) and m.group(2):
                            ver_ref, found = m.group(1), m.group(2)
                            exp_d = repo["releaseDates"].get(ver_ref, rel_date)
                            record("release_date", rel, line_no, seg_raw_line, found, exp_d, "CHANGELOG.md", found == exp_d, extra_marker)
                        elif m.group(3):
                            found = m.group(3)
                            record("release_date", rel, line_no, seg_raw_line, found, rel_date, "CHANGELOG.md", found == rel_date, extra_marker)

                # 4. Pandoc version
                if "Pandoc 3." in line:
                    if is_rs:
                        # In Rust doc comments (`//!` / `///`), flag current compatibility/target claims.
                        # `crates/weavon-cli/tests/math_parity.rs` is updated on branch `fix/pandoc-3.14-proof`.
                        if rel != "crates/weavon-cli/tests/math_parity.rs" and _RS_PANDOC_COMPAT_RE.search(line):
                            for m in rx_pandoc_ver.finditer(line):
                                found = m.group(1)
                                record("pandoc_version", rel, line_no, seg_raw_line, found, pandoc_ver, "spec/inventory/oracle.json", found == pandoc_ver, extra_marker)
                    else:
                        for m in rx_pandoc_ver.finditer(line):
                            found = m.group(1)
                            record("pandoc_version", rel, line_no, seg_raw_line, found, pandoc_ver, "spec/inventory/oracle.json", found == pandoc_ver, extra_marker)

                # 5. MSRV & Rust toolchain
                if "Rust" in line:
                    for m in rx_msrv.finditer(line):
                        found = m.group(1) or m.group(2)
                        record("msrv", rel, line_no, line, found, msrv, "Cargo.toml", found == msrv, extra_marker)
                    for m in rx_toolchain.finditer(line):
                        found = m.group(1)
                        record("rust_toolchain", rel, line_no, line, found, toolchain, "rust-toolchain.toml", found == toolchain, extra_marker)

                # 6. Crates (including English word variants and "N of M crates")
                if "crates" in lower:
                    for m in rx_crates_pair.finditer(line):
                        a, b = parse_number(m.group(1)), parse_number(m.group(2))
                        if a is None or b is None:
                            continue
                        ok = (a == crates_forbid and b == crates_total) or (a == crates_pub and b == crates_total)
                        expected = f"{crates_forbid} of {crates_total}" if a < crates_pub else f"{crates_pub} of {crates_total}"
                        record("crates", rel, line_no, line, f"{m.group(1)} of {m.group(2)}", expected, "Cargo.toml", ok, extra_marker)
                    for m in rx_crates_single.finditer(line):
                        tok = m.group(1) or m.group(2)
                        val = parse_number(tok)
                        if val is None or val <= 15:
                            continue
                        prefix = line[max(0, m.start() - 16):m.start()]
                        if re.search(r"\b(?:of|tests in)\s+$", prefix, re.I):
                            continue
                        suffix_txt = line[m.end():m.end() + 28]
                        if re.match(r"\s+are\s+published\s+on\s+crates\.io", suffix_txt, re.I):
                            continue
                        ok = val == crates_total
                        record("crates", rel, line_no, line, tok, str(crates_total), "Cargo.toml", ok, extra_marker)
                    for m in rx_crates_pub.finditer(line):
                        val = parse_number(m.group(1))
                        if val is not None:
                            record("crates", rel, line_no, line, m.group(1), str(crates_pub), "Cargo.toml", val == crates_pub, extra_marker)

                # 7. Release targets (digits and English words)
                if "target" in lower:
                    for m in rx_targets.finditer(line):
                        val = parse_number(m.group(1))
                        if val is None or val < 4:
                            continue
                        record("release_targets", rel, line_no, line, m.group(1), str(targets), ".github/workflows/release.yml", val == targets, extra_marker)

                # 8. Conformance units (normalizing comma, space, dot, and ungrouped digits)
                if "unit" in lower or "byte-identical" in lower or "parity" in lower or (not is_json and ("66 073" in line or "66.073" in line or "66073" in line)):
                    unit_pair_spans: list[tuple[int, int]] = []
                    for m in rx_units_pair.finditer(line):
                        unit_pair_spans.append(m.span())
                        a, b = parse_number(m.group(1)), parse_number(m.group(2))
                        if a == srv_eq and b == srv_tot:
                            continue
                        ok = (a == units_pass and b == units_total) and (is_json or (m.group(1) == f"{units_pass:,}" and m.group(2) == f"{units_total:,}"))
                        record("conformance_units", rel, line_no, line, f"{m.group(1)} of {m.group(2)}", f"{units_pass:,} of {units_total:,}", "spec/capabilities.json", ok, extra_marker)
                    for m in rx_units_standalone.finditer(line):
                        if any(s <= m.start() and m.end() <= e for s, e in unit_pair_spans):
                            continue
                        tok = m.group(1) or m.group(2)
                        val = parse_number(tok)
                        if val in (srv_eq, srv_tot):
                            continue
                        if m.group(2):
                            ok = val == units_total and (is_json or tok == f"{units_total:,}")
                            record("conformance_units", rel, line_no, line, tok, f"{units_total:,}", "spec/capabilities.json", ok, extra_marker)
                        else:
                            ok = val in (units_pass, units_total, byte_ident) and (is_json or tok in (f"{units_pass:,}", f"{units_total:,}", f"{byte_ident:,}"))
                            record("conformance_units", rel, line_no, seg_raw_line, tok, f"{units_pass:,}", "spec/capabilities.json", ok, extra_marker)
                    if not is_json and not is_rs:
                        for m in rx_units_unformatted.finditer(line):
                            if any(s <= m.start() and m.end() <= e for s, e in unit_pair_spans):
                                continue
                            tok = m.group(1)
                            val = parse_number(tok)
                            if val == units_pass and tok != f"{units_pass:,}":
                                record("conformance_units", rel, line_no, line, tok, f"{units_pass:,}", "spec/capabilities.json", False, extra_marker)
                    for m in rx_byte_ident.finditer(line):
                        tok = m.group(1)
                        val = parse_number(tok)
                        ok = val == byte_ident and (is_json or tok == f"{byte_ident:,}")
                        record("conformance_units", rel, line_no, line, tok, f"{byte_ident:,}", D.RESULT_FILES["conformance_summary"], ok, extra_marker)
                    for m in rx_parity_pct.finditer(line):
                        found = m.group(1)
                        if found == f"{100 * srv_eq / srv_tot:.2f}%":
                            continue
                        record("conformance_units", rel, line_no, line, found, units_pct, "spec/capabilities.json", found == units_pct, extra_marker)

                # 9. Format, extension, option counts (including HTML tags, table cells, and og-card chips)
                if "format" in lower or "reader" in lower or "extension" in lower or "option" in lower or (" in " in lower and " out" in lower):
                    in_out_spans: list[tuple[int, int]] = []
                    for m in rx_formats_in_out.finditer(line):
                        in_out_spans.append(m.span())
                        a, b, kind = int(m.group(1)), int(m.group(2)), m.group(3).lower()
                        exp_a, exp_b = (in_pass, in_total) if kind == "input" else (out_pass, out_total)
                        record("format_counts", rel, line_no, line, f"{a} of {b} {kind}", f"{exp_a} of {exp_b} {kind}", "spec/capabilities.json", (a, b) == (exp_a, exp_b), extra_marker)
                    for m in rx_formats_table.finditer(line):
                        kind, val = m.group(1).lower(), int(m.group(2))
                        if kind == "input":
                            record("format_counts", rel, line_no, line, f"{kind} formats | {val}", f"{in_total} compat / {native_in} native", "spec/capabilities.json", val in valid_input_counts, extra_marker)
                        else:
                            record("format_counts", rel, line_no, line, f"{kind} formats | {val}", f"{out_total} compat / {native_out} native", "spec/capabilities.json", val in valid_output_counts, extra_marker)
                    for m in rx_native_formats.finditer(line):
                        in_out_spans.append(m.span())
                        a = int(m.group(1) or m.group(3) or m.group(5))
                        b = int(m.group(2) or m.group(4) or m.group(6))
                        is_compat = (a, b) == (in_total, out_total)
                        is_native = (a, b) == (native_in, native_out)
                        expected = f"{in_total} and {out_total}" if "compat" in lower and not is_native else f"{native_in} and {native_out}"
                        record("format_counts", rel, line_no, line, f"{a} / {b}", expected, "crates/weavon/src/formats.rs", is_compat or is_native, extra_marker)
                    for m in rx_in_out_chip.finditer(line):
                        a, b = int(m.group(1)), int(m.group(2))
                        ok = (a, b) in {(in_total, out_total), (native_in, native_out)}
                        record("format_counts", rel, line_no, line, f"{a} in / {b} out", f"{in_total} in / {out_total} out", "spec/capabilities.json", ok, extra_marker)
                    for m in rx_formats_any.finditer(line):
                        if any(s <= m.start() and m.end() <= e for s, e in in_out_spans):
                            continue
                        val = int(m.group(1))
                        if val < 20:
                            continue
                        record("format_counts", rel, line_no, line, f"{val} formats", f"{formats_total} compat ({in_total}/{out_total}) or {native_in}/{native_out} native", "spec/capabilities.json", val in valid_format_counts, extra_marker)
                    for m in rx_ext.finditer(line):
                        a, b = int(m.group(1)), int(m.group(2))
                        record("format_counts", rel, line_no, line, f"{a} of {b} extensions", f"{ext_pass} of {ext_total} extensions", "spec/capabilities.json", (a, b) == (ext_pass, ext_total), extra_marker)
                    for m in rx_opt.finditer(line):
                        a, b = int(m.group(1)), int(m.group(2))
                        record("format_counts", rel, line_no, line, f"{a} of {b} options", f"{opt_pass} of {opt_total} options", "spec/capabilities.json", (a, b) == (opt_pass, opt_total), extra_marker)

                # 10. Highlight languages & translated tags
                if "language" in lower:
                    for m in rx_hl.finditer(line):
                        a = int(m.group(1))
                        if a == translated_tags:
                            continue
                        if a == repo["highlightRustDefs"] and "rust" in lower:
                            continue
                        record("highlight_languages", rel, line_no, seg_raw_line, f"{a} languages", f"{hl_langs} languages", "spec/inventory/highlight-languages.json", a == hl_langs, extra_marker)
                    for m in rx_tags.finditer(line):
                        a = int(m.group(1))
                        record("translated_tags", rel, line_no, line, str(a), str(translated_tags), "crates/weavon-data/data/terms.tsv", a == translated_tags, extra_marker)

                # 11. Lua API names (matches with or without "Lua" on the same line)
                if "lua" in lower or "46" in line:
                    lua_spans: list[tuple[int, int]] = []
                    for m in rx_lua.finditer(line):
                        if any(s <= m.start() and m.end() <= e for s, e in lua_spans):
                            continue
                        lua_spans.append(m.span())
                        if m.group(1) and m.group(2):
                            a, b = int(m.group(1)), int(m.group(2))
                            record("lua_names", rel, line_no, line, f"{a} of {b}", f"{lua_eq} of {lua_tot}", "crates/weavon-lua/MODULES.md", (a, b) == (lua_eq, lua_tot), extra_marker)
                        elif m.group(3):
                            a = int(m.group(3))
                            record("lua_names", rel, line_no, line, str(a), str(lua_tot), "crates/weavon-lua/MODULES.md", a == lua_tot, extra_marker)
                        elif m.group(4) and m.group(5):
                            a, b = int(m.group(4)), int(m.group(5))
                            record("lua_names", rel, line_no, line, f"{a} of {b}", f"{lua_eq} of {lua_tot}", "crates/weavon-lua/MODULES.md", (a, b) == (lua_eq, lua_tot), extra_marker)

                # 12. Corpus
                if "document" in lower:
                    for m in rx_corpus.finditer(line):
                        a, b = int(m.group(1)), int(m.group(2))
                        record("corpus", rel, line_no, line, f"{a} of {b}", f"{corpus_pass} of {corpus_tot}", "spec/corpus.json", (a, b) == (corpus_pass, corpus_tot), extra_marker)
                    for m in rx_corpus_docs.finditer(line):
                        a = int(m.group(1))
                        record("corpus", rel, line_no, line, f"{a} documents", f"{corpus_docs} documents", "spec/corpus.json", a == corpus_docs, extra_marker)

                # 13. Pandoc test suite
                if "test" in lower and "pandoc" in lower:
                    for m in rx_suite.finditer(line):
                        a, b = parse_number(m.group(1)), parse_number(m.group(2))
                        record("pandoc_testsuite", rel, line_no, line, f"{m.group(1)} of {m.group(2)}", f"{suite_pass:,} of {suite_tot:,}", "spec/pandoc-testsuite.json", (a, b) == (suite_pass, suite_tot), extra_marker)

                # 14. Server matrix
                if "server" in lower or "parity group" in lower or "contract case" in lower:
                    for m in rx_server_units.finditer(line):
                        a, b = parse_number(m.group(1)), parse_number(m.group(2))
                        if a == units_pass and b == units_total:
                            continue
                        record("server_matrix", rel, line_no, line, f"{m.group(1)} of {m.group(2)}", f"{srv_eq:,} of {srv_tot:,}", D.RESULT_FILES["server_summary"], (a, b) == (srv_eq, srv_tot), extra_marker)
                    for m in rx_server_groups.finditer(line):
                        a, b = int(m.group(1)), int(m.group(2))
                        record("server_matrix", rel, line_no, line, f"{a} of {b} parity groups", f"{srv_grp_eq} of {srv_grp_tot} parity groups", D.RESULT_FILES["server_summary"], (a, b) == (srv_grp_eq, srv_grp_tot), extra_marker)
                    for m in rx_server_contracts.finditer(line):
                        a, b = int(m.group(1)), int(m.group(2))
                        record("server_matrix", rel, line_no, line, f"{a} of {b} contract cases", f"{srv_cnt_eq} of {srv_cnt_tot} contract cases", D.RESULT_FILES["server_summary"], (a, b) == (srv_cnt_eq, srv_cnt_tot), extra_marker)

                # 15. Speed & RSS spans, single Nx faster claims, DOCX & LaTeX times
                if "fast" in lower or "ms" in lower:
                    span_ends: set[int] = set()
                    for m in rx_speed_span.finditer(line):
                        span_ends.add(m.end())
                        lo, hi = m.group(1), m.group(2)
                        if "than v0.2" in line or "ferrodoc" in line:
                            continue
                        ok = (lo == speed_min and hi == speed_max)
                        record("speed_vs_pandoc", rel, line_no, line, f"{lo} to {hi}", f"{speed_min} to {speed_max}", D.RESULT_FILES["wall"], ok, extra_marker)
                    for m in rx_speed_single.finditer(line):
                        if m.end() in span_ends:
                            continue
                        val_str = m.group(1)
                        if float(val_str) < 10.0:
                            continue
                        if "Tectonic" in line or "Typst" in line:
                            continue
                        ok = val_str in valid_workload_speedups
                        record("speed_vs_pandoc", rel, line_no, line, f"{val_str}x", f"{speed_min}x to {speed_max}x", D.RESULT_FILES["wall"], ok, extra_marker)
                    for m in rx_docx_speed.finditer(line):
                        found = m.group(1)
                        record("speed_vs_pandoc", rel, line_no, line, f"{found} ms", f"{docx_w:.2f} ms", D.RESULT_FILES["wall"], found == f"{docx_w:.2f}", extra_marker)
                    for m in rx_latex_speed.finditer(line):
                        found = m.group(1)
                        record("speed_vs_pandoc", rel, line_no, line, f"{found} ms", f"{latex_w:.2f} ms", D.RESULT_FILES["wall"], found == f"{latex_w:.2f}", extra_marker)
                if "rss" in lower:
                    for m in rx_rss_span.finditer(line):
                        lo, hi = m.group(1), m.group(2)
                        if "Carta" in line or "ferrodoc" in line:
                            continue
                        ok = (lo == rss_min and hi == rss_max)
                        record("rss_vs_pandoc", rel, line_no, line, f"{lo} to {hi}", f"{rss_min} to {rss_max}", D.RESULT_FILES["wall"], ok, extra_marker)

                # 16. Cold start
                if ("cold" in lower or "starts in" in lower) and "ms" in lower:
                    for m in rx_cold_start.finditer(line):
                        found = m.group(1)
                        record("cold_start", rel, line_no, line, f"{found} ms", f"{cold_w_ms} ms", D.RESULT_FILES["wall"], found == cold_w_ms, extra_marker)

                # 17. Binary sizes (MB, MiB, bytes, "about", and archive ranges)
                if "mb" in lower or "mib" in lower or "bytes" in lower or " b)" in lower or " b " in lower or "smaller" in lower:
                    for m in rx_binary_mb.finditer(line):
                        found = m.group(1) or m.group(2) or m.group(3)
                        if found in ("4.92", "11.52", "16.37", "196.96", "195.35", "2.2", "4.85", "1.0", "1.29", "8.19"):
                            continue
                        if found in other_target_mbs and any(p in lower for p in ("linux", "windows", "x86_64", "musl", "glibc")):
                            continue
                        if m.group(1):  # "about X.Y MB"
                            fval = float(found)
                            if not (6.0 <= fval <= 15.0):
                                continue
                        is_1dec = len(found.split(".")[1]) == 1
                        expected_mb = weavon_mb_1 if is_1dec else weavon_mb
                        is_local_bench = (
                            not is_1dec
                            and found == bench_mb
                            and ("benchmarked" in lower or "dist binary" in lower or "dist profile" in lower or rel in {"docs/BENCHMARKS.md", "CHANGELOG.md"})
                        )
                        record(
                            "binary_size",
                            rel,
                            line_no,
                            line,
                            f"{found} MB",
                            f"{expected_mb} MB",
                            D.RESULT_FILES["release_assets"],
                            found == expected_mb or is_local_bench,
                            extra_marker,
                        )
                    if "mib" in lower and not any(k in lower for k in ("rss", "memory", "wasm", "webassembly", "gzip", "bundle", "peak", "corpus", "tectonic", "typst")):
                        for m in rx_binary_mib.finditer(line):
                            found = m.group(1)
                            fval = float(found)
                            if not (7.0 <= fval <= 11.0):
                                continue
                            if any(p in lower for p in ("linux", "windows", "x86_64", "musl", "glibc", "carta", "ferrodoc", "pandoc")):
                                continue
                            is_local_bench = (
                                found == bench_mib
                                and ("benchmarked" in lower or "dist binary" in lower or "dist profile" in lower or rel in {"docs/BENCHMARKS.md", "CHANGELOG.md"})
                            )
                            record(
                                "binary_size",
                                rel,
                                line_no,
                                line,
                                f"{found} MiB",
                                f"{weavon_mib} MiB",
                                D.RESULT_FILES["release_assets"],
                                found == weavon_mib or is_local_bench,
                                extra_marker,
                            )
                    if not is_rs and ("byte" in lower or " b" in lower):
                        for m in rx_binary_bytes.finditer(line):
                            tok = m.group(1)
                            val = parse_number(tok)
                            if val is None or not (7_500_000 <= val <= 10_500_000):
                                continue
                            if val in other_target_bytes and any(p in lower for p in ("linux", "windows", "x86_64", "musl", "glibc")):
                                continue
                            if val in (8_188_326, 9_437_664):  # 0.1.0 JSON input / 2026-12-05 pre-v0.3.0 PDF build
                                continue
                            is_local_bench = (
                                val == bench_bytes
                                and (
                                    "benchmarked" in lower
                                    or "dist" in lower
                                    or "weavonbuild" in lower
                                    or rel in {"docs/BENCHMARKS.md", "CHANGELOG.md", "tools/site/site_data.py", "site/data/benchmarks-0.3.0.json"}
                                )
                            )
                            record(
                                "binary_size",
                                rel,
                                line_no,
                                raw_line,
                                f"{tok} bytes",
                                f"{weavon_bytes:,} bytes",
                                D.RESULT_FILES["release_assets"],
                                val == weavon_bytes or is_local_bench,
                                extra_marker,
                            )
                    for m in rx_size_ratio.finditer(line):
                        found = m.group(1)
                        record("binary_size", rel, line_no, line, f"{found}x", f"{size_ratio}x", D.RESULT_FILES["release_assets"], found == size_ratio, extra_marker)
                    for rx in (rx_archive_range, rx_archive_from):
                        for m in rx.finditer(line):
                            found = " ".join(m.group(1).split())
                            record("binary_size", rel, line_no, line, found, rel_arch_range, D.RESULT_FILES["release_assets"], found == rel_arch_range, extra_marker)
                    for rx in (rx_release_bin_range, rx_release_bin_range_to):
                        for m in rx.finditer(line):
                            found = " ".join(m.group(1).split())
                            record("binary_size", rel, line_no, line, found, rel_bin_range, D.RESULT_FILES["release_assets"], found == rel_bin_range, extra_marker)

                # 18. Per-workload wall times, RSS memory, v0.2 vs v0.3 speedup, binary delta, WASM sizes & speed
                if line.startswith("|") and "`" in line and "/" in line:
                    wm = rx_wall_table_row.match(line)
                    if wm:
                        raw_slug = wm.group(1)
                        slug = alias_to_slug.get(raw_slug, raw_slug)
                        if slug in slug_to_wall and rel != "docs/BENCHMARKS.md":
                            w_ms, p_ms, w_rss, p_rss = slug_to_wall[slug]
                            v02_ms, v02_rss = D.V020_WALL_BY_SLUG[slug]
                            got = f"{wm.group(2)} / {wm.group(3)} | {wm.group(4)} / {wm.group(5)} | {wm.group(6)} / {wm.group(7)} ({wm.group(8)}x)"
                            exp = f"{w_ms:.2f} / {w_rss:.1f} | {v02_ms:.2f} / {v02_rss:.1f} | {p_ms:,.2f} / {p_rss:.1f} ({p_ms / w_ms:.1f}x)"
                            ok = (
                                wm.group(2).replace(",", "") == f"{w_ms:.2f}"
                                and wm.group(3) == f"{w_rss:.1f}"
                                and wm.group(4).replace(",", "") == f"{v02_ms:.2f}"
                                and wm.group(5) == f"{v02_rss:.1f}"
                                and wm.group(6).replace(",", "") == f"{p_ms:.2f}"
                                and wm.group(7) == f"{p_rss:.1f}"
                                and wm.group(8) == f"{p_ms / w_ms:.1f}"
                            )
                            record("wall_workloads", rel, line_no, seg_raw_line, got, exp, D.RESULT_FILES["wall"], ok, extra_marker)

                if "than v0.2" in lower and "faster" in lower:
                    for m in rx_v02_speed.finditer(line):
                        lo, hi = m.group(1), m.group(2)
                        if lo is not None:
                            ok = (lo == v02_speed_min and hi == v02_speed_max)
                            record("v02_vs_v03_speed", rel, line_no, seg_raw_line, f"{lo}x to {hi}x", f"{v02_speed_min}x to {v02_speed_max}x", D.RESULT_FILES["wall"], ok, extra_marker)
                        else:
                            ok = (hi == v02_speed_max)
                            record("v02_vs_v03_speed", rel, line_no, seg_raw_line, f"up to {hi}x", f"up to {v02_speed_max}x", D.RESULT_FILES["wall"], ok, extra_marker)

                if "ms" in lower and ("markdown to html" in lower or "docx to json" in lower):
                    for m in rx_md_drop.finditer(line):
                        got = f"{m.group(1)} ms to {m.group(2)} ms"
                        exp = f"{md_v02_ms} ms to {md_v03_ms} ms"
                        record("wall_workloads", rel, line_no, seg_raw_line, got, exp, D.RESULT_FILES["wall"], (m.group(1) == md_v02_ms and m.group(2) == md_v03_ms), extra_marker)
                    for m in rx_docx_drop.finditer(line):
                        got = f"{m.group(1)} ms to {m.group(2)} ms"
                        exp = f"{docx_v02_ms} ms to {docx_w:.2f} ms"
                        record("wall_workloads", rel, line_no, seg_raw_line, got, exp, D.RESULT_FILES["wall"], (m.group(1) == docx_v02_ms and m.group(2) == f"{docx_w:.2f}"), extra_marker)

                if "mib" in lower and ("rss" in lower or "memory" in lower) and not any(k in lower for k in ("carta", "ferrodoc", "2026-12-04", "v0.2.0", "v0.1.0", "tectonic", "typst")):
                    for m in rx_workload_rss.finditer(line):
                        found = m.group(1)
                        record("wall_workloads", rel, line_no, seg_raw_line, f"{found} MiB", f"one of {sorted(valid_wall_rss)} MiB", D.RESULT_FILES["wall"], found in valid_wall_rss, extra_marker)

                if ("kb" in lower or "smaller" in lower) and not is_rs and "120.7" not in line and "v0.1.0" not in lower:
                    for m in rx_binary_delta_kb.finditer(line):
                        found = m.group(1) or m.group(2)
                        if "2.2" in found or float(found) < 50.0:
                            continue
                        is_local_bench = found in (bench_delta_kb_1, bench_delta_kb_0) and ("benchmarked" in lower or "dist" in lower or rel in {"docs/BENCHMARKS.md", "CHANGELOG.md"})
                        ok = found in (headline_delta_kb_1, headline_delta_kb_0) or is_local_bench
                        record("binary_delta", rel, line_no, seg_raw_line, f"{found} KB", f"{headline_delta_kb_1} KB ({headline_delta_kb_0} KB)", D.RESULT_FILES["release_assets"], ok, extra_marker)
                    for m in rx_binary_delta_bytes.finditer(line):
                        tok = m.group(1)
                        val = parse_number(tok)
                        is_local_bench = val == bench_delta_b and ("benchmarked" in lower or "dist" in lower or rel in {"docs/BENCHMARKS.md", "CHANGELOG.md", "README.md"})
                        ok = val == headline_delta_b or is_local_bench
                        record("binary_delta", rel, line_no, seg_raw_line, f"{tok} bytes", f"{headline_delta_b:,} bytes", D.RESULT_FILES["release_assets"], ok, extra_marker)

                if ("wasm" in lower or "webassembly" in lower) and not is_rs and not is_json:
                    if "mb" in lower or "mib" in lower:
                        for m in rx_wasm_mb_mib.finditer(line):
                            val, unit = m.group(1), m.group(2)
                            if unit == "MB":
                                if val in (weavon_mb, bench_mb, "9.26", "4.92", "11.52", "16.37", "196.96", "195.35", "1.29", "8.19") or val in other_target_mbs:
                                    continue
                                record("wasm_sizes", rel, line_no, seg_raw_line, f"{val} MB", f"one of {sorted(valid_wasm_mb)} MB", D.RESULT_FILES["wasm"], val in valid_wasm_mb, extra_marker)
                            else:
                                if val in (weavon_mib, bench_mib):
                                    continue
                                record("wasm_sizes", rel, line_no, seg_raw_line, f"{val} MiB", f"one of {sorted(valid_wasm_mib)} MiB", D.RESULT_FILES["wasm"], val in valid_wasm_mib, extra_marker)
                    if "bytes" in lower or " b" in lower:
                        for m in rx_wasm_bytes.finditer(line):
                            val = parse_number(m.group(1))
                            if val is not None and 1_500_000 <= val <= 6_500_000:
                                record("wasm_sizes", rel, line_no, seg_raw_line, f"{m.group(1)} bytes", f"one of {sorted(valid_wasm_bytes)} bytes", D.RESULT_FILES["wasm"], val in valid_wasm_bytes, extra_marker)
                    if "ms" in lower and ("markdown" in lower or "commonmark" in lower or "instantiat" in lower):
                        for m in rx_wasm_ms.finditer(line):
                            found = m.group(1)
                            record("wasm_speed", rel, line_no, seg_raw_line, f"{found} ms", f"one of {sorted(valid_wasm_ms)} ms", D.RESULT_FILES["wasm"], found in valid_wasm_ms, extra_marker)

        # 9. Generated site JSON data files and feed.xml match authoritative sources
        facts_json_path = root / "site/data/facts.json"
        if facts_json_path.is_file():
            facts_doc = json.loads(facts_json_path.read_text(encoding="utf-8"))
            for key, expected, fact, source in (
                ("version", ver, "weavon_version", "Cargo.toml"),
                ("compatibleWith", f"Pandoc {repo['pandocVersion']}", "pandoc_version", "spec/inventory/oracle.json"),
                ("updated", rel_date, "release_date", "CHANGELOG.md"),
            ):
                got = str(facts_doc.get(key, ""))
                findings.append(Finding(fact, "site/data/facts.json", 1, got, expected, source, "ok" if got == expected else "stale"))

        feed_xml_path = root / "site/feed.xml"
        if feed_xml_path.is_file():
            feed_lines = feed_xml_path.read_text(encoding="utf-8").splitlines()
            cur_entry_ver: str | None = None
            seen_entries = 0
            for ln, fline in enumerate(feed_lines, 1):
                if "<entry>" in fline:
                    seen_entries += 1
                    cur_entry_ver = None
                id_m = re.search(r"#release-(\d+\.\d+\.\d+)</id>", fline)
                if id_m:
                    cur_entry_ver = id_m.group(1)
                dm = re.search(r"<updated>(\d{4}-\d{2}-\d{2})T", fline)
                if dm:
                    got = dm.group(1)
                    if seen_entries == 0:
                        findings.append(Finding("release_date", "site/feed.xml", ln, got, rel_date, "CHANGELOG.md", "ok" if got == rel_date else "stale"))
                    elif cur_entry_ver and cur_entry_ver in repo["releaseDates"]:
                        exp_d = repo["releaseDates"][cur_entry_ver]
                        findings.append(Finding("release_date", "site/feed.xml", ln, got, exp_d, "CHANGELOG.md", "ok" if got == exp_d else "stale"))

        latest_json_path = root / "site/data/latest.json"
        if latest_json_path.is_file():
            latest_doc = json.loads(latest_json_path.read_text(encoding="utf-8"))
            summary = latest_doc.get("summary", {})
            for got, expected, fact, source in (
                (str(latest_doc.get("weavonVersion", "")), ver, "weavon_version", "Cargo.toml"),
                (str(latest_doc.get("pandocVersion", "")), repo["pandocVersion"], "pandoc_version", "spec/inventory/oracle.json"),
                (f"{summary.get('lua', {}).get('equal')} of {summary.get('lua', {}).get('total')}", f"{repo['lua']['equal']} of {repo['lua']['total']}", "lua_names", "crates/weavon-lua/MODULES.md"),
                (f"{summary.get('server', {}).get('matrixEqual')} of {summary.get('server', {}).get('matrixTotal')}", f"{repo['server']['matrixEqual']} of {repo['server']['matrixTotal']}", "server_matrix", "docs/SERVER.md"),
                (str(summary.get("highlightLanguages", "")), str(repo["highlightLanguages"]), "highlight_languages", "spec/inventory/highlight-languages.json"),
            ):
                findings.append(Finding(fact, "site/data/latest.json", 1, got, expected, source, "ok" if got == expected else "stale"))

    return findings


def check_repo(root: Path = ROOT) -> tuple[dict, list[Finding]]:
    """Loads authoritative facts and scans the repository. Returns (repo_facts, all_findings)."""
    repo = D.load_repo_facts(root)
    findings = _check_structured(root, repo) + _scan_text_patterns(root, repo)
    return repo, findings


def _canonical_fact_meta(repo: dict) -> dict[str, tuple[str, str, str]]:
    wall_rows = repo["wallRows"]
    speeds = [p / w for _, w, p, _, _ in wall_rows]
    rss_ratios = [p_r / w_r for _, _, _, w_r, p_r in wall_rows]
    weavon_b = repo["binaryBytes"]["weavon"]
    conf = repo["conformance"]
    srv = repo["server"]
    mb = repo["measuredBy"]
    return {
        "weavon_version": (repo["weavonVersion"], "Cargo.toml", ""),
        "install_urls": (f"v{repo['weavonVersion']}", "Cargo.toml", ""),
        "release_date": (repo["releaseDate"], "CHANGELOG.md", ""),
        "pandoc_version": (f"Pandoc {repo['pandocVersion']}", "spec/inventory/oracle.json", ""),
        "msrv": (repo["msrv"], "Cargo.toml", ""),
        "rust_toolchain": (repo["rustToolchain"], "rust-toolchain.toml", ""),
        "crates": (f"{repo['crates']} ({repo['cratesPublished']} published, {repo['cratesForbidUnsafe']} forbid unsafe)", "Cargo.toml", ""),
        "release_targets": (str(repo["releaseTargetCount"]), ".github/workflows/release.yml", ""),
        "conformance_units": (f"{conf['passing']:,} of {conf['total']:,} ({100 * conf['passing'] / conf['total']:.2f}%)", "spec/capabilities.json", mb["conformance_summary"]),
        "format_counts": (f"{repo['inputFormats']['nativeTotal']} in / {repo['outputFormats']['nativeTotal']} out native ({repo['inputFormats']['total']}/{repo['outputFormats']['total']} compat)", "spec/capabilities.json", ""),
        "highlight_languages": (str(repo["highlightLanguages"]), "spec/inventory/highlight-languages.json", ""),
        "translated_tags": (str(repo["translatedLanguageTags"]), "crates/weavon-data/data/terms.tsv", ""),
        "lua_names": (f"{repo['lua']['equal']} of {repo['lua']['total']}", "crates/weavon-lua/MODULES.md", ""),
        "corpus": (f"{repo['corpus']['passing']} of {repo['corpus']['total']} ({repo['corpus']['documents']} documents)", "spec/corpus.json", ""),
        "pandoc_testsuite": (f"{repo['pandocTestSuite']['passing']:,} of {repo['pandocTestSuite']['total']:,}", "spec/pandoc-testsuite.json", ""),
        "server_matrix": (f"{srv['matrixEqual']:,} of {srv['matrixTotal']:,} ({srv['parityGroupsEqual']}/{srv['parityGroups']} groups)", D.RESULT_FILES["server_summary"], mb["server_summary"]),
        "speed_vs_pandoc": (f"{min(speeds):.1f}x to {max(speeds):.1f}x", D.RESULT_FILES["wall"], mb["wall"]),
        "wall_workloads": (f"{len(wall_rows)} workloads (md-html {wall_rows[7][1]:.2f} ms, json-latex-plain {wall_rows[6][3]:.1f} MiB)", D.RESULT_FILES["wall"], mb["wall"]),
        "v02_vs_v03_speed": (f"{min(D.V020_WALL_BY_SLUG[s][0] / w for s, (_, w, _, _, _) in zip(repo['wallSlugs'], wall_rows)):.2f}x to {max(D.V020_WALL_BY_SLUG[s][0] / w for s, (_, w, _, _, _) in zip(repo['wallSlugs'], wall_rows)):.2f}x", D.RESULT_FILES["wall"], mb["wall"]),
        "rss_vs_pandoc": (f"{min(rss_ratios):.1f}x to {max(rss_ratios):.1f}x", D.RESULT_FILES["wall"], mb["wall"]),
        "cold_start": (f"{repo['coldStart']['weavonMs']:.2f} ms", D.RESULT_FILES["wall"], mb["wall"]),
        "binary_size": (f"{repo['headlineBinaryBytes']:,} B ({repo['headlineBinaryBytes'] / 1e6:.2f} MB)", D.RESULT_FILES["release_assets"], mb["release_assets"]),
        "binary_delta": (f"{repo['binaryBytes']['weavon-0.2.0'] - repo['headlineBinaryBytes']:,} B ({(repo['binaryBytes']['weavon-0.2.0'] - repo['headlineBinaryBytes']) / 1000:.1f} KB)", D.RESULT_FILES["release_assets"], mb["release_assets"]),
        "wasm_sizes": (f"{repo['wasmBundles'][1][2] / 2**20:.2f} MiB gzipped (pdf)", D.RESULT_FILES["wasm"], mb["wasm"]),
        "wasm_speed": (f"{repo['wasmSpeed']['markdownToHtmlMinMs']:.2f} ms md / {repo['wasmSpeed']['commonmarkToHtmlMinMs']:.2f} ms cm", D.RESULT_FILES["wasm"], mb["wasm"]),
    }


def format_list_report(repo: dict, findings: list[Finding], fact_filter: str | None = None) -> str:
    """Formats the 'list, then close' inventory report grouped by fact."""
    by_fact: dict[str, list[Finding]] = {}
    for f in findings:
        if fact_filter and f.fact != fact_filter:
            continue
        by_fact.setdefault(f.fact, []).append(f)

    meta = _canonical_fact_meta(repo)
    lines: list[str] = []
    unrecorded_facts: list[str] = []
    total_ok = total_hist = total_stale = 0
    for fact in sorted(by_fact):
        items = by_fact[fact]
        ok = [x for x in items if x.status == "ok"]
        hist = [x for x in items if x.status == "history"]
        stale = [x for x in items if x.status == "stale"]
        total_ok += len(ok)
        total_hist += len(hist)
        total_stale += len(stale)
        expected, source, measured_by = meta.get(fact, (items[0].expected, items[0].source, ""))
        files_count = len({x.path for x in items})
        mb_suffix = f' measured_by="{measured_by}"' if measured_by else ""
        if measured_by == D.UNRECORDED_RUN_STATE:
            unrecorded_facts.append(fact)
        lines.append(
            f"fact {fact}: current={expected} source={source}{mb_suffix} "
            f"places={len(items)} ({files_count} files) ok={len(ok)} history={len(hist)} stale={len(stale)}"
        )
        for item in sorted(items, key=lambda x: (x.path, x.line)):
            tag = item.status.upper()
            extra = f" ({item.reason})" if item.reason else ""
            lines.append(f"  [{tag}] {item.path}:{item.line} value={item.found!r}{extra}")
    if unrecorded_facts:
        lines.append(f"UNRECORDED_RUN_FACTS ({D.UNRECORDED_RUN_STATE}): {', '.join(unrecorded_facts)}")
    lines.append(f"TOTAL: ok={total_ok} history={total_hist} stale={total_stale}")
    return "\n".join(lines)


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--root", type=Path, default=ROOT, help="repository root directory to inspect")
    parser.add_argument("--list", action="store_true", help="list every place that states each fact")
    parser.add_argument("--fact", help="filter --list output to one fact name")
    args = parser.parse_args(argv)
    try:
        repo, findings = check_repo(args.root.resolve())
    except (ValueError, KeyError, OSError, json.JSONDecodeError) as exc:
        print(f"facts check failed while loading authoritative sources: {exc}", file=sys.stderr)
        return 1

    if args.list:
        print(format_list_report(repo, findings, args.fact))
        return 1 if any(f.status == "stale" for f in findings if not args.fact or f.fact == args.fact) else 0

    stale = [f for f in findings if f.status == "stale"]
    if stale:
        for item in sorted(stale, key=lambda x: (x.path, x.line)):
            print(item.format_error(), file=sys.stderr)
        print(f"facts check failed with {len(stale)} stale value(s).", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())

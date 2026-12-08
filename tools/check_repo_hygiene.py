#!/usr/bin/env python3
"""Repository hygiene checks for outdated versions, old names, local paths, docs, notices, issues, and crate READMEs.

The same script counts the 13 cleanup rules (`--count`) and ratchets each count.
"""

from __future__ import annotations

import argparse
import json
import os
import re
import shutil
import subprocess
import sys
import tomllib
from bisect import bisect_left, bisect_right
from collections import Counter
from functools import cached_property
from pathlib import Path
from typing import NamedTuple

ROOT = Path(__file__).resolve().parents[1]
TOOLS_DIR = Path(__file__).resolve().parent
if str(TOOLS_DIR) not in sys.path:
    sys.path.insert(0, str(TOOLS_DIR))

import check_notices  # noqa: E402
import issues_tidy  # noqa: E402

BINARY_SUFFIXES = {
    ".png",
    ".jpg",
    ".jpeg",
    ".gif",
    ".webp",
    ".ico",
    ".woff",
    ".woff2",
    ".ttf",
    ".otf",
    ".ttc",
    ".pdf",
    ".docx",
    ".odt",
    ".pptx",
    ".xlsx",
    ".epub",
    ".zip",
    ".gz",
    ".zlib",
    ".bin",
    ".wasm",
    ".icc",
    ".sqlite",
}

# Permitted Pandoc 3.13 locations, kept as small as possible and justified from code:
# 1. Real `pandoc-3.13` compatibility alias definitions, completions, help text, and type declarations.
PANDOC_313_ALIAS_FILES = {
    "crates/weavon-core/src/compat.rs",
    "crates/weavon-cli/src/native.rs",
    "crates/weavon-cli/src/subcommands/completions.rs",
    "crates/weavon-cli/cold_texts.txt",
    "crates/weavon-c/include/weavon.h",
    "crates/weavon-data/data/cold/cli_info_native_options_help.txt",
    "crates/weavon-wasm/js/weavon.d.ts",
    "bindings/node/core.d.ts",
    "bindings/node/index.d.ts",
    "bindings/node/native/src/engine.rs",
    "bindings/node/README.md",
    "bindings/python/weavon/__init__.py",
    "bindings/python/native/src/engine.rs",
}

# 2. Historical frozen benchmark files from v0.1.0 and v0.2.0.
HISTORICAL_BENCH_RE = re.compile(r"^benchmarks/results/(?:main|oracle|0\.[12]\.\d+-[^/]+)\.json$")

# 3. Lines explicitly documenting `--compat=pandoc-3.13` as a compatibility alias.
PANDOC_313_ALIAS_LINE_RE = re.compile(
    r"(?:alias.*pandoc-3\.13|pandoc-3\.13.*alias|--compat=pandoc-3\.13`?\s+(?:stays|is an alias))",
    re.IGNORECASE,
)

# 4. Checker and its own unit tests.
SELF_CHECK_FILES = {
    "tools/check_repo_hygiene.py",
    "tools/test_check_repo_hygiene.py",
}

OLD_NAME_CHECKER_FILES = SELF_CHECK_FILES | {
    "scripts/gate.py",
    "scripts/test_gate.py",
    "tools/measure/test_site_seo.py",
    "tools/measure/tests/test_licence_scan.py",
}

PANDOC_313_RE = re.compile(r"\b3\.13\b")
OLD_NAME_RE = re.compile(r"randoc|\bvertir\b", re.IGNORECASE)
# `/Users/` followed by a quote is a bare prefix literal that a tool uses to find such paths, not a path.
LOCAL_PATH_RE = re.compile(r"env/env\.sh|env/research|/Volumes/|(?<![A-Za-z]:)/Users/(?!NAME/|[\"'])")
HISTORY_MARKER = "<!-- history -->"
# The facts check (`tools/site/build_site.py --check`) marks history blocks with these markers.
FACTS_HISTORY_START = "facts:history-start"
FACTS_HISTORY_END = "facts:history-end"

# The facts check and its tests quote lines of other tracked files. Each quoted line is
# checked in its own file, so a hit here would count the same line two times.
FACTS_CHECK_FILES = {
    "spec/facts-allowlist.json",
    "tools/measure/test_facts.py",
}
DEFAULT_BASELINE_REL = "tools/repo-hygiene-baseline.json"

CHANGELOG_HISTORY_HEADING_RE = re.compile(r"^##\s+\[?v?0\.[12]\.\d+")
BENCHMARKS_HISTORY_HEADING_RE = re.compile(
    r"^##\s+(?:Weavon v0\.[12]\.\d+|Size and speed of v0\.[12]\.\d+|First 0\.[12]\.\d+ measurement|Release 0\.[12]\.\d+)"
)
# A `3.13` is about Pandoc only when the word Pandoc is on its line or an adjacent line
# (`Pandoc 3.13`, `pandoc-3.13`, an oracle path, a comment that wraps after "Pandoc").
PANDOC_WORD_RE = re.compile(r"pandoc", re.IGNORECASE)
# A `3.13` directly after the name of a different tool is the version of that tool, for example
# `Python :: 3.13`, `python-version: "3.13"` or `"python": "3.13.18"`.
OTHER_TOOL_VERSION_RE = re.compile(
    r"\b(?:python|py|node(?:\.?js)?|npm|lua(?:jit)?|ruby|perl|php|java|go|rustc?|cargo|ghc|cabal|"
    r"gcc|clang|llvm|typst|tectonic|texlive|macos|ios|ubuntu|debian|fedora|alpine|unicode|katex|mathjax)"
    r"(?:[-_ ]?version)?[\s\"':=<>~^v-]*$",
    re.IGNORECASE,
)


def is_pandoc_313_reference(lines: list[str], idx: int) -> bool:
    """Return True when line `idx` holds a `3.13` that refers to Pandoc."""
    line = lines[idx]
    window = "\n".join(lines[max(0, idx - 1) : idx + 2])
    if not PANDOC_WORD_RE.search(window):
        return False
    return any(
        not OTHER_TOOL_VERSION_RE.search(line[: match.start()]) for match in PANDOC_313_RE.finditer(line)
    )

REPO_TOP_DIRS = {
    "crates",
    "docs",
    "tools",
    "scripts",
    "spec",
    "conformance",
    "bindings",
    "plugins",
    "packaging",
    "benchmarks",
    "site",
    "third_party",
    ".github",
    ".claude",
}

KNOWN_ROOT_FILES = {
    "AGENTS.md",
    "CHANGELOG.md",
    "Cargo.lock",
    "Cargo.toml",
    "LICENSE-APACHE",
    "LICENSE-MIT",
    "PROGRESS.md",
    "README.md",
    "SECURITY.md",
    "THIRD_PARTY_NOTICES.md",
}

ALLOWED_UPPER_SEGMENTS = {
    "ADR",
    "AGENTS",
    "ARCHITECTURE",
    "BENCHMARKS",
    "CHANGELOG",
    "CITATIONS",
    "COMMANDS",
    "CONTRIBUTING",
    "CORPUS",
    "DATA_FILES_LICENCES",
    "INTEGRATIONS",
    "ISSUES",
    "LICENSE",
    "LICENSE-APACHE",
    "LICENSE-MIT",
    "MODULES",
    "NATIVE_FEATURES",
    "NOTICE",
    "PANDOC_TESTSUITE",
    "PRIOR_ART",
    "PROGRESS",
    "README",
    "SECURITY",
    "SERVER",
    "THIRD_PARTY_NOTICES",
    "VISION",
}

PLACEHOLDER_SEGMENTS = {
    "NAME",
    "CRATE",
    "FILE",
    "DIR",
    "TAG",
    "VERSION",
    "TARGET",
    "OUT",
    "OLD",
    "NEW",
    "DATADIR",
    "PATH",
    "ID",
}

BACKTICK_RE = re.compile(r"`([^`\n]+)`")
MD_LINK_RE = re.compile(r"!?\[[^\]]*\]\(([^)\s]+)(?:\s+[\"'][^\"']*[\"'])?\)")
HTML_LINK_RE = re.compile(r"""(?:href|src|srcset)=["']([^"']+)["']""", re.IGNORECASE)


def list_tracked_files(root: Path) -> list[str]:
    """Return tracked file paths (POSIX relative to root), falling back to walking root."""
    if (root / ".git").exists():
        proc = subprocess.run(
            ["git", "ls-files", "-z"],
            cwd=root,
            capture_output=True,
            check=False,
        )
        if proc.returncode == 0 and proc.stdout:
            return sorted(
                p.decode("utf-8", errors="surrogateescape")
                for p in proc.stdout.split(b"\0")
                if p
            )
    files: list[str] = []
    for path in sorted(root.rglob("*")):
        if not path.is_file():
            continue
        rel = path.relative_to(root)
        if any(part in {".git", "target", "__pycache__"} or part.startswith("._") for part in rel.parts):
            continue
        files.append(rel.as_posix())
    return files


def read_text_lines(path: Path) -> list[str] | None:
    if not path.is_file() or path.suffix.lower() in BINARY_SUFFIXES or path.name.startswith("._"):
        return None
    try:
        raw = path.read_bytes()
    except OSError:
        return None
    if b"\0" in raw[:4096]:
        return None
    return raw.decode("utf-8", errors="replace").splitlines()


def facts_history_indexes(lines: list[str]) -> set[int]:
    """Return the indexes of lines inside `facts:history-start` ... `facts:history-end` blocks."""
    indexes: set[int] = set()
    inside = False
    for idx, line in enumerate(lines):
        if FACTS_HISTORY_START in line:
            inside = True
        if inside:
            indexes.add(idx)
        if FACTS_HISTORY_END in line:
            inside = False
    return indexes


def check_pandoc_version(root: Path) -> list[str]:
    """Check 1: no `3.13` as the current target in tracked files and `//!` comments."""
    findings: list[str] = []
    for rel in list_tracked_files(root):
        if rel in SELF_CHECK_FILES or rel in PANDOC_313_ALIAS_FILES or rel in FACTS_CHECK_FILES:
            continue
        if HISTORICAL_BENCH_RE.match(rel):
            continue
        lines = read_text_lines(root / rel)
        if lines is None:
            continue

        is_rs = rel.endswith(".rs")
        facts_history = facts_history_indexes(lines)
        in_changelog_history = False
        in_issues_closed = False
        in_benchmarks_history = False

        for idx, line in enumerate(lines):
            lineno = idx + 1
            if rel == "CHANGELOG.md" and CHANGELOG_HISTORY_HEADING_RE.match(line):
                in_changelog_history = True
            if rel == "docs/ISSUES.md" and line.startswith("## "):
                in_issues_closed = line.strip() == issues_tidy.CLOSED
            if rel == "docs/BENCHMARKS.md" and line.startswith("## "):
                in_benchmarks_history = bool(BENCHMARKS_HISTORY_HEADING_RE.match(line))

            if in_changelog_history or in_issues_closed or in_benchmarks_history or idx in facts_history:
                continue

            if is_rs:
                stripped = line.lstrip()
                if not stripped.startswith("//!"):
                    continue

            if not is_pandoc_313_reference(lines, idx):
                continue

            if HISTORY_MARKER in line:
                continue

            # Permit explicit documentation of `--compat=pandoc-3.13` as an alias of 3.14.
            window = "\n".join(lines[max(0, idx - 1) : min(len(lines), idx + 2)])
            if "pandoc-3.13" in line and "alias" in window.lower():
                continue
            if PANDOC_313_ALIAS_LINE_RE.search(line):
                continue

            excerpt = line.strip()
            if len(excerpt) > 100:
                excerpt = excerpt[:97] + "..."
            findings.append(f"{rel}:{lineno}: stale Pandoc 3.13 reference: {excerpt}")
    return findings


def check_old_name(root: Path) -> list[str]:
    """Check 2: no `randoc` or `vertir` outside marked history."""
    findings: list[str] = []
    for rel in list_tracked_files(root):
        if rel in OLD_NAME_CHECKER_FILES:
            continue
        lines = read_text_lines(root / rel)
        if lines is None:
            continue
        facts_history = facts_history_indexes(lines)
        in_changelog_history = False
        for lineno, line in enumerate(lines, 1):
            if rel == "CHANGELOG.md" and CHANGELOG_HISTORY_HEADING_RE.match(line):
                in_changelog_history = True
            if in_changelog_history or (lineno - 1) in facts_history:
                continue
            if HISTORY_MARKER in line:
                continue
            match = OLD_NAME_RE.search(line)
            if match:
                findings.append(f"{rel}:{lineno}: old project name '{match.group(0)}'")
    return findings


def check_local_paths(root: Path) -> list[str]:
    """Check 3: no `env/env.sh`, `env/research`, `/Volumes/`, `/Users/` paths in tracked files."""
    findings: list[str] = []
    for rel in list_tracked_files(root):
        if rel in SELF_CHECK_FILES or rel in FACTS_CHECK_FILES:
            continue
        lines = read_text_lines(root / rel)
        if lines is None:
            continue
        for lineno, line in enumerate(lines, 1):
            match = LOCAL_PATH_RE.search(line)
            if match:
                findings.append(f"{rel}:{lineno}: local machine path '{match.group(0)}'")
    return findings


def _is_placeholder_segment(seg: str) -> bool:
    stem = seg.split(".", 1)[0]
    if seg in PLACEHOLDER_SEGMENTS or stem in PLACEHOLDER_SEGMENTS:
        return True
    if seg.isupper() and len(seg) >= 2 and seg not in ALLOWED_UPPER_SEGMENTS and stem not in ALLOWED_UPPER_SEGMENTS:
        return True
    return False


def _looks_like_repo_path(tok: str, *, in_crate_rs: bool) -> bool:
    if not tok or any(
        ch in tok
        for ch in (" ", "\t", "*", "?", "{", "}", "<", ">", "$", ":", "|", '"', "'", "(", ")", "[", "]", "=", ",", ";", "\\")
    ):
        return False
    if tok.startswith(("http://", "https://", "/", "./", "../", "~")):
        return False
    if "/" not in tok:
        if tok in KNOWN_ROOT_FILES:
            return True
        if in_crate_rs and tok.endswith(".rs"):
            return True
        return False
    parts = [p for p in tok.strip("/").split("/") if p]
    if not parts or any(_is_placeholder_segment(p) for p in parts):
        return False
    if parts[0] in REPO_TOP_DIRS:
        return True
    if in_crate_rs and parts[0] in {"tests", "tools"}:
        return True
    if in_crate_rs and parts[0] == "src" and tok.endswith(".rs"):
        return True
    return False


def check_doc_paths(root: Path) -> list[str]:
    """Check 4: each backticked repository path in README.md, docs/, crate *.md, and //! comments exists."""
    findings: list[str] = []
    candidates: list[Path] = []
    readme = root / "README.md"
    if readme.is_file():
        candidates.append(readme)
    docs_dir = root / "docs"
    if docs_dir.is_dir():
        candidates.extend(sorted(docs_dir.rglob("*.md")))
    crates_dir = root / "crates"
    if crates_dir.is_dir():
        candidates.extend(sorted(crates_dir.glob("*/*.md")))
        for rs_path in sorted(crates_dir.rglob("*.rs")):
            rel_parts = rs_path.relative_to(crates_dir).parts
            if any(part in {"fuzz", "target"} for part in rel_parts):
                continue
            candidates.append(rs_path)

    for path in candidates:
        lines = read_text_lines(path)
        if lines is None:
            continue
        rel = path.relative_to(root)
        rel_str = rel.as_posix()
        is_rs = path.suffix == ".rs"
        crate_dir = root / rel.parts[0] / rel.parts[1] if len(rel.parts) >= 2 and rel.parts[0] == "crates" else None
        in_fence = False

        for lineno, line in enumerate(lines, 1):
            if is_rs:
                if not line.lstrip().startswith("//!"):
                    continue
            else:
                if line.lstrip().startswith("```"):
                    in_fence = not in_fence
                    continue
                if in_fence:
                    continue
            # Allow documented removal notes that explicitly name `PROGRESS.md` as removed.
            if "`PROGRESS.md`" in line and ("removed" in line.lower() or "replaces" in line.lower()):
                continue

            for match in BACKTICK_RE.finditer(line):
                tok = match.group(1).strip()
                if not _looks_like_repo_path(tok, in_crate_rs=is_rs):
                    continue
                if (root / tok).exists():
                    continue
                if crate_dir is not None and ((crate_dir / tok).exists() or (path.parent / tok).exists()):
                    continue
                if rel.parts[0] == "docs" and (path.parent / tok).exists():
                    continue
                findings.append(f"{rel_str}:{lineno}: referenced repository path '{tok}' does not exist")
    return findings


def check_notices_wrapper(root: Path) -> list[str]:
    """Check 5: THIRD_PARTY_NOTICES.md, third_party/licences/, Cargo.lock, and crate NOTICE.md."""
    _, errors = check_notices.check_notices(root, run_cargo=False)
    return errors


def check_issues_table(root: Path) -> list[str]:
    """Check 6: no row with 'Closed by' in an open table of docs/ISSUES.md."""
    issues_path = root / "docs/ISSUES.md"
    if not issues_path.is_file():
        return []
    text = issues_path.read_text(encoding="utf-8")
    return issues_tidy.find_closed_in_open_tables(text, label="docs/ISSUES.md")


def _resolve_crate_readme(root: Path, crate_dir: Path, workspace_readme: str | None) -> Path | None:
    manifest = crate_dir / "Cargo.toml"
    data = tomllib.loads(manifest.read_text(encoding="utf-8"))
    pkg = data.get("package", {})
    readme = pkg.get("readme")
    if readme is False:
        return None
    if isinstance(readme, dict) and readme.get("workspace") is True:
        if not workspace_readme:
            return None
        return (root / workspace_readme).resolve()
    if isinstance(readme, str):
        return (crate_dir / readme).resolve()
    default_readme = crate_dir / "README.md"
    return default_readme.resolve() if default_readme.is_file() else None


def check_crate_readme_links(root: Path) -> list[str]:
    """Check 7: each relative link in a README shipped by a published crate resolves from the crate folder."""
    findings: list[str] = []
    root_manifest = root / "Cargo.toml"
    workspace_readme: str | None = None
    if root_manifest.is_file():
        ws_pkg = tomllib.loads(root_manifest.read_text(encoding="utf-8")).get("workspace", {}).get("package", {})
        if isinstance(ws_pkg.get("readme"), str):
            workspace_readme = ws_pkg["readme"]

    crates_dir = root / "crates"
    if not crates_dir.is_dir():
        return findings

    for crate_dir in sorted(crates_dir.iterdir()):
        if not crate_dir.is_dir() or not check_notices.is_publishable(crate_dir):
            continue
        readme_path = _resolve_crate_readme(root, crate_dir, workspace_readme)
        if readme_path is None:
            continue
        crate_rel = crate_dir.relative_to(root).as_posix()
        if not readme_path.is_file():
            findings.append(
                f"{crate_rel}/Cargo.toml:1: configured readme '{readme_path}' does not exist"
            )
            continue

        try:
            readme_label = readme_path.relative_to(root.resolve()).as_posix()
        except ValueError:
            readme_label = str(readme_path)

        lines = readme_path.read_text(encoding="utf-8").splitlines()
        in_fence = False
        for lineno, line in enumerate(lines, 1):
            if line.lstrip().startswith("```"):
                in_fence = not in_fence
                continue
            if in_fence:
                continue

            targets: list[str] = []
            for match in MD_LINK_RE.finditer(line):
                targets.append(match.group(1))
            for match in HTML_LINK_RE.finditer(line):
                targets.append(match.group(1))

            for raw_target in targets:
                target = raw_target.strip().strip("<>")
                if not target or target.startswith(("#", "http://", "https://", "mailto:", "data:")):
                    continue
                clean = target.split("#", 1)[0].split("?", 1)[0]
                if not clean:
                    continue
                resolved = (crate_dir / clean).resolve()
                if not resolved.exists():
                    findings.append(
                        f"{readme_label}:{lineno}: relative link '{raw_target}' shipped by "
                        f"`{crate_dir.name}` does not resolve from {crate_rel}/"
                    )
    return findings


OUT_DIR_ENV_RE = re.compile(r"""\b(?:(?:core|std)::)?(?:option_)?env!\s*[\(\[\{]\s*"OUT_DIR"\s*(?:,|[\)\]\}])""")
MACRO_CALL_BEFORE_RE = re.compile(r"""\b(?:(?:core|std)::)?([A-Za-z_][A-Za-z0-9_]*)\s*!\s*$""")
INCLUDE_MACROS = {"include", "include_str", "include_bytes"}


def _strip_rust_comments(text: str) -> str:
    """Replace Rust line and nested block comments with spaces while preserving newlines."""
    out: list[str] = []
    i = 0
    n = len(text)
    while i < n:
        ch = text[i]
        # Skip raw string literals r#"..."# and normal string literals "..." without stripping inside them.
        if ch == "r" and i + 1 < n and text[i + 1] in ('"', "#"):
            j = i + 1
            while j < n and text[j] == "#":
                j += 1
            if j < n and text[j] == '"':
                hashes = "#" * (j - i - 1)
                end_tok = '"' + hashes
                end = text.find(end_tok, j + 1)
                if end == -1:
                    out.append(text[i:])
                    break
                end += len(end_tok)
                out.append(text[i:end])
                i = end
                continue
        if ch == '"':
            j = i + 1
            while j < n:
                if text[j] == "\\" and j + 1 < n:
                    j += 2
                    continue
                if text[j] == '"':
                    j += 1
                    break
                j += 1
            out.append(text[i:j])
            i = j
            continue
        if ch == "/" and i + 1 < n and text[i + 1] == "/":
            j = text.find("\n", i + 2)
            if j == -1:
                out.append(" " * (n - i))
                break
            out.append(" " * (j - i) + "\n")
            i = j + 1
            continue
        if ch == "/" and i + 1 < n and text[i + 1] == "*":
            depth = 1
            j = i + 2
            while j < n and depth > 0:
                if text[j] == "/" and j + 1 < n and text[j + 1] == "*":
                    depth += 1
                    out.append("  ")
                    j += 2
                elif text[j] == "*" and j + 1 < n and text[j + 1] == "/":
                    depth -= 1
                    out.append("  ")
                    j += 2
                elif text[j] == "\n":
                    out.append("\n")
                    j += 1
                else:
                    out.append(" ")
                    j += 1
            out.append("  ")
            i = j
            continue
        out.append(ch)
        i += 1
    return "".join(out)


def _enclosing_macros(text: str, pos: int) -> list[str]:
    """Return enclosing macro names (innermost first) around byte offset `pos`.

    Stops and inserts `""` when an enclosing delimiter is not a macro call.
    """
    pairs = {")": "(", "]": "[", "}": "{"}
    openers = {"(", "[", "{"}
    stack: list[int] = []
    i = 0
    while i < pos:
        ch = text[i]
        # Skip raw string literals r#"..."# (and byte raw strings br#"..."#).
        if ch == "r" and i + 1 < pos and text[i + 1] in ('"', "#"):
            j = i + 1
            while j < pos and text[j] == "#":
                j += 1
            if j < pos and text[j] == '"':
                end_tok = '"' + "#" * (j - i - 1)
                end = text.find(end_tok, j + 1, pos)
                i = (end + len(end_tok)) if end != -1 else pos
                continue
        if ch == '"':
            i += 1
            while i < pos:
                if text[i] == "\\" and i + 1 < pos:
                    i += 2
                    continue
                if text[i] == '"':
                    i += 1
                    break
                i += 1
            continue
        # Skip character literals like '(' or '"' (not lifetimes like 'a).
        if ch == "'" and i + 2 < pos:
            if text[i + 1] == "\\" and i + 3 < pos:
                end = text.find("'", i + 3, min(pos, i + 12))
                if end != -1:
                    i = end + 1
                    continue
            elif text[i + 2] == "'":
                i += 3
                continue
        if ch in openers:
            stack.append(i)
        elif ch in pairs and stack and text[stack[-1]] == pairs[ch]:
            stack.pop()
        i += 1

    macros: list[str] = []
    for open_pos in reversed(stack):
        prefix = text[:open_pos]
        match = MACRO_CALL_BEFORE_RE.search(prefix)
        macros.append(match.group(1) if match else "")
    return macros


def check_out_dir_env(root: Path) -> list[str]:
    """Check 8: env!(\"OUT_DIR\") is permitted only inside include!, include_str!, or include_bytes!."""
    findings: list[str] = []
    for rel in list_tracked_files(root):
        if not rel.endswith(".rs"):
            continue
        path = root / rel
        if not path.is_file() or path.name.startswith("._"):
            continue
        try:
            raw = path.read_text(encoding="utf-8", errors="replace")
        except OSError:
            continue
        if "OUT_DIR" not in raw:
            continue
        stripped = _strip_rust_comments(raw)
        for match in OUT_DIR_ENV_RE.finditer(stripped):
            enclosing = _enclosing_macros(stripped, match.start())
            idx = 0
            while idx < len(enclosing) and enclosing[idx] == "concat":
                idx += 1
            if idx < len(enclosing) and enclosing[idx] in INCLUDE_MACROS:
                continue
            lineno = stripped.count("\n", 0, match.start()) + 1
            findings.append(
                f"{rel}:{lineno}: env!(\"OUT_DIR\") must be inside include!, include_str!, or include_bytes!; "
                "embed the generated data instead of the OUT_DIR path"
            )
    return findings


CHECKS = {
    "pandoc-version": check_pandoc_version,
    "old-name": check_old_name,
    "local-paths": check_local_paths,
    "doc-paths": check_doc_paths,
    "notices": check_notices_wrapper,
    "issues-table": check_issues_table,
    "crate-readme-links": check_crate_readme_links,
    "out-dir-env": check_out_dir_env,
}


def run_checks(root: Path, only: list[str] | None = None) -> dict[str, list[str]]:
    selected = only if only else list(CHECKS)
    return {name: CHECKS[name](root) for name in selected}


def _match_group(path: str, groups: dict[str, dict]) -> str | None:
    """Return the most specific baseline path group matching `path`, or None."""
    best: str | None = None
    for pattern in groups:
        if pattern.endswith("/"):
            matched = path.startswith(pattern)
        else:
            matched = path == pattern
        if matched and (best is None or len(pattern) > len(best)):
            best = pattern
    return best


def evaluate_with_baseline(
    results: dict[str, list[str]],
    baseline_data: dict,
    baseline_label: str = DEFAULT_BASELINE_REL,
) -> list[str]:
    """Compare check findings against exact per-group ratchet counts.

    Fails when:
    - Any finding falls outside a baselined group.
    - Any group has more findings than its baseline (prints every finding in that group).
    - Any group has fewer findings than its baseline (forces lowering the baseline in the same commit).
    - Any baseline entry has a non-positive count.
    """
    errors: list[str] = []
    checks_cfg: dict[str, dict[str, dict]] = baseline_data.get("checks", {})

    for check_name, findings in results.items():
        groups = checks_cfg.get(check_name, {})
        bucketed: dict[str, list[str]] = {group: [] for group in groups}
        unmatched: list[str] = []

        for finding in findings:
            rel_path = finding.split(":", 1)[0]
            group = _match_group(rel_path, groups)
            if group is None:
                unmatched.append(finding)
            else:
                bucketed[group].append(finding)

        for item in unmatched:
            errors.append(f"[{check_name}] {item}")

        for group, spec in sorted(groups.items()):
            expected = spec.get("count")
            owner = spec.get("owner", "unassigned")
            if not isinstance(expected, int) or expected <= 0:
                errors.append(
                    f"[{check_name}] {baseline_label}:1: baseline count for '{group}' must be a positive integer "
                    f"(remove clean groups instead of setting 0)"
                )
                continue
            actual_items = bucketed[group]
            actual = len(actual_items)
            if actual > expected:
                errors.append(
                    f"[{check_name}] {baseline_label}:1: baseline exceeded for '{group}' "
                    f"(owner {owner}): found {actual}, baseline is {expected}"
                )
                for item in actual_items:
                    errors.append(f"[{check_name}] {item}")
            elif actual < expected:
                errors.append(
                    f"[{check_name}] {baseline_label}:1: baseline stale for '{group}' "
                    f"(owner {owner}): found {actual}, baseline is {expected}; "
                    f"lower {baseline_label} in the same commit"
                )

    return errors


RUST_RULES = (
    "file-lines",
    "test-file-lines",
    "fn-lines",
    "flat-match",
    "allow-reason",
    "ignore-reason",
    "helper-copy",
    "test-assert",
    "format-string",
    "tool-reader",
    "layer-link",
    "unused-dep",
    "host-call",
)
FILE_LINES_LIMIT = 1000
TEST_FILE_LINES_LIMIT = 2000
FN_LINES_LIMIT = 200
FLAT_ARM_MAX_LINES = 3
SHAPE_MIN_BODY_LINES = 5
SHAPE_MIN_TOKENS = 60
REPO_CRATE = "(repo)"
LAYER_CHECK_SCRIPT = "tools/adr/check_crates.py"
FORMAT_LIST_FILES = (
    "crates/weavon-data/data/cold/cli_info_input_formats.txt",
    "crates/weavon-data/data/cold/cli_info_output_formats.txt",
)
NATIVE_FORMATS_FILE = "crates/weavon/src/formats.rs"
HOST_EXEMPT_CRATES = frozenset(
    {
        "weavon",
        "weavon-c",
        "weavon-cli",
        "weavon-harness",
        "weavon-lua",
        "weavon-server",
        "weavon-wasm",
        "weavon-wasm-filter",
    }
)
HOST_CALL_ALLOW = ("crates/weavon-core/src/context/", "crates/weavon-buildutil/")
TOOL_SCRIPT_SUFFIXES = {".py", ".sh", ".js", ".mjs", ".ts", ".rb", ".pl"}
TOOL_DATA_DIRS = {"fixtures", "data", "cases", "golden", "expected", "results", "inputs", "__pycache__", "node_modules"}
READER_SUFFIXES = {".py", ".sh", ".js", ".mjs", ".ts", ".rb", ".pl", ".md", ".yml", ".yaml", ".toml", ".rs", ".json"}
READER_MAX_BYTES = 3_000_000

_LEX_RE = re.compile(
    r"(?P<line>//[^\n]*)"
    r"|(?P<block>/\*)"
    r'|(?P<raw>(?<!\w)b?r(?P<hashes>#*)")'
    r'|(?P<str>(?<!\w)b?")'
    r"|(?P<chr>(?<!\w)b?'(?:\\(?:x[0-9A-Fa-f]{2}|u\{[0-9A-Fa-f_]+\}|.)|[^\\'\n])')"
)
_STR_END_RE = re.compile(r'(?:\\.|[^"\\])*"', re.S)
_NON_NEWLINE_RE = re.compile(r"[^\n]")
_BRACE_RE = re.compile(r"[{}]")
_SIGNATURE_TOKEN_RE = re.compile(r"[(\[{;)\]]")
_CALL_OR_BRACE_RE = re.compile(r"[(){}\[\],]")
_FN_RE = re.compile(r"(?<![\w$])fn\s+([A-Za-z_]\w*)")
_ATTR_START_RE = re.compile(r"#!?\[")
_CFG_RE = re.compile(r"#(?P<inner>!?)\[\s*cfg\s*\((?P<body>[^\]]*)\)\s*\]")
_TEST_WORD_RE = re.compile(r"\btest\b")
_NOT_TEST_RE = re.compile(r"\bnot\s*\(\s*test\b")
_MOD_TESTS_RE = re.compile(r"\bmod\s+tests\s*\{")
_MOD_DECL_RE = re.compile(r"\s*(?:pub(?:\([^)]*\))?\s+)?mod\s+(\w+)\s*;")
_TEST_ATTR_RE = re.compile(r"#\[\s*(?:\w+::)*test\s*\]")
_BETWEEN_ATTRS_RE = re.compile(r"(?:\s|#\[[^\]]*\])*(?:pub(?:\([^)]*\))?\s+)?(?:async\s+)?(?:unsafe\s+)?")
_ALLOW_RE = re.compile(r"#!?\[\s*allow\s*\((?P<body>[^\]]*?)\)\s*\]")
_IGNORE_RE = re.compile(r"#\[\s*ignore\s*\]")
_REASON_RE = re.compile(r"\breason\s*=")
_ASSERT_RE = re.compile(r"\bassert\w*|\bpanic!|\bunwrap(?:_err)?\s*\(|\bexpect(?:_err)?\s*\(|\?|\bmatches!|\bunreachable!")
_CALLEE_RE = re.compile(r"\b([A-Za-z_]\w*)\s*!?\s*[(\[{]")
_MACRO_RULES_RE = re.compile(r"macro_rules!\s*(\w+)\s*\{")
_SHAPE_TOKEN_RE = re.compile(r'"[^"]*"|[A-Za-z_]\w*|\d[\w.]*|::|->|=>|\S')
_RUST_KEYWORDS = frozenset(
    "as break const continue else enum false fn for if impl in let loop match mut pub ref return self Self "
    "struct true type use where while Some None Ok Err".split()
)
_HOST_CALL_RE = re.compile(r"\bstd\s*::\s*(?:fs|env|process)\b|\bstd\s*::\s*\{[^}]*\b(?:fs|env|process)\b[^}]*\}")
_BOX_ERROR_RE = re.compile(r"\b(?:struct|type)\s+BoxError\b")
_ESCAPE_NAME_RE = re.compile(r"escape|esc\b|esc_")
_MARKUP_ENTITY_RE = re.compile(r"&amp;|&lt;")
_FORMAT_ARRAY_RE = re.compile(r"const\s+NATIVE_(?:READERS|WRITERS)\b[^=]*=\s*&\[(?P<body>.*?)\];", re.S)
_FORMAT_FOLLOW_RE = re.compile(r'\s*(?:==|!=|(?:\|\s*"[^"\n]*"\s*)*=>)')
_WORD_RE = re.compile(r"[\w.\-/]+")
_HELPER_FAMILIES = (
    ("app-err", re.compile(r"app_err")),
    ("stringify", re.compile(r"stringify")),
    ("percent-encode", re.compile(r"(?:percent|pct)_?enc|url_?encode")),
    ("slug", re.compile(r"slug|auto_id")),
)


class Literal(NamedTuple):
    start: int
    end: int
    value: str


class TestItems(NamedTuple):
    ranges: list[tuple[int, int]]
    whole_file: bool
    child_modules: list[str]


class FnSpan(NamedTuple):
    name: str
    start: int
    open: int
    close: int


Hit = tuple[str, str]
Findings = dict[str, "list[Hit] | None"]


def _block_comment_end(text: str, start: int) -> int:
    depth = 1
    pos = start + 2
    while depth:
        close = text.find("*/", pos)
        if close < 0:
            return len(text)
        nested = text.find("/*", pos)
        if 0 <= nested < close:
            depth += 1
            pos = nested + 2
        else:
            depth -= 1
            pos = close + 2
    return pos


def _blank(segment: str, quotes: tuple[int, int | None] | None = None) -> str:
    chars = list(_NON_NEWLINE_RE.sub(" ", segment))
    if quotes is not None:
        chars[quotes[0]] = '"'
        if quotes[1] is not None:
            chars[quotes[1]] = '"'
    return "".join(chars)


def mask_rust(text: str) -> tuple[str, list[Literal]]:
    pieces: list[str] = []
    literals: list[Literal] = []
    last = 0
    pos = 0
    while True:
        match = _LEX_RE.search(text, pos)
        if match is None:
            break
        start = match.start()
        if match.group("line") is not None:
            end = match.end()
            blanked = _blank(text[start:end])
        elif match.group("block") is not None:
            end = _block_comment_end(text, start)
            blanked = _blank(text[start:end])
        elif match.group("raw") is not None:
            closer = '"' + match.group("hashes")
            found = text.find(closer, match.end())
            end = len(text) if found < 0 else found + len(closer)
            inner_end = len(text) if found < 0 else found
            literals.append(Literal(start, end, text[match.end() : inner_end]))
            blanked = _blank(text[start:end], (match.end() - 1 - start, None if found < 0 else found - start))
        elif match.group("str") is not None:
            closing = _STR_END_RE.match(text, match.end())
            end = len(text) if closing is None else closing.end()
            literals.append(Literal(start, end, text[match.end() : end - 1 if closing else end]))
            blanked = _blank(text[start:end], (match.end() - 1 - start, end - 1 - start if closing else None))
        else:
            end = match.end()
            blanked = _blank(text[start:end])
        pieces.append(text[last:start])
        pieces.append(blanked)
        last = pos = end
    pieces.append(text[last:])
    return "".join(pieces), literals


def match_braces(masked: str) -> dict[int, int]:
    closing: dict[int, int] = {}
    stack: list[int] = []
    for match in _BRACE_RE.finditer(masked):
        if match.group() == "{":
            stack.append(match.start())
        elif stack:
            closing[stack.pop()] = match.start()
    return closing


def _skip_attributes(masked: str, pos: int) -> int:
    while True:
        while pos < len(masked) and masked[pos].isspace():
            pos += 1
        match = _ATTR_START_RE.match(masked, pos)
        if match is None:
            return pos
        depth = 1
        pos = match.end()
        while pos < len(masked) and depth:
            depth += {"[": 1, "]": -1}.get(masked[pos], 0)
            pos += 1


def _item_end(masked: str, braces: dict[int, int], pos: int) -> int:
    depth = 0
    for match in _SIGNATURE_TOKEN_RE.finditer(masked, _skip_attributes(masked, pos)):
        char = match.group()
        if char in "([":
            depth += 1
        elif char in ")]":
            depth -= 1
        elif depth <= 0 and char == ";":
            return match.end()
        elif depth <= 0 and char == "{":
            return braces.get(match.start(), len(masked) - 1) + 1
    return len(masked)


def find_test_items(masked: str, braces: dict[int, int]) -> TestItems:
    ranges: list[tuple[int, int]] = []
    whole_file = False
    child_modules: list[str] = []
    for match in _CFG_RE.finditer(masked):
        body = match.group("body")
        if not _TEST_WORD_RE.search(body) or _NOT_TEST_RE.search(body):
            continue
        if match.group("inner"):
            whole_file = True
            continue
        item_start = _skip_attributes(masked, match.end())
        ranges.append((match.start(), _item_end(masked, braces, match.end())))
        declared = _MOD_DECL_RE.match(masked, item_start)
        if declared:
            child_modules.append(declared.group(1))
    for match in _MOD_TESTS_RE.finditer(masked):
        brace = match.end() - 1
        ranges.append((match.start(), braces.get(brace, len(masked) - 1) + 1))
    return TestItems(merge_ranges(ranges), whole_file, child_modules)


def merge_ranges(ranges: list[tuple[int, int]]) -> list[tuple[int, int]]:
    merged: list[tuple[int, int]] = []
    for start, end in sorted(ranges):
        if merged and start <= merged[-1][1]:
            merged[-1] = (merged[-1][0], max(merged[-1][1], end))
        else:
            merged.append((start, end))
    return merged


def is_test_path(rel: str) -> bool:
    parts = rel.split("/")[2:]
    name = parts[-1]
    return any(part in ("tests", "benches") for part in parts[:-1]) or name == "tests.rs" or name.endswith("_tests.rs")


class RustFile:
    def __init__(self, root: Path, rel: str) -> None:
        self.rel = rel
        self.crate = rel.split("/")[1]
        self.text = (root / rel).read_text(encoding="utf-8", errors="replace")
        self.masked, self.literals = mask_rust(self.text)
        self.newlines = [match.start() for match in re.finditer("\n", self.text)]
        self.total_lines = self.text.count("\n") + (0 if not self.text or self.text.endswith("\n") else 1)
        self.braces = match_braces(self.masked)
        items = find_test_items(self.masked, self.braces)
        self.test_modules = items.child_modules
        self.test_file = items.whole_file or is_test_path(rel)
        self.test_ranges = items.ranges
        self._range_starts = [start for start, _ in items.ranges]

    def line_of(self, offset: int) -> int:
        return bisect_left(self.newlines, offset) + 1

    def in_test(self, offset: int) -> bool:
        if self.test_file:
            return True
        index = bisect_right(self._range_starts, offset) - 1
        return index >= 0 and offset < self.test_ranges[index][1]

    @cached_property
    def test_lines(self) -> int:
        if self.test_file:
            return self.total_lines
        return sum(self.line_of(max(start, end - 1)) - self.line_of(start) + 1 for start, end in self.test_ranges)

    @cached_property
    def functions(self) -> list[FnSpan]:
        spans: list[FnSpan] = []
        for match in _FN_RE.finditer(self.masked):
            depth = 0
            for token in _SIGNATURE_TOKEN_RE.finditer(self.masked, match.end()):
                char = token.group()
                if char in "([":
                    depth += 1
                elif char in ")]":
                    depth -= 1
                elif depth <= 0 and char == ";":
                    break
                elif depth <= 0 and char == "{":
                    close = self.braces.get(token.start())
                    if close is not None:
                        spans.append(FnSpan(match.group(1), match.start(), token.start(), close))
                    break
        return spans

    def fn_lines(self, span: FnSpan) -> int:
        return self.line_of(span.close) - self.line_of(span.start) + 1


def rust_paths(root: Path) -> list[str]:
    return [
        rel
        for rel in list_tracked_files(root)
        if rel.startswith("crates/") and rel.endswith(".rs") and rel.count("/") >= 2 and "/fuzz/" not in rel
        and not Path(rel).name.startswith("._")
    ]


def _module_files(rel: str, child: str, known: set[str]) -> set[str]:
    directory = rel.rsplit("/", 1)[0]
    stem = Path(rel).stem
    base = directory if stem in ("mod", "lib", "main") else f"{directory}/{stem}"
    found = {path for path in (f"{base}/{child}.rs", f"{base}/{child}/mod.rs") if path in known}
    for path in list(found):
        if path.endswith("/mod.rs"):
            found |= {other for other in known if other.startswith(path[: -len("mod.rs")])}
    return found


class RustTree:
    def __init__(self, root: Path) -> None:
        self.root = root
        self.files = [RustFile(root, rel) for rel in rust_paths(root)]
        known = {file.rel for file in self.files}
        by_rel = {file.rel: file for file in self.files}
        for file in self.files:
            for child in file.test_modules:
                for path in _module_files(file.rel, child, known):
                    by_rel[path].test_file = True

    @cached_property
    def asserting_names(self) -> dict[str, set[str]]:
        bodies: dict[str, dict[str, set[str]]] = {}
        asserting: dict[str, set[str]] = {}
        for file in self.files:
            crate_bodies = bodies.setdefault(file.crate, {})
            crate_asserting = asserting.setdefault(file.crate, set())
            pieces = [(span.name, file.masked[span.open : span.close]) for span in file.functions]
            for macro in _MACRO_RULES_RE.finditer(file.masked):
                close = file.braces.get(macro.end() - 1)
                if close is not None:
                    pieces.append((macro.group(1), file.masked[macro.end() : close]))
            for name, body in pieces:
                crate_bodies.setdefault(name, set()).update(_CALLEE_RE.findall(body))
                if _ASSERT_RE.search(body):
                    crate_asserting.add(name)
        for crate, names in asserting.items():
            changed = True
            while changed:
                changed = False
                for name, called in bodies[crate].items():
                    if name not in names and called & names:
                        names.add(name)
                        changed = True
        return asserting

    @cached_property
    def format_names(self) -> frozenset[str]:
        names: set[str] = set()
        for rel in FORMAT_LIST_FILES:
            path = self.root / rel
            if path.is_file():
                names.update(line.strip() for line in path.read_text(encoding="utf-8").splitlines() if line.strip())
        path = self.root / NATIVE_FORMATS_FILE
        if path.is_file():
            for array in _FORMAT_ARRAY_RE.finditer(path.read_text(encoding="utf-8")):
                names.update(re.findall(r'"([^"]+)"', array.group("body")))
        return frozenset(names)


def _single_call(expr: str) -> bool:
    match = re.match(r"[\w:.]+!?\s*\(", expr)
    if match is None:
        return False
    depth = 1
    for index in range(match.end(), len(expr)):
        depth += {"(": 1, ")": -1}.get(expr[index], 0)
        if depth == 0:
            return expr[index + 1 :].strip() in ("", "?")
    return False


def _arm_expressions(masked: str, braces: dict[int, int], start: int, end: int) -> list[str]:
    arms: list[str] = []
    pos = start
    while True:
        arrow = masked.find("=>", pos, end)
        if arrow < 0:
            return arms
        first = arrow + 2
        while first < end and masked[first].isspace():
            first += 1
        if first < end and masked[first] == "{":
            expr_end = braces.get(first, end - 1) + 1
            pos = expr_end
        else:
            depth = 0
            expr_end = end
            for token in _CALL_OR_BRACE_RE.finditer(masked, first, end):
                char = token.group()
                if char in "([{":
                    depth += 1
                elif char in ")]}":
                    depth -= 1
                elif depth == 0:
                    expr_end = token.start()
                    break
            pos = expr_end + 1
        arms.append(masked[first:expr_end].strip())


def _arm_is_flat(expr: str) -> bool:
    if expr.count("\n") + 1 <= FLAT_ARM_MAX_LINES:
        return True
    inner = expr[1:-1].strip() if expr.startswith("{") and expr.endswith("}") else expr
    return _single_call(inner)


def is_flat_match(file: RustFile, span: FnSpan) -> bool:
    masked = file.masked
    first = span.open + 1
    while masked[first].isspace():
        first += 1
    if not re.match(r"match\b", masked[first : span.close]):
        return False
    brace = masked.find("{", first, span.close)
    close = file.braces.get(brace)
    if brace < 0 or close is None or masked[close + 1 : span.close].strip():
        return False
    arms = _arm_expressions(masked, file.braces, brace + 1, close)
    return bool(arms) and all(_arm_is_flat(arm) for arm in arms)


def rule_file_lines(tree: RustTree) -> list[Hit]:
    hits: list[Hit] = []
    for file in tree.files:
        if file.test_file or "/data/" in file.rel or "@generated" in file.text.split("\n", 1)[0]:
            continue
        lines = file.total_lines - file.test_lines
        if lines > FILE_LINES_LIMIT:
            hits.append((file.crate, f"{file.rel}:1: {lines} non-test lines, limit {FILE_LINES_LIMIT}"))
    return hits


def rule_test_file_lines(tree: RustTree) -> list[Hit]:
    return [
        (file.crate, f"{file.rel}:1: {file.test_lines} test lines, limit {TEST_FILE_LINES_LIMIT}")
        for file in tree.files
        if file.test_lines > TEST_FILE_LINES_LIMIT
    ]


def _long_functions(tree: RustTree, *, flat: bool) -> list[Hit]:
    hits: list[Hit] = []
    for file in tree.files:
        for span in file.functions:
            if file.in_test(span.start):
                continue
            lines = file.fn_lines(span)
            if lines > FN_LINES_LIMIT and is_flat_match(file, span) == flat:
                hits.append((file.crate, f"{file.rel}:{file.line_of(span.start)}: fn {span.name} has {lines} lines, limit {FN_LINES_LIMIT}"))
    return hits


def rule_fn_lines(tree: RustTree) -> list[Hit]:
    return _long_functions(tree, flat=False)


def rule_flat_match(tree: RustTree) -> list[Hit]:
    return _long_functions(tree, flat=True)


def rule_allow_reason(tree: RustTree) -> list[Hit]:
    return [
        (file.crate, f"{file.rel}:{file.line_of(match.start())}: allow attribute with no reason")
        for file in tree.files
        for match in _ALLOW_RE.finditer(file.masked)
        if not _REASON_RE.search(match.group("body")) and not file.in_test(match.start())
    ]


def rule_ignore_reason(tree: RustTree) -> list[Hit]:
    return [
        (file.crate, f"{file.rel}:{file.line_of(match.start())}: ignore attribute with no reason")
        for file in tree.files
        for match in _IGNORE_RE.finditer(file.masked)
    ]


def _shape_key(file: RustFile, span: FnSpan) -> tuple[str, ...] | None:
    if file.line_of(span.close) - file.line_of(span.open) + 1 < SHAPE_MIN_BODY_LINES:
        return None
    tokens = _SHAPE_TOKEN_RE.findall(file.masked[span.open : span.close + 1])
    if len(tokens) < SHAPE_MIN_TOKENS:
        return None
    return tuple(
        "LIT" if token[0] in "\"0123456789" else "ID" if (token[0].isalpha() or token[0] == "_") and token not in _RUST_KEYWORDS else token
        for token in tokens
    )


def rule_helper_copy(tree: RustTree) -> list[Hit]:
    by_name: dict[tuple[str, str], list[tuple[str, str, str]]] = {}
    by_shape: dict[tuple[str, ...], list[tuple[str, str, str]]] = {}
    for file in tree.files:
        if file.test_file:
            continue
        for match in _BOX_ERROR_RE.finditer(file.masked):
            if not file.in_test(match.start()):
                by_name.setdefault(("box-error", "BoxError"), []).append((file.crate, file.rel, f"{file.line_of(match.start())}: BoxError"))
        for span in file.functions:
            if file.in_test(span.start):
                continue
            where = (file.crate, file.rel, f"{file.line_of(span.start)}: fn {span.name}")
            family = next((name for name, pattern in _HELPER_FAMILIES if pattern.search(span.name)), None)
            if family is None and _ESCAPE_NAME_RE.search(span.name) and _MARKUP_ENTITY_RE.search(file.text[span.open : span.close]):
                family = "markup-escape"
            if family:
                by_name.setdefault((family, span.name), []).append(where)
            key = _shape_key(file, span)
            if key is not None:
                by_shape.setdefault(key, []).append(where)
    found: dict[tuple[str, str], str] = {}
    for kind, groups in (("same name", by_name.values()), ("same body shape", by_shape.values())):
        for group in groups:
            if len({crate for crate, _, _ in group}) > 1:
                for crate, rel, detail in group:
                    found.setdefault((crate, f"{rel}:{detail} ({kind})"), "")
    return sorted(found)


def rule_test_assert(tree: RustTree) -> list[Hit]:
    hits: list[Hit] = []
    for file in tree.files:
        by_start = {span.start: span for span in file.functions}
        asserting = tree.asserting_names.get(file.crate, set())
        for attr in _TEST_ATTR_RE.finditer(file.masked):
            declared = _FN_RE.search(file.masked, attr.end())
            if declared is None or not _BETWEEN_ATTRS_RE.fullmatch(file.masked, attr.end(), declared.start()):
                continue
            span = by_start.get(declared.start())
            if span is None:
                continue
            body = file.masked[span.open : span.close]
            attributes = file.masked[attr.start() : declared.start()]
            if "should_panic" in attributes or _ASSERT_RE.search(body) or asserting & set(_CALLEE_RE.findall(body)):
                continue
            hits.append((file.crate, f"{file.rel}:{file.line_of(span.start)}: test {span.name} has no assertion"))
    return hits


def rule_format_string(tree: RustTree) -> list[Hit]:
    names = tree.format_names
    hits: list[Hit] = []
    for file in tree.files:
        if file.test_file:
            continue
        for literal in file.literals:
            if literal.value not in names or file.in_test(literal.start):
                continue
            before = file.masked[max(0, literal.start - 4) : literal.start].rstrip()
            if before.endswith(("==", "!=")) or _FORMAT_FOLLOW_RE.match(file.masked, literal.end):
                hits.append((file.crate, f'{file.rel}:{file.line_of(literal.start)}: format name "{literal.value}" compared as a string'))
    return hits


def rule_host_call(tree: RustTree) -> list[Hit]:
    hits: list[Hit] = []
    for file in tree.files:
        if file.crate in HOST_EXEMPT_CRATES or file.test_file or file.rel.endswith("/build.rs") or "/examples/" in file.rel:
            continue
        if any(file.rel.startswith(prefix) for prefix in HOST_CALL_ALLOW):
            continue
        lines = {file.line_of(match.start()) for match in _HOST_CALL_RE.finditer(file.masked) if not file.in_test(match.start())}
        hits.extend((file.crate, f"{file.rel}:{line}: direct std host call in a crate of layers 0 to 2") for line in sorted(lines))
    return hits


def parse_machete(output: str) -> list[Hit]:
    hits: list[Hit] = []
    crate = REPO_CRATE
    for line in output.splitlines():
        if " -- " in line and not line.startswith("\t"):
            crate = line.split(" -- ", 1)[0].strip()
        elif line.startswith("\t") and line.strip():
            hits.append((crate, f"crates/{crate}/Cargo.toml:1: unused dependency {line.strip()}"))
    return hits


def _crate_dependency_keys(manifest: dict) -> list[str]:
    tables = [manifest.get("dependencies", {}), manifest.get("build-dependencies", {})]
    for target in manifest.get("target", {}).values():
        tables += [target.get("dependencies", {}), target.get("build-dependencies", {})]
    return [key for table in tables for key in table]


def rule_unused_dep(tree: RustTree) -> list[Hit]:
    machete = shutil.which("cargo-machete")
    if machete:
        proc = subprocess.run([machete, str(tree.root)], capture_output=True, text=True, check=False)
        return parse_machete(proc.stdout)
    corpus: dict[str, list[str]] = {}
    for file in tree.files:
        corpus.setdefault(file.crate, []).append(file.masked)
    hits: list[Hit] = []
    for manifest_path in sorted((tree.root / "crates").glob("*/Cargo.toml")):
        crate = manifest_path.parent.name
        manifest = tomllib.loads(manifest_path.read_text(encoding="utf-8"))
        features = json.dumps(manifest.get("features", {}))
        code = "\n".join(corpus.get(crate, []))
        for key in _crate_dependency_keys(manifest):
            in_features = f"dep:{key}" in features or f'"{key}/' in features or f'"{key}?/' in features
            if not in_features and not re.search(rf"\b{re.escape(key.replace('-', '_'))}\b", code):
                hits.append((crate, f"crates/{crate}/Cargo.toml:1: unused dependency {key}"))
    return hits


def rule_layer_link(tree: RustTree) -> list[Hit] | None:
    script = tree.root / LAYER_CHECK_SCRIPT
    if not script.is_file():
        return None
    proc = subprocess.run([sys.executable, str(script)], cwd=tree.root, capture_output=True, text=True, check=False)
    if proc.returncode == 0:
        return []
    lines = [line for line in (proc.stdout + proc.stderr).splitlines() if line.strip()]
    return [(REPO_CRATE, line) for line in lines] or [(REPO_CRATE, f"{LAYER_CHECK_SCRIPT} failed")]


def _is_tool_script(rel: str, executable: bool) -> bool:
    parts = rel.split("/")
    if parts[0] == "crates":
        if len(parts) < 4 or parts[2] != "tools":
            return False
        inside = parts[3:]
    elif parts[0] == "tools":
        inside = parts[1:]
    else:
        return False
    name = inside[-1]
    if any(part in TOOL_DATA_DIRS or part == "tests" for part in inside[:-1]) or name.startswith(("._", "test_")):
        return False
    if name in ("__init__.py", "conftest.py") or name.endswith("_test.py"):
        return False
    return Path(name).suffix in TOOL_SCRIPT_SUFFIXES or (executable and "." not in name)


def rule_tool_reader(tree: RustTree) -> list[Hit]:
    root = tree.root
    candidates: list[str] = []
    index: dict[str, set[str]] = {}
    for rel in list_tracked_files(root):
        path = root / rel
        if not path.is_file():
            continue
        if _is_tool_script(rel, os.access(path, os.X_OK)):
            candidates.append(rel)
        if path.suffix not in READER_SUFFIXES or path.name.startswith("._") or path.stat().st_size > READER_MAX_BYTES:
            continue
        for word in set(_WORD_RE.findall(path.read_text(encoding="utf-8", errors="replace"))):
            index.setdefault(word, set()).add(rel)
            index.setdefault(word.rsplit("/", 1)[-1], set()).add(rel)
    hits: list[Hit] = []
    for rel in candidates:
        name = rel.rsplit("/", 1)[-1]
        readers = index.get(name, set()) | index.get(rel, set())
        if name.endswith(".py") and len(name) > 6:
            readers |= {other for other in index.get(name[:-3], set()) if other.endswith(".py")}
        if not readers - {rel}:
            crate = rel.split("/")[1] if rel.startswith("crates/") else REPO_CRATE
            hits.append((crate, f"{rel}:1: no test, script, README or workflow names this tool"))
    return hits


RULE_FUNCTIONS = {
    "file-lines": rule_file_lines,
    "test-file-lines": rule_test_file_lines,
    "fn-lines": rule_fn_lines,
    "flat-match": rule_flat_match,
    "allow-reason": rule_allow_reason,
    "ignore-reason": rule_ignore_reason,
    "helper-copy": rule_helper_copy,
    "test-assert": rule_test_assert,
    "format-string": rule_format_string,
    "tool-reader": rule_tool_reader,
    "layer-link": rule_layer_link,
    "unused-dep": rule_unused_dep,
    "host-call": rule_host_call,
}


def collect_findings(root: Path, rules: list[str]) -> Findings:
    tree = RustTree(root)
    return {rule: RULE_FUNCTIONS[rule](tree) for rule in RUST_RULES if rule in rules}


def count_by_crate(hits: list[Hit]) -> Counter[str]:
    return Counter(crate for crate, _ in hits)


def format_counts(findings: Findings, crates: list[str] | None) -> list[str]:
    lines: list[str] = []
    total = 0
    for rule, hits in findings.items():
        if hits is None:
            lines.append(f"{rule} * not-wired")
            continue
        counts = count_by_crate(hits)
        shown = sorted(crates) if crates else sorted(counts)
        subtotal = 0
        for crate in shown:
            lines.append(f"{rule} {crate} {counts.get(crate, 0)}")
            subtotal += counts.get(crate, 0)
        lines.append(f"{rule} * {subtotal}")
        total += subtotal
    lines.append(f"total {total}")
    return lines


def filter_crates(findings: Findings, crates: list[str] | None) -> Findings:
    if not crates:
        return findings
    return {
        rule: None if hits is None else [hit for hit in hits if hit[0] in crates] for rule, hits in findings.items()
    }


def evaluate_counts(findings: Findings, baseline_data: dict, baseline_label: str = DEFAULT_BASELINE_REL) -> tuple[list[str], int]:
    errors: list[str] = []
    lowerable = 0
    configured: dict[str, dict[str, int]] = baseline_data.get("counts", {})
    for rule, hits in findings.items():
        if hits is None:
            continue
        limits = configured.get(rule, {})
        actual = count_by_crate(hits)
        for crate in sorted(set(actual) | set(limits)):
            found, allowed = actual.get(crate, 0), limits.get(crate, 0)
            if found > allowed:
                errors.append(f"[{rule}] {baseline_label}:1: count for '{crate}' is {found}, baseline is {allowed}")
                errors.extend(f"[{rule}] {text}" for owner, text in hits if owner == crate)
            elif found < allowed:
                lowerable += 1
    return errors, lowerable


def tighten_baseline(results: dict[str, list[str]], findings: Findings, data: dict) -> list[str]:
    changes: list[str] = []
    checks: dict[str, dict[str, dict]] = data.setdefault("checks", {})
    for name, items in results.items():
        groups = checks.get(name, {})
        for group in list(groups):
            actual = sum(1 for item in items if _match_group(item.split(":", 1)[0], groups) == group)
            if actual < groups[group]["count"]:
                changes.append(f"checks {name} {group}: {groups[group]['count']} -> {actual}")
                if actual:
                    groups[group]["count"] = actual
                else:
                    del groups[group]
    counts: dict[str, dict[str, int]] = data.setdefault("counts", {})
    for rule, hits in findings.items():
        if hits is None:
            continue
        actual = count_by_crate(hits)
        if rule not in counts:
            counts[rule] = dict(sorted(actual.items()))
            changes.append(f"counts {rule}: first values, {sum(actual.values())} in {len(actual)} crates")
            continue
        for crate in list(counts[rule]):
            if actual.get(crate, 0) < counts[rule][crate]:
                changes.append(f"counts {rule} {crate}: {counts[rule][crate]} -> {actual.get(crate, 0)}")
                if actual.get(crate, 0):
                    counts[rule][crate] = actual[crate]
                else:
                    del counts[rule][crate]
    return changes


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--root", type=Path, default=ROOT, help="Repository root directory")
    parser.add_argument(
        "--only",
        action="append",
        choices=list(CHECKS),
        help="Run only the named check (repeatable)",
    )
    parser.add_argument(
        "--baseline",
        type=Path,
        default=None,
        help=f"Baseline JSON file for owned ratchet counts (defaults to <root>/{DEFAULT_BASELINE_REL} if present)",
    )
    parser.add_argument(
        "--no-baseline",
        action="store_true",
        help="Ignore the ratchet baseline and fail on every raw finding",
    )
    parser.add_argument("--count", action="store_true", help="Print the count of each cleanup rule and exit")
    parser.add_argument(
        "--rule",
        action="append",
        choices=RUST_RULES,
        help="Limit the counts to the named cleanup rule (repeatable)",
    )
    parser.add_argument("--crate", action="append", help="Limit the counts to the named crate (repeatable)")
    parser.add_argument(
        "--tighten",
        action="store_true",
        help="Lower each baseline value to the current count and write the baseline file",
    )
    args = parser.parse_args(argv)

    root = args.root.resolve()
    if args.tighten and (args.count or args.no_baseline):
        parser.error("--tighten cannot run with --count or --no-baseline")
    if args.count:
        findings = filter_crates(collect_findings(root, args.rule or list(RUST_RULES)), args.crate)
        print("\n".join(format_counts(findings, args.crate)))
        return 0

    run_old = bool(args.only) or not args.rule
    run_rules = bool(args.rule) or not args.only
    results = run_checks(root, only=args.only) if run_old else {}
    findings = collect_findings(root, args.rule or list(RUST_RULES)) if run_rules else {}
    findings = filter_crates(findings, args.crate)

    baseline_path: Path | None = None
    if not args.no_baseline:
        candidate = args.baseline.resolve() if args.baseline else (root / DEFAULT_BASELINE_REL)
        if candidate.is_file():
            baseline_path = candidate
        elif args.baseline is not None or args.tighten:
            print(f"repo-hygiene: baseline file not found: {candidate}", file=sys.stderr)
            return 2

    if args.tighten:
        baseline_data = json.loads(baseline_path.read_text(encoding="utf-8"))
        changes = tighten_baseline(results, findings, baseline_data)
        baseline_path.write_text(json.dumps(baseline_data, indent=2) + "\n", encoding="utf-8")
        print("\n".join(changes) if changes else "repo-hygiene: baseline already tight")
        return 0

    if baseline_path is not None:
        baseline_data = json.loads(baseline_path.read_text(encoding="utf-8"))
        try:
            label = baseline_path.relative_to(root).as_posix()
        except ValueError:
            label = str(baseline_path)
        errors = evaluate_with_baseline(results, baseline_data, baseline_label=label)
        count_errors, lowerable = evaluate_counts(findings, baseline_data, baseline_label=label)
        errors += count_errors
        if errors:
            for item in errors:
                print(item, file=sys.stderr)
            print(f"repo-hygiene: {len(errors)} error(s) against baseline {label}", file=sys.stderr)
            return 1
        ratcheted = sum(
            spec["count"]
            for name in results
            for spec in baseline_data.get("checks", {}).get(name, {}).values()
        ) + sum(sum(baseline_data.get("counts", {}).get(rule, {}).values()) for rule in findings)
        suffix = f"; {lowerable} count baselines can be lowered with --tighten" if lowerable else ""
        print(f"repo-hygiene: ok ({len(results) + len(findings)} checks passed; {ratcheted} owned baseline hits ratcheted{suffix})")
        return 0

    total = 0
    for name, items in results.items():
        for item in items:
            print(f"[{name}] {item}", file=sys.stderr)
            total += 1
    for rule, hits in findings.items():
        for _, text in hits or []:
            print(f"[{rule}] {text}", file=sys.stderr)
            total += 1
    failing = sum(1 for items in results.values() if items) + sum(1 for hits in findings.values() if hits)
    if total:
        print(f"repo-hygiene: {total} finding(s) across {failing} check(s)", file=sys.stderr)
        return 1
    print(f"repo-hygiene: ok ({len(results) + len(findings)} checks passed)")
    return 0


if __name__ == "__main__":
    sys.exit(main())

"""Find checks that the working tree makes weaker than a base revision.

A check gets weaker when a change adds an ignore mark, a skip condition, an
exclusion entry, or raises a baseline number. Each such addition must carry
a register id (`LIM-<n>`) or an issue id (`I-<AREA>-<n>`, `issue #<n>`,
`issues/<n>`) in the same line or entry. Without an id, the weaker check has
no record, and this check fails.

Marks compare as counts per file and kind: an edit of an existing mark (for
example a new reason text) keeps the count and passes. When the count of a
file goes up, each mark line of the working tree that the base does not have
must carry an id.
"""

from __future__ import annotations

import json
import re
import subprocess
from collections import Counter
from dataclasses import dataclass
from pathlib import Path
from typing import Callable

ID_RE = re.compile(r"\bLIM-\d+\b|\bI-[A-Z][A-Z0-9]*-\d+\b|\bissues?/\d+\b|\b[Ii]ssue #\d+\b")
ENTRY_LINES = 4


@dataclass(frozen=True)
class MarkKind:
    """A kind of line that turns a check off, found with `git grep -P`."""

    name: str
    pathspec: str
    pattern: str
    # A line that matches `pattern` is a mark only when its entry (the line and
    # the next ENTRY_LINES - 1 lines) also matches `confirm` from its start.
    confirm: str = ""


MARK_KINDS = (
    MarkKind("ignore", "*.rs", r"#\[\s*ignore\b|cfg_attr\(.*\bignore\b"),
    MarkKind("skip", "*.rs", r"\bif\s+!?\s*cfg!\(", confirm=r"^[^{]*\{\s*(continue|return)\b"),
    MarkKind("skip", "*.py", r"@unittest\.skip|\bskipTest\(|pytest\.mark\.skip|\bpytest\.skip\("),
    MarkKind("skip", ".github/workflows/*.yml", r"continue-on-error:\s*true|\|\|\s*true\b|^\s*if:\s*false\b"),
)


@dataclass(frozen=True)
class Number:
    """A baseline number. A higher value is a weaker check."""

    key: str
    value: int
    entry: str


@dataclass(frozen=True)
class NumberFile:
    """A file of baseline numbers. A file that the base does not have is a new gate."""

    path: str
    read: Callable[[str], list[Number]]
    # True when a key that the base does not have makes the check weaker (an
    # exclusion entry); False when a new key is a new gate (a size target).
    new_key_is_weaker: bool


def size_ledger_numbers(text: str) -> list[Number]:
    found: list[Number] = []
    inside = False
    for line in text.splitlines():
        if line.startswith("TARGET_BASELINES"):
            inside = True
            continue
        if inside and line.startswith("}"):
            break
        match = re.match(r'\s*"([^"]+)":\s*([\d_]+),', line) if inside else None
        if match:
            found.append(Number(match.group(1), int(match.group(2).replace("_", "")), line))
    return found


def hygiene_baseline_numbers(text: str) -> list[Number]:
    found: list[Number] = []
    for check, groups in json.loads(text).get("checks", {}).items():
        for group, spec in groups.items():
            found.append(Number(f"{check}:{group}", int(spec.get("count", 0)), json.dumps(spec)))
    return found


def exclusion_numbers(text: str) -> list[Number]:
    return [Number(item["id"], 1, json.dumps(item)) for item in json.loads(text).get("exclusions", [])]


NUMBER_FILES = (
    NumberFile("tools/measure/size_ledger.py", size_ledger_numbers, False),
    NumberFile("tools/repo-hygiene-baseline.json", hygiene_baseline_numbers, True),
    NumberFile("tools/pandoc-testsuite/exclusions.json", exclusion_numbers, True),
)


def git(root: Path, *argv: str) -> subprocess.CompletedProcess:
    return subprocess.run(["git", *argv], cwd=root, capture_output=True, text=True)


def resolve_base(root: Path, against: str) -> str:
    """The merge base with `against`. When HEAD is that merge base and the working
    tree is clean (a push to `against` itself), the first parent of HEAD."""
    head = git(root, "rev-parse", "HEAD")
    merge = git(root, "merge-base", "HEAD", against)
    if head.returncode != 0 or merge.returncode != 0:
        raise ValueError(f"cannot find the merge base of HEAD and {against}: {merge.stderr.strip()}")
    if merge.stdout.strip() != head.stdout.strip() or git(root, "status", "--porcelain").stdout.strip():
        return merge.stdout.strip()
    parent = git(root, "rev-parse", "HEAD^")
    if parent.returncode != 0:
        raise ValueError(f"HEAD is {against} and has no parent to compare with: {parent.stderr.strip()}")
    return parent.stdout.strip()


def grep_marks(root: Path, kind: MarkKind, revision: str | None) -> dict[str, list[tuple[int, str]]]:
    """Mark lines by file, as (line number, entry text); `revision` None is the working tree."""
    argv = ["grep", "-z", "-n", "-I", "-P", f"-A{ENTRY_LINES - 1}", "--no-color"]
    argv += ["-e", kind.pattern, revision] if revision else ["--untracked", "-e", kind.pattern]
    argv += ["--", kind.pathspec]
    proc = git(root, *argv)
    if proc.returncode not in (0, 1):
        raise ValueError(f"git {' '.join(argv)} failed: {proc.stderr.strip()}")
    prefix = f"{revision}:" if revision else ""
    lines: dict[str, dict[int, str]] = {}
    hits: dict[str, list[int]] = {}
    pattern = re.compile(kind.pattern)
    for raw in proc.stdout.splitlines():
        fields = raw.split("\0", 2)
        if len(fields) != 3 or not fields[0].startswith(prefix) or not fields[1].isdigit():
            continue
        path, number, text = fields[0][len(prefix):], int(fields[1]), fields[2]
        lines.setdefault(path, {})[number] = text
        if pattern.search(text):
            hits.setdefault(path, []).append(number)
    marks: dict[str, list[tuple[int, str]]] = {}
    for path, numbers in hits.items():
        for number in numbers:
            entry = "\n".join(lines[path].get(n, "") for n in range(number, number + ENTRY_LINES))
            if kind.confirm and not re.search(kind.confirm, entry):
                continue
            marks.setdefault(path, []).append((number, entry))
    return marks


def read_file(root: Path, path: str, revision: str | None) -> str | None:
    if revision is None:
        file = root / path
        return file.read_text(encoding="utf-8") if file.is_file() else None
    proc = git(root, "show", f"{revision}:{path}")
    return proc.stdout if proc.returncode == 0 else None


def weakened_marks(root: Path, base: str) -> list[str]:
    findings: list[str] = []
    for kind in MARK_KINDS:
        before = grep_marks(root, kind, base)
        after = grep_marks(root, kind, None)
        for path, marks in sorted(after.items()):
            old = before.get(path, [])
            if len(marks) <= len(old):
                continue
            old_lines = Counter(entry.splitlines()[0].strip() for _, entry in old)
            for number, entry in marks:
                first = entry.splitlines()[0].strip()
                if old_lines[first] > 0:
                    old_lines[first] -= 1
                    continue
                if not ID_RE.search(entry):
                    findings.append(f"{path}:{number}: new {kind.name} mark with no register or issue id: {first[:100]}")
    return findings


def weakened_numbers(root: Path, base: str) -> list[str]:
    findings: list[str] = []
    for spec in NUMBER_FILES:
        head_text = read_file(root, spec.path, None)
        if head_text is None:
            continue
        base_text = read_file(root, spec.path, base)
        if base_text is None:
            continue
        before = {n.key: n.value for n in spec.read(base_text)}
        for number in spec.read(head_text):
            if number.key not in before and not spec.new_key_is_weaker:
                continue
            old = before.get(number.key, 0)
            if number.value > old and not ID_RE.search(number.entry):
                findings.append(
                    f"{spec.path}:1: '{number.key}' got weaker ({old} to {number.value}) "
                    "with no register or issue id in its line or entry"
                )
    return findings


def check_weakened(root: Path, against: str = "origin/main") -> list[str]:
    base = resolve_base(root, against)
    return weakened_marks(root, base) + weakened_numbers(root, base)

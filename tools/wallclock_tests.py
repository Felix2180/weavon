#!/usr/bin/env python3
"""Find the Rust tests whose verdict depends on a wall-clock time.

A test like `assert!(started.elapsed() < Duration::from_secs(2))` passes on a
quiet machine and fails on a loaded one. The default gate must give the same
verdict on each machine, so a test asserts on a deterministic measure (steps,
a count, the output) instead. A real time limit stays only inside the block
`if std::env::var_os("WEAVON_TIMING").is_some() { ... }`. The `timing` profile
of scripts/gate.py sets the variable and runs the tests one at a time.

The scan:
1. Blank out comments and string contents in each `.rs` file under
   crates/*/src, crates/*/tests and crates/*/benches.
2. A function is time-asserting when an assertion (`assert!`, `assert_eq!`,
   `assert_ne!`, `debug_assert!`, or `panic!` in an `if`) reads a measured
   time: `.elapsed()`, `Instant::now`, `SystemTime::now`, or a local variable
   bound from one of them or from a function that returns a measured time.
3. A function is also time-asserting when it calls a time-asserting helper of
   the same file (for example `assert_within(elapsed, limit)`).
4. Each `#[test]` function that is time-asserting is a finding. An assertion
   inside the WEAVON_TIMING block does not count, and neither does a lower
   bound such as `started.elapsed() >= Duration::from_millis(900)`.

Usage: wallclock_tests.py [--root DIR] [--list]
Exit code: 0 when no test outside the timing profile asserts on a time, else 1.
"""

from __future__ import annotations

import argparse
import re
import sys
from dataclasses import dataclass
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent

TOKEN = re.compile(
    r'''\bb?r(?P<h>#{0,255})"[\s\S]*?"(?P=h)|"(?:\\[\s\S]|[^"\\])*"|(?:\bb)?'(?:\\.|[^'\\\n])'|//[^\n]*|/\*'''
)
BLOCK = re.compile(r"/\*|\*/")
FN = re.compile(r"\bfn\s+(?P<name>[A-Za-z_][A-Za-z0-9_]*)\s*(?:<[^>{;]*>)?\s*\(")
ASSERT = re.compile(r"\b(?:debug_)?assert(?:_eq|_ne)?!\s*[\(\[{]")
# A measured time: a clock read. A constant such as `Duration::from_secs(30)`
# compared with a configured value is not a measured time.
MEASURED = re.compile(r"\.elapsed\s*\(|\bInstant\s*::\s*now\b|\bSystemTime\s*::\s*now\b")
TIMING_ENV = "WEAVON_TIMING"
# The only accepted form of a real time limit: an assertion inside this block.
# The default gate does not set the variable; the `timing` profile sets it.
LOWER_BOUND = re.compile(r"\(\s*[A-Za-z_]\w*\s*\.elapsed\(\)\s*>=\s*(?:std::time::)?Duration::from_\w+\([\d_]+\)\s*,?[^<>]*\)")
GUARD_CONDITION = r'std::env::var_os\(\s*"WEAVON_TIMING"\s*\)\s*\.is_some\(\)'
TIMING_GUARD = re.compile(rf"\bif\s+{GUARD_CONDITION}\s*(?:&&[^{{]*)?\{{")


def strip_comments_and_strings(source: str) -> str:
    """Keeps the layout and the line numbers; comment and string bodies become spaces."""
    out: list[str] = []
    start = 0
    while token := TOKEN.search(source, start):
        out.append(source[start:token.start()])
        text = token.group()
        end = token.end()
        if text == "/*":
            depth = 1
            for mark in BLOCK.finditer(source, end):
                depth += 1 if mark.group() == "/*" else -1
                if depth == 0:
                    end = mark.end()
                    break
            else:
                end = len(source)
            text = source[token.start():end]
        if text.startswith("/"):
            out.append(re.sub(r"[^\n]", " ", text))
        elif text == f'"{TIMING_ENV}"':
            out.append(text)
        else:
            # A string or a character keeps its length, so offsets stay valid.
            out.append('"' + re.sub(r"[^\n]", " ", text[1:-1]) + '"')
        start = end
    out.append(source[start:])
    return "".join(out)


def matching(text: str, open_index: int) -> int:
    pairs = {"(": ")", "[": "]", "{": "}"}
    stack = [pairs[text[open_index]]]
    for index in range(open_index + 1, len(text)):
        char = text[index]
        if char in pairs:
            stack.append(pairs[char])
        elif stack and char == stack[-1]:
            stack.pop()
            if not stack:
                return index
    return len(text) - 1


@dataclass
class Function:
    name: str
    line: int
    params: str
    body: str
    attributes: str
    is_test: bool


def functions(code: str) -> list[Function]:
    found: list[Function] = []
    for match in FN.finditer(code):
        brace = code.find("{", match.end())
        semicolon = code.find(";", match.end())
        if brace < 0 or (0 <= semicolon < brace):
            continue
        end = matching(code, brace)
        # The attributes are the text between the previous item and this function.
        window = code[max(0, match.start() - 600): match.start()]
        attributes = window[max(window.rfind("}"), window.rfind(";"), window.rfind("{")) + 1:]
        is_test = re.search(r"#\[(?:tokio::)?test\b", attributes) is not None
        params = code[match.end() - 1: matching(code, match.end() - 1) + 1]
        found.append(Function(match.group("name"), code.count("\n", 0, match.start()) + 1,
                              params, code[brace:end + 1], attributes, is_test))
    return found


def time_bindings(body: str, duration_fns: set[str]) -> set[str]:
    """Local names bound to a measured time, also through other time names."""
    names: set[str] = set()
    lets = list(re.finditer(r"\blet\s+(?:mut\s+)?(\(?[A-Za-z_][\w,\s]*\)?)\s*(?::[^=]+)?=\s*([^;]+);", body))
    for _ in range(3):
        for match in lets:
            value = match.group(2)
            if not (
                MEASURED.search(value)
                or any(re.search(rf"\b{re.escape(fn)}\s*\(", value) for fn in duration_fns)
                or any(re.search(rf"\b{re.escape(name)}\b", value) for name in names)
            ):
                continue
            for name in re.findall(r"[A-Za-z_]\w*", match.group(1)):
                if name != "mut":
                    names.add(name)
    return names


def asserts_on_time(body: str, time_names: set[str], timed_calls: set[str]) -> bool:
    words = MEASURED.pattern
    if time_names:
        words += "|" + "|".join(rf"\b{re.escape(name)}\b" for name in sorted(time_names))
    reads_time = re.compile(words)
    guarded = [(m.end() - 1, matching(body, m.end() - 1)) for m in TIMING_GUARD.finditer(body)]
    for match in ASSERT.finditer(body):
        if any(start < match.start() < end for start, end in guarded):
            continue
        args = body[match.end() - 1: matching(body, match.end() - 1) + 1]
        # A lower bound after a real wait (`elapsed() >= limit`) holds on a
        # loaded machine too: a busy machine only makes the wait longer.
        if LOWER_BOUND.fullmatch(args):
            continue
        if reads_time.search(args):
            return True
    for match in re.finditer(r"\bif\s+([^{]+)\{", body):
        if re.match(GUARD_CONDITION, match.group(1)) or any(start < match.start() < end for start, end in guarded):
            continue
        block = body[match.end() - 1: matching(body, match.end() - 1) + 1]
        if reads_time.search(match.group(1)) and re.search(r"\bpanic!\s*\(", block):
            return True
    # A call of a time-asserting helper (a free function, not a method).
    return any(re.search(rf"(?<![.\w]){re.escape(name)}\s*\(", body) for name in timed_calls)


@dataclass(frozen=True)
class Finding:
    path: str
    line: int
    name: str


def scan_file(path: Path, rel: str) -> list[Finding]:
    code = strip_comments_and_strings(path.read_text(encoding="utf-8", errors="replace"))
    funcs = functions(code)
    # Functions that return a measured time, for example `fn time(f) -> Duration`.
    duration_fns = {f.name for f in funcs if MEASURED.search(f.body) and "Duration" in code[code.find(f.params):code.find(f.body)]}
    timed: set[str] = set()
    changed = True
    while changed:
        changed = False
        for f in funcs:
            if f.name in timed:
                continue
            names: set[str] = set()
            local_fns = set(duration_fns)
            if not f.is_test:
                # A helper such as `assert_within(elapsed: Duration, limit: Duration)`
                # or `grows_linearly(run: impl Fn(usize) -> Duration)`.
                for p in re.finditer(r"([A-Za-z_]\w*)\s*:\s*(?:std::time::)?(?:Duration|Instant)\b", f.params):
                    names.add(p.group(1))
                for p in re.finditer(r"([A-Za-z_]\w*)\s*:\s*(?:impl\s+|&\s*dyn\s+)?Fn(?:Mut|Once)?\s*\([^)]*\)\s*->\s*(?:std::time::)?Duration\b", f.params):
                    local_fns.add(p.group(1))
            names |= time_bindings(f.body, local_fns)
            helpers = {g.name for g in funcs if g.name in timed and not g.is_test} - {f.name}
            if asserts_on_time(f.body, names, helpers):
                timed.add(f.name)
                changed = True
    return [
        Finding(rel, f.line, f.name)
        for f in funcs
        if f.is_test and f.name in timed
    ]


def scan(root: Path) -> list[Finding]:
    findings: list[Finding] = []
    for folder in sorted(root.glob("crates/*")):
        for sub in ("src", "tests", "benches"):
            for path in sorted((folder / sub).rglob("*.rs")):
                if path.name.startswith("._"):
                    continue
                findings.extend(scan_file(path, path.relative_to(root).as_posix()))
    return findings


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--root", type=Path, default=ROOT)
    parser.add_argument("--list", action="store_true", help="print each finding")
    args = parser.parse_args(argv)
    findings = scan(args.root)
    if args.list or findings:
        for finding in findings:
            print(f"{finding.path}:{finding.line}: {finding.name}")
    files = len({f.path for f in findings})
    print(f"wallclock-tests: {len(findings)} tests in {files} files assert on a wall-clock time", file=sys.stderr)
    return 1 if findings else 0


if __name__ == "__main__":
    sys.exit(main())

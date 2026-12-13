"""The Rust source model of the hygiene rules: a lexer that masks comments and literals, and the test parts of a file."""

from __future__ import annotations

import re
from bisect import bisect_left, bisect_right
from functools import cached_property
from pathlib import Path
from typing import NamedTuple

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
FN_RE = re.compile(r"(?<![\w$])fn\s+([A-Za-z_]\w*)")
_ATTR_START_RE = re.compile(r"#!?\[")
_CFG_RE = re.compile(r"#(?P<inner>!?)\[\s*cfg\s*\((?P<body>[^\]]*)\)\s*\]")
_CFG_TOKEN_RE = re.compile(r'\s*(?:(?P<word>[A-Za-z_]\w*)\s*(?:=\s*"[^"]*")?|(?P<punct>[(),]))')
_MOD_TESTS_RE = re.compile(r"\bmod\s+tests\s*\{")
_MOD_DECL_RE = re.compile(r"\s*(?:pub(?:\([^)]*\))?\s+)?mod\s+(\w+)\s*;")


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


def _cfg_values(tokens: list[str], pos: int) -> tuple[frozenset[bool], int]:
    """Returns each value that the predicate at `pos` can take in a build without `test`, and the end."""
    word = tokens[pos]
    if pos + 1 >= len(tokens) or tokens[pos + 1] != "(":
        return (frozenset({False}) if word == "test" else frozenset({True, False})), pos + 1
    parts: list[frozenset[bool]] = []
    pos += 2
    while pos < len(tokens) and tokens[pos] != ")":
        if tokens[pos] == ",":
            pos += 1
            continue
        values, pos = _cfg_values(tokens, pos)
        parts.append(values)
    end = pos + 1
    if word == "not":
        return frozenset(not value for value in parts[0]) if parts else frozenset({True, False}), end
    if word == "all":
        can_be_true = all(True in part for part in parts)
        can_be_false = any(False in part for part in parts)
    elif word == "any":
        can_be_true = any(True in part for part in parts)
        can_be_false = all(False in part for part in parts)
    else:
        return frozenset({True, False}), end
    return frozenset(value for value, possible in ((True, can_be_true), (False, can_be_false)) if possible), end


def cfg_needs_test(body: str) -> bool:
    """Returns whether the `cfg` predicate `body` is false in each build without `test`."""
    tokens = [match.group("word") or match.group("punct") for match in _CFG_TOKEN_RE.finditer(body)]
    return bool(tokens) and True not in _cfg_values(tokens, 0)[0]


def find_test_items(masked: str, braces: dict[int, int]) -> TestItems:
    ranges: list[tuple[int, int]] = []
    whole_file = False
    child_modules: list[str] = []
    for match in _CFG_RE.finditer(masked):
        if not cfg_needs_test(match.group("body")):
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

    @cached_property
    def parens(self) -> dict[int, int]:
        closing: dict[int, int] = {}
        stack: list[int] = []
        for index, char in enumerate(self.masked):
            if char == "(":
                stack.append(index)
            elif char == ")" and stack:
                closing[stack.pop()] = index
        return closing

    @cached_property
    def paren_opens(self) -> list[int]:
        return sorted(self.parens)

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
        for match in FN_RE.finditer(self.masked):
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

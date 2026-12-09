"""Reads the literal data of a Rust test file, for the oracle probes.

`string(token)` decodes one Rust string literal, and `literals(text)`
decodes each string literal of a piece of Rust code. `value(text)` reads an
expression made of string literals, `true`, `false`, names, tuples and
array or slice forms (`&[...]`, `[][..]`) and returns the Python value.
A tuple and an array both become a list, and a name becomes a `Name`.
"""

from __future__ import annotations

import re

TOKEN = re.compile(
    r"""(?P<skip>\s+|//[^\n]*|&|\[\.\.\]|\.\.)
      |(?P<raw>(?<![\w])b?r(?P<hashes>\#*)"(?P<rawbody>.*?)"(?P=hashes))
      |(?P<str>(?<![\w])b?"(?:[^"\\]|\\.)*")
      |(?P<word>[A-Za-z_]\w*)
      |(?P<punct>[\[\](),])""",
    re.S | re.X,
)
ESCAPE = re.compile(r"\\(?:u\{([0-9a-fA-F]+)\}|x([0-9a-fA-F]{2})|\n\s*|(.))", re.S)
SIMPLE = {"n": "\n", "r": "\r", "t": "\t", "0": "\0", "\\": "\\", '"': '"', "'": "'"}


class Name(str):
    """A Rust name in a value, such as `block` in `(&block, ...)`."""


def string(token: str) -> str:
    """Decodes the Rust string literal `token` (normal, raw or byte)."""
    token = token.removeprefix("b")
    if token.startswith("r"):
        return token.lstrip("r").strip("#")[1:-1]

    def unescape(match: re.Match) -> str:
        code, byte, char = match.groups()
        if code:
            return chr(int(code, 16))
        if byte:
            return chr(int(byte, 16))
        if char is None:
            return ""
        if char not in SIMPLE:
            raise ValueError(f"unknown escape \\{char}")
        return SIMPLE[char]

    return ESCAPE.sub(unescape, token[1:-1])


def tokens(text: str, loose: bool = False) -> list[tuple[str, str]]:
    """Splits `text` into (kind, text) tokens, without spaces and comments.

    With `loose`, steps over Rust text that is not part of a value.
    """
    out = []
    position = 0
    while position < len(text):
        match = TOKEN.match(text, position)
        if not match:
            if not loose:
                raise ValueError(f"unexpected Rust text: {text[position:position + 40]!r}")
            position += 1
            continue
        position = match.end()
        if match.group("skip") is None:
            kind = next(k for k in ("raw", "str", "word", "punct") if match.group(k) is not None)
            out.append((kind, match.group(kind)))
    return out


def value(text: str):
    """Reads one Rust value expression and returns it as Python data."""
    items = tokens(text)
    result, end = _read(items, 0)
    if end != len(items):
        raise ValueError(f"text after the value: {items[end:end + 3]}")
    return result


def _read(items, index):
    kind, text = items[index]
    if kind in ("raw", "str"):
        return string(text), index + 1
    if kind == "word":
        if text in ("true", "false"):
            return text == "true", index + 1
        return Name(text), index + 1
    if text in "([":
        close = ")" if text == "(" else "]"
        out = []
        index += 1
        while items[index][1] != close:
            item, index = _read(items, index)
            out.append(item)
            if items[index][1] == ",":
                index += 1
        return out, index + 1
    raise ValueError(f"unexpected token {text!r}")


def literals(text: str) -> list[str]:
    """Returns the decoded string literals of `text` in their order."""
    return [string(t) for kind, t in tokens(text, loose=True) if kind in ("raw", "str")]

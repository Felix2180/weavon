"""A strict reader for the YAML subset of the GitHub workflow files.

The gate audits the structure of `.github/workflows/*.yml`, and the Python of a
runner has no YAML library. This reader knows block mappings, block sequences,
plain and quoted scalars, block scalars (`|` and `>` with chomping) and flow
sequences of scalars. It refuses each other form (anchors, aliases, tags, flow
mappings with content, several documents) with `WorkflowYamlError`, so an audit
can never pass on a file that it did not read correctly. All scalars stay
strings: `on`, `true` and `5` are not converted.
"""

from __future__ import annotations

import re
from dataclasses import dataclass

Node = "dict[str, Node] | list[Node] | str | None"


class WorkflowYamlError(ValueError):
    pass


@dataclass
class _Line:
    number: int
    indent: int
    text: str  # without indentation; comments removed, except in block scalars
    raw: str


_KEY = re.compile(r"""^(?P<key>"(?:[^"\\]|\\.)*"|'(?:[^']|'')*'|[^\s"'#\-\[\]{}&*!|>%@`][^:#]*?|-[^\s:#][^:#]*?)\s*:(?:\s+(?P<value>.*)|$)""")


def _strip_comment(text: str) -> str:
    quote = ""
    for index, char in enumerate(text):
        if quote:
            if char == quote:
                quote = ""
            elif char == "\\" and quote == '"':
                continue
        elif char in "\"'" and (index == 0 or text[index - 1] in " \t[,:{-"):
            quote = char
        elif char == "#" and (index == 0 or text[index - 1] in " \t"):
            return text[:index].rstrip()
    return text.rstrip()


def _unquote(value: str, line: _Line) -> str:
    if value.startswith('"'):
        if len(value) < 2 or not value.endswith('"'):
            raise WorkflowYamlError(f"line {line.number}: unterminated double-quoted string")
        body = value[1:-1]
        escapes = {"n": "\n", "t": "\t", '"': '"', "\\": "\\", "/": "/", "0": "\0"}
        out = []
        index = 0
        while index < len(body):
            char = body[index]
            if char == "\\":
                index += 1
                if index >= len(body) or body[index] not in escapes:
                    raise WorkflowYamlError(f"line {line.number}: unsupported escape in a double-quoted string")
                out.append(escapes[body[index]])
            else:
                out.append(char)
            index += 1
        return "".join(out)
    if value.startswith("'"):
        if len(value) < 2 or not value.endswith("'"):
            raise WorkflowYamlError(f"line {line.number}: unterminated single-quoted string")
        return value[1:-1].replace("''", "'")
    return value


def _split_flow(body: str, line: _Line) -> list[str]:
    items: list[str] = []
    current = ""
    quote = ""
    for char in body:
        if quote:
            current += char
            if char == quote:
                quote = ""
        elif char in "\"'":
            quote = char
            current += char
        elif char in "[]{}":
            raise WorkflowYamlError(f"line {line.number}: nested flow collections are not supported")
        elif char == ",":
            items.append(current.strip())
            current = ""
        else:
            current += char
    if quote:
        raise WorkflowYamlError(f"line {line.number}: unterminated string in a flow sequence")
    if current.strip():
        items.append(current.strip())
    elif items:
        raise WorkflowYamlError(f"line {line.number}: empty item in a flow sequence")
    return items


class _Reader:
    def __init__(self, text: str) -> None:
        self.raw_lines = text.splitlines()
        self.pos = 0

    def _line(self, index: int, *, comments: bool = True) -> _Line:
        raw = self.raw_lines[index]
        if "\t" in raw[: len(raw) - len(raw.lstrip())]:
            raise WorkflowYamlError(f"line {index + 1}: a tab in the indentation")
        stripped = raw.lstrip(" ")
        text = _strip_comment(stripped) if comments else stripped.rstrip()
        return _Line(index + 1, len(raw) - len(stripped), text, raw)

    def peek(self) -> _Line | None:
        while self.pos < len(self.raw_lines):
            line = self._line(self.pos)
            if line.text:
                return line
            self.pos += 1
        return None

    def parse_document(self) -> Node:
        first = self.peek()
        if first is not None and first.text == "---":
            self.pos += 1
            first = self.peek()
        if first is None:
            return None
        if first.indent != 0:
            raise WorkflowYamlError(f"line {first.number}: the document must start at column 1")
        node = self.parse_node(0)
        rest = self.peek()
        if rest is not None:
            raise WorkflowYamlError(f"line {rest.number}: unexpected content {rest.text!r}")
        return node

    def parse_node(self, indent: int) -> Node:
        line = self.peek()
        if line is None or line.indent < indent:
            return None
        if line.text == "-" or line.text.startswith("- "):
            return self.parse_sequence(line.indent)
        return self.parse_mapping(line.indent)

    def parse_sequence(self, indent: int) -> list:
        items: list = []
        while True:
            line = self.peek()
            if line is None or line.indent < indent:
                return items
            if line.indent > indent:
                raise WorkflowYamlError(f"line {line.number}: bad indentation in a sequence")
            if not (line.text == "-" or line.text.startswith("- ")):
                return items
            rest = line.text[1:].lstrip(" ")
            if not rest:
                self.pos += 1
                items.append(self.parse_node(indent + 1))
                continue
            child_indent = line.indent + (len(line.text) - len(rest))
            if _KEY.match(rest):
                # A mapping that starts on the line of the dash: read it as if the
                # dash were a space.
                self.raw_lines[self.pos] = " " * child_indent + rest
                items.append(self.parse_mapping(child_indent))
            else:
                self.pos += 1
                items.append(self.parse_scalar(rest, line, line.indent))
        return items

    def parse_mapping(self, indent: int) -> dict:
        mapping: dict = {}
        while True:
            line = self.peek()
            if line is None or line.indent < indent:
                return mapping
            if line.indent > indent:
                raise WorkflowYamlError(f"line {line.number}: bad indentation in a mapping")
            if line.text == "-" or line.text.startswith("- "):
                return mapping
            match = _KEY.match(line.text)
            if not match:
                raise WorkflowYamlError(f"line {line.number}: expected 'key: value', got {line.text!r}")
            key = _unquote(match.group("key").strip(), line)
            if key in mapping:
                raise WorkflowYamlError(f"line {line.number}: duplicate key {key!r}")
            value = match.group("value")
            self.pos += 1
            if value is None or value == "":
                following = self.peek()
                if following is not None and following.indent == indent and (
                    following.text == "-" or following.text.startswith("- ")
                ):
                    mapping[key] = self.parse_sequence(indent)
                else:
                    mapping[key] = self.parse_node(indent + 1)
            else:
                mapping[key] = self.parse_scalar(value, line, indent)

    def parse_scalar(self, value: str, line: _Line, parent_indent: int) -> Node:
        if value[0] in "&*!%@`":
            raise WorkflowYamlError(f"line {line.number}: anchors, aliases, tags and reserved indicators are not supported")
        if value[0] in "|>":
            return self.parse_block_scalar(value, line, parent_indent)
        if value.startswith("["):
            if not value.endswith("]"):
                raise WorkflowYamlError(f"line {line.number}: a flow sequence must end on its line")
            return [_unquote(item, line) for item in _split_flow(value[1:-1], line)]
        if value.startswith("{"):
            if value.replace(" ", "") != "{}":
                raise WorkflowYamlError(f"line {line.number}: flow mappings are not supported")
            return {}
        if value[0] in "\"'":
            return _unquote(value, line)
        if ": " in value or value.endswith(":"):
            raise WorkflowYamlError(f"line {line.number}: a plain scalar must not contain ': '")
        parts = [value]
        while True:
            following = self.peek()
            if following is None or following.indent <= parent_indent:
                break
            if _KEY.match(following.text) or following.text.startswith("- "):
                raise WorkflowYamlError(f"line {following.number}: unexpected structure after a scalar")
            parts.append(following.text)
            self.pos += 1
        return " ".join(parts)

    def parse_block_scalar(self, header: str, line: _Line, parent_indent: int) -> str:
        match = re.fullmatch(r"([|>])([+-]?)", header)
        if not match:
            raise WorkflowYamlError(f"line {line.number}: unsupported block scalar header {header!r}")
        style, chomp = match.groups()
        body: list[str] = []
        block_indent: int | None = None
        while self.pos < len(self.raw_lines):
            raw = self.raw_lines[self.pos]
            if not raw.strip():
                body.append("")
                self.pos += 1
                continue
            indent = len(raw) - len(raw.lstrip(" "))
            if block_indent is None:
                if indent <= parent_indent:
                    break
                block_indent = indent
            if indent < block_indent:
                break
            body.append(raw[block_indent:])
            self.pos += 1
        trailing = 0
        while body and body[-1] == "":
            body.pop()
            trailing += 1
        if style == "|":
            text = "\n".join(body)
        else:
            text = ""
            for index, part in enumerate(body):
                if index == 0:
                    text = part
                elif part == "" or part.startswith(" ") or body[index - 1].startswith(" "):
                    text += "\n" + part
                elif body[index - 1] == "":
                    text += part
                else:
                    text += " " + part
        if not body:
            return ""
        if chomp == "-":
            return text
        if chomp == "+":
            return text + "\n" * (trailing + 1)
        return text + "\n"


def loads(text: str) -> Node:
    """Reads one workflow file. Raises WorkflowYamlError on any unsupported form."""
    return _Reader(text).parse_document()

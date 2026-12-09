#!/usr/bin/env python3
"""Judges the inline marks of the AsciiDoc writer with Asciidoctor.

Usage: grid.py --weavon BIN [--known FILE] [--baseline BIN] [--failures FILE]

Each cell of the grid is one paragraph: an inline format, a neighbour
before it, a neighbour after it, and the first and last item of its
content. The program writes all cells with `BIN -f native -t asciidoc`
(native mode, no `--compat`), converts each output with Asciidoctor, and
compares the HTML with the element tree that the cell expects. A cell
passes when each format is present with the expected text and no mark
character is printed as text.

With `--known FILE`, the cells in FILE (one cell for each line, its five
keys separated by tabs; a line that starts with `#` is a comment) are
known failures. A known cell that fails does
not count; a known cell that passes is an error, so that the file stays
current. `--failures` writes a file in the same form.

With `--baseline BIN`, the program also writes the cells with a second
program and counts the cells where the baseline passes and the output of
BIN is longer. The native writer must not make correct output longer.

Asciidoctor must be on the Ruby load path (`gem install asciidoctor -v
2.0.26`). Set `WEAVON_ASCIIDOCTOR_VERSION` to require one version. The
program exits with 1 when a cell that is not known fails, a known cell
passes, or an output is longer.
"""

import argparse
import collections
import html.parser
import json
import os
import re
import subprocess
import sys

# ---------------------------------------------------------------------------
# Document model: each node gives its Pandoc native text and the HTML tree
# that Asciidoctor must make from it.


def hs(text):
    """Returns a Haskell string literal, as the native reader reads it."""
    out = ['"']
    pending_digit_guard = False
    for ch in text:
        if pending_digit_guard and ch.isdigit():
            out.append("\\&")
        pending_digit_guard = False
        if ch == '"':
            out.append('\\"')
        elif ch == "\\":
            out.append("\\\\")
        elif 32 <= ord(ch) < 127:
            out.append(ch)
        else:
            out.append(f"\\{ord(ch)}")
            pending_digit_guard = True
    out.append('"')
    return "".join(out)


ATTR = '("",[],[])'


class Node:
    def __init__(self, native, expect):
        self.native = native
        self.expect = expect  # list of items: str or (tag, [items])


def text(value):
    return Node(f"Str {hs(value)}", [value])


SPACE = Node("Space", [" "])
BREAK = Node("LineBreak", [("br", [])])


def native_list(nodes):
    return "[" + ", ".join(node.native for node in nodes) + "]"


def expect_list(nodes):
    return [item for node in nodes for item in node.expect]


def element(constructor, tag, nodes):
    return Node(f"{constructor} {native_list(nodes)}", [(tag, expect_list(nodes))])


def script(constructor, tag, nodes):
    """Superscript or subscript. `^...^` cannot hold a line break, so the
    only form that Asciidoctor can show closes the format before a hard
    break and opens it again after the break."""
    out, run = [], []
    for item in expect_list(nodes):
        if item == ("br", []):
            out += [(tag, run)] if run else []
            out.append(item)
            run = []
        else:
            run.append(item)
    out += [(tag, run)] if run else []
    return Node(f"{constructor} {native_list(nodes)}", out)


def emph(nodes):
    # The writer writes emphasis around one strong item as strong outside.
    if len(nodes) == 1 and nodes[0].native.startswith("Strong "):
        inner = nodes[0].expect[0][1]
        return Node(f"Emph {native_list(nodes)}", [("strong", [("em", inner)])])
    return element("Emph", "em", nodes)


def strong(nodes):
    return element("Strong", "strong", nodes)


def span(cls, nodes):
    tag = "mark" if cls == "mark" else f"span.{cls}"
    return Node(f'Span ("",[{hs(cls)}],[]) {native_list(nodes)}', [(tag, expect_list(nodes))])


def code(value):
    return Node(f"Code {ATTR} {hs(value)}", [("code", [value])])


def raw(value, shown):
    return Node(f'RawInline (Format "asciidoc") {hs(value)}', [shown])


IMAGE = Node(f'Image {ATTR} [Str "x"] ("i.png","")', [("img", [])])
LINK = Node(f'Link {ATTR} [Str "l"] ("http://e.com","")', [("a", ["l"])])
LINK_SLASH = Node(f'Link {ATTR} [Str "l"] ("http://e.com/","")', [("a", ["l"])])
AUTOLINK = Node(f'Link {ATTR} [Str "http://e.com"] ("http://e.com","")', [("a", ["http://e.com"])])
NOTE = Node('Note [Para [Str "n"]]', [("footnote", [])])
MATH = Node('Math InlineMath "m"', ["\\(m\\)"])
QUOTED = Node('Quoted DoubleQuote [Str "q"]', ["“q”"])
SUP = element("Superscript", "sup", [text("s")])
CODE = code("c")
EMPH = emph([text("e")])
STRONG = strong([text("t")])
MARK = span("mark", [text("m")])

# ---------------------------------------------------------------------------
# Grid dimensions.

# The items before the format. An empty list is the start of the block.
BEFORE = {
    "start": [],
    "space": [text("w"), SPACE],
    "letter": [text("w")],
    "digit": [text("1")],
    "underscore": [text("w_")],
    "combining": [text("é")],
    "cjk": [text("中")],
    "semicolon": [text("w;")],
    "colon": [text("w:")],
    "rbrace": [text("w}")],
    "rbracket": [text("w]")],
    "rparen": [text("w)")],
    "dquote": [text('w"')],
    "squote": [text("w'")],
    "backtick": [text("w`")],
    "ampersand": [text("w&")],
    "lt": [text("w<")],
    "plus": [text("w+")],
    "nbsp": [text("w ")],
    "attr-ref": [raw("{asterisk}", "*")],
    "image": [IMAGE],
    "link": [LINK],
    "link-slash": [LINK_SLASH],
    "autolink": [AUTOLINK],
    "footnote": [NOTE],
    "hard-break": [text("w"), BREAK],
    "passthrough": [raw("+++p+++", "p")],
    "code": [CODE],
    "sup": [SUP],
    "math": [MATH],
    "quoted": [QUOTED],
    "emph": [EMPH],
    "strong": [STRONG],
    "mark": [MARK],
}

# The items after the format. An empty list is the end of the block.
AFTER = {
    "end": [],
    "space": [SPACE, text("w")],
    "letter": [text("w")],
    "digit": [text("1")],
    "underscore": [text("_w")],
    "combining": [text("́w")],
    "cjk": [text("中")],
    "semicolon": [text(";w")],
    "colon": [text(":w")],
    "lbrace": [text("{w")],
    "rbrace": [text("}w")],
    "rbracket": [text("]w")],
    "rparen": [text(")w")],
    "dquote": [text('"w')],
    "squote": [text("'w")],
    "backtick": [text("`w")],
    "ampersand": [text("&w")],
    "plus": [text("+w")],
    "nbsp": [text(" w")],
    "attr-ref": [raw("{asterisk}", "*")],
    "image": [IMAGE],
    "link": [LINK],
    "autolink": [AUTOLINK],
    "footnote": [NOTE],
    "hard-break": [BREAK, text("w")],
    "passthrough": [raw("+++p+++", "p")],
    "code": [CODE],
    "sup": [SUP],
    "math": [MATH],
    "quoted": [QUOTED],
    "emph": [EMPH],
    "strong": [STRONG],
    "mark": [MARK],
}

# The first and the last item of the content, around the letter `x`.
# "letter" adds nothing: the content then starts or ends with `x`.
EDGE_TEXT = {
    "letter": "",
    "digit": "1",
    "underscore": "_",
    "period": ".",
    "rparen": ")",
    "combining": "́",
    "cjk": "中",
    "nbsp": " ",
    "plus": "+",
    "ampersand": "&",
}
EDGE_NODES = {
    "space": [SPACE],
    "hard-break": [BREAK],
    "nested": None,  # a format of another kind; see `nested_for`
}
CONTENT = list(EDGE_TEXT) + list(EDGE_NODES)


def nested_for(target):
    """A format of a kind that the target does not hold: Asciidoctor cannot
    nest a kind in the same kind."""
    kinds = target.split(">")
    for kind, node in (("strong", STRONG), ("emph", EMPH), ("mark", MARK)):
        if kind not in kinds:
            return node
    return CODE


# Each target builds the format around the content items.
TARGETS = {
    "emph": emph,
    "strong": strong,
    "code": None,  # content is a string; see `code_content`
    "mark": lambda c: span("mark", c),
    "role": lambda c: span("r", c),
    "strikeout": lambda c: element("Strikeout", "span.line-through", c),
    "underline": lambda c: element("Underline", "span.underline", c),
    "smallcaps": lambda c: element("SmallCaps", "span.smallcaps", c),
    "sup": lambda c: script("Superscript", "sup", c),
    "sub": lambda c: script("Subscript", "sub", c),
    "emph>strong": lambda c: emph([strong(c)]),
    "strong>emph": lambda c: strong([emph(c)]),
    "emph>code": None,
    "strong>code": None,
    "emph>mark": lambda c: emph([span("mark", c)]),
    "mark>strong": lambda c: span("mark", [strong(c)]),
    "strong>mark": lambda c: strong([span("mark", c)]),
}
CODE_TARGETS = {"code": lambda n: n, "emph>code": lambda n: emph([n]), "strong>code": lambda n: strong([n])}


def content_nodes(target, first, last):
    """Returns the content items, or None when the cell does not apply."""
    if target in CODE_TARGETS:
        if first in EDGE_NODES and first != "space" or last in EDGE_NODES and last != "space":
            return None
        head = " " if first == "space" else EDGE_TEXT[first]
        tail = " " if last == "space" else EDGE_TEXT[last]
        return code(head + "x" + tail)
    def edge(name):
        if name in EDGE_TEXT:
            return [text(EDGE_TEXT[name])] if EDGE_TEXT[name] else []
        if name == "nested":
            return [nested_for(target)]
        return EDGE_NODES[name]

    middle = [text("x")]
    return edge(first) + middle + edge(last)


def build(target, content):
    if target in CODE_TARGETS:
        return CODE_TARGETS[target](content)
    return TARGETS[target](content)


# Neighbours of the content sub-grid.
CONTENT_BEFORE = ["start", "space", "letter", "combining"]
CONTENT_AFTER = ["end", "space", "letter", "combining"]


def cells():
    """Yields (key, paragraph node) for each cell of the grid."""
    for target in TARGETS:
        plain = content_nodes(target, "letter", "letter")
        node = build(target, plain)
        for before, items_before in BEFORE.items():
            for after, items_after in AFTER.items():
                yield (target, before, after, "letter", "letter"), items_before + [node] + items_after
        for first in CONTENT:
            for last in CONTENT:
                if first == last == "letter":
                    continue
                content = content_nodes(target, first, last)
                if content is None:
                    continue
                node = build(target, content)
                for before in CONTENT_BEFORE:
                    for after in CONTENT_AFTER:
                        yield (target, before, after, first, last), BEFORE[before] + [node] + AFTER[after]


# ---------------------------------------------------------------------------
# Running the writer and Asciidoctor.


def write_all(weavon, paragraphs):
    doc = "[" + ",\n".join(f"Para {native_list(items)}" for items in paragraphs) + "]"
    result = subprocess.run(
        [weavon, "-f", "native", "-t", "asciidoc", "--wrap=none"],
        input=doc.encode(), capture_output=True, check=True,
    )
    outputs = result.stdout.decode().rstrip("\n").split("\n\n")
    if len(outputs) != len(paragraphs):
        sys.exit(f"grid.py: {weavon} wrote {len(outputs)} paragraphs for {len(paragraphs)} cells")
    return outputs


RUBY = r"""
require 'asciidoctor'
require 'json'
require 'logger'
Asciidoctor::LoggerManager.logger = Logger.new(nil)
STDOUT.puts Asciidoctor::VERSION
STDIN.each_line do |line|
  STDOUT.puts JSON.generate(Asciidoctor.convert(JSON.parse(line), safe: :secure))
end
"""


def convert_all(sources):
    stdin = "".join(json.dumps(source) + "\n" for source in sources)
    result = subprocess.run(["ruby", "-e", RUBY], input=stdin.encode(), capture_output=True, check=True)
    lines = result.stdout.decode().splitlines()
    version, pages = lines[0], [json.loads(line) for line in lines[1:]]
    wanted = os.environ.get("WEAVON_ASCIIDOCTOR_VERSION")
    if wanted and wanted != version:
        sys.exit(f"grid.py: Asciidoctor {version} is installed; {wanted} is required")
    return version, pages


# ---------------------------------------------------------------------------
# Judge: the HTML element tree against the expected tree.

PARAGRAPH = re.compile(r'<div class="paragraph">\n<p>(.*?)</p>\n</div>', re.S)
VOID = {"br", "img", "input"}


class Tree(html.parser.HTMLParser):
    def __init__(self):
        super().__init__(convert_charrefs=True)
        self.stack = [("root", [])]
        self.skip = 0

    def handle_starttag(self, tag, attrs):
        attrs = dict(attrs)
        cls = attrs.get("class") or ""
        if self.skip:
            if tag not in VOID:
                self.skip += 1
            return
        if tag == "br":
            self.stack[-1][1].append(("br", []))
            return
        if tag in VOID:
            return
        if tag == "span" and cls == "image" or tag == "sup" and cls == "footnote":
            self.stack[-1][1].append(("img" if tag == "span" else "footnote", []))
            self.skip = 1
            return
        name = f"span.{cls}" if tag == "span" else tag
        node = (name, [])
        self.stack[-1][1].append(node)
        self.stack.append(node)

    def handle_endtag(self, tag):
        if self.skip:
            self.skip -= 1
            return
        if tag not in VOID and len(self.stack) > 1:
            self.stack.pop()

    def handle_data(self, data):
        if not self.skip:
            self.stack[-1][1].append(data)


def normalise(items):
    """Merges text, folds whitespace, and moves the spaces at the edges of an
    element out of it: `<em>x </em>w` and `<em>x</em> w` show the same text."""
    out = []
    for item in items:
        if not isinstance(item, str):
            children = normalise(item[1])
            lead = bool(children) and isinstance(children[0], str) and children[0].startswith(" ")
            trail = bool(children) and isinstance(children[-1], str) and children[-1].endswith(" ")
            children = strip(children)
            parts = [" "] if lead else []
            parts.append((item[0], children))
            parts += [" "] if trail else []
            for part in parts:
                if isinstance(part, str) and out and isinstance(out[-1], str):
                    out[-1] = re.sub(r" +", " ", out[-1] + part)
                else:
                    out.append(part)
            continue
        if isinstance(item, str):
            item = re.sub(r"\s+", " ", item.replace(" ", " "))
            if out and out[-1] == ("br", []):
                item = item.lstrip(" ")
            if not item:
                continue
            if out and isinstance(out[-1], str):
                out[-1] = re.sub(r" +", " ", out[-1] + item)
                continue
            out.append(item)
    return out


def strip(items):
    if items and isinstance(items[0], str):
        items[0] = items[0].lstrip(" ")
    if items and isinstance(items[-1], str):
        items[-1] = items[-1].rstrip(" ")
    return [item for item in items if item != ""]


def judge(page, expected):
    match = PARAGRAPH.search(page)
    if not match:
        return False
    tree = Tree()
    tree.feed(match.group(1))
    tree.close()
    return strip(normalise(tree.stack[0][1])) == strip(normalise(expected))


# ---------------------------------------------------------------------------


def run(weavon, keys, paragraphs):
    outputs = write_all(weavon, paragraphs)
    version, pages = convert_all(outputs)
    verdicts = [judge(page, expect_list(items)) for page, items in zip(pages, paragraphs)]
    return version, outputs, verdicts


DIMENSIONS = ("format", "before", "after", "content first", "content last")


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    parser.add_argument("--weavon", required=True)
    parser.add_argument("--baseline")
    parser.add_argument("--failures", help="write each failing cell to this file")
    parser.add_argument("--known", help="a file of cells that are known to fail")
    parser.add_argument("--quiet", action="store_true")
    args = parser.parse_args()

    grid = list(cells())
    keys = [key for key, _ in grid]
    paragraphs = [items for _, items in grid]
    version, outputs, verdicts = run(args.weavon, keys, paragraphs)
    known = set()
    if args.known:
        with open(args.known, encoding="utf-8") as handle:
            known = {
                tuple(line.rstrip("\n").split("\t")[:5])
                for line in handle
                if line.strip() and not line.startswith("#")
            }
    failures = [i for i, ok in enumerate(verdicts) if not ok]
    failed = [i for i in failures if keys[i] not in known]
    stale = [i for i, ok in enumerate(verdicts) if ok and keys[i] in known]
    print(
        f"Asciidoctor {version}; {len(grid)} cells; {len(grid) - len(failures)} pass; "
        f"{len(failures)} fail ({len(failures) - len(failed)} known); {len(stale)} known cells pass"
    )
    for i in failed[:20]:
        print("  new failure: " + "\t".join(keys[i]) + f"\t{outputs[i]!r}")
    for i in stale[:20]:
        print("  known cell passes, remove it from the file: " + "\t".join(keys[i]))
    if failures and not args.quiet:
        for index, name in enumerate(DIMENSIONS):
            counts = collections.Counter(keys[i][index] for i in failures)
            print(f"  failures by {name}: " + ", ".join(f"{k} {v}" for k, v in counts.most_common()))
    if args.failures:
        with open(args.failures, "w", encoding="utf-8") as handle:
            for i in failures:
                handle.write("\t".join(keys[i]) + "\t" + json.dumps(outputs[i]) + "\n")

    longer = []
    if args.baseline:
        _, base_outputs, base_verdicts = run(args.baseline, keys, paragraphs)
        longer = [
            i for i in range(len(grid))
            if base_verdicts[i] and len(outputs[i]) > len(base_outputs[i])
        ]
        print(f"baseline: {sum(base_verdicts)} pass; {len(longer)} cells longer than a passing baseline")
        for i in longer[:20]:
            print("  " + "\t".join(keys[i]) + f"\t{base_outputs[i]!r} -> {outputs[i]!r}")
    return 1 if failed or stale or longer else 0


if __name__ == "__main__":
    sys.exit(main())

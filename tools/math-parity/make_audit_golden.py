#!/usr/bin/env python3
"""Writes the expected results of `crates/weavon-cli/tests/audit_compat.rs`.

Usage:
    python3 tools/math-parity/make_audit_golden.py [PANDOC]

PANDOC is the Pandoc 3.13 program. The default is $WEAVON_ORACLE_PANDOC.
Each case is a Markdown input and the arguments of one conversion. The
cases cover the writer defects of the v0.3.0 audit: spans with an
identifier, small capitals, HTML attributes in wiki formats, Textile lists,
CommonMark captions with notes, Texinfo titles, DokuWiki notes, TEI figures
and ODT bookmarks. The script writes `crates/weavon-cli/tests/data/audit/golden.json`.
"""

import json
import os
import pathlib
import subprocess
import sys

ROOT = pathlib.Path(__file__).resolve().parents[2]
OUT = ROOT / "crates/weavon-cli/tests/data/audit/golden.json"

SPANS = "a [y]{#x} b\n\nc []{#e} d\n\n[]{#f .comment-end} g\n\n[t]{#z .cls} h\n"
SPAN_POSITIONS = """[y]{#a} b

*[y]{#b} c*

d\\
[y]{#c} e

# [y]{#d} h

- [y]{#e} i

f [y]{#f}

g[y]{#g}h

[y]{#h}[z]{#i}

**x**[y]{#j}

> [y]{#k}

| t |
|---|
| [y]{#l} |

[[y]{#m}]{#n}
"""
EMPTY_SPANS = (
    "[]{#f .comment-start} g\n\n[]{#f .foo} h\n\n[]{#f .comment-end .x} i\n\n"
    "[]{.comment-end} j\n\n[x]{#f .comment-end} k\n\n[]{#e k=v} l\n\n[]{#e} m\n"
)
SMALL_CAPS = (
    'x [a `code` [link](http://x.y "ti") b^sup^ ß ǆ $m$ "q"^[note text]]{.smallcaps}\n\n'
    "*[Mixed Ünï]{.smallcaps}*\n"
)
ATTRIBUTES = (
    '[x]{#i .c foo=bar title=t style="s" data-a=1 aria-b=2 x:y=3 source=s onclick=z '
    "lang=en hidden=h}\n\n::: {foo=bar width=3}\nd\n:::\n\n::: {#d .c foo=bar}\nx\n:::\n"
)
TABLE = "| a | b |\n|---|---|\n| 1 | 2 |\n"
NOTE_TABLE = "\n    | a | b |\n    |---|---|\n    | 1 | 2 |\n"
CAPTION_NOTES = (
    ": Cap[^1] and *em*[^3]\n\n" + TABLE.replace("| 1 |", "| x[^4] |") + "\nAfter[^2].\n\n"
    "[^1]: The note.\n[^2]: Other.\n[^3]: Third *em* `c`.\n\n    Second para.\n[^4]: Cell.\n"
)

CASES = [
    ("typst-span-label", ["-t", "typst"], SPANS),
    ("typst-span-positions", ["-t", "typst"], SPAN_POSITIONS),
    ("asciidoc-empty-span", ["-t", "asciidoc"], SPANS),
    ("asciidoc-empty-span-classes", ["-t", "asciidoc"], EMPTY_SPANS),
    ("org-empty-span", ["-t", "org"], SPANS),
    ("org-empty-span-classes", ["-t", "org"], EMPTY_SPANS),
    ("fb2-small-caps", ["-t", "fb2"], SMALL_CAPS),
    ("mediawiki-data-attributes", ["-t", "mediawiki"], ATTRIBUTES),
    ("textile-data-attributes", ["-t", "textile"], ATTRIBUTES),
    ("textile-nested-alpha-list", ["-t", "textile"], "1. one\n\n    a. nested\n    b. two\n\n2. three\n"),
    ("textile-nested-alpha-after-two", ["-t", "textile"], "1. one\n2. two\n\n    a. nested\n"),
    ("textile-deep-alpha-list", ["-t", "textile"], "1. one\n\n    - b\n\n        a. deep\n"),
    ("textile-bullet-with-roman", ["-t", "textile"], "- one\n\n    i. nested\n"),
    ("textile-simple-nested-list", ["-t", "textile"], "1. one\n\n    1. nested\n"),
    ("textile-list-lone-code-block", ["-t", "textile"], "- ```\n  code\n  ```\n- x\n"),
    ("textile-paragraph-items-with-lists", ["-t", "textile"], "Para\n\n- a\n\n  - b\n\n- c\n\n  - d\n"),
    (
        "textile-item-with-two-lists",
        ["-f", "native", "-t", "textile"],
        '[BulletList [[Para [Str "a"],BulletList [[Plain [Str "b"]]],BulletList [[Plain [Str "c"]]]]]]\n',
    ),
    (
        "textile-item-list-then-paragraph",
        ["-f", "native", "-t", "textile"],
        '[BulletList [[BulletList [[Plain [Str "b"]]],Plain [Str "c"]]]]\n',
    ),
    (
        "textile-nested-decimal-from-two",
        ["-f", "native", "-t", "textile"],
        '[OrderedList (1,Decimal,Period) [[Plain [Str "a"],'
        'OrderedList (2,Decimal,Period) [[Plain [Str "b"]],[Plain [Str "c"]]]]]]\n',
    ),
    (
        "textile-start-numbers",
        ["-f", "native", "-t", "textile"],
        '[OrderedList (3,Decimal,OneParen) [[Plain [Str "a"]],[Plain [Str "b"]]],'
        'OrderedList (0,Decimal,Period) [[Plain [Str "c"]]],'
        'BulletList [[Plain [Str "d"],OrderedList (2,DefaultStyle,DefaultDelim) [[Plain [Str "e"]]]],[]]]\n',
    ),
    ("commonmark-caption-notes", ["-t", "commonmark"], CAPTION_NOTES),
    ("markdown-strict-caption-notes", ["-t", "markdown_strict"], CAPTION_NOTES),
    ("gfm-caption-notes", ["-t", "gfm"], CAPTION_NOTES),
    ("markdown-caption-notes", ["-t", "markdown"], CAPTION_NOTES),
    ("texinfo-title-quotes", ["-t", "texinfo", "-s"], "---\ntitle: A \"q\" and 's' title\n---\n\nText.\n"),
    (
        "texinfo-title-markup",
        ["-t", "texinfo"],
        "---\ntitle: A *b* `c{}` @ x--y \"q\" and [l](http://u) $m$\n---\n\nText.\n",
    ),
    ("texinfo-title-blocks", ["-t", "texinfo"], "---\ntitle: |\n  One *para*\n---\n\nText.\n"),
    ("texinfo-title-two-blocks", ["-t", "texinfo"], "---\ntitle: |\n  One\n\n  Two\n---\n\nText.\n"),
    ("dokuwiki-note-table", ["-t", "dokuwiki"], "Text[^1].\n\n[^1]: Note.\n" + NOTE_TABLE),
    ("dokuwiki-note-table-in-list", ["-t", "dokuwiki"], "- A[^1].\n\n[^1]: Note.\n" + NOTE_TABLE),
    ("dokuwiki-note-rule", ["-t", "dokuwiki"], "A[^1].\n\n[^1]: Note.\n\n    ---\n"),
    ("dokuwiki-note-rule-in-list", ["-t", "dokuwiki"], "- A[^1].\n\n[^1]: Note.\n\n    ---\n"),
    ("dokuwiki-note-heading", ["-t", "dokuwiki"], "A[^1].\n\n[^1]: Note.\n\n    # H\n"),
    ("dokuwiki-note-comment", ["-t", "dokuwiki"], "A[^1].\n\n[^1]: Note.\n\n    <!-- c -->\n"),
    ("dokuwiki-note-empty-div", ["-t", "dokuwiki"], "A[^1].\n\n[^1]: Note.\n\n    ::: x\n    :::\n"),
    ("dokuwiki-note-figure", ["-t", "dokuwiki"], "A[^1].\n\n[^1]: Note.\n\n    ![cap](i.png)\n"),
    ("dokuwiki-note-paragraphs", ["-t", "dokuwiki"], "A[^1].\n\n[^1]: P1.\n\n    P2.\n"),
    (
        "tei-figures",
        ["-t", "tei"],
        "![](i.png){width=50% height=3cm}\n\n![cap](i.png){width=50.5% height=20px}\n\n"
        "x ![](i.png){width=50%} ![](i.png){width=10em height=2in}\n\n"
        "![](i.png){width=abc height=7}\n\n![](i.png){width=1.5in}\n",
    ),
    (
        "opendocument-empty-span-bookmark",
        ["-t", "opendocument"],
        '[]{#x}\n\n[**x**]{#z}\n\n[]{#w .comment-end}\n\n[]{#c custom-style="Foo"}\n\n'
        "[`<b>`{=html}]{#y}\n\n[]{#a lang=fr}\n\n# {#h}\n",
    ),
]


def run(pandoc, args, text):
    result = subprocess.run(
        [pandoc, "-f", "markdown", *args],
        input=text.encode("utf-8"),
        capture_output=True,
        env={**os.environ, "GHCRTS": "-M3g"},
        timeout=120,
    )
    return {
        "code": result.returncode,
        "stdout": result.stdout.decode("utf-8", "replace"),
        "stderr": result.stderr.decode("utf-8", "replace"),
    }


def main():
    pandoc = sys.argv[1] if len(sys.argv) > 1 else os.environ.get("WEAVON_ORACLE_PANDOC")
    if not pandoc:
        sys.exit("Give the Pandoc 3.13 program or set WEAVON_ORACLE_PANDOC.")
    version = subprocess.run([pandoc, "--version"], capture_output=True, text=True).stdout
    if not version.startswith("pandoc 3.13"):
        sys.exit("The program is not Pandoc 3.13.")
    cases = [
        {"name": name, "args": args, "input": text, "expected": run(pandoc, args, text)}
        for name, args, text in CASES
    ]
    OUT.parent.mkdir(parents=True, exist_ok=True)
    OUT.write_text(json.dumps(cases, indent=1, ensure_ascii=False) + "\n", encoding="utf-8")
    print(f"{OUT}: {len(cases)} cases")


if __name__ == "__main__":
    main()

#!/usr/bin/env python3
"""Writes `text_mode.txt`, the formula set of the text mode of TeX math for `writer_diff.py`.

Usage:
    python3 tools/math-parity/text_mode.py

The set holds each accent command of LaTeX in each form of its argument,
each text symbol command, each special character of text, each command that
starts text mode, math in text, and the inputs that the oracle refuses. The
user documents of LaTeX (the LaTeX manual and "LaTeX2e font selection")
give the commands. The edge cases come from runs of the oracle.
"""

import pathlib

ACCENTS = ["'", "`", "^", '"', "~", "=", ".", "c", "u", "v", "H", "r", "d", "b", "k", "t"]
SYMBOLS = [
    "ss", "ae", "AE", "oe", "OE", "o", "O", "aa", "AA", "l", "L", "i", "j", "SS", "dh", "DH",
    "th", "TH", "ng", "NG", "dj", "DJ", "dots", "ldots", "textbackslash", "textbar",
    "textless", "textgreater", "textasciitilde", "textasciicircum", "textunderscore",
    "textbraceleft", "textbraceright", "textdollar", "textendash", "textemdash",
    "textquoteleft", "textquoteright", "textquotedblleft", "textquotedblright",
    "textexclamdown", "textquestiondown", "textbullet", "textperiodcentered",
    "textsection", "textparagraph", "textdagger", "textdaggerdbl", "textcopyright",
    "textregistered", "texttrademark", "pounds", "S", "P", "copyright", "dag", "ddag",
    "guillemotleft", "guillemotright", "euro", "cent", "textdegree", "quad", "qquad",
    "LaTeX", "TeX", "today", "par", "newline", "relax",
]
ESCAPES = ["{", "}", "$", "%", "&", "#", "_", " ", ",", ";", ":", "!", ">", "\\", "-", "/", "@"]
SPECIALS = [
    "~", "a~b", "`a'", "``a''", "a'b", "a-b", "a--b", "a---b", "!`", "?`", "<<a>>", ",,a",
    "a\\-b", "a\\/b", "\"a\"",
]
TEXT_COMMANDS = [
    "text", "textrm", "textit", "textbf", "texttt", "textsf", "textmd", "textup", "textsl",
    "textsc", "textnormal", "emph", "mbox", "hbox", "mathrm", "mathit", "mathbf",
    "operatorname", "mathop",
]


MATH_ALPHABETS = [
    "mathrm", "mathit", "mathbf", "mathsf", "mathtt", "mathbb", "mathcal", "mathfrak", "mathscr",
    "boldsymbol",
]
ALPHABET_ITEMS = ["\\ae", "\\ss", "\\o", "\\AA", "\\textbackslash", "\\c{c}", "\\'e", "\\ae b"]


def accent_forms(accent: str) -> list[str]:
    word = f"\\{accent}"
    space = " " if accent.isalpha() else ""
    return [
        f"{word}{space}e",
        f"{word}{{e}}",
        f"{word}{space}a",
        f"{word}{{A}}",
        f"{word}{space}o",
        f"{word}{space}u",
        f"{word}{space}c",
        f"{word}{space}g",
        f"{word}{space}n",
        f"{word}{space}s",
        f"{word}{space}z",
        f"{word}{space}x",
        f"{word}{{x}}",
        f"{word}{space}1",
        f"{word}\\i",
        f"{word}{{\\i}}",
        f"{word}\\j",
        f"{word}{{\\j}}",
        f"{word}{{}}",
        f"{word}",
        f"{word} e",
        f"{word}{{ab}}",
        f"{word}{{\\ae}}",
        f"{word}{{{{e}}}}",
        f"{word}é",
        f"{word}{{oo}}",
        f"{word}{{}}x",
        f"{word}{{ }}",
        f"{word}{{}}}}",
        f"{word}{{{{}}",
        f"{word}{{e}}y",
        f"{word}{{ e }}",
        f"{word} {{}} x",
        f"{word}{{}}{{}}x",
        f"{word}{{\\ss}}",
        f"{word}{{ab",
        f"{word}{{",
        f"{word}$",
        f"{word}\\",
        f"{word}\\{word}e",
    ]


def formulas() -> list[str]:
    out = []
    letters = [chr(c) for c in range(ord("A"), ord("Z") + 1)] + [chr(c) for c in range(ord("a"), ord("z") + 1)]
    for accent in ACCENTS:
        word = f"\\{accent}"
        out += [f"\\text{{\\{accent}{{{letter}}}}}" for letter in letters]
        out += [f"\\{accent}{{{letter}}}" for letter in letters]
        for form in accent_forms(accent):
            out.append(f"\\text{{{form}}}")
            out.append(f"\\text{{caf{form}s}}")
            out.append(form)
            out.append(f"{{{form}}}x")
        out += [f"\\text{{{word}", f"\\text{{{word} ", f"\\text{{{word}{{}}", f"\\text{{{word}{{ }}}}",
                f"\\text{{{word}{{}}}}}}", f"\\text{{{word}{{{{}}}}}}", f"\\text{{{word}{{e}}{{b}}}}"]
    ends = ["{}x", " {}x", "{ }x", "{}{}x", "{}"]
    for symbol in SYMBOLS:
        out += [f"\\text{{\\{symbol}}}", f"\\text{{a\\{symbol} b}}", f"\\text{{\\{symbol}{{}}x}}",
                f"\\{symbol}"]
        out += [f"\\{symbol}{end}" for end in ends]
    for escape in ESCAPES:
        out += [f"\\text{{\\{escape}}}", f"\\text{{a\\{escape} b}}"]
        out += [f"\\{escape}{end}" for end in ends]
    for special in SPECIALS:
        out += [f"\\text{{{special}}}"]
    for command in TEXT_COMMANDS:
        out += [
            f"\\{command}{{caf\\'e}}",
            f"\\{command}{{\\\"o\\ss}}",
            f"\\{command}{{\\c{{c}} \\dots}}",
            f"\\{command}{{\\ae\\o}}",
            f"\\{command}{{a $x$ b}}",
            f"\\{command}{{\\'{{e}}$x$}}",
            f"\\{command}\\'e",
        ]
    for alphabet in MATH_ALPHABETS:
        out += [f"\\{alphabet}{{{item}}}" for item in ALPHABET_ITEMS]
        out += [f"x\\{alphabet}{{\\ae}}y", f"\\{alphabet}{{\\ae}}^2"]
    for form in ["\\char`a", "\\char `a", "\\char{}`a", "\\char {} `a", "\\char{`a}", "\\char{ }a",
                 "\\char", "\\char ", "\\char`", "\\char`\\x", "\\char`ab", "\\char65", "\\char\"41",
                 "\\charx", "\\char{}"]:
        out += [form, f"\\text{{{form}}}", f"\\text{{{form}"]
    for symbol in ["ss", "ldots", "l", "ae", "textbackslash", "quad", "c", "char"]:
        out += [f"\\text{{\\{symbol}x}}", f"\\text{{\\{symbol}", f"\\{symbol}x"]
    for escape in ESCAPES:
        out += [f"\\text{{\\{escape}", f"\\text{{a\\{escape}"]
    out += ["\\text{\\", "\\text{a\\", "\\text{\\'e\\", "\\text{a----b}", "\\text{a-b--c}",
            "\\text{%}", "\\text{a%b}", "\\text{50\\%}", "\\text{a % b}"]
    out += [
        "\\text{a $x$ b}",
        "\\text{a $\\text{\\'e}$ b}",
        "\\text{a \\(x\\) b}",
        "\\text{a $\\'e$ b}",
        "\\text{\\'{\\'e}}",
        "\\text{\\'\\\"e}",
        "\\text{\\'}",
        "\\text{\\c}",
        "\\text{\\t}",
        "\\text{\\'$x$}",
        "\\text{\\char`a}",
        "\\text{\\unknowncommand}",
        "\\text{{\\'e}}",
        "\\text{\\'{e}\\'{e}}",
        "\\text{na\\\"\\i ve}",
        "\\text{\\'E\\`A\\^O}",
        "\\text{\\v{s}\\v{c}\\v{z}}",
        "\\text{Erd\\H{o}s}",
        "\\text{\\k{a}\\k{e}}",
        "\\text{\\r{u}\\r{a}}",
        "\\text{\\d{s}\\b{t}}",
        "\\text{\\=a\\.z\\u{g}}",
    ]
    seen = set()
    return [f for f in out if not (f in seen or seen.add(f))]


def main():
    path = pathlib.Path(__file__).with_name("text_mode.txt")
    lines = ["# The text mode formula set of writer_diff.py. tools/math-parity/text_mode.py writes it."]
    lines += [f for f in formulas() if "\n" not in f]
    path.write_text("\n".join(lines) + "\n", encoding="utf-8")
    print(f"{path}: {len(lines) - 1} formulas")


if __name__ == "__main__":
    main()

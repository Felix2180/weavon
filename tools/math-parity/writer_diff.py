#!/usr/bin/env python3
"""Compares Weavon and the Pandoc oracle on TeX math formulas in each writer that shows math.

Usage:
    python3 tools/math-parity/writer_diff.py [--weavon PROGRAM] [--jobs N] [FORMULAS]

FORMULAS is a file with one formula on each line. Lines that start with `#`
are comments. The default is `text_mode.txt` next to this file.

The script runs the declared oracle ($WEAVON_ORACLE_PANDOC) and Weavon in
compat mode on each formula, as inline math and as display math in a native
document (so that no reader changes the formula), for each target of `TARGETS`. It compares the exit code, the standard output and
the standard error as bytes. For a package (docx, pptx, odt, epub3), it
compares the XML parts that hold the text. First, one document holds the
formulas, up to 256. When the two programs give different bytes for a
document, the script halves the document until each difference has one
formula.

The script prints each formula and target with different bytes, then the
count. The exit code is 1 when a difference stays. A missing program stops
the script: no result is a pass.

`--self-test` adds a letter to the first formula of the Weavon input and
checks that each target reports the difference. The check fails for a
target whose compared bytes do not hold the formula.
"""

from __future__ import annotations

import argparse
import concurrent.futures
import io
import os
import pathlib
import re
import subprocess
import sys
import zipfile

ROOT = pathlib.Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools"))

import oracle  # noqa: E402

# Each target is the argument list of one conversion from the native document. The list
# holds each writer that converts TeX math (MathML, OMML, the inline list,
# Typst, eqn, starmath) and each writer that keeps the TeX source.
TARGETS = {
    "html": ["-t", "html"],
    "html-plain": ["-t", "html", "--math-method=plain"],
    "native": ["-t", "native"],
    "plain": ["-t", "plain"],
    "markdown": ["-t", "markdown"],
    "markdown_strict": ["-t", "markdown_strict"],
    "commonmark": ["-t", "commonmark"],
    "gfm": ["-t", "gfm"],
    "rst": ["-t", "rst"],
    "org": ["-t", "org"],
    "asciidoc": ["-t", "asciidoc"],
    "latex": ["-t", "latex"],
    "typst": ["-t", "typst"],
    "ms": ["-t", "ms"],
    "man": ["-t", "man"],
    "jats": ["-t", "jats"],
    "docbook5": ["-t", "docbook5"],
    "tei": ["-t", "tei"],
    "icml": ["-t", "icml"],
    "ansi": ["-t", "ansi"],
    "mediawiki": ["-t", "mediawiki"],
    "dokuwiki": ["-t", "dokuwiki"],
    "textile": ["-t", "textile"],
    "rtf": ["-t", "rtf"],
    "docx": ["-t", "docx", "-o", "-"],
    "pptx": ["-t", "pptx", "-o", "-"],
    "odt": ["-t", "odt", "-o", "-"],
    "epub3": ["-t", "epub3", "-o", "-"],
}

# The parts of a package that hold the converted formulas.
PARTS = re.compile(
    r"word/document\.xml|ppt/slides/slide\d+\.xml|content\.xml|Formula-\d+/content\.xml"
    r"|EPUB/text/ch\d+\.xhtml"
)


# The slide XML of Weavon differs from the oracle for each input (the order
# of the namespace declarations), so a slide compares by its formulas and
# its text runs.
SLIDE_ITEMS = re.compile(rb"<m:oMathPara[ >].*?</m:oMathPara>|<m:oMath[ >].*?</m:oMath>|<a:t>.*?</a:t>", re.S)


def parts(package: bytes) -> bytes:
    """The text parts of a package, in archive order, or the bytes when they are no archive."""
    try:
        archive = zipfile.ZipFile(io.BytesIO(package))
    except zipfile.BadZipFile:
        return package
    with archive:
        out = []
        for name in archive.namelist():
            if not PARTS.fullmatch(name):
                continue
            data = archive.read(name)
            if name.startswith("ppt/slides/"):
                data = b"\n".join(SLIDE_ITEMS.findall(data))
            out.append(name.encode() + b"\n" + data)
        return b"\0".join(out)


def run(command: list[str], env: dict, args: list[str], data: bytes) -> tuple:
    result = subprocess.run(
        [*command, "-f", "native", *args],
        input=data,
        capture_output=True,
        env=env,
        timeout=600,
    )
    out = parts(result.stdout) if "-o" in args else result.stdout
    return result.returncode, out, result.stderr


def haskell_string(text: str) -> str:
    out = []
    for index, char in enumerate(text):
        if char in '"\\':
            out.append("\\" + char)
        elif " " <= char <= "~":
            out.append(char)
        else:
            out.append(f"\\{ord(char)}")
            if text[index + 1 : index + 2].isdigit():
                out.append("\\&")
    return '"' + "".join(out) + '"'


def document(formulas: list[str]) -> bytes:
    """A native document with one paragraph of inline math and one of display math for each formula."""
    blocks = [
        f"Para [ Math {kind} {haskell_string(formula)} ]"
        for formula in formulas
        for kind in ("InlineMath", "DisplayMath")
    ]
    return ("[ " + "\n, ".join(blocks) + "\n]\n").encode("utf-8")


def read_formulas(path: pathlib.Path) -> list[str]:
    lines = path.read_text(encoding="utf-8").splitlines()
    return [line for line in lines if line and not line.startswith("#")]


# The most formulas in one document. The oracle writes a package of 9,000
# formulas in more than 2 minutes.
CHUNK = 256


class Programs:
    def __init__(self, pandoc: str, weavon: str, mutate: str | None = None):
        self.pandoc = ([pandoc], {**os.environ, "GHCRTS": "-M3g"})
        self.weavon = ([weavon], {**os.environ, "WEAVON_COMPAT": "pandoc-3.14"})
        self.mutate = mutate

    def differ(self, target: str, formulas: list[str]) -> bool:
        args = TARGETS[target]
        want = run(*self.pandoc, args, document(formulas))
        if self.mutate == target:
            formulas = [formula + "y" for formula in formulas]
        got = run(*self.weavon, args, document(formulas))
        return want != got

    def check(self, target: str, formulas: list[str]) -> list[str]:
        """The formulas with different bytes, found by halving each document with different bytes."""
        if len(formulas) > CHUNK:
            return [f for start in range(0, len(formulas), CHUNK) for f in self.check(target, formulas[start : start + CHUNK])]
        if not self.differ(target, formulas):
            return []
        if len(formulas) == 1:
            return formulas
        half = len(formulas) // 2
        found = self.check(target, formulas[:half]) + self.check(target, formulas[half:])
        # A difference that only the formulas together give names each of them.
        return found or formulas


def compare(programs: Programs, formulas: list[str], targets: list[str], jobs: int) -> list:
    with concurrent.futures.ThreadPoolExecutor(max_workers=jobs) as pool:
        futures = {target: pool.submit(programs.check, target, formulas) for target in targets}
        return [(target, formula) for target in targets for formula in futures[target].result()]


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("formulas", nargs="?", default=str(pathlib.Path(__file__).with_name("text_mode.txt")))
    parser.add_argument("--weavon", default=str(ROOT / "target/debug/weavon"))
    parser.add_argument("--jobs", type=int, default=4)
    parser.add_argument("--target", action="append", choices=sorted(TARGETS))
    parser.add_argument("--self-test", action="store_true")
    options = parser.parse_args()
    pandoc = os.environ.get("WEAVON_ORACLE_PANDOC")
    version = oracle.checked_oracle(pandoc)
    if not pathlib.Path(options.weavon).is_file():
        raise SystemExit(f"{options.weavon} does not exist. Build weavon-cli or give --weavon.")
    formulas = read_formulas(pathlib.Path(options.formulas))
    targets = options.target or list(TARGETS)
    if options.self_test:
        sample = formulas[:1]
        missed = [t for t in targets if not Programs(pandoc, options.weavon, t).differ(t, sample)]
        print(f"self-test: {len(targets) - len(missed)} of {len(targets)} targets report the change")
        return 1 if missed else 0
    differences = compare(Programs(pandoc, options.weavon), formulas, targets, options.jobs)
    for target, formula in differences:
        print(f"{target}\t{formula}")
    print(f"{version}: {len(formulas)} formulas, {len(targets)} targets, {len(differences)} differences")
    return 1 if differences else 0


if __name__ == "__main__":
    sys.exit(main())

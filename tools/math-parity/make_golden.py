#!/usr/bin/env python3
"""Writes the expected results of the math torture suite from Pandoc 3.13.

Usage:
    python3 tools/math-parity/make_golden.py [PANDOC]

PANDOC is the Pandoc 3.13 program. The default is $WEAVON_ORACLE_PANDOC.
The script reads `crates/weavon-cli/tests/data/math/cases.txt` and writes
`crates/weavon-cli/tests/data/math/golden.json`. The test
`crates/weavon-cli/tests/math_parity.rs` compares Weavon with that file.
The shared definitions of the cases and targets are in this file only:
the Rust test reads them from `golden.json`.
"""

import concurrent.futures
import io
import json
import os
import pathlib
import re
import subprocess
import sys
import zipfile

ROOT = pathlib.Path(__file__).resolve().parents[2]
DATA = ROOT / "crates/weavon-cli/tests/data/math"

# Each target is a list of steps. Each step is the argument list of one
# conversion; the output of a step is the input of the next one. The first
# step reads the case with `-f FROM`.
TARGETS = {
    "native": [["-t", "native"]],
    "html": [["-t", "html"]],
    "html-plain": [["-t", "html", "--math-method=plain"]],
    "html-mathjax": [["-t", "html", "--mathjax"]],
    "html-katex": [["-t", "html", "--katex"]],
    "html-webtex": [["-t", "html", "--webtex"]],
    "html-gladtex": [["-t", "html", "--gladtex"]],
    "latex": [["-t", "latex"]],
    "typst": [["-t", "typst"]],
    "markdown": [["-t", "markdown"]],
    "latex-markdown": [["-t", "latex"], ["-f", "latex", "-t", "markdown"]],
    "html-markdown": [["-t", "html"], ["-f", "html", "-t", "markdown"]],
    "html-plain-markdown": [
        ["-t", "html", "--math-method=plain"],
        ["-f", "html", "-t", "markdown"],
    ],
}

# Targets whose output is a package. The expected value is the list of the
# math parts of the package (see `math_parts`).
PACKAGES = {
    "odt-formulas": ["-t", "odt"],
    "epub-math": ["-t", "epub3"],
}

DEEP_BRACES = "{" * 200 + "x" + "}" * 200


def read_cases():
    cases = []
    for line in (DATA / "cases.txt").read_text(encoding="utf-8").splitlines():
        if line.startswith("=== "):
            words = line[4:].split()
            source = "markdown"
            for word in words[1:]:
                if word.startswith("from="):
                    source = word[5:]
            cases.append({"name": words[0], "from": source, "lines": []})
        elif cases:
            cases[-1]["lines"].append(line)
    for case in cases:
        text = "\n".join(case.pop("lines")).strip("\n") + "\n"
        case["input"] = text.replace("DEEPBRACES", DEEP_BRACES)
    return cases


def run(pandoc, args, data):
    result = subprocess.run(
        [pandoc, *args],
        input=data,
        capture_output=True,
        env={**os.environ, "GHCRTS": "-M3g"},
        timeout=120,
    )
    return result.returncode, result.stdout, result.stderr.decode("utf-8", "replace")


def math_parts(name, package):
    """The math parts of a package: the content of each ODT formula object,
    or each `<math>` element of the EPUB text files, in archive order."""
    parts = []
    with zipfile.ZipFile(io.BytesIO(package)) as archive:
        for entry in archive.namelist():
            text = None
            if name == "odt-formulas" and re.fullmatch(r"Formula-\d+/content\.xml", entry):
                text = archive.read(entry).decode("utf-8")
                parts.append(text)
            elif name == "epub-math" and entry.startswith("EPUB/text/") and entry.endswith(".xhtml"):
                text = archive.read(entry).decode("utf-8")
                parts.extend(re.findall(r"<math.*?</math>", text, re.S))
    return parts


def expected(pandoc, case, target):
    data = case["input"].encode("utf-8")
    source = ["-f", case["from"]]
    if target in PACKAGES:
        code, out, err = run(pandoc, [*source, *PACKAGES[target], "-o", "-"], data)
        parts = math_parts(target, out) if code == 0 else []
        return {"code": code, "stdout": parts, "stderr": err}
    for index, step in enumerate(TARGETS[target]):
        args = [*source, *step] if index == 0 else step
        code, data, err = run(pandoc, args, data)
        if code != 0:
            break
    return {"code": code, "stdout": data.decode("utf-8", "replace"), "stderr": err}


def main():
    pandoc = sys.argv[1] if len(sys.argv) > 1 else os.environ.get("WEAVON_ORACLE_PANDOC")
    if not pandoc:
        sys.exit("Give the Pandoc 3.13 program or set WEAVON_ORACLE_PANDOC.")
    version = subprocess.run([pandoc, "--version"], capture_output=True, text=True).stdout
    if not version.startswith("pandoc 3.13"):
        sys.exit("The program is not Pandoc 3.13.")
    cases = read_cases()
    targets = [*TARGETS, *PACKAGES]
    jobs = {}
    with concurrent.futures.ThreadPoolExecutor(max_workers=4) as pool:
        for case in cases:
            for target in targets:
                jobs[(case["name"], target)] = pool.submit(expected, pandoc, case, target)
    golden = {
        "targets": {name: steps for name, steps in TARGETS.items()},
        "packages": PACKAGES,
        "cases": [
            {
                **case,
                "expected": {target: jobs[(case["name"], target)].result() for target in targets},
            }
            for case in cases
        ],
    }
    path = DATA / "golden.json"
    path.write_text(json.dumps(golden, indent=1, ensure_ascii=False) + "\n", encoding="utf-8")
    print(f"{path}: {len(cases)} cases, {len(targets)} targets")


if __name__ == "__main__":
    main()

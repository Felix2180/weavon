#!/usr/bin/env python3
"""Adds Pandoc 3.13 StarMath annotations to `crates/weavon-math/tests/starmath.tsv`.

Usage:
    python3 tools/math-parity/starmath_rows.py FORMULAS [PANDOC]

FORMULAS has one TeX formula on each line. The script writes each formula
as inline math and as display math in one Markdown document, converts the
document to ODT with Pandoc 3.13 (default: $WEAVON_ORACLE_PANDOC), and reads
the StarMath annotation of each formula object. It appends a row
`I|D<TAB>TEX<TAB>STARMATH` for each formula and mode that the file does not
have yet. An empty STARMATH means that Pandoc writes no annotation.
"""

import io
import os
import pathlib
import re
import subprocess
import sys
import zipfile

ROOT = pathlib.Path(__file__).resolve().parents[2]
TSV = ROOT / "crates/weavon-math/tests/starmath.tsv"


def annotations(pandoc, formulas):
    """The annotation of each formula, `None` when Pandoc writes no formula
    object (the TeX has an error). Each paragraph has a marker `QN`, so the
    order of the markers and the objects in `content.xml` gives the formula
    of each object."""
    document = "\n\n".join(
        f"Q{index} $${tex}$$" if mode == "D" else f"Q{index} ${tex}$"
        for index, (mode, tex) in enumerate(formulas)
    )
    package = subprocess.run(
        [pandoc, "-f", "markdown", "-t", "odt", "-o", "-"],
        input=document.encode("utf-8"),
        capture_output=True,
        check=True,
        env={**os.environ, "GHCRTS": "-M3g"},
    ).stdout
    result = [None] * len(formulas)
    with zipfile.ZipFile(io.BytesIO(package)) as archive:
        content = archive.read("content.xml").decode("utf-8")
        current = None
        for match in re.finditer(r"Q(\d+)(?=[ <])|xlink:href=\"(Formula-\d+)/\"", content):
            if match.group(1) is not None:
                current = int(match.group(1))
                continue
            xml = archive.read(f"{match.group(2)}/content.xml").decode("utf-8")
            star = re.search(r'<annotation encoding="StarMath 5.0">(.*?)\n%% TeX: ', xml, re.S)
            # An empty annotation has no row: an empty field means no annotation.
            result[current] = (star.group(1) or None) if star else ""
    return result


def main():
    if len(sys.argv) < 2:
        sys.exit(__doc__)
    pandoc = sys.argv[2] if len(sys.argv) > 2 else os.environ.get("WEAVON_ORACLE_PANDOC")
    if not pandoc:
        sys.exit("Give the Pandoc 3.13 program or set WEAVON_ORACLE_PANDOC.")
    known = {tuple(line.split("\t")[:2]) for line in TSV.read_text(encoding="utf-8").splitlines()}
    formulas = []
    for line in pathlib.Path(sys.argv[1]).read_text(encoding="utf-8").splitlines():
        tex = line.strip()
        if not tex or "\t" in tex or "$" in tex:
            continue
        for mode in ("I", "D"):
            if (mode, tex) not in known and (mode, tex) not in formulas:
                formulas.append((mode, tex))
    if not formulas:
        print("no new formulas")
        return
    stars = annotations(pandoc, formulas)
    added = 0
    with TSV.open("a", encoding="utf-8") as out:
        for (mode, tex), star in zip(formulas, stars):
            if star is None or "\n" in star:
                continue
            out.write(f"{mode}\t{tex}\t{star}\n")
            added += 1
    print(f"{added} rows added to {TSV}")


if __name__ == "__main__":
    main()

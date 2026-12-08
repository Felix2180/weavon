#!/usr/bin/env python3
"""Adds Pandoc StarMath annotations to `crates/weavon-math/tests/starmath.tsv`.

Usage:
    python3 tools/math-parity/starmath_rows.py FORMULAS [PANDOC]
    python3 tools/math-parity/starmath_rows.py --all [PANDOC]

FORMULAS has one TeX formula on each line. The script writes each formula
as inline math and as display math in one Markdown document, converts the
document to ODT with the declared oracle (default: $WEAVON_ORACLE_PANDOC), and reads
the StarMath annotation of each formula object. It appends a row
`I|D<TAB>TEX<TAB>STARMATH` for each formula and mode that the file does not
have yet. An empty STARMATH means that Pandoc writes no annotation.
`--all` runs the oracle again for each row of the file and writes the file
again. The first line of the file names the oracle (`# Oracle: VERSION`).
"""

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


HEADER = "# Oracle: "
BATCH = 400


def rows():
    """The rows of the file as `(mode, tex, star)`, without the header line."""
    lines = TSV.read_text(encoding="utf-8").splitlines()
    return [tuple(line.split("\t", 2)) for line in lines if not line.startswith("#")]


def write(version, entries):
    """Writes the header and each `(mode, tex, star)` entry with an annotation."""
    kept = [(mode, tex, star) for mode, tex, star in entries if star is not None and "\n" not in star]
    text = "".join(f"{mode}\t{tex}\t{star}\n" for mode, tex, star in kept)
    TSV.write_text(f"{HEADER}{version}\n{text}", encoding="utf-8")
    return len(kept)


def main():
    if len(sys.argv) < 2:
        sys.exit(__doc__)
    pandoc = sys.argv[2] if len(sys.argv) > 2 else os.environ.get("WEAVON_ORACLE_PANDOC")
    version = oracle.checked_oracle(pandoc)
    known_rows = rows()
    if sys.argv[1] == "--all":
        formulas = [(mode, tex) for mode, tex, _ in known_rows]
        stars = []
        for start in range(0, len(formulas), BATCH):
            stars.extend(annotations(pandoc, formulas[start:start + BATCH]))
        kept = write(version, [(mode, tex, star) for (mode, tex), star in zip(formulas, stars)])
        print(f"{TSV}: {kept} of {len(formulas)} rows have an annotation of {version}")
        return
    known = {(mode, tex) for mode, tex, _ in known_rows}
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
    new = [(mode, tex, star) for (mode, tex), star in zip(formulas, stars)]
    before = len(known_rows)
    kept = write(version, [*known_rows, *new])
    print(f"{kept - before} rows added to {TSV}")


if __name__ == "__main__":
    main()

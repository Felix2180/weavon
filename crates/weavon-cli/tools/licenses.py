#!/usr/bin/env python3
"""Write crates/weavon-cli/licenses.tsv, the third-party crates and works of the weavon program.

    python3 -I crates/weavon-cli/tools/licenses.py           write the file
    python3 -I crates/weavon-cli/tools/licenses.py --check   exit 1 when the file is stale

The crates come from `cargo tree` of `weavon-cli` with the default features,
for each target of the release workflow. Build and dev dependencies and
procedural macros are not linked, so they are not in the list. The works come
from the rows of THIRD_PARTY_NOTICES.md that link a licence text in
third_party/licences/, except rows for material that is not in the program.

Each licence is an SPDX expression. The tool stops on a licence that it cannot
map to SPDX, so a new notice row needs a decision here.

`weavon help licenses` prints the rows for the target of the build. build.rs
keeps the rows whose last column is empty or names that target.
"""

from __future__ import annotations

import argparse
import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
OUT = ROOT / "crates/weavon-cli/licenses.tsv"
RELEASE = ROOT / ".github/workflows/release.yml"
NOTICES = ROOT / "THIRD_PARTY_NOTICES.md"

SPDX_IDS = {
    "0BSD", "Apache-2.0", "BSD-2-Clause", "BSD-3-Clause", "BSL-1.0", "CC0-1.0", "ISC",
    "LLVM-exception", "MIT", "MIT-0", "NCSA", "OFL-1.1", "Unicode-3.0", "Unlicense", "WTFPL", "Zlib",
}
PROSE_CELL_SPDX = {
    "Unicode License v3": "Unicode-3.0",
    "W3C permissive derivative-work grant": "LicenseRef-W3C-entity-set",
    "MIT, BSD-3-Clause, NCSA, WTFPL (per file)": "MIT AND BSD-3-Clause AND NCSA AND WTFPL",
}
MIXED_ROW_WORK_SPDX = {
    "emojis": "BSD-3-Clause",
    "gemoji": "MIT",
    "tex-hyphen": "MIT AND BSD-3-Clause AND LicenseRef-hyph-en-us",
}
TARGET_NAME_PART_OF_WORK = {"musl": "-linux-musl"}
NOT_IN_PROGRAM = re.compile(r"not in the (?:repository or the )?binary|tests only|documentation site only")
LICENCE_LINK = re.compile(r"third_party/licences/([A-Za-z0-9_.-]+)\.txt")
TREE_LINE = re.compile(r"^(?P<name>\S+) v(?P<version>\S+)(?P<path> \(.*\))?\t(?P<licence>.*?)(?: \(\*\))?$")


def spdx(expression: str, what: str) -> str:
    expression = expression.replace("/", " OR ").strip()
    for term in re.split(r"\s+(?:AND|OR|WITH)\s+|[()]", expression):
        term = term.strip()
        if term and term not in SPDX_IDS and not term.startswith("LicenseRef-"):
            raise SystemExit(f"licenses.py: {what}: '{term}' is not a known SPDX id (add it to SPDX_IDS after a review)")
    return expression


def release_targets() -> list[str]:
    targets = re.findall(r"^\s+- target: (\S+)$", RELEASE.read_text(encoding="utf-8"), re.MULTILINE)
    if not targets:
        raise SystemExit(f"licenses.py: no `- target:` line in {RELEASE.relative_to(ROOT)}")
    return targets


def crates(targets: list[str]) -> dict[tuple[str, str], tuple[str, set[str]]]:
    found: dict[tuple[str, str], tuple[str, set[str]]] = {}
    for target in targets:
        out = subprocess.run(
            ["cargo", "tree", "--locked", "--color", "never", "-p", "weavon-cli", "-e", "normal,no-proc-macro",
             "--target", target, "--prefix", "none", "-f", "{p}\t{l}"],
            cwd=ROOT, capture_output=True, text=True, check=True,
        ).stdout
        for line in out.splitlines():
            m = TREE_LINE.match(line)
            if not m:
                raise SystemExit(f"licenses.py: cannot read the cargo tree line {line!r}")
            if m["path"]:
                continue
            key = (m["name"], m["version"])
            licence = spdx(m["licence"], f"crate {m['name']} {m['version']}")
            found.setdefault(key, (licence, set()))[1].add(target)
    return found


def works(crate_names: set[str]) -> dict[str, str]:
    found: dict[str, str] = {}
    for line in NOTICES.read_text(encoding="utf-8").splitlines():
        cells = [cell.strip() for cell in line.strip().strip("|").split(" | ")]
        if not line.startswith("| ") or len(cells) != 5 or NOT_IN_PROGRAM.search(line):
            continue
        stems = [s for s in dict.fromkeys(LICENCE_LINK.findall(cells[4])) if s not in crate_names]
        cell = PROSE_CELL_SPDX.get(cells[2], cells[2])
        for stem in stems:
            licence = MIXED_ROW_WORK_SPDX.get(stem) or spdx(cell, f"THIRD_PARTY_NOTICES.md row of {stem}")
            if found.setdefault(stem, licence) != licence:
                raise SystemExit(f"licenses.py: {stem} has two licences, {found[stem]} and {licence}")
    return found


def table() -> str:
    targets = release_targets()
    linked = crates(targets)
    lines = ["targets\t" + ",".join(targets)]
    for (name, version), (licence, on) in sorted(linked.items()):
        lines.append("\t".join(("crate", name, version, licence, "" if len(on) == len(targets) else ",".join(t for t in targets if t in on))))
    for stem, licence in sorted(works({name for name, _ in linked}).items(), key=lambda item: item[0].lower()):
        part = TARGET_NAME_PART_OF_WORK.get(stem)
        lines.append("\t".join(("work", stem, "", licence, ",".join(t for t in targets if part in t) if part else "")))
    return "\n".join(lines) + "\n"


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--check", action="store_true", help="exit 1 when the stored file is stale")
    args = parser.parse_args(argv)
    text = table()
    if args.check:
        if not OUT.is_file() or OUT.read_text(encoding="utf-8") != text:
            print("crates/weavon-cli/licenses.tsv is stale; run python3 -I crates/weavon-cli/tools/licenses.py", file=sys.stderr)
            return 1
        return 0
    OUT.write_text(text, encoding="utf-8")
    return 0


if __name__ == "__main__":
    sys.exit(main())

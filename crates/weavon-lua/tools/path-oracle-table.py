#!/usr/bin/env python3
"""Writes the table of the functions of the Lua module `pandoc.path`.

Usage:

    python3 -I crates/weavon-lua/tools/path-oracle-table.py LOG PLATFORM

LOG is the output of a probe that ran a Lua filter with the oracle on PLATFORM
(`windows` or `unix`). Each line of the probe that starts with `ROW` and holds
a call of a path function is a row of the table. The script writes
`crates/weavon-lua/tests/data/path-PLATFORM.tsv`. A row has four fields that a
tab separates: the case id, the function, the arguments and the result. A
string is in double quotes, and a byte outside 32 to 126 is `\\xNN`.
"""

import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
FUNCTIONS = (
    "directory", "filename", "is_absolute", "is_relative", "normalize", "split", "split_extension",
    "join", "make_relative", "make_relative_unsafe", "div", "add",
)


def main():
    log, platform = sys.argv[1], sys.argv[2]
    rows = []
    with open(log, encoding="utf-8") as handle:
        for line in handle:
            fields = line.rstrip("\n").split("\t")
            if len(fields) == 5 and fields[0] == "ROW" and fields[2] in FUNCTIONS:
                rows.append("\t".join(fields[1:]))
    out = os.path.join(HERE, "..", "tests", "data", f"path-{platform}.tsv")
    with open(out, "w", encoding="utf-8", newline="\n") as handle:
        handle.write("\n".join(rows) + "\n")
    print(f"{len(rows)} rows in {out}")


main()

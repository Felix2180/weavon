#!/usr/bin/env python3
"""Writes src/ucd/table.rs from two UnicodeData.txt files.

Usage: ucd_table.py UnicodeData-16.0.0.txt UnicodeData-15.1.0.txt OUTPUT.rs

Get the files from https://www.unicode.org/Public/16.0.0/ucd/UnicodeData.txt
and https://www.unicode.org/Public/15.1.0/ucd/UnicodeData.txt.
Pandoc 3.13 uses the Unicode 15.1 tables of GHC, so the table keeps both
versions. Each row is one `u32`:

    bits  0..21  the first code point of the run
    bits 21..26  the general category in Unicode 16.0.0
    bits 26..31  the general category in Unicode 15.1.0

A run lasts until the start of the next row. The category numbers follow
the order of the Haskell type `GeneralCategory`.
"""
import sys

CATEGORIES = [
    "Lu", "Ll", "Lt", "Lm", "Lo", "Mn", "Mc", "Me", "Nd", "Nl", "No",
    "Pc", "Pd", "Ps", "Pe", "Pi", "Pf", "Po", "Sm", "Sc", "Sk", "So",
    "Zs", "Zl", "Zp", "Cc", "Cf", "Cs", "Co", "Cn",
]
MAX = 0x110000


def categories(path):
    """Returns a list with the category number of each code point."""
    table = [CATEGORIES.index("Cn")] * MAX
    first = None
    for line in open(path, encoding="utf-8"):
        fields = line.split(";")
        code, name, category = int(fields[0], 16), fields[1], fields[2]
        if name.endswith(", First>"):
            first = code
            continue
        start = first if name.endswith(", Last>") else code
        first = None
        number = CATEGORIES.index(category)
        for point in range(start, code + 1):
            table[point] = number
    return table


def main():
    new, old = categories(sys.argv[1]), categories(sys.argv[2])
    rows = []
    previous = None
    for point in range(MAX):
        pair = (new[point], old[point])
        if pair != previous:
            rows.append(point | (pair[0] << 21) | (pair[1] << 26))
            previous = pair
    with open(sys.argv[3], "w", encoding="utf-8") as out:
        out.write("//! The general categories of Unicode 16.0.0 and 15.1.0, from `UnicodeData.txt`.\n")
        out.write("//! `tools/ucd_table.py` writes this file. Do not edit it.\n\n")
        out.write("/// The runs of equal categories: the first code point in bits 0 to 20,\n")
        out.write("/// the Unicode 16.0.0 category in bits 21 to 25 and the Unicode 15.1.0\n")
        out.write("/// category in bits 26 to 30.\n")
        out.write("pub(super) static RUNS: [u32; %d] = [\n" % len(rows))
        for index in range(0, len(rows), 6):
            chunk = rows[index:index + 6]
            out.write("    " + " ".join("0x%08X," % row for row in chunk) + "\n")
        out.write("];\n")


main()

#!/usr/bin/env python3
"""Write a table of authorities from the citations in a legal brief.

    weavon brief.docx -t gfm --wrap=none -o brief.md
    python3 tools/recipes/authorities.py brief.md -o authorities.md

The script finds case citations with the case name in italics
(*Name v. Name*, 347 U.S. 483 (1954)), United States Code sections
(42 U.S.C. § 1983) and Code of Federal Regulations sections
(29 C.F.R. § 1630.2). For each authority it lists the headings of the brief
where the citation is, in the order of the brief.
"""

from __future__ import annotations

import argparse
import re
import sys
from collections import defaultdict
from pathlib import Path

CASE = re.compile(
    r"(?P<mark>[*_])(?P<name>[^*_\n]+?\sv\.\s[^*_\n]+?)(?P=mark),\s+(?P<volume>\d+)\s+(?P<reporter>[A-Z][A-Za-z0-9.]*(?:\s[A-Z0-9][A-Za-z0-9.]*)*)\s+"
    r"(?P<page>\d+)(?:,\s*\d+(?:-\d+)?)?\s+\((?P<court>[^()]*?)\s?(?P<year>\d{4})\)"
)
CODE = re.compile(r"(?P<title>\d+)\s+(?P<code>U\.S\.C\.|C\.F\.R\.)\s+§§?\s*(?P<section>[\w-]+(?:\.[\w-]+)*(?:\(\w+\))*)")
HEADING = re.compile(r"^#{1,6}\s+(.*?)\s*#*\s*$")
EMPHASIS = re.compile(r"[*_]")
GROUPS = {"U.S.C.": "Statutes", "C.F.R.": "Regulations"}


def authorities(markdown: str) -> dict[str, dict[str, list[str]]]:
    found: dict[str, dict[str, list[str]]] = {"Cases": defaultdict(list), "Statutes": defaultdict(list), "Regulations": defaultdict(list)}
    heading = "Front matter"
    for raw in markdown.splitlines():
        match = HEADING.match(raw)
        if match:
            heading = EMPHASIS.sub("", match.group(1))
            continue
        for case in CASE.finditer(raw):
            court = f"{case['court']} " if case["court"] else ""
            entry = f"*{case['name']}*, {case['volume']} {case['reporter']} {case['page']} ({court}{case['year']})"
            if heading not in found["Cases"][entry]:
                found["Cases"][entry].append(heading)
        for code in CODE.finditer(raw):
            entry = f"{code['title']} {code['code']} § {code['section']}"
            places = found[GROUPS[code["code"]]][entry]
            if heading not in places:
                places.append(heading)
    return found


def section_key(entry: str) -> list:
    return [int(part) if part.isdigit() else part for part in re.split(r"(\d+)", entry)]


def table(found: dict[str, dict[str, list[str]]]) -> str:
    lines = ["# Table of authorities"]
    for group, entries in found.items():
        if not entries:
            continue
        lines += ["", f"## {group}", ""]
        order = sorted(entries, key=lambda e: e.lstrip("*").lower()) if group == "Cases" else sorted(entries, key=section_key)
        lines += [f"- {entry}: {', '.join(entries[entry])}" for entry in order]
    return "\n".join(lines) + "\n"


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="Write a table of authorities from the citations in a Markdown brief.")
    parser.add_argument("brief", type=Path, help="Markdown file, or - for standard input")
    parser.add_argument("-o", "--output", type=Path, help="Markdown file (default: standard output)")
    args = parser.parse_args(argv)
    text = sys.stdin.read() if str(args.brief) == "-" else args.brief.read_text(encoding="utf-8")
    result = table(authorities(text))
    if args.output:
        args.output.write_text(result, encoding="utf-8")
    else:
        sys.stdout.write(result)
    return 0


if __name__ == "__main__":
    sys.exit(main())

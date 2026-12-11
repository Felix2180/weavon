#!/usr/bin/env python3
"""Join a statement table and a ledger table on exact keys and report each difference.

    python3 tools/recipes/reconcile.py statement.csv ledger.csv --key ref --compare amount -o report.md
    weavon report.md -o report.pdf

The report lists matched rows, rows only in the statement, rows only in the
ledger and rows with a different value. Two decimal values are equal when they
are the same number, so 12.5 and 12.50 match. The exit code is 0 when all rows
match, 1 when a row is missing or different, and 2 for an input error.
"""

from __future__ import annotations

import argparse
import csv
import sys
from dataclasses import dataclass
from decimal import Decimal, InvalidOperation
from pathlib import Path

Key = tuple[str, ...]


class InputError(Exception):
    pass


@dataclass(frozen=True)
class Result:
    matched: list[Key]
    only_statement: list[Key]
    only_ledger: list[Key]
    different: list[tuple[Key, str, str, str]]


def load(path: Path, keys: list[str], compare: list[str]) -> dict[Key, dict[str, str]]:
    with path.open(newline="", encoding="utf-8-sig") as handle:
        reader = csv.DictReader(handle)
        missing = [name for name in keys + compare if name not in (reader.fieldnames or [])]
        if missing:
            raise InputError(f"{path}: no column {', '.join(missing)}")
        rows: dict[Key, dict[str, str]] = {}
        for line, row in enumerate(reader, 2):
            key = tuple(row[name].strip() for name in keys)
            if key in rows:
                raise InputError(f"{path}:{line}: the key {' / '.join(key)} is in more than one row")
            rows[key] = row
    return rows


def same(a: str, b: str) -> bool:
    try:
        return Decimal(a.strip()) == Decimal(b.strip())
    except InvalidOperation:
        return a.strip() == b.strip()


def reconcile(statement: dict[Key, dict[str, str]], ledger: dict[Key, dict[str, str]], compare: list[str]) -> Result:
    matched, different = [], []
    for key in sorted(statement.keys() & ledger.keys()):
        changes = [(key, name, statement[key][name], ledger[key][name]) for name in compare if not same(statement[key][name], ledger[key][name])]
        if changes:
            different += changes
        else:
            matched.append(key)
    return Result(matched, sorted(statement.keys() - ledger.keys()), sorted(ledger.keys() - statement.keys()), different)


def cell(text: str) -> str:
    return text.replace("\\", "\\\\").replace("|", "\\|")


def report(result: Result, keys: list[str]) -> str:
    key_header = " | ".join(keys)
    lines = [
        "# Reconciliation",
        "",
        f"- Matched: {len(result.matched)}",
        f"- Only in the statement: {len(result.only_statement)}",
        f"- Only in the ledger: {len(result.only_ledger)}",
        f"- Different values: {len(result.different)}",
    ]
    for title, rows in (("Only in the statement", result.only_statement), ("Only in the ledger", result.only_ledger)):
        if rows:
            lines += ["", f"## {title}", "", f"| {key_header} |", "|" + " --- |" * len(keys)]
            lines += ["| " + " | ".join(cell(part) for part in key) + " |" for key in rows]
    if result.different:
        lines += ["", "## Different values", "", f"| {key_header} | Column | Statement | Ledger |", "|" + " --- |" * (len(keys) + 3)]
        lines += [
            "| " + " | ".join(cell(part) for part in (*key, name, ours, theirs)) + " |"
            for key, name, ours, theirs in result.different
        ]
    return "\n".join(lines) + "\n"


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="Join a statement and a ledger on exact keys and report each difference.")
    parser.add_argument("statement", type=Path)
    parser.add_argument("ledger", type=Path)
    parser.add_argument("--key", action="append", required=True, help="key column; repeat for a compound key")
    parser.add_argument("--compare", action="append", default=[], help="column to compare; repeat for more columns")
    parser.add_argument("-o", "--output", type=Path, help="Markdown report (default: standard output)")
    args = parser.parse_args(argv)
    try:
        result = reconcile(load(args.statement, args.key, args.compare), load(args.ledger, args.key, args.compare), args.compare)
    except (OSError, UnicodeDecodeError, csv.Error, InputError) as error:
        print(f"reconcile: {error}", file=sys.stderr)
        return 2
    text = report(result, args.key)
    if args.output:
        args.output.write_text(text, encoding="utf-8")
    else:
        sys.stdout.write(text)
    return 1 if result.only_statement or result.only_ledger or result.different else 0


if __name__ == "__main__":
    sys.exit(main())

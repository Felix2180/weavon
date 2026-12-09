#!/usr/bin/env python3
"""Check the index and the sections of the decision records in docs/adr/."""

from __future__ import annotations

import argparse
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
RECORD_NAME = re.compile(r"^\d{4}-[a-z0-9-]+\.md$")
LINK = re.compile(r"\]\(([^)#\s]+)(?:#[^)]*)?\)")
REQUIRED_SECTIONS = ("## Decision", "## Rejected options")
STATUS = re.compile(r"^Status\. (\w+)\.", re.MULTILINE)
STATUS_VALUES = ("Proposed", "Accepted")
STORAGE_RECORD = "0008-storage-modes.md"
STORAGE_MODES = ("WholeDocument", "WindowedStream", "EditOverlay")


def local_links(text: str) -> set[str]:
    return {target for target in LINK.findall(text) if "/" not in target and ":" not in target}


def check(folder: Path) -> list[str]:
    index = folder / "README.md"
    if not index.is_file():
        return [f"{index}: missing"]
    named = local_links(index.read_text(encoding="utf-8"))
    errors = [f"README.md names {name}, which does not exist" for name in sorted(named) if not (folder / name).is_file()]
    records = sorted(path for path in folder.iterdir() if RECORD_NAME.match(path.name))
    errors += [f"{path.name}: not in README.md" for path in records if path.name not in named]
    for path in records:
        text = path.read_text(encoding="utf-8")
        lines = set(text.splitlines())
        errors += [f"{path.name}: no {section!r} section" for section in REQUIRED_SECTIONS if section not in lines]
        status = STATUS.search(text)
        if status is None:
            errors.append(f"{path.name}: no 'Status.' line")
        elif status.group(1) not in STATUS_VALUES:
            errors.append(f"{path.name}: status {status.group(1)!r} is not one of {', '.join(STATUS_VALUES)}")
    storage = folder / STORAGE_RECORD
    if not storage.is_file():
        errors.append(f"{STORAGE_RECORD}: missing")
    else:
        lines = set(storage.read_text(encoding="utf-8").splitlines())
        errors += [f"{STORAGE_RECORD}: no section for {mode}" for mode in STORAGE_MODES if f"### {mode}" not in lines]
    return errors


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--root", type=Path, default=ROOT, help="the repository root that holds docs/adr/")
    args = parser.parse_args(argv)
    folder = args.root / "docs/adr"
    errors = check(folder)
    for error in errors:
        print(f"check_adrs: {error}", file=sys.stderr)
    if errors:
        return 1
    count = sum(1 for path in folder.iterdir() if RECORD_NAME.match(path.name))
    print(f"check_adrs: {count} records are in the index and have a known status and each required section")
    return 0


if __name__ == "__main__":
    sys.exit(main())

#!/usr/bin/env python3
from __future__ import annotations

import argparse
import datetime
import re
import sys
from pathlib import Path
from typing import NamedTuple

ROOT = Path(__file__).resolve().parents[2]
FRAGMENT_DIR = "changelog.d"
UNRELEASED = "## [Unreleased]"
SECTION = "### "
DESCRIPTION = "Join the fragments in changelog.d/ into the [Unreleased] text of CHANGELOG.md."

Sections = dict[str | None, list[str]]


class FragmentError(ValueError):
    pass


class Changelog(NamedTuple):
    head: str
    unreleased: str
    rest: str


def split_unreleased(text: str) -> Changelog:
    start = text.find(UNRELEASED + "\n")
    if start < 0:
        raise FragmentError(f"CHANGELOG.md has no '{UNRELEASED}' heading")
    body_start = start + len(UNRELEASED) + 1
    end = re.compile(r"^## ", re.MULTILINE).search(text, body_start)
    body_end = end.start() if end else len(text)
    return Changelog(text[:body_start], text[body_start:body_end], text[body_end:])


def parse(body: str, source: str, *, fragment: bool) -> Sections:
    sections: Sections = {}
    heading: str | None = None
    lines: list[str] = []

    def close() -> None:
        block = "\n".join(lines).strip("\n")
        if heading is None and not block:
            return
        if heading is None and fragment:
            raise FragmentError(f"{source}: text comes before the first '{SECTION}' heading")
        if not block:
            raise FragmentError(f"{source}: heading '{heading}' has no entry")
        sections.setdefault(heading, []).append(block)

    for line in body.splitlines():
        if line.startswith(SECTION):
            close()
            heading, lines = line[len(SECTION):].strip(), []
        else:
            lines.append(line)
    close()
    return sections


def merge(parts: list[Sections]) -> Sections:
    merged: Sections = {}
    for part in parts:
        for heading, blocks in part.items():
            merged.setdefault(heading, []).extend(blocks)
    return merged


def render(sections: Sections) -> str:
    chunks = []
    for heading, blocks in sections.items():
        body = "\n".join(blocks)
        chunks.append(body if heading is None else f"{SECTION}{heading}\n\n{body}")
    return "\n\n".join(chunks)


def fragment_paths(root: Path) -> list[Path]:
    folder = root / FRAGMENT_DIR
    if not folder.is_dir():
        return []
    # `._*` files are AppleDouble metadata that macOS writes on exFAT and FAT drives.
    return sorted(p for p in folder.glob("*.md") if p.name != "README.md" and not p.name.startswith("._"))


def unreleased_text(root: Path) -> str:
    body = split_unreleased((root / "CHANGELOG.md").read_text(encoding="utf-8")).unreleased
    parts = [parse(body, "CHANGELOG.md [Unreleased]", fragment=False)]
    for path in fragment_paths(root):
        parts.append(parse(path.read_text(encoding="utf-8"), path.relative_to(root).as_posix(), fragment=True))
    return render(merge(parts))


def release(root: Path, version: str, date: str) -> None:
    changelog = root / "CHANGELOG.md"
    text = unreleased_text(root)
    if not text:
        raise FragmentError("[Unreleased] and changelog.d/ are empty, so there is nothing to release")
    head, _, rest = split_unreleased(changelog.read_text(encoding="utf-8"))
    changelog.write_text(f"{head}\n## [{version}] - {date}\n\n{text}\n\n{rest}", encoding="utf-8")
    for path in fragment_paths(root):
        path.unlink()


def split(root: Path, name: str) -> Path:
    changelog = root / "CHANGELOG.md"
    target = root / FRAGMENT_DIR / f"{name}.md"
    if target.exists():
        raise FragmentError(f"{target.relative_to(root).as_posix()} already exists")
    head, body, rest = split_unreleased(changelog.read_text(encoding="utf-8"))
    text = render(parse(body, "CHANGELOG.md [Unreleased]", fragment=True))
    if not text:
        raise FragmentError("[Unreleased] in CHANGELOG.md has no lines to move")
    target.write_text(text + "\n", encoding="utf-8")
    changelog.write_text(f"{head}\n{rest}", encoding="utf-8")
    return target


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=DESCRIPTION)
    parser.add_argument("--root", type=Path, default=ROOT)
    mode = parser.add_mutually_exclusive_group(required=True)
    mode.add_argument("--check", action="store_true", help="print the [Unreleased] text that a release gets")
    mode.add_argument("--release", metavar="VERSION", help="write the section of VERSION and delete the fragments")
    mode.add_argument("--split", metavar="NAME", help="move the [Unreleased] lines into changelog.d/NAME.md")
    parser.add_argument("--date", default=datetime.date.today().isoformat(), help="release date (default: today)")
    args = parser.parse_args(argv)
    try:
        if args.check:
            text = unreleased_text(args.root)
            if text:
                print(text)
        elif args.release:
            release(args.root, args.release, args.date)
        else:
            print(split(args.root, args.split).relative_to(args.root).as_posix())
    except (FragmentError, OSError) as error:
        print(f"join.py: {error}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())

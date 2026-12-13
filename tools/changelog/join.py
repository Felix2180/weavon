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
# A released section keeps the values of its release, so `--release` drops the fact markers.
FACT_SPAN = re.compile(r"<!--\s*fact:[A-Za-z0-9_.-]+\s*-->(.*?)<!--\s*/fact\s*-->", re.S)
DESCRIPTION = "Join the fragments in changelog.d/ into the [Unreleased] text of CHANGELOG.md."

# The text rules of AGENTS.md for release text. The fragments and the release notes of a tag use them.
FORBIDDEN_CHARS = {
    "!": "exclamation mark",
    "\u2014": "em dash",
    "\u2013": "en dash",
    "\u2018": "curly quote",
    "\u2019": "curly quote",
    "\u201c": "curly quote",
    "\u201d": "curly quote",
}
BANNED_TERMS = re.compile(
    r"\b("
    r"print[- ]grade|hardened|hardening|ergonomics?|fidelity|"
    r"seamless(ly)?|revolutionary|revolutioni[sz]e|elevate[sd]?|blazing(ly)?|"
    r"game[- ]chang(ing|er)|cutting[- ]edge|unleash|supercharge|effortless(ly)?|"
    r"world[- ]class|best[- ]in[- ]class|next[- ]gen(eration)?|delve|turbocharge|"
    r"lightning[- ]fast|mind[- ]blowing|groundbreaking|reimagined|"
    r"workstream|coordinator|randoc|vertir|wave\s+(?:\d+|[a-z])"
    r")\b",
    re.IGNORECASE,
)
UNPROVED_CLAIMS = re.compile(
    r"\b(zero\s+bugs|bug[- ]free|100%\s+(?:compatible|parity)|"
    r"every\s+remaining\s+unit\s+is\s+an?\s+intentional)\b",
    re.IGNORECASE,
)
# A colon at the end of a paragraph can introduce a list. A colon with text after it is in the middle of a sentence.
MID_SENTENCE_COLON = re.compile(r"\S: \S")
BLOCK_START = re.compile(r"(#{1,6} |[-*+] |\d+[.)] |>|\|)")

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


class Paragraph(NamedTuple):
    """The prose of one list item or paragraph on one line, and the source line of each character."""

    text: str
    lines: list[int]


def paragraphs(text: str) -> list[Paragraph]:
    """Returns the prose of each paragraph of Markdown text, without code, comments and URLs.

    A paragraph joins the lines that wrap one list item or paragraph, so a rule also sees a
    sentence that continues on the next line. A code span and a URL become one placeholder word.
    """
    text = re.sub(r"<!--.*?-->", lambda match: "\n" * match.group(0).count("\n"), text, flags=re.DOTALL)
    joined: list[Paragraph] = []
    fenced = False
    for number, line in enumerate(text.splitlines(), start=1):
        stripped = line.strip()
        fence = stripped.startswith(("```", "~~~"))
        fenced ^= fence
        if fence or fenced or not stripped:
            joined.append(Paragraph("", []))
        elif joined and joined[-1].text and not BLOCK_START.match(stripped) and not joined[-1].text.startswith("#"):
            last = joined[-1]
            joined[-1] = Paragraph(f"{last.text} {stripped}", last.lines + [number] * (len(stripped) + 1))
        else:
            joined.append(Paragraph(stripped, [number] * len(stripped)))
    prose = []
    for paragraph in joined:
        clean, lines, at = "", [], 0
        for match in re.finditer(r"`[^`]*`|https?://\S+", paragraph.text):
            word = "CODE" if match.group(0).startswith("`") else "URL"
            clean += paragraph.text[at:match.start()] + word
            lines += paragraph.lines[at:match.start()] + [paragraph.lines[match.start()]] * len(word)
            at = match.end()
        clean += paragraph.text[at:]
        lines += paragraph.lines[at:]
        if clean:
            prose.append(Paragraph(clean, lines))
    return prose


def style_errors(text: str) -> list[str]:
    """Returns each break of the text rules of AGENTS.md, as 'line N: ...'."""
    errors = []
    for paragraph in paragraphs(text):
        found = [
            (paragraph.text.index(char), f"forbidden {label} ({char!r})")
            for char, label in FORBIDDEN_CHARS.items()
            if char in paragraph.text
        ]
        if match := BANNED_TERMS.search(paragraph.text):
            found.append((match.start(), f"banned marketing or internal term {match.group(0)!r}"))
        if match := UNPROVED_CLAIMS.search(paragraph.text):
            found.append((match.start(), f"unproved blanket claim {match.group(0)!r}"))
        if match := MID_SENTENCE_COLON.search(paragraph.text):
            found.append((match.start() + 1, f"a colon in the middle of a sentence ({match.group(0)!r})"))
        errors += [f"line {paragraph.lines[offset]}: contains {what}" for offset, what in found]
    return errors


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
    errors = []
    for path in fragment_paths(root):
        source, text = path.relative_to(root).as_posix(), path.read_text(encoding="utf-8")
        parts.append(parse(text, source, fragment=True))
        errors += [f"{source}: {error}" for error in style_errors(text)]
    if errors:
        raise FragmentError("\n".join(errors))
    return render(merge(parts))


def release(root: Path, version: str, date: str) -> None:
    changelog = root / "CHANGELOG.md"
    text = FACT_SPAN.sub(r"\1", unreleased_text(root))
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

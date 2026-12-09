"""Count the fonts that a set of DOCX files use, and which of them have a proved open font.

A font has a proved open font when a result file of metric_widths.py has one
pair for it with a usable open font and 1,000 of 1,000 equal strings in each
face that it measured. An open font of the manifest is its own open font.
"""

from __future__ import annotations

import argparse
import json
import re
import sys
import zipfile
from collections import Counter
from dataclasses import dataclass, field
from pathlib import Path
from xml.etree import ElementTree

PART_LIMIT = 64 * 1024 * 1024
PARTS = re.compile(
    r"word/(document|styles|numbering|footnotes|endnotes|comments|header\d*|footer\d*)\.xml|word/theme/theme\d*\.xml"
)
W = "{http://schemas.openxmlformats.org/wordprocessingml/2006/main}"
A = "{http://schemas.openxmlformats.org/drawingml/2006/main}"
NAMED_SLOTS = {"ascii": "latin", "hAnsi": "latin", "eastAsia": "eastAsia", "cs": "cs"}
THEME_SLOTS = {
    "asciiTheme": "latin", "hAnsiTheme": "latin", "eastAsiaTheme": "eastAsia", "cstheme": "cs"
}
THEME_TAGS = {"latin": f"{A}latin", "eastAsia": f"{A}ea", "cs": f"{A}cs"}


class CensusError(Exception):
    pass


@dataclass
class Document:
    fonts: dict[str, set[str]] = field(default_factory=dict)

    def add(self, name: str, slot: str) -> None:
        name = name.strip()
        if name:
            self.fonts.setdefault(name, set()).add(slot)


def read_parts(path: Path) -> dict[str, bytes]:
    try:
        with zipfile.ZipFile(path) as archive:
            parts = {}
            for info in archive.infolist():
                if not PARTS.fullmatch(info.filename):
                    continue
                if info.file_size > PART_LIMIT:
                    raise CensusError(f"{path}: {info.filename} is larger than {PART_LIMIT} bytes")
                parts[info.filename] = archive.read(info)
            return parts
    except (OSError, zipfile.BadZipFile, RuntimeError) as error:
        raise CensusError(f"{path}: cannot read the DOCX: {error}") from error


def theme_fonts(xml: bytes) -> dict[tuple[str, str], str]:
    root = ElementTree.fromstring(xml)
    found = {}
    for scheme, element in (("major", root.find(f".//{A}majorFont")), ("minor", root.find(f".//{A}minorFont"))):
        if element is None:
            continue
        for slot, tag in THEME_TAGS.items():
            child = element.find(tag)
            if child is not None:
                found[(scheme, slot)] = child.get("typeface", "")
    return found


def census_of(path: Path) -> Document:
    parts = read_parts(path)
    document = Document()
    theme_refs: set[tuple[str, str]] = set()
    try:
        for name, xml in parts.items():
            if name.startswith("word/theme/"):
                continue
            for element in ElementTree.fromstring(xml).iter(f"{W}rFonts"):
                for attribute, slot in NAMED_SLOTS.items():
                    document.add(element.get(f"{W}{attribute}", ""), slot)
                for attribute, slot in THEME_SLOTS.items():
                    value = element.get(f"{W}{attribute}", "")
                    if value:
                        theme_refs.add(("major" if value.startswith("major") else "minor", slot))
        themes = [theme_fonts(xml) for name, xml in sorted(parts.items()) if name.startswith("word/theme/")]
    except ElementTree.ParseError as error:
        raise CensusError(f"{path}: bad XML: {error}") from error
    theme = themes[0] if themes else {}
    for scheme, slot in theme_refs:
        document.add(theme.get((scheme, slot), ""), slot)
    return document


def proved_open_fonts(results: list[Path], manifest: Path) -> dict[str, str]:
    try:
        open_fonts = json.loads(manifest.read_text(encoding="utf-8"))["open_fonts"]
    except (OSError, ValueError, KeyError) as error:
        raise CensusError(f"{manifest}: cannot read the manifest: {error}") from error
    proved = {
        entry.get("family", name): entry.get("family", name)
        for name, entry in open_fonts.items()
        if entry["usable"]
    }
    rows_by_pair: dict[tuple[str, str], list[dict]] = {}
    for result in results:
        try:
            rows = json.loads(result.read_text(encoding="utf-8"))["rows"]
        except (OSError, ValueError, KeyError) as error:
            raise CensusError(f"{result}: cannot read the result: {error}") from error
        for row in rows:
            if row["usable"]:
                rows_by_pair.setdefault((row["office"], row["open"]), []).append(row)
    for (office, open_font), rows in rows_by_pair.items():
        measured = [row for row in rows if row["status"] == "measured"]
        absent = all(row["status"] in ("measured", "no reference font") for row in rows)
        if measured and absent and all(row["strings_equal"] == row["strings_compared"] == 1000 for row in measured):
            proved.setdefault(office, open_font)
    return proved


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0], fromfile_prefix_chars="@")
    parser.add_argument("docx", nargs="+", type=Path, help="DOCX files, or @FILE with one path on each line")
    parser.add_argument("--results", type=Path, action="append", default=[], help="a result file of metric_widths.py")
    parser.add_argument("--manifest", type=Path, default=Path(__file__).with_name("open_fonts.json"))
    parser.add_argument("--tsv", type=Path, required=True, help="write the table to this file")
    parser.add_argument("--min-files", type=int, default=10, help="list a font without an open font from this count")
    args = parser.parse_args(argv)
    try:
        proved = proved_open_fonts(args.results, args.manifest)
    except CensusError as error:
        print(f"font_census: {error}", file=sys.stderr)
        return 2
    files: Counter[str] = Counter()
    slots: dict[str, Counter[str]] = {}
    covered = covered_latin = errors = 0
    for path in args.docx:
        try:
            document = census_of(path)
        except CensusError as error:
            print(f"font_census: {error}", file=sys.stderr)
            errors += 1
            continue
        for name, used in document.fonts.items():
            files[name] += 1
            slots.setdefault(name, Counter()).update(used)
        covered += all(name in proved for name in document.fonts)
        covered_latin += all(name in proved for name, used in document.fonts.items() if "latin" in used)
    read = len(args.docx) - errors
    lines = [
        f"# files read\t{read} of {len(args.docx)}",
        f"# files whose fonts all have a proved open font\t{covered} of {read}",
        f"# files whose Latin fonts all have a proved open font\t{covered_latin} of {read}",
        "font\tfiles\tlatin\teast_asia\tcs\topen_font",
    ]
    for name, count in sorted(files.items(), key=lambda item: (-item[1], item[0])):
        if name in proved:
            open_font = proved[name]
        else:
            open_font = "no stand-in" if count >= args.min_files else ""
        used = slots[name]
        lines.append(f"{name}\t{count}\t{used['latin']}\t{used['eastAsia']}\t{used['cs']}\t{open_font}")
    args.tsv.write_text("\n".join(lines) + "\n", encoding="utf-8")
    print("\n".join(lines[:3]))
    return 0 if errors == 0 else 1


if __name__ == "__main__":
    sys.exit(main())

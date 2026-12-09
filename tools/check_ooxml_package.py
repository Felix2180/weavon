#!/usr/bin/env python3
"""Check the package structure of OOXML files (DOCX, PPTX, XLSX).

usage: python3 -I tools/check_ooxml_package.py FILE_OR_FOLDER...

A folder gives each *.docx, *.pptx and *.xlsx file below it. A package fails
when one of these is true:

- an internal relationship points to a part that is not in the package
- [Content_Types].xml names a part that is not in the package
- a part has no content type
- an XML part or a relationship part is not well-formed XML
- a WordprocessingML table cell (`w:tc`) does not end with a paragraph

The tool prints each fault, then the count line, and exits with 1 when a
package fails.
"""

from __future__ import annotations

import posixpath
import sys
import zipfile
from pathlib import Path
from xml.etree import ElementTree

CONTENT_TYPES = "[Content_Types].xml"
CT = "{http://schemas.openxmlformats.org/package/2006/content-types}"
REL = "{http://schemas.openxmlformats.org/package/2006/relationships}"
W = "{http://schemas.openxmlformats.org/wordprocessingml/2006/main}"
SUFFIXES = (".docx", ".pptx", ".xlsx")


def resolve(rels_part: str, target: str) -> str:
    if target.startswith("/"):
        return target.lstrip("/")
    base = posixpath.dirname(posixpath.dirname(rels_part))
    return posixpath.normpath(posixpath.join(base, target))


def check(path: Path) -> list[str]:
    """Returns the faults of one package."""
    try:
        package = zipfile.ZipFile(path)
    except (zipfile.BadZipFile, OSError) as error:
        return [f"not a ZIP package: {error}"]
    with package:
        parts = {info.filename for info in package.infolist() if not info.is_dir()}
        faults: list[str] = []
        trees = {}
        for name in sorted(parts):
            if name.endswith((".xml", ".rels")):
                try:
                    trees[name] = ElementTree.fromstring(package.read(name))
                except ElementTree.ParseError as error:
                    faults.append(f"{name}: not well-formed XML ({error})")
        types = trees.get(CONTENT_TYPES)
        if types is None:
            return faults + [f"{CONTENT_TYPES} is missing or not well-formed"]
        defaults = {d.get("Extension", "").lower() for d in types.iter(f"{CT}Default")}
        overrides = {o.get("PartName", "").lstrip("/") for o in types.iter(f"{CT}Override")}
        for name in sorted(overrides - parts):
            faults.append(f"{CONTENT_TYPES}: content type for /{name}, which is not a part")
        for name in sorted(parts - {CONTENT_TYPES}):
            extension = posixpath.basename(name).rpartition(".")[2].lower()
            if name not in overrides and extension not in defaults:
                faults.append(f"{name}: no content type")
        for name, tree in sorted(trees.items()):
            cells = [cell for cell in tree.iter(f"{W}tc") if not len(cell) or cell[-1].tag != f"{W}p"]
            if cells:
                faults.append(f"{name}: {len(cells)} table cells do not end with a paragraph")
            if not name.endswith(".rels"):
                continue
            for relationship in tree.iter(f"{REL}Relationship"):
                if relationship.get("TargetMode") == "External":
                    continue
                target = resolve(name, relationship.get("Target", ""))
                if target not in parts:
                    faults.append(
                        f"{name}: relationship {relationship.get('Id')} points to /{target}, which is not a part"
                    )
        return faults


def packages(arguments: list[str]) -> list[Path]:
    found: list[Path] = []
    for argument in arguments:
        path = Path(argument)
        if path.is_dir():
            found += sorted(p for p in path.rglob("*") if p.suffix.lower() in SUFFIXES)
        else:
            found.append(path)
    return found


def main(arguments: list[str]) -> int:
    if not arguments:
        print(__doc__.strip().splitlines()[2], file=sys.stderr)
        return 2
    found = packages(arguments)
    failed = 0
    for path in found:
        faults = check(path)
        if faults:
            failed += 1
            for fault in faults:
                print(f"{path}: {fault}")
    print(f"check_ooxml_package: {len(found) - failed} of {len(found)} packages pass")
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))

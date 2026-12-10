#!/usr/bin/env python3
"""Check the package structure of OOXML files (DOCX, PPTX, XLSX).

usage: python3 -I tools/check_ooxml_package.py FILE_OR_FOLDER...

A folder gives each *.docx, *.pptx and *.xlsx file below it. A package fails
when one of these is true:

- two ZIP entries have one name, or an entry name is not a valid part name
- an entry is encrypted or cannot be read, or it is above the size or
  compression ratio limit
- `_rels/.rels` is missing or has no officeDocument relationship
- an internal relationship points to a part that is not in the package, or
  two relationships of one part have one id
- [Content_Types].xml names a part that is not in the package, an override
  has no leading slash, or a content type is empty
- a part has no content type
- an XML part or a relationship part is not well-formed XML
- a WordprocessingML table cell (`w:tc`) does not end with a paragraph

The tool reads no entry above 64 MiB and no entry above 1 MiB with a
compression ratio above 1000, as `weavon` does. It prints each fault, then
the count line, and exits with 1 when a package fails.
"""

from __future__ import annotations

import io
import posixpath
import sys
import zipfile
import zlib
from collections import Counter
from pathlib import Path
from urllib.parse import unquote
from xml.etree import ElementTree

CONTENT_TYPES = "[Content_Types].xml"
ROOT_RELS = "_rels/.rels"
CT = "{http://schemas.openxmlformats.org/package/2006/content-types}"
REL = "{http://schemas.openxmlformats.org/package/2006/relationships}"
W = "{http://schemas.openxmlformats.org/wordprocessingml/2006/main}"
MAIN_PART_TYPES = (
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument",
    "http://purl.oclc.org/ooxml/officeDocument/relationships/officeDocument",
)
SUFFIXES = (".docx", ".pptx", ".xlsx")

MAX_PART = 64 << 20
MAX_RATIO = 1000
RATIO_CHECK_MIN = 1 << 20

# Elements that mark a range and may follow the last paragraph of a cell.
RANGE_MARKS = frozenset(
    f"{W}{name}"
    for name in (
        "bookmarkStart",
        "bookmarkEnd",
        "commentRangeStart",
        "commentRangeEnd",
        "moveFromRangeStart",
        "moveFromRangeEnd",
        "moveToRangeStart",
        "moveToRangeEnd",
        "permStart",
        "permEnd",
        "proofErr",
        "customXmlInsRangeStart",
        "customXmlInsRangeEnd",
        "customXmlDelRangeStart",
        "customXmlDelRangeEnd",
        "customXmlMoveFromRangeStart",
        "customXmlMoveFromRangeEnd",
        "customXmlMoveToRangeStart",
        "customXmlMoveToRangeEnd",
    )
)
READ_ERRORS = (zipfile.BadZipFile, zlib.error, EOFError, OSError, RuntimeError, NotImplementedError, ValueError)


class Unreadable(Exception):
    pass


def key(part_name: str) -> str:
    """Returns the form in which two names of one part are equal: no leading
    slash, percent-decoded, and without case, as OPC compares part names."""
    return unquote(part_name.lstrip("/")).lower()


def valid_part_name(name: str) -> bool:
    segments = name.split("/")
    return not name.startswith("/") and "\\" not in name and all(s not in ("", ".", "..") for s in segments)


def resolve(rels_part: str, target: str) -> str | None:
    """Returns the part name that `target` names, or None when the target
    leaves the package."""
    if target.startswith("/"):
        joined = target.lstrip("/")
    else:
        source = posixpath.dirname(posixpath.dirname(rels_part))
        joined = posixpath.join(source, target)
    resolved = posixpath.normpath(joined)
    return None if resolved == ".." or resolved.startswith("../") else resolved


def read(package: zipfile.ZipFile, info: zipfile.ZipInfo) -> bytes:
    if info.flag_bits & 1:
        raise Unreadable("the entry is encrypted")
    if info.file_size > MAX_PART:
        raise Unreadable(f"{info.file_size} bytes, above the limit of {MAX_PART} bytes")
    if info.file_size > RATIO_CHECK_MIN and info.file_size > MAX_RATIO * max(info.compress_size, 1):
        ratio = info.file_size // max(info.compress_size, 1)
        raise Unreadable(f"compression ratio {ratio}, above the limit of {MAX_RATIO}")
    try:
        with package.open(info) as entry:
            data = entry.read(MAX_PART + 1)
    except READ_ERRORS as error:
        raise Unreadable(f"cannot read the entry ({error})") from error
    if len(data) > MAX_PART:
        raise Unreadable(f"more than the limit of {MAX_PART} bytes")
    return data


def ends_with_paragraph(element: ElementTree.Element) -> bool:
    for child in reversed(element):
        if child.tag in RANGE_MARKS:
            continue
        if child.tag == f"{W}p":
            return True
        if child.tag == f"{W}sdt":
            content = child.find(f"{W}sdtContent")
            return content is not None and ends_with_paragraph(content)
        if child.tag == f"{W}customXml":
            return ends_with_paragraph(child)
        return False
    return False


def open_cells(data: bytes) -> int:
    """Returns the count of table cells that do not end with a paragraph. The
    text of each paragraph and each table is freed when it ends."""
    count = 0
    for _, element in ElementTree.iterparse(io.BytesIO(data)):
        if element.tag == f"{W}tc" and not ends_with_paragraph(element):
            count += 1
        if element.tag in (f"{W}p", f"{W}tbl"):
            element.clear()
    return count


def content_types(tree: ElementTree.Element) -> tuple[dict[str, str], dict[str, str], list[str]]:
    faults: list[str] = []
    defaults: dict[str, str] = {}
    for default in tree.iter(f"{CT}Default"):
        extension = default.get("Extension", "")
        if not default.get("ContentType"):
            faults.append(f"{CONTENT_TYPES}: the default for extension {extension} has no content type")
        defaults[extension.lower()] = default.get("ContentType", "")
    overrides: dict[str, str] = {}
    for override in tree.iter(f"{CT}Override"):
        name = override.get("PartName", "")
        if not override.get("ContentType"):
            faults.append(f"{CONTENT_TYPES}: the override for {name} has no content type")
        if not name.startswith("/"):
            faults.append(f"{CONTENT_TYPES}: the part name {name} does not start with /")
        overrides[key(name)] = name
    return defaults, overrides, faults


def check(path: Path) -> list[str]:
    try:
        package = zipfile.ZipFile(path)
    except (zipfile.BadZipFile, OSError) as error:
        return [f"not a ZIP package: {error}"]
    with package:
        return check_package(package)


def check_package(package: zipfile.ZipFile) -> list[str]:
    infos = [info for info in package.infolist() if not info.is_dir()]
    counts = Counter(info.filename for info in infos)
    entries = {info.filename: info for info in infos}
    parts = {key(name) for name in entries}
    faults: list[str] = []

    defaults: dict[str, str] = {}
    overrides: dict[str, str] = {}
    if CONTENT_TYPES in entries:
        try:
            tree = ElementTree.fromstring(read(package, entries[CONTENT_TYPES]))
        except Unreadable as error:
            return [f"{CONTENT_TYPES}: {error}"]
        except ElementTree.ParseError as error:
            return [f"{CONTENT_TYPES}: not well-formed XML ({error})"]
        defaults, overrides, faults = content_types(tree)
        for name_key, name in sorted(overrides.items()):
            if name_key not in parts:
                faults.append(f"{CONTENT_TYPES}: content type for {name}, which is not a part")
    else:
        faults.append(f"{CONTENT_TYPES} is missing")

    main_part = False
    for name in sorted(entries):
        if counts[name] > 1:
            faults.append(f"{name}: {counts[name]} ZIP entries have this name")
            continue
        if not valid_part_name(name):
            faults.append(f"{name}: not a valid part name")
            continue
        if name == CONTENT_TYPES:
            continue
        basename = posixpath.basename(name)
        extension = basename.rpartition(".")[2].lower() if "." in basename else None
        if key(name) not in overrides and extension not in defaults:
            faults.append(f"{name}: no content type")
        lower = name.lower()
        if not lower.endswith((".xml", ".rels")):
            continue
        try:
            data = read(package, entries[name])
            if lower.endswith(".rels"):
                tree = ElementTree.fromstring(data)
                faults += relationship_faults(name, tree, parts)
                if name == ROOT_RELS:
                    main_part = any(
                        r.get("Type") in MAIN_PART_TYPES for r in tree.iter(f"{REL}Relationship")
                    )
            elif cells := open_cells(data):
                faults.append(f"{name}: {cells} table cells do not end with a paragraph")
        except Unreadable as error:
            faults.append(f"{name}: {error}")
        except ElementTree.ParseError as error:
            faults.append(f"{name}: not well-formed XML ({error})")

    if ROOT_RELS not in entries:
        faults.append(f"{ROOT_RELS} is missing, so the package has no main part")
    elif not main_part and counts[ROOT_RELS] == 1:
        faults.append(f"{ROOT_RELS}: no officeDocument relationship, so the package has no main part")
    return faults


def relationship_faults(name: str, tree: ElementTree.Element, parts: set[str]) -> list[str]:
    faults: list[str] = []
    relationships = list(tree.iter(f"{REL}Relationship"))
    for id_, count in sorted(Counter(r.get("Id") for r in relationships).items(), key=str):
        if count > 1:
            faults.append(f"{name}: relationship id {id_} is used {count} times")
    for relationship in relationships:
        if relationship.get("TargetMode") == "External":
            continue
        target = resolve(name, relationship.get("Target", ""))
        if target is None or key(target) not in parts:
            faults.append(
                f"{name}: relationship {relationship.get('Id')} points to "
                f"/{target or relationship.get('Target')}, which is not a part"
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

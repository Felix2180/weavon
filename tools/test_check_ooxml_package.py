#!/usr/bin/env python3
"""Tests for check_ooxml_package.py. Each test writes its own package."""

from __future__ import annotations

import contextlib
import io
import sys
import tempfile
import unittest
import zipfile
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import check_ooxml_package  # noqa: E402

TYPES = (
    '<?xml version="1.0" encoding="UTF-8"?>'
    '<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">'
    '<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>'
    '<Default Extension="xml" ContentType="application/xml"/>'
    '<Default Extension="png" ContentType="image/png"/>'
    '<Override PartName="/word/document.xml" '
    'ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/>'
    "{extra}</Types>"
)
RELS = (
    '<?xml version="1.0" encoding="UTF-8"?>'
    '<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">{rels}</Relationships>'
)
ROOT_RELS = RELS.format(
    rels='<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/'
    'relationships/officeDocument" Target="word/document.xml"/>'
)
IMAGE_REL = (
    '<Relationship Id="rId5" Type="http://schemas.openxmlformats.org/officeDocument/2006/'
    'relationships/image" Target="media/image1.png"/>'
)
LINK_REL = (
    '<Relationship Id="rId6" Type="http://schemas.openxmlformats.org/officeDocument/2006/'
    'relationships/hyperlink" Target="https://example.org/" TargetMode="External"/>'
)
DOCUMENT = '<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"/>'


def package(parts: dict[str, str | bytes | None]) -> dict[str, str | bytes]:
    base: dict[str, str | bytes | None] = {
        "[Content_Types].xml": TYPES.format(extra=""),
        "_rels/.rels": ROOT_RELS,
        "word/document.xml": DOCUMENT,
        "word/_rels/document.xml.rels": RELS.format(rels=IMAGE_REL + LINK_REL),
        "word/media/image1.png": b"\x89PNG not checked",
    }
    base.update(parts)
    return {name: data for name, data in base.items() if data is not None}


class CheckTest(unittest.TestCase):
    def setUp(self) -> None:
        self.folder = Path(tempfile.mkdtemp())

    def tearDown(self) -> None:
        for path in self.folder.iterdir():
            path.unlink()
        self.folder.rmdir()

    def write(self, name: str, parts: dict[str, str | bytes]) -> Path:
        path = self.folder / name
        with zipfile.ZipFile(path, "w") as archive:
            for part, data in parts.items():
                archive.writestr(part, data)
        return path

    def faults(self, parts: dict[str, str | bytes]) -> list[str]:
        return check_ooxml_package.check(self.write("one.docx", parts))

    def test_a_complete_package_passes(self) -> None:
        self.assertEqual(self.faults(package({})), [])

    def test_a_relationship_to_a_missing_part_fails(self) -> None:
        faults = self.faults(package({"word/media/image1.png": None}))
        self.assertEqual(len(faults), 1)
        self.assertIn("rId5 points to /word/media/image1.png, which is not a part", faults[0])

    def test_a_content_type_for_a_missing_part_fails(self) -> None:
        extra = '<Override PartName="/word/comments.xml" ContentType="application/xml"/>'
        faults = self.faults(package({"[Content_Types].xml": TYPES.format(extra=extra)}))
        self.assertEqual(faults, ["[Content_Types].xml: content type for /word/comments.xml, which is not a part"])

    def test_a_part_with_no_content_type_fails(self) -> None:
        faults = self.faults(package({"word/media/image2.gif": b"GIF89a"}))
        self.assertEqual(faults, ["word/media/image2.gif: no content type"])

    def test_a_part_that_is_not_well_formed_xml_fails(self) -> None:
        faults = self.faults(package({"word/document.xml": "<w:document><w:body></w:document>"}))
        self.assertEqual(len(faults), 1)
        self.assertTrue(faults[0].startswith("word/document.xml: not well-formed XML"), faults[0])

    def test_a_table_cell_that_does_not_end_with_a_paragraph_fails(self) -> None:
        w = 'xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"'
        cell = "<w:tc><w:p/></w:tc>"
        bare = "<w:tc><w:tcPr/></w:tc>"
        nested = "<w:tc><w:p/><w:tbl><w:tr><w:tc><w:p/></w:tc></w:tr></w:tbl></w:tc>"
        document = f"<w:document {w}><w:body><w:tbl><w:tr>{cell}{bare}{nested}</w:tr></w:tbl></w:body></w:document>"
        faults = self.faults(package({"word/document.xml": document}))
        self.assertEqual(faults, ["word/document.xml: 2 table cells do not end with a paragraph"])

    def test_the_count_line_and_exit_code_name_each_failed_package(self) -> None:
        self.write("good.docx", package({}))
        self.write("bad.docx", package({"word/media/image1.png": None}))
        out = io.StringIO()
        with contextlib.redirect_stdout(out):
            code = check_ooxml_package.main([str(self.folder)])
        self.assertEqual(code, 1)
        lines = out.getvalue().splitlines()
        self.assertEqual(lines[-1], "check_ooxml_package: 1 of 2 packages pass")
        self.assertTrue(lines[0].startswith(str(self.folder / "bad.docx")), lines[0])


if __name__ == "__main__":
    unittest.main()

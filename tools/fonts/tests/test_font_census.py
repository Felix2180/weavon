from __future__ import annotations

import json
import subprocess
import sys
import tempfile
import unittest
import zipfile
from pathlib import Path

TOOL = Path(__file__).resolve().parents[1] / "font_census.py"
W = "http://schemas.openxmlformats.org/wordprocessingml/2006/main"
A = "http://schemas.openxmlformats.org/drawingml/2006/main"

THEME = f"""<a:theme xmlns:a="{A}"><a:themeElements><a:fontScheme>
<a:majorFont><a:latin typeface="Aptos Display"/><a:ea typeface=""/><a:cs typeface=""/></a:majorFont>
<a:minorFont><a:latin typeface="Aptos"/><a:ea typeface="MS Mincho"/><a:cs typeface=""/></a:minorFont>
</a:fontScheme></a:themeElements></a:theme>"""


def styles(*fonts: str) -> str:
    return f'<w:styles xmlns:w="{W}">' + "".join(f"<w:rPr>{font}</w:rPr>" for font in fonts) + "</w:styles>"


def result(office: str, open_font: str, equal: int, usable: bool = True, status: str = "measured") -> dict:
    return {
        "office": office,
        "open": open_font,
        "usable": usable,
        "status": status,
        "strings_equal": equal,
        "strings_compared": 1000,
    }


class FontCensusTest(unittest.TestCase):
    def setUp(self) -> None:
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.dir = Path(folder.name)
        manifest = {"open_fonts": {
            "Carlito": {"usable": True},
            "Draft": {"usable": False},
            "Copied": {"usable": False},
            "Tamarack": {"usable": True},
        }}
        (self.dir / "open_fonts.json").write_text(json.dumps(manifest))
        rows = [
            result("Calibri", "Carlito", 1000),
            result("Calibri", "Carlito", 1000, status="no reference font"),
            result("Arial", "Liberation Sans", 999),
            result("Aptos", "Draft", 1000, usable=False),
            result("Verdana", "Copied", 1000),
            result("Tahoma", "Tamarack", 1000),
            result("Tahoma", "Tamarack", 0, status="no open face"),
        ]
        (self.dir / "result.json").write_text(json.dumps({"rows": rows}))

    def docx(self, name: str, parts: dict[str, str]) -> Path:
        path = self.dir / name
        with zipfile.ZipFile(path, "w") as archive:
            for part, xml in parts.items():
                archive.writestr(part, xml)
        return path

    def census(self, *docx: Path, min_files: int = 1) -> tuple[subprocess.CompletedProcess, list[str]]:
        tsv = self.dir / "census.tsv"
        run = subprocess.run(
            [sys.executable, "-B", str(TOOL), *map(str, docx), "--results", str(self.dir / "result.json"),
             "--manifest", str(self.dir / "open_fonts.json"), "--tsv", str(tsv), "--min-files", str(min_files)],
            capture_output=True, text=True, check=False,
        )
        return run, tsv.read_text().splitlines() if tsv.exists() else []

    def test_counts_named_fonts_and_theme_fonts_of_each_slot(self) -> None:
        first = self.docx("first.docx", {
            "word/styles.xml": styles('<w:rFonts w:asciiTheme="minorHAnsi" w:eastAsiaTheme="minorEastAsia"/>'),
            "word/document.xml": styles('<w:rFonts w:ascii="Calibri" w:hAnsi="Calibri" w:cs="Arial"/>'),
            "word/theme/theme1.xml": THEME,
        })
        second = self.docx("second.docx", {"word/document.xml": styles('<w:rFonts w:ascii="Calibri"/>')})
        run, lines = self.census(first, second)
        self.assertEqual(run.returncode, 0, run.stderr)
        rows = {line.split("\t")[0]: line.split("\t")[1:] for line in lines if not line.startswith("#")}
        self.assertEqual(rows["Calibri"], ["2", "2", "0", "0", "Carlito"])
        self.assertEqual(rows["Arial"], ["1", "0", "0", "1", "no stand-in"])
        self.assertEqual(rows["Aptos"], ["1", "1", "0", "0", "no stand-in"])
        self.assertEqual(rows["MS Mincho"], ["1", "0", "1", "0", "no stand-in"])
        self.assertNotIn("Aptos Display", rows)
        self.assertIn("# files whose fonts all have a proved open font\t1 of 2", lines)

    def test_a_draft_and_a_pair_with_a_missing_open_face_are_not_stand_ins(self) -> None:
        path = self.docx("open.docx", {"word/document.xml": styles(
            '<w:rFonts w:ascii="Carlito"/>', '<w:rFonts w:ascii="Draft"/>', '<w:rFonts w:ascii="Tahoma"/>'
        )})
        run, lines = self.census(path, min_files=2)
        self.assertIn("Carlito\t1\t1\t0\t0\tCarlito", lines)
        self.assertIn("Draft\t1\t1\t0\t0\t", lines)
        self.assertIn("Tahoma\t1\t1\t0\t0\t", lines)
        self.assertIn("# files whose Latin fonts all have a proved open font\t0 of 1", lines)

    def test_the_manifest_and_not_an_old_result_row_decides_usable(self) -> None:
        path = self.docx("verdana.docx", {"word/document.xml": styles('<w:rFonts w:ascii="Verdana"/>')})
        run, lines = self.census(path)
        self.assertEqual(run.returncode, 0, run.stderr)
        self.assertIn("Verdana\t1\t1\t0\t0\tno stand-in", lines)
        self.assertIn("# files whose Latin fonts all have a proved open font\t0 of 1", lines)

    def test_a_file_that_is_not_a_docx_is_an_error_and_the_others_count(self) -> None:
        bad = self.dir / "bad.docx"
        bad.write_bytes(b"not a zip")
        good = self.docx("good.docx", {"word/document.xml": styles('<w:rFonts w:ascii="Calibri"/>')})
        run, lines = self.census(bad, good)
        self.assertEqual(run.returncode, 1)
        self.assertIn("cannot read the DOCX", run.stderr)
        self.assertIn("# files read\t1 of 2", lines)


if __name__ == "__main__":
    unittest.main()

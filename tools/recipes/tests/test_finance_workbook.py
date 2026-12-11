from __future__ import annotations

import re
import tempfile
import unittest
import xml.etree.ElementTree as ET
import zipfile
from pathlib import Path
from typing import NamedTuple

from support import FIXTURES, live, recipe, weavon

MAIN = "{http://schemas.openxmlformats.org/spreadsheetml/2006/main}"


class Cell(NamedTuple):
    kind: str
    value: str
    number_format: str | None


def cells(xlsx: Path) -> dict[str, Cell]:
    with zipfile.ZipFile(xlsx) as archive:
        sheet = ET.fromstring(archive.read("xl/worksheets/sheet1.xml"))
        styles = ET.fromstring(archive.read("xl/styles.xml"))
    formats = {f.get("numFmtId"): f.get("formatCode") for f in styles.iter(f"{MAIN}numFmt")}
    xfs = list(styles.find(f"{MAIN}cellXfs"))
    result = {}
    for cell in sheet.iter(f"{MAIN}c"):
        xf = xfs[int(cell.get("s", "0"))]
        quoted = " quoted" if xf.get("quotePrefix") == "1" else ""
        if cell.get("t") == "inlineStr":
            result[cell.get("r")] = Cell("text" + quoted, "".join(cell.find(f"{MAIN}is").itertext()), None)
        else:
            result[cell.get("r")] = Cell("number", cell.find(f"{MAIN}v").text, formats.get(xf.get("numFmtId")))
        if cell.find(f"{MAIN}f") is not None:
            raise AssertionError(f"cell {cell.get('r')} has a formula")
    return result


class FinanceWorkbookTests(unittest.TestCase):
    def setUp(self) -> None:
        tmp = tempfile.TemporaryDirectory(prefix="weavon-finance-")
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)

    def workbook(self, source: Path, *extra: str) -> Path:
        output = self.root / "accounts.xlsx"
        result = recipe("finance_workbook.py", str(source), "-o", str(output), *extra)
        self.assertEqual(result.returncode, 0, result.stderr)
        return output

    def test_csv_columns_keep_their_types(self) -> None:
        got = cells(self.workbook(FIXTURES / "accounts.csv"))
        self.assertEqual(got["A2"], ("text", "00123", None))
        self.assertEqual(got["C2"], ("number", "12.50", "0.00"))
        self.assertEqual(got["C3"], ("number", "-3.10", "0.00"))
        self.assertEqual(got["D2"], ("number", "0.075", "0.000"))
        self.assertEqual(got["E2"], ("text", "12345678901234567", None))

    def test_formula_text_stays_text_with_the_quote_prefix(self) -> None:
        got = cells(self.workbook(FIXTURES / "accounts.csv"))
        self.assertEqual(got["B3"], ("text quoted", "=SUM(A1:A9)", None))
        self.assertEqual(got["B4"], ("text quoted", "+44 20 7946 0000", None))
        self.assertEqual(got["B2"], ("text", "Cash", None))

    def test_yaml_quoted_values_are_text(self) -> None:
        got = cells(self.workbook(FIXTURES / "accounts.yaml"))
        self.assertEqual([got["A2"], got["A3"]], [("text", "00123", None), ("text", "42", None)])
        self.assertEqual(got["B3"], ("text quoted", "@reserve", None))
        self.assertEqual([got["C2"], got["C3"]], [("number", "12.50", "0.00"), ("number", "7", "0.00")])

    def test_text_option_keeps_a_number_column_as_text(self) -> None:
        got = cells(self.workbook(FIXTURES / "accounts.csv", "--text", "balance"))
        self.assertEqual(got["C2"], ("text", "12.50", None))

    def test_unknown_text_column_is_an_error(self) -> None:
        result = recipe("finance_workbook.py", str(FIXTURES / "accounts.csv"), "-o", str(self.root / "x.xlsx"), "--text", "nope")
        self.assertEqual(result.returncode, 2)
        self.assertIn(b"nope", result.stderr)

    def test_control_characters_keep_the_sheet_well_formed(self) -> None:
        source = self.root / "control.csv"
        source.write_text("name,note\nA\x0bB,x\x00y\x1fz\nliteral,_x000B_\n", encoding="utf-8")
        output = self.workbook(source)
        with zipfile.ZipFile(output) as archive:
            sheet = archive.read("xl/worksheets/sheet1.xml")
        ET.fromstring(sheet)
        got = cells(output)
        self.assertEqual(got["A2"].value, "A_x000B_B")
        self.assertEqual(got["B2"].value, "x_x0000_y_x001F_z")
        self.assertEqual(got["B3"].value, "_x005F_x000B_")

    def test_a_control_character_in_the_sheet_name_is_an_error(self) -> None:
        result = recipe("finance_workbook.py", str(FIXTURES / "accounts.csv"), "-o", str(self.root / "x.xlsx"), "--sheet", "A\x0bB")
        self.assertEqual(result.returncode, 2)
        self.assertIn(b"--sheet", result.stderr)

    def test_a_row_with_more_cells_than_the_header_is_an_error(self) -> None:
        source = self.root / "ragged.csv"
        source.write_text("a,b\n1,2\n3,4,5\n", encoding="utf-8")
        result = recipe("finance_workbook.py", str(source), "-o", str(self.root / "x.xlsx"))
        self.assertEqual(result.returncode, 2)
        self.assertNotIn(b"Traceback", result.stderr)
        self.assertIn(b"ragged.csv:3: 3 cells, but the header has 2", result.stderr)

    def test_a_short_row_has_empty_cells(self) -> None:
        source = self.root / "short.csv"
        source.write_text("a,b,c\n1,2,3\n4\n", encoding="utf-8")
        got = cells(self.workbook(source))
        self.assertEqual(got["A3"], ("number", "4", "0"))
        self.assertNotIn("B3", got)

    @live
    def test_weavon_reads_the_workbook_back(self) -> None:
        text = weavon(str(self.workbook(FIXTURES / "accounts.csv")), "-t", "gfm").stdout.decode("utf-8")
        for value in ("00123", "=SUM(A1:A9)", "+44 20 7946 0000", "12345678901234567", "0.075"):
            self.assertIn(f"| {value} ", text)


STATEMENT = "ref,date,amount\nA1,2026-12-01,10.00\nA2,2026-12-02,12.5\nA3,2026-12-03,99.00\nA4,2026-12-04,5\n"
LEDGER = "ref,date,amount\nA1,2026-12-01,10.01\nA2,2026-12-02,12.50\nA4,2026-12-04,5.00\nB9,2026-12-05,7.00\n"


class ReconcileTests(unittest.TestCase):
    def setUp(self) -> None:
        tmp = tempfile.TemporaryDirectory(prefix="weavon-reconcile-")
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        (self.root / "statement.csv").write_text(STATEMENT, encoding="utf-8")
        (self.root / "ledger.csv").write_text(LEDGER, encoding="utf-8")

    def reconcile(self, *extra: str):
        return recipe("reconcile.py", "statement.csv", "ledger.csv", "--key", "ref", "--compare", "amount", *extra, cwd=self.root)

    def test_report_lists_matched_missing_and_different_rows(self) -> None:
        result = self.reconcile()
        self.assertEqual(result.returncode, 1)
        self.assertEqual(
            result.stdout.decode("utf-8"),
            "# Reconciliation\n\n"
            "- Matched: 2\n- Only in the statement: 1\n- Only in the ledger: 1\n- Different values: 1\n\n"
            "## Only in the statement\n\n| ref |\n| --- |\n| A3 |\n\n"
            "## Only in the ledger\n\n| ref |\n| --- |\n| B9 |\n\n"
            "## Different values\n\n| ref | Column | Statement | Ledger |\n| --- | --- | --- | --- |\n"
            "| A1 | amount | 10.00 | 10.01 |\n",
        )

    def test_equal_tables_exit_zero(self) -> None:
        (self.root / "ledger.csv").write_text(STATEMENT, encoding="utf-8")
        self.assertEqual(self.reconcile().returncode, 0)

    def test_a_duplicate_key_is_an_input_error(self) -> None:
        (self.root / "ledger.csv").write_text(LEDGER + "A1,2026-12-09,1.00\n", encoding="utf-8")
        result = self.reconcile()
        self.assertEqual(result.returncode, 2)
        self.assertIn(b"ledger.csv:6: the key A1 is in more than one row", result.stderr)

    def test_a_row_with_too_many_or_too_few_cells_is_an_input_error(self) -> None:
        for bad, line in (("A9,2026-12-09,1.00,extra\n", 6), ("A9\n", 6)):
            with self.subTest(row=bad):
                (self.root / "ledger.csv").write_text(LEDGER + bad, encoding="utf-8")
                result = self.reconcile()
                self.assertEqual(result.returncode, 2)
                self.assertNotIn(b"Traceback", result.stderr)
                self.assertIn(f"ledger.csv:{line}: ".encode(), result.stderr)
                self.assertIn(b"the header has 3", result.stderr)

    @live
    def test_report_converts_to_html_tables(self) -> None:
        self.reconcile("-o", "report.md")
        html = weavon(str(self.root / "report.md"), "-t", "html").stdout.decode("utf-8")
        self.assertEqual(len(re.findall(r"<table", html)), 3)
        self.assertIn("<td>10.01</td>", html)


if __name__ == "__main__":
    unittest.main()

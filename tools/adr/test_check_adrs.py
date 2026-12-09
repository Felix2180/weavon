#!/usr/bin/env python3

from __future__ import annotations

import shutil
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
SCRIPT = ROOT / "tools/check_adrs.py"


class CheckAdrsTest(unittest.TestCase):
    def setUp(self) -> None:
        self.tmp = tempfile.TemporaryDirectory(prefix="weavon-adr-")
        self.root = Path(self.tmp.name)
        self.folder = self.root / "docs/adr"
        shutil.copytree(ROOT / "docs/adr", self.folder)

    def tearDown(self) -> None:
        self.tmp.cleanup()

    def run_check(self, root: Path) -> subprocess.CompletedProcess:
        return subprocess.run(
            [sys.executable, "-B", str(SCRIPT), "--root", str(root)],
            capture_output=True,
            text=True,
            check=False,
        )

    def remove_line(self, name: str, line: str) -> None:
        path = self.folder / name
        lines = path.read_text(encoding="utf-8").splitlines(keepends=True)
        self.assertIn(line + "\n", lines)
        path.write_text("".join(item for item in lines if item != line + "\n"), encoding="utf-8")

    def assertFailsWith(self, message: str) -> None:
        result = self.run_check(self.root)
        self.assertEqual(result.returncode, 1, result.stdout)
        self.assertIn(message, result.stderr)

    def test_the_records_of_the_repository_pass(self) -> None:
        result = self.run_check(ROOT)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("10 records are in the index", result.stdout)

    def test_the_copy_passes_before_a_fault(self) -> None:
        self.assertEqual(self.run_check(self.root).returncode, 0)

    def test_an_index_link_to_a_missing_file_fails(self) -> None:
        (self.folder / "review-sheet.md").unlink()
        self.assertFailsWith("README.md names review-sheet.md, which does not exist")

    def test_a_record_that_is_not_in_the_index_fails(self) -> None:
        shutil.copy(self.folder / "0009-scope-guard.md", self.folder / "0011-extra.md")
        self.assertFailsWith("0011-extra.md: not in README.md")

    def test_a_record_with_no_decision_section_fails(self) -> None:
        self.remove_line("0003-stability.md", "## Decision")
        self.assertFailsWith("0003-stability.md: no '## Decision' section")

    def test_a_record_with_no_rejected_options_section_fails(self) -> None:
        self.remove_line("0009-scope-guard.md", "## Rejected options")
        self.assertFailsWith("0009-scope-guard.md: no '## Rejected options' section")

    def test_a_missing_storage_mode_section_fails(self) -> None:
        self.remove_line("0008-storage-modes.md", "### WindowedStream")
        self.assertFailsWith("0008-storage-modes.md: no section for WindowedStream")

    def test_a_record_with_no_status_line_fails(self) -> None:
        self.remove_line("0009-scope-guard.md", "Status. Accepted. Recorded on 2026-12-09.")
        self.assertFailsWith("0009-scope-guard.md: no 'Status.' line")

    def test_an_unknown_status_fails(self) -> None:
        path = self.folder / "0008-storage-modes.md"
        path.write_text(path.read_text(encoding="utf-8").replace("Status. Accepted.", "Status. Superseded."), encoding="utf-8")
        self.assertFailsWith("0008-storage-modes.md: status 'Superseded' is not one of Proposed, Accepted")


if __name__ == "__main__":
    unittest.main()

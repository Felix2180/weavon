import os
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

sys.dont_write_bytecode = True
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))

import licenses

ROW = "| Lua 5.4.8 sources, unchanged | `lua-5.4.8.tar.gz` | {licence} | `crates/weavon-lua` | [`third_party/licences/lua.txt`](third_party/licences/lua.txt) |\n"


def works_of(notices: str) -> dict[str, str]:
    with tempfile.TemporaryDirectory() as folder:
        path = Path(folder, "THIRD_PARTY_NOTICES.md")
        path.write_text("| Material | Source | Licence | Where | Licence text |\n" + notices, encoding="utf-8")
        with mock.patch.object(licenses, "NOTICES", path):
            return licenses.works({"zip"})


class Works(unittest.TestCase):
    def test_a_row_gives_the_work_of_its_licence_text_with_an_spdx_licence(self):
        self.assertEqual(works_of(ROW.format(licence="Unicode License v3")), {"lua": "Unicode-3.0"})

    def test_a_copyleft_licence_stops_the_tool(self):
        with self.assertRaises(SystemExit) as stop:
            works_of(ROW.format(licence="GPL-2.0-or-later"))
        self.assertIn("'GPL-2.0-or-later' is not a known SPDX id", str(stop.exception))

    def test_material_that_is_not_in_the_program_and_crates_are_left_out(self):
        tests_only = ROW.format(licence="MIT").replace("unchanged", "tests only, not in the binary")
        crate = ROW.format(licence="MIT").replace("lua.txt", "zip.txt")
        self.assertEqual(works_of(tests_only + crate), {})

    def test_two_licences_for_one_work_stop_the_tool(self):
        with self.assertRaises(SystemExit):
            works_of(ROW.format(licence="MIT") + ROW.format(licence="BSD-3-Clause"))


class Check(unittest.TestCase):
    def test_the_stored_table_is_current_and_a_stale_table_fails(self):
        self.assertEqual(licenses.main(["--check"]), 0)
        with tempfile.TemporaryDirectory() as folder:
            stale = Path(folder, "licenses.tsv")
            stale.write_text(licenses.OUT.read_text(encoding="utf-8").replace("\tMIT\t", "\tBSD-3-Clause\t", 1))
            with mock.patch.object(licenses, "OUT", stale), mock.patch("sys.stderr"):
                self.assertEqual(licenses.main(["--check"]), 1)

    def test_colour_output_of_cargo_gives_the_same_table(self):
        with mock.patch.dict(os.environ, {"CARGO_TERM_COLOR": "always"}):
            self.assertEqual(licenses.main(["--check"]), 0)


if __name__ == "__main__":
    unittest.main()

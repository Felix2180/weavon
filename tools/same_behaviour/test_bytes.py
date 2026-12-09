import stat
import sys
import tempfile
import unittest
from pathlib import Path

import part_bytes

FAKE = f"""#!{sys.executable}
import sys
args = sys.argv[1:]
source = args[args.index("-t") - 1]
suffix = {{suffix!r}}
open("out", "wb").write(open(source, "rb").read() + suffix)
"""


def program(folder, name, suffix=b""):
    path = Path(folder) / name
    path.write_text(FAKE.format(suffix=suffix), encoding="utf-8")
    path.chmod(path.stat().st_mode | stat.S_IEXEC)
    return path


class PartBytes(unittest.TestCase):
    def setUp(self):
        self.folder = tempfile.TemporaryDirectory()
        self.addCleanup(self.folder.cleanup)
        fixtures = Path(self.folder.name) / "fixtures"
        fixtures.mkdir()
        (fixtures / "one.md").write_text("text\n", encoding="utf-8")
        (fixtures / "two.docx").write_bytes(b"PK\x03\x04")
        self.jobs = part_bytes.jobs(fixtures=fixtures, targets=("html", "pdf"))

    def test_jobs_are_sorted_pairs_of_input_and_target(self):
        self.assertEqual([j.label for j in self.jobs], ["one.md -> html", "one.md -> pdf", "two.docx -> html", "two.docx -> pdf"])

    def test_equal_programs_give_no_difference(self):
        base = program(self.folder.name, "base")
        head = program(self.folder.name, "head")
        self.assertEqual(part_bytes.compare_programs(base, head, self.jobs), [])

    def test_planted_byte_is_a_difference_for_each_conversion(self):
        base = program(self.folder.name, "base")
        head = program(self.folder.name, "head", suffix=b"\n")
        found = part_bytes.compare_programs(base, head, self.jobs)
        self.assertEqual(len(found), 4)
        self.assertIn("output differs at byte 5", found[0])
        self.assertIn("6 on head", found[0])

    def test_explain_names_an_exit_code_change(self):
        a = part_bytes.Outcome(0, b"", b"x")
        b = part_bytes.Outcome(1, b"", None)
        self.assertEqual(part_bytes.explain(a, b), "exit code 0 on base, 1 on head")


if __name__ == "__main__":
    unittest.main()

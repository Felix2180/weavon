import stat
import sys
import tempfile
import unittest
from pathlib import Path

import part_bytes
from sides import KitError

FAKE = f"""#!{sys.executable}
import os
import subprocess
import sys
args = sys.argv[1:]
source = args[args.index("-t") - 1]
suffix = {{suffix!r}}
if {{fetch!r}} == "always" or ({{fetch!r}} == "unless-offline" and os.environ.get("WEAVON_OFFLINE") != "1"):
    subprocess.run(["curl", "--max-time", "1", "http://127.0.0.1:9/image.png"], check=False)
open("out", "wb").write(open(source, "rb").read() + suffix)
"""


def program(folder, name, suffix=b"", fetch=None):
    path = Path(folder) / name
    path.write_text(FAKE.format(suffix=suffix, fetch=fetch), encoding="utf-8")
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

    def test_a_program_that_tries_the_network_makes_the_kit_fail(self):
        base = program(self.folder.name, "base")
        head = program(self.folder.name, "head", fetch="always")
        with self.assertRaises(KitError) as stop:
            part_bytes.compare_programs(base, head, self.jobs)
        self.assertIn("tried the network", str(stop.exception))
        self.assertIn("one.md -> html", str(stop.exception))
        self.assertIn("http://127.0.0.1:9/image.png", str(stop.exception))

    def test_the_kit_blocks_the_network_for_a_program_that_honours_the_block(self):
        base = program(self.folder.name, "base", fetch="unless-offline")
        head = program(self.folder.name, "head", fetch="unless-offline")
        self.assertEqual(part_bytes.compare_programs(base, head, self.jobs), [])

    def test_explain_names_an_exit_code_change(self):
        a = part_bytes.Outcome(0, b"", b"x")
        b = part_bytes.Outcome(1, b"", None)
        self.assertEqual(part_bytes.explain(a, b), "exit code 0 on base, 1 on head")


if __name__ == "__main__":
    unittest.main()

import stat
import tempfile
import unittest
from pathlib import Path

import part_speed

BENCHMARKS = '[[benchmark]]\nname = "work"\nargs = []\n'
FAST = "#!/bin/sh\nexit 0\n"
SLOW = (
    "#!/usr/bin/env python3\n"
    "import time\n"
    "start = time.process_time()\n"
    "while time.process_time() - start < 0.1:\n"
    "    pass\n"
)


class PartSpeed(unittest.TestCase):
    def setUp(self):
        self.folder = tempfile.TemporaryDirectory()
        self.addCleanup(self.folder.cleanup)
        self.benchmarks = self.write("benchmarks.toml", BENCHMARKS)

    def write(self, name, text, executable=False):
        path = Path(self.folder.name) / name
        path.write_text(text, encoding="utf-8")
        if executable:
            path.chmod(path.stat().st_mode | stat.S_IEXEC)
        return path

    def test_planted_slow_workload_is_a_difference(self):
        base = self.write("base", FAST, True)
        head = self.write("head", SLOW, True)
        found = part_speed.compare_programs(base, head, self.benchmarks)
        self.assertEqual(len(found), 1)
        self.assertIn("work is slower", found[0])

    def test_same_program_is_no_difference(self):
        base = self.write("base", FAST, True)
        self.assertEqual(part_speed.compare_programs(base, base, self.benchmarks), [])


if __name__ == "__main__":
    unittest.main()

import os
import signal
import stat
import sys
import tempfile
import time
import unittest
from pathlib import Path
from unittest import mock

import part_bytes
import part_tests
import same_behaviour
import sides
from sides import KitError, Side, entries
from test_main import Repository, part

HANGING_CARGO = f"""#!{sys.executable}
import subprocess
import sys
print("   Compiling weavon-server v0.1.0", flush=True)
print("     Running unittests src/lib.rs (target/debug/deps/weavon_server-0123456789abcdef)", flush=True)
print("test quick ... ok", flush=True)
print("test sleeps_for_ever has been running for over 60 seconds", flush=True)
child = subprocess.Popen(["sleep", "300"])
open("child.pid", "w").write(str(child.pid))
child.wait()
"""

SLEEPING_PROGRAM = f"""#!{sys.executable}
import subprocess
child = subprocess.Popen(["sleep", "300"])
open("child.pid", "w").write(str(child.pid))
child.wait()
"""


def script(path, text):
    path.write_text(text, encoding="utf-8")
    path.chmod(path.stat().st_mode | stat.S_IEXEC)
    return path


def is_gone(pid, seconds=3):
    deadline = time.monotonic() + seconds
    while time.monotonic() < deadline:
        try:
            os.kill(pid, 0)
        except ProcessLookupError:
            return True
        time.sleep(0.05)
    return False


class Limits(unittest.TestCase):
    def setUp(self):
        self.folder = tempfile.TemporaryDirectory()
        self.addCleanup(self.folder.cleanup)
        self.root = Path(self.folder.name)

    def side(self):
        return Side("base", "0" * 40, self.root, self.root / "target", self.root / "bin")

    def test_a_test_binary_that_hangs_is_stopped_and_named_with_its_test(self):
        script(self.root / "cargo", HANGING_CARGO)
        with mock.patch.dict(os.environ, {"PATH": f"{self.root}:{os.environ['PATH']}"}):
            with self.assertRaises(KitError) as stop:
                part_tests.run_side(self.side(), ["weavon-server"], binary_seconds=1)
        message = str(stop.exception)
        self.assertIn("weavon_server unittests src/lib.rs", message)
        self.assertIn("Tests still running: sleeps_for_ever.", message)
        self.assertTrue(is_gone(int((self.root / "child.pid").read_text())))

    def test_a_conversion_that_hangs_makes_the_kit_fail_and_leaves_no_child(self):
        program = script(self.root / "program", SLEEPING_PROGRAM)
        input_file = self.root / "one.md"
        input_file.write_text("text\n", encoding="utf-8")
        job = part_bytes.Job(input_file, None, "html")
        scratch = self.root / "scratch"
        scratch.mkdir()
        with mock.patch.object(part_bytes, "TIMEOUT_SECONDS", 1), mock.patch.object(tempfile, "tempdir", str(scratch)):
            with self.assertRaises(KitError) as stop:
                part_bytes.convert(program, job)
        self.assertIn("one.md -> html", str(stop.exception))
        self.assertIn("ran longer than 1 s", str(stop.exception))
        self.assertEqual(entries(scratch), [])

    def test_a_command_that_runs_too_long_is_stopped_with_its_children(self):
        program = script(self.root / "program", SLEEPING_PROGRAM)
        with self.assertRaises(KitError) as stop:
            sides.run_limited([str(program)], "the sleeper", 1, cwd=self.root)
        self.assertIn("the sleeper ran longer than 1 s", str(stop.exception))
        self.assertTrue(is_gone(int((self.root / "child.pid").read_text())))

    def test_a_command_inside_its_limit_returns_its_output(self):
        done = sides.run_limited(["echo", "ready"], "echo", 10, stdout=sides.subprocess.PIPE, text=True)
        self.assertEqual((done.returncode, done.stdout), (0, "ready\n"))


class Signals(Repository):
    def test_a_signal_stops_each_child_and_the_kit_fails_with_a_message(self):
        children = []

        def interrupt(_):
            children.append(sides.start_in_own_group(["sleep", "300"]))
            os.kill(os.getpid(), signal.SIGTERM)

        before = signal.getsignal(signal.SIGTERM)
        code, lines, err = self.main({"a": part("a", action=interrupt), "b": part("b")})
        self.assertEqual((code, lines), (2, []))
        self.assertIn("stopped by SIGTERM", err)
        self.assertIsNotNone(children[0].returncode)
        self.assertEqual(self.run_folders(), [])
        self.assertIs(signal.getsignal(signal.SIGTERM), before)


if __name__ == "__main__":
    unittest.main()

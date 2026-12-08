"""Tests of tools/measure/bin/limit-run. Run: python3 -m unittest discover -s tools/measure/tests"""

from __future__ import annotations

import contextlib
import importlib.machinery
import importlib.util
import io
import os
import subprocess
import sys
import tempfile
import time
import unittest
from pathlib import Path

TOOL = Path(__file__).resolve().parents[1] / "bin" / "limit-run"
ALLOCATE = "b = b'x' * (300 << 20); import time; time.sleep(30)"


def limit_run(*args: str) -> tuple[subprocess.CompletedProcess, float]:
    started = time.monotonic()
    done = subprocess.run([sys.executable, str(TOOL), *args], capture_output=True, text=True, timeout=60)
    return done, time.monotonic() - started


def alive(pid: int) -> bool:
    for _ in range(40):
        try:
            os.kill(pid, 0)
        except ProcessLookupError:
            return False
        time.sleep(0.05)
    return True


class LimitRun(unittest.TestCase):
    def test_the_exit_code_and_the_output_of_the_command_pass_through(self):
        done, _ = limit_run("100", "10", "/bin/sh", "-c", "echo out; echo err >&2; exit 3")
        self.assertEqual((done.returncode, done.stdout, done.stderr), (3, "out\n", "err\n"))

    def test_memory_of_a_grandchild_counts_and_stops_the_command(self):
        done, elapsed = limit_run("100", "30", "/bin/sh", "-c", f'"{sys.executable}" -c "{ALLOCATE}"; true')
        self.assertEqual(done.returncode, 137)
        self.assertRegex(done.stderr, r"^limit-run: memory \d+ MB is above the limit of 100 MB; stopped: ")
        self.assertLess(elapsed, 20)

    def test_the_time_limit_kills_a_descendant_in_another_session(self):
        with tempfile.TemporaryDirectory() as folder:
            marker = Path(folder) / "pid"
            leaver = (f"import os, time; os.setsid(); open({str(marker)!r}, 'w').write(str(os.getpid())); "
                      "time.sleep(60)")
            script = f'"{sys.executable}" -c "{leaver}" & sleep 60'
            done, elapsed = limit_run("500", "2", "/bin/sh", "-c", script)
            pid = int(marker.read_text())
        self.assertEqual(done.returncode, 137)
        self.assertIn("limit-run: time is above the limit of 2 s", done.stderr)
        self.assertLess(elapsed, 20)
        self.assertFalse(alive(pid))

    def test_a_process_left_in_the_group_is_killed_when_the_command_ends(self):
        with tempfile.TemporaryDirectory() as folder:
            marker = Path(folder) / "pid"
            done, _ = limit_run("500", "30", "/bin/sh", "-c", f"sleep 60 & echo $! > '{marker}'")
            pid = int(marker.read_text())
        self.assertEqual(done.returncode, 0)
        self.assertFalse(alive(pid))

    def test_a_termination_inside_the_wait_of_the_child_ends_the_tool(self):
        # The main loop waits for the child with `child.wait`, which holds the
        # wait lock of the child. The signal comes while the lock is held. A
        # handler that waits for the child again then waits forever.
        script = f"""
import importlib.machinery, importlib.util, os, signal, subprocess, sys, time
loader = importlib.machinery.SourceFileLoader("limit_run", {str(TOOL)!r})
module = importlib.util.module_from_spec(importlib.util.spec_from_loader("limit_run", loader))
loader.exec_module(module)
class Holding(subprocess.Popen):
    sent = False
    def wait(self, timeout=None):
        if timeout is not None and not Holding.sent:
            Holding.sent = True
            with self._waitpid_lock:
                os.kill(os.getpid(), signal.SIGTERM)
                time.sleep(0.2)
        return super().wait(timeout)
subprocess.Popen = Holding
sys.exit(module.main(["limit-run", "500", "60", "/bin/sleep", "60"]))
"""
        try:
            done = subprocess.run([sys.executable, "-c", script], capture_output=True, text=True, timeout=20)
        except subprocess.TimeoutExpired:
            self.fail("limit-run did not end after SIGTERM")
        self.assertEqual(done.returncode, 143, done.stderr)

    def test_the_command_does_not_start_when_memory_cannot_be_read(self):
        loader = importlib.machinery.SourceFileLoader("limit_run", str(TOOL))
        module = importlib.util.module_from_spec(importlib.util.spec_from_loader("limit_run", loader))
        loader.exec_module(module)
        module.LIBPROC = "/nonexistent/libproc.dylib"
        module.PROC_ROOT = "/nonexistent/proc"
        with tempfile.TemporaryDirectory() as folder:
            marker = Path(folder) / "started"
            err = io.StringIO()
            with contextlib.redirect_stderr(err):
                code = module.main(["limit-run", "100", "10", "/usr/bin/touch", str(marker)])
            self.assertEqual(code, module.REFUSED)
            self.assertFalse(marker.exists())
        self.assertIn("cannot read process memory", err.getvalue())

    def test_linux_procfs_reads_descendants_groups_and_rss(self):
        loader = importlib.machinery.SourceFileLoader("limit_run", str(TOOL))
        module = importlib.util.module_from_spec(importlib.util.spec_from_loader("limit_run", loader))
        loader.exec_module(module)
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            self_pid = os.getpid()
            entries = {
                self_pid: (f"{self_pid} (python3) R 1 {self_pid} {self_pid} 0", "100 20 0 0 0 0 0"),
                # Root process, child with spaces/parens in comm, grandchild in a new session, and a pgrp peer.
                1000: ("1000 (sh) S 1 1000 1000 0", "500 10 0 0 0 0 0"),
                1001: ("1001 (my (weird) proc) S 1000 1000 1000 0", "500 25 0 0 0 0 0"),
                1002: ("1002 (escaped) S 1001 1002 1002 0", "500 40 0 0 0 0 0"),
                1003: ("1003 (peer) S 1 1000 1000 0", "500 5 0 0 0 0 0"),
                2000: ("2000 (unrelated) S 1 2000 2000 0", "500 999 0 0 0 0 0"),
            }
            for pid, (stat, statm) in entries.items():
                pdir = root / str(pid)
                pdir.mkdir()
                (pdir / "stat").write_text(stat, encoding="ascii")
                (pdir / "statm").write_text(statm, encoding="ascii")
            procs = module.LinuxProcesses(str(root))
            self.assertEqual(procs.members(1000), {1000, 1001, 1002, 1003})
            self.assertEqual(procs.footprint(1001), 25 * procs.page_size)
            self.assertEqual(procs.footprint(999999), 0)


if __name__ == "__main__":
    unittest.main()

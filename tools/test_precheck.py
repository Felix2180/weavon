#!/usr/bin/env python3
from __future__ import annotations

import contextlib
import io
import os
import re
import stat
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT / "scripts"))
import gate  # noqa: E402

CHECKS = ["rust-fmt", "repo-hygiene", "adr-records", "adr-crates", "site-build", "issues-tidy", "generated-files", "licence-scan"]


def env_without_ci(**changes: str) -> dict[str, str]:
    env = {key: value for key, value in os.environ.items() if key != "CI"}
    env.update(changes)
    return env


class PrecheckTests(unittest.TestCase):
    def test_the_profile_runs_the_eight_checks_in_the_order_of_the_task(self) -> None:
        names = [check.name for check in gate.checks_for_profile("precheck")]
        self.assertEqual(names, CHECKS)

    def test_a_missing_licence_index_is_skipped_and_the_run_exits_with_0(self) -> None:
        only_licence = [check for check in gate.CHECKS if check.name == "licence-scan"]
        out, err = io.StringIO(), io.StringIO()
        with tempfile.TemporaryDirectory() as empty, \
                mock.patch.object(gate, "CHECKS", only_licence), \
                mock.patch.dict(os.environ, env_without_ci(WEAVON_ENV=empty), clear=True), \
                contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
            code = gate.main(["--profile", "precheck", "--keep-going"])
        self.assertEqual(code, 0, err.getvalue())
        self.assertRegex(out.getvalue(), r"SKIP licence-scan \(no local licence index")
        self.assertNotIn("FAIL", err.getvalue())

    def test_one_failing_check_gives_exit_1_and_the_other_checks_still_run(self) -> None:
        with tempfile.TemporaryDirectory() as folder:
            fake_cargo = Path(folder) / "cargo"
            fake_cargo.write_text("#!/bin/sh\necho 'planted format failure' >&2\nexit 1\n", encoding="utf-8")
            fake_cargo.chmod(fake_cargo.stat().st_mode | stat.S_IXUSR)
            empty_index = Path(folder) / "env"
            empty_index.mkdir()
            env = env_without_ci(PATH=f"{folder}{os.pathsep}{os.environ['PATH']}", WEAVON_ENV=str(empty_index))
            run = subprocess.run(
                [str(ROOT / "scripts/precheck.sh")], cwd=ROOT, env=env, capture_output=True, text=True, timeout=600,
            )
        self.assertEqual(run.returncode, 1, run.stdout + run.stderr)
        self.assertIn("FAIL at rust-fmt", run.stderr)
        for name in CHECKS:
            self.assertRegex(run.stdout, rf"gate \[precheck\]: {re.escape(name)} \(", f"{name} did not run")
        self.assertRegex(run.stdout, r"SKIP licence-scan")
        self.assertNotIn("FAIL at licence-scan", run.stderr)


if __name__ == "__main__":
    unittest.main()

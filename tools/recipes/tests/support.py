"""Shared helpers of the recipe tests.

A live test runs the real program. It takes the program from `WEAVON_BIN` and
skips when the variable is not set. `run_recipes.py --weavon PATH` sets it.
"""

from __future__ import annotations

import os
import subprocess
import sys
import unittest
from pathlib import Path

RECIPES = Path(__file__).resolve().parent.parent
FIXTURES = Path(__file__).resolve().parent / "fixtures"
sys.path.insert(0, str(RECIPES))


def weavon_bin() -> str | None:
    value = os.environ.get("WEAVON_BIN")
    return value if value and Path(value).is_file() else None


live = unittest.skipUnless(weavon_bin(), "set WEAVON_BIN to a weavon program to run the live recipe tests")


def weavon(*args: str, cwd: Path | None = None, check: bool = True) -> subprocess.CompletedProcess:
    proc = subprocess.run(
        [weavon_bin(), *args], cwd=cwd, capture_output=True, stdin=subprocess.DEVNULL, timeout=300
    )
    if check and proc.returncode != 0:
        raise AssertionError(f"weavon {' '.join(args)} exited {proc.returncode}: {proc.stderr.decode(errors='replace')}")
    return proc


def recipe(script: str, *args: str, cwd: Path | None = None, stdin: bytes | None = None) -> subprocess.CompletedProcess:
    return subprocess.run(
        [sys.executable, "-B", str(RECIPES / script), *args],
        cwd=cwd,
        input=stdin,
        stdin=None if stdin is not None else subprocess.DEVNULL,
        capture_output=True,
        timeout=600,
    )


def program(folder: Path, name: str, source: str) -> Path:
    """Writes a Python program that the recipes can start like a native program."""
    if os.name == "nt":
        script = folder / f"{name}.py"
        script.write_text(source, encoding="utf-8")
        launcher = folder / f"{name}.cmd"
        launcher.write_text(f'@"{sys.executable}" "{script}" %*\r\n', encoding="utf-8")
        return launcher
    launcher = folder / name
    launcher.write_text(f"#!{sys.executable}\n" + source, encoding="utf-8")
    launcher.chmod(0o755)
    return launcher

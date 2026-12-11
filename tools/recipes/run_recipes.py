#!/usr/bin/env python3
"""Run the test of each recipe in docs/recipes/ and print one pass or fail line for each.

    python3 tools/recipes/run_recipes.py --weavon target/debug/weavon

The page docs/recipes/NAME.md has its test in tools/recipes/tests/test_NAME.py,
with each hyphen of NAME as an underscore. A recipe passes when its test runs,
has no failure and skips no test, so a missing program is a failure here.
"""

from __future__ import annotations

import argparse
import io
import os
import subprocess
import sys
import unittest
from pathlib import Path

TOOLS = Path(__file__).resolve().parent
PAGES = TOOLS.parent.parent / "docs" / "recipes"
TESTS = TOOLS / "tests"


def recipes() -> list[str]:
    return sorted(page.stem for page in PAGES.glob("*.md") if page.name != "README.md")


def test_module(recipe: str) -> str:
    return "test_" + recipe.replace("-", "_")


def run(recipe: str) -> tuple[bool, str, str]:
    """Returns (passed, summary, details) for one recipe."""
    if not (TESTS / f"{test_module(recipe)}.py").is_file():
        return False, f"no tools/recipes/tests/{test_module(recipe)}.py", ""
    stream = io.StringIO()
    suite = unittest.defaultTestLoader.loadTestsFromName(test_module(recipe))
    result = unittest.TextTestRunner(stream=stream, verbosity=2).run(suite)
    problems = len(result.failures) + len(result.errors) + len(result.unexpectedSuccesses)
    passed = result.testsRun > 0 and problems == 0 and not result.skipped
    summary = f"{result.testsRun} tests"
    if problems:
        summary += f", {problems} failed"
    if result.skipped:
        summary += f", {len(result.skipped)} skipped"
    return passed, summary, stream.getvalue()


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="Run the test of each recipe in docs/recipes/.")
    parser.add_argument("--weavon", default=os.environ.get("WEAVON_BIN"), help="weavon program (default: $WEAVON_BIN)")
    args = parser.parse_args(argv)
    if not args.weavon or not Path(args.weavon).is_file():
        print("run_recipes: give a weavon program with --weavon PATH or WEAVON_BIN", file=sys.stderr)
        return 2
    weavon = str(Path(args.weavon).resolve())
    version = subprocess.run([weavon, "--version"], capture_output=True, text=True, stdin=subprocess.DEVNULL)
    if version.returncode != 0:
        print(f"run_recipes: {weavon} --version exited {version.returncode}", file=sys.stderr)
        return 2
    print(f"run_recipes: {version.stdout.splitlines()[0]} at {weavon}", flush=True)
    os.environ["WEAVON_BIN"] = weavon
    sys.path.insert(0, str(TESTS))
    failed = []
    for recipe in recipes():
        passed, summary, details = run(recipe)
        print(f"{recipe}: {'pass' if passed else 'fail'} ({summary})", flush=True)
        if not passed:
            failed.append(recipe)
            sys.stderr.write(details)
    print(f"run_recipes: {len(recipes()) - len(failed)} of {len(recipes())} recipes pass", flush=True)
    return 1 if failed or not recipes() else 0


if __name__ == "__main__":
    sys.exit(main())

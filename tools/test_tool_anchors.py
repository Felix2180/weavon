"""Each tool that reads a source file by a text anchor finds its anchor in the tree.

A tool that uses `tools/source_anchor.py` needs a row in `LOOKUPS`. The row
calls the function of the tool that reads the file. A Rust file that moves or
changes its text then fails this test, and the error names the tool, the file
and the anchor.
"""

from __future__ import annotations

import importlib.util
import re
import sys
import unittest
from pathlib import Path

TOOLS = Path(__file__).resolve().parent
ROOT = TOOLS.parent
sys.dont_write_bytecode = True
sys.path.insert(0, str(TOOLS))

import source_anchor  # noqa: E402

HIGHLIGHT_CASES = ROOT / "crates/weavon-highlight/tests/clean_languages"

LOOKUPS = {
    "crates/weavon-math/tools/diffrun.py": lambda tool: tool.pair_classes(),
    "crates/weavon-markdown-writer/tools/json_cases_probe.py": lambda tool: tool.cases(),
    "crates/weavon-lua/tools/classic-probe.py": lambda tool: tool.cases(),
    "crates/weavon-highlight/tools/oracle-tokens.py": lambda tool: [
        case for unit in sorted(HIGHLIGHT_CASES.glob("unit_*.rs")) for case in tool.cases(unit)
    ],
}


def load(rel: str):
    spec = importlib.util.spec_from_file_location(Path(rel).stem.replace("-", "_"), ROOT / rel)
    tool = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(tool)
    return tool


def tools_that_use_anchors() -> set[str]:
    folders = [ROOT / "tools", ROOT / "scripts", *ROOT.glob("crates/*/tools")]
    found = set()
    for folder in folders:
        for path in folder.rglob("*.py"):
            if path.name in ("source_anchor.py", Path(__file__).name):
                continue
            if re.search(r"\bsource_anchor\b", path.read_text(encoding="utf-8")):
                found.add(path.relative_to(ROOT).as_posix())
    return found


class ToolAnchorTest(unittest.TestCase):
    def test_each_anchor_of_each_tool_is_in_the_tree(self):
        for rel, lookup in LOOKUPS.items():
            with self.subTest(tool=rel):
                self.assertTrue(lookup(load(rel)), f"{rel} found no row in its source file")

    def test_each_tool_that_uses_anchors_has_a_lookup(self):
        self.assertEqual(tools_that_use_anchors() - set(LOOKUPS), set())

    def test_each_lookup_names_a_tool_that_uses_anchors(self):
        self.assertEqual(set(LOOKUPS) - tools_that_use_anchors(), set())


class GuardedTest(unittest.TestCase):
    def source(self, text="alpha\nbeta\n"):
        return source_anchor.Source("tools/demo.py", ROOT / "crates/demo/src/lib.rs", text)

    def test_a_missing_anchor_names_the_tool_the_file_and_the_anchor(self):
        def main():
            self.source().index("gamma")

        with self.assertRaises(SystemExit) as raised:
            source_anchor.guarded(main)
        self.assertEqual(
            raised.exception.code,
            "demo.py: crates/demo/src/lib.rs has no text 'gamma'",
        )

    def test_a_pattern_without_a_match_is_a_missing_anchor(self):
        with self.assertRaises(source_anchor.AnchorMissing):
            self.source().finditer(r"^gamma$")
        with self.assertRaises(source_anchor.AnchorMissing):
            self.source().search(r"^gamma$")

    def test_a_missing_end_anchor_is_a_missing_anchor(self):
        with self.assertRaises(source_anchor.AnchorMissing):
            self.source().section("alpha", "gamma")

    def test_a_section_runs_from_its_begin_anchor_to_its_end_anchor(self):
        self.assertEqual(self.source().section("alpha", "beta").text, "alpha\n")
        self.assertEqual(self.source().section("beta").text, "beta\n")

    def test_a_missing_file_is_a_missing_anchor(self):
        with self.assertRaises(source_anchor.AnchorMissing):
            source_anchor.Source("tools/demo.py", ROOT / "crates/demo/src/absent.rs")


if __name__ == "__main__":
    unittest.main()

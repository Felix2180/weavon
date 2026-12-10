"""Tests for `tools/hygiene_paths.py` and the `target-paths` hygiene rule."""

from __future__ import annotations

import sys
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT / "tools"))
import hygiene_paths  # noqa: E402


def findings(files: dict[str, str]) -> list[str]:
    with tempfile.TemporaryDirectory() as folder:
        root = Path(folder)
        for rel, text in files.items():
            (root / rel).parent.mkdir(parents=True, exist_ok=True)
            (root / rel).write_text(text, encoding="utf-8")
        return hygiene_paths.check_target_paths(root, sorted(files))


class TargetPathsTests(unittest.TestCase):
    def test_python_literal_paths_are_findings(self) -> None:
        found = findings(
            {
                "crates/x/tools/a.py": 'weavon = ROOT / "target/debug/weavon"\n',
                "crates/x/tests/b.py": 'w = WT / "target" / "debug" / "weavon"\n',
                "tools/c.py": 'raw = os.environ.get("CARGO_TARGET_DIR")\n',
            }
        )
        self.assertEqual([f.split(":")[:2] for f in found], [["crates/x/tests/b.py", "1"], ["crates/x/tools/a.py", "1"], ["tools/c.py", "1"]])
        self.assertIn("cargo_binary()", found[0])

    def test_shell_literal_path_is_a_finding(self) -> None:
        found = findings({"crates/x/tools/m.sh": "DRIVER=target/debug/examples/weavon-lua\n"})
        self.assertEqual(len(found), 1)
        self.assertIn("${CARGO_TARGET_DIR:-target}", found[0])

    def test_helper_paths_comments_and_docstrings_pass(self) -> None:
        found = findings(
            {
                "tools/paths.py": 'base = ROOT / "target/debug/weavon"\n',
                "tools/d.py": '"""Run target/debug/weavon after `cargo build`."""\n# "target/debug/weavon"\nw = cargo_binary()\n',
                "tools/e.sh": '# DRIVER=target/debug/x\nDRIVER="${CARGO_TARGET_DIR:-target}/debug/x"\nB=bindings/python/native/target/debug/y\n',
            }
        )
        self.assertEqual(found, [])



if __name__ == "__main__":
    unittest.main()

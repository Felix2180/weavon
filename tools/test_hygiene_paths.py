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


def data_folder_findings(files: dict[str, str]) -> list[str]:
    with tempfile.TemporaryDirectory() as folder:
        root = Path(folder)
        for rel, text in files.items():
            (root / rel).parent.mkdir(parents=True, exist_ok=True)
            (root / rel).write_text(text, encoding="utf-8")
        return hygiene_paths.check_data_folder(root, sorted(files))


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



class DataFolderTests(unittest.TestCase):
    def test_a_new_copy_of_the_lookup_is_a_finding(self) -> None:
        found = data_folder_findings(
            {
                "tools/a.py": 'env = Path(os.environ.get("WEAVON_ENV", ROOT.parent / "env"))\n',
                "tools/b.py": 'cache = os.environ["WEAVON_CACHE"]\n',
                "crates/x/tools/c.py": 'pack = os.environ.get("WEAVON_DATA_DIR") or ""\n',
                "tools/d.py": 'folder = Path(__file__).resolve().parents[3] / "env"\n',
                "tools/e.py": 'pack = os.getenv("WEAVON_DATA_DIR")\n',
            }
        )
        self.assertEqual(
            [f.split(":")[0] for f in found],
            ["crates/x/tools/c.py", "tools/a.py", "tools/b.py", "tools/d.py", "tools/e.py"],
        )
        self.assertIn("datapack_dir()", found[0])

    def test_the_helper_the_functions_and_plain_use_pass(self) -> None:
        found = data_folder_findings(
            {
                "tools/paths.py": 'raw = os.environ.get("WEAVON_ENV")\n',
                "tools/test_paths.py": 'os.environ["WEAVON_CACHE"] = "x"\n',
                "tools/measure/licence_scan.py": 'if os.environ.get("WEAVON_ENV"):\n',
                "tools/f.py": 'cache = paths.cache_dir() / "fmt"\nenv = {"WEAVON_DATA_DIR": str(paths.datapack_dir())}\n',
                "tools/g.py": '"""Read os.environ.get("WEAVON_ENV") in the helper."""\n# os.environ["WEAVON_CACHE"]\nx = 1\n',
                "tools/h.sh": 'out="${WEAVON_ENV:?source env.sh first}/x"\n',
            }
        )
        self.assertEqual(found, [])


if __name__ == "__main__":
    unittest.main()

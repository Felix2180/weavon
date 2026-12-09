"""Unit and repo-wide audit tests for `tools/paths.py`."""

from __future__ import annotations

import sys
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT / "tools"))
import paths  # noqa: E402


class CargoPathsTests(unittest.TestCase):
    def test_windows_adds_exe_suffix_and_unix_uses_empty_suffix(self) -> None:
        repo = Path("/repo")
        self.assertEqual(
            paths.cargo_binary("weavon", "debug", root=repo, env_value="", platform="win32"),
            repo / "target" / "debug" / "weavon.exe",
        )
        self.assertEqual(
            paths.cargo_binary("weavon-harness", "debug", root=repo, env_value="", platform="win32"),
            repo / "target" / "debug" / "weavon-harness.exe",
        )
        self.assertEqual(
            paths.cargo_binary("latex_write", "debug", example=True, root=repo, env_value="", platform="win32"),
            repo / "target" / "debug" / "examples" / "latex_write.exe",
        )
        self.assertEqual(
            paths.cargo_binary("weavon", "dist", root=repo, env_value="", platform="linux"),
            repo / "target" / "dist" / "weavon",
        )
        self.assertEqual(
            paths.cargo_binary("weavon", "dist", root=repo, env_value="", platform="darwin"),
            repo / "target" / "dist" / "weavon",
        )

    def test_empty_cargo_target_dir_acts_as_unset(self) -> None:
        repo = Path("/repo")
        self.assertEqual(paths.cargo_target_dir(root=repo, env_value=""), repo / "target")
        self.assertEqual(paths.cargo_target_dir(root=repo, env_value="custom-target"), repo / "custom-target")
        self.assertEqual(paths.cargo_target_dir(root=repo, env_value="/abs/target"), Path("/abs/target"))

    def test_relative_cargo_target_dir_resolves_against_the_cargo_working_directory(self) -> None:
        native = Path("/r/bindings/python/native")
        # `cargo build --manifest-path bindings/python/native/Cargo.toml` runs in /r.
        self.assertEqual(
            paths.cargo_target_dir(root=native, env_value="tgt", cwd=Path("/r")),
            Path("/r/tgt"),
        )
        # Without a relative value the workspace of the manifest owns `target/`.
        self.assertEqual(
            paths.cargo_target_dir(root=native, env_value="", cwd=Path("/r")),
            native / "target",
        )
        self.assertEqual(
            paths.cargo_target_dir(root=native, env_value="/abs/t", cwd=Path("/r")),
            Path("/abs/t"),
        )
        self.assertEqual(
            paths.cargo_binary("weavon", "dist", root=native, env_value="../t", cwd=Path("/r/sub"), platform="linux"),
            Path("/r/sub/../t/dist/weavon"),
        )


if __name__ == "__main__":
    unittest.main()

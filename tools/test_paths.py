"""Unit and repo-wide audit tests for `tools/paths.py`."""

from __future__ import annotations

import contextlib
import io
import os
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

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


def git(folder: Path, *args: str) -> None:
    subprocess.run(
        ["git", "-c", "user.name=t", "-c", "user.email=t@example.com", *args],
        cwd=folder, check=True, capture_output=True,
    )


class DataFolderTests(unittest.TestCase):
    def setUp(self) -> None:
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.top = Path(self.temp.name).resolve()
        self.clone = self.top / "clone"
        self.clone.mkdir()
        git(self.clone, "init", "-q")
        git(self.clone, "commit", "-q", "--allow-empty", "-m", "first")
        self.env = {k: v for k, v in os.environ.items() if k not in {"WEAVON_ENV", "WEAVON_CACHE", "WEAVON_DATA_DIR"}}
        self.env["GIT_CEILING_DIRECTORIES"] = str(self.top)
        patcher = mock.patch.dict(os.environ, self.env, clear=True)
        patcher.start()
        self.addCleanup(patcher.stop)

    def test_main_checkout_uses_the_env_folder_beside_the_clone(self) -> None:
        (self.top / "env").mkdir()
        self.assertEqual(paths.env_dir(self.clone), self.top / "env")
        self.assertEqual(paths.datapack_dir(self.clone), self.top / "env" / "datapack")
        self.assertEqual(paths.cache_dir(self.clone), self.top / "env" / "cache")

    def test_linked_worktree_uses_the_folder_of_the_main_checkout(self) -> None:
        (self.top / "env").mkdir()
        tree = self.top / "worktrees" / "topic" / "weavon"
        git(self.clone, "worktree", "add", "-q", "-b", "topic", str(tree))
        try:
            self.assertEqual(paths.env_dir(tree), paths.env_dir(self.clone))
            self.assertEqual(paths.datapack_dir(tree), self.top / "env" / "datapack")
            self.assertEqual(paths.cache_dir(tree), self.top / "env" / "cache")
        finally:
            git(self.clone, "worktree", "remove", "--force", str(tree))

    def test_variables_override_the_default(self) -> None:
        (self.top / "env").mkdir()
        with mock.patch.dict(os.environ, {"WEAVON_ENV": str(self.top / "other")}):
            self.assertEqual(paths.env_dir(self.clone), self.top / "other")
            self.assertEqual(paths.datapack_dir(self.clone), self.top / "other" / "datapack")
            self.assertEqual(paths.cache_dir(self.clone), self.top / "other" / "cache")
        with mock.patch.dict(os.environ, {"WEAVON_DATA_DIR": "/pack", "WEAVON_CACHE": "/cache"}):
            self.assertEqual(paths.datapack_dir(self.clone), Path("/pack"))
            self.assertEqual(paths.cache_dir(self.clone), Path("/cache"))
        with mock.patch.dict(os.environ, {"WEAVON_ENV": "", "WEAVON_DATA_DIR": "", "WEAVON_CACHE": ""}):
            self.assertEqual(paths.cache_dir(self.clone), self.top / "env" / "cache")

    def test_missing_folder_names_the_variable_once_and_keeps_the_path(self) -> None:
        lonely = self.top / "lonely"
        lonely.mkdir()
        git(lonely, "init", "-q")
        stderr = io.StringIO()
        with contextlib.redirect_stderr(stderr):
            first = paths.env_dir(lonely)
            second = paths.datapack_dir(lonely)
        self.assertEqual(first, self.top / "env")
        self.assertEqual(second, self.top / "env" / "datapack")
        self.assertEqual(len(stderr.getvalue().splitlines()), 1)
        self.assertIn("Set WEAVON_ENV", stderr.getvalue())
        self.assertIn(str(self.top / "env"), stderr.getvalue())

    def test_folder_outside_a_clone_uses_the_folder_beside_the_root(self) -> None:
        loose = self.top / "loose" / "weavon"
        loose.mkdir(parents=True)
        (self.top / "loose" / "env").mkdir()
        self.assertEqual(paths.env_dir(loose), self.top / "loose" / "env")


if __name__ == "__main__":
    unittest.main()

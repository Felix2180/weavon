"""Unit and repo-wide audit tests for `tools/paths.py`."""

from __future__ import annotations

import ast
import re
import sys
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT / "tools"))
import paths  # noqa: E402


# Detects hardcoded Python expressions assembling target/<profile>/weavon or
# target/<profile>/examples/<name> directly instead of calling tools/paths.py.
HARDCODED_TARGET_BINARY = re.compile(
    r"""(?x)
    (?:"|')target/(?:debug|release|dist)/(?:weavon|weavon-harness|examples/[a-zA-Z0-9_-]+)(?:"|')
    | (?:"|')target(?:"|')\s*[/,]\s*(?:"|')(?:debug|release|dist)(?:"|')\s*[/,]\s*(?:"|')(?:weavon|weavon-harness|examples)(?:"|')
    | os\.environ\.get\(\s*(?:"|')CARGO_TARGET_DIR(?:"|')
    """
)


def _docstring_lines(source: str) -> set[int]:
    lines: set[int] = set()
    tree = ast.parse(source)
    for node in ast.walk(tree):
        if isinstance(node, (ast.Module, ast.ClassDef, ast.FunctionDef, ast.AsyncFunctionDef)):
            body = getattr(node, "body", None)
            if (
                body
                and isinstance(body[0], ast.Expr)
                and isinstance(body[0].value, ast.Constant)
                and isinstance(body[0].value.value, str)
            ):
                start = body[0].lineno
                end = body[0].end_lineno or start
                lines.update(range(start, end + 1))
    return lines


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

    def test_no_python_tool_hardcodes_target_weavon_path(self) -> None:
        dirs = [ROOT / "scripts", ROOT / "tools"]
        dirs.extend(sorted((ROOT / "crates").glob("*/tools")))
        offenders: list[str] = []
        for base in dirs:
            if not base.exists():
                continue
            for file in sorted(base.rglob("*.py")):
                rel = file.relative_to(ROOT).as_posix()
                if file.name.startswith("._") or "__pycache__" in file.parts:
                    continue
                if rel in {
                    "tools/paths.py",
                    "tools/test_paths.py",
                    "tools/site/build_site.py",
                    "tools/site/site_copy.py",
                    "tools/site/site_data.py",
                }:
                    continue
                source = file.read_text(encoding="utf-8")
                doc_lines = _docstring_lines(source)
                for lineno, line in enumerate(source.splitlines(), 1):
                    stripped = line.strip()
                    if lineno in doc_lines or stripped.startswith("#"):
                        continue
                    if HARDCODED_TARGET_BINARY.search(line):
                        offenders.append(f"{rel}:{lineno}: {stripped}")
        self.assertEqual(offenders, [], "Hardcoded target binary paths found:\n" + "\n".join(offenders))


if __name__ == "__main__":
    unittest.main()

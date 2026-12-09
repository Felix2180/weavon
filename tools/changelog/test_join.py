from __future__ import annotations

import contextlib
import io
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import join  # noqa: E402

HISTORY = "## [0.3.0] - 2026-12-07\n\n- Old entry.\n"


class Repo:
    def __init__(self, root: Path, unreleased: str = "", fragments: dict[str, str] | None = None) -> None:
        self.root = root
        (root / "CHANGELOG.md").write_text(f"# Changelog\n\n## [Unreleased]\n\n{unreleased}{HISTORY}", encoding="utf-8")
        (root / "changelog.d").mkdir()
        (root / "changelog.d/README.md").write_text("### Not a fragment\n\n- No.\n", encoding="utf-8")
        for name, text in (fragments or {}).items():
            (root / "changelog.d" / name).write_text(text, encoding="utf-8")

    def changelog(self) -> str:
        return (self.root / "CHANGELOG.md").read_text(encoding="utf-8")

    def fragments(self) -> list[str]:
        return sorted(p.name for p in (self.root / "changelog.d").iterdir())

    def run(self, *argv: str) -> tuple[int, str, str]:
        out, err = io.StringIO(), io.StringIO()
        with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
            code = join.main(["--root", str(self.root), *argv])
        return code, out.getvalue(), err.getvalue()


class JoinTests(unittest.TestCase):
    def setUp(self) -> None:
        tmp = tempfile.TemporaryDirectory(prefix="weavon-changelog-")
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)

    def test_check_joins_changelog_lines_then_fragments_by_heading(self) -> None:
        repo = Repo(
            self.root,
            unreleased="### Fixed\n\n- Direct line.\n\n",
            fragments={
                "b-pdf.md": "### Added\n\n- PDF entry\n  on two lines.\n",
                "a-org.md": "### Fixed\n\n- Org entry.\n\n### Added\n\n- Org option.\n",
                "._a-org.md": "binary metadata",
            },
        )
        code, out, _ = repo.run("--check")
        self.assertEqual(code, 0)
        self.assertEqual(
            out,
            "### Fixed\n\n- Direct line.\n- Org entry.\n\n"
            "### Added\n\n- Org option.\n- PDF entry\n  on two lines.\n",
        )

    def test_check_prints_nothing_when_nothing_is_pending(self) -> None:
        self.assertEqual(Repo(self.root).run("--check"), (0, "", ""))

    def test_release_writes_version_section_and_deletes_fragments(self) -> None:
        repo = Repo(self.root, unreleased="### Fixed\n\n- Direct line.\n\n", fragments={"org.md": "### Fixed\n\n- Org entry.\n"})
        self.assertEqual(repo.run("--release", "0.3.1", "--date", "2026-12-10")[0], 0)
        self.assertEqual(
            repo.changelog(),
            "# Changelog\n\n## [Unreleased]\n\n## [0.3.1] - 2026-12-10\n\n"
            "### Fixed\n\n- Direct line.\n- Org entry.\n\n" + HISTORY,
        )
        self.assertEqual(repo.fragments(), ["README.md"])
        self.assertEqual(repo.run("--check"), (0, "", ""))

    def test_release_with_nothing_pending_fails_and_changes_nothing(self) -> None:
        repo = Repo(self.root)
        before = repo.changelog()
        code, _, err = repo.run("--release", "0.3.1")
        self.assertEqual(code, 1)
        self.assertIn("nothing to release", err)
        self.assertEqual(repo.changelog(), before)

    def test_split_moves_unreleased_lines_and_keeps_the_joined_text(self) -> None:
        unreleased = "### CLI\n\n- One.\n\n  Second paragraph.\n- Two.\n\n### Fixed\n\n- Three.\n\n"
        repo = Repo(self.root, unreleased=unreleased)
        before = repo.run("--check")
        self.assertEqual(repo.run("--split", "moved"), (0, "changelog.d/moved.md\n", ""))
        self.assertEqual(repo.changelog(), f"# Changelog\n\n## [Unreleased]\n\n{HISTORY}")
        self.assertEqual(repo.run("--check"), before)
        code, _, err = repo.run("--split", "moved")
        self.assertEqual(code, 1)
        self.assertIn("exists", err)

    def test_malformed_fragments_fail(self) -> None:
        cases = {
            "text before a heading": "- No heading.\n",
            "heading without entry": "### Fixed\n\n### Added\n\n- One.\n",
        }
        for label, text in cases.items():
            with self.subTest(label), tempfile.TemporaryDirectory() as tmp:
                code, out, err = Repo(Path(tmp), fragments={"bad.md": text}).run("--check")
                self.assertEqual((code, out), (1, ""))
                self.assertIn("changelog.d/bad.md", err)

    def test_missing_unreleased_heading_fails(self) -> None:
        repo = Repo(self.root)
        (self.root / "CHANGELOG.md").write_text(HISTORY, encoding="utf-8")
        code, _, err = repo.run("--check")
        self.assertEqual(code, 1)
        self.assertIn("[Unreleased]", err)


if __name__ == "__main__":
    unittest.main()

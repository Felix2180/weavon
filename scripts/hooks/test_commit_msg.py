#!/usr/bin/env python3
"""Tests for scripts/hooks/commit-msg across C and UTF-8 locales."""

from __future__ import annotations

import os
import subprocess
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
HOOK = ROOT / "scripts/hooks/commit-msg"


def run_hook(message: str, locale: str | None = None) -> str:
    with tempfile.NamedTemporaryFile("w", encoding="utf-8", delete=False) as tmp:
        tmp.write(message)
        path = Path(tmp.name)
    try:
        env = os.environ.copy()
        if locale is not None:
            env["LC_ALL"] = locale
            env["LANG"] = locale
        proc = subprocess.run([str(HOOK), str(path)], env=env, capture_output=True, text=True)
        if proc.returncode != 0:
            raise AssertionError(f"hook exited {proc.returncode}: {proc.stderr}")
        return path.read_text(encoding="utf-8")
    finally:
        path.unlink(missing_ok=True)


class CommitMsgHookTests(unittest.TestCase):
    def test_false_positives_preserved_in_body_and_standalone_paragraphs(self) -> None:
        message = (
            "docs: explain manual generation\n"
            "\n"
            "- Generated with [Pandoc](https://pandoc.org) for the manual.\n"
            "> Generated with Claudette v2.\n"
            "日本語 Generated with [Claude Code](https://claude.com/claude-code)\n"
            "中Generated with Claude Code\n"
        )
        for locale in ("C", "en_US.UTF-8"):
            self.assertEqual(run_hook(message, locale), message, f"locale={locale}")

    def test_false_positives_preserved_even_as_final_paragraph(self) -> None:
        for line in (
            "- Generated with [Pandoc](https://pandoc.org) for the manual.",
            "> Generated with Claudette v2.",
            "中Generated with Claude Code",
            "Generated with [Pandoc](https://pandoc.org)",
        ):
            message = f"docs: sample\n\n{line}\n"
            for locale in ("C", "en_US.UTF-8"):
                self.assertEqual(run_hook(message, locale), message, f"line={line!r} locale={locale}")

    def test_ai_trailers_removed_across_tools(self) -> None:
        message = (
            "fix(pdf): clamp table column widths\n"
            "\n"
            "Keep column widths within the page margin.\n"
            "\n"
            "🤖 Generated with [Claude Code](https://claude.com/claude-code)\n"
            "Generated with Gemini CLI\n"
            "Generated with Codex\n"
            "✨ Generated with [Cursor](https://cursor.com)\n"
            "Claude-Session: 12345678-abcd-ef00\n"
            "Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>\n"
            "Co-Authored-By: Gemini CLI <gemini@google.com>\n"
            "Co-Authored-By: Codex <noreply@openai.com>\n"
        )
        expected = (
            "fix(pdf): clamp table column widths\n"
            "\n"
            "Keep column widths within the page margin.\n"
        )
        for locale in ("C", "en_US.UTF-8"):
            self.assertEqual(run_hook(message, locale), expected, f"locale={locale}")

    def test_split_trailer_paragraphs_and_human_co_author_kept(self) -> None:
        message = (
            "feat(cli): add option\n"
            "\n"
            "Body paragraph.\n"
            "\n"
            "🤖 Generated with [Claude Code](https://claude.com/claude-code)\n"
            "\n"
            "Signed-off-by: Alice Smith <alice@example.org>\n"
            "Co-Authored-By: Claude Monet <c.monet@example.org>\n"
            "Co-Authored-By: Claude <noreply@anthropic.com>\n"
        )
        expected = (
            "feat(cli): add option\n"
            "\n"
            "Body paragraph.\n"
            "\n"
            "Signed-off-by: Alice Smith <alice@example.org>\n"
            "Co-Authored-By: Claude Monet <c.monet@example.org>\n"
        )
        for locale in ("C", "en_US.UTF-8"):
            self.assertEqual(run_hook(message, locale), expected, f"locale={locale}")

    def test_attribution_example_in_body_never_removed(self) -> None:
        message = (
            "fix(hooks): keep body examples intact\n"
            "\n"
            "Co-Authored-By: Claude <noreply@anthropic.com>\n"
            "🤖 Generated with [Claude Code](https://claude.com/claude-code)\n"
            "\n"
            "The lines above are examples in the commit body.\n"
            "\n"
            "Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>\n"
        )
        expected = (
            "fix(hooks): keep body examples intact\n"
            "\n"
            "Co-Authored-By: Claude <noreply@anthropic.com>\n"
            "🤖 Generated with [Claude Code](https://claude.com/claude-code)\n"
            "\n"
            "The lines above are examples in the commit body.\n"
        )
        for locale in ("C", "en_US.UTF-8"):
            self.assertEqual(run_hook(message, locale), expected, f"locale={locale}")

    def test_interactive_git_comments_preserved(self) -> None:
        message = (
            "fix(ast): normalize empty spans\n"
            "\n"
            "Generated with Codex\n"
            "\n"
            "# Please enter the commit message for your changes.\n"
            "# On branch main\n"
        )
        expected = (
            "fix(ast): normalize empty spans\n"
            "\n"
            "# Please enter the commit message for your changes.\n"
            "# On branch main\n"
        )
        for locale in ("C", "en_US.UTF-8"):
            self.assertEqual(run_hook(message, locale), expected, f"locale={locale}")


if __name__ == "__main__":
    unittest.main()

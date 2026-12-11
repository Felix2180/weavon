from __future__ import annotations

import tempfile
import unittest
from pathlib import Path

from support import FIXTURES, RECIPES, live, recipe, weavon

ANKI_HEADER = ["#separator:tab", "#html:true", "#guid column:1", "#notetype column:2", "#deck column:3"]


class AnkiDeckTests(unittest.TestCase):
    def deck(self, source: Path) -> list[list[str]]:
        text = weavon(str(source), "-L", str(RECIPES / "anki.lua"), "-t", "plain").stdout.decode("utf-8")
        lines = text.rstrip("\n").split("\n")
        self.assertEqual(lines[:5], ANKI_HEADER)
        return [line.split("\t") for line in lines[5:]]

    @live
    def test_each_level_2_heading_is_one_note(self) -> None:
        notes = self.deck(FIXTURES / "cards.md")
        self.assertEqual(
            [note[1:] for note in notes],
            [
                ["Basic", "Geography", "Capital of France?", "<p>Paris</p>"],
                ["Cloze", "Geography", "The capital of {{c1::Italy}} is Rome.", "<p>It is also the largest city of Italy.</p>"],
                ["Basic", "Geography", "What is <em>bold</em>?", "<p>A line with a tab.</p>"],
            ],
        )

    @live
    def test_note_ids_are_stable_when_the_back_changes(self) -> None:
        with tempfile.TemporaryDirectory(prefix="weavon-anki-") as tmp:
            edited = Path(tmp) / "cards.md"
            edited.write_text((FIXTURES / "cards.md").read_text(encoding="utf-8").replace("Paris", "Paris, on the Seine"), encoding="utf-8")
            before, after = self.deck(FIXTURES / "cards.md"), self.deck(edited)
        self.assertEqual([n[0] for n in before], [n[0] for n in after])
        self.assertEqual(len({n[0] for n in before}), 3)
        self.assertEqual(after[0][4], "<p>Paris, on the Seine</p>")


class ChapterReportTests(unittest.TestCase):
    @live
    def test_words_and_minutes_for_each_chapter(self) -> None:
        with tempfile.TemporaryDirectory(prefix="weavon-report-") as tmp:
            book = Path(tmp) / "book.md"
            book.write_text("# One | intro\n\n" + "word " * 300 + "\n\n# Two\n\nTen short words are in this chapter of the book.\n", encoding="utf-8")
            text = weavon(str(book), "-L", str(RECIPES / "chapter_report.lua"), "-t", "plain").stdout.decode("utf-8")
        self.assertEqual(
            text,
            "| Chapter | Words | Minutes |\n| --- | ---: | ---: |\n"
            "| One \\| intro | 300 | 2 |\n| Two | 10 | 1 |\n| Total | 310 | 2 |\n",
        )


class AuthoritiesTests(unittest.TestCase):
    def test_table_groups_cases_statutes_and_regulations(self) -> None:
        result = recipe("authorities.py", str(FIXTURES / "brief.md"))
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(
            result.stdout.decode("utf-8"),
            "# Table of authorities\n\n"
            "## Cases\n\n"
            "- *Anderson v. Liberty Lobby, Inc.*, 477 U.S. 242 (1986): Standard of review\n"
            "- *Doe v. Smith*, 123 F.3d 456 (4th Cir. 1999): The claim\n"
            "- *Monroe v. Pape*, 365 U.S. 167 (1961): Statement of the case, The claim\n\n"
            "## Statutes\n\n"
            "- 42 U.S.C. § 1983: Statement of the case, The claim\n"
            "- 42 U.S.C. § 1988: The claim\n\n"
            "## Regulations\n\n"
            "- 29 C.F.R. § 1630.2(g): Standard of review\n",
        )

    @live
    def test_a_word_brief_gives_the_same_table(self) -> None:
        with tempfile.TemporaryDirectory(prefix="weavon-brief-") as tmp:
            docx, markdown = Path(tmp) / "brief.docx", Path(tmp) / "brief.md"
            weavon(str(FIXTURES / "brief.md"), "-o", str(docx))
            weavon(str(docx), "-t", "gfm", "--wrap=none", "-o", str(markdown))
            from_word = recipe("authorities.py", str(markdown)).stdout
        self.assertEqual(from_word, recipe("authorities.py", str(FIXTURES / "brief.md")).stdout)


class PreviewCardTests(unittest.TestCase):
    @live
    def test_card_has_the_title_description_and_authors(self) -> None:
        with tempfile.TemporaryDirectory(prefix="weavon-card-") as tmp:
            post = Path(tmp) / "post.md"
            post.write_text(
                "---\ntitle: Notes & sketches\ndescription: Two weeks on the coast.\n"
                "author: [Ana Silva, Li Wei]\ndate: 2026-12-01\n---\n\nBody text that the card leaves out.\n",
                encoding="utf-8",
            )
            html = weavon(str(post), "-s", "--template", str(RECIPES / "card.html")).stdout.decode("utf-8")
        self.assertIn("<h1>Notes &amp; sketches</h1>", html)
        self.assertIn("<p>Two weeks on the coast.</p>", html)
        self.assertIn('<p class="byline">Ana Silva, Li Wei · 2026-12-01</p>', html)
        self.assertNotIn("Body text", html)


if __name__ == "__main__":
    unittest.main()

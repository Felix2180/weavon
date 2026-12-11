from __future__ import annotations

import re
import tempfile
import unittest
import zipfile
from pathlib import Path

from support import FIXTURES, RECIPES, live, weavon

PROFILES = RECIPES / "profiles"
PAGE = RECIPES.parent.parent / "docs" / "recipes" / "device-profiles.md"
MM = 72 / 25.4


def media_boxes(pdf: Path) -> set[tuple[float, float]]:
    boxes = re.findall(rb"/MediaBox\s*\[\s*0\s+0\s+([\d.]+)\s+([\d.]+)\s*\]", pdf.read_bytes())
    return {(round(float(w) / MM), round(float(h) / MM)) for w, h in boxes}


class DeviceProfileTests(unittest.TestCase):
    def test_the_page_lists_each_profile_and_each_listed_profile_exists(self) -> None:
        listed = set(re.findall(r"profiles/([a-z]+)\.yaml", PAGE.read_text(encoding="utf-8")))
        self.assertEqual(listed, {path.stem for path in PROFILES.glob("*.yaml")})

    def convert(self, profile: str, ext: str, source: Path = FIXTURES / "profile.md") -> Path:
        tmp = tempfile.TemporaryDirectory(prefix="weavon-profile-")
        self.addCleanup(tmp.cleanup)
        output = Path(tmp.name) / f"{profile}.{ext}"
        weavon("-d", str(PROFILES / f"{profile}.yaml"), str(source), "-o", str(output))
        return output

    @live
    def test_remarkable_page_is_157_by_210_mm(self) -> None:
        self.assertEqual(media_boxes(self.convert("remarkable", "pdf")), {(157, 210)})

    @live
    def test_phone_page_is_90_by_160_mm(self) -> None:
        self.assertEqual(media_boxes(self.convert("phone", "pdf")), {(90, 160)})

    @live
    def test_kindle_is_epub_3_with_one_chapter_for_each_heading(self) -> None:
        with zipfile.ZipFile(self.convert("kindle", "epub")) as epub:
            self.assertEqual(epub.read("mimetype"), b"application/epub+zip")
            opf = next(name for name in epub.namelist() if name.endswith(".opf"))
            self.assertIn(b'version="3.0"', epub.read(opf))
            chapters = [name for name in epub.namelist() if re.search(r"ch\d+\.xhtml$", name)]
            self.assertEqual(len(chapters), 2)

    @live
    def test_word_has_built_in_heading_styles_and_raw_html_as_text(self) -> None:
        with zipfile.ZipFile(self.convert("word", "docx")) as docx:
            body = docx.read("word/document.xml").decode("utf-8")
        self.assertEqual(body.count('w:val="Heading1"'), 2)
        self.assertIn("Raw HTML block", body)
        self.assertIn("&lt;div", body)

    @live
    def test_google_docs_is_opendocument_text_with_raw_html_as_text(self) -> None:
        with zipfile.ZipFile(self.convert("gdocs", "odt")) as odt:
            self.assertEqual(odt.read("mimetype"), b"application/vnd.oasis.opendocument.text")
            self.assertIn("&lt;div", odt.read("content.xml").decode("utf-8"))

    @live
    def test_slack_is_mrkdwn(self) -> None:
        text = self.convert("slack", "txt").read_text(encoding="utf-8")
        self.assertEqual(
            text.split("\n\n"),
            [
                "*First chapter*",
                "Some *bold* text, _italic_ text and a <https://example.org/notes|link>.",
                "&lt;div class=“note”&gt;Raw HTML block&lt;/div&gt;",
                "*Second chapter*",
                "- one\n- two\n",
            ],
        )

    @live
    def test_slack_keeps_nested_marks_links_and_code(self) -> None:
        tmp = tempfile.TemporaryDirectory(prefix="weavon-slack-")
        self.addCleanup(tmp.cleanup)
        source = Path(tmp.name) / "nested.md"
        source.write_text(
            "# Release [v2](https://example.org/v2)\n\n"
            "**Deadline is _Friday_ noon**\n\n"
            "**See [the docs](https://example.org/docs) first**\n\n"
            "Run `make test` & `a<b` now.\n\n"
            "```sh\nmake test && echo \"<ok>\"\n```\n\n"
            "> quoted *x* & y\n>\n> second **b**\n",
            encoding="utf-8",
        )
        self.assertEqual(
            self.convert("slack", "txt", source).read_text(encoding="utf-8").split("\n\n"),
            [
                "*Release <https://example.org/v2|v2>*",
                "*Deadline is _Friday_ noon*",
                "*See <https://example.org/docs|the docs> first*",
                "Run `make test` &amp; `a&lt;b` now.",
                "```\nmake test &amp;&amp; echo \"&lt;ok&gt;\"\n```\n> quoted _x_ &amp; y\n>\n> second *b*\n",
            ],
        )

    @live
    def test_arxiv_is_one_standalone_latex_file(self) -> None:
        tex = self.convert("arxiv", "tex").read_text(encoding="utf-8")
        self.assertIn("\\documentclass", tex)
        self.assertIn("\\section{First chapter}", tex)
        self.assertTrue(tex.rstrip().endswith("\\end{document}"))


if __name__ == "__main__":
    unittest.main()

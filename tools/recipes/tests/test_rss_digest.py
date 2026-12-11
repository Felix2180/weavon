from __future__ import annotations

import tempfile
import unittest
import zipfile
from pathlib import Path

from support import FIXTURES, live, recipe, weavon


class RssDigestTests(unittest.TestCase):
    def setUp(self) -> None:
        tmp = tempfile.TemporaryDirectory(prefix="weavon-rss-")
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)

    def digest(self) -> str:
        result = recipe("rss_digest.py", str(FIXTURES / "feed.rss"), str(FIXTURES / "feed.atom"), "--title", "Morning news")
        self.assertEqual(result.returncode, 0, result.stderr)
        return result.stdout.decode("utf-8")

    def test_groups_by_day_newest_first_and_removes_duplicates(self) -> None:
        self.assertEqual(
            self.digest(),
            "---\n"
            'title: "Morning news"\n'
            "---\n\n"
            "# 2026-12-02\n\n"
            "- [Harbour bridge opens \\[updated\\]](<https://news.example.org/bridge>) (Example News)\n"
            "- [Rain all week](<https://weather.example.org/rain>) (Weather Notes)\n\n"
            "# 2026-12-01\n\n"
            "- [Library adds Sunday hours](<https://news.example.org/library>) (Example News)\n\n"
            "# Undated\n\n"
            "- [Archive note](<https://weather.example.org/archive>) (Weather Notes)\n",
        )

    def test_a_feed_with_a_doctype_is_refused(self) -> None:
        feed = self.root / "bad.xml"
        feed.write_text('<?xml version="1.0"?><!DOCTYPE rss [<!ENTITY x "y">]><rss><channel/></rss>', encoding="utf-8")
        result = recipe("rss_digest.py", str(feed))
        self.assertEqual(result.returncode, 2)
        self.assertIn(b"DOCTYPE", result.stderr)

    @live
    def test_digest_converts_to_epub(self) -> None:
        source = self.root / "digest.md"
        source.write_text(self.digest(), encoding="utf-8")
        weavon(str(source), "-o", str(self.root / "digest.epub"))
        with zipfile.ZipFile(self.root / "digest.epub") as epub:
            text = b"".join(epub.read(name) for name in epub.namelist() if name.endswith(".xhtml"))
        self.assertIn(b"Morning news", text)
        self.assertIn(b'href="https://weather.example.org/rain"', text)
        self.assertEqual(text.count(b">Harbour bridge opens [updated]</a>"), 1)


if __name__ == "__main__":
    unittest.main()

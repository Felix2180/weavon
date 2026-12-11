from __future__ import annotations

import tempfile
import unittest
import zipfile
from pathlib import Path
from xml.sax.saxutils import escape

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

    def test_a_utf16_feed_with_a_doctype_is_refused(self) -> None:
        feed = self.root / "bad.xml"
        feed.write_text('<?xml version="1.0" encoding="UTF-16"?><!DOCTYPE rss [<!ENTITY x "y">]><rss><channel/></rss>', encoding="utf-16")
        result = recipe("rss_digest.py", str(feed))
        self.assertEqual(result.returncode, 2)
        self.assertIn(b"DOCTYPE", result.stderr)

    def feed(self, *items: tuple[str, str]) -> Path:
        feed = self.root / "feed.rss"
        body = "".join(f"<item><title>{escape(t)}</title><link>{escape(l)}</link></item>" for t, l in items)
        feed.write_text(f"<rss><channel><title>F</title>{body}</channel></rss>", encoding="utf-8")
        return feed

    def items(self, feed: Path) -> list[str]:
        result = recipe("rss_digest.py", str(feed))
        self.assertEqual(result.returncode, 0, result.stderr)
        return [line for line in result.stdout.decode("utf-8").splitlines() if line.startswith("- ")]

    def test_a_link_cannot_leave_its_angle_brackets(self) -> None:
        link = "https://x.example/a b>)![p](http://evil.example/p.png)<\\"
        self.assertEqual(
            self.items(self.feed(("T", link))),
            ["- [T](<https://x.example/a%20b%3E)![p](http://evil.example/p.png)%3C%5C>) (F)"],
        )

    def test_a_link_that_is_not_http_or_https_is_dropped(self) -> None:
        self.assertEqual(
            self.items(self.feed(("A", "javascript:alert(1)"), ("B", "file:///etc/passwd"), ("C", "http://[::1"))),
            ["- A (F)", "- B (F)", "- C (F)"],
        )

    def test_subscript_superscript_math_and_citation_marks_stay_text(self) -> None:
        self.assertEqual(
            self.items(self.feed(("H~2~O, E=mc^2^, $5 and $6, @doe & co", "https://x.example/"))),
            ["- [H\\~2\\~O, E=mc\\^2\\^, \\$5 and \\$6, \\@doe \\& co](<https://x.example/>) (F)"],
        )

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

    @live
    def test_hostile_titles_and_links_stay_text_in_html(self) -> None:
        feed = self.feed(
            ("H~2~O, E=mc^2^, $5 and $6, @doe & co", "https://x.example/a b>)![p](http://evil.example/p.png)<"),
        )
        source = self.root / "digest.md"
        source.write_text("\n".join(self.items(feed)) + "\n", encoding="utf-8")
        html = weavon(str(source), "-t", "html", "--wrap=none").stdout.decode("utf-8")
        self.assertNotIn("<img", html)
        self.assertNotIn("<sub>", html)
        self.assertNotIn("<sup>", html)
        self.assertNotIn("math", html)
        self.assertIn(">H~2~O, E=mc^2^, $5 and $6, @doe &amp; co</a>", html)


if __name__ == "__main__":
    unittest.main()

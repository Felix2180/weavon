from __future__ import annotations

import os
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

from support import live, recipe, weavon, weavon_bin

import clip

TEXT = (
    "Kickoff on 2027-03-14 09:30 in room 4.\n"
    "Draft due 14 March 2027; review on March 21, 2027.\n"
    "Not a date: 2027-02-30.\n"
    "Kickoff on 2027-03-14 09:30 in room 4.\n"
    "Launch, with the café team and the whole résumé review group, on 2027-04-01 at the old harbour hall.\n"
)


def unfold(ics: bytes) -> list[str]:
    return ics.decode("utf-8").replace("\r\n ", "").split("\r\n")


class ClipTests(unittest.TestCase):
    def clip(self, clipboard: str) -> bytes:
        command = [sys.executable, "-c", f"import sys; sys.stdout.write({clipboard!r})"]
        result = recipe("clip.py", "--weavon", weavon_bin(), "--", *command)
        self.assertEqual(result.returncode, 0, result.stderr)
        return result.stdout

    @live
    def test_html_on_the_clipboard_becomes_markdown(self) -> None:
        html = '<p>Hello <b>bold</b> and <a href="https://example.org/a">a link</a>.</p><ul><li>one</li></ul>'
        self.assertEqual(self.clip(html), b"Hello **bold** and [a link](https://example.org/a).\n\n- one\n")

    @live
    def test_plain_text_on_the_clipboard_is_read_as_markdown(self) -> None:
        self.assertEqual(self.clip("Some *notes*\n\n* item\n"), b"Some *notes*\n\n- item\n")

    def test_a_failed_clipboard_command_exits_2(self) -> None:
        result = recipe("clip.py", "--", sys.executable, "-c", "import sys; sys.exit(3)")
        self.assertEqual(result.returncode, 2)
        self.assertIn(b"cannot read the clipboard", result.stderr)

    def test_the_clipboard_command_of_each_system(self) -> None:
        cases = [("darwin", "posix", ["pbpaste"]), ("linux", "posix", ["wl-paste", "--no-newline"]),
                 ("win32", "nt", ["powershell", "-NoProfile", "-Command", "Get-Clipboard -Raw"])]
        for platform, name, command in cases:
            with self.subTest(platform=platform), mock.patch.object(clip.sys, "platform", platform), mock.patch.object(clip.os, "name", name):
                self.assertEqual(clip.clipboard_command(), command)


class DatesTests(unittest.TestCase):
    def calendar(self, text: str) -> bytes:
        env_patch = mock.patch.dict(os.environ, {"SOURCE_DATE_EPOCH": "1800000000"})
        with env_patch:
            result = recipe("dates_ics.py", "-", stdin=text.encode("utf-8"))
        self.assertEqual(result.returncode, 0, result.stderr)
        return result.stdout

    def test_each_explicit_date_is_one_event(self) -> None:
        lines = unfold(self.calendar(TEXT))
        self.assertEqual(lines[:4], ["BEGIN:VCALENDAR", "VERSION:2.0", "PRODID:-//Weavon recipes//dates_ics//EN", "CALSCALE:GREGORIAN"])
        self.assertEqual(lines[-2:], ["END:VCALENDAR", ""])
        starts = [line for line in lines if line.startswith("DTSTART")]
        self.assertEqual(starts, ["DTSTART:20270314T093000", "DTSTART;VALUE=DATE:20270314", "DTSTART;VALUE=DATE:20270321", "DTSTART;VALUE=DATE:20270401"])
        ends = [line for line in lines if line.startswith("DTEND")]
        self.assertEqual(ends, ["DTEND:20270314T103000", "DTEND;VALUE=DATE:20270315", "DTEND;VALUE=DATE:20270322", "DTEND;VALUE=DATE:20270402"])
        self.assertIn("SUMMARY:Draft due 14 March 2027\\; review on March 21\\, 2027.", lines)
        self.assertEqual(set(line for line in lines if line.startswith("DTSTAMP")), {"DTSTAMP:20270115T080000Z"})

    def test_lines_are_folded_to_75_octets_with_crlf(self) -> None:
        ics = self.calendar(TEXT)
        physical = ics.split(b"\r\n")
        self.assertEqual(physical[-1], b"")
        self.assertNotIn(b"\n", b"".join(physical))
        self.assertTrue(all(len(line) <= 75 for line in physical))
        self.assertGreater(sum(line.startswith(b" ") for line in physical), 0)
        for line in physical:
            line.decode("utf-8")

    def test_the_same_text_gives_the_same_event_ids(self) -> None:
        uids = lambda ics: [line for line in unfold(ics) if line.startswith("UID:")]
        self.assertEqual(uids(self.calendar(TEXT)), uids(self.calendar(TEXT)))
        self.assertEqual(len(set(uids(self.calendar(TEXT)))), 4)

    @live
    def test_dates_from_a_word_file(self) -> None:
        with tempfile.TemporaryDirectory(prefix="weavon-dates-") as tmp:
            docx = Path(tmp) / "plan.docx"
            source = Path(tmp) / "plan.md"
            source.write_text("# Plan\n\nThe review is on **2027-05-03 14:00** in the main hall.\n", encoding="utf-8")
            weavon(str(source), "-o", str(docx))
            text = weavon(str(docx), "-t", "plain", "--wrap=none").stdout.decode("utf-8")
        lines = unfold(self.calendar(text))
        self.assertIn("DTSTART:20270503T140000", lines)
        self.assertIn("SUMMARY:The review is on 2027-05-03 14:00 in the main hall.", lines)


if __name__ == "__main__":
    unittest.main()

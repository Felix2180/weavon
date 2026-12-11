#!/usr/bin/env python3
"""Write each explicit date in a text to an iCalendar file.

    weavon plan.docx -t plain --wrap=none -o plan.txt
    python3 tools/recipes/dates_ics.py plan.txt -o plan.ics

The script finds 2027-03-14, 2027-03-14 09:30, 14 March 2027 and March 14, 2027.
Each date is one event. The summary is the line of the date. A date with a time
is an event of --minutes length, and a date with no time is an all-day event.
The event id is the SHA-1 of the date and the summary, so an import of a new
file updates the events of an earlier import.
"""

from __future__ import annotations

import argparse
import hashlib
import os
import re
import sys
from datetime import date, datetime, timedelta, timezone
from pathlib import Path

MONTHS = {name: i for i, name in enumerate(
    ["january", "february", "march", "april", "may", "june", "july", "august", "september", "october", "november", "december"], 1
)}
MONTH = "(" + "|".join(MONTHS) + ")"
TIME = r"(?:[ T](?P<hour>[01]\d|2[0-3]):(?P<minute>[0-5]\d))?"
PATTERNS = [
    re.compile(r"\b(?P<year>\d{4})-(?P<month>\d{2})-(?P<day>\d{2})" + TIME + r"\b"),
    re.compile(r"\b(?P<day>\d{1,2}) (?P<name>" + MONTH + r") (?P<year>\d{4})\b", re.IGNORECASE),
    re.compile(r"\b(?P<name>" + MONTH + r") (?P<day>\d{1,2}), (?P<year>\d{4})\b", re.IGNORECASE),
]


def events(text: str) -> list[tuple[datetime | date, str]]:
    found = []
    for line in text.splitlines():
        summary = " ".join(line.split())
        for pattern in PATTERNS:
            for match in pattern.finditer(line):
                parts = match.groupdict()
                month = MONTHS[parts["name"].lower()] if parts.get("name") else int(parts["month"])
                try:
                    day = date(int(parts["year"]), month, int(parts["day"]))
                except ValueError:
                    continue
                if parts.get("hour"):
                    found.append((datetime(day.year, day.month, day.day, int(parts["hour"]), int(parts["minute"])), summary))
                else:
                    found.append((day, summary))
    return found


def escape(text: str) -> str:
    return text.replace("\\", "\\\\").replace(";", "\;").replace(",", "\\,")


def fold(line: str) -> str:
    """Folds a content line to 75 octets, as RFC 5545 section 3.1 requires."""
    data, parts = line.encode("utf-8"), []
    while len(data) > 75:
        cut = 75 if not parts else 74
        while cut and (data[cut] & 0xC0) == 0x80:
            cut -= 1
        parts.append(data[:cut].decode("utf-8"))
        data = data[cut:]
    parts.append(data.decode("utf-8"))
    return "\r\n ".join(parts)


def calendar(found: list[tuple[datetime | date, str]], minutes: int, stamp: datetime) -> str:
    lines = ["BEGIN:VCALENDAR", "VERSION:2.0", "PRODID:-//Weavon recipes//dates_ics//EN", "CALSCALE:GREGORIAN"]
    seen = set()
    for when, summary in found:
        uid = hashlib.sha1(f"{when.isoformat()} {summary}".encode()).hexdigest()
        if uid in seen:
            continue
        seen.add(uid)
        if isinstance(when, datetime):
            span = [f"DTSTART:{when:%Y%m%dT%H%M%S}", f"DTEND:{when + timedelta(minutes=minutes):%Y%m%dT%H%M%S}"]
        else:
            span = [f"DTSTART;VALUE=DATE:{when:%Y%m%d}", f"DTEND;VALUE=DATE:{when + timedelta(days=1):%Y%m%d}"]
        lines += ["BEGIN:VEVENT", f"UID:{uid}@weavon-recipes", f"DTSTAMP:{stamp:%Y%m%dT%H%M%SZ}", *span, f"SUMMARY:{escape(summary)}", "END:VEVENT"]
    lines.append("END:VCALENDAR")
    return "".join(fold(line) + "\r\n" for line in lines)


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="Write each explicit date in a text to an iCalendar file.")
    parser.add_argument("text", type=Path, help="text file, or - for standard input")
    parser.add_argument("-o", "--output", type=Path, help="iCalendar file (default: standard output)")
    parser.add_argument("--minutes", type=int, default=60, help="length of an event with a time (default: 60)")
    args = parser.parse_args(argv)
    text = sys.stdin.read() if str(args.text) == "-" else args.text.read_text(encoding="utf-8")
    epoch = os.environ.get("SOURCE_DATE_EPOCH")
    stamp = datetime.fromtimestamp(int(epoch), timezone.utc) if epoch else datetime.now(timezone.utc)
    result = calendar(events(text), args.minutes, stamp)
    if args.output:
        args.output.write_bytes(result.encode("utf-8"))
    else:
        sys.stdout.buffer.write(result.encode("utf-8"))
    return 0


if __name__ == "__main__":
    sys.exit(main())

#!/usr/bin/env python3

from __future__ import annotations

import argparse
import json
import re
import sys
import xml.etree.ElementTree as ET
from dataclasses import dataclass
from datetime import datetime, timezone
from email.utils import parsedate_to_datetime
from itertools import groupby
from pathlib import Path
from urllib.parse import quote, urlsplit
from xml.parsers import expat

ATOM = "{http://www.w3.org/2005/Atom}"
MARKDOWN_SPECIAL = re.compile(r"([\\`*_\[\]<>#|~^$@&])")
URL_SAFE = "!#$&'()*+,/:;=?@[]~%-._"


@dataclass(frozen=True)
class Item:
    title: str
    link: str
    ident: str
    published: datetime | None
    source: str


class FeedError(Exception):
    pass


def parse_date(text: str | None) -> datetime | None:
    if not text:
        return None
    text = text.strip()
    try:
        value = datetime.fromisoformat(text.replace("Z", "+00:00"))
    except ValueError:
        try:
            value = parsedate_to_datetime(text)
        except (TypeError, ValueError):
            return None
    return (value if value.tzinfo else value.replace(tzinfo=timezone.utc)).astimezone(timezone.utc)


def text_of(element: ET.Element | None) -> str:
    return " ".join("".join(element.itertext()).split()) if element is not None else ""


def refuse_declarations(path: Path, data: bytes) -> None:
    def refuse(*_: object) -> None:
        raise FeedError(f"{path}: a feed with a DOCTYPE or an ENTITY is not read")

    parser = expat.ParserCreate()
    parser.StartDoctypeDeclHandler = refuse
    parser.EntityDeclHandler = refuse
    try:
        parser.Parse(data, True)
    except expat.ExpatError as error:
        raise FeedError(f"{path}: {error}") from error


def read_feed(path: Path) -> list[Item]:
    data = path.read_bytes()
    refuse_declarations(path, data)
    root = ET.fromstring(data)
    if root.tag == f"{ATOM}feed":
        source = text_of(root.find(f"{ATOM}title")) or path.stem
        items = []
        for entry in root.iter(f"{ATOM}entry"):
            links = entry.findall(f"{ATOM}link")
            link = next((l.get("href", "") for l in links if l.get("rel", "alternate") == "alternate"), "")
            published = entry.find(f"{ATOM}published")
            updated = entry.find(f"{ATOM}updated")
            items.append(Item(
                text_of(entry.find(f"{ATOM}title")),
                link,
                text_of(entry.find(f"{ATOM}id")),
                parse_date(text_of(published if published is not None else updated)),
                source,
            ))
        return items
    channel = root.find("channel")
    if root.tag != "rss" or channel is None:
        raise FeedError(f"{path}: not an RSS 2.0 or Atom feed")
    source = text_of(channel.find("title")) or path.stem
    return [
        Item(
            text_of(item.find("title")),
            text_of(item.find("link")),
            text_of(item.find("guid")),
            parse_date(text_of(item.find("pubDate"))),
            source,
        )
        for item in channel.iter("item")
    ]


def unique(items: list[Item]) -> list[Item]:
    seen: set[str] = set()
    kept = []
    for item in items:
        keys = {key for key in (item.ident, item.link) if key}
        if keys & seen:
            continue
        seen |= keys
        kept.append(item)
    return kept


def escape(text: str) -> str:
    return MARKDOWN_SPECIAL.sub(r"\\\1", text)


def web_link(link: str) -> str | None:
    try:
        scheme = urlsplit(link).scheme.lower()
    except ValueError:
        return None
    return quote(link, safe=URL_SAFE) if scheme in ("http", "https") else None


def digest(items: list[Item], title: str) -> str:
    def day(item: Item) -> str:
        return item.published.strftime("%Y-%m-%d") if item.published else "Undated"

    ordered = sorted(
        unique(items),
        key=lambda item: (item.published is None, -(item.published.timestamp() if item.published else 0), item.title),
    )
    lines = ["---", f"title: {json.dumps(title)}", "---", ""]
    for date, group in groupby(ordered, key=day):
        lines += [f"# {date}", ""]
        for item in group:
            name = escape(item.title or item.link or "Untitled")
            link = web_link(item.link)
            entry = f"[{name}](<{link}>)" if link else name
            lines.append(f"- {entry} ({escape(item.source)})")
        lines.append("")
    return "\n".join(lines)


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="Join saved RSS and Atom files into one Markdown digest.")
    parser.add_argument("feeds", nargs="+", type=Path)
    parser.add_argument("--title", default="Digest")
    parser.add_argument("-o", "--output", type=Path, help="Markdown file (default: standard output)")
    args = parser.parse_args(argv)
    try:
        items = [item for path in args.feeds for item in read_feed(path)]
    except (OSError, FeedError) as error:
        print(f"rss_digest: {error}", file=sys.stderr)
        return 2
    text = digest(items, args.title)
    if args.output:
        args.output.write_text(text, encoding="utf-8")
    else:
        sys.stdout.write(text)
    return 0


if __name__ == "__main__":
    sys.exit(main())

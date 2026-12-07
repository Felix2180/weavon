#!/usr/bin/env python3
"""Submit all URLs in site/sitemap.xml to IndexNow for weavon.org.

Usage:
    python3 tools/site/indexnow_ping.py             submit URLs to api.indexnow.org
    python3 tools/site/indexnow_ping.py --dry-run   print JSON payload and exit 0
"""

from __future__ import annotations

import argparse
import json
import sys
import urllib.error
import urllib.request
import xml.etree.ElementTree as ET
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
SITE = ROOT / "site"
HOST = "weavon.org"
KEY = "a8d3f6c2e9417b50d4f8c1e3a6b9072d"
KEY_LOCATION = f"https://{HOST}/{KEY}.txt"
ENDPOINT = "https://api.indexnow.org/indexnow"
NS = {"sm": "http://www.sitemaps.org/schemas/sitemap/0.9"}


def sitemap_urls(sitemap_path: Path) -> list[str]:
    root = ET.parse(sitemap_path).getroot()
    urls = [loc.text.strip() for loc in root.findall("sm:url/sm:loc", NS) if loc.text and loc.text.strip()]
    if not urls:
        raise SystemExit(f"no <loc> URLs found in {sitemap_path}")
    return urls


def build_payload(urls: list[str]) -> dict:
    return {
        "host": HOST,
        "key": KEY,
        "keyLocation": KEY_LOCATION,
        "urlList": urls,
    }


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--sitemap", type=Path, default=SITE / "sitemap.xml", help="path to sitemap.xml")
    parser.add_argument("--endpoint", default=ENDPOINT, help="IndexNow batch API endpoint")
    parser.add_argument("--timeout", type=float, default=15.0, help="HTTP timeout in seconds")
    parser.add_argument("--dry-run", action="store_true", help="print payload without sending HTTP request")
    args = parser.parse_args()

    key_file = SITE / f"{KEY}.txt"
    if not key_file.is_file() or key_file.read_text(encoding="utf-8").strip() != KEY:
        print(f"error: {key_file} is missing or does not match key {KEY}", file=sys.stderr)
        return 1

    urls = sitemap_urls(args.sitemap)
    payload = build_payload(urls)
    body = json.dumps(payload, indent=2).encode("utf-8")

    if args.dry_run:
        print(body.decode("utf-8"))
        return 0

    req = urllib.request.Request(
        args.endpoint,
        data=body,
        method="POST",
        headers={
            "Content-Type": "application/json; charset=utf-8",
            "User-Agent": "weavon-indexnow/0.3.0 (+https://weavon.org)",
        },
    )
    try:
        with urllib.request.urlopen(req, timeout=args.timeout) as resp:
            status = resp.status
            print(f"IndexNow accepted {len(urls)} URLs for {HOST} (HTTP {status}).")
            return 0 if status in (200, 202) else 1
    except urllib.error.HTTPError as err:
        detail = err.read().decode("utf-8", errors="replace").strip()
        print(f"IndexNow rejected submission: HTTP {err.code} {detail}", file=sys.stderr)
        return 1
    except urllib.error.URLError as err:
        print(f"IndexNow request failed: {err.reason}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    sys.exit(main())

#!/usr/bin/env python3
"""Verify that deployed files on https://weavon.org match the built site/ files.

Downloads `llms.txt`, `index.html`, and `data/latest.json` from the live site
and compares their exact bytes against the local `site/` directory, retrying
briefly to allow GitHub Pages CDN propagation.

Usage:
    python3 -B tools/site/verify_live_site.py
    python3 -B tools/site/verify_live_site.py --base-url https://weavon.org --site-dir site --attempts 6 --delay 10
"""

from __future__ import annotations

import argparse
import sys
import time
import urllib.error
import urllib.request
from pathlib import Path

REQUIRED_FILES: tuple[str, ...] = (
    "llms.txt",
    "index.html",
    "data/latest.json",
)


def _fetch_bytes(url: str, timeout: float = 20.0) -> bytes:
    req = urllib.request.Request(
        url,
        headers={
            "User-Agent": "weavon-pages-verify/1.0",
            "Cache-Control": "no-cache",
            "Pragma": "no-cache",
        },
    )
    with urllib.request.urlopen(req, timeout=timeout) as resp:
        return resp.read()


def verify_once(base_url: str, site_dir: Path, files: tuple[str, ...] = REQUIRED_FILES) -> list[str]:
    """Downloads each file and returns a list of mismatch descriptions (empty on success)."""
    base = base_url.rstrip("/")
    mismatches: list[str] = []
    for rel in files:
        local_path = site_dir / rel
        if not local_path.is_file():
            mismatches.append(f"{rel}: missing local built file {local_path}")
            continue
        expected = local_path.read_bytes()
        url = f"{base}/{rel}"
        try:
            actual = _fetch_bytes(url)
        except (urllib.error.URLError, TimeoutError, OSError) as exc:
            mismatches.append(f"{rel}: failed to download {url}: {exc}")
            continue
        if actual != expected:
            mismatches.append(
                f"{rel}: live {url} ({len(actual)} bytes) differs from built {local_path} ({len(expected)} bytes)"
            )
    return mismatches


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--base-url", default="https://weavon.org", help="deployed site origin")
    parser.add_argument("--site-dir", type=Path, default=Path("site"), help="local built site directory")
    parser.add_argument("--attempts", type=int, default=6, help="number of retry attempts")
    parser.add_argument("--delay", type=float, default=10.0, help="seconds between retries")
    args = parser.parse_args(argv)

    attempts = max(1, args.attempts)
    mismatches: list[str] = []
    for attempt in range(1, attempts + 1):
        mismatches = verify_once(args.base_url, args.site_dir)
        if not mismatches:
            print(f"live-site-verify: ok ({len(REQUIRED_FILES)} files match {args.base_url})")
            return 0
        if attempt < attempts:
            print(
                f"live-site-verify: attempt {attempt}/{attempts} found {len(mismatches)} mismatch(es), retrying in {args.delay:g}s...",
                file=sys.stderr,
            )
            time.sleep(args.delay)

    for line in mismatches:
        print(f"live-site-verify: {line}", file=sys.stderr)
    return 1


if __name__ == "__main__":
    sys.exit(main())

#!/usr/bin/env python3
"""Verify that every deployed file on https://weavon.org matches the built site/ files.

Walks `site_dir`, hashes each local file with SHA-256, downloads each file from
`base_url` with bounded concurrency, and fails if any path differs or cannot be
fetched. Retries briefly to allow GitHub Pages CDN propagation.

Usage:
    python3 -B tools/site/verify_live_site.py
    python3 -B tools/site/verify_live_site.py --base-url https://weavon.org --site-dir site --concurrency 8 --attempts 6 --delay 10
"""

from __future__ import annotations

import argparse
import concurrent.futures
import hashlib
import sys
import time
import urllib.error
import urllib.parse
import urllib.request
from pathlib import Path

DEFAULT_CONCURRENCY = 8


def list_site_files(site_dir: Path) -> list[str]:
    """Returns sorted relative POSIX paths for every regular file in `site_dir`."""
    if not site_dir.is_dir():
        raise ValueError(f"site directory does not exist: {site_dir}")
    rels: list[str] = []
    for path in sorted(site_dir.rglob("*")):
        if not path.is_file():
            continue
        name = path.name
        if name == ".DS_Store" or name.startswith("._"):
            continue
        rels.append(path.relative_to(site_dir).as_posix())
    if not rels:
        raise ValueError(f"site directory contains no files: {site_dir}")
    return rels


def _sha256_bytes(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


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


def _verify_one(base: str, site_dir: Path, rel: str, timeout: float = 20.0) -> str | None:
    local_path = site_dir / rel
    if not local_path.is_file():
        return f"{rel}: missing local built file {local_path}"
    expected = local_path.read_bytes()
    expected_sha = _sha256_bytes(expected)
    encoded = urllib.parse.quote(rel, safe="/")
    url = f"{base}/{encoded}"
    try:
        actual = _fetch_bytes(url, timeout=timeout)
    except (urllib.error.URLError, TimeoutError, OSError) as exc:
        return f"{rel}: failed to download {url}: {exc}"
    actual_sha = _sha256_bytes(actual)
    if actual_sha != expected_sha:
        return (
            f"{rel}: sha256 mismatch (live {actual_sha[:12]} [{len(actual)} B] "
            f"!= built {expected_sha[:12]} [{len(expected)} B])"
        )
    return None


def verify_once(
    base_url: str,
    site_dir: Path,
    files: list[str] | tuple[str, ...] | None = None,
    concurrency: int = DEFAULT_CONCURRENCY,
    timeout: float = 20.0,
) -> tuple[int, list[str]]:
    """Checks each file with bounded parallel requests and returns (checked_count, mismatches)."""
    targets = list(files) if files is not None else list_site_files(site_dir)
    base = base_url.rstrip("/")
    workers = max(1, min(int(concurrency), len(targets)))
    mismatches: list[str] = []
    with concurrent.futures.ThreadPoolExecutor(max_workers=workers) as pool:
        future_map = {
            pool.submit(_verify_one, base, site_dir, rel, timeout): rel
            for rel in targets
        }
        results: dict[str, str | None] = {}
        for future in concurrent.futures.as_completed(future_map):
            rel = future_map[future]
            results[rel] = future.result()
    for rel in targets:
        err = results[rel]
        if err is not None:
            mismatches.append(err)
    return len(targets), mismatches


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--base-url", default="https://weavon.org", help="deployed site origin")
    parser.add_argument("--site-dir", type=Path, default=Path("site"), help="local built site directory")
    parser.add_argument("--concurrency", type=int, default=DEFAULT_CONCURRENCY, help="max parallel HTTP requests")
    parser.add_argument("--attempts", type=int, default=6, help="number of retry attempts")
    parser.add_argument("--delay", type=float, default=10.0, help="seconds between retries")
    parser.add_argument("--timeout", type=float, default=20.0, help="per-request HTTP timeout in seconds")
    args = parser.parse_args(argv)

    attempts = max(1, args.attempts)
    mismatches: list[str] = []
    checked = 0
    for attempt in range(1, attempts + 1):
        checked, mismatches = verify_once(
            args.base_url,
            args.site_dir,
            concurrency=args.concurrency,
            timeout=args.timeout,
        )
        if not mismatches:
            print(f"live-site-verify: ok ({checked} files match {args.base_url})")
            return 0
        if attempt < attempts:
            print(
                f"live-site-verify: attempt {attempt}/{attempts} found {len(mismatches)} mismatch(es) across {checked} files, retrying in {args.delay:g}s...",
                file=sys.stderr,
            )
            time.sleep(args.delay)

    for line in mismatches:
        print(f"live-site-verify: {line}", file=sys.stderr)
    return 1


if __name__ == "__main__":
    sys.exit(main())

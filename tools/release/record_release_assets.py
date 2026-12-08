#!/usr/bin/env python3
"""Record Weavon GitHub Release binary sizes and SHA-256 digests from release archives.

Reads every release archive (`weavon-v<VERSION>-<target>.tar.gz` or `.zip`) in a
directory, computes the archive byte size and SHA-256 checksum, inspects the
uncompressed `weavon` / `weavon.exe` binary inside each archive, and writes
`benchmarks/results/<VERSION>-release-assets.json`.

Usage:
    python3 -B tools/release/record_release_assets.py --dir dist-assets --version 0.3.0
    python3 -B tools/release/record_release_assets.py --dir dist-assets --version 0.3.0 --out benchmarks/results/0.3.0-release-assets.json
    python3 -B tools/release/record_release_assets.py --check benchmarks/results/0.3.0-release-assets.json
"""

from __future__ import annotations

import argparse
import hashlib
import json
import re
import sys
import tarfile
import zipfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]

TARGET_META: list[tuple[str, str, str, str]] = [
    ("aarch64-apple-darwin", "macOS ARM64", "weavon", ".tar.gz"),
    ("x86_64-apple-darwin", "macOS x86_64", "weavon", ".tar.gz"),
    ("aarch64-unknown-linux-gnu", "Linux ARM64 (glibc)", "weavon", ".tar.gz"),
    ("aarch64-unknown-linux-musl", "Linux ARM64 (static musl)", "weavon", ".tar.gz"),
    ("x86_64-unknown-linux-gnu", "Linux x86_64 (glibc)", "weavon", ".tar.gz"),
    ("x86_64-unknown-linux-musl", "Linux x86_64 (static musl)", "weavon", ".tar.gz"),
    ("x86_64-pc-windows-msvc", "Windows x86_64", "weavon.exe", ".zip"),
]

HEADLINE_TARGET = "aarch64-apple-darwin"
SHA256_RE = re.compile(r"^[0-9a-f]{64}$")


def _sha256_file(path: Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as fh:
        for chunk in iter(lambda: fh.read(65536), b""):
            h.update(chunk)
    return h.hexdigest()


def _binary_bytes_in_archive(archive_path: Path, binary_name: str) -> int:
    if archive_path.name.endswith(".tar.gz"):
        with tarfile.open(archive_path, "r:gz") as tf:
            for member in tf.getmembers():
                if member.isfile() and Path(member.name).name == binary_name:
                    return int(member.size)
    elif archive_path.name.endswith(".zip"):
        with zipfile.ZipFile(archive_path, "r") as zf:
            for info in zf.infolist():
                if not info.is_dir() and Path(info.filename).name == binary_name:
                    return int(info.file_size)
    else:
        raise ValueError(f"unsupported archive extension: {archive_path.name}")
    raise ValueError(f"{archive_path}: binary {binary_name!r} not found inside archive")


def record_from_dir(assets_dir: Path, version: str, headline_target: str = HEADLINE_TARGET) -> dict:
    assets: list[dict] = []
    for target, platform, binary_name, ext in TARGET_META:
        archive_name = f"weavon-v{version}-{target}{ext}"
        archive_path = assets_dir / archive_name
        if not archive_path.is_file():
            raise FileNotFoundError(f"missing release archive: {archive_path}")
        assets.append(
            {
                "platform": platform,
                "target": target,
                "binary": binary_name,
                "binaryBytes": _binary_bytes_in_archive(archive_path, binary_name),
                "archive": archive_name,
                "archiveExt": ext,
                "archiveBytes": archive_path.stat().st_size,
                "archiveSha256": _sha256_file(archive_path),
            }
        )
    return {
        "schema": 1,
        "measured_by": "tools/release/record_release_assets.py",
        "version": version,
        "headlineTarget": headline_target,
        "assets": assets,
    }


def validate_record(path: Path) -> dict:
    doc = json.loads(path.read_text(encoding="utf-8"))
    if doc.get("measured_by") != "tools/release/record_release_assets.py":
        raise ValueError(f"{path}: unexpected measured_by {doc.get('measured_by')!r}")
    assets = doc.get("assets")
    if not isinstance(assets, list) or len(assets) != len(TARGET_META):
        raise ValueError(f"{path}: expected {len(TARGET_META)} release assets")
    targets = {a["target"] for a in assets}
    expected_targets = {t for t, _, _, _ in TARGET_META}
    if targets != expected_targets:
        raise ValueError(f"{path}: target set mismatch {sorted(targets)} != {sorted(expected_targets)}")
    for entry in assets:
        if int(entry["binaryBytes"]) <= 0 or int(entry["archiveBytes"]) <= 0:
            raise ValueError(f"{path}: non-positive size for {entry['archive']}")
        if not SHA256_RE.fullmatch(str(entry.get("archiveSha256", ""))):
            raise ValueError(f"{path}: invalid SHA-256 for {entry['archive']}")
    return doc


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--dir", type=Path, help="directory containing weavon-v<VERSION>-<target> archives")
    parser.add_argument("--version", help="release version without leading v (for example 0.3.0)")
    parser.add_argument("--out", type=Path, help="output JSON path (default: benchmarks/results/<VERSION>-release-assets.json)")
    parser.add_argument("--check", type=Path, help="validate an existing release-assets JSON file")
    args = parser.parse_args(argv)

    if args.check:
        validate_record(args.check)
        return 0
    if not args.dir or not args.version:
        parser.error("provide --dir and --version, or --check PATH")

    doc = record_from_dir(args.dir, args.version)
    out_path = args.out or (ROOT / "benchmarks/results" / f"{args.version}-release-assets.json")
    out_path.parent.mkdir(parents=True, exist_ok=True)
    out_path.write_text(json.dumps(doc, indent=2) + "\n", encoding="utf-8")
    return 0


if __name__ == "__main__":
    sys.exit(main())

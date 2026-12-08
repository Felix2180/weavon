#!/usr/bin/env python3
"""Verify that every publishable crate holding third-party material packages a self-contained NOTICE.md."""

from __future__ import annotations

import argparse
import re
import subprocess
import sys
import tomllib
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]

SKIP_DIR_PARTS = {"target", "fuzz", "tests", "tools"}
SOURCE_SUFFIXES = {".rs", ".c", ".h", ".lua", ".txt", ".tsv"}

# Case-insensitive markers for ported or derived upstream code and data in packaged sources.
PORT_MARKER_RE = re.compile(
    r"(?:^|\n)[ \t]*//!?[ \t]*(?:ported|derived|adapted|copied)\s+from\b|"
    r"\b(?:ported|adapted)\s+from\b|"
    r"\ba\s+port\s+of\b|"
    r"\bdata\s+from\s+(?:`|github\b)|"
    r"third_party/licences/|"
    r"see\s+`notice\.md`|"
    r"text\.pandoc\.builder|"
    r"ghc\.internal\.float|"
    r"skylighting-core\s+0\.15|"
    r"doclayout`?\s+0\.6|"
    r"commonmark-extensions`?\s+0\.2\.7\.3|"
    r"commonmark/extensions/",
    re.IGNORECASE,
)

OUTSIDE_LINK_RE = re.compile(r"\]\(\.\./(?:\.\./third_party/|weavon-)")

# Distinctive body phrases required for each licence family in use.
LICENCE_BODY_MARKERS: dict[str, str] = {
    "BSD": "redistribution and use in source and binary forms",
    "MIT": "permission is hereby granted, free of charge",
    "Apache-2.0": "terms and conditions for use, reproduction, and distribution",
    "Unicode": "permission is hereby granted, free of charge, to any person obtaining a copy of data files",
    "W3C": "you are granted a license to use, reproduce and create derivative works",
    "WTFPL": "you just do what the fuck you want to",
    "OFL-1.1": "sil open font license",
}

LICENCE_NAME_PATTERNS: list[tuple[str, re.Pattern[str]]] = [
    ("BSD", re.compile(r"\bBSD(?:-[23]-Clause)?\b", re.IGNORECASE)),
    ("Apache-2.0", re.compile(r"\bApache-2\.0\b|Apache License,?\s+Version 2\.0", re.IGNORECASE)),
    ("Unicode", re.compile(r"\bUnicode(?:-3\.0|\s+License\s+v3)\b", re.IGNORECASE)),
    ("W3C", re.compile(r"\bW3C\b", re.IGNORECASE)),
    ("WTFPL", re.compile(r"\bWTFPL\b", re.IGNORECASE)),
    ("OFL-1.1", re.compile(r"\bOFL-1\.1\b|SIL Open Font License", re.IGNORECASE)),
    ("MIT", re.compile(r"\bMIT\b")),
]

FENCED_BLOCK_RE = re.compile(r"```.*?```", re.DOTALL)
WEAVON_DUAL_LICENCE_RE = re.compile(r"MIT\s+OR\s+Apache-2\.0", re.IGNORECASE)


def licence_families_from_text(text: str) -> set[str]:
    """Extract required third-party licence families named in a text, ignoring Weavon's own dual licence."""
    cleaned = WEAVON_DUAL_LICENCE_RE.sub("", text)
    families: set[str] = set()
    for family, pattern in LICENCE_NAME_PATTERNS:
        if pattern.search(cleaned):
            families.add(family)
    return families


def is_publishable(crate_dir: Path) -> bool:
    manifest = crate_dir / "Cargo.toml"
    if not manifest.is_file():
        return False
    data = tomllib.loads(manifest.read_text(encoding="utf-8"))
    publish = data.get("package", {}).get("publish", True)
    return publish is not False and publish != []


DEP_PACKAGE_RE = re.compile(r"`([A-Za-z0-9_-]+)`(?:\s+(\d+\.\d+\.\d+(?:[+-][0-9A-Za-z.-]+)?))?")


def load_cargo_lock_packages(root: Path) -> dict[str, set[str]] | None:
    """Return {package_name: {versions}} from Cargo.lock, or None when Cargo.lock is absent."""
    lock_path = root / "Cargo.lock"
    if not lock_path.is_file():
        return None
    data = tomllib.loads(lock_path.read_text(encoding="utf-8"))
    packages: dict[str, set[str]] = {}
    for entry in data.get("package", []):
        name = entry.get("name")
        version = entry.get("version")
        if isinstance(name, str) and isinstance(version, str):
            packages.setdefault(name, set()).add(version)
    return packages


def crates_from_root_notices(root: Path) -> tuple[dict[str, set[str]], list[str]]:
    """Return {crate_name: required_licence_families} from THIRD_PARTY_NOTICES.md and errors."""
    notices_path = root / "THIRD_PARTY_NOTICES.md"
    if not notices_path.is_file():
        return {}, ["THIRD_PARTY_NOTICES.md:1: file is missing"]

    covered: dict[str, set[str]] = {}
    referenced_licences: set[str] = set()
    errors: list[str] = []
    lock_packages = load_cargo_lock_packages(root)

    for lineno, line in enumerate(notices_path.read_text(encoding="utf-8").splitlines(), 1):
        if not line.startswith("|"):
            continue
        cols = [c.strip() for c in line.strip("|").split("|")]
        if len(cols) < 5 or cols[0] == "Material" or set(cols[0]) <= {"-", " "}:
            continue
        material, source, licence_name, where, licence_col = cols[:5]

        lic_files = set(re.findall(r"third_party/licences/([A-Za-z0-9._-]+\.txt)", licence_col))
        referenced_licences.update(lic_files)
        for lic_file in sorted(lic_files):
            if not (root / "third_party/licences" / lic_file).is_file():
                errors.append(
                    f"THIRD_PARTY_NOTICES.md:{lineno}: missing licence file third_party/licences/{lic_file}"
                )

        # Verify explicit Cargo dependency rows match Cargo.lock.
        if re.search(r"\(dependenc(?:y|ies)", material, re.IGNORECASE):
            if lock_packages is not None:
                dep_matches = DEP_PACKAGE_RE.findall(source)
                if not dep_matches:
                    errors.append(
                        f"THIRD_PARTY_NOTICES.md:{lineno}: dependency row does not name a Cargo package"
                    )
                for pkg_name, pkg_ver in dep_matches:
                    versions = lock_packages.get(pkg_name)
                    if not versions:
                        errors.append(
                            f"THIRD_PARTY_NOTICES.md:{lineno}: dependency `{pkg_name}` is not in Cargo.lock"
                        )
                    elif pkg_ver and pkg_ver not in versions:
                        found = ", ".join(sorted(versions))
                        errors.append(
                            f"THIRD_PARTY_NOTICES.md:{lineno}: dependency `{pkg_name}` {pkg_ver} "
                            f"does not match Cargo.lock ({found})"
                        )
            continue

        if not lic_files:
            continue

        # Verify explicit paths in the Where column exist.
        for token in re.findall(r"`([^`]+)`", where):
            if "/" in token and not token.startswith("http"):
                target = root / token
                if not target.exists():
                    errors.append(f"THIRD_PARTY_NOTICES.md:{lineno}: path does not exist: {token}")

        families = licence_families_from_text(licence_name)

        crate_matches = list(re.finditer(r"crates/([a-z0-9_-]+)(?:/[^\s`,)]*)?", where))
        for match in crate_matches:
            crate_name = match.group(1)
            suffix = where[match.end() : match.end() + 64]
            if "(re-export)" in suffix or "URLs and digests only" in suffix:
                continue
            crate_dir = root / "crates" / crate_name
            if not crate_dir.is_dir():
                errors.append(f"THIRD_PARTY_NOTICES.md:{lineno}: unknown crate {crate_name}")
                continue
            if is_publishable(crate_dir):
                covered.setdefault(crate_name, set()).update(families)

    # Every licence file in third_party/licences/ must be referenced in THIRD_PARTY_NOTICES.md.
    licences_dir = root / "third_party/licences"
    if licences_dir.is_dir():
        for lic_path in sorted(licences_dir.iterdir()):
            if not lic_path.is_file() or lic_path.name.startswith("._"):
                continue
            if lic_path.name not in referenced_licences:
                errors.append(
                    f"third_party/licences/{lic_path.name}:1: licence file is not referenced in THIRD_PARTY_NOTICES.md"
                )

    return covered, errors


def crates_from_source_markers(root: Path) -> dict[str, tuple[str, int]]:
    """Find publishable crates whose packaged source files declare ported or derived material.

    Returns {crate_name: (repo_relative_path, lineno)} for the first marker in each crate.
    """
    found: dict[str, tuple[str, int]] = {}
    crates_dir = root / "crates"
    if not crates_dir.is_dir():
        return found

    for crate_dir in sorted(crates_dir.iterdir()):
        if not crate_dir.is_dir() or not is_publishable(crate_dir):
            continue
        for path in sorted(crate_dir.rglob("*")):
            if not path.is_file() or path.name.startswith("._") or path.name == "NOTICE.md":
                continue
            rel = path.relative_to(crate_dir)
            if any(part in SKIP_DIR_PARTS for part in rel.parts):
                continue
            if path.suffix not in SOURCE_SUFFIXES:
                continue
            for lineno, line in enumerate(
                path.read_text(encoding="utf-8", errors="ignore").splitlines(), 1
            ):
                if PORT_MARKER_RE.search(line):
                    found[crate_dir.name] = (path.relative_to(root).as_posix(), lineno)
                    break
            if crate_dir.name in found:
                break
    return found


def cargo_package_list(root: Path, crate_name: str) -> list[str]:
    proc = subprocess.run(
        ["cargo", "package", "--list", "-p", crate_name, "--allow-dirty"],
        cwd=root,
        capture_output=True,
        text=True,
    )
    if proc.returncode != 0:
        raise RuntimeError(
            f"cargo package --list -p {crate_name} failed ({proc.returncode}): {proc.stderr.strip()}"
        )
    return [line.strip() for line in proc.stdout.splitlines() if line.strip()]


def check_notice_contents(
    crate_name: str,
    notice_path: Path,
    required_licences: set[str] | None = None,
) -> list[str]:
    errors: list[str] = []
    if not notice_path.is_file():
        return [f"{crate_name}: missing {notice_path.name}"]
    text = notice_path.read_text(encoding="utf-8")
    if OUTSIDE_LINK_RE.search(text):
        errors.append(
            f"{crate_name}: NOTICE.md links outside the crate package; embed the licence text directly"
        )

    prose = FENCED_BLOCK_RE.sub("", text)
    expected_families = set(required_licences or set()) | licence_families_from_text(prose)
    normalized = re.sub(r"\s+", " ", text).lower()

    if expected_families:
        for family in sorted(expected_families):
            marker = LICENCE_BODY_MARKERS.get(family)
            if marker and marker not in normalized:
                errors.append(
                    f"{crate_name}: NOTICE.md names {family} but omits the {family} licence body"
                )
    else:
        if not any(marker in normalized for marker in LICENCE_BODY_MARKERS.values()):
            errors.append(f"{crate_name}: NOTICE.md lacks full upstream licence text")

    return errors


def check_notices(root: Path, run_cargo: bool = True) -> tuple[list[str], list[str]]:
    """Check all covered crates. Returns (checked_crates, errors)."""
    covered, errors = crates_from_root_notices(root)
    source_crates = crates_from_source_markers(root)
    for crate_name, (rel_path, lineno) in sorted(source_crates.items()):
        if crate_name not in covered:
            errors.append(
                f"{rel_path}:{lineno}: crate `{crate_name}` carries third-party material "
                "not listed in THIRD_PARTY_NOTICES.md"
            )
    all_crates = sorted(set(covered) | set(source_crates))

    for crate_name in all_crates:
        crate_dir = root / "crates" / crate_name
        notice_path = crate_dir / "NOTICE.md"
        crate_errors = check_notice_contents(
            crate_name,
            notice_path,
            required_licences=covered.get(crate_name, set()),
        )
        errors.extend(crate_errors)
        if crate_errors:
            continue

        if run_cargo:
            try:
                packaged = cargo_package_list(root, crate_name)
            except RuntimeError as err:
                errors.append(str(err))
                continue
            if "NOTICE.md" not in packaged:
                errors.append(f"{crate_name}: cargo package --list does not include NOTICE.md")

    return all_crates, errors


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--root", type=Path, default=ROOT, help="Workspace root directory")
    parser.add_argument(
        "--no-cargo",
        action="store_true",
        help="Skip invoking cargo package --list (for synthetic unit tests)",
    )
    args = parser.parse_args(argv)

    checked, errors = check_notices(args.root.resolve(), run_cargo=not args.no_cargo)
    if errors:
        for err in errors:
            print(f"notice-check: {err}", file=sys.stderr)
        return 1
    print(f"notice-check: ok ({len(checked)} crates verified)")
    return 0


if __name__ == "__main__":
    sys.exit(main())

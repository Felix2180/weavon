"""The check of the release folder before the release job uploads it.

The folder must hold exactly the archives and packages that the build jobs of
release.yml make for the tag. Each one must have its own NAME.sha256 file and
one row in SHA256SUMS.txt, and both digests must be the SHA-256 of the file.
"""

from __future__ import annotations

import hashlib
import re
from pathlib import Path

import workflow_yaml

SUMS = "SHA256SUMS.txt"
SIDECAR = ".sha256"
# `sha256sum` and `shasum -a 256` write "DIGEST  NAME". In binary mode, the
# default of sha256sum in Git for Windows, they write "DIGEST *NAME".
ROW = re.compile(r"([0-9a-fA-F]{64}) [ *](\S+)")


def release_targets(workflow: Path) -> list[str]:
    """The target of each entry of the build matrix of release.yml."""
    data = workflow_yaml.loads(workflow.read_text(encoding="utf-8"))
    return [entry["target"] for entry in data["jobs"]["build"]["strategy"]["matrix"]["include"]]


def expected_assets(tag: str, targets: list[str]) -> set[str]:
    """The archive and package names that the build jobs of release.yml make for `tag`."""
    names: set[str] = set()
    for target in targets:
        extension = "zip" if "-windows-" in target else "tar.gz"
        names.add(f"weavon-{tag}-{target}.{extension}")
        if not target.endswith("-unknown-linux-musl"):
            names.add(f"weavon-c-{tag}-{target}.{extension}")
        if target.endswith("-unknown-linux-gnu"):
            names |= {f"weavon-{tag}-{target}.deb", f"weavon-{tag}-{target}.rpm"}
    return names


def read_rows(path: Path) -> tuple[dict[str, str], list[str]]:
    """The lower-case digest of each name in a checksum file, and the problems of its rows."""
    rows: dict[str, str] = {}
    problems: list[str] = []
    for number, line in enumerate(path.read_text(encoding="utf-8").splitlines(), 1):
        match = ROW.fullmatch(line)
        if not match:
            problems.append(f"line {number} of {path.name} is not a 'DIGEST  NAME' row ({line!r})")
            continue
        digest, name = match[1].lower(), match[2]
        if name in rows:
            problems.append(f"{path.name} names {name} more than once")
        rows[name] = digest
    return rows, problems


def digest_of(path: Path) -> str:
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def check_release_folder(folder: Path, expected: set[str]) -> tuple[int, list[str]]:
    """The number of assets that match both checksum files, and each problem of `folder`."""
    entries = {path.name: path for path in folder.iterdir()}
    problems = [f"{name} is not a regular file" for name, path in sorted(entries.items()) if not path.is_file()]
    files = {name for name, path in entries.items() if path.is_file()}
    if SUMS not in files:
        return 0, [*problems, f"{SUMS} is missing"]
    combined, row_problems = read_rows(entries[SUMS])
    problems += row_problems
    assets = {name for name in files if name != SUMS and not name.endswith(SIDECAR)}
    sidecars = {name.removesuffix(SIDECAR) for name in files if name.endswith(SIDECAR)}
    problems += [f"{name} is missing" for name in sorted(expected - assets)]
    problems += [f"{name} is not a release asset of this tag" for name in sorted(assets - expected)]
    problems += [f"{SUMS} names {name}, which is not in the folder" for name in sorted(set(combined) - assets)]
    problems += [f"{name}{SIDECAR} names no file of the folder" for name in sorted(sidecars - assets)]
    matched = 0
    for name in sorted(assets):
        actual = digest_of(entries[name])
        found = len(problems)
        if name not in combined:
            problems.append(f"{SUMS} has no row for {name}")
        elif combined[name] != actual:
            problems.append(f"{SUMS} gives {combined[name]} for {name}, but the file has {actual}")
        if name not in sidecars:
            problems.append(f"{name}{SIDECAR} is missing")
        else:
            rows, row_problems = read_rows(entries[name + SIDECAR])
            problems += row_problems
            if set(rows) != {name}:
                problems.append(f"{name}{SIDECAR} must name only {name}, but it names {sorted(rows)}")
            elif rows[name] != actual:
                problems.append(f"{name}{SIDECAR} gives {rows[name]}, but the file has {actual}")
        matched += len(problems) == found
    return matched, problems

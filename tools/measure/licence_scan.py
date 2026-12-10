#!/usr/bin/env python3
"""Licence scan against a hashed index of copyleft reference text.

The build sandbox cannot read the Pandoc source folders (clean-room rule).
So the owner side builds a one-way index once, outside the sandbox:

    licence_scan.py build-index            (reads the copyleft folders)

and the build scans its own work against that index:

    licence_scan.py scan [--base REV]      each commit of REV..HEAD that is not on origin/main,
                                           and the files of HEAD against REV and origin/main,
                                           or HEAD alone when HEAD is on origin/main
    licence_scan.py scan --all             the whole tree at HEAD

The index is in $WEAVON_ENV/licence-index. Without WEAVON_ENV, the tool uses
the `env` folder next to the main clone of the repository (the parent folder
of `git rev-parse --git-common-dir`), so it finds the same index from each
linked worktree. REV defaults to the merge base of HEAD and origin/main.

A shingle is a run of 8 words (lower case, split on white space). The index
holds only 8-byte BLAKE2b hashes of shingles, one sorted file for each part,
so it does not hold or reveal the reference text.

The commit scan counts, for each file that a commit adds or changes, the
shingles that the file has and none of the commit's parents had, at the
same path or, for a renamed file, at the path before the rename. So text that
one commit adds and a later commit removes is still found, as the push
publishes both commits. The Git guard runs the same scan on each outgoing
commit before a push (its protected copy of this file).

A commit hit needs `--min-hits` (default 3) indexed shingles in one commit.
So the default scan also counts, for each file that HEAD changes, the
shingles that the file has at HEAD and does not have at REV or on
origin/main. This finds text that comes in over several commits, each under
the limit. Its hit line names the range `REV..HEAD` in place of a commit.

`scan --all` counts all shingles of each file at HEAD. A hit whose shingles
the same file on origin/main has already is `inherited`: it is listed, but it
does not fail the scan (main's history is audited apart, with the owner).

A row of tools/measure/licence-allow.tsv (path, part, sha256, reason)
allows the hits of one exact file content: the SHA-256 of the file. A change
of the file makes the row stale, so the changed file needs a new review.

Exit codes of `scan`: 0 the scan ran and found no hit to fix; 1 a hit to fix;
2 a tool error, for example a missing, empty or truncated index. A tool error
never gives 0 or 1.
"""

from __future__ import annotations

import argparse
import bisect
import hashlib
import os
import subprocess
import sys
import traceback
from array import array
from pathlib import Path
from typing import NamedTuple

N = 8
# The suffixes of the CSL data files (styles, locales, their JSON forms).
DATA_SUFFIXES = {".csl", ".xml", ".json"}
MIN_HITS = 3
MAX_BYTES = 5 * 1024 * 1024
SNIFF_BYTES = 8192
ALLOW_FILE = "tools/measure/licence-allow.tsv"


def parts(src: Path, env: Path) -> list[tuple[str, list[Path], set[Path]]]:
    skip = {src / "data" / "templates", src / "data" / "dzslides"}
    out = [
        ("pandoc-manual", [src / "MANUAL.txt"], set()),
        ("pandoc-tests", [src / "test", src / "pandoc-lua-engine" / "test"], set()),
        (
            "pandoc-source",
            [src / "src", src / "doc", src / "pandoc-lua-engine" / "src", src / "pandoc-cli",
             src / "pandoc-server", src / "citeproc", src / "xml-light"],
            set(),
        ),
        ("pandoc-data", [src / "data"], skip),
        ("commonmark-spec", [env / "commonmark-spec"], set()),
        (
            "csl-data",
            [env / "research" / "csl-locales", env / "research" / "citeproc" / "citeproc-0.14.1.1" / "locales",
             env / "tmp" / "citeproc" / "locales", env / "tmp" / "citeproc" / "styles"],
            set(),
        ),
    ]
    marshal = [
        Path(root) / f
        for root, _dirs, files in os.walk(env / "research")
        if "pandoc-lua-marshal" in root
        for f in files
        if f in ("Walk.hs", "SpliceList.hs", "Topdown.hs")
    ]
    if marshal:
        out.append(("pandoc-lua-marshal-gpl", marshal, set()))
    return out


def files_under(roots: list[Path], skip: set[Path]):
    for root in roots:
        if root.is_file():
            yield root
            continue
        for base, dirs, names in os.walk(root):
            dirs[:] = sorted(d for d in dirs if Path(base, d) not in skip and d != ".git")
            for name in sorted(names):
                if not name.startswith("._"):
                    yield Path(base, name)


def decode(raw: bytes | None) -> str | None:
    if raw is None or len(raw) > MAX_BYTES or b"\0" in raw[:SNIFF_BYTES]:
        return None
    return raw.decode("utf-8", errors="replace")


def shingle_hashes(text: str) -> set[int]:
    words = text.lower().split()
    out = set()
    for i in range(len(words) - N + 1):
        digest = hashlib.blake2b("\x1f".join(words[i : i + N]).encode(), digest_size=8).digest()
        out.add(int.from_bytes(digest, "big"))
    return out


def write_index(folder: Path, name: str, hashes: set[int]) -> int:
    folder.mkdir(parents=True, exist_ok=True)
    values = array("Q", sorted(hashes))
    tmp = folder / f"{name}.bin.new"
    with open(tmp, "wb") as handle:
        values.tofile(handle)
    tmp.replace(folder / f"{name}.bin")
    return len(values)


def build_index(src: Path, folder: Path, env: Path) -> None:
    for name, roots, skip in parts(src, env):
        hashes: set[int] = set()
        count = 0
        for path in files_under(roots, skip):
            # The CSL folders also hold tool scripts; only the CSL data counts.
            if name == "csl-data" and path.suffix not in DATA_SUFFIXES:
                continue
            text = decode(path.read_bytes())
            if text is not None:
                hashes |= shingle_hashes(text)
                count += 1
        print(f"{name}: {count} files, {write_index(folder, name, hashes)} shingles")


class ToolError(Exception):
    pass


def env_dir(root: Path | None = None) -> Path:
    """Returns `WEAVON_ENV`, or the `env` folder next to the main clone.

    A copy of this file runs alone, outside the repository, so it cannot import
    `tools/paths.py`. This lookup follows the same rule as `paths.env_dir()`,
    and a test keeps the two equal.
    """
    if os.environ.get("WEAVON_ENV"):
        return Path(os.environ["WEAVON_ENV"])
    common = subprocess.run(["git", "rev-parse", "--path-format=absolute", "--git-common-dir"], cwd=root,
                            capture_output=True, text=True).stdout.strip()
    if not common:
        raise ToolError("not in a Git clone; set WEAVON_ENV to the folder that holds licence-index")
    return Path(common).parent.parent / "env"


def load_index(folder: Path) -> dict[str, array]:
    out = {}
    for path in sorted(folder.glob("*.bin")):
        if path.name.startswith("._"):
            continue
        data = path.read_bytes()
        if not data or len(data) % 8:
            raise ToolError(f"the index part {path} is empty or truncated; the owner side must run build-index")
        out[path.stem] = array("Q", data)
    if not out:
        raise ToolError(f"no index in {folder}; set WEAVON_ENV to the folder that holds licence-index, "
                        "or the owner side must run build-index")
    return out


def contains(values: array, item: int) -> bool:
    i = bisect.bisect_left(values, item)
    return i < len(values) and values[i] == item


def git(*args: str) -> str:
    return subprocess.run(["git", *args], capture_output=True, text=True, check=True).stdout


def show(commit: str, path: str) -> str:
    return subprocess.run(["git", "show", f"{commit}:{path}"], capture_output=True, text=True).stdout


def rev(name: str) -> str | None:
    out = subprocess.run(["git", "rev-parse", "-q", "--verify", f"{name}^{{commit}}"],
                         capture_output=True, text=True).stdout.strip()
    return out or None


class Blobs:
    """File contents at a commit, through one `git cat-file --batch` process."""

    def __init__(self) -> None:
        self.process = subprocess.Popen(["git", "cat-file", "--batch"], stdin=subprocess.PIPE,
                                        stdout=subprocess.PIPE)

    def get(self, commit: str | None, path: str) -> bytes | None:
        if commit is None or "\n" in path:
            return None
        self.process.stdin.write(f"{commit}:{path}\n".encode())
        self.process.stdin.flush()
        header = self.process.stdout.readline().split()
        if len(header) != 3 or header[1] != b"blob":
            return None
        data = self.process.stdout.read(int(header[2]) + 1)
        return data[:-1]

    def close(self) -> None:
        self.process.stdin.close()
        self.process.wait()


def allowed(text: str) -> set[tuple[str, str, str]]:
    """The (path, part, sha256) triples of the allow list rows that give a reason."""
    rows = [l.split("\t") for l in text.splitlines() if l.strip() and not l.startswith("#")]
    return {(r[0], r[1], r[2]) for r in rows[1:] if len(r) >= 4 and r[3].strip()}


def part_hits(hashes: set[int], index: dict[str, array]) -> dict[str, set[int]]:
    return {part: {h for h in hashes if contains(values, h)} for part, values in index.items()}


def changed_files(*trees: str) -> list[tuple[str, str]]:
    """(path, source path) of each file that the diff of `trees` adds, changes or renames.

    A renamed file has the path that it had before the rename as its source.
    Other files are their own source.
    """
    fields = git("diff-tree", "-r", "-z", "--no-commit-id", "--find-renames", "-l0",
                 "--name-status", "--diff-filter=AMR", *trees).split("\0")
    out, i = [], 0
    while i + 1 < len(fields):
        if fields[i].startswith("R"):
            out.append((fields[i + 2], fields[i + 1]))
            i += 3
        else:
            out.append((fields[i + 1], fields[i + 1]))
            i += 2
    return out


class Hit(NamedTuple):
    label: str
    path: str
    part: str
    shingles: int
    sha256: str


def added_hits(blobs: Blobs, label: str, sha: str, parents: list[str], index: dict[str, array],
               allow: set[tuple[str, str, str]], min_hits: int) -> list[Hit]:
    """Each file and part where `sha` has at least `min_hits` indexed shingles that `parents` do not have."""
    sources: dict[str, set[tuple[str, str]]] = {}
    for parent in parents or [None]:
        trees = [parent, sha] if parent else ["--root", sha]
        for name, source in changed_files(*trees):
            sources.setdefault(name, set())
            if parent and source != name:
                sources[name].add((parent, source))
    found = []
    for name in sorted(sources):
        if Path(name).name.startswith("._"):
            continue
        raw = blobs.get(sha, name)
        text = decode(raw)
        if text is None:
            continue
        mine = shingle_hashes(text)
        for parent, path in {(p, name) for p in parents} | sources[name]:
            mine -= shingle_hashes(decode(blobs.get(parent, path)) or "")
        digest = hashlib.sha256(raw).hexdigest()
        for part, hits in part_hits(mine, index).items():
            if len(hits) >= min_hits and (name, part, digest) not in allow:
                found.append(Hit(label, name, part, len(hits), digest))
    return found


def commit_hits(blobs: Blobs, commits: list[str], index: dict[str, array], allow: set[tuple[str, str, str]],
                min_hits: int = MIN_HITS) -> list[Hit]:
    return [hit for sha in commits
            for hit in added_hits(blobs, sha[:12], sha, git("rev-list", "--parents", "-n", "1", sha).split()[1:],
                                  index, allow, min_hits)]


def range_hits(blobs: Blobs, base: str, main: str, index: dict[str, array], allow: set[tuple[str, str, str]],
               min_hits: int) -> list[Hit]:
    """The text of HEAD that neither `base` nor `main` has, also when it came in over several commits."""
    return added_hits(blobs, f"{base[:12]}..HEAD", git("rev-parse", "HEAD").strip(), [base, main], index, allow,
                      min_hits)


def scan_commits(base: str | None, index: dict[str, array], min_hits: int) -> int:
    main = rev("refs/remotes/origin/main")
    if main is None:
        print("licence_scan: refs/remotes/origin/main is missing; run `git fetch origin main`", file=sys.stderr)
        return 2
    head = git("rev-parse", "HEAD").strip()
    merge_base = git("merge-base", "HEAD", main).strip()
    on_main = base is None and merge_base == head
    if on_main:
        commits, scope = [head], f"HEAD {head[:12]} is on origin/main, so 1 commit"
    else:
        base = base or merge_base
        commits = git("rev-list", "--reverse", "HEAD", "--not", base, main).split()
        scope = f"{len(commits)} commits after {base[:12]}"
    allow = allowed(show("HEAD", ALLOW_FILE))
    blobs = Blobs()
    try:
        hits = commit_hits(blobs, commits, index, allow, min_hits)
        if not on_main:
            reported = {(hit.path, hit.part) for hit in hits}
            hits += [hit for hit in range_hits(blobs, base, main, index, allow, min_hits)
                     if (hit.path, hit.part) not in reported]
    finally:
        blobs.close()
    for hit in hits:
        print(f"HIT\t{hit.label}\t{hit.path}\t{hit.part}\t{hit.shingles} shingles\tsha256={hit.sha256}")
    print(f"licence_scan: {scope}, {len(hits)} file and part hits to fix")
    return 1 if hits else 0


def scan_tree(index: dict[str, array], min_hits: int) -> int:
    main = rev("refs/remotes/origin/main")
    allow = allowed(show("HEAD", ALLOW_FILE))
    names = [n for n in git("ls-tree", "-r", "-z", "--name-only", "HEAD").split("\0") if n]
    blobs = Blobs()
    bad = inherited = 0
    try:
        for name in names:
            if Path(name).name.startswith("._"):
                continue
            raw = blobs.get("HEAD", name)
            text = decode(raw)
            if text is None:
                continue
            found = {part: hits for part, hits in part_hits(shingle_hashes(text), index).items()
                     if len(hits) >= min_hits}
            if not found:
                continue
            on_main = shingle_hashes(decode(blobs.get(main, name)) or "")
            digest = hashlib.sha256(raw).hexdigest()
            for part, hits in found.items():
                if (name, part, digest) in allow:
                    state = "allowed"
                elif len(hits - on_main) < min_hits:
                    state, inherited = "inherited", inherited + 1
                else:
                    state, bad = "HIT", bad + 1
                print(f"{state}\t{name}\t{part}\t{len(hits)} shingles\tsha256={digest}")
    finally:
        blobs.close()
    print(f"licence_scan: {len(names)} files at HEAD, {bad} file and part hits to fix, {inherited} inherited from main")
    return 1 if bad else 0


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = parser.add_subparsers(dest="cmd", required=True)
    b = sub.add_parser("build-index")
    b.add_argument("--src", help="default: $WEAVON_ENV/pandoc-src")
    b.add_argument("--index", help="default: $WEAVON_ENV/licence-index")
    s = sub.add_parser("scan")
    s.add_argument("--base", help="scan the commits after REV (default: the merge base with origin/main, or HEAD alone when HEAD is on origin/main)")
    s.add_argument("--all", action="store_true", help="scan the whole tree at HEAD")
    s.add_argument("--min-hits", type=int, default=MIN_HITS)
    s.add_argument("--index", help="default: $WEAVON_ENV/licence-index")
    args = parser.parse_args()
    try:
        if args.cmd == "build-index":
            env = env_dir()
            build_index(Path(args.src or env / "pandoc-src"), Path(args.index or env / "licence-index"), env)
            return 0
        index = load_index(Path(args.index or env_dir() / "licence-index"))
        if args.all:
            return scan_tree(index, args.min_hits)
        return scan_commits(args.base, index, args.min_hits)
    except subprocess.CalledProcessError as error:
        print(f"licence_scan: {error}: {error.stderr}", file=sys.stderr)
        return 2
    except ToolError as error:
        print(f"licence_scan: {error}", file=sys.stderr)
        return 2
    except Exception:
        traceback.print_exc()
        return 2


if __name__ == "__main__":
    sys.exit(main())

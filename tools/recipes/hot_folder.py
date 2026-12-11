#!/usr/bin/env python3
"""Convert each file that lands in an inbox folder with weavon, once.

    python3 tools/recipes/hot_folder.py inbox/ outbox/ --to pdf

The state folder (default OUTBOX/.hot-folder) holds the journal, the lock and
the staging folder. The journal has one JSON line for each job event. A job key
is the SHA-256 of the input bytes, the recipe version and the output path, so a
restart after a kill finishes each open job and starts no finished job again.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import shutil
import subprocess
import sys
import time
from dataclasses import dataclass
from pathlib import Path

RECIPE_VERSION = 1
IGNORED_SUFFIXES = (".part", ".tmp", ".crdownload", "~")
EXIT_FAILED_JOB = 1
EXIT_LOCKED = 2


@dataclass(frozen=True)
class Recipe:
    weavon: str
    to: str
    ext: str
    args: tuple[str, ...]

    def identity(self) -> str:
        return json.dumps({"version": RECIPE_VERSION, "to": self.to, "ext": self.ext, "args": self.args})


@dataclass(frozen=True)
class Job:
    source: Path
    data: bytes
    sha256: str
    output: Path
    key: str


def stat_signature(path: Path) -> list[int] | None:
    try:
        st = path.stat()
    except FileNotFoundError:
        return None
    return [st.st_ino, st.st_size, st.st_mtime_ns]


class Journal:
    """Append-only JSON lines. The last record of a key is the state of its job."""

    def __init__(self, path: Path) -> None:
        self.path = path
        self.last: dict[str, dict] = {}
        if path.exists():
            raw = path.read_bytes()
            complete = raw[: raw.rfind(b"\n") + 1]
            if len(complete) != len(raw):
                with path.open("r+b") as handle:
                    handle.truncate(len(complete))
            for line in complete.splitlines():
                record = json.loads(line)
                self.last[record["key"]] = record
        self.handle = path.open("ab")

    def state(self, key: str) -> str | None:
        record = self.last.get(key)
        return record["state"] if record else None

    def append(self, record: dict) -> None:
        self.handle.write(json.dumps(record, sort_keys=True).encode() + b"\n")
        self.handle.flush()
        os.fsync(self.handle.fileno())
        self.last[record["key"]] = record


def take_lock(state: Path):
    handle = (state / "lock").open("a+b")
    try:
        if os.name == "nt":
            import msvcrt

            msvcrt.locking(handle.fileno(), msvcrt.LK_NBLCK, 1)
        else:
            import fcntl

            fcntl.flock(handle.fileno(), fcntl.LOCK_EX | fcntl.LOCK_NB)
    except OSError:
        handle.close()
        return None
    return handle


class HotFolder:
    def __init__(self, inbox: Path, outbox: Path, state: Path, recipe: Recipe, settle: float, timeout: float) -> None:
        self.inbox = inbox
        self.outbox = outbox
        self.staging = state / "staging"
        self.recipe = recipe
        self.settle = settle
        self.timeout = timeout
        self.journal = Journal(state / "journal.jsonl")
        self.seen: dict[Path, tuple[list[int] | None, float]] = {}
        self.finished: dict[Path, list[int] | None] = {}
        self.failures = 0
        shutil.rmtree(self.staging, ignore_errors=True)
        self.staging.mkdir(parents=True)

    def candidates(self) -> list[Path]:
        return sorted(
            path
            for path in self.inbox.iterdir()
            if path.is_file() and not path.name.startswith(".") and not path.name.endswith(IGNORED_SUFFIXES)
        )

    def settled(self, path: Path, now: float) -> bool:
        signature = stat_signature(path)
        previous = self.seen.get(path)
        if previous is None or previous[0] != signature:
            self.seen[path] = (signature, now)
            return False
        return now - previous[1] >= self.settle

    def read_job(self, path: Path) -> Job | None:
        before = stat_signature(path)
        data = path.read_bytes()
        if stat_signature(path) != before:
            self.seen.pop(path, None)
            return None
        sha256 = hashlib.sha256(data).hexdigest()
        output = self.outbox / f"{path.stem}.{self.recipe.ext}"
        key_source = json.dumps([sha256, self.recipe.identity(), output.name])
        return Job(path, data, sha256, output, hashlib.sha256(key_source.encode()).hexdigest())

    def run(self, job: Job) -> None:
        open_record = self.journal.last.get(job.key)
        if open_record is not None and stat_signature(job.output) != open_record["before"]:
            self.journal.append({**open_record, "state": "done", "recovered": True})
            return
        staged_input = self.staging / f"{job.key}.{os.getpid()}{job.source.suffix}"
        staged_output = self.staging / f"{job.key}.{os.getpid()}.out.{self.recipe.ext}"
        staged_input.write_bytes(job.data)
        record = {
            "key": job.key,
            "input": job.source.name,
            "sha256": job.sha256,
            "recipe": self.recipe.identity(),
            "output": job.output.name,
            "before": stat_signature(job.output),
        }
        self.journal.append({**record, "state": "start"})
        argv = [
            self.recipe.weavon,
            str(staged_input),
            "-t",
            self.recipe.to,
            "--resource-path",
            str(self.inbox),
            "-o",
            str(staged_output),
            *self.recipe.args,
        ]
        try:
            proc = subprocess.run(argv, capture_output=True, text=True, timeout=self.timeout, stdin=subprocess.DEVNULL)
            error = None if proc.returncode == 0 and staged_output.is_file() else f"exit {proc.returncode}: {proc.stderr.strip()[-500:]}"
        except (OSError, subprocess.TimeoutExpired) as exc:
            error = str(exc)
        staged_input.unlink()
        if error is None:
            os.replace(staged_output, job.output)
            self.journal.append({**record, "state": "done"})
            print(f"done {job.source.name} -> {job.output.name}", flush=True)
        else:
            staged_output.unlink(missing_ok=True)
            self.failures += 1
            self.journal.append({**record, "state": "failed", "error": error})
            print(f"failed {job.source.name}: {error}", file=sys.stderr, flush=True)

    def scan(self) -> bool:
        """Runs each settled new file. Returns True when no file waits."""
        idle = True
        now = time.monotonic()
        for path in self.candidates():
            signature = stat_signature(path)
            if signature is not None and self.finished.get(path) == signature:
                continue
            if not self.settled(path, now):
                idle = False
                continue
            job = self.read_job(path)
            if job is None:
                idle = False
                continue
            if self.journal.state(job.key) not in ("done", "failed"):
                self.run(job)
            self.finished[path] = signature
        return idle


def parse_args(argv: list[str] | None) -> argparse.Namespace:
    parser = argparse.ArgumentParser(
        description="Convert each file that lands in INBOX into OUTBOX, once.",
        epilog="Put more weavon options for each job after --, for example -- --toc.",
    )
    parser.add_argument("inbox", type=Path)
    parser.add_argument("outbox", type=Path)
    parser.add_argument("--to", required=True, help="weavon output format, for example pdf, html or docx")
    parser.add_argument("--ext", help="output file extension (default: the --to value)")
    parser.add_argument("--weavon", default=os.environ.get("WEAVON_BIN", "weavon"), help="weavon program (default: $WEAVON_BIN or weavon)")
    parser.add_argument("--state", type=Path, help="journal, lock and staging folder (default: OUTBOX/.hot-folder)")
    parser.add_argument("--settle", type=float, default=2.0, help="seconds that the size and the time of a file must stay the same")
    parser.add_argument("--poll", type=float, default=0.5, help="seconds between two scans of INBOX")
    parser.add_argument("--timeout", type=float, default=600.0, help="seconds for one conversion")
    parser.add_argument("--once", action="store_true", help="exit when no file in INBOX waits")
    argv = sys.argv[1:] if argv is None else argv
    split = argv.index("--") if "--" in argv else len(argv)
    args = parser.parse_args(argv[:split])
    args.weavon_args = argv[split + 1 :]
    if not args.inbox.is_dir():
        parser.error(f"inbox {args.inbox} is not a folder")
    return args


def main(argv: list[str] | None = None) -> int:
    args = parse_args(argv)
    args.outbox.mkdir(parents=True, exist_ok=True)
    state = args.state or args.outbox / ".hot-folder"
    state.mkdir(parents=True, exist_ok=True)
    lock = take_lock(state)
    if lock is None:
        print(f"hot_folder: a different process holds the lock in {state}", file=sys.stderr)
        return EXIT_LOCKED
    recipe = Recipe(args.weavon, args.to, args.ext or args.to, tuple(args.weavon_args))
    folder = HotFolder(args.inbox, args.outbox, state, recipe, args.settle, args.timeout)
    try:
        while not folder.scan() or not args.once:
            time.sleep(args.poll)
    except KeyboardInterrupt:
        pass
    return EXIT_FAILED_JOB if folder.failures else 0


if __name__ == "__main__":
    sys.exit(main())

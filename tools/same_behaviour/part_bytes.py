"""Part `bytes` checks that the two debug programs write the same bytes for a fixed set of inputs.

The inputs are the documents in `$WEAVON_CORPUS` (with the format that the corpus
manifest names) and the files in `conformance/fixtures/files`. Each input goes to
each target. A run is equal when the exit code, the standard error output and the
bytes of the output file are equal.
"""

import concurrent.futures
import dataclasses
import os
import subprocess
import sys
import tempfile
from pathlib import Path

from part_conformance import build_programs
from sides import REPO, KitError, load_module

NAME = "bytes"
TARGETS = ("json", "html", "markdown", "docx", "epub", "odt", "pdf")
SOURCE_DATE_EPOCH = "1700000000"
SYSTEM_PATH = "/usr/bin:/bin:/usr/sbin:/sbin"
TIMEOUT_SECONDS = 120
FIXTURES = Path("conformance/fixtures/files")
CURL_TRIPWIRE = '#!/bin/sh\nfor url; do :; done\necho "$url" >> "$0.called"\nexit 7\n'


@dataclasses.dataclass(frozen=True)
class Job:
    path: Path
    input_format: str | None
    target: str

    @property
    def label(self):
        return f"{self.path.name} -> {self.target}"


@dataclasses.dataclass(frozen=True)
class Outcome:
    exit: int
    stderr: bytes
    output: bytes | None


def corpus_documents(corpus):
    corpuslib = load_module("same_behaviour_corpuslib", REPO / "tools" / "corpus" / "corpuslib.py")
    documents = corpuslib.parse_manifest(corpuslib.MANIFEST.read_text(encoding="utf-8"))
    return [(corpus / d.file_name, d.format) for d in documents if (corpus / d.file_name).is_file()]


def jobs(corpus=None, fixtures=REPO / FIXTURES, targets=TARGETS):
    names = sorted(fixtures.iterdir()) if fixtures.is_dir() else []
    inputs = [(path, None) for path in names if path.is_file() and not path.name.startswith(".")]
    if corpus is not None:
        inputs += corpus_documents(corpus)
    ordered = sorted(inputs, key=lambda item: item[0].name)
    return [Job(path, input_format, target) for path, input_format in ordered for target in targets]


def block_network(folder):
    """Returns the settings that block the network, and the file in which a `curl` call leaves its URL."""
    curl = Path(folder) / "bin" / "curl"
    curl.parent.mkdir()
    curl.write_text(CURL_TRIPWIRE, encoding="utf-8")
    curl.chmod(0o755)
    return {"PATH": f"{curl.parent}:{SYSTEM_PATH}", "WEAVON_OFFLINE": "1"}, Path(f"{curl}.called")


def convert(program, job):
    argv = [str(program), *(["-f", job.input_format] if job.input_format else []), str(job.path), "-t", job.target, "-o", "out"]
    with tempfile.TemporaryDirectory(prefix="same-behaviour-run-") as folder:
        blocked, fetched = block_network(folder)
        env = {"HOME": "/var/empty", "LANG": "C.UTF-8", "SOURCE_DATE_EPOCH": SOURCE_DATE_EPOCH, **blocked}
        try:
            done = subprocess.run(argv, cwd=folder, env=env, stdin=subprocess.DEVNULL, capture_output=True,
                                  timeout=TIMEOUT_SECONDS, check=False)
            out = Path(folder) / "out"
            outcome = Outcome(done.returncode, done.stderr, out.read_bytes() if out.is_file() else None)
        except subprocess.TimeoutExpired:
            outcome = Outcome(-1, b"timeout", None)
        if fetched.is_file():
            raise KitError(
                f"bytes: {job.label}: {program} tried the network ({fetched.read_text().split()[0]}) "
                "with WEAVON_OFFLINE=1. The offline block does not work, so the kit does not compare this case."
            )
        return outcome


def explain(base, head):
    if base.exit != head.exit:
        return f"exit code {base.exit} on base, {head.exit} on head"
    if base.stderr != head.stderr:
        return "standard error differs"
    if base.output == head.output:
        return None
    if base.output is None or head.output is None:
        return "only one side writes the output file"
    at = next((i for i, (a, b) in enumerate(zip(base.output, head.output)) if a != b), min(len(base.output), len(head.output)))
    return f"output differs at byte {at} ({len(base.output)} bytes on base, {len(head.output)} on head)"


def compare_programs(base_program, head_program, work, workers=None):
    def one(job):
        reason = explain(convert(base_program, job), convert(head_program, job))
        return f"bytes: {job.label}: {reason}" if reason else None

    with concurrent.futures.ThreadPoolExecutor(workers or min(4, os.cpu_count() or 1)) as pool:
        return [text for text in pool.map(one, work) if text]


def run(sides, crates):
    build_programs(sides.base)
    build_programs(sides.head)
    corpus = os.environ.get("WEAVON_CORPUS")
    corpus = Path(corpus) if corpus and Path(corpus).is_dir() else None
    if corpus is None:
        print("bytes: WEAVON_CORPUS is not set. Only the fixture set runs.", file=sys.stderr)
    work = jobs(corpus)
    print(f"bytes: {len(work)} conversions", file=sys.stderr)
    return compare_programs(sides.base.program("debug", "weavon"), sides.head.program("debug", "weavon"), work)

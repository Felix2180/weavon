#!/usr/bin/env python3
"""Converts the validation corpus with weavon and writes the manifest that the validation checks read.

Each line of `inputs.txt` gives one output. The manifest has one record for each
line, also for a failed conversion.

    python3 -B tools/validate/corpus.py [--weavon CMD] [--inputs FILE] [--out DIR]
"""

from __future__ import annotations

import argparse
import json
import os
import re
import shlex
import shutil
import subprocess
import sys
from dataclasses import dataclass
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools"))
import paths  # noqa: E402
from tool_missing import EXIT_TOOL_MISSING, ToolMissing  # noqa: E402

INPUTS = Path(__file__).resolve().parent / "inputs.txt"
OUT = ROOT / "bench/validate"
MANIFEST = "manifest.json"
KINDS = ("pdf", "epub")
STANDARD_OPTION = "--pdf-standard="
CONVERT_SECONDS = 180


@dataclass(frozen=True)
class Job:
    kind: str
    input: str
    args: tuple[str, ...]

    @property
    def id(self) -> str:
        slug = re.sub(r"[^A-Za-z0-9]+", "-", " ".join((Path(self.input).name, *self.args))).strip("-")
        return f"{slug}.{self.kind}"

    @property
    def standards(self) -> tuple[str, ...]:
        return tuple(
            token
            for arg in self.args
            if arg.startswith(STANDARD_OPTION)
            for token in arg[len(STANDARD_OPTION):].split(",")
        )

    @property
    def without_standard(self) -> Job:
        return Job(self.kind, self.input, tuple(a for a in self.args if not a.startswith(STANDARD_OPTION)))


def parse_inputs(text: str) -> list[Job]:
    jobs: list[Job] = []
    for number, line in enumerate(text.splitlines(), 1):
        fields = shlex.split(line, comments=True)
        if not fields:
            continue
        if len(fields) < 2 or fields[0] not in KINDS:
            raise ValueError(f"line {number}: expected `KIND INPUT [OPTIONS...]` with KIND in {KINDS}, got {line!r}")
        job = Job(fields[0], fields[1], tuple(fields[2:]))
        if job.id in {j.id for j in jobs}:
            raise ValueError(f"line {number}: the output {job.id} is already in the list")
        jobs.append(job)
    return jobs


def tool_command(value: str | None, env_name: str, default: str) -> list[str]:
    given = value or os.environ.get(env_name)
    argv = shlex.split(given) if given else [default]
    found = shutil.which(argv[0]) if argv else None
    if found is None:
        raise ToolMissing(f"{argv[0] if argv else default} is not on PATH (set {env_name} or the option)")
    return [os.path.abspath(found), *argv[1:]]


def load_manifest(path: Path) -> dict:
    if not path.is_file():
        raise SystemExit(f"{path} does not exist: run tools/validate/corpus.py first")
    return json.loads(path.read_text(encoding="utf-8"))


def write_receipt(path: Path, check: str, manifest: dict, checkers: dict[str, str], records: list[dict], problems: list[str]) -> None:
    counts: dict[str, dict[str, int]] = {}
    for record in records:
        key = f"{record['check']} {record['profile']}"
        counts.setdefault(key, {"pass": 0, "fail": 0, "error": 0})[record["verdict"]] += 1
    receipt = {
        "schema": "weavon-validate/1",
        "check": check,
        "commit": manifest.get("commit"),
        "weavon": manifest.get("weavon"),
        "checkers": checkers,
        "outputs": len(manifest["outputs"]),
        "counts": counts,
        "problems": problems,
        "records": records,
    }
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(json.dumps(receipt, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")
    print(f"{check}: {len(manifest['outputs'])} outputs, {len(records)} records, receipt {path}")
    for key, value in sorted(counts.items()):
        print(f"  {key}: pass {value['pass']}, fail {value['fail']}, error {value['error']}")
    for problem in problems:
        print(f"  problem: {problem}")


def conversion_problems(outputs: list[dict]) -> list[str]:
    return [f"{o['id']}: conversion failed (exit {o['exit']})" for o in outputs if not o["converted"]]


def diagnostic_codes(stderr: str) -> list[str]:
    try:
        diagnostics = json.loads(stderr)
    except json.JSONDecodeError:
        return []
    return [d.get("code", "") for d in diagnostics] if isinstance(diagnostics, list) else []


def convert(weavon: list[str], job: Job, out: Path) -> dict:
    output = out / job.id
    output.unlink(missing_ok=True)
    argv = [*weavon, job.input, "-o", str(output), "--diagnostics=json", *job.args]
    try:
        proc = subprocess.run(argv, cwd=ROOT, capture_output=True, text=True, timeout=CONVERT_SECONDS)
        code, stderr = proc.returncode, proc.stderr
    except subprocess.TimeoutExpired:
        code, stderr = None, f"no result after {CONVERT_SECONDS} seconds"
    return {
        "id": job.id,
        "kind": job.kind,
        "input": job.input,
        "args": list(job.args),
        "standards": list(job.standards),
        "reference": job.without_standard.id if job.standards else None,
        "exit": code,
        "converted": code == 0 and output.is_file(),
        "diagnostics": diagnostic_codes(stderr),
        "stderr": stderr[-2000:],
    }


def commit() -> str | None:
    if os.environ.get("GITHUB_SHA"):
        return os.environ["GITHUB_SHA"]
    proc = subprocess.run(["git", "rev-parse", "HEAD"], cwd=ROOT, capture_output=True, text=True)
    return proc.stdout.strip() or None


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--weavon", help="weavon command (default: $WEAVON_BIN, then the release build of the workspace)")
    parser.add_argument("--inputs", type=Path, default=INPUTS)
    parser.add_argument("--out", type=Path, default=OUT, help="folder of the outputs and the manifest (default bench/validate)")
    args = parser.parse_args(argv)
    try:
        weavon = tool_command(args.weavon, "WEAVON_BIN", str(paths.cargo_binary("weavon", "release")))
    except ToolMissing as error:
        print(f"corpus: {error}", file=sys.stderr)
        return EXIT_TOOL_MISSING
    jobs = parse_inputs(args.inputs.read_text(encoding="utf-8"))
    out = args.out.resolve()
    out.mkdir(parents=True, exist_ok=True)
    version = subprocess.run([*weavon, "--version"], capture_output=True, text=True).stdout.partition("\n")[0].strip()
    outputs = [convert(weavon, job, out) for job in jobs]
    manifest = {"schema": "weavon-validate-manifest/1", "weavon": version, "commit": commit(), "outputs": outputs}
    (out / MANIFEST).write_text(json.dumps(manifest, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")
    failed = [o["id"] for o in outputs if not o["converted"]]
    print(f"corpus: {len(outputs)} conversions, {len(failed)} failed, manifest {out / MANIFEST}")
    for name in failed:
        print(f"  conversion failed: {name}")
    return 0


if __name__ == "__main__":
    sys.exit(main())

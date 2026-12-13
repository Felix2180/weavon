#!/usr/bin/env python3
"""Runs veraPDF on each PDF and EPUBCheck on each EPUB of the corpus manifest, and writes one receipt.

Each PDF gets a PDF/A-2u and a PDF/UA-1 record, and a record for each other
standard that its `--pdf-standard` option claims. Each EPUB gets an EPUBCheck
record. The run fails (exit 1) when a conversion failed, when an output has no
record for one of its profiles, or when a checker gives no result (verdict
`error`). A broken standard is a `fail` record. The record has `claimed: true`
when the output claims the standard. Each EPUB claims EPUB. A PDF claims each
standard of its `--pdf-standard` option and each standard that the
identification in its XMP metadata declares. With --fail-on-claimed, a claimed
`fail` also fails the run. A missing checker gives exit 77.

    python3 -B tools/validate/verapdf_check.py [--manifest FILE] [--out FILE]
        [--verapdf CMD] [--epubcheck CMD]

CMD is a command line, for example `java -Xmx1g -jar epubcheck.jar`. The
defaults come from the variables VERAPDF and EPUBCHECK, then from the PATH.
"""

from __future__ import annotations

import argparse
import json
import re
import subprocess
import sys
import tempfile
from dataclasses import dataclass
from typing import NamedTuple
from pathlib import Path

import corpus
from tool_missing import EXIT_TOOL_MISSING, ToolMissing

OUT = corpus.ROOT / "bench/verapdf/result.json"
CHECK_SECONDS = 900


@dataclass(frozen=True)
class Profile:
    name: str
    flavour: str
    tokens: frozenset[str]


PROFILES = (
    Profile("PDF/A-2b", "2b", frozenset({"a-2b", "pdfa-2b", "pdf/a-2b"})),
    Profile("PDF/A-2u", "2u", frozenset({"a-2u", "pdfa-2u", "pdf/a-2u"})),
    Profile("PDF/UA-1", "ua1", frozenset({"ua-1", "pdfua-1", "pdf/ua-1"})),
)
EVERY_PDF = ("PDF/A-2u", "PDF/UA-1")
IDENTIFICATION = re.compile(r"(pdfa|pdfua)id:(part|conformance)(?:>|\s*=\s*[\"'])\s*(\w)")


class Verdict(NamedTuple):
    verdict: str
    rules: list[str]
    detail: str
EPUB = "EPUB"


def declared(path: Path) -> set[str]:
    text = path.read_bytes().decode("latin-1")
    fields = {f"{schema}:{key}": value for schema, key, value in IDENTIFICATION.findall(text)}
    standards = set()
    if part := fields.get("pdfa:part"):
        standards.add(f"PDF/A-{part}{fields.get('pdfa:conformance', '').lower()}")
    if part := fields.get("pdfua:part"):
        standards.add(f"PDF/UA-{part}")
    return standards


def with_claims(output: dict, folder: Path) -> dict:
    if output["kind"] == "epub":
        return {**output, "claims": [EPUB]}
    tokens = {token.lower() for token in output["standards"]}
    claims = {profile.name for profile in PROFILES if profile.tokens & tokens}
    if output["converted"]:
        claims |= declared(folder / output["id"])
    return {**output, "claims": sorted(claims)}


def record(output: dict, check: str, profile: str, verdict: str, rules: list[str], detail: str = "") -> dict:
    return {
        "id": output["id"],
        "input": output["input"],
        "args": output["args"],
        "check": check,
        "profile": profile,
        "claimed": profile in output["claims"],
        "verdict": verdict,
        "rules": rules,
        "detail": detail,
    }


def failed_rules(result: dict) -> list[str]:
    summaries = (result.get("details") or {}).get("ruleSummaries") or []
    return sorted(
        {
            f"{rule.get('clause')}-{rule.get('testNumber')}"
            for rule in summaries
            if rule.get("status") == "failed"
        }
    )


def verapdf_verdicts(report: dict) -> dict[str, Verdict]:
    verdicts: dict[str, Verdict] = {}
    for job in (report.get("report") or {}).get("jobs") or []:
        name = str(Path((job.get("itemDetails") or {}).get("name", "")).resolve())
        results = job.get("validationResult") or []
        if not results or results[0].get("jobEndStatus") != "normal":
            exception = (job.get("taskException") or {}).get("exceptionMessage") or "veraPDF gave no validation result"
            verdicts[name] = Verdict("error", [], exception)
            continue
        result = results[0]
        verdicts[name] = Verdict("pass" if result.get("compliant") else "fail", failed_rules(result), "")
    return verdicts


def run_verapdf(verapdf: list[str], profile: Profile, files: list[Path]) -> tuple[dict[str, Verdict], str]:
    proc = subprocess.run(
        [*verapdf, "--flavour", profile.flavour, "--format", "json", *map(str, files)],
        capture_output=True,
        text=True,
        timeout=CHECK_SECONDS,
    )
    try:
        return verapdf_verdicts(json.loads(proc.stdout)), ""
    except json.JSONDecodeError:
        return {}, f"veraPDF exit {proc.returncode} with no JSON report: {proc.stderr.strip()[-300:]}"


def check_pdfs(verapdf: list[str], folder: Path, pdfs: list[dict]) -> list[dict]:
    records: list[dict] = []
    for profile in PROFILES:
        selected = [o for o in pdfs if profile.name in EVERY_PDF or profile.name in o["claims"]]
        if not selected:
            continue
        files = [(folder / o["id"]).resolve() for o in selected]
        verdicts, crash = run_verapdf(verapdf, profile, files)
        for output, path in zip(selected, files):
            verdict = verdicts.get(str(path))
            if verdict is not None:
                records.append(record(output, "verapdf", profile.name, *verdict))
            elif crash:
                records.append(record(output, "verapdf", profile.name, "error", [], crash))
    return records


def check_epub(epubcheck: list[str], folder: Path, output: dict) -> dict:
    with tempfile.TemporaryDirectory() as temp:
        report = Path(temp) / "epubcheck.json"
        proc = subprocess.run(
            [*epubcheck, str(folder / output["id"]), "--json", str(report)],
            capture_output=True,
            text=True,
            timeout=CHECK_SECONDS,
        )
        try:
            data = json.loads(report.read_text(encoding="utf-8"))
        except (OSError, json.JSONDecodeError):
            return record(output, "epubcheck", EPUB, "error", [], f"EPUBCheck exit {proc.returncode} with no JSON report: {proc.stderr.strip()[-300:]}")
    rules = sorted({m.get("ID", "") for m in data.get("messages") or [] if m.get("severity") in {"FATAL", "ERROR"}})
    return record(output, "epubcheck", EPUB, "fail" if rules else "pass", rules)


def checker_version(argv: list[str], flag: str) -> str:
    proc = subprocess.run([*argv, flag], capture_output=True, text=True, timeout=120)
    lines = (proc.stdout + proc.stderr).strip().splitlines()
    return next((line for line in lines if "veraPDF" in line or "EPUBCheck" in line), lines[0] if lines else "")


def expected_records(output: dict) -> list[tuple[str, str]]:
    if output["kind"] == "epub":
        return [("epubcheck", EPUB)]
    return [("verapdf", name) for name in sorted({*EVERY_PDF, *output["claims"]})]


def problems_of(outputs: list[dict], records: list[dict], fail_on_claimed: bool) -> list[str]:
    problems = corpus.conversion_problems(outputs)
    covered = {(r["id"], r["check"], r["profile"]) for r in records}
    problems += [
        f"{o['id']}: no {check} {profile} record"
        for o in outputs
        if o["converted"]
        for check, profile in expected_records(o)
        if (o["id"], check, profile) not in covered
    ]
    for r in records:
        if r["verdict"] == "error":
            problems.append(f"{r['id']}: {r['check']} {r['profile']} gave no result: {r['detail']}")
        elif r["verdict"] == "fail" and r["claimed"] and fail_on_claimed:
            problems.append(f"{r['id']}: breaks the claimed {r['profile']} ({', '.join(r['rules'])})")
    return problems


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--manifest", type=Path, default=corpus.OUT / corpus.MANIFEST)
    parser.add_argument("--out", type=Path, default=OUT)
    parser.add_argument("--verapdf", help="veraPDF command (default: $VERAPDF, then verapdf)")
    parser.add_argument("--epubcheck", help="EPUBCheck command (default: $EPUBCHECK, then epubcheck)")
    parser.add_argument("--fail-on-claimed", action="store_true", help="fail when an output breaks a standard that it claims")
    args = parser.parse_args(argv)
    try:
        verapdf = corpus.tool_command(args.verapdf, "VERAPDF", "verapdf")
        epubcheck = corpus.tool_command(args.epubcheck, "EPUBCHECK", "epubcheck")
    except ToolMissing as error:
        print(f"verapdf_check: {error}", file=sys.stderr)
        return EXIT_TOOL_MISSING
    manifest = corpus.load_manifest(args.manifest)
    folder = args.manifest.parent
    outputs = [with_claims(o, folder) for o in manifest["outputs"]]
    converted = [o for o in outputs if o["converted"]]
    records = check_pdfs(verapdf, folder, [o for o in converted if o["kind"] == "pdf"])
    records += [check_epub(epubcheck, folder, o) for o in converted if o["kind"] == "epub"]
    checkers = {"verapdf": checker_version(verapdf, "--version"), "epubcheck": checker_version(epubcheck, "--version")}
    problems = problems_of(outputs, records, args.fail_on_claimed)
    corpus.write_receipt(args.out, "compliance", manifest, checkers, records, problems)
    for r in records:
        if r["verdict"] == "fail" and r["claimed"] and not args.fail_on_claimed:
            print(f"  claimed {r['profile']} fails: {r['id']} ({', '.join(r['rules'])})")
    return 1 if problems else 0


if __name__ == "__main__":
    sys.exit(main())

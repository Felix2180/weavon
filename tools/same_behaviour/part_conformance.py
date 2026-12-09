"""Part `conformance` checks that each conformance unit gives the same result on both sides."""

import json
from typing import NamedTuple

from sides import tail

NAME = "conformance"
PROGRAMS = ("weavon-cli", "weavon-harness")
BINARIES = ("weavon", "weavon-harness")


class UnitResult(NamedTuple):
    status: str
    verdict: str | None
    detail: str | None


def load_units(path):
    report = json.loads(path.read_text(encoding="utf-8"))
    return {unit["id"]: UnitResult(unit["status"], unit.get("verdict"), unit.get("detail")) for unit in report["units"]}


def compare(base, head):
    differences = []
    for unit in sorted(set(base) | set(head)):
        if unit not in head:
            differences.append(f"conformance: unit {unit} exists on base only")
        elif unit not in base:
            differences.append(f"conformance: unit {unit} exists on head only")
        elif base[unit] != head[unit]:
            differences.append(f"conformance: unit {unit}: {base[unit].status}/{base[unit].verdict} on base, {head[unit].status}/{head[unit].verdict} on head")
    return differences


def build_programs(side):
    side.build("debug", PROGRAMS, BINARIES)


def run_side(side, scratch):
    build_programs(side)
    report = scratch / f"report-{side.role}.json"
    done = side.run(
        [side.program("debug", "weavon-harness"),
         "run", "--weavon", str(side.program("debug", "weavon")), "--root", str(side.root), "--report", str(report)]
    )
    if not report.is_file():
        return None, f"conformance: the harness wrote no report on {side.role}:\n{tail(done.stdout)}"
    return load_units(report), None


def run(sides, crates):
    base, problem = run_side(sides.base, sides.run_dir)
    head, head_problem = (base, problem) if sides.head is sides.base else run_side(sides.head, sides.run_dir)
    problems = [text for text in (problem, head_problem) if text]
    return problems if problems else compare(base, head)

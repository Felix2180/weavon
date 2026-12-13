#!/usr/bin/env python3
"""Write spec/server-summary.json from the report of a full run of tools/server/server.py.

The counts come from the units of the report:

- The report holds each planned unit one time. A unit that is not planned, a
  planned unit with no result and a unit with two results stop the tool.
- The matrix holds each unit that the oracle answers the same way twice. A unit
  with the status `unstable` or `oracle_limit` is not comparable.
- A parity group is the conformance case file of a conversion request, or `api`
  for the fixed requests and the server options. A check is one group over one
  transport (`http`, `cgi` or `cli`). A contract case is one unit of the `api`
  group.
- A group or a check passes when each of its units passes. A group or a check
  that has a unit that is not comparable or a deliberate difference does not
  pass. `parityGroupsPass`, `checksPass` and `contractCasesPass` count only
  these genuine matches.
- `parityGroupsPassOrDeliberate`, `checksPassOrDeliberate` and
  `contractCasesPassOrDeliberate` count each group, check and contract case
  whose comparable units pass or are deliberate differences. Each of these
  counts is equal to its total, because the tool stops at a difference that no
  deliberate group names.
- A deliberate difference is a unit that differs and that `deliberateGroups` of
  the current summary names in `unitIds`, with its row of docs/ISSUES.md. A unit
  that differs and that no group names stops the tool. Only the owner accepts a
  new deliberate difference.

`conversionTimeout` is the `--timeout` of the run in seconds, or null for the
time limit of the server. The `option/timeout` units keep their own time limit.

The release comes from Cargo.toml and the oracle from spec/inventory/oracle.json.

Usage:
  python3 tools/server/summary.py --report EVIDENCE/server-report.json --measured-by TEXT
"""

import argparse
import json
import re
import sys
import tomllib
from collections import Counter
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
SUMMARY = ROOT / "spec/server-summary.json"
API = "api"
NOT_COMPARABLE = ("unstable", "oracle_limit")


class SummaryError(Exception):
    pass


def group_of(unit: str) -> tuple[str, str]:
    transport, _, request = unit.partition("/")
    if not request.startswith("e2e/"):
        return transport, API
    return transport, request[len("e2e/"):].rsplit("/", 2)[0]


def check_units(report: dict) -> None:
    if report.get("selected") is not None:
        raise SummaryError(f"the report is of a filtered run ({report['selected']!r}); run the full matrix")
    ids = Counter(row["id"] for row in report["units"])
    repeated = sorted(unit for unit, count in ids.items() if count > 1)
    if repeated:
        raise SummaryError(f"these units have more than one result ({len(repeated)} in all): {', '.join(repeated[:5])}")
    unmatched = sorted(set(ids).symmetric_difference(report["planned"]))
    if unmatched:
        raise SummaryError(f"these units are not both planned and measured ({len(unmatched)} in all): {', '.join(unmatched[:5])}")


def summarize(report: dict, previous: dict, release: str, oracle: str, measured_by: str) -> dict:
    check_units(report)
    units = [row for row in report["units"] if row["status"] not in NOT_COMPARABLE]
    differing = {row["id"] for row in units if row["status"] != "pass"}
    groups = []
    named = set()
    for group in previous.get("deliberateGroups", []):
        ids = sorted(differing.intersection(group.get("unitIds", [])))
        named.update(ids)
        if ids:
            groups.append({"id": group["id"], "units": len(ids), "reason": group["reason"], "unitIds": ids})
    unnamed = sorted(differing - named)
    if unnamed:
        raise SummaryError(f"no deliberate group names these differing units ({len(unnamed)} in all): "
                           f"{', '.join(unnamed[:5])}")
    checks = {group_of(row["id"]) for row in units}
    checks_not_pass = {group_of(row["id"]) for row in report["units"] if row["status"] != "pass"}
    parity_groups = {group for _, group in checks}
    groups_not_pass = {group for _, group in checks_not_pass}
    contracts = [row for row in units if group_of(row["id"])[1] == API]
    return {
        "schema": 2,
        "measured_by": measured_by,
        "recordedFor": release,
        "oracle": oracle,
        "conversionTimeout": report["conversion_timeout"],
        "parityGroups": len(parity_groups),
        "parityGroupsPass": len(parity_groups - groups_not_pass),
        "parityGroupsPassOrDeliberate": len(parity_groups),
        "checks": len(checks),
        "checksPass": len(checks - checks_not_pass),
        "checksPassOrDeliberate": len(checks),
        "contractCases": len(contracts),
        "contractCasesPass": sum(1 for row in contracts if row["status"] == "pass"),
        "contractCasesPassOrDeliberate": len(contracts),
        "matrixEqual": len(units) - len(differing),
        "matrixTotal": len(units),
        "notComparable": len(report["units"]) - len(units),
        "deliberate": len(differing),
        "deliberateGroups": groups,
    }


def release_of(root: Path) -> str:
    return "v" + tomllib.loads((root / "Cargo.toml").read_text(encoding="utf-8"))["workspace"]["package"]["version"]


def oracle_of(root: Path) -> str:
    version = json.loads((root / "spec/inventory/oracle.json").read_text(encoding="utf-8"))["version"]
    match = re.fullmatch(r"pandoc (\d+\.\d+)", version)
    if not match:
        raise SummaryError(f"spec/inventory/oracle.json: unexpected version {version!r}")
    return f"Pandoc {match.group(1)}"


def main(argv=None) -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--report", required=True, type=Path, help="server-report.json of tools/server/server.py")
    parser.add_argument("--measured-by", required=True, help="the commit, machine and date of the run")
    parser.add_argument("--summary", type=Path, default=SUMMARY, help="the file to read and write")
    args = parser.parse_args(argv)
    try:
        report = json.loads(args.report.read_text(encoding="utf-8"))
        previous = json.loads(args.summary.read_text(encoding="utf-8"))
        summary = summarize(report, previous, release_of(ROOT), oracle_of(ROOT), args.measured_by)
    except (OSError, ValueError, KeyError, SummaryError) as error:
        print(f"summary: {error}", file=sys.stderr)
        return 1
    args.summary.write_text(json.dumps(summary, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")
    print(f"summary: {summary['matrixEqual']} of {summary['matrixTotal']} units equal, "
          f"{summary['deliberate']} deliberate, written to {args.summary}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())

#!/usr/bin/env python3
"""Compare the crate tables of docs/adr/0006-crates.md with cargo metadata.

Exit 0 when they agree, 1 when they differ, and 2 when an input cannot be read.
"""

from __future__ import annotations

import argparse
import json
import re
import subprocess
import sys
from dataclasses import dataclass
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
RECORD = ROOT / "docs/adr/0006-crates.md"
LAYER_HEADER = "| Crate | Layer | Format links |"
PLANNED_HEADER = "| Crate | Plane | Inputs | Outputs | Allowed dependencies |"
ALLOWLIST_HEADER = "| From | To | Reason |"
NOT_DECIDED = "not decided"
RANK = {"0": 0, "1": 1, "2a": 2, "2b": 2, "3": 3, "4": 4, "5": 5}
FORMAT_LAYERS = {"2a", "2b"}
SPLIT_SUFFIXES = ("-core", "-cold")
NAME = re.compile(r"`([^`]+)`")


class InputError(Exception):
    pass


@dataclass(frozen=True)
class Row:
    layer: str
    format_links: frozenset[str]


@dataclass(frozen=True)
class Record:
    layers: dict[str, Row]
    planned: dict[str, frozenset[str] | None]
    allowlist: frozenset[tuple[str, str]]


def table(text: str, header: str, width: int) -> list[list[str]]:
    lines = text.splitlines()
    if header not in lines:
        raise InputError(f"no table with the header {header!r}")
    rows = []
    for line in lines[lines.index(header) + 2 :]:
        if not line.startswith("|"):
            break
        cells = [cell.strip() for cell in line.strip().strip("|").split("|")]
        if len(cells) != width:
            raise InputError(f"row {line!r} has {len(cells)} cells, not {width}")
        rows.append(cells)
    return rows


def one_name(cell: str) -> str:
    found = NAME.findall(cell)
    if len(found) != 1:
        raise InputError(f"cell {cell!r} must name one crate")
    return found[0]


def parse_record(text: str) -> Record:
    layers = {}
    for crate, layer, links in table(text, LAYER_HEADER, 3):
        name = one_name(crate)
        if layer not in RANK:
            raise InputError(f"{name}: unknown layer {layer!r}")
        layers[name] = Row(layer, frozenset(NAME.findall(links)))
    planned = {
        one_name(row[0]): None if row[4] == NOT_DECIDED else frozenset(NAME.findall(row[4]))
        for row in table(text, PLANNED_HEADER, 5)
    }
    allowlist = frozenset((one_name(row[0]), one_name(row[1])) for row in table(text, ALLOWLIST_HEADER, 3))
    return Record(layers, planned, allowlist)


def workspace_links(metadata: dict) -> dict[str, frozenset[str]]:
    crates = {package["name"] for package in metadata["packages"]}
    return {
        package["name"]: frozenset(
            dep["name"] for dep in package["dependencies"] if dep["name"] in crates and dep.get("kind") != "dev"
        )
        for package in metadata["packages"]
    }


def split_parent(crate: str, crates: set[str]) -> str | None:
    for suffix in SPLIT_SUFFIXES:
        base = crate.removesuffix(suffix)
        if base != crate and base.startswith("weavon-") and base in crates:
            return base
    return None


def check(record: Record, links: dict[str, frozenset[str]]) -> list[str]:
    crates = set(links)
    errors = [f"{crate}: crate folder with no row in the layer table" for crate in sorted(crates - record.layers.keys())]
    errors += [
        f"{crate}: row names no workspace crate and no planned crate"
        for crate in sorted(record.layers.keys() - crates - record.planned.keys())
    ]
    for crate, allowed in sorted(record.planned.items()):
        if crate not in crates:
            continue
        if allowed is None:
            errors.append(f"{crate}: the crate folder exists, so its allowed dependencies must be decided")
            continue
        errors += [f"{crate} -> {dep}: not an allowed dependency of this planned crate" for dep in sorted(links[crate] - allowed)]

    def family(crate: str) -> str:
        return split_parent(crate, crates) or crate

    used_allowlist = set()
    for crate in sorted(crates & record.layers.keys()):
        row = record.layers[crate]
        if row.format_links and row.layer != "2b":
            errors.append(f"{crate}: only a 2b crate has format links")
        found_links = set()
        for dep in sorted(links[crate]):
            if (crate, dep) in record.allowlist:
                used_allowlist.add((crate, dep))
                continue
            target = record.layers.get(dep)
            if target is None:
                continue
            owner = split_parent(dep, crates)
            if owner is not None and owner != crate:
                errors.append(f"{crate} -> {dep}: only {owner} can depend on its split crate {dep}")
            if RANK[target.layer] > RANK[row.layer]:
                errors.append(f"{crate} -> {dep}: goes up from layer {row.layer} to layer {target.layer}")
            elif row.layer in FORMAT_LAYERS and target.layer in FORMAT_LAYERS and family(dep) != family(crate):
                found_links.add(family(dep))
                if row.layer == "2a":
                    errors.append(f"{crate} -> {dep}: a 2a crate links to the format crate {family(dep)}")
                elif family(dep) not in row.format_links:
                    errors.append(f"{crate} -> {dep}: format link not in the fixed list of {crate}")
        errors += [
            f"{crate}: the fixed list names {link}, but {crate} has no link to it"
            for link in sorted(row.format_links - found_links)
        ]
    errors += [
        f"{source} -> {target}: allowlist entry with no such dependency"
        for source, target in sorted(record.allowlist - used_allowlist)
    ]
    return errors


def cargo_metadata() -> dict:
    result = subprocess.run(
        ["cargo", "metadata", "--format-version", "1", "--no-deps"],
        cwd=ROOT,
        capture_output=True,
        text=True,
        check=True,
    )
    return json.loads(result.stdout)


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--record", type=Path, default=RECORD, help="the crate record to read")
    parser.add_argument("--metadata", type=Path, help="read cargo metadata JSON from this file and do not run cargo")
    args = parser.parse_args(argv)
    try:
        record = parse_record(args.record.read_text(encoding="utf-8"))
        metadata = json.loads(args.metadata.read_text(encoding="utf-8")) if args.metadata else cargo_metadata()
        links = workspace_links(metadata)
    except (OSError, ValueError, KeyError, InputError, subprocess.CalledProcessError) as error:
        print(f"check_crates: {error}", file=sys.stderr)
        return 2
    errors = check(record, links)
    for error in errors:
        print(f"check_crates: {error}", file=sys.stderr)
    if errors:
        return 1
    for crate in sorted(record.planned.keys() - links.keys()):
        print(f"planned: {crate}")
    count = sum(len(deps) for deps in links.values())
    print(f"check_crates: {len(links)} crates and {count} links agree with {args.record.name}")
    return 0


if __name__ == "__main__":
    sys.exit(main())

#!/usr/bin/env python3
"""Measures how the work of the Org reader grows with the input size.

The script writes Org inputs of 5 sizes for each shape, reads each input with
the example `read_org` under `/usr/bin/time -l` (macOS), and prints the
instructions that the reader used. The machine load changes the time, but
it changes the instruction count very little, so the result is the same on a
busy machine.

The exponent column is log(work ratio) / log(byte ratio) between two sizes.
A reader that is linear in the input gives about 1.0. A reader that reads the
rest of the input again for each line gives about 2.0.

With two binaries, a base and a head, the script runs them in turn on each
input and prints the ratio of their instructions and whether their results
are equal. A result is the error text or a hash of the document tree.

Usage:
    cargo build -p weavon-org --example read_org
    python3 crates/weavon-org/tools/scaling.py generate DIR
    python3 crates/weavon-org/tools/scaling.py run DIR BIN [HEAD_BIN] [--check 1.3] [--shape NAME]
"""

from __future__ import annotations

import argparse
import math
import pathlib
import re
import subprocess
import sys
from collections.abc import Callable

RUNS = 5
SIZES = (250, 500, 1000, 2000, 4000)
DEEP_SIZES = (100, 200, 400, 800, 1600)


def deep_list(n: int) -> str:
    # The input of org_and_rst_deep_nested_lists_reject_fast_without_quadratic_scan
    # in crates/weavon/tests/v03_brutal_stress.rs. Line i has 2 * i spaces, so the
    # bytes grow with n * n.
    return "".join("  " * i + "- x\n" for i in range(n))


def bounded_nesting(n: int) -> str:
    return "".join("  " * i + "- x\n" for i in range(20)) * n


def footnotes(n: int) -> str:
    return "".join(f"x[fn:{i}]\n\n[fn:{i}] y\n\n\n" for i in range(n))


SHAPES: dict[str, Callable[[int], str]] = {
    "deep_list": deep_list,
    "bounded_nesting": bounded_nesting,
    "list_blocks": lambda n: "- a\n  #+begin_example\n x\n  #+end_example\n" * n,
    "grid_table": lambda n: "+---+\n| a |\n" * n + "+---+\n",
    "flat_list": lambda n: "- x\n" * n,
    "nested_lists": lambda n: "- a\n  - b\n    - c\n      1. d\n" * n,
    "list_paragraphs": lambda n: "- a\n\n  b\n" * n,
    "definitions": lambda n: "- term :: text\n" * n,
    "list_drawers": lambda n: "- item\n  :PROPERTIES:\n  :key: value\n  :END:\n" * n,
    "drawers": lambda n: ":NOTES:\ntext\n:END:\n" * n,
    "logbook": lambda n: "* h\n:LOGBOOK:\n- note\n:END:\n" * n,
    "pipe_table": lambda n: "| a | b |\n" * n,
    "list_tables": lambda n: "- a\n  | x | y |\n" * n,
    "src_blocks": lambda n: "#+begin_src python\nx = 1\n#+end_src\n" * n,
    "list_src_blocks": lambda n: "- a\n  #+begin_src sh\n  echo\n  #+end_src\n" * n,
    "list_keyword_blocks": lambda n: "- a\n  #+name: n\n  #+begin_quote\n  q\n  #+end_quote\n" * n,
    "list_open_blocks": lambda n: "- a\n  #+begin_example\n" * n,
    "open_blocks": lambda n: "#+begin_quote\n" * n,
    "long_paragraph": lambda n: "word word word word\n" * n,
    "paragraphs": lambda n: "text text\n\n" * n,
    "headings": lambda n: "* h\ntext\n" * n,
    "footnotes": footnotes,
}


def sizes(shape: str) -> tuple[int, ...]:
    return DEEP_SIZES if shape == "deep_list" else SIZES


def generate(directory: pathlib.Path) -> None:
    directory.mkdir(parents=True, exist_ok=True)
    (directory / "empty.org").write_text("")
    for shape, make in SHAPES.items():
        for size in sizes(shape):
            (directory / f"{shape}-{size}.org").write_text(make(size))


def count(binary: str, path: pathlib.Path) -> tuple[int, str]:
    """Returns the instructions of one run and its result line."""
    run = subprocess.run(
        ["/usr/bin/time", "-l", binary, str(path)],
        capture_output=True,
        text=True,
        check=True,
    )
    found = re.search(r"(\d+)\s+instructions retired", run.stderr)
    if found is None:
        sys.exit("/usr/bin/time -l printed no instruction count.")
    return int(found.group(1)), run.stdout.strip().split("\t", 2)[-1]


def fewest(binaries: list[str], path: pathlib.Path, runs: int) -> list[tuple[int, str]]:
    """Runs the binaries in turn on one input and keeps the fewest instructions of each."""
    best: list[tuple[int, str]] = []
    for turn in range(runs):
        for index, binary in enumerate(binaries):
            instructions, result = count(binary, path)
            if turn == 0:
                best.append((instructions, result))
            elif result != best[index][1]:
                sys.exit(f"{binary} gave two results for {path}.")
            else:
                best[index] = (min(instructions, best[index][0]), result)
    return best


def run(binaries: list[str], directory: pathlib.Path, runs: int, check: float | None, only: str | None) -> int:
    empty = [instructions for instructions, _ in fewest(binaries, directory / "empty.org", runs)]
    names = "\t".join(f"instructions_{index}\tper_byte_{index}\texponent_{index}" for index in range(len(binaries)))
    compare = "\tratio_1_to_0\tsame_result" if len(binaries) == 2 else ""
    print(f"shape\tsize\tbytes\t{names}{compare}\tresult", flush=True)
    worst = 0.0
    for shape in SHAPES:
        if only and shape != only:
            continue
        previous: list[int] = []
        previous_length = 0
        for size in sizes(shape):
            path = directory / f"{shape}-{size}.org"
            length = path.stat().st_size
            results = fewest(binaries, path, runs)
            work = [max(instructions - base, 1) for (instructions, _), base in zip(results, empty)]
            cells = []
            for index, value in enumerate(work):
                exponent = ""
                if previous:
                    growth = math.log(value / previous[index]) / math.log(length / previous_length)
                    exponent = f"{growth:.2f}"
                    if size == sizes(shape)[-1]:
                        worst = max(worst, growth)
                cells.append(f"{value}\t{value / length:.0f}\t{exponent}")
            if len(binaries) == 2:
                cells.append(f"{work[1] / work[0]:.3f}\t{results[0][1] == results[1][1]}")
            previous, previous_length = work, length
            print(f"{shape}\t{size}\t{length}\t" + "\t".join(cells) + f"\t{results[-1][1][:40]}", flush=True)
    if check is not None and worst > check:
        print(f"The largest exponent is {worst:.2f}, more than {check}.")
        return 1
    return 0


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    commands = parser.add_subparsers(dest="command", required=True)
    commands.add_parser("generate").add_argument("directory", type=pathlib.Path)
    measure = commands.add_parser("run")
    measure.add_argument("directory", type=pathlib.Path)
    measure.add_argument("binaries", nargs="+", help="one binary, or a base and a head to compare")
    measure.add_argument("--runs", type=int, default=RUNS, help="runs of each binary on each input")
    measure.add_argument("--check", type=float, help="fail when the last exponent of a shape is larger")
    measure.add_argument("--shape", help="measure only this shape")
    args = parser.parse_args()
    if args.command == "generate":
        generate(args.directory)
        return 0
    return run(args.binaries, args.directory, args.runs, args.check, args.shape)


if __name__ == "__main__":
    sys.exit(main())

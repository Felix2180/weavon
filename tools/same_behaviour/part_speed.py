"""Part `speed` checks that no benchmark of `tools/bench/run.py` gets a verdict in `BAD_VERDICTS` on the head."""

import sys
import tempfile
from pathlib import Path

from part_size import build_dist
from sides import REPO, load_module

NAME = "speed"
WARMUPS = 2
RUNS = 10
BENCHMARKS = REPO / "benchmarks" / "benchmarks.toml"
BAD_VERDICTS = ("slower", "lost-support", "error")


def compare_programs(base_program, head_program, benchmarks_file=BENCHMARKS, runs=RUNS, warmups=WARMUPS):
    bench = load_module("same_behaviour_bench", REPO / "tools" / "bench" / "run.py")
    benchmarks = bench.select(bench.load_benchmarks(str(benchmarks_file)), "")
    programs = {"program": str(head_program), "reference": str(base_program)}
    with tempfile.TemporaryDirectory(prefix="bench-") as scratch:
        warm = bench.Measurement(programs, benchmarks, Path(scratch), 60.0)
        warm.run_rounds(benchmarks, warmups)
        measurement = bench.Measurement(programs, benchmarks, Path(scratch), 60.0)
        rows, _ = bench.measure_and_compare(measurement, benchmarks, runs, runs, bench.ALPHA)
        measurement.finish()
    for row in rows:
        if row["verdict"] == "inconclusive":
            print(f"speed: {row['name']} is inconclusive after {runs} runs", file=sys.stderr)
    return [
        f"speed: {row['name']} is {row['verdict']}"
        + (f" (ratio {row['ratio']:.2f}, bounds {row['ratio_lower']:.2f} to {row['ratio_upper']:.2f})" if "ratio" in row else "")
        for row in rows
        if row["verdict"] in BAD_VERDICTS
    ]


def run(sides, crates):
    base = build_dist(sides.base)
    head = build_dist(sides.head)
    return compare_programs(base, head)

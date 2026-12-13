#!/usr/bin/env python3
"""Records samply profiles for a result of speed_probe.py and writes a separate profile file.

A profile counts stack samples. It is not a timing. The profiled binary keeps
its symbols, samply slows each run, and the counts depend on the sampling rate.
So the profile file has its own `kind`, says `"timed": false`, and never goes
into a timing result.

The tool profiles the start path and the `PROFILED_WORKLOADS` conversions with
the lowest speedup in the timing result. For each, it keeps the `TOP_FUNCTIONS`
leaf functions with the most samples. It reads the profile format of samply 0.13.1 (`fxprof-processed-profile`
0.8) and its `--unstable-presymbolicate` symbol file.

Usage:
    python3 tools/bench/speed_profile.py --result RESULT --weavon WEAVON_WITH_SYMBOLS \\
        --samply SAMPLY --dir PROFILES --out PROFILES/p-profile-<commit>-<platform>.json
"""

from __future__ import annotations

import argparse
import collections
import datetime
import gzip
import json
import os
import pathlib
import platform
import subprocess
import sys

BENCH_DIR = pathlib.Path(__file__).resolve().parent
ROOT = BENCH_DIR.parents[1]
if str(BENCH_DIR) not in sys.path:
    sys.path.insert(0, str(BENCH_DIR))

import pdf_engines  # noqa: E402
import speed_probe  # noqa: E402
import suite as bench_suite  # noqa: E402
from speed_probe import ProbeError  # noqa: E402

PROFILE_KIND = "weavon-speed-profile"
PROFILE_SCHEMA = 1
SAMPLY_VERSION = "0.13.1"
TOP_FUNCTIONS = 20
PROFILED_WORKLOADS = 3
SELECTION = f"cold-start and the {PROFILED_WORKLOADS} conversions with the lowest speedup in the timing result"


def profiling_blocker(system: str, *, paranoid: str | None, euid: int | None, is_admin: bool | None) -> str | None:
    """Say why samply cannot record on this machine, with the fix, or return None."""
    if system == "Linux" and euid != 0:
        try:
            level = int((paranoid or "").strip())
        except ValueError:
            level = None
        if level is None or level > 1:
            shown = "unreadable" if level is None else level
            return (
                f"samply cannot record here, because /proc/sys/kernel/perf_event_paranoid is {shown} and samply "
                "needs 1 or lower for a user that is not root. On a machine that you control, run "
                "`echo 1 | sudo tee /proc/sys/kernel/perf_event_paranoid`. The setting resets at reboot. In the "
                "Speed probe workflow, set the input linux_perf_access to true. The timing result does not need this."
            )
    if system == "Windows" and not is_admin:
        return (
            "samply cannot record here, because on Windows it records ETW (Event Tracing for Windows) events "
            "through an elevated helper and needs an administrator account. Run this command from an elevated "
            "shell. GitHub-hosted Windows runners run as administrator. The timing result does not need this."
        )
    return None


def current_blocker() -> str | None:
    system = platform.system()
    paranoid = None
    if system == "Linux":
        try:
            paranoid = pathlib.Path("/proc/sys/kernel/perf_event_paranoid").read_text(encoding="ascii")
        except OSError:
            paranoid = None
    is_admin = None
    if system == "Windows":
        import ctypes

        is_admin = bool(ctypes.windll.shell32.IsUserAnAdmin())  # type: ignore[attr-defined]
    euid = os.geteuid() if hasattr(os, "geteuid") else None
    return profiling_blocker(system, paranoid=paranoid, euid=euid, is_admin=is_admin)


def samply_argv(samply: pathlib.Path, out: pathlib.Path, rate: int, iterations: int, command: list[str]) -> list[str]:
    return [
        str(samply),
        "record",
        "--save-only",
        "--unstable-presymbolicate",
        "--rate",
        str(rate),
        "--iteration-count",
        str(iterations),
        "--output",
        str(out),
        "--",
        *command,
    ]


def sidecar_path(profile_path: pathlib.Path) -> pathlib.Path:
    """samply writes the symbol file at `output.with_extension("syms.json")`: `a.json.gz` gives `a.json.syms.json`."""
    return profile_path.with_suffix(".syms.json")


def load_json(path: pathlib.Path) -> object:
    raw = path.read_bytes()
    if raw[:2] == b"\x1f\x8b":
        raw = gzip.decompress(raw)
    return json.loads(raw)


class SymbolTable:
    """The `.syms.json` file of `samply record --unstable-presymbolicate`.

    Each library lists `known_addresses`, pairs of a relative address of a
    frame and an index into its `symbol_table`, whose `symbol` indexes the
    shared `string_table`.
    """

    def __init__(self, syms: object) -> None:
        if not isinstance(syms, dict) or not isinstance(syms.get("string_table"), list) or not isinstance(syms.get("data"), list):
            raise ProbeError("the samply symbol file has no string_table list and data list")
        strings = syms["string_table"]
        self._names: dict[str, dict[int, str]] = {}
        try:
            for lib in syms["data"]:
                table = lib["symbol_table"]
                self._names[lib["debug_name"]] = {
                    rva: strings[table[index]["symbol"]] for rva, index in lib["known_addresses"]
                }
        except (KeyError, IndexError, TypeError, ValueError) as err:
            raise ProbeError(f"the samply symbol file does not have the format of samply {SAMPLY_VERSION} ({err!r})") from err

    def lookup(self, lib: str, address: int) -> str | None:
        return self._names.get(lib, {}).get(address)


def leaf_samples(profile: object, symbols: SymbolTable) -> collections.Counter:
    """Count the samples of each leaf function over all threads of a processed samply profile."""
    if not isinstance(profile, dict) or not isinstance(profile.get("threads"), list):
        raise ProbeError("the samply profile has no threads list")
    libs = profile.get("libs") or []
    counts: collections.Counter = collections.Counter()
    try:
        for thread in profile["threads"]:
            samples = thread["samples"]
            if samples.get("weightType", "samples") != "samples":
                raise ProbeError(f"the samply profile has sample weights of type {samples['weightType']!r}, not samples")
            stacks = samples["stack"]
            weights = samples.get("weight") or [1] * len(stacks)
            stack_frame = thread["stackTable"]["frame"]
            frames = thread["frameTable"]
            funcs = thread["funcTable"]
            resource_lib = thread["resourceTable"]["lib"]
            strings = thread["stringArray"]
            for stack, weight in zip(stacks, weights):
                if stack is None:
                    continue
                frame = stack_frame[stack]
                func = frames["func"][frame]
                resource = funcs["resource"][func]
                address = frames["address"][frame]
                name = None
                if resource >= 0 and address >= 0:
                    name = symbols.lookup(libs[resource_lib[resource]]["debugName"], address)
                counts[name or strings[funcs["name"][func]]] += weight
    except (KeyError, IndexError, TypeError, AttributeError) as err:
        raise ProbeError(f"the samply profile does not have the format of samply {SAMPLY_VERSION} ({err!r})") from err
    return counts


def top_functions(counts: collections.Counter, limit: int = TOP_FUNCTIONS) -> list[dict]:
    total = sum(counts.values())
    return [
        {"function": name, "samples": samples, "share": round(samples / total, 4)}
        for name, samples in counts.most_common(limit)
    ]


def profile_targets(workloads: list[dict], count: int = PROFILED_WORKLOADS) -> list[str]:
    """The start path, then the `count` conversions with the lowest speedup over Pandoc."""
    conversions = sorted(
        (w for w in workloads if w["suite"] == "conversion"),
        key=lambda w: w["comparison"]["speedup_median"],
    )
    return ["cold-start", *(w["id"] for w in conversions[:count])]


def record_profiles(
    result: dict,
    *,
    samply: pathlib.Path,
    weavon: pathlib.Path,
    root: pathlib.Path,
    out_dir: pathlib.Path,
    rate: int,
    start_iterations: int,
    workload_iterations: int,
    env: dict[str, str],
) -> dict:
    by_id = {w["id"]: w for w in result["workloads"]}
    targets = []
    for wl_id in profile_targets(result["workloads"]):
        workload = by_id[wl_id]
        command = workload["tools"]["weavon"]["command"]
        argv = speed_probe.actual_argv(command, weavon, root, (workload.get("input") or {}).get("path"))
        iterations = start_iterations if wl_id == "cold-start" else workload_iterations
        path = out_dir / f"{wl_id}.json.gz"
        proc = subprocess.run(
            samply_argv(samply, path, rate, iterations, argv), env=env, capture_output=True, text=True, check=False
        )
        if proc.returncode != 0:
            raise ProbeError(f"samply exits with code {proc.returncode} on {wl_id}: {proc.stderr.strip()[-1000:]}")
        sidecar = sidecar_path(path)
        if not sidecar.is_file():
            raise ProbeError(f"samply wrote no symbol file {sidecar.name} next to {path.name}")
        counts = leaf_samples(load_json(path), SymbolTable(load_json(sidecar)))
        if not counts:
            raise ProbeError(f"samply recorded no sample of {wl_id}")
        targets.append(
            {
                "workload": wl_id,
                "command": command,
                "iterations": iterations,
                "samples": sum(counts.values()),
                "functions": top_functions(counts),
            }
        )
    return {
        "schema_version": PROFILE_SCHEMA,
        "kind": PROFILE_KIND,
        "timed": False,
        "measured_utc": datetime.datetime.now(datetime.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ"),
        "platform_id": result["platform_id"],
        "weavon": {
            "commit": result["weavon"]["commit"],
            "short_commit": result["weavon"]["short_commit"],
            "timed_binary_sha256": result["weavon"]["binary_sha256"],
            "profiled_binary_sha256": bench_suite.bench_run.file_sha256(weavon),
        },
        "samply": {
            "version": SAMPLY_VERSION,
            "rate_hz": rate,
            "samples": "on-CPU only" if platform.system() == "Linux" else "on-CPU and off-CPU",
        },
        "selection": SELECTION,
        "targets": targets,
    }


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--result", required=True, type=pathlib.Path, help="a result file of speed_probe.py run")
    parser.add_argument("--weavon", required=True, help="a weavon binary with symbols, built from the same commit")
    parser.add_argument("--samply", help=f"the samply {SAMPLY_VERSION} binary")
    parser.add_argument("--source", type=pathlib.Path, default=ROOT, help="the checkout of the measured commit")
    parser.add_argument("--dir", required=True, type=pathlib.Path, help="folder for the samply profiles")
    parser.add_argument("--out", required=True, type=pathlib.Path, help="the profile file to write")
    parser.add_argument("--rate", type=int, default=4000, help="samples per second")
    parser.add_argument("--start-iterations", type=int, default=250)
    parser.add_argument("--workload-iterations", type=int, default=10)
    args = parser.parse_args(argv)

    weavon = pdf_engines.find_executable(args.weavon, [], "weavon")
    samply = speed_probe._executable(parser, args.samply, "samply")
    try:
        speed_probe.require_version(samply, "samply", SAMPLY_VERSION)
        blocker = current_blocker()
        if blocker:
            raise ProbeError(blocker)
        result = json.loads(args.result.read_text(encoding="utf-8"))
        errors = speed_probe.validate_probe(result) if isinstance(result, dict) else ["not a JSON object"]
        if errors:
            raise ProbeError(f"{args.result} is not a valid speed_probe.py result ({errors[0]})")
        args.dir.mkdir(parents=True, exist_ok=True)
        profile = record_profiles(
            result,
            samply=samply,
            weavon=weavon,
            root=args.source.resolve(),
            out_dir=args.dir,
            rate=args.rate,
            start_iterations=args.start_iterations,
            workload_iterations=args.workload_iterations,
            env=bench_suite.clean_env([weavon.parent]),
        )
    except (RuntimeError, OSError, ValueError) as err:
        print(f"speed_profile: {err}", file=sys.stderr)
        return 1
    args.out.parent.mkdir(parents=True, exist_ok=True)
    args.out.write_text(json.dumps(profile, indent=2) + "\n", encoding="utf-8")
    print(f"[speed-profile] wrote {args.out}", file=sys.stderr)
    return 0


if __name__ == "__main__":
    sys.exit(main())

#!/usr/bin/env python3
"""Binary size ledger and Mach-O section breakdown for Weavon dist builds.

Measures the exact stripped binary size (with Apple Silicon 16 KiB ad-hoc
codesign when on macOS ARM64), Mach-O segment/section sizes via `size -m`,
and optional per-crate symbol totals from a linker map (`-Wl,-map,FILE`).

`--probe STEP` builds the dist binary without and with one size step of
`dist_build.SIZE_STEPS` and prints the bytes that the step saves.
"""

from __future__ import annotations

import argparse
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
from collections import defaultdict
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path[:0] = [str(ROOT / "tools/measure"), str(ROOT / "tools")]
import dist_build  # noqa: E402
import paths as repo_paths  # noqa: E402

# Stripped dist release binary sizes (bytes) and +3% regression gates.
TARGET_BASELINES: dict[str, int] = {
    "aarch64-apple-darwin": 8_995_752,
    "x86_64-apple-darwin": 11_821_952,
    "aarch64-unknown-linux-gnu": 9_195_640,
    "aarch64-unknown-linux-musl": 9_076_176,
    "x86_64-unknown-linux-gnu": 12_590_264,
    "x86_64-unknown-linux-musl": 11_821_032,
    "x86_64-pc-windows-msvc": 12_153_856,
}
TARGET_GATES: dict[str, int] = {
    target: int(round(size * 1.03)) for target, size in TARGET_BASELINES.items()
}

SECTION_RE = re.compile(r"^\s*Section\s+(\S+):\s+(\d+)")
SEGMENT_RE = re.compile(r"^Segment\s+(\S+):\s+(\d+)")
MAP_SYM_RE = re.compile(r"^0x[0-9a-fA-F]+\s+0x([0-9a-fA-F]+)\s+\[\s*\d+\]\s+(.+)$")


def parse_macho_sections(binary: Path) -> tuple[dict[str, int], dict[str, int]]:
    """Returns (segments, sections) byte maps from `size -m`."""
    proc = subprocess.run(
        ["size", "-m", str(binary)],
        check=False,
        capture_output=True,
        text=True,
    )
    if proc.returncode != 0:
        return {}, {}
    segments: dict[str, int] = {}
    sections: dict[str, int] = {}
    cur_seg = ""
    for line in proc.stdout.splitlines():
        m_seg = SEGMENT_RE.match(line)
        if m_seg:
            cur_seg = m_seg.group(1).rstrip(":")
            segments[cur_seg] = int(m_seg.group(2))
            continue
        m_sec = SECTION_RE.match(line)
        if m_sec and cur_seg:
            sec = m_sec.group(1).rstrip(":")
            sections[f"{cur_seg},{sec}"] = int(m_sec.group(2))
    return segments, sections


def stripped_codesigned_size(binary: Path) -> int:
    """Measures stripped size (and 16 KiB codesign on macOS) on a temp copy."""
    with tempfile.TemporaryDirectory(prefix="weavon-size-") as tmp:
        copy = Path(tmp) / binary.name
        shutil.copy2(binary, copy)
        if sys.platform != "win32" and shutil.which("strip"):
            subprocess.run(["strip", str(copy)], check=False, capture_output=True)
        if sys.platform == "darwin" and shutil.which("codesign"):
            subprocess.run(
                ["codesign", "-s", "-", "-f", str(copy)],
                check=False,
                capture_output=True,
            )
        return copy.stat().st_size


def parse_ld_map(map_path: Path) -> dict[str, int]:
    """Aggregates symbol bytes by crate prefix from a macOS ld64 `-map` file."""
    totals: dict[str, int] = defaultdict(int)
    in_symbols = False
    for line in map_path.read_text(errors="replace").splitlines():
        if line.startswith("# Symbols:"):
            in_symbols = True
            continue
        if not in_symbols:
            continue
        if line.startswith("# Dead Stripped Symbols:"):
            break
        m = MAP_SYM_RE.match(line)
        if not m:
            continue
        size = int(m.group(1), 16)
        sym = m.group(2).strip()
        crate = classify_symbol(sym)
        totals[crate] += size
    return dict(sorted(totals.items(), key=lambda kv: -kv[1]))


def classify_symbol(sym: str) -> str:
    """Extracts a rough crate or subsystem bucket from a mangled/raw symbol."""
    s = sym.lstrip("_")
    # Rust v0 mangling: _RNv... or legacy _ZN...
    if s.startswith("ZN"):
        parts = re.findall(r"(\d+)([A-Za-z_][A-Za-z0-9_$]*)", s[2:])
        for length_s, ident in parts:
            n = int(length_s)
            name = ident[:n]
            if name in ("core", "alloc", "std", "hashbrown", "gimli", "object", "zlib_rs"):
                return name
            if name.startswith("weavon"):
                return name
            return name
    if s.startswith("R"):
        m = re.search(r"(weavon_[a-z0-9_]+|weavon|core|alloc|std|hashbrown|zlib_rs|mlua|zip|serde_json)", s)
        if m:
            return m.group(1)
    if s.startswith(("lua", "lpeg", "lp_", "mlua")):
        return "lua_c_and_lpeg"
    if "weavon" in s:
        m = re.search(r"(weavon_[a-z0-9_]+|weavon)", s)
        if m:
            return m.group(1)
    return "other"


def probe(step: str, target: str | None, as_json: bool) -> int:
    """Builds the dist binary without and with `step`. Exit 1 when the step saves no byte."""
    triple = target or dist_build.host_triple() or ""
    if step not in {s.name for s in dist_build.steps_for(triple)}:
        print(f"error: the size step {step} does not apply to {triple or 'an unknown host'}", file=sys.stderr)
        return 2
    binary = repo_paths.cargo_target_dir(root=ROOT) / (target or "") / "dist" / "weavon"
    sizes: dict[str, int] = {}
    for variant, without in (("without", step), ("with", None)):
        env = {**os.environ, **dist_build.build_env(ROOT, triple, os.environ, without=without)}
        if subprocess.run(dist_build.cargo_command(target), cwd=ROOT, env=env).returncode != 0:
            print(f"error: the dist build {variant} {step} failed", file=sys.stderr)
            return 2
        sizes[variant] = stripped_codesigned_size(binary)
    saved = sizes["without"] - sizes["with"]
    if as_json:
        print(json.dumps({"probe": step, "target": triple, "without_bytes": sizes["without"],
                          "with_bytes": sizes["with"], "saved_bytes": saved}, indent=2, sort_keys=True))
    else:
        print(f"probe {step} on {triple}: {sizes['without']:,} B without, {sizes['with']:,} B with, "
              f"{saved:,} B saved ({saved / sizes['without']:.2%})")
    return 0 if saved > 0 else 1


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path, nargs="?", help="Path to the built weavon binary")
    parser.add_argument(
        "--probe",
        metavar="STEP",
        choices=[step.name for step in dist_build.SIZE_STEPS],
        help="Build the dist binary for --target (default the host) without and with the size step STEP and print the bytes it saves",
    )
    parser.add_argument("--map", type=Path, help="Optional ld64 -Wl,-map file")
    parser.add_argument("--gate", type=int, help="Fail if stripped size exceeds BYTES")
    parser.add_argument(
        "--target",
        choices=sorted(TARGET_GATES),
        help="Use the recorded v0.3.0 binary size gate for TARGET",
    )
    parser.add_argument("--json", action="store_true", help="Emit JSON output")
    parser.add_argument("--tsv", type=Path, help="Write per-crate TSV ledger when --map is given")
    args = parser.parse_args()
    if args.probe:
        return probe(args.probe, args.target, args.json)
    if args.binary is None:
        parser.error("the binary is required without --probe")

    gate_bytes = args.gate if args.gate is not None else (TARGET_GATES[args.target] if args.target else None)

    if not args.binary.is_file():
        print(f"error: binary not found: {args.binary}", file=sys.stderr)
        return 2

    raw_bytes = args.binary.stat().st_size
    stripped_bytes = stripped_codesigned_size(args.binary)
    segments, sections = parse_macho_sections(args.binary)
    crates = parse_ld_map(args.map) if args.map and args.map.is_file() else {}

    if args.tsv and crates:
        lines = ["crate\tbytes"] + [f"{k}\t{v}" for k, v in crates.items()]
        args.tsv.write_text("\n".join(lines) + "\n")

    report = {
        "binary": str(args.binary),
        "raw_bytes": raw_bytes,
        "stripped_bytes": stripped_bytes,
        "stripped_mb": round(stripped_bytes / 1_000_000, 3),
        "stripped_mib": round(stripped_bytes / (1024 * 1024), 3),
        "segments": segments,
        "sections": sections,
        "top_crates": dict(list(crates.items())[:30]),
    }

    if args.json:
        print(json.dumps(report, indent=2, sort_keys=True))
    else:
        print(f"Binary:          {args.binary}")
        print(f"Raw size:        {raw_bytes:,} B ({raw_bytes / 1_000_000:.3f} MB)")
        print(
            f"Stripped size:   {stripped_bytes:,} B "
            f"({stripped_bytes / 1_000_000:.3f} MB / {stripped_bytes / (1024 * 1024):.3f} MiB)"
        )
        for key in ("__TEXT,__text", "__TEXT,__const", "__TEXT,__cstring", "__DATA_CONST,__const", "__DATA,__data"):
            if key in sections:
                print(f"  {key:22s} {sections[key]:>10,} B")
        if crates:
            print("\nTop crates from linker map:")
            for k, v in list(crates.items())[:20]:
                print(f"  {k:28s} {v:>10,} B")

    if gate_bytes is not None and stripped_bytes > gate_bytes:
        over = stripped_bytes - gate_bytes
        print(
            f"FAIL: stripped size {stripped_bytes:,} B exceeds gate {gate_bytes:,} B (+{over:,} B)",
            file=sys.stderr,
        )
        return 1
    if gate_bytes is not None:
        margin = gate_bytes - stripped_bytes
        print(f"PASS: stripped size {stripped_bytes:,} B is within gate {gate_bytes:,} B (-{margin:,} B margin)")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())

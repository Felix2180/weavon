"""The measured facts of the Weavon website.

Each number here comes from a receipt in the repository:

- `spec/capabilities.json`, `spec/corpus.json` and `spec/pandoc-testsuite.json`
  (read at build time by `build_site.py`),
- `docs/SERVER.md` and `docs/ISSUES.md` (server matrix),
- `crates/weavon-lua/MODULES.md` (Lua API names) and
  `spec/inventory/highlight-languages.json` (highlighting), which
  `build_site.py` checks against `LUA` and `HIGHLIGHT_LANGUAGES`,
- `docs/BENCHMARKS.md` (all benchmark tables and raw release JSON),
- `README.md` (install, features, differences from Pandoc),
- the quiet Apple M1 run for v0.3.0 on 2026-12-07 (`WALL_ROWS`, `COLD_START`,
  `BINARY_SIZES`, `WASM_BUNDLES`, `PDF_ENGINES_*`), which ran the stripped
  `dist` Weavon v0.3.0 binary against Pandoc 3.14,
- the quiet Apple Silicon run for v0.2.0 on 2026-12-04 (`COMPETITOR_*`,
  `V010_WALL_BY_SLUG`), which ran Weavon v0.2.0 alongside Weavon v0.1.0,
  Carta 0.0.16, ferrodoc 1.0.1, and Pandoc 3.13. Weavon v0.3.0 was not part
  of that run, so its rows keep their own version labels.

`tools/measure/test_site_seo.py` checks the release rows against the raw
data in `benchmarks/results/0.1.0-macos-arm64.json` and verifies every site
table and claim against this module.
"""

from __future__ import annotations

import json
import re
import tomllib
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]

SITE_URL = "https://weavon.org"
ORIGIN = f"{SITE_URL}/"
REPO_URL = "https://github.com/weavon/weavon"
IDEAS_URL = f"{REPO_URL}/discussions/new?category=ideas"
ISSUES_URL = f"{REPO_URL}/issues"

# Deterministic pinned commit recorded in generated JSON so `build_site.py --check`
# stays reproducible across commits and CI runners. It names the site source,
# not the build that the benchmarks measured.
SITE_COMMIT = "97ca2ee"
SITE_DATE = "2026-12-07"

DYNAMIC_LIBS_MACOS = ("/usr/lib/libSystem.B.dylib",)

UNRECORDED_RUN_STATE = "unrecorded run, replace"

RESULT_FILES = {
    "wall": "benchmarks/results/0.3.0-wall-macos-arm64.json",
    "wasm": "benchmarks/results/0.3.0-wasm.json",
    "release_assets": "benchmarks/results/0.3.0-release-assets.json",
    "conformance_summary": "spec/conformance-summary.json",
    "server_summary": "spec/server-summary.json",
}

_LUA_VALID_STATES = frozenset({"equal", "different", "absent"})
_LUA_SUMMARY_RE = re.compile(
    r"^Names of Pandoc:\s*(\d+)\.\s*Equal\s+(\d+),\s*different\s+(\d+),\s*absent\s+(\d+)\.\s*$",
    re.MULTILINE,
)
_SERVER_LINE_RE = re.compile(
    r"In the full server matrix recorded for (v\d+\.\d+\.\d+), "
    r"([\d,]+) of ([\d,]+) units match (Pandoc \d+\.\d+) \(([0-9.]+)%\), "
    r"(?:and the other (\d+) units are deliberate differences.*?, )?"
    r"with (\d+) of (\d+) parity groups equal over both HTTP and CGI "
    r"and (\d+) of (\d+) contract cases passing\."
)


def parse_distinct_json_list(path: Path, label: str) -> list[str]:
    """Reads a JSON list of distinct non-empty strings."""
    data = json.loads(path.read_text(encoding="utf-8"))
    if not isinstance(data, list) or not data:
        raise ValueError(f"{label} ({path}) must be a non-empty JSON list")
    seen: set[str] = set()
    items: list[str] = []
    for index, item in enumerate(data):
        if not isinstance(item, str) or not item.strip():
            raise ValueError(f"{label} ({path}) item {index} must be a non-empty string")
        if item in seen:
            raise ValueError(f"{label} ({path}) contains duplicate entry {item!r}")
        seen.add(item)
        items.append(item)
    return items


def parse_lua_modules(path: Path) -> dict[str, int]:
    """Strictly parses and validates every table row in `crates/weavon-lua/MODULES.md`."""
    text = re.sub(r"<!--.*?-->", "", path.read_text(encoding="utf-8"), flags=re.S)
    lines = text.splitlines()
    header_idx: int | None = None
    for idx, line in enumerate(lines):
        cells = [cell.strip() for cell in line.strip().strip("|").split("|")] if line.strip().startswith("|") else []
        if len(cells) == 2 and cells == ["name", "state"]:
            header_idx = idx
            break
    if header_idx is None or header_idx + 1 >= len(lines):
        raise ValueError(f"{path}: missing '| name | state |' table header")

    sep_line = lines[header_idx + 1].strip()
    if not (sep_line.startswith("|") and sep_line.endswith("|")):
        raise ValueError(f"{path}:{header_idx + 2}: missing Markdown table separator row")
    sep_cells = [cell.strip() for cell in sep_line[1:-1].split("|")]
    if len(sep_cells) != 2 or not all(re.fullmatch(r":?-{3,}:?", cell) for cell in sep_cells):
        raise ValueError(f"{path}:{header_idx + 2}: invalid Markdown table separator row {sep_line!r}")

    rows: dict[str, str] = {}
    in_table = True
    for line_no, raw in enumerate(lines[header_idx + 2 :], start=header_idx + 3):
        stripped = raw.strip()
        if not stripped:
            in_table = False
            continue
        if not in_table:
            if stripped.startswith("|"):
                raise ValueError(f"{path}:{line_no}: unexpected table row after end of Lua table")
            continue
        if not (stripped.startswith("|") and stripped.endswith("|")):
            raise ValueError(f"{path}:{line_no}: malformed Lua table row {raw!r}")
        cells = [cell.strip() for cell in stripped[1:-1].split("|")]
        if len(cells) != 2:
            raise ValueError(f"{path}:{line_no}: expected 2 columns in Lua table row, got {len(cells)}: {raw!r}")
        name_match = re.fullmatch(r"`([^`]+)`", cells[0])
        if not name_match or not name_match.group(1).strip():
            raise ValueError(f"{path}:{line_no}: Lua name cell must be backtick-wrapped, got {cells[0]!r}")
        name = name_match.group(1)
        state = cells[1]
        if state not in _LUA_VALID_STATES:
            raise ValueError(
                f"{path}:{line_no}: invalid Lua state {state!r} for {name!r} "
                f"(expected one of {sorted(_LUA_VALID_STATES)})"
            )
        if name in rows:
            raise ValueError(f"{path}:{line_no}: duplicate Lua API name {name!r}")
        rows[name] = state

    if not rows:
        raise ValueError(f"{path}: Lua interface table has no rows")

    equal = sum(1 for state in rows.values() if state == "equal")
    different = sum(1 for state in rows.values() if state == "different")
    absent = sum(1 for state in rows.values() if state == "absent")
    total = len(rows)

    summary = _LUA_SUMMARY_RE.search(text)
    if summary:
        s_total, s_equal, s_diff, s_absent = (int(summary.group(i)) for i in range(1, 5))
        if (s_total, s_equal, s_diff, s_absent) != (total, equal, different, absent):
            raise ValueError(
                f"{path}: summary line ({s_total} total, {s_equal} equal, {s_diff} different, {s_absent} absent) "
                f"disagrees with table rows ({total} total, {equal} equal, {different} different, {absent} absent)"
            )

    return {"equal": equal, "total": total}


def _is_suite_v2(data: dict) -> bool:
    return data.get("kind") == "weavon-benchmark-result" and int(data.get("schema_version", 0)) == 2


def _suite_v2_measured_by(data: dict, path: Path) -> str:
    measured_utc = str(data.get("measured_utc", "")).strip()
    if not measured_utc:
        raise ValueError(f"{path}: schema v2 benchmark result missing measured_utc")
    commit = str((data.get("weavon") or {}).get("short_commit") or "").strip()
    cmd = str((data.get("settings") or {}).get("command") or "tools/bench/suite.py").strip()
    suffix = f", commit {commit}" if commit else ""
    return f"{cmd} ({measured_utc}{suffix})"


def load_result_json(path: Path, label: str) -> dict:
    """Loads a required JSON result file and validates its `measured_by` field (or suite v2 metadata)."""
    if not path.is_file():
        raise ValueError(f"missing required result file for {label}: {path}")
    data = json.loads(path.read_text(encoding="utf-8"))
    if not isinstance(data, dict):
        raise ValueError(f"{label} ({path}) must be a JSON object")
    if _is_suite_v2(data):
        data = dict(data)
        data.setdefault("measured_by", _suite_v2_measured_by(data, path))
        return data
    measured_by = data.get("measured_by")
    if not isinstance(measured_by, str) or not measured_by.strip():
        raise ValueError(f"{label} ({path}) is missing a non-empty 'measured_by' field")
    return data


def _parse_wall_result(wall_doc: dict, path: Path) -> tuple[list[tuple[str, float, float, float, float]], list[str], dict, dict, list[tuple[str, str, int]]]:
    """Parses wall-clock, cold-start, and binary-size data from legacy or bench/result-files schema v2 JSON."""
    if _is_suite_v2(wall_doc):
        workloads = wall_doc.get("workloads")
        if not isinstance(workloads, list) or not workloads:
            raise ValueError(f"{path}: schema v2 result missing non-empty workloads list")
        conv = [w for w in workloads if isinstance(w, dict) and w.get("suite") == "conversion"]
        if not conv:
            raise ValueError(f"{path}: schema v2 result has no conversion workloads")
        wall_rows: list[tuple[str, float, float, float, float]] = []
        wall_slugs: list[str] = []
        for w in conv:
            tools = w.get("tools") or {}
            weavon = tools.get("weavon") or {}
            pandoc = tools.get("pandoc") or {}
            wall_rows.append(
                (
                    str(w["label"]),
                    float(weavon["median_ms"]),
                    float(pandoc["median_ms"]),
                    float(weavon["peak_memory_mib"]),
                    float(pandoc["peak_memory_mib"]),
                )
            )
            wall_slugs.append(str(w["id"]))
        cold = next((w for w in workloads if isinstance(w, dict) and w.get("suite") == "cold-start"), None)
        if cold is None:
            raise ValueError(f"{path}: schema v2 result missing cold-start workload")
        ct = cold["tools"]
        cold_start = {
            "weavonMs": float(ct["weavon"]["median_ms"]),
            "weavonRssMiB": float(ct["weavon"]["peak_memory_mib"]),
            "pandocMs": float(ct["pandoc"]["median_ms"]),
            "pandocRssMiB": float(ct["pandoc"]["peak_memory_mib"]),
        }
        weavon_meta = wall_doc.get("weavon") or {}
        pandoc_meta = (wall_doc.get("tools") or {}).get("pandoc") or {}
        weavon_ver = str(weavon_meta.get("version") or "").lstrip("v")
        pandoc_ver = str(pandoc_meta.get("version") or "3.14")
        binary_sizes: list[tuple[str, str, int]] = []
        if "binary_bytes" in weavon_meta:
            binary_sizes.append(("weavon", f"Weavon v{weavon_ver} (dist, stripped ARM64)", int(weavon_meta["binary_bytes"])))
        if "binary_bytes" in pandoc_meta:
            binary_sizes.append(("pandoc", f"Pandoc {pandoc_ver} release binary", int(pandoc_meta["binary_bytes"])))
        if not binary_sizes:
            raise ValueError(f"{path}: schema v2 result missing weavon.binary_bytes")
        settings = wall_doc.get("settings") or {}
        machine = wall_doc.get("machine") or {}
        wall_method = {
            "date": str(wall_doc.get("measured_utc", ""))[:10],
            "machine": str(machine.get("cpu") or wall_doc.get("platform_id") or "recorded"),
            "runs": int(settings.get("conversion_runs", 10)),
            "warmup": int(settings.get("conversion_warmup", 2)),
            "inputSize": "1 MB",
            "command": str(settings.get("command") or "tools/bench/suite.py"),
        }
        return wall_rows, wall_slugs, wall_method, cold_start, binary_sizes

    wall_rows_raw = wall_doc.get("wallRows")
    if not isinstance(wall_rows_raw, list) or not wall_rows_raw:
        raise ValueError(f"{path}: missing non-empty wallRows list")
    wall_rows = [
        (str(r["name"]), float(r["weavonMs"]), float(r["pandocMs"]), float(r["weavonRssMiB"]), float(r["pandocRssMiB"]))
        for r in wall_rows_raw
    ]
    wall_slugs = [str(r["slug"]) for r in wall_rows_raw]
    wall_method = dict(wall_doc["method"])
    cold_start = dict(wall_doc["coldStart"])
    binary_sizes_raw = wall_doc.get("binarySizes")
    if not isinstance(binary_sizes_raw, list) or not binary_sizes_raw:
        raise ValueError(f"{path}: missing non-empty binarySizes list")
    binary_sizes = [(str(r["key"]), str(r["name"]), int(r["bytes"])) for r in binary_sizes_raw]
    return wall_rows, wall_slugs, wall_method, cold_start, binary_sizes


def _parse_wasm_result(wasm_doc: dict, path: Path) -> tuple[list[tuple[str, int, int]], dict]:
    """Parses WASM bundle sizes and timings from legacy or bench/result-files schema v2 JSON."""
    if _is_suite_v2(wasm_doc):
        bundles_raw = wasm_doc.get("wasm_bundles")
        if not isinstance(bundles_raw, list) or not bundles_raw:
            raise ValueError(f"{path}: schema v2 result missing non-empty wasm_bundles list")
        wasm_bundles = [(str(b["label"]), int(b["raw_bytes"]), int(b["gzip_bytes"])) for b in bundles_raw]
        by_id = {w.get("id"): w for w in (wasm_doc.get("workloads") or []) if isinstance(w, dict)}
        speed: dict[str, float] = {}
        mapping = (
            ("wasm-instantiate", "instMs", "distWasmInstMs"),
            ("wasm-md-html", "mdMs", "distWasmMdMs"),
            ("wasm-cm-html", "cmMs", "distWasmCmMs"),
        )
        for wl_id, dist_key, dw_key in mapping:
            wl = by_id.get(wl_id)
            if not wl:
                raise ValueError(f"{path}: schema v2 result missing {wl_id} workload")
            tools = wl.get("tools") or {}
            if "weavon-wasm-dist" in tools:
                speed[dist_key] = float(tools["weavon-wasm-dist"]["median_ms"])
            if "weavon-wasm-dist-wasm" in tools:
                speed[dw_key] = float(tools["weavon-wasm-dist-wasm"]["median_ms"])
        return wasm_bundles, speed

    wasm_bundles = [(str(r["name"]), int(r["rawBytes"]), int(r["gzipBytes"])) for r in wasm_doc["bundles"]]
    wasm_speed = dict(wasm_doc["speed"])
    return wasm_bundles, wasm_speed


def _parse_release_assets_result(doc: dict, path: Path) -> tuple[str, list[dict], str]:
    """Parses release asset sizes and checksums from legacy or bench/result-files schema v2 JSON."""
    if _is_suite_v2(doc):
        ra = doc.get("release_assets")
        if not isinstance(ra, dict) or not isinstance(ra.get("targets"), list) or not ra["targets"]:
            raise ValueError(f"{path}: schema v2 result missing release_assets.targets")
        version = str(ra["tag"]).lstrip("v")
        assets: list[dict] = []
        for t in ra["targets"]:
            assets.append(
                {
                    "platform": str(t["platform"]),
                    "target": str(t["target"]),
                    "binary": str(t["binary_name"]),
                    "binaryBytes": int(t["binary_bytes"]),
                    "archive": str(t["archive_name"]),
                    "archiveExt": str(t["archive_ext"]),
                    "archiveBytes": int(t["archive_bytes"]),
                    "archiveSha256": str(t["archive_sha256"]),
                }
            )
        return version, assets, "aarch64-apple-darwin"

    assets_raw = doc.get("assets")
    if not isinstance(assets_raw, list) or not assets_raw:
        raise ValueError(f"{path}: missing non-empty assets list")
    version = str(doc["version"])
    headline_target = str(doc.get("headlineTarget", "aarch64-apple-darwin"))
    return version, assets_raw, headline_target


def unrecorded_result_sources(repo: dict) -> list[tuple[str, str]]:
    """Returns (key, result_file_path) pairs whose measured_by is still UNRECORDED_RUN_STATE."""
    measured = repo.get("measuredBy") or {}
    out: list[tuple[str, str]] = []
    for key, state in sorted(measured.items()):
        if state == UNRECORDED_RUN_STATE:
            out.append((key, RESULT_FILES.get(key, key)))
    return out


def parse_server_record(path: Path, summary_path: Path | None = None) -> dict:
    """Reads and validates the recorded server parity figures from `docs/SERVER.md` and `spec/server-summary.json`."""
    summary_file = summary_path if summary_path is not None else path.parents[1] / RESULT_FILES["server_summary"]
    summary = load_result_json(summary_file, "server_summary")
    deliberate_groups = summary.get("deliberateGroups")
    if not isinstance(deliberate_groups, list) or not deliberate_groups:
        raise ValueError(f"{summary_file}: missing non-empty deliberateGroups list")
    server_checks = int(summary["checks"])
    server_checks_equal = int(summary["checksEqual"])

    text = re.sub(r"<!--.*?-->", "", path.read_text(encoding="utf-8"), flags=re.S)
    match = _SERVER_LINE_RE.search(text)
    if not match:
        raise ValueError(f"{path}: missing recorded server parity sentence")
    recorded_for = match.group(1)
    matrix_equal = int(match.group(2).replace(",", ""))
    matrix_total = int(match.group(3).replace(",", ""))
    oracle = match.group(4)
    stated_pct = match.group(5)
    stated_deliberate = int(match.group(6)) if match.group(6) is not None else None
    groups_equal = int(match.group(7))
    groups_total = int(match.group(8))
    contracts_equal = int(match.group(9))
    contracts_total = int(match.group(10))
    if matrix_total <= 0 or matrix_equal > matrix_total:
        raise ValueError(f"{path}: invalid server matrix counts {matrix_equal} of {matrix_total}")
    expected_pct = f"{100 * matrix_equal / matrix_total:.2f}"
    if stated_pct != expected_pct:
        raise ValueError(f"{path}: server percentage {stated_pct}% disagrees with {matrix_equal}/{matrix_total} ({expected_pct}%)")
    deliberate = matrix_total - matrix_equal
    if stated_deliberate is not None and stated_deliberate != deliberate:
        raise ValueError(
            f"{path}: server deliberate unit count {deliberate} ({matrix_total} - {matrix_equal}) "
            f"disagrees with stated deliberate count {stated_deliberate}"
        )
    grouped = sum(int(group["units"]) for group in deliberate_groups)
    if deliberate != grouped:
        raise ValueError(
            f"{path}: server deliberate unit count {deliberate} ({matrix_total} - {matrix_equal}) "
            f"disagrees with documented deliberate groups total {grouped}"
        )
    if (
        int(summary["matrixEqual"]) != matrix_equal
        or int(summary["matrixTotal"]) != matrix_total
        or int(summary["parityGroupsEqual"]) != groups_equal
        or int(summary["parityGroups"]) != groups_total
        or int(summary["contractCasesEqual"]) != contracts_equal
        or int(summary["contractCases"]) != contracts_total
        or int(summary["deliberate"]) != deliberate
    ):
        raise ValueError(
            f"{path}: docs/SERVER.md figures ({matrix_equal}/{matrix_total}, {groups_equal}/{groups_total} groups, "
            f"{contracts_equal}/{contracts_total} contracts, {deliberate} deliberate) disagree with {summary_file}"
        )
    return {
        "recordedFor": recorded_for,
        "oracle": oracle,
        "parityGroups": groups_total,
        "parityGroupsEqual": groups_equal,
        "checks": server_checks,
        "checksEqual": server_checks_equal,
        "contractCases": contracts_total,
        "contractCasesEqual": contracts_equal,
        "matrixEqual": matrix_equal,
        "matrixTotal": matrix_total,
        "deliberate": deliberate,
        "deliberateGroups": [dict(group) for group in deliberate_groups],
        "measured_by": summary["measured_by"],
    }


def _parse_rust_string_slice(text: str, const_name: str, path: Path) -> list[str]:
    match = re.search(rf"const\s+{const_name}\s*:\s*&\[&str\]\s*=\s*&\[(.*?)\];", text, re.S)
    if not match:
        raise ValueError(f"{path}: missing const {const_name}")
    body = re.sub(r"#\[[^\]]*\]", "", match.group(1))
    return re.findall(r'"([^"]+)"', body)


def load_repo_facts(root: Path = ROOT) -> dict:
    """Reads and validates all repository-sourced facts from their single authoritative files."""
    cargo = tomllib.loads((root / "Cargo.toml").read_text(encoding="utf-8"))
    ws = cargo["workspace"]
    pkg = ws["package"]
    weavon_version = pkg["version"]
    msrv = pkg["rust-version"]
    members: list[str] = list(ws["members"])

    published = 0
    forbid_unsafe = 0
    unsafe_boundary: list[str] = []
    for member in members:
        member_path = root / member
        m_toml = tomllib.loads((member_path / "Cargo.toml").read_text(encoding="utf-8"))
        if m_toml["package"].get("publish", True) is not False:
            published += 1
        src_dir = member_path / "src"
        has_override = False
        if src_dir.is_dir():
            for rs in src_dir.rglob("*.rs"):
                if rs.name.startswith("._"):
                    continue
                if re.search(r"#!?\[(?:allow|deny)\(unsafe_code\)\]", rs.read_text(encoding="utf-8", errors="ignore")):
                    has_override = True
                    break
        if has_override:
            unsafe_boundary.append(Path(member).name)
        else:
            forbid_unsafe += 1
    unsafe_boundary.sort()

    toolchain = tomllib.loads((root / "rust-toolchain.toml").read_text(encoding="utf-8"))["toolchain"]["channel"]

    changelog_text = (root / "CHANGELOG.md").read_text(encoding="utf-8")
    release_dates = dict(re.findall(r"^## \[(\d+\.\d+\.\d+)\] - (\d{4}-\d{2}-\d{2})\s*$", changelog_text, re.M))
    if weavon_version not in release_dates:
        raise ValueError(f"{root / 'CHANGELOG.md'}: missing release heading for version {weavon_version}")
    release_date = release_dates[weavon_version]

    oracle_data = json.loads((root / "spec/inventory/oracle.json").read_text(encoding="utf-8"))
    oracle_ver_raw = str(oracle_data.get("version", "")).strip()
    oracle_match = re.fullmatch(r"pandoc\s+(\d+\.\d+(?:\.\d+)?)", oracle_ver_raw)
    if not oracle_match:
        raise ValueError(f"{root / 'spec/inventory/oracle.json'}: invalid oracle version {oracle_ver_raw!r}")
    pandoc_version = oracle_match.group(1)

    caps = json.loads((root / "spec/capabilities.json").read_text(encoding="utf-8"))
    baseline = json.loads((root / "spec/baseline.json").read_text(encoding="utf-8"))
    units = caps["summary"]["units"]
    passing_units = int(units["passing"])
    total_units = int(units["total"])
    baseline_count = len(baseline["passing"])
    if baseline_count != passing_units:
        raise ValueError(
            f"spec/baseline.json has {baseline_count} passing units, "
            f"disagreeing with spec/capabilities.json ({passing_units})"
        )

    in_formats = parse_distinct_json_list(root / "spec/inventory/input-formats.json", "input-formats")
    out_formats = parse_distinct_json_list(root / "spec/inventory/output-formats.json", "output-formats")
    highlight_langs = parse_distinct_json_list(root / "spec/inventory/highlight-languages.json", "highlight-languages")
    ext_inv = json.loads((root / "spec/inventory/extensions.json").read_text(encoding="utf-8"))
    opt_inv = json.loads((root / "spec/inventory/options.json").read_text(encoding="utf-8"))
    ext_names = ext_inv["extensions"] if isinstance(ext_inv, dict) else ext_inv
    opt_entries = opt_inv["options"] if isinstance(opt_inv, dict) else opt_inv
    if not isinstance(ext_names, list) or len(set(ext_names)) != len(ext_names):
        raise ValueError("spec/inventory/extensions.json contains duplicate or invalid extension names")
    if not isinstance(opt_entries, list) or not opt_entries:
        raise ValueError("spec/inventory/options.json must be a non-empty list")
    opt_keys = [
        (tuple(entry.get("long", ())), tuple(entry.get("short", ())))
        if isinstance(entry, dict)
        else entry
        for entry in opt_entries
    ]
    if len(set(opt_keys)) != len(opt_keys):
        raise ValueError("spec/inventory/options.json contains duplicate option entries")
    if len(caps["input_formats"]) != len(in_formats):
        raise ValueError("spec/capabilities.json input_formats count differs from spec/inventory/input-formats.json")
    if len(caps["output_formats"]) != len(out_formats):
        raise ValueError("spec/capabilities.json output_formats count differs from spec/inventory/output-formats.json")
    if len(caps["extensions"]) != len(ext_names):
        raise ValueError("spec/capabilities.json extensions count differs from spec/inventory/extensions.json")
    if len(caps["options"]) != len(opt_entries):
        raise ValueError("spec/capabilities.json options count differs from spec/inventory/options.json")

    formats_rs_path = root / "crates/weavon/src/formats.rs"
    formats_rs = formats_rs_path.read_text(encoding="utf-8")
    native_readers = _parse_rust_string_slice(formats_rs, "NATIVE_READERS", formats_rs_path)
    native_writers = _parse_rust_string_slice(formats_rs, "NATIVE_WRITERS", formats_rs_path)

    terms_lines = (root / "crates/weavon-data/data/terms.tsv").read_text(encoding="utf-8").splitlines()[1:]
    translated_tags = len({line.split("\t", 1)[0] for line in terms_lines if line.strip()})

    syn_xml_names = re.findall(
        r'<language\b[^>]*name="([^"]+)"',
        (root / "crates/weavon-highlight/data/syntax-definitions.txt").read_text(encoding="utf-8"),
    )
    kde_defs = sum(1 for name in syn_xml_names if name != "Alerts")
    rust_defs = sum(
        len(re.findall(r"^\s*pub\(crate\)\s+fn\s+(\w+)\s*\(\)", path.read_text(encoding="utf-8"), re.M))
        for path in (root / "crates/weavon-highlight/clean_defs").glob("*.rs")
        if not path.name.startswith("._")
    )
    replay_lines = (root / "crates/weavon-highlight/data/replay.txt").read_text(encoding="utf-8").splitlines()
    replay_cases = sum(1 for line in replay_lines if line.startswith(("m ", "s ")))

    lua = parse_lua_modules(root / "crates/weavon-lua/MODULES.md")
    server = parse_server_record(root / "docs/SERVER.md", root / RESULT_FILES["server_summary"])

    conf_summary = load_result_json(root / RESULT_FILES["conformance_summary"], "conformance_summary")
    byte_identical = int(units.get("byte_identical", conf_summary["byteIdentical"]))
    skipped_units = int(units.get("skipped", conf_summary["skipped"]))
    conf_regressions = int(conf_summary["regressions"])
    conf_note = str(conf_summary["note"])

    unified_path = root / f"benchmarks/results/{weavon_version}-macos-arm64.json"
    unified_doc: dict | None = None
    if unified_path.is_file():
        cand = json.loads(unified_path.read_text(encoding="utf-8"))
        if isinstance(cand, dict) and _is_suite_v2(cand):
            unified_doc = dict(cand)
            unified_doc.setdefault("measured_by", _suite_v2_measured_by(unified_doc, unified_path))

    wall_path = root / RESULT_FILES["wall"]
    if unified_doc is not None and any(
        isinstance(w, dict) and w.get("suite") == "conversion" for w in (unified_doc.get("workloads") or [])
    ):
        wall_doc = unified_doc
        wall_rows, wall_slugs, wall_method, cold_start, binary_sizes = _parse_wall_result(wall_doc, unified_path)
    else:
        wall_doc = load_result_json(wall_path, "wall_benchmarks")
        wall_rows, wall_slugs, wall_method, cold_start, binary_sizes = _parse_wall_result(wall_doc, wall_path)

    wasm_path = root / RESULT_FILES["wasm"]
    if unified_doc is not None and unified_doc.get("wasm_bundles"):
        wasm_doc = unified_doc
        wasm_bundles, wasm_speed = _parse_wasm_result(wasm_doc, unified_path)
    else:
        wasm_doc = load_result_json(wasm_path, "wasm_benchmarks")
        wasm_bundles, wasm_speed = _parse_wasm_result(wasm_doc, wasm_path)

    release_assets_path = root / RESULT_FILES["release_assets"]
    if unified_doc is not None and isinstance(unified_doc.get("release_assets"), dict) and unified_doc["release_assets"].get("targets"):
        release_assets_doc = unified_doc
        release_binary_version, release_assets_raw, headline_target = _parse_release_assets_result(release_assets_doc, unified_path)
    else:
        release_assets_doc = load_result_json(release_assets_path, "release_assets")
        release_binary_version, release_assets_raw, headline_target = _parse_release_assets_result(release_assets_doc, release_assets_path)
    release_binary_sizes = [
        (
            str(r["platform"]),
            str(r["target"]),
            str(r["binary"]),
            int(r["binaryBytes"]),
            str(r["archiveExt"]),
            int(r["archiveBytes"]),
        )
        for r in release_assets_raw
    ]
    headline_entry = next((r for r in release_assets_raw if r.get("target") == headline_target), None)
    if headline_entry is None:
        raise ValueError(f"{release_assets_path}: headlineTarget {headline_target!r} not found in assets")
    headline_binary_bytes = int(headline_entry["binaryBytes"])
    benchmarked_binary_bytes = next((size for key, _, size in binary_sizes if key == "weavon"), headline_binary_bytes)
    binary_sizes = [
        (key, f"Weavon v{release_binary_version} (macOS ARM64 release binary)" if key == "weavon" else name, headline_binary_bytes if key == "weavon" else size)
        for key, name, size in binary_sizes
    ]
    for r in release_assets_raw:
        sha = str(r.get("archiveSha256", ""))
        if not re.fullmatch(r"[0-9a-f]{64}", sha):
            raise ValueError(f"{release_assets_path}: invalid archiveSha256 for {r.get('archive')!r}")

    corpus_data = json.loads((root / "spec/corpus.json").read_text(encoding="utf-8"))
    corpus = {
        "passing": int(corpus_data["totals"]["pass"]),
        "total": int(corpus_data["totals"]["units"]),
        "documents": int(corpus_data["totals"]["units"]) // len(corpus_data["by_target"]),
        "formats": len(corpus_data["by_target"]),
    }

    suite_data = json.loads((root / "spec/pandoc-testsuite.json").read_text(encoding="utf-8"))
    suite_oracle = str(suite_data.get("oracle", "pandoc 3.13")).strip()
    suite = {
        "passing": int(suite_data["totals"]["pass"]),
        "failing": int(suite_data["totals"]["fail"]),
        "total": int(suite_data["totals"]["run"]),
        "oracle": suite_oracle.replace("pandoc ", "Pandoc "),
        "recordedFor": "v0.2.0",
    }

    release_yml = (root / ".github/workflows/release.yml").read_text(encoding="utf-8")
    release_targets = re.findall(r"^\s*- target:\s*(\S+)\s*$", release_yml, re.M)

    return {
        "weavonVersion": weavon_version,
        "releaseDate": release_date,
        "releaseDates": release_dates,
        "pandocVersion": pandoc_version,
        "msrv": msrv,
        "rustToolchain": toolchain,
        "crates": len(members),
        "cratesPublished": published,
        "cratesForbidUnsafe": forbid_unsafe,
        "cratesUnsafeBoundary": tuple(unsafe_boundary),
        "workspaceMembers": [Path(m).name for m in members],
        "releaseTargets": release_targets,
        "releaseTargetCount": len(release_targets),
        "conformance": {
            "passing": passing_units,
            "total": total_units,
            "byteIdentical": byte_identical,
            "skipped": skipped_units,
            "deliberate": total_units - passing_units,
            "regressions": conf_regressions,
            "note": conf_note,
        },
        "inputFormats": {
            "passing": int(caps["summary"]["input_formats"]["passing"]),
            "partial": int(caps["summary"]["input_formats"].get("partial", 0)),
            "total": len(in_formats),
            "nativeTotal": len(in_formats) + len(native_readers),
        },
        "outputFormats": {
            "passing": int(caps["summary"]["output_formats"]["passing"]),
            "partial": int(caps["summary"]["output_formats"].get("partial", 0)),
            "notApplicable": int(caps["summary"]["output_formats"].get("not_applicable", 0)),
            "total": len(out_formats),
            "nativeTotal": len(out_formats) + len(native_writers),
        },
        "extensions": {
            "passing": int(caps["summary"]["extensions"]["passing"]),
            "total": len(ext_names),
        },
        "options": {
            "passing": int(caps["summary"]["options"]["passing"]),
            "partial": int(caps["summary"]["options"].get("partial", 0)),
            "notApplicable": int(caps["summary"]["options"].get("not_applicable", 0)),
            "total": len(opt_entries),
        },
        "highlightLanguages": len(highlight_langs),
        "highlightKdeDefs": kde_defs,
        "highlightRustDefs": rust_defs,
        "highlightReplayCases": replay_cases,
        "translatedLanguageTags": translated_tags,
        "lua": lua,
        "server": server,
        "corpus": corpus,
        "pandocTestSuite": suite,
        "wallMethod": wall_method,
        "wallRows": wall_rows,
        "wallSlugs": wall_slugs,
        "coldStart": cold_start,
        "binarySizes": binary_sizes,
        "binaryBytes": {key: size for key, _, size in binary_sizes},
        "headlineBinaryBytes": headline_binary_bytes,
        "benchmarkedBinaryBytes": benchmarked_binary_bytes,
        "wasmBundles": wasm_bundles,
        "wasmSpeed": wasm_speed,
        "releaseBinaryVersion": release_binary_version,
        "releaseBinarySizes": release_binary_sizes,
        "releaseAssets": release_assets_raw,
        "headlineTarget": headline_target,
        "measuredBy": {
            "wall": wall_doc["measured_by"],
            "wasm": wasm_doc["measured_by"],
            "release_assets": release_assets_doc["measured_by"],
            "conformance_summary": (
                str(caps.get("generated_by", "weavon-harness"))
                if "byte_identical" in units and "skipped" in units
                else conf_summary["measured_by"]
            ),
            "server_summary": server["measured_by"],
        },
    }


_REPO = load_repo_facts(ROOT)

WEAVON_VERSION = _REPO["weavonVersion"]
RELEASE_DATE = _REPO["releaseDate"]
PANDOC_VERSION = _REPO["pandocVersion"]
MSRV = _REPO["msrv"]
RUST_TOOLCHAIN = _REPO["rustToolchain"]

# The release and the date of the conformance measurement.
MEASURED_RELEASE = f"v{WEAVON_VERSION}"
MEASURED_DATE = RELEASE_DATE

CONFORMANCE = _REPO["conformance"]
SERVER = _REPO["server"]
CORPUS = _REPO["corpus"]
PANDOC_TESTSUITE = _REPO["pandocTestSuite"]

# The upstream Pandoc 3.13 test suite run, recorded for v0.2.0 (`spec/pandoc-testsuite.json`).
TESTSUITE_LABEL = f"{PANDOC_TESTSUITE['oracle']} test suite, recorded for {PANDOC_TESTSUITE['recordedFor']}"

LUA = _REPO["lua"]
HIGHLIGHT_LANGUAGES = _REPO["highlightLanguages"]
HIGHLIGHT_KDE_DEFS = _REPO["highlightKdeDefs"]
HIGHLIGHT_RUST_DEFS = _REPO["highlightRustDefs"]
HIGHLIGHT_REPLAY_CASES = _REPO["highlightReplayCases"]
TRANSLATED_LANGUAGE_TAGS = _REPO["translatedLanguageTags"]
NATIVE_INPUT_FORMATS = _REPO["inputFormats"]["nativeTotal"]
NATIVE_OUTPUT_FORMATS = _REPO["outputFormats"]["nativeTotal"]
CRATES = _REPO["crates"]
CRATES_PUBLISHED = _REPO["cratesPublished"]
CRATES_FORBID_UNSAFE = _REPO["cratesForbidUnsafe"]
CRATES_UNSAFE_BOUNDARY = _REPO["cratesUnsafeBoundary"]
RELEASE_TARGETS = _REPO["releaseTargetCount"]

# Result-file-backed v0.3.0 measurements (loaded from `benchmarks/results/` and `spec/`).
COLD_START = _REPO["coldStart"]
WALL_METHOD = _REPO["wallMethod"]
WALL_ROWS = _REPO["wallRows"]
WALL_SLUGS = _REPO["wallSlugs"]
BINARY_SIZES = _REPO["binarySizes"]
BINARY_BYTES = _REPO["binaryBytes"]
HEADLINE_BINARY_BYTES = _REPO["headlineBinaryBytes"]
BENCHMARKED_BINARY_BYTES = _REPO["benchmarkedBinaryBytes"]
RELEASE_BINARY_VERSION = _REPO["releaseBinaryVersion"]
RELEASE_BINARY_SIZES = _REPO["releaseBinarySizes"]
WASM_BUNDLES = _REPO["wasmBundles"]
WASM_SPEED = _REPO["wasmSpeed"]
CONFORMANCE_BYTE_IDENTICAL = CONFORMANCE["byteIdentical"]
CONFORMANCE_SKIPPED = CONFORMANCE["skipped"]
CONFORMANCE_REGRESSIONS = CONFORMANCE["regressions"]
CONFORMANCE_NOTE = CONFORMANCE["note"]
SERVER_CHECKS = SERVER["checks"]
SERVER_DELIBERATE_GROUPS = SERVER["deliberateGroups"]

# The differences that a user can see (README "Differences from Pandoc").
DIFFERENCES = [
    ("Default citation style", "The built-in style and locales are Weavon's own work. Some citations can differ from Pandoc's default.csl.", "Use `--csl` with the style that you need."),
    ("DOCX, ODT, FODT, and PPTX styles", "Weavon writes its own default styles, because the reference documents of Pandoc are GPL. The output bytes differ.", "Use `--reference-doc` with your reference document."),
    ("EPUB stylesheet", "Weavon uses its own default stylesheet.", "Use `--css`."),
    ("Translated labels", f"Weavon has its own labels (for example Abstract) for {TRANSLATED_LANGUAGE_TAGS} language tags. Some labels differ from Pandoc.", "Put translation files in `DATADIR/translations/`."),
    ("Syntax highlighting", f"Weavon uses {HIGHLIGHT_KDE_DEFS} KDE language definitions (plus the shared Alerts helper) and {HIGHLIGHT_RUST_DEFS} Rust definitions written for Weavon.", "Use `--syntax-definition FILE.xml` to add custom languages."),
    ("`--print-default-data-file`", "Templates and some built-in data are available. Pandoc translation files are not.", "Get other files from the Pandoc distribution."),
    ("Shell completion", "Weavon makes its own completion scripts.", "None."),
    ("Limits", "Weavon stops with an error at limits for nesting depth, input size, table size, and archive size. Pandoc can use all memory or run without end on such input.", "None for normal documents."),
    ("Error messages", "Weavon does not print the Haskell call stack lines of Pandoc. Some JSON and YAML error texts differ.", "None."),
    ("Native Office round trips", "Same-format conversion can preserve unchanged package parts. Edited content can require regeneration. Cross-format conversion can lose Office-specific features.", "Check the output after a conversion that changes the document."),
    ("Embedded PDF and PDF input", "The embedded engine supports a subset of LaTeX. The PDF reader needs an external OCR (optical character recognition) command for scanned pages.", "Use `lualatex` for unsupported LaTeX or `weavon extract --ocr CMD` for scans."),
]

# facts:history-start
# Paired v0.2.0 medians from the 2026-12-04 quiet Apple Silicon run (ms, peak RSS MiB).
# Paired with WALL_ROWS (v0.3.0) so post-dist updates only touch WALL_ROWS and BINARY_SIZES.
V020_WALL_BY_SLUG = {
    "cm-json": (28.51, 27.1),
    "html-json": (19.53, 20.0),
    "json-json": (7.87, 9.3),
    "json-html": (13.95, 11.1),
    "json-html-plain": (9.52, 10.2),
    "json-latex": (14.41, 10.7),
    "json-latex-plain": (9.89, 9.9),
    "md-html": (62.61, 29.3),
    "md-html-plain": (44.82, 28.2),
    "latex-json": (26.06, 27.3),
    "docx-json": (54.65, 35.9),
}

# Paired v0.1.0 medians in the 2026-12-04 v0.2.0 run (ms, peak RSS MiB).
V010_WALL_BY_SLUG = {
    "cm-json": (49.37, 36.9),
    "html-json": (20.17, 21.4),
    "json-json": (7.49, 10.1),
    "json-html": (11.55, 10.8),
    "json-html-plain": (9.21, 10.0),
    "json-latex": (13.96, 10.7),
    "json-latex-plain": (11.78, 10.1),
    "md-html": (55.75, 29.1),
    "md-html-plain": (47.09, 28.2),
    "latex-json": (24.47, 36.5),
    "docx-json": (53.83, 32.8),
}
# facts:history-end

_WALL_SPEEDS = [p / w for _, w, p, _, _ in WALL_ROWS]
_V02_SPEEDUPS = [V020_WALL_BY_SLUG[slug][0] / w for slug, (_, w, _, _, _) in zip(WALL_SLUGS, WALL_ROWS)]
_MD_V03_MS = next(w for slug, (_, w, _, _, _) in zip(WALL_SLUGS, WALL_ROWS) if slug == "md-html")
_DOCX_V03_MS = next(w for slug, (_, w, _, _, _) in zip(WALL_SLUGS, WALL_ROWS) if slug == "docx-json")
_CONF_PCT = f"{100 * CONFORMANCE['passing'] / CONFORMANCE['total']:.2f}%"

# Release comparison between previous and current release in plain language.
# Lead with substantial improvements, additions, and fixes; place speed and size at the end.
V02_VS_V03_ROWS = [
    (
        "Pandoc target",
        # facts:history-start
        "Pandoc 3.13 (65,891 of 65,937 units, 99.93%)",
        # facts:history-end
        f"Pandoc {PANDOC_VERSION} ({CONFORMANCE['passing']:,} of {CONFORMANCE['total']:,} units, {_CONF_PCT}, {CONFORMANCE['regressions']} regressions) with `--compat=pandoc-3.13` kept as an alias",
    ),
    ("Embedded PDF engine", "Croscore fonts, presets, SVG vectors, basic layout", "CSS Paged Media, Knuth-Plass line breaking, hyphenation, microtypography, colored code highlighting, SVG `<text>` and `<tspan>` hardening, `.ttc` font collections, CID CFF CJK fonts, prepend and append, watermarks, Bates numbers, and built-in PDF/A-2u and PDF/UA-1 checks"),
    ("PDF reading and redaction", "Tagged PDF and basic tables, basic redaction", "Layout-aware academic multi-column PDF reader with PDF/UA `/WritingMode` RTL and LTR fidelity and `weavon redact --verify`"),
    ("Document workflows", "Batch build, watch, diff, chunk, MCP, LSP, HTML books", "Persistent `.weavon-cache`, `weavon merge` mail merge, live Word citation fields, CriticMarkup round-trips, Notion, Confluence, and Google Docs HTML import, `x_charts`, expanded Mermaid diagrams, `weavon audit` loss reports, book `syntax-definitions` and `.columns` CSS, cross-chapter `weavon lint`, grid-table code formatting in `weavon fmt`, and bidirectional preview scroll sync"),
    ("Filters and source spans", "Lua 5.4, JSON 1.23, sandboxed WebAssembly filters", "Bidirectional 1.22 JSON filter support (`--filter-api=1.22`) and exact source spans for lint and LSP"),
    ("CLI, multilingual, and fixes", "Flat help output, baseline script handling", "Grouped `weavon --help` with typo hints, `weavon build` `dist/` defaults, proxy and `--from DIR` font setup, CJK, RTL, Thai, Devanagari, and emoji ZWJ hardening, `\\tag*` math, 41-language LaTeX `babel`, chained abbreviations, stricter `--sandbox` for Typst and Org includes, LSP, MCP, and RST crash fixes, lossless WebP, PPTX SVG cache, PDF gradient fixes, and macOS APFS `ENOATTR` resilience"),
    (
        "Bindings, releases, and Rust",
        # facts:history-start
        "5 release targets, Rust 1.99, Python ctypes, Node.js WASM",
        # facts:history-end
        f"{RELEASE_TARGETS} release targets with static Linux musl, Rust {MSRV} MSRV, crates.io publishing, `manylinux_2_28` and `sdist` PyPI packages, C ABI cancel and timeouts, WASM `convertWithLog` and Pandoc options, Python and Node.js timeouts, and `weavon/ast`",
    ),
    (
        "Speed vs Pandoc",
        # facts:history-start
        "15.3x to 49.7x faster across 11 workloads",
        # facts:history-end
        f"{min(_WALL_SPEEDS):.1f}x to {max(_WALL_SPEEDS):.1f}x faster across {len(WALL_ROWS)} workloads, and up to {max(_V02_SPEEDUPS):.2f}x faster than v0.2.0",
    ),
    (
        "Stripped ARM64 binary",
        # facts:history-start
        "9.26 MB (9,256,784 B)",
        # facts:history-end
        f"{HEADLINE_BINARY_BYTES / 1e6:.2f} MB ({HEADLINE_BINARY_BYTES:,} B), "
        f"{100 * (BINARY_BYTES['weavon-0.2.0'] - HEADLINE_BINARY_BYTES) / BINARY_BYTES['weavon-0.2.0']:.1f}% smaller with 10 hot and cold split crates",
    ),
]

# Short feature highlights for release cards on the homepage and release summaries.
# Lead with substantial improvements, additions, and bug fixes; finish with speed and binary size.
# Tuple: (icon, title, summary).
V03_HIGHLIGHTS = [
    ("equal-ok", f"Pandoc {PANDOC_VERSION} parity at {_CONF_PCT}", f"Matches {CONFORMANCE['passing']:,} of {CONFORMANCE['total']:,} test units with {CONFORMANCE['regressions']} regressions. Every remaining difference is an intentional GPL exclusion or an upstream Haskell crash."),
    ("pdf", "Print-grade embedded PDF and reading", "Adds CSS Paged Media, Knuth-Plass line breaking, colored code highlighting, SVG `<text>` hardening, `.ttc` font collections, CJK and RTL fixes, PDF merge, watermarks, Bates numbers, PDF/A and PDF/UA checks, and academic multi-column PDF reading."),
    ("layers", "Books, mail merge, charts, and audits", "Adds persistent incremental builds, book `syntax-definitions` and flexbox columns, cross-chapter `weavon lint`, `weavon fmt` grid-table code blocks, `weavon merge`, live Word citation fields, CriticMarkup, Notion, Confluence, and Google Docs import, `x_charts`, expanded Mermaid diagrams, `weavon audit`, and verified PDF redaction."),
    ("filter", f"Legacy 1.22 filters, WASM logs, and Rust {MSRV}", f"Adds bidirectional 1.22 JSON filters, WASM `convertWithLog` and Pandoc options, exact LSP and lint spans, `manylinux_2_28` PyPI wheels, Rust {MSRV} support, crates.io installs, C, Python, and Node.js timeouts, and static musl binaries."),
    ("check", "CLI ergonomics, multilingual, and fixes", "Adds grouped `weavon --help` with typo suggestions, `weavon build` `dist/` defaults, proxy and offline `--from DIR` font setup, CJK, Korean, Arabic, Hebrew, Thai, Devanagari, and emoji ZWJ hardening, stricter `--sandbox` include checks, and community fixes for WebP, PPTX, SVG gradients, Excel, LSP, MCP, RST, and APFS."),
    (
        "gauge",
        f"Up to {max(_V02_SPEEDUPS):.2f}x faster than v0.2",
        f"Markdown to HTML drops from {V020_WALL_BY_SLUG['md-html'][0]:.2f} ms to {_MD_V03_MS:.2f} ms, and DOCX to JSON drops from {V020_WALL_BY_SLUG['docx-json'][0]:.2f} ms to {_DOCX_V03_MS:.2f} ms, reaching {min(_WALL_SPEEDS):.1f}x to {max(_WALL_SPEEDS):.1f}x faster than Pandoc {PANDOC_VERSION}.",
    ),
    (
        "size",
        f"Smaller {HEADLINE_BINARY_BYTES / 1e6:.2f} MB single binary",
        f"Hot and cold crate splitting and compact tables shrink the shipped macOS ARM64 binary by {(BINARY_BYTES['weavon-0.2.0'] - HEADLINE_BINARY_BYTES) / 1000:.0f} KB from {BINARY_BYTES['weavon-0.2.0'] / 1e6:.2f} MB while keeping all formats, syntax highlighting, and PDF engines built in.",
    ),
]

# facts:history-start
# The v0.3.0 PDF engine run (`tools/bench/pdf_engines.py --runs 11 --warmup 2`).
# Typst was not installed on this host, so the Typst rows come from the earlier
# five-engine run in `PDF_ENGINES_EARLIER`.
PDF_ENGINES_METHOD = {
    "date": "2026-12-07",
    "machine": "Apple M1, Darwin 27.0.0, arm64, 1-minute load average 4.34 to 3.83",
    "runs": "2 warm-up runs followed by 11 interleaved timed rounds per workload. Max single-process RSS is the median of 3 `/usr/bin/time -l` runs (largest individual process peak, not simultaneous parent plus child memory).",
    "inputs": "Short note (934 B Markdown, 1,216 B LaTeX) and 8-section technical report (13,043 B Markdown, 14,221 B LaTeX) with tables, syntax-highlighted code blocks, footnotes, and display math.",
    "note": "Direct Tectonic runs compile native LaTeX source files while Weavon and Pandoc convert Markdown end to end. The stripped Weavon v0.3.0 `dist` binary (8,995,752 B) was measured alongside Homebrew Tectonic 0.17.0 with a warm TeX bundle cache and Pandoc 3.14. Typst was not installed on this host.",
    "command": "python3 tools/bench/pdf_engines.py --runs 11 --warmup 2",
}

# Tuple: (key, label, version, input_kind, binary_bytes, external_note).
PDF_ENGINES_FOOTPRINT = [
    ("weavon-embedded", "Weavon embedded PDF", "weavon 0.3.0", "markdown", 8995752, "0 external engines, 1 shared lib"),
    ("tectonic", "Tectonic native", "Tectonic 0.17.0", "latex", 19792672, "TeX bundle cache, 17 shared libs"),
    ("pandoc-tectonic", "Pandoc with Tectonic", "pandoc 3.14 + Tectonic 0.17.0", "markdown", 216757120, "1 external engine (tectonic) and TeX bundle, 19 shared libs"),
]

# Tuple: (workload_key, workload_label, engine_key, engine_label, median_ms, p95_ms, rss_mib, output_text).
PDF_ENGINES_ROWS = [
    ("cold-start", "Cold start (--version)", "weavon-embedded", "Weavon embedded PDF", 9.78, 20.91, 2.8, "weavon --version"),
    ("cold-start", "Cold start (--version)", "tectonic", "Tectonic native", 20.25, 32.42, 8.5, "tectonic --version"),
    ("cold-start", "Cold start (--version)", "pandoc-tectonic", "Pandoc with Tectonic", 57.82, 130.99, 36.7, "pandoc --version"),
    ("short-note", "Short note (1 page)", "weavon-embedded", "Weavon embedded PDF", 37.07, 55.72, 12.7, "31,144 B, 1p"),
    ("short-note", "Short note (1 page)", "tectonic", "Tectonic native", 257.45, 788.37, 228.1, "27,164 B, 1p"),
    ("short-note", "Short note (1 page)", "pandoc-tectonic", "Pandoc with Tectonic", 1387.37, 1769.76, 252.5, "28,301 B, 1p"),
    ("tech-report", "Technical report (8 sections)", "weavon-embedded", "Weavon embedded PDF", 54.83, 56.83, 14.4, "134,560 B, 10p"),
    ("tech-report", "Technical report (8 sections)", "tectonic", "Tectonic native", 288.30, 322.64, 229.4, "64,485 B, 9p"),
    ("tech-report", "Technical report (8 sections)", "pandoc-tectonic", "Pandoc with Tectonic", 1485.97, 1597.41, 252.7, "71,407 B, 10p"),
]

# The earlier five-engine PDF run with Typst, measured on 2026-12-05 with the
# pre-v0.3.0 build `target/dist/weavon` (9,437,664 B) and Pandoc 3.13.
PDF_ENGINES_EARLIER = {
    "method": {
        "date": "2026-12-05",
        "machine": "Apple M1, Darwin 27.0.0, arm64, 1-minute load average 2.77 to 2.77",
        "note": "A pre-v0.3.0 Weavon build (9,437,664 B) was measured alongside official Typst 0.15.1, Homebrew Tectonic 0.17.0 with a warm TeX bundle cache, and Pandoc 3.13. Direct Typst and Tectonic runs compile native source files.",
    },
    # Tuple: same shape as `PDF_ENGINES_ROWS`.
    "rows": [
        ("cold-start", "Cold start (--version)", "weavon-embedded", "Weavon embedded PDF", 4.80, 4.98, 2.7, "weavon --version"),
        ("cold-start", "Cold start (--version)", "typst", "Typst native", 6.85, 7.38, 8.6, "typst --version"),
        ("cold-start", "Cold start (--version)", "tectonic", "Tectonic native", 10.80, 11.08, 8.5, "tectonic --version"),
        ("cold-start", "Cold start (--version)", "pandoc-typst", "Pandoc with Typst", 35.71, 36.27, 36.5, "pandoc --version"),
        ("cold-start", "Cold start (--version)", "pandoc-tectonic", "Pandoc with Tectonic", 34.73, 37.13, 36.5, "pandoc --version"),
        ("short-note", "Short note (1 page)", "weavon-embedded", "Weavon embedded PDF", 23.84, 24.60, 8.9, "29,782 B, 1p"),
        ("short-note", "Short note (1 page)", "typst", "Typst native", 102.30, 138.23, 44.4, "40,645 B, 1p"),
        ("short-note", "Short note (1 page)", "tectonic", "Tectonic native", 233.88, 330.61, 228.2, "27,164 B, 1p"),
        ("short-note", "Short note (1 page)", "pandoc-typst", "Pandoc with Typst", 198.17, 207.94, 110.6, "40,616 B, 1p"),
        ("short-note", "Short note (1 page)", "pandoc-tectonic", "Pandoc with Tectonic", 1300.97, 2687.02, 251.7, "28,307 B, 1p"),
        ("tech-report", "Technical report (8 sections)", "weavon-embedded", "Weavon embedded PDF", 32.59, 34.23, 10.1, "127,001 B, 10p"),
        ("tech-report", "Technical report (8 sections)", "typst", "Typst native", 132.93, 135.47, 57.0, "170,778 B, 7p"),
        ("tech-report", "Technical report (8 sections)", "tectonic", "Tectonic native", 283.04, 284.92, 229.5, "64,484 B, 9p"),
        ("tech-report", "Technical report (8 sections)", "pandoc-typst", "Pandoc with Typst", 261.98, 296.84, 113.0, "177,571 B, 9p"),
        ("tech-report", "Technical report (8 sections)", "pandoc-tectonic", "Pandoc with Tectonic", 1474.02, 1578.70, 252.8, "71,409 B, 10p"),
    ],
}

# Paired 2026-12-01 in-process vs CLI comparison (pre-optimization release build),
# showing the process-start and file-read overhead avoided by library calls.
IN_PROCESS_ROWS = [
    ("CommonMark to JSON", 26.1, 36.4),
    ("HTML to JSON", 23.4, 32.3),
    ("JSON to HTML", 13.2, 22.2),
    ("JSON to LaTeX", 11.7, 20.6),
]

# docs/BENCHMARKS.md, "Release 0.1.0". CPU time (user plus system time).
RELEASE_METHOD = {
    "date": "2026-11-30",
    "machine": "MacBookPro17,1, Apple M1 (4 performance cores and 4 efficiency cores), 16 GiB memory, mains power",
    "os": "macOS 27.0.1 (arm64)",
    "weavonBuild": "weavon 0.1.0 release candidate, dist profile (fat LTO, codegen-units 1, stripped), before the size work",
    "pandoc": "pandoc 3.13, the official arm64 macOS release binary, GHCRTS not set",
    "load": "Other programs ran during the measurement. The load average was 3.5 to 9.5 on 8 cores.",
    "metric": "CPU time of the child process (user plus system time), not wall time.",
    "raw": ["benchmarks/results/0.1.0-macos-arm64.json", "benchmarks/results/0.1.0-corpus-macos-arm64.json"],
}

RELEASE_SUMMARY = [
    ("Startup, --version, median CPU", "2.73 ms", "18.36 ms", "0.149"),
    ("Startup, empty Markdown to HTML, median CPU", "3.33 ms", "19.19 ms", "0.173"),
    ("Markdown to HTML, 1.29 MB input, median CPU", "556.6 ms", "3,103.1 ms", "0.179"),
    ("JSON to HTML, 8.19 MB input, median CPU", "245.9 ms", "1,686.7 ms", "0.143"),
    ("Corpus, 690 conversions in sequence, CPU", "5.82 s", "73.73 s", "0.079"),
    ("Corpus, median peak memory of one conversion", "7.2 MiB", "109.3 MiB", "0.065"),
]

# name, input bytes, Weavon median CPU ms, Pandoc median CPU ms, ratio text,
# Weavon peak MiB (median / max), Pandoc peak MiB (median / max), equal output.
RELEASE_ROWS = [
    ("startup-version", 0, 2.73, 18.36, "n/a", "2.9 / 2.9", "36.6 / 36.7", False),
    ("startup-empty-html", 0, 3.33, 19.19, "0.173 (0.166 to 0.178)", "4.5 / 4.6", "40.0 / 40.0", True),
    ("md-to-html-startup", 0, 3.36, 19.27, "0.174 (0.171 to 0.176)", "4.5 / 4.6", "40.0 / 40.0", True),
    ("md-to-html-x10", 12681, 9.62, 69.49, "0.138 (0.136 to 0.140)", "10.5 / 10.7", "115.1 / 115.2", True),
    ("md-to-html-x100", 127712, 57.97, 347.64, "0.166 (0.161 to 0.169)", "34.4 / 34.6", "136.2 / 136.2", True),
    ("md-to-html-x1000", 1287823, 556.58, 3103.08, "0.179 (0.174 to 0.180)", "252.0 / 254.3", "320.2 / 320.2", True),
    ("md-to-html-standalone-startup", 0, 7.20, 35.21, "0.203 (0.199 to 0.208)", "6.0 / 6.0", "108.3 / 108.3", True),
    ("md-to-html-standalone-x10", 12681, 13.95, 72.44, "0.190 (0.186 to 0.193)", "11.9 / 12.0", "116.6 / 116.6", True),
    ("md-to-html-standalone-x100", 127712, 66.87, 361.62, "0.184 (0.182 to 0.187)", "40.5 / 40.6", "136.6 / 136.7", True),
    ("md-to-html-standalone-x1000", 1287823, 623.61, 3238.52, "0.192 (0.182 to 0.194)", "305.5 / 306.3", "354.7 / 354.7", True),
    ("md-to-latex-startup", 0, 3.33, 18.84, "0.175 (0.169 to 0.183)", "4.6 / 4.6", "38.9 / 38.9", True),
    ("md-to-latex-x10", 12681, 9.28, 66.20, "0.138 (0.135 to 0.141)", "10.3 / 10.4", "114.8 / 114.8", True),
    ("md-to-latex-x100", 127712, 53.98, 325.03, "0.166 (0.160 to 0.167)", "33.4 / 33.6", "130.8 / 130.8", True),
    ("md-to-latex-x1000", 1287823, 507.06, 2857.84, "0.178 (0.175 to 0.180)", "240.9 / 241.3", "297.8 / 297.9", True),
    ("md-to-docx-startup", 0, 4.74, 32.47, "n/a", "6.9 / 7.0", "64.6 / 64.6", False),
    ("md-to-docx-x10", 12681, 10.48, 85.96, "n/a", "11.1 / 11.2", "119.3 / 119.3", False),
    ("md-to-docx-x100", 127712, 55.45, 383.96, "n/a", "28.6 / 28.7", "143.3 / 143.3", False),
    ("md-to-docx-x1000", 1287823, 521.20, 3345.42, "n/a", "197.0 / 197.1", "453.3 / 453.4", False),
    ("md-to-json-startup", 0, 3.30, 18.76, "0.172 (0.169 to 0.181)", "4.5 / 4.5", "38.5 / 38.5", True),
    ("md-to-json-x10", 12681, 7.41, 50.00, "0.146 (0.143 to 0.150)", "8.3 / 8.5", "109.6 / 109.6", True),
    ("md-to-json-x100", 127712, 39.24, 240.00, "0.163 (0.161 to 0.165)", "24.2 / 24.4", "117.6 / 117.7", True),
    ("md-to-json-x1000", 1287823, 371.83, 1996.43, "0.186 (0.184 to 0.189)", "169.3 / 169.7", "201.6 / 201.7", True),
    ("json-to-html-startup", 55, 3.36, 19.38, "0.174 (0.169 to 0.181)", "4.4 / 4.4", "39.9 / 39.9", True),
    ("json-to-html-x10", 81722, 6.46, 55.01, "0.115 (0.111 to 0.119)", "8.8 / 8.9", "115.0 / 115.0", True),
    ("json-to-html-x100", 817714, 26.95, 202.35, "0.133 (0.121 to 0.135)", "27.0 / 27.8", "137.0 / 137.0", True),
    ("json-to-html-x1000", 8188326, 245.93, 1686.74, "0.143 (0.137 to 0.146)", "227.7 / 227.8", "328.0 / 328.0", True),
    ("md-to-html-lua-identity-startup", 0, 5.51, 21.49, "0.252 (0.245 to 0.259)", "7.2 / 7.3", "44.0 / 44.0", True),
    ("md-to-html-lua-identity-x10", 12681, 13.86, 88.23, "0.156 (0.152 to 0.159)", "13.6 / 13.8", "116.2 / 116.3", True),
    ("md-to-html-lua-identity-x100", 127712, 80.68, 511.40, "0.158 (0.152 to 0.159)", "40.8 / 44.7", "138.4 / 138.4", True),
    ("md-to-html-lua-identity-x1000", 1287823, 782.34, 4887.11, "0.159 (0.155 to 0.163)", "295.7 / 333.6", "331.0 / 331.0", True),
    ("md-to-html-highlight-startup", 0, 3.37, 19.39, "0.174 (0.164 to 0.177)", "4.5 / 4.6", "40.2 / 40.2", True),
    ("md-to-html-highlight-x10", 11150, 13.06, 57.06, "0.227 (0.222 to 0.230)", "7.9 / 7.9", "68.7 / 68.7", True),
    ("md-to-html-highlight-x100", 111500, 94.94, 382.88, "0.248 (0.236 to 0.251)", "17.2 / 17.3", "173.0 / 173.0", True),
]

RELEASE_NOTES = [
    "startup-version prints the name and the licence of Weavon. This difference is deliberate.",
    "md-to-docx compares `word/document.xml`. The two files are equal after the removal of the whitespace between tags. The other DOCX parts come from the reference document of Weavon, which does not copy the GPL reference document of Pandoc.",
]

# mode, jobs, program, CPU s, elapsed wall s, documents per s, max peak MiB, equal outputs
CORPUS_ROWS = [
    ("sequential", 1, "Weavon", 5.82, 6.93, 31.00, 123.1, "645 / 690"),
    ("sequential", 1, "Pandoc", 73.73, 83.32, 2.58, 283.4, "645 / 690"),
    ("parallel", 4, "Weavon", 5.65, 1.64, 131.31, 123.2, "645 / 690"),
    ("parallel", 4, "Pandoc", 109.75, 34.00, 6.32, 283.3, "645 / 690"),
]

CORPUS_NOTE = (
    "Both programs stop with the same parse error (exit code 64) on 15 LaTeX documents in each of the 3 formats. "
    "These 45 conversions do not count as equal outputs in this table. All 645 other conversions give the same bytes. "
    "The corpus suite counts the 45 equal errors as passes and gives 690 of 690."
)

# The four-tool run on 2026-12-04. Weavon v0.3.0 was not part of this run, so
# every row keeps the Weavon v0.2.0 and Pandoc 3.13 labels of that day.
COMPETITOR_WEAVON = "0.2.0"
COMPETITOR_PANDOC = "3.13"
COMPETITOR_METHOD = {
    "date": "2026-12-04",
    "machine": "Apple Silicon ARM64, 16 GiB memory",
    "os": "macOS (arm64)",
    "runner": "Quiet interleaved medians across 11 conversion workloads for Weavon v0.2.0, Weavon v0.1.0, Carta 0.0.16, Pandoc 3.13, and 6 supported core workloads for ferrodoc 1.0.1.",
    "metric": "Median wall time in milliseconds and peak RSS in MiB from /usr/bin/time -l.",
    "parity": "Each output is compared byte for byte with the output of Pandoc 3.13.",
    "binaries": "Stripped ARM64 binaries of Weavon 0.2.0 (9.26 MB, 8.83 MiB, 1 dynamic library), Weavon 0.1.0 (9.38 MB), Carta 0.0.16 (11.52 MB binary plus its required 4.85 MB syntax directory, 16.37 MB total), ferrodoc 1.0.1 (4.92 MB, narrower scope), and Pandoc 3.13 (195.35 MB release binary).",
    "load": "Measured on a quiet Apple Silicon macOS machine on 2026-12-04. Weavon v0.3.0 and Pandoc 3.14 were measured separately on 2026-12-07.",
}

# Cold start (`--version`) in the same 2026-12-04 run.
COMPETITOR_COLD_START = {
    "date": "2026-12-04",
    "weavonMs": 2.65,
    "weavonRssMiB": 2.5,
    "cartaMs": 2.74,
    "cartaRssMiB": 3.4,
    "ferrodocMs": 2.20,
    "ferrodocRssMiB": 2.3,
    "pandocMs": 29.94,
    "pandocRssMiB": 36.7,
}

# key, name, version, size of the stripped ARM64 binary in bytes.
COMPETITOR_TOOLS = [
    ("weavon", "Weavon", COMPETITOR_WEAVON, 9256784),
    ("carta", "Carta", "0.0.16", 11523152),
    ("ferrodoc", "ferrodoc", "1.0.1", 4915952),
    ("pandoc", "Pandoc", COMPETITOR_PANDOC, 195352064),
]

# For each tool: (median wall ms, peak RSS MiB, difference). The difference
# is None when the output is byte-equal to Pandoc 3.13, a sentence when it
# differs, and REFERENCE for Pandoc itself. A tool not measured or unsupported
# in the v0.2.0 run has UNSUPPORTED and a sentence instead of the tuple.
REFERENCE = "reference"
UNSUPPORTED = "unsupported"
_API_HEADER = "Only the pandoc-api-version header differs."
_MATH_CARTA = "Math comes out as spans by default, while Pandoc 3.13 writes MathML."
_MATH_FERRODOC = "Math comes out as spans, and ferrodoc has no MathML option."
_MD_CARTA = "A footnote reference becomes a link."
_NOT_RUN_V020 = "Not included in the 2026-12-04 quiet run."

COMPETITOR_CASES = [
    ("cm-json", "CommonMark to JSON", "1 MB", {
        "weavon": (28.51, 27.1, None), "carta": (50.32, 49.4, None), "ferrodoc": (44.59, 47.3, _API_HEADER), "pandoc": (762.98, 229.3, REFERENCE)}),
    ("html-json", "HTML to JSON", "1 MB", {
        "weavon": (19.53, 20.0, None), "carta": (25.17, 39.6, "A code block gets its classes twice."), "ferrodoc": (UNSUPPORTED, _NOT_RUN_V020), "pandoc": (807.27, 383.2, REFERENCE)}),
    ("json-json", "JSON to JSON", "1 MB", {
        "weavon": (7.87, 9.3, None), "carta": (9.71, 11.2, None), "ferrodoc": (12.36, 11.1, None), "pandoc": (129.86, 141.4, REFERENCE)}),
    ("json-html", "JSON to HTML", "1 MB", {
        "weavon": (13.95, 11.1, None), "carta": (10.93, 12.0, _MATH_CARTA), "ferrodoc": (33.43, 14.8, _MATH_FERRODOC), "pandoc": (247.40, 155.0, REFERENCE)}),
    ("json-html-plain", "JSON to HTML, no highlighting", "1 MB", {
        "weavon": (9.52, 10.2, None), "carta": (10.79, 11.6, _MATH_CARTA), "ferrodoc": (29.56, 14.6, _MATH_FERRODOC), "pandoc": (202.81, 149.3, REFERENCE)}),
    ("json-latex", "JSON to LaTeX", "1 MB", {
        "weavon": (14.41, 10.7, None), "carta": (13.21, 12.5, None), "ferrodoc": (16.60, 11.2, None), "pandoc": (220.34, 153.6, REFERENCE)}),
    ("json-latex-plain", "JSON to LaTeX, no highlighting", "1 MB", {
        "weavon": (9.89, 9.9, None), "carta": (14.20, 12.2, None), "ferrodoc": (16.12, 11.0, None), "pandoc": (182.80, 151.9, REFERENCE)}),
    ("md-html", "Markdown to HTML", "1 MB", {
        "weavon": (62.61, 29.3, None), "carta": (62.97, 51.1, _MD_CARTA), "ferrodoc": (UNSUPPORTED, _NOT_RUN_V020), "pandoc": (2300.01, 262.2, REFERENCE)}),
    ("md-html-plain", "Markdown to HTML, no highlighting", "1 MB", {
        "weavon": (44.82, 28.2, None), "carta": (63.91, 50.8, _MD_CARTA), "ferrodoc": (UNSUPPORTED, _NOT_RUN_V020), "pandoc": (2227.26, 249.5, REFERENCE)}),
    ("latex-json", "LaTeX to JSON", "1 MB", {
        "weavon": (26.06, 27.3, None), "carta": (41.28, 37.9, "The text ^count-1 loses its caret."), "ferrodoc": (UNSUPPORTED, "ferrodoc has no LaTeX reader."), "pandoc": (574.36, 152.5, REFERENCE)}),
    ("docx-json", "DOCX to JSON", "106 KB", {
        "weavon": (54.65, 35.9, None), "carta": (95.48, 120.1, "A link loses its title."), "ferrodoc": (UNSUPPORTED, _NOT_RUN_V020), "pandoc": (1805.26, 463.2, REFERENCE)}),
]

COMPETITOR_NOTES = [
    "All rows in this table come from the 2026-12-04 run of Weavon v0.2.0, Carta 0.0.16, ferrodoc 1.0.1, and Pandoc 3.13. Weavon v0.3.0 was measured against Pandoc 3.14 on 2026-12-07, in the wall time table below.",
    "In this run, Weavon v0.2.0 ran 15.3x to 49.7x as fast as Pandoc 3.13 in median wall time and used 5.6x to 19.2x lower peak RSS while writing identical bytes in all 11 cases.",
    "Weavon v0.2.0 is faster than Carta 0.0.16 on 9 of 11 workloads and uses lower peak RSS than Carta on all 11 of 11 workloads (1.08x to 3.35x lower RSS).",
    "Carta 0.0.16 is 3.02 ms faster on highlighted JSON to HTML (10.93 vs 13.95 ms, though Carta skips MathML by default) and 1.20 ms faster on highlighted JSON to LaTeX (13.21 vs 14.41 ms) because weavon-highlight compiles with opt-level z to keep the single binary small.",
    "Compared with Weavon v0.1.0, v0.2.0 shrinks the stripped ARM64 binary by 120.7 KB (9,256,784 B vs 9,377,520 B), speeds up CommonMark to JSON by 1.73x (28.51 vs 49.37 ms), and cuts LaTeX to JSON peak RSS from 36.5 to 27.3 MiB.",
    "Against ferrodoc 1.0.1 across the 6 measured workloads, Weavon v0.2.0 is faster and uses lower peak RSS in all 6 of 6 cases while matching Pandoc 3.13 byte for byte in all 6 (ferrodoc matches 3 of 6 and has no LaTeX reader).",
    "On cold start (--version), Weavon v0.2.0 takes 2.65 ms and 2.5 MiB RSS against 2.74 ms for Carta 0.0.16 and 29.94 ms for Pandoc 3.13, while ferrodoc 1.0.1 starts in 2.20 ms (2.3 MiB) because it omits the LaTeX reader, Lua 5.4, citeproc, PDF, Office, and the HTTP server.",
]
# facts:history-end

# CLI subcommands (checked against `weavon --help`).
COMMANDS = [
    ("weavon init --template", "Scaffold a paper, resume, book, slides, invoice, or report project.", "./better-pandoc.html#workflows"),
    ("weavon build", "Build folders or multi-target books (`pdf`, `epub`, `docx`, `html` plus `search.json`).", "./better-pandoc.html#workflows"),
    ("weavon watch", "Rebuild automatically when an input or `x_include` file changes.", "./better-pandoc.html#workflows"),
    ("weavon preview", "Start a local hot-reload browser preview for HTML, slides, or PDF.", "./weavon-lsp.html"),
    ("weavon extract", "Extract documents, web URLs, or OCR-backed PDFs to Markdown, JSON, or chunks.", "./pdf-to-markdown-rust.html"),
    ("weavon chunk", "Split documents into token-estimated JSON Lines chunks with heading paths.", "./llm-rag-pipeline.html"),
    ("weavon diff", "Compare versions semantically into Word tracked changes, PDF redlines, or HTML.", "./docx-diff-tracked-changes.html"),
    ("weavon redact", "Scrub PII, secrets, and EXIF, PNG, or GIF metadata deterministically.", "./markitdown-alternative.html"),
    ("weavon lint", "Check accessibility and DocOps rules with text, JSON, or SARIF 2.1.0 output.", "./better-pandoc.html#quality"),
    ("weavon fmt", "Format Markdown and refuse output that alters the parsed AST.", "./better-pandoc.html#quality"),
    ("weavon mcp", "Run the Model Context Protocol server over stdio or Streamable HTTP.", "./weavon-mcp.html"),
    ("weavon lsp", "Run the Language Server Protocol server with diagnostics, outline, and preview.", "./weavon-lsp.html"),
    ("weavon server", "Drop in for `pandoc-server` with sandboxed Lua and raw-byte `/v1/convert` routes.", "./pandoc-server-rust.html"),
    ("weavon git-setup", "Configure Git textconv diffs for Office and PDF files in one command.", "./docx-to-markdown.html"),
    ("weavon setup", "Link Weavon as `pandoc` (`--as-pandoc`) or download SHA-256 verified font packs.", "./install.html"),
    ("weavon doctor", "Inspect the local environment, PDF engines, and installed font packs.", "./install.html"),
]

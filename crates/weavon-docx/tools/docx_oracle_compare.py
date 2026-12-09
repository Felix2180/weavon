#!/usr/bin/env python3
"""Run Pandoc and weavon on the DOCX test inputs that the crate tests saved.

Make the inputs first:

    WEAVON_DOCX_ORACLE_DUMP=DIR cargo test -p weavon-docx

Each case folder DIR/<test>/<NN>/ has an input, an `args` file and an `env`
file (see crates/weavon-docx/src/oracle_dump.rs). A reader case compares the
standard output of both programs. A writer case compares each part of the two
DOCX archives, or with --measure only the image extents, the grid columns and
the table widths of word/document.xml. A difference that Weavon makes on
purpose (the KNOWN table) gives a KNOWN row. The script prints one row for
each case and a total, and exits with 1 when a case fails, when an input is
missing, or when no case matches. --seed-bad changes each weavon output, so
that each case must fail: a check of the script itself.

Environment: WEAVON_ORACLE_PANDOC (the Pandoc 3.14 binary) and WEAVON_BIN
(the weavon binary).
"""

import argparse
import os
import re
import subprocess
import sys
import tempfile
import zipfile
from pathlib import Path

TIME_PARTS = {"docProps/core.xml"}
# Parts that come from the reference document. Weavon does not ship the
# GPL-licensed reference.docx of Pandoc (docs/ISSUES.md I-DATA-02 and
# I-DOCX-W01), so these parts differ when the case gives no reference document.
REFERENCE_PARTS = {
    "docProps/app.xml",
    "word/fontTable.xml",
    "word/styles.xml",
    "word/theme/theme1.xml",
    "word/webSettings.xml",
}
# Pandoc takes this part from its own reference.docx also when the case gives
# a reference document: the oracle output has the zoom and rsid settings that
# the given reference document does not have.
PANDOC_DATA_PARTS = {"word/settings.xml"}

# Differences that Weavon makes on purpose. Each key is a case and a problem
# key; the value is the reason. A case whose problems are all here is KNOWN.
KNOWN = {
    ("reader_tests.notes_with_the_same_id_expand_until_the_reference_cycles/00", "exit"): (
        "Pandoc exhausts its 3 GB heap; Weavon stops at the note cycle (docs/ISSUES.md I-DOCX-01)"
    ),
    ("writer.tests.compat_image_extents_match_pandoc/00", "extent[38]"): (
        "Pandoc writes 91439999999085600; Weavon clamps to ST_PositiveCoordinate (test comment)"
    ),
    ("writer.tests.compat_image_extents_match_pandoc/00", "extent[39]"): (
        "Pandoc writes a value of 309 digits; Weavon writes 0 (test comment)"
    ),
    ("writer.tests.compat_image_text_width_follows_the_first_section_of_the_reference/07", "extent[0]"): (
        "Pandoc writes a negative extent; Weavon writes 0 (test comment)"
    ),
    ("writer.tests.compat_table_grid_matches_pandoc/08", "grid"): (
        "Pandoc writes negative widths; Weavon writes equal positive widths (test comment)"
    ),
    ("writer.tests.compat_table_grid_matches_pandoc/08", "tblW"): (
        "Pandoc writes a negative table width; Weavon writes auto (test comment)"
    ),
}


def measurements(xml):
    """Returns the measured values of word/document.xml: image extents,
    table grid columns and table widths."""
    extents = re.findall(r'<wp:extent cx="(-?\d+)" cy="(-?\d+)"', xml)
    grid = re.findall(r'<w:gridCol w:w="(-?\d+)"', xml)
    widths = re.findall(r"<w:tblW [^>]*/>", xml)
    return {"extent": extents, "grid": grid, "tblW": widths}


def compare_measurements(oracle, weavon, seed_bad):
    a = measurements(archive_parts(oracle)["word/document.xml"].decode())
    b = measurements(archive_parts(weavon)["word/document.xml"].decode())
    if seed_bad:
        b["extent"].append(("seed", "seed"))
    problems = []
    if len(a["extent"]) != len(b["extent"]):
        problems.append(("extent", f"{len(a['extent'])} vs {len(b['extent'])} extents"))
    for index, (x, y) in enumerate(zip(a["extent"], b["extent"])):
        if x != y:
            problems.append((f"extent[{index}]", f"oracle {x} weavon {y}"))
    for key in ("grid", "tblW"):
        if a[key] != b[key]:
            problems.append((key, f"oracle {a[key]} weavon {b[key]}"))
    count = sum(len(values) for values in a.values())
    return problems, count


def run(command, cwd, env):
    try:
        result = subprocess.run(command, cwd=cwd, env=env, capture_output=True, timeout=120)
    except subprocess.TimeoutExpired:
        return "timeout", b"", b"no exit after 120 s"
    return result.returncode, result.stdout, result.stderr


def archive_parts(path):
    with zipfile.ZipFile(path) as archive:
        return {name: archive.read(name) for name in archive.namelist()}


def compare_archives(oracle, weavon, has_epoch, has_reference):
    a = archive_parts(oracle)
    b = archive_parts(weavon)
    problems = []
    for name in sorted(set(a) | set(b)):
        if name in TIME_PARTS and not has_epoch:
            continue
        if name in PANDOC_DATA_PARTS or (name in REFERENCE_PARTS and not has_reference):
            continue
        if name not in a or name not in b:
            problems.append((name, f"only in {'oracle' if name in a else 'weavon'}"))
        elif a[name] != b[name]:
            problems.append((name, "differs"))
    return problems


def verdict(case_id, problems, passed):
    """Returns (state, detail) for a list of (key, text) problems."""
    if not problems:
        return "PASS", passed
    detail = "; ".join(f"{key}: {text}" for key, text in problems)
    reasons = [KNOWN.get((case_id, key)) for key, _ in problems]
    if all(reasons):
        return "KNOWN", detail + " -- " + "; ".join(dict.fromkeys(reasons))
    return "FAIL", detail


def check_case(case, oracle, weavon, to, measure, seed_bad):
    """Returns (state, detail) for one case folder."""
    case_id = f"{case.parent.name}/{case.name}"
    if (case / "skip").exists():
        return "SKIP", (case / "skip").read_text().strip()
    args_file = case / "args"
    if not args_file.exists():
        return "FAIL", "missing args file"
    args = args_file.read_text().splitlines()
    env = dict(os.environ, GHCRTS="-M3g")
    env.pop("SOURCE_DATE_EPOCH", None)
    for line in (case / "env").read_text().splitlines():
        key, _, value = line.partition("=")
        env[key] = value
    has_epoch = "SOURCE_DATE_EPOCH" in env
    if (case / "input.docx").exists():
        command = args + ["-t", to] + (["--wrap=none"] if to != "json" else [])
        a = run([oracle] + command, case, env)
        b = run([weavon, "--compat=pandoc-3.14"] + command, case, env)
        if seed_bad:
            b = (b[0], b[1] + b"seed", b[2])
        if a[0] != b[0]:
            return verdict(case_id, [("exit", f"{a[0]} vs {b[0]}: {a[2][:120]!r} {b[2][:120]!r}")], "")
        if a[1] != b[1]:
            return verdict(case_id, [("stdout", f"differs ({len(a[1])} vs {len(b[1])} bytes)")], "")
        return "PASS", f"both exit {a[0]}, {len(a[1])} equal bytes"
    if (case / "input.json").exists():
        with tempfile.TemporaryDirectory() as tmp:
            outputs = []
            for name, program in (("oracle", [oracle]), ("weavon", [weavon, "--compat=pandoc-3.14"])):
                out = Path(tmp) / f"{name}.docx"
                command = [str(out) if arg == "out.docx" else arg for arg in args]
                code, _, err = run(program + command, case, env)
                if code != 0:
                    return "FAIL", f"{name} exit {code}: {err[:200]!r}"
                outputs.append(out)
            if measure:
                problems, count = compare_measurements(outputs[0], outputs[1], seed_bad)
                return verdict(case_id, problems, f"{count} measured values equal")
            if seed_bad:
                with zipfile.ZipFile(outputs[1], "a") as archive:
                    archive.writestr("seed.xml", b"seed")
            has_reference = any(arg.startswith("--reference-doc=") for arg in args)
            problems = compare_archives(outputs[0], outputs[1], has_epoch, has_reference)
            skipped = [] if has_epoch else ["docProps/core.xml (clock time)"]
            skipped += ["word/settings.xml"] if has_reference else ["the reference-document parts"]
            return verdict(case_id, problems, f"parts equal, not compared: {', '.join(skipped)}")
    return "FAIL", "missing input"


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("dump", type=Path)
    parser.add_argument("--only", action="append", default=[], help="a part of the test name; repeat for more")
    parser.add_argument("--to", default="json", help="output format of a reader case (default json)")
    parser.add_argument(
        "--measure", action="store_true", help="for a writer case, compare only image extents, grid columns and table widths"
    )
    parser.add_argument("--seed-bad", action="store_true", help="change the weavon output; each case must fail")
    options = parser.parse_args()
    oracle = os.environ.get("WEAVON_ORACLE_PANDOC")
    weavon = os.environ.get("WEAVON_BIN")
    if not oracle or not weavon:
        sys.exit("set WEAVON_ORACLE_PANDOC and WEAVON_BIN")
    cases = sorted(path for path in options.dump.glob("*/*") if path.is_dir())
    if options.only:
        cases = [case for case in cases if any(part in case.parent.name for part in options.only)]
    counts = {"PASS": 0, "FAIL": 0, "KNOWN": 0, "SKIP": 0}
    for case in cases:
        state, detail = check_case(case, oracle, weavon, options.to, options.measure, options.seed_bad)
        counts[state] += 1
        print(f"{state}\t{case.parent.name}/{case.name}\t{detail}")
    print("total: " + " ".join(f"{state} {count}" for state, count in counts.items()))
    if not cases:
        print("no case matches", file=sys.stderr)
        sys.exit(1)
    sys.exit(1 if counts["FAIL"] else 0)


if __name__ == "__main__":
    main()

"""The measured facts of the Weavon website.

Each number here comes from a receipt in the repository:

- `spec/capabilities.json`, `spec/corpus.json` and `spec/pandoc-testsuite.json`
  (read at build time by `build_site.py`),
- `PROGRESS.md` (server matrix, Lua inventory, highlighting),
- `docs/BENCHMARKS.md` (all benchmark tables, copied without a change),
- `README.md` (install, features, differences from Pandoc).

`tools/measure/test_site_seo.py` checks the release rows against the raw
data in `benchmarks/results/0.1.0-macos-arm64.json`.
"""

from __future__ import annotations

SITE_COMMIT = "121d2fd32da6b5ae88cb16a29abb38758828fc16"
SITE_DATE = "2026-12-01"
WEAVON_VERSION = "0.1.0"
PANDOC_VERSION = "3.13"

# The release and the date of the conformance measurement (README "Status").
MEASURED_RELEASE = f"v{WEAVON_VERSION}"
MEASURED_DATE = "2026-11-30"

CONFORMANCE = {
    "passing": 65891,
    "total": 65937,
    "byteIdentical": 65776,
    "skipped": 420,
    "deliberate": 46,
    "regressions": 0,
    "note": "Each of the 46 deliberate units has a GPL data part or an oracle crash.",
}

SERVER = {
    "parityGroups": 25,
    "parityGroupsEqual": 25,
    "checks": 50,
    "checksEqual": 50,
    "contractCases": 120,
    "contractCasesEqual": 120,
    "matrixEqual": 67813,
    "matrixTotal": 67828,
    "deliberate": 15,
    "deliberateGroups": [
        {"id": "I-JSON-01", "units": 6, "reason": "The oracle crashes in the Haskell library scientific on extreme JSON integer exponents."},
        {"id": "I-SERVER-04", "units": 8, "reason": "The server nesting limit of Weavon stops input that Pandoc reads without a limit."},
        {"id": "I-CLI-09", "units": 1, "reason": "The version text names Weavon."},
    ],
}

LUA = {"equal": 468, "total": 468}
HIGHLIGHT_LANGUAGES = 137
PANDOC_HIGHLIGHT_NAMES = 194
CRATES = 47

# The differences that a user can see (README "Differences from Pandoc").
DIFFERENCES = [
    ("Default citation style", "The built-in style and locales are Weavon's own work. Some citations can differ from Pandoc's default.csl.", "Use --csl with the style that you need."),
    ("DOCX, ODT, FODT, and PPTX styles", "Weavon writes its own default styles, because the reference documents of Pandoc are GPL. The output bytes differ.", "Use --reference-doc with your reference document."),
    ("EPUB stylesheet", "Weavon uses its own default stylesheet.", "Use --css."),
    ("Translated labels", "Weavon has its own labels (for example Abstract) for 107 language tags. Some labels differ from Pandoc.", "Put translation files in DATADIR/translations/."),
    ("Syntax highlighting", "Weavon has built-in definitions for 137 languages. Pandoc lists 194 language names. Code in a language without a definition is plain text.", "Use --syntax-definition FILE.xml with a KDE definition."),
    ("--print-default-data-file", "Templates and some built-in data are available. Pandoc translation files are not.", "Get other files from the Pandoc distribution."),
    ("Shell completion", "Weavon makes its own completion scripts.", "None."),
    ("Limits", "Weavon stops with an error at limits for nesting depth, input size, table size, and archive size. Pandoc can use all memory or run without end on such input.", "None for normal documents."),
    ("Error messages", "Weavon does not print the Haskell call stack lines of Pandoc. Some JSON and YAML error texts differ.", "None."),
]

# docs/BENCHMARKS.md, the wall time of the v0.1.0 command-line program on
# 1 MB inputs, median of 15 runs. Peak RSS is the median of 5 runs.
WALL_METHOD = {
    "date": "2026-12-01",
    "machine": "MacBookPro17,1, Apple M1, 16 GiB memory, external exFAT drive",
    "os": "macOS 27.0.1 (arm64)",
    "weavonBuild": "dist profile: opt-level z, fat LTO, codegen-units 1, stripped, panic unwind. The crates on the benchmark paths keep opt-level 3.",
    "pandoc": "pandoc 3.13, the official arm64 macOS release binary, run with env -u GHCRTS",
    "runs": "2 warm-up runs, then 15 timed runs that alternate between the programs. Peak RSS is the median of 5 runs under /usr/bin/time -l.",
    "binaryLocation": "A copy in /tmp (APFS). The inputs are on the exFAT drive.",
    "output": "The --compat=pandoc-3.13 output is byte-equal to Pandoc 3.13 in each case.",
}

WALL_ROWS = [
    ("Startup (--version)", 4.4, 34.7, 3.7, 36.6),
    ("CommonMark to JSON", 36.4, 597.5, 82.1, 229.3),
    ("HTML to JSON", 32.3, 739.8, 58.4, 383.2),
    ("JSON to HTML", 22.2, 242.6, 30.4, 155.0),
    ("JSON to LaTeX", 20.6, 225.8, 28.7, 153.7),
    ("Markdown to HTML", 136.2, 2235.4, 131.1, 263.2),
    ("Markdown to HTML, no highlighting", 116.9, 2029.2, 127.4, 251.5),
    ("LaTeX to JSON", 88.6, 566.4, 102.8, 152.5),
    ("DOCX (108,533 bytes) to JSON", 224.2, 1752.6, 231.9, 463.3),
]

BINARY_SIZES = [
    ("Weavon v0.1.0 (dist)", 13360368),
    ("Weavon before the size work (dist)", 20328976),
    ("Pandoc 3.13 release binary", 195370176),
]

IN_PROCESS_ROWS = [
    ("CommonMark to JSON", 26.1, 36.4),
    ("HTML to JSON", 23.4, 32.3),
    ("JSON to HTML", 13.2, 22.2),
    ("JSON to LaTeX", 11.7, 20.6),
]

WASM_BUNDLES = [
    ("Core (Markdown and HTML)", 5079730, 2053977),
    ("Core with the pdf feature (PDF writer and reader)", 5595198, 2240817),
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
    "md-to-docx compares word/document.xml. The two files are equal after the removal of the whitespace between tags. The other DOCX parts come from the reference document of Weavon, which does not copy the GPL reference document of Pandoc.",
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

# Published reference numbers for Carta (wall time, 1 MB inputs). Carta was
# not installed and not run on the test machine. ferrodoc was not installed,
# and no ferrodoc number is available.
REFERENCE_ROWS = [
    ("CommonMark to JSON", 36.4, 46.0),
    ("HTML to JSON", 32.3, 69.0),
    ("JSON to HTML", 22.2, 6.6),
    ("JSON to LaTeX", 20.6, 7.3),
]

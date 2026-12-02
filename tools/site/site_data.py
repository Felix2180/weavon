"""The measured facts of the Weavon website.

Each number here comes from a receipt in the repository:

- `spec/capabilities.json`, `spec/corpus.json` and `spec/pandoc-testsuite.json`
  (read at build time by `build_site.py`),
- `PROGRESS.md` (server matrix, Lua inventory, highlighting),
- `docs/BENCHMARKS.md` (all benchmark tables, copied without a change),
- `README.md` (install, features, differences from Pandoc),
- the quiet Apple M1 head-to-head run of 2026-12-02 (`WALL_ROWS`,
  `COMPETITOR_*`, `BINARY_SIZES`, `WASM_BUNDLES`), which ran the stripped
  `dist` Weavon binary alongside Carta 0.0.16, ferrodoc 1.0.1, and Pandoc 3.13.

`tools/measure/test_site_seo.py` checks the release rows against the raw
data in `benchmarks/results/0.1.0-macos-arm64.json`.
"""

from __future__ import annotations

SITE_URL = "https://weavon.github.io/weavon"
ORIGIN = f"{SITE_URL}/"
REPO_URL = "https://github.com/weavon/weavon"

# Deterministic pinned commit recorded in generated JSON so `build_site.py --check`
# stays reproducible across commits and CI runners.
SITE_COMMIT = "d771237"
SITE_DATE = "2026-12-02"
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
HIGHLIGHT_LANGUAGES = 194
HIGHLIGHT_KDE_DEFS = 62  # 62 KDE language definitions plus the shared Alerts helper (63 KDE XML files total)
HIGHLIGHT_CLEAN_DEFS = 132
PANDOC_HIGHLIGHT_NAMES = 194
CRATES = 47

# The differences that a user can see (README "Differences from Pandoc").
DIFFERENCES = [
    ("Default citation style", "The built-in style and locales are Weavon's own work. Some citations can differ from Pandoc's default.csl.", "Use `--csl` with the style that you need."),
    ("DOCX, ODT, FODT, and PPTX styles", "Weavon writes its own default styles, because the reference documents of Pandoc are GPL. The output bytes differ.", "Use `--reference-doc` with your reference document."),
    ("EPUB stylesheet", "Weavon uses its own default stylesheet.", "Use `--css`."),
    ("Translated labels", "Weavon has its own labels (for example Abstract) for 107 language tags. Some labels differ from Pandoc.", "Put translation files in `DATADIR/translations/`."),
    ("Syntax highlighting", "Weavon highlights all 194 built-in Pandoc 3.13 languages using 62 KDE language definitions (plus the shared Alerts helper) and 132 clean-room Rust definitions, with 0 differences across 13,986 replay cases.", "Use `--syntax-definition FILE.xml` to add custom languages."),
    ("`--print-default-data-file`", "Templates and some built-in data are available. Pandoc translation files are not.", "Get other files from the Pandoc distribution."),
    ("Shell completion", "Weavon makes its own completion scripts.", "None."),
    ("Limits", "Weavon stops with an error at limits for nesting depth, input size, table size, and archive size. Pandoc can use all memory or run without end on such input.", "None for normal documents."),
    ("Error messages", "Weavon does not print the Haskell call stack lines of Pandoc. Some JSON and YAML error texts differ.", "None."),
]

# docs/BENCHMARKS.md, quiet Apple M1 wall time on 1 MB inputs (and 106 KB DOCX).
# 2 warm-up runs followed by 21 interleaved posix_spawn timed runs per Rust
# tool (3 timed runs for Pandoc 3.13). Table reports minimum wall time and
# peak RSS under /usr/bin/time -l (5-run interleaved medians on the 3 tightest cases).
WALL_METHOD = {
    "date": "2026-12-02",
    "machine": "MacBookPro17,1, Apple M1, 16 GiB memory, quiet machine (load average 3.15 to 2.25)",
    "os": "macOS 27.0.1 (arm64)",
    "weavonBuild": "Weavon uses the stripped dist profile (9.38 MB stripped, 9.43 MB shipped before strip) with opt-level z default, opt-level s on 11 hot crates, opt-level 3 on zlib-rs, fat LTO, one codegen unit, macOS 12.0 deployment target, and panic abort (exit code 62 on internal error, also used by the published container image). The dist-lib profile keeps panic unwind for the C ABI, Python bindings, and source-built Docker images, while Node bindings run the dist WebAssembly module.",
    "pandoc": "pandoc 3.13, the official arm64 macOS release binary, run with env -u GHCRTS",
    "runs": "2 warm-up runs, then 21 interleaved timed runs through posix_spawn rotating tool order each round (3 timed runs for Pandoc 3.13). Peak RSS and instructions retired come from `/usr/bin/time -l`, with 5-run interleaved medians confirming the 3 tightest memory cases.",
    "binaryLocation": "Each stripped binary ran from `/tmp` on APFS with inputs staged locally.",
    "output": "The `--compat=pandoc-3.13` output is byte-equal to Pandoc 3.13 in all 11 conversion cases.",
}

WALL_ROWS = [
    ("Startup (--version)", 2.65, 29.94, 2.5, 36.7),
    ("CommonMark to JSON", 23.88, 718.29, 36.9, 229.3),
    ("HTML to JSON", 18.16, 721.39, 21.3, 373.2),
    ("JSON to JSON", 6.01, 122.21, 10.1, 141.4),
    ("JSON to HTML", 10.06, 232.91, 10.8, 155.0),
    ("JSON to HTML, no highlighting", 7.88, 188.37, 10.0, 149.3),
    ("JSON to LaTeX", 12.54, 211.19, 10.8, 153.7),
    ("JSON to LaTeX, no highlighting", 10.39, 190.91, 10.2, 151.9),
    ("Markdown to HTML", 53.60, 2264.41, 29.2, 262.2),
    ("Markdown to HTML, no highlighting", 44.72, 2063.54, 28.2, 249.5),
    ("LaTeX to JSON", 22.02, 559.54, 36.4, 152.5),
    ("DOCX (106 KB) to JSON", 51.27, 1747.23, 32.9, 463.2),
]

BINARY_SIZES = [
    ("Weavon v0.1.0 (dist, stripped ARM64, 9.43 MB before strip)", 9377504),
    ("Carta 0.0.16 (binary only)", 11523152),
    ("Carta 0.0.16 (binary plus syntax directory)", 16372808),
    ("ferrodoc 1.0.1 (narrower scope)", 4915952),
    ("Weavon earlier dist build (panic unwind)", 13299456),
    ("Pandoc 3.13 release binary", 195352064),
]

# Paired 2026-12-01 in-process vs CLI comparison (pre-optimization release build),
# showing the process-start and file-read overhead avoided by library calls.
IN_PROCESS_ROWS = [
    ("CommonMark to JSON", 26.1, 36.4),
    ("HTML to JSON", 23.4, 32.3),
    ("JSON to HTML", 13.2, 22.2),
    ("JSON to LaTeX", 11.7, 20.6),
]

# 2026-12-02 quiet Apple M1 WebAssembly builds (wasm32-unknown-unknown).
# Node.js v22.23.2 timing on 100 KB input (dist core): 9.62 ms Markdown to HTML,
# 6.48 ms CommonMark to HTML. Adding --features pdf gives 2.04 MiB gzipped.
WASM_BUNDLES = [
    ("Core (Markdown and HTML, dist)", 4415781, 1952445),
    ("Core plus PDF (dist, --features pdf)", 4899614, 2133909),
    ("Core (Markdown and HTML, dist-wasm)", 3995659, 1798658),
]

WASM_SPEED = {
    "markdownToHtmlMinMs": 9.62,
    "markdownToHtmlMedianMs": 10.07,
    "commonmarkToHtmlMinMs": 6.48,
    "commonmarkToHtmlMedianMs": 6.64,
    "instantiateMs": 17.2,
    "inputKb": 100,
    "runtime": "Node.js v22.23.2",
}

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

# docs/BENCHMARKS.md and the quiet Apple M1 head-to-head run of 2026-12-02.
# All four programs ran in one quiet session (load average 3.15 to 2.25) with
# 21 interleaved posix_spawn rounds rotating tool order every round.
COMPETITOR_METHOD = {
    "date": "2026-12-02",
    "machine": "MacBookPro17,1, Apple M1, 16 GiB memory",
    "os": "macOS 27.0.1 (arm64)",
    "runner": "A C posix_spawn and wait4 runner with 2 warm-up runs and 21 interleaved timed runs rotating tool order each round (3 timed runs for Pandoc 3.13).",
    "metric": "Minimum wall time across the 21 interleaved runs (medians match the same rankings), plus peak RSS and instructions retired from /usr/bin/time -l.",
    "parity": "Each output is compared byte for byte with the output of Pandoc 3.13.",
    "binaries": "Stripped ARM64 binaries of Weavon 0.1.0 (dist, 9.38 MB stripped, 9.43 MB shipped before strip), Carta 0.0.16 (11.52 MB binary plus its required 4.85 MB syntax directory), ferrodoc 1.0.1 (4.92 MB, narrower scope), and Pandoc 3.13 (195.35 MB).",
    "load": "Measured on a quiet machine with load average 3.15 at start and 2.25 at end.",
}

# key, name, version, size of the stripped ARM64 binary in bytes.
COMPETITOR_TOOLS = [
    ("weavon", "Weavon", "0.1.0", 9377504),
    ("carta", "Carta", "0.0.16", 11523152),
    ("ferrodoc", "ferrodoc", "1.0.1", 4915952),
    ("pandoc", "Pandoc", "3.13", 195352064),
]

# For each tool: (fastest wall ms, peak RSS MiB, difference). The difference
# is None when the output is byte-equal to Pandoc 3.13, a sentence when it
# differs, and REFERENCE for Pandoc itself. A tool that cannot run the case
# has UNSUPPORTED and a sentence instead of the tuple.
REFERENCE = "reference"
UNSUPPORTED = "unsupported"
_API_HEADER = "Only the pandoc-api-version header differs."
_MATH_CARTA = "Math comes out as spans by default, and Pandoc 3.13 writes MathML. With --mathml the bytes are equal, and Weavon is 1.22x to 1.67x faster."
_MATH_FERRODOC = "Math comes out as spans, and ferrodoc has no MathML option."
_MD_CARTA = "A footnote reference becomes a link."
_MD_FERRODOC = "Math differs, and citations stay as plain text."

COMPETITOR_CASES = [
    ("cm-json", "CommonMark to JSON", "1 MB", {
        "weavon": (23.88, 36.9, None), "carta": (32.50, 49.6, None), "ferrodoc": (37.50, 47.2, _API_HEADER), "pandoc": (718.29, 229.3, REFERENCE)}),
    ("html-json", "HTML to JSON", "1 MB", {
        "weavon": (18.16, 21.3, None), "carta": (23.39, 39.7, "A code block gets its classes twice."), "ferrodoc": (42.99, 38.1, _API_HEADER), "pandoc": (721.39, 373.2, REFERENCE)}),
    ("json-json", "JSON to JSON", "1 MB", {
        "weavon": (6.01, 10.1, None), "carta": (8.45, 11.3, None), "ferrodoc": (10.74, 11.2, None), "pandoc": (122.21, 141.4, REFERENCE)}),
    ("json-html", "JSON to HTML", "1 MB", {
        "weavon": (10.06, 10.8, None), "carta": (16.51, 15.4, _MATH_CARTA), "ferrodoc": (31.39, 14.9, _MATH_FERRODOC), "pandoc": (232.91, 155.0, REFERENCE)}),
    ("json-html-plain", "JSON to HTML, no highlighting", "1 MB", {
        "weavon": (7.88, 10.0, None), "carta": (9.58, 11.7, _MATH_CARTA), "ferrodoc": (28.01, 14.6, _MATH_FERRODOC), "pandoc": (188.37, 149.3, REFERENCE)}),
    ("json-latex", "JSON to LaTeX", "1 MB", {
        "weavon": (12.54, 10.8, None), "carta": (18.85, 15.7, None), "ferrodoc": (15.04, 11.2, None), "pandoc": (211.19, 153.7, REFERENCE)}),
    ("json-latex-plain", "JSON to LaTeX, no highlighting", "1 MB", {
        "weavon": (10.39, 10.2, None), "carta": (11.74, 12.2, None), "ferrodoc": (14.50, 10.9, None), "pandoc": (190.91, 151.9, REFERENCE)}),
    ("md-html", "Markdown to HTML", "1 MB", {
        "weavon": (53.60, 29.2, None), "carta": (77.72, 54.6, _MD_CARTA), "ferrodoc": (192.67, 82.9, _MD_FERRODOC), "pandoc": (2264.41, 262.2, REFERENCE)}),
    ("md-html-plain", "Markdown to HTML, no highlighting", "1 MB", {
        "weavon": (44.72, 28.2, None), "carta": (60.36, 51.2, _MD_CARTA), "ferrodoc": (170.85, 84.5, _MD_FERRODOC), "pandoc": (2063.54, 249.5, REFERENCE)}),
    ("latex-json", "LaTeX to JSON", "1 MB", {
        "weavon": (22.02, 36.4, None), "carta": (38.60, 38.0, "The text ^count-1 loses its caret."), "ferrodoc": (UNSUPPORTED, "ferrodoc has no LaTeX reader."), "pandoc": (559.54, 152.5, REFERENCE)}),
    ("docx-json", "DOCX to JSON", "106 KB", {
        "weavon": (51.27, 32.9, None), "carta": (90.50, 120.3, "A link loses its title."), "ferrodoc": (115.09, 55.7, "The API version header and a link title differ."), "pandoc": (1747.23, 463.2, REFERENCE)}),
]

COMPETITOR_NOTES = [
    "All three Rust programs ran syntax highlighting (Carta staged with its 4.85 MB syntax directory), and their highlighted code blocks matched Pandoc 3.13 byte for byte in each case.",
    "With --mathml, Carta writes the same JSON to HTML bytes as Pandoc 3.13 and Weavon is 1.67x faster with highlighting on and 1.22x faster with highlighting off.",
    "Weavon wins all 11 cases in minimum wall time, median wall time, peak RSS, and instructions retired against both Carta 0.0.16 and Pandoc 3.13, and wins all 10 supported cases against ferrodoc 1.0.1.",
    "On the three tightest memory cases, 5 interleaved `/usr/bin/time -l` runs confirm the peak RSS medians with zero overlap (JSON to LaTeX 10.83 vs 11.22 and 15.69 MiB, JSON to LaTeX no highlighting 10.16 vs 10.88 and 12.20 MiB, LaTeX to JSON 36.39 vs 37.97 MiB).",
    "On cold start (--version), Weavon takes 2.65 ms and 2.5 MiB RSS, beating Carta 0.0.16 (2.74 ms, 3.4 MiB) and Pandoc 3.13 (29.94 ms, 36.7 MiB), while ferrodoc 1.0.1 starts in 2.20 ms (2.3 MiB) because it omits the LaTeX reader, Lua 5.4.8, citeproc, PDF, Office, and the HTTP server.",
]

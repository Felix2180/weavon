# Benchmarks

The benchmark tool measures how much CPU time a Weavon program needs. It also
compares two programs, for example a branch and `main`. Gate 6 of
`docs/CONTRIBUTING.md` uses it: the benchmarks of the changed paths must not be
more than 5% slower than `main`.

## Size and speed of v0.1.0

The last size and speed work before the `v0.1.0` tag made the `dist` binary
smaller and the main conversions faster.
These are wall-time measurements of the command-line program, not CPU time, so
they include the process start.

### Method

| Item | Value |
| --- | --- |
| Computer | MacBookPro17,1, Apple M1, 16 GiB memory, external exFAT drive |
| Operating system | macOS 27.0.1 (arm64) |
| Date | 2026-12-01 |
| Weavon | `dist` profile with `opt-level = "z"`, fat LTO, `codegen-units = 1`, stripped, `panic = "unwind"`. The crates on the benchmark paths keep `opt-level = 3`. |
| Pandoc | `pandoc 3.13`, the official `arm64` macOS release binary, run with `env -u GHCRTS` |
| Runs | 2 warm-up runs, then 15 timed runs that alternate between the programs. The table gives the median. Peak RSS is the median of 5 runs under `/usr/bin/time -l`. |
| Binary location | A copy in `/tmp` (APFS). The inputs are on the exFAT drive. |
| Output | `--compat=pandoc-3.13` output is byte-equal to Pandoc 3.13 in each case. |

### Binary size

| Build | Size (bytes) | Size (MiB) |
| --- | ---: | ---: |
| First 0.1.0 measurement (`dist`) | 20,328,976 | 19.4 |
| Before the size and speed work (`dist`) | 22,165,024 | 21.14 |
| `v0.1.0` (`dist`) | 13,360,368 | 12.74 |

The embedded data (syntax definitions, CSL styles and locales, templates) is
compressed in the binary and decompressed on first use.

### Speed and peak memory

| Conversion (1 MB input) | Before | After | Pandoc 3.13 | Peak RSS before | Peak RSS after | Pandoc peak RSS |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Startup, `--version` | 4.0 ms | 4.4 ms | 34.7 ms | 3.0 MiB | 3.7 MiB | 36.6 MiB |
| CommonMark to JSON | 53.8 ms | 36.4 ms | 597.5 ms | 101.5 MiB | 82.1 MiB | 229.3 MiB |
| HTML to JSON | 52.1 ms | 32.3 ms | 739.8 ms | 71.2 MiB | 58.4 MiB | 383.2 MiB |
| JSON to HTML | 33.6 ms | 22.2 ms | 242.6 ms | 36.8 MiB | 30.4 MiB | 155.0 MiB |
| JSON to LaTeX | 28.8 ms | 20.6 ms | 225.8 ms | 34.7 MiB | 28.7 MiB | 153.7 MiB |
| Markdown to HTML | 413.0 ms | 136.2 ms | 2,235.4 ms | 200.5 MiB | 131.1 MiB | 263.2 MiB |
| Markdown to HTML, no highlighting | 365.3 ms | 116.9 ms | 2,029.2 ms | 198.7 MiB | 127.4 MiB | 251.5 MiB |
| LaTeX to JSON | 91.6 ms | 88.6 ms | 566.4 ms | 101.4 MiB | 102.8 MiB | 152.5 MiB |
| DOCX (108,533 bytes) to JSON | 227.9 ms | 224.2 ms | 1,752.6 ms | 278.2 MiB | 231.9 MiB | 463.3 MiB |

The startup is 0.4 ms slower because the size-optimized code touches more
memory pages at start. A second measurement pass with another program order
gave 3.9 ms.

### Conversion in one process

The library has no process start. These are medians of 15 calls of
`weavon::pipeline::convert_bytes` in a `release` build, without the file read.

| Conversion (1 MB input) | In one process | Command line |
| --- | ---: | ---: |
| CommonMark to JSON | 26.1 ms | 36.4 ms |
| HTML to JSON | 23.4 ms | 32.3 ms |
| JSON to HTML | 13.2 ms | 22.2 ms |
| JSON to LaTeX | 11.7 ms | 20.6 ms |

The command line adds the process start, the file read and write, and the
first use of each memory page.

### WebAssembly bundle

| Bundle | Raw bytes | gzip -9 bytes |
| --- | ---: | ---: |
| Core (Markdown and HTML) | 5,079,730 | 2,053,977 |
| Core with the `pdf` feature (PDF writer and reader) | 5,595,198 | 2,240,817 |

Before the size and speed work, the bundles were about 2.25 MB and 2.50 MB gzipped.

## First 0.1.0 measurement

These are the first measurements of Weavon 0.1.0 against Pandoc 3.13, before
the size and speed work. The
raw data is in `benchmarks/results/0.1.0-macos-arm64.json` and
`benchmarks/results/0.1.0-corpus-macos-arm64.json`.

### Machine and programs

| Item | Value |
| --- | --- |
| Computer | MacBookPro17,1, Apple M1 (4 performance cores and 4 efficiency cores), 16 GiB memory, mains power |
| Operating system | macOS 27.0.1 (arm64) |
| Date | 2026-11-30 |
| Weavon | `weavon 0.1.0`, `dist` profile (`lto = "fat"`, `codegen-units = 1`, stripped), built from the code of commit `dce45b3` |
| Pandoc | `pandoc 3.13`, the official `arm64` macOS release binary |
| Pandoc runtime options | `GHCRTS` not set, so Pandoc has no heap limit |
| Load | Other programs of the owner ran during the measurement. The load average was 3.5 to 9.5 on 8 cores. |

The tool measures CPU time (user plus system time of the child process), not
wall time. CPU time changes less with load than wall time.

### Binary size

| Program | Size (bytes) | Size (MiB) |
| --- | ---: | ---: |
| First 0.1.0 measurement (`dist`) | 20,328,976 | 19.4 |
| Pandoc 3.13 | 195,370,176 | 186.3 |

The Weavon binary is 10.4% of the size of the Pandoc binary.

### Summary

| Measurement | Weavon | Pandoc | Weavon / Pandoc |
| --- | ---: | ---: | ---: |
| Startup, `--version`, median CPU | 2.73 ms | 18.36 ms | 0.149 |
| Startup, empty Markdown to HTML, median CPU | 3.33 ms | 19.19 ms | 0.173 |
| Markdown to HTML, 1.29 MB input, median CPU | 556.6 ms | 3,103.1 ms | 0.179 |
| JSON to HTML, 8.19 MB input, median CPU | 245.9 ms | 1,686.7 ms | 0.143 |
| Corpus, 690 conversions in sequence, CPU | 5.82 s | 73.73 s | 0.079 |
| Corpus, median peak memory of one conversion | 7.2 MiB | 109.3 MiB | 0.065 |

On each conversion benchmark, Weavon needs 11% to 25% of the CPU time of
Pandoc. The upper bound of each 95% confidence interval is below 0.26.

### Conversion benchmarks

The manifest is `benchmarks/launch.toml`. Each benchmark has at least 15 timed
runs of each program in alternating order. The input `doc-xN` repeats one
Markdown section N times. The ratio is the estimate of the CPU time of Weavon
divided by the CPU time of Pandoc, with its 95% confidence interval. The tool
gives a ratio only when the two outputs are equal.

| Benchmark | Input bytes | Weavon median CPU (ms) | Pandoc median CPU (ms) | Weavon / Pandoc (95% CI) | Weavon peak MiB (median / max) | Pandoc peak MiB (median / max) | Equal output |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | --- |
| startup-version | 0 | 2.73 | 18.36 | n/a | 2.9 / 2.9 | 36.6 / 36.7 | No |
| startup-empty-html | 0 | 3.33 | 19.19 | 0.173 (0.166 to 0.178) | 4.5 / 4.6 | 40.0 / 40.0 | Yes |
| md-to-html-startup | 0 | 3.36 | 19.27 | 0.174 (0.171 to 0.176) | 4.5 / 4.6 | 40.0 / 40.0 | Yes |
| md-to-html-x10 | 12681 | 9.62 | 69.49 | 0.138 (0.136 to 0.140) | 10.5 / 10.7 | 115.1 / 115.2 | Yes |
| md-to-html-x100 | 127712 | 57.97 | 347.64 | 0.166 (0.161 to 0.169) | 34.4 / 34.6 | 136.2 / 136.2 | Yes |
| md-to-html-x1000 | 1287823 | 556.58 | 3103.08 | 0.179 (0.174 to 0.180) | 252.0 / 254.3 | 320.2 / 320.2 | Yes |
| md-to-html-standalone-startup | 0 | 7.20 | 35.21 | 0.203 (0.199 to 0.208) | 6.0 / 6.0 | 108.3 / 108.3 | Yes |
| md-to-html-standalone-x10 | 12681 | 13.95 | 72.44 | 0.190 (0.186 to 0.193) | 11.9 / 12.0 | 116.6 / 116.6 | Yes |
| md-to-html-standalone-x100 | 127712 | 66.87 | 361.62 | 0.184 (0.182 to 0.187) | 40.5 / 40.6 | 136.6 / 136.7 | Yes |
| md-to-html-standalone-x1000 | 1287823 | 623.61 | 3238.52 | 0.192 (0.182 to 0.194) | 305.5 / 306.3 | 354.7 / 354.7 | Yes |
| md-to-latex-startup | 0 | 3.33 | 18.84 | 0.175 (0.169 to 0.183) | 4.6 / 4.6 | 38.9 / 38.9 | Yes |
| md-to-latex-x10 | 12681 | 9.28 | 66.20 | 0.138 (0.135 to 0.141) | 10.3 / 10.4 | 114.8 / 114.8 | Yes |
| md-to-latex-x100 | 127712 | 53.98 | 325.03 | 0.166 (0.160 to 0.167) | 33.4 / 33.6 | 130.8 / 130.8 | Yes |
| md-to-latex-x1000 | 1287823 | 507.06 | 2857.84 | 0.178 (0.175 to 0.180) | 240.9 / 241.3 | 297.8 / 297.9 | Yes |
| md-to-docx-startup | 0 | 4.74 | 32.47 | n/a | 6.9 / 7.0 | 64.6 / 64.6 | No |
| md-to-docx-x10 | 12681 | 10.48 | 85.96 | n/a | 11.1 / 11.2 | 119.3 / 119.3 | No |
| md-to-docx-x100 | 127712 | 55.45 | 383.96 | n/a | 28.6 / 28.7 | 143.3 / 143.3 | No |
| md-to-docx-x1000 | 1287823 | 521.20 | 3345.42 | n/a | 197.0 / 197.1 | 453.3 / 453.4 | No |
| md-to-json-startup | 0 | 3.30 | 18.76 | 0.172 (0.169 to 0.181) | 4.5 / 4.5 | 38.5 / 38.5 | Yes |
| md-to-json-x10 | 12681 | 7.41 | 50.00 | 0.146 (0.143 to 0.150) | 8.3 / 8.5 | 109.6 / 109.6 | Yes |
| md-to-json-x100 | 127712 | 39.24 | 240.00 | 0.163 (0.161 to 0.165) | 24.2 / 24.4 | 117.6 / 117.7 | Yes |
| md-to-json-x1000 | 1287823 | 371.83 | 1996.43 | 0.186 (0.184 to 0.189) | 169.3 / 169.7 | 201.6 / 201.7 | Yes |
| json-to-html-startup | 55 | 3.36 | 19.38 | 0.174 (0.169 to 0.181) | 4.4 / 4.4 | 39.9 / 39.9 | Yes |
| json-to-html-x10 | 81722 | 6.46 | 55.01 | 0.115 (0.111 to 0.119) | 8.8 / 8.9 | 115.0 / 115.0 | Yes |
| json-to-html-x100 | 817714 | 26.95 | 202.35 | 0.133 (0.121 to 0.135) | 27.0 / 27.8 | 137.0 / 137.0 | Yes |
| json-to-html-x1000 | 8188326 | 245.93 | 1686.74 | 0.143 (0.137 to 0.146) | 227.7 / 227.8 | 328.0 / 328.0 | Yes |
| md-to-html-lua-identity-startup | 0 | 5.51 | 21.49 | 0.252 (0.245 to 0.259) | 7.2 / 7.3 | 44.0 / 44.0 | Yes |
| md-to-html-lua-identity-x10 | 12681 | 13.86 | 88.23 | 0.156 (0.152 to 0.159) | 13.6 / 13.8 | 116.2 / 116.3 | Yes |
| md-to-html-lua-identity-x100 | 127712 | 80.68 | 511.40 | 0.158 (0.152 to 0.159) | 40.8 / 44.7 | 138.4 / 138.4 | Yes |
| md-to-html-lua-identity-x1000 | 1287823 | 782.34 | 4887.11 | 0.159 (0.155 to 0.163) | 295.7 / 333.6 | 331.0 / 331.0 | Yes |
| md-to-html-highlight-startup | 0 | 3.37 | 19.39 | 0.174 (0.164 to 0.177) | 4.5 / 4.6 | 40.2 / 40.2 | Yes |
| md-to-html-highlight-x10 | 11150 | 13.06 | 57.06 | 0.227 (0.222 to 0.230) | 7.9 / 7.9 | 68.7 / 68.7 | Yes |
| md-to-html-highlight-x100 | 111500 | 94.94 | 382.88 | 0.248 (0.236 to 0.251) | 17.2 / 17.3 | 173.0 / 173.0 | Yes |

Notes on the rows with the value `No` in the column "Equal output".

- `startup-version` prints the name and the licence of Weavon. This
  difference is deliberate.
- `md-to-docx` compares `word/document.xml`. The two files are equal after
  the removal of the whitespace between tags. Pandoc writes blank lines and
  indentation inside `w:sectPr`, and Weavon does not. The other DOCX parts
  come from the reference document of Weavon, which does not copy the GPL
  reference document of Pandoc.

Peak memory is `ru_maxrss`. On macOS it includes the shared libraries.

### Real-document corpus

The corpus has 230 documents and 3 output formats (`json`, `html`,
`markdown`), so one pass has 690 conversions. Each program had one warm-up
pass and one timed pass in each mode.

| Mode | Jobs | Program | CPU (s) | Elapsed wall (s) | Documents/s | Max peak MiB | Equal outputs |
| --- | ---: | --- | ---: | ---: | ---: | ---: | ---: |
| sequential | 1 | Weavon | 5.82 | 6.93 | 31.00 | 123.1 | 645 / 690 |
| sequential | 1 | Pandoc | 73.73 | 83.32 | 2.58 | 283.4 | 645 / 690 |
| parallel | 4 | Weavon | 5.65 | 1.64 | 131.31 | 123.2 | 645 / 690 |
| parallel | 4 | Pandoc | 109.75 | 34.00 | 6.32 | 283.3 | 645 / 690 |

Both programs stop with the same parse error (exit code 64) on 15 LaTeX
documents in each of the 3 formats. These 45 conversions do not count as
equal outputs here. All 645 other conversions give the same bytes. The corpus
suite (`tools/corpus/run.py`) counts the 45 equal errors as passes and gives
690 of 690.

### Commands

```sh
python3 tools/bench/make_inputs.py --oracle "$WEAVON_ORACLE_PANDOC" --out-dir BENCH/inputs
cp benchmarks/launch.toml BENCH/launch.toml
cargo build --profile dist -p weavon-cli
env -u GHCRTS python3 tools/bench/run.py --program target/dist/weavon \
  --compare "$WEAVON_ORACLE_PANDOC" --expect-equal --runs 15 --max-runs 30 \
  --benchmarks BENCH/launch.toml --out benchmarks/results/0.1.0-macos-arm64.json
env -u GHCRTS python3 tools/bench/corpus_throughput.py --program target/dist/weavon \
  --oracle "$WEAVON_ORACLE_PANDOC" --runs 1 \
  --out benchmarks/results/0.1.0-corpus-macos-arm64.json
python3 tools/bench/report.py benchmarks/results/0.1.0-*.json
```

`BENCH` is a folder outside the repository. The exit code of `run.py` is 1,
because `--expect-equal` finds the deliberate differences above.

## Files

| Path | Purpose |
| --- | --- |
| `tools/bench/run.py` | Runs the benchmarks, writes the raw data, compares two programs. |
| `tools/bench/make_inputs.py` | Writes the files in `benchmarks/inputs/`. |
| `tools/bench/make_slow.py` | Makes a wrapper program that is slower by a known factor, to test the tool. |
| `tools/bench/test_run.py` | The unit tests. |
| `benchmarks/benchmarks.toml` | The benchmarks. |
| `benchmarks/inputs/` | The inputs: one Markdown section repeated 1, 10 and 100 times, and its JSON tree from the oracle. |
| `tools/bench/corpus_throughput.py` | Measures the conversion of the real-document corpus in sequence and in parallel. |
| `tools/bench/report.py` | Writes the Markdown tables of the release results. |
| `benchmarks/launch.toml` | The benchmarks of the release measurement. |
| `benchmarks/results/` | The first baselines, `main.json` (Weavon) and `oracle.json` (Pandoc 3.13), and the release results `0.1.0-*.json`. |

The tools use Python 3.11 or later and only the standard library. `make_slow.py`
also needs a C compiler (`cc`).

## Commands

Build the release program one time. A benchmark is the only permitted reason
for a release build.

```sh
cargo build --release -p weavon-cli
```

Measure one program:

```sh
python3 tools/bench/run.py --program target/release/weavon --out "$TMPDIR/bench.json"
```

Compare the program under test with a reference program:

```sh
python3 tools/bench/run.py --program target/release/weavon \
    --compare "$TMPDIR/weavon-main" --filter json --runs 30 --max-runs 480 \
    --out "$TMPDIR/bench.json"
```

| Option | Meaning |
| --- | --- |
| `--program PATH` | The program under test. |
| `--compare PATH` | The reference program. Without it, the tool measures one program. |
| `--filter TEXT` | Run only the benchmarks whose name contains TEXT. The tool also runs the startup benchmark of each selected benchmark. |
| `--runs N` | The number of timed runs of each benchmark for each program. The default is 30. The minimum is 8. |
| `--max-runs M` | With `--compare`: give an inconclusive benchmark more runs, up to M (see "More runs and the error allowance"). The default is N. |
| `--alpha A` | With `--compare`: the error allowance of this invocation. The default is 0.01. |
| `--timeout S` | The time limit of one run in seconds. The default is 60. At the limit, the tool kills the process group of the run and reports an error. |
| `--benchmarks FILE` | Another benchmarks file. The default is `benchmarks/benchmarks.toml`. |
| `--out FILE` | The JSON file for the raw data. |

| Exit code | Meaning |
| --- | --- |
| 0 | Each comparison is `same`, `faster`, `new` or `not-supported`. |
| 1 | A benchmark is `slower`, or it is `lost-support`. Gate 6 fails. |
| 2 | A run failed: an exit code that is not 0, 21 or 22, or the time limit. |
| 3 | A comparison is `inconclusive`. The data cannot show that the slowdown is 5% or less. Gate 6 is not decided. |

Run the unit tests:

```sh
python3 -m unittest discover -s tools/bench
```

Write the inputs again after a change to the section text in
`make_inputs.py`:

```sh
python3 tools/bench/make_inputs.py --oracle "$WEAVON_ORACLE_PANDOC"
```

## The benchmarks file

`[[benchmark]]` is a name, a command line and a standard input. `[[series]]`
expands to one benchmark for each scale, with the name `NAME-xSCALE`, and to
one startup benchmark, `NAME-startup`. The startup benchmark uses the same
arguments as the series, with an empty document (`startup_stdin`) as input.
Thus the startup cost and the conversion use the same reader and writer. The
comments at the top of `benchmarks/benchmarks.toml` describe each key.

The tool gives each input on the standard input, not as a file argument. Then
the command line is the same for each scale.

A program that exits with 21 (unknown input format) or 22 (unknown output
format) does not support the benchmark. The tool reports the benchmark as
`not-supported` and does not time it. Today Weavon supports only the `json`
reader and the `json` writer.

## The method

### What the tool measures

The machine runs many other jobs, so wall time is not stable. The tool measures
the CPU time of the child process: user time plus system time, from
`os.wait4`. It also records the wall time and the peak memory (`ru_maxrss`, in
bytes). For a ratio, a CPU time of 0 counts as 1 microsecond, the
resolution of the CPU time.

For each program and each benchmark, the tool does these steps:

1. It runs the command one time and keeps the output. This run classifies the
   result (`ok`, `not-supported` or `error`). It records the exit code, the
   standard error, and the size and SHA-256 hash of the output. This run is also
   the warm-up run. Its time is not used.
2. It runs the command N times with the output sent to `/dev/null`.

The timed runs go in rounds. In each round, the tool runs each benchmark one
time for each program. The order of the two programs changes in each round.
Thus a change of machine load affects the two programs equally. Run i of the
program under test and run i of the reference are a pair.

Each run is in its own process group. At the time limit, the tool kills the
group, so a child process of the program also stops. A run counts as a
time-out only when SIGKILL ended it. A run that exits just before the limit is
a normal run. The standard error that the tool records has the repository root
replaced by `<repo>` and the home folder replaced by `~`.

### Startup and conversion

`startup-version` runs `--version`. Each series has its startup benchmark,
`NAME-startup`. The tool gives two derived values for each program in
`derived`:

- `conversion_cpu_seconds`: the minimum CPU time of a benchmark minus the
  minimum CPU time of its startup benchmark.
- `slope_cpu_seconds_per_section`: the least-squares slope of the minimum CPU
  time over the scales 1, 10 and 100. It is the CPU time for one more copy of
  the section, without the startup cost.

### The comparison rule

The data must prove the result. A missing proof is not a pass.

1. For each pair, the tool calculates the ratio `program time / reference time`.
2. The quantity that the gate limits is the median of this ratio. The
   estimate is the median of the measured ratios.
3. The tool calculates a lower bound and an upper bound of the median ratio
   with the exact sign test. With the sorted ratios r(1) <= ... <= r(n), the
   lower bound is r(k) and the upper bound is r(n + 1 - k). k is the largest
   number with P(B <= k - 1) <= alpha, for B with a binomial distribution of n
   trials and probability 1/2. Each bound has a one-sided confidence of
   1 - alpha, 99% by default.

The sign test needs independent pairs. It needs no symmetry and no other form
of the distribution. An earlier version used the Wilcoxon signed-rank method.
That method also needs a symmetric distribution of the differences, and a
review showed an asymmetric case where its 99% claim failed. The test
`test_bounds_keep_the_confidence_for_an_asymmetric_distribution` checks that
case with the sign test.

| Verdict | Condition |
| --- | --- |
| `slower` | The lower bound is above 1.05. The data show a slowdown of more than 5%. |
| `same` | The upper bound is 1.05 or less. The data show that a slowdown is 5% or less. |
| `faster` | The upper bound is below 1/1.05. |
| `inconclusive` | Each other case. |
| `lost-support` | The reference runs the benchmark, and the program under test exits with 21 or 22. |
| `new` | The program under test runs the benchmark, and the reference exits with 21 or 22. |
| `not-supported` | Both programs exit with 21 or 22. |
| `error` | A run of one program failed. |

Why pairs: the two runs of a pair are close in time, so a slow change of the
machine load affects both runs. A few very slow runs do not change the median
and the bounds much.

The table also shows the minimum CPU times. They are for information. The
verdict does not use them, because the minimum of 30 runs changed by up to
20% between two runs of the same program on this machine.

### More runs and the error allowance

The error allowance `alpha` (option `--alpha`, default 0.01) is the
probability of a false verdict for one benchmark in one direction: a false
`same` when the median ratio is above 1.05, or a false `slower` when it is
1.05 or less. It is not a probability for the whole suite.

One invocation of the tool is one measurement plan with one allowance. With
`--max-runs M`, the tool looks at the data after N runs, then after 2N, 4N and
so on, up to M. After each look, only the `inconclusive` benchmarks get more
runs. Each look uses alpha/K, with K the number of looks, so the error rate of
the whole invocation stays at alpha or below.

A new invocation after an `inconclusive` result gets a new allowance. Thus
repeated tries raise the probability of a false pass above alpha. Example from
the review: with log ratios that are symmetric around ln(1.06) and 8 pairs,
three tries at 1% each give a false-pass probability of 1.13%. Therefore the
gate procedure permits one invocation for each merge (see "How the
coordinator uses the tool in the merge gate"). If more invocations are
necessary, declare the split before the first one: for example, three
invocations with `--alpha 0.0033` each. The test
`test_declared_split_keeps_the_allowance_over_tries` checks this rule.

### Measured behaviour of the rule

These results are from an Apple M1 (4 performance cores and 4 efficiency
cores) with a load average of 490 to 690.

- Weavon compared with itself, sign test, `--filter json-to-json --runs 30
  --max-runs 480` (load average about 500): no `slower` result.
  `json-to-json-x100` was `same` after 120 pairs, `json-to-json-x10` after 240
  pairs and `json-to-json-x1` after 480 pairs. `json-to-json-startup` was
  still `inconclusive` after 480 pairs, with an upper bound of 1.060. Exit
  code 3. The comparison took about 70 seconds.
- The same comparison with the earlier signed-rank method (load average about
  660): 2 benchmarks `same`, 2 `inconclusive`, no `slower`.
- Weavon compared with a wrapper from `make_slow.py --factor 1.3`, calibrated
  on `json-to-json-x100`, `--runs 30 --max-runs 240`, with the earlier
  signed-rank method: `slower` for each of the 4 benchmarks after 30 pairs.
  For `json-to-json-x100`, the bounds were 1.263 to 1.495. Exit code 1. A
  calibration for the factor 1.2 was refused, because the median cost of the
  wrapper alone (4.5 ms) was more than 20% of the program (18.1 ms).
- A proportional slowdown, resampled from the 30 samples of
  `json-to-json-x100` in `main.json`, 200 trials for each row, with the sign
  test. The samples of the two programs are independent here, so the pairs
  give no advantage:

| Pairs | Factor | `same` | `inconclusive` | `slower` |
| --- | --- | --- | --- | --- |
| 30 | 1.00 | 10% | 90% | 0% |
| 30 | 1.06 | 0.5% | 97% | 2.5% |
| 30 | 1.10 | 0% | 81.5% | 18.5% |
| 30 | 1.20 | 0% | 14% | 86% |
| 120 | 1.00 | 60% | 40% | 0% |
| 120 | 1.06 | 0% | 95.5% | 4.5% |
| 120 | 1.10 | 0% | 46.5% | 53.5% |
| 120 | 1.20 | 0% | 0% | 100% |
| 480 | 1.00 | 100% | 0% | 0% |
| 480 | 1.06 | 0% | 69% | 31% |
| 480 | 1.10 | 0% | 0% | 100% |
| 480 | 1.20 | 0% | 0% | 100% |

A slowdown of 10% or more did not pass in any trial. One trial of 200 at 30
pairs gave `same` for a 6% slowdown. That is within the allowance of 1%. The
sign test needs more pairs than the signed-rank method: at 120 pairs and no
slowdown, it gave `same` in 60% of the trials, and the signed-rank method in
80.5%. At 480 pairs, it gave `same` in each trial.

## The raw data

The JSON file has these keys. It contains no local path: the programs are
`PROGRAM` and `REFERENCE` in each `argv`, and the benchmarks file is relative
to the repository root.

| Key | Content |
| --- | --- |
| `schema` | The version of this format. Now 1. |
| `started`, `finished` | UTC time stamps. |
| `settings` | The runs, the maximum runs, the time limit, the filter, the benchmarks file, the threshold, the error allowance (`alpha`) and, with `--compare`, the method and the level of each look (`alpha_per_look`). |
| `environment` | OS, CPU model, core counts (also performance and efficiency cores on macOS), memory, Python version, load average at the start and at the end. |
| `programs` | For `program` and `reference`: the file name, the `--version` lines, the time of the last change of the program file, and the Git state (see below). |
| `benchmarks` | Each benchmark: name, arguments, standard input (a file or a text), series, scale, startup benchmark. |
| `results` | For each program and benchmark: status, exit code, standard error, output size and hash, the command (`argv`), each timed run (`cpu`, `user`, `sys`, `wall` in seconds, `maxrss` in bytes) and a summary (minimum and median). |
| `derived` | Conversion times and slopes for each program. |
| `comparison` | With `--compare`: one row for each benchmark with the estimate and the bounds of the ratio, the ratios of the minimums and the medians, the number of runs, the verdict and `same_output`. |

The `--version` lines do not contain a line that starts with
`User data directory:`, and the tool replaces the home folder with `~`.

The Git state is the state of the Git work tree that contains the program,
when the tool runs: `worktree_commit`, `worktree_commit_time` and
`worktree_dirty` (true when `git status --porcelain` shows a change, also an
untracked file). It is not a proven build commit. A program file that is older
than `worktree_commit_time`, or a work tree with changes, can come from a
different commit.

`same_output` is false when the two programs write different bytes. The table
then shows `(output differs)`. The conformance harness, not this tool, decides
whether an output is correct.

## How the maintainers use the tool in the merge gate

1. Build the release program of `main` one time for each merge round. Copy it
   out of the target folder, for example to `"$TMPDIR/weavon-main"`.
2. Build the release program of the branch.
3. Run the comparison with a filter for the changed paths. Use the format name,
   for example `--filter markdown`. Use no filter when the change is in a
   shared crate.

   ```sh
   python3 tools/bench/run.py --program "$WEAVON_WT/NAME/target/release/weavon" \
       --compare "$TMPDIR/weavon-main" --filter markdown --runs 30 --max-runs 480 \
       --out "$TMPDIR/gate6-NAME.json"
   ```

4. Read the exit code:
   - 0: gate 6 passes.
   - 1: gate 6 fails.
   - 2: a run failed. Find the cause with the conformance harness.
   - 3: gate 6 is not decided. Record the result as "not decided". Do not run
     the tool again for this merge, except under a split of the allowance
     that you declared before the first invocation (see "More runs and the
     error allowance"). Gate 6 passes only with exit code 0.
5. One invocation with `--runs` and `--max-runs` is the whole gate measurement
   for one merge. Choose `--max-runs` before you start. Do not run a
   comparison again to remove a `slower` result. Keep each JSON file with the
   merge record.
6. A benchmark with the verdict `new` has no reference. Measure it with one
   program and keep the result as the first baseline of that benchmark.

## Limits

- **Load.** CPU time is more stable than wall time, but it is not constant. On
  a loaded machine, cache sharing and memory bandwidth change the CPU time.
  Under heavy load, a comparison needs hundreds of pairs before it can show
  that a slowdown is 5% or less (see "Measured behaviour of the rule").
- **Independent pairs.** The bounds assume that the pairs are independent and
  have the same distribution. When the load changes faster than one pair, this
  is not fully true, and the bounds can be too narrow.
- **Performance and efficiency cores.** macOS can run a process on an
  efficiency core, where the same work needs more CPU time. The tool cannot
  select the core type. The `taskpolicy -b` command keeps a process on the
  efficiency cores. Under this load, one comparison with it did not finish in
  3 minutes. The same comparison without it takes about 3 seconds. Thus the
  tool does not use it.
- **Short commands.** The startup benchmarks take 2 to 3 ms. The resolution of
  the CPU time is 1 microsecond, but the runs of one command spread over
  more than 1 ms.
- **Live comparison only.** The tool compares two programs in the same run. It
  does not compare a program with a stored JSON file, because the machine load
  is different at a different time. The files in `benchmarks/results/` are a
  record, not a gate input.
- **The slow wrapper.** `make_slow.py` adds a fixed CPU cost, not a cost in
  proportion to the work. The calibration uses medians of interleaved runs and
  refuses a calibration with a cost that is not positive. The real factor of a
  wrapper changes with the load. Use the wrapper to check the tool end to end.
  The unit tests check the detection of a proportional slowdown with resampled
  data from `main.json`.
- **Inputs.** The inputs are one generated document. They do not cover each
  reader and writer path. Add a series to `benchmarks.toml` when a new format
  needs a benchmark. Keep at most 6 files in `benchmarks/inputs/`.
- **Small differences.** The conversion time is a difference of two minimums.
  When the conversion is small, the noise can be larger than the conversion,
  and the value can be negative. Use the slope for small inputs.
- **Peak memory.** `ru_maxrss` is the peak resident memory. On macOS it
  includes shared libraries. The tool records it but does not compare it.

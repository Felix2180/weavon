# Contribution rules and the merge gate

Read [`ARCHITECTURE.md`](ARCHITECTURE.md) first. It explains how the crates fit
together, and the rules below assume that you know that structure.

## Clean-room and licence rules

Weavon is licensed under `MIT OR Apache-2.0`, and Pandoc 3.13 is licensed under
`GPL-2.0-or-later`. Weavon is a clean-room implementation, so no Pandoc code
and no copyleft data may enter this repository. That material would conflict
with the permissive licence of Weavon.

- Never copy Pandoc source code, Pandoc test files, or copyleft data files
  into this repository. Reimplement the behaviour from the Pandoc manual,
  documented interfaces, permissively licensed libraries, and black-box
  oracle output.
- Weavon never runs Pandoc. Only `crates/weavon-harness`, `tools/`, and
  tests run the oracle (`$WEAVON_ORACLE_PANDOC`).
- Run the licence scan with `python3 -I tools/measure/licence_scan.py scan`
  before you commit new code or data.

## Engineering standards

- No `unsafe` code. The workspace lints forbid it. The only audited
  exceptions are the C FFI boundaries in `weavon-lua` (ADRs 11 and 19) and
  the FFI pointer boundary in `crates/weavon-c/src/lib.rs` (ADR 29).
- Treat all input as untrusted. Reachable input paths have no `unwrap()`,
  `expect()`, `panic!()`, `todo!()`, or `unimplemented!()`. Enforce
  `context.limits` (`max_nesting_depth`, `max_input_size`,
  `max_table_cells`, and the archive limits), the LaTeX macro expansion
  limit, the filter step limits, and the Lua sandbox caps (ADR 30).
- Readers and writers use `Context` and `Host` for system access. They never
  call `std::fs`, `std::env`, `std::time`, or `std::process` directly.
- Document each public item. Clippy and rustdoc run with `-D warnings`.

## Local environment

The tools read the environment variables in this table.

| Variable | Content |
| --- | --- |
| `WEAVON_ORACLE_PANDOC` | The pinned Pandoc 3.13 binary, the test oracle |
| `WEAVON_PANDOC_SRC` | The Pandoc 3.13 source tree, for its external test suite |
| `WEAVON_CORPUS` | The real-document corpus |
| `WEAVON_ENV` | The folder for runs, indexes, and temporary files. The default is the `env` folder next to the clone. |

Set `GHCRTS="-M3g"` to limit the heap of the oracle. When the oracle exits with
`Heap exhausted` (exit code 251), the oracle reached its own limit, and the
result is not a Weavon failure. Run heavy or adversarial inputs through
`tools/measure/bin/limit-run`. On a machine with little memory, set
`CARGO_BUILD_JOBS=2` and `RUST_TEST_THREADS=3`.

Two native commands help you try a build in real pipelines. `weavon init`
writes a starter `weavon.yaml` with the profiles `web`, `pdf`, and `llm`, so you
have a small project to test native mode with. `weavon setup --as-pandoc` makes
a `pandoc` link to `weavon`, so scripts that call `pandoc` run Weavon instead.
`weavon setup --unlink` removes that link again, and it does so only when the
link points to weavon. The harness finds the oracle only through
`WEAVON_ORACLE_PANDOC` or `--oracle`, so a `pandoc` link on the PATH never takes
the place of the oracle.

## Quality bar and verification gate

1. **No regressions.** `spec/baseline.json` lists every conformance unit that
   passes on `main`. No baseline unit may regress.
2. **Measured progress.** Changes raise passing unit counts across the
   conformance harness and measurement suites (`tools/measure/measure.py`).
   Remaining differences from Pandoc 3.13 are recorded in
   [`ISSUES.md`](ISSUES.md).
3. **Tests that find real defects.** Add conformance cases with oracle results
   and edge cases from the Pandoc manual. For major subsystems, run mutation
   tests (`cargo mutants`) and coverage (`cargo llvm-cov`).
4. **No panics.** Parsers and archive readers must handle untrusted input
   without panicking and have fuzz targets under `crates/CRATE/fuzz/`.
5. **Code review and severity levels.** Run independent reviews on major
   blocks. Critical, high, and medium findings are fixed. Low findings are
   documented in [`ISSUES.md`](ISSUES.md). The severity of a finding follows
   the list below.
   - **Critical.** Memory unsafety, a crash, panic, stack overflow, or hang of
     more than 60 s on default input under 1 MB, lost document text on
     standard forms, or a licence violation.
   - **High.** A crash or stack overflow through library API limits,
     super-linear time or memory use (more than 5 s in a debug build on
     100 KB), or a wrong output or exit code on real documents.
   - **Medium.** A wrong output or structure on plausible author input,
     super-linear scaling, a wrong warning or error on common mistakes, or a
     missing licence notice.
   - **Low.** Differences that occur only on malformed or adversarial input
     with no text loss, details of error wording or position on broken input,
     or small documentation and style issues.
   - **Scope gaps.** Unimplemented features that are recorded accurately in
     [`ISSUES.md`](ISSUES.md) and cause no silent text loss.
6. **No slowdowns.** Benchmarks of changed paths should not regress more than
   5% (`tools/bench/`).
7. **Clean build and licence check.** `cargo fmt --all -- --check`,
   `cargo clippy --workspace --all-targets -- -D warnings`,
   `RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps`, and
   `python3 -I tools/measure/licence_scan.py scan` must all pass.

## Reuse of open source

Do not build each part from zero. Study the open-source code that does the
same work, and build on it where that is faster or more reliable. The full
rule, the material in use, and the list of candidates are in
[`PRIOR_ART.md`](PRIOR_ART.md).

Before you reuse anything, do these steps.

1. Check its licence at the exact release. It must be compatible with
   `MIT OR Apache-2.0`. Pandoc itself and `texmath` are GPL and are not
   permitted.
2. Add a row to `docs/PRIOR_ART.md`.
3. Write a short record in [`ADR.md`](ADR.md) that says why you chose it.
4. Keep the attribution in `THIRD_PARTY_NOTICES.md` and the full licence
   text in `third_party/licences/`.

Prefer a dependency on a pinned upstream release to a copy of the code. Fork
or vendor the code only when you must change it. In that case, keep the
changes small, describe them, and cover them with Weavon tests. Reused code
passes the same merge gate as your own code.

## Commands

Run each command from the root of your worktree.

```sh
# The mechanical checks of gates 1 and 7, and the tests. The conformance suite
# runs one time, inside `cargo test` (crates/weavon-cli/tests/conformance.rs).
scripts/gate.sh
# The merge check of the maintainers: the same checks, and the one suite run also
# writes spec/baseline.json and spec/capabilities.json.
scripts/gate.sh --update-spec

# Conformance: record the oracle results for new cases, then compare.
cargo run -q -p weavon-harness -- record
cargo build -p weavon-cli && cargo run -q -p weavon-harness -- run --baseline spec/baseline.json
cargo run -q -p weavon-harness -- show 'SUITE/FILE/CASE#UNIT'

# Make the conformance suite a part of `cargo test` for the units of your branch.
# The test `crates/weavon-cli/tests/conformance.rs` checks spec/baseline.json and this local file.
target/debug/weavon-harness run --baseline target/harness/local-baseline.json --update-baseline

# Mutation tests on the lines that your branch changes. The tests of your crate
# and the conformance test of the program judge each mutant.
git diff main...HEAD > /tmp/branch.diff
cargo mutants --in-diff /tmp/branch.diff --package YOUR_CRATE \
    --test-package YOUR_CRATE --test-package weavon-cli --timeout 120
# A new crate can have thousands of mutants. Test a sample and report its size.
cargo mutants --package YOUR_CRATE --test-package YOUR_CRATE --test-package weavon-cli \
    --shard 1/20 --timeout 120

# Coverage of your crate.
cargo llvm-cov --package YOUR_CRATE --summary-only

# Fuzzing: 15 minutes for each target.
scripts/fuzz.sh crates/YOUR_CRATE TARGET 900
```

## Conformance cases

The case format is in [`../conformance/README.md`](../conformance/README.md).
Keep many cases in one file. Take edge cases from the Pandoc manual and from
your own tests of the oracle. When the result of the oracle surprises you,
keep the case anyway, because the oracle defines the correct result.

## Fuzz targets

A crate keeps its fuzz targets in `crates/CRATE/fuzz/`. Copy the layout of
`crates/weavon-ast/fuzz/`, and put a few small start inputs in
`fuzz/seeds/TARGET/`. The fuzz crate is not a workspace member, so add it to the
`exclude` list of the root `Cargo.toml`.

## Commits

Use conventional commit messages, for example `feat(readers): add docx reader`.
A commit message has no co-author line and no tool attribution. `init.sh`
installs a hook that removes such lines.

## Text style

Write documentation, comments, and messages in short, direct sentences in the
active voice. Do not use em dashes, en dashes, or colons in the middle of a
sentence. Keep a comment only when it gives a reason that the code cannot
show.

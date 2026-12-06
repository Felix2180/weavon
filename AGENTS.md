# Working on Weavon

Weavon is an independent Rust document converter licensed under `MIT OR Apache-2.0`. Read [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md) for the workspace layout and [`docs/CONTRIBUTING.md`](docs/CONTRIBUTING.md) for the full merge gate.

## Repository boundaries

- **Strict black-box provenance.** Never read, translate, or copy from Pandoc's Haskell source code, Pandoc test files, or copyleft data. Verify compatibility only by running the Pandoc 3.14 binary as a black box, alongside format specifications and permissively licensed companion libraries. Maintainer merges must pass `python3 -I tools/measure/licence_scan.py scan` with zero hits.
- **No unsafe Rust.** The workspace sets `#![forbid(unsafe_code)]`. Only audited FFI and ABI boundary files in `weavon-lua`, `weavon-c`, and `weavon-wasm` override that lint to `deny`, and every unsafe block requires a `SAFETY` comment.
- **Untrusted input safety.** Never use `unwrap()`, `expect()`, `panic!()`, `todo!()`, or `unimplemented!()` on reachable input paths. Enforce `context.limits`, archive caps, recursion depth limits, and deadlines before allocating.
- **System access through `Context` and `Host`.** Readers and writers never call `std::fs`, `std::env`, `std::time`, or `std::process` directly so `--sandbox`, `weavon-c`, `weavon-server`, and WebAssembly stay intact.
- **Keep compat mode and native mode separate.** Never change `--compat=pandoc-3.14` (or `argv[0] == pandoc`) output without verifying byte parity against Pandoc 3.14. Native-only extensions use the `x_` prefix and stay off in compat mode.

## Core coding principles

- **Start from the data shape.** Define core types, states, and access patterns before writing control flow. Encode domain rules in typed structures, enums, tables, or state machines rather than scattered conditionals.
- **Make illegal states unrepresentable.** Parse and validate external data at system boundaries, then trust internal types and keep core logic pure.
- **Prefer deletion and small diffs.** Bias toward removing dead code, redundant helpers, and one-caller wrappers before adding new code. Aim for the simplest direct path that solves the problem, and avoid pushing files past 1,000 lines without decomposing by responsibility.
- **Subtract before adding, and migrate in one wave.** Clean out dead paths first. When introducing a better internal API, move callers and delete the old API together instead of keeping compatibility layers.
- **Fix root causes, not symptoms.** Reproduce bugs first and trace them to the first place the state went wrong. Do not silence broken invariants with defensive checks unless the state is genuinely valid.
- **Redesign cleanly when requirements shift.** Integrate new capabilities as first-class parts of the design rather than bolting special-case branches onto unrelated flows.
- **Make operations idempotent and isolate shared state.** Commands, caches, and batch writes should converge cleanly on retry or crash. Keep concurrent workers on separate files or branches rather than sharing mutable state.
- **Optimize for the reader and the user.** Choose clear user and developer ergonomics over implementation convenience. Keep call hierarchies flat, keep mutable scope small, and write comments only when a non-obvious reason cannot be shown in code.

## Verification and performance discipline

- **Sequence work into verifiable units.** Land small, focused changes and verify each unit before building on top of it.
- **Prove changes against the real artifact.** Never stop at "it compiles". Run the real CLI, binding, or test against real inputs and inspect the actual output, diagnostics, and exit code.
- **Test behavior, not implementation.** Write regression tests that fail before the fix and assert what callers observe, including absence, ordering, and error boundaries.
- **Explain every performance number.** Before claiming a speedup or size win, measure on a stripped `dist` build with repeated interleaved runs against the frozen baseline, verify identical output and zero errors, and identify what limits the result.
- **Build reusable checks and encode lessons.** Turn non-trivial checks into scripts, and encode recurring mistakes into types, lints, or tests instead of adding more prose rules.

## Structural enforcement

| Invariant | Enforcement rule |
| --- | --- |
| `-o` vs `weavon.yaml` | Command-line `-o` and `-t` override project config (`weavon.yaml`) and never silently inherit stale config outputs. |
| Native DOCX comments | Round-trip Word comments and tracked changes through native `<w:comment*>` and `<w:ins>`/`<w:del>` XML parts, never prose fallbacks. |
| macOS `@rpath` | Set `@rpath/libweavon_c.dylib` install name on macOS artifacts so wheels and release archives stay relocatable. |
| Compliance and redaction tests | Pair every `--pdf-check` and `weavon redact --verify` test with a positive passing case and a negative failing fixture. |
| `weavon fmt` on repo docs | Keep Markdown formatting clean and verify round-trip AST preservation before committing doc changes. |
| Cargo feature isolation | Test minimal `--no-default-features` combinations so optional readers, writers, and `weavon-pdf` never leak unconditional deps. |
| Shared regular-file opens | Open user-supplied local files through `weavon-core` regular-file helpers to reject FIFOs, device nodes, and symlink escapes. |
| Release and publish C ABI flags | Keep `weavon-c` feature flags and linker profiles aligned across `release.yml`, `publish.yml`, and wheel builds. |

## Standard checks before committing

```sh
cargo fmt --all -- --check
cargo test -p <crate>
cargo clippy -p <crate> --all-targets -- -D warnings
RUSTDOCFLAGS="-D warnings" cargo doc -p <crate> --no-deps
```

Keep commit messages, docs, and user-facing copy plain, direct, and free of hype or filler. For feature ideas and design discussions, use [GitHub Discussions](https://github.com/weavon/weavon/discussions/new?category=ideas).

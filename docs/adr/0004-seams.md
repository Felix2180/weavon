# 0004. Seams, the four homes of code

Status. Accepted. Recorded on 2026-12-09.

## Context

A new feature can go into the `weavon` program, or it can stay outside the program and connect to it. Each place has a different licence rule and a different size rule. A contributor must know the place before writing code, because a move later changes the build, the licence notices and the release.

## Decision

Code of Weavon has four homes. No fifth home is permitted.

1. **The single binary.** Rust code in the workspace crates, compiled into the `weavon` program and the libraries of [0006](0006-crates.md).
   - Licence rule. The code is `MIT OR Apache-2.0`. Each dependency has a licence in the `allow` list of [`deny.toml`](../../deny.toml), and the gate check `cargo-deny` enforces the list.
   - Size rule. The stripped `dist` binary of each release target stays within its gate in [`tools/measure/size_ledger.py`](../../tools/measure/size_ledger.py). The gate is the recorded size of a release with a fixed margin. The core browser module of `weavon-wasm` stays within the gzipped size budget of [ADR 32](../ADR.md#adr-32-modular-packaging-wasm-chunking-and-shared-batch-state).
2. **Data packs.** Data files that Weavon reads at run time and does not compile in, for example templates, syntax definitions and citation styles.
3. **Signed WebAssembly plugin packs.** Code compiled to WebAssembly that Weavon loads only after it checks the signature of the pack, and runs in its WebAssembly sandbox.
4. **Typed hooks to outside programs.** Weavon starts a different program and sends it data with a schema of [0003](0003-stability.md). The program sends data with a schema back. The `--filter` option, which sends the document tree as JSON, is a hook of this kind.

## Reasons

- Each home has one licence rule. A contributor can check the rule before the code exists.
- The `allow` list of `deny.toml` keeps the binary permissive. Code or data under a different licence goes to a home outside the binary.
- A size gate on the binary stops a feature from making each install larger for each user. A feature that only some users need can go to a pack.
- A signature check stops a changed or unknown pack from running in Weavon.
- A hook runs in a different process. A crash or a licence of that program does not become part of Weavon.

## Rejected options

- **One home for all code.** Each feature would make the binary larger, and each dependency would need a licence in the `allow` list.
- **Native plugins as shared libraries.** A shared library runs with full access to the process. It needs `unsafe` code, which the workspace forbids outside the audited boundary files.
- **Unsigned WebAssembly packs.** A pack from an unknown source could run in Weavon.
- **Untyped hooks that exchange free text.** Each side would parse text with no schema, and a change on one side would break the other side with no error.

## Not decided

This record does not give the licence rule and the size rule of data packs, of plugin packs and of hooks. [`docs/DATA_FILES_LICENCES.md`](../DATA_FILES_LICENCES.md) has a recommendation for one optional data package (D1), and the maintainers have not decided it.

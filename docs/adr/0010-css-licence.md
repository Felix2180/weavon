# 0010. CSS crates under MPL-2.0

Status. Proposed. Recorded on 2026-12-09. The owner makes it accepted, because it holds licence rules. Neither crate is a dependency yet.

## Context

The Rust crates `cssparser` and `lightningcss` parse CSS, and Weavon plans to use them. Their licence is the Mozilla Public License 2.0 (MPL-2.0). The `allow` list of [`deny.toml`](../../deny.toml) does not hold MPL-2.0, so the gate check `cargo-deny` fails on each of these crates today.

MPL-2.0 is a file-level copyleft licence. The copyleft applies to the files of the MPL-2.0 work. A larger work can have a different licence, when the MPL-2.0 files stay available in source form under MPL-2.0.

## Decision

Weavon can adopt `cssparser` and `lightningcss` under these rules.

1. Weavon uses these crates as unchanged dependencies from crates.io. Weavon does not change, copy or vendor their files.
2. A change that Weavon needs in one of the crates goes to the upstream project of that crate.
3. The rules of this record apply to each MPL-2.0 crate in the dependency tree of `cssparser` and `lightningcss`. Today these are `cssparser`, `cssparser-color`, `cssparser-macros`, `parcel_selectors`, `lightningcss` and `lightningcss-derive`.
4. `THIRD_PARTY_NOTICES.md` names each of these crates, its licence, and the place of its source code. The MPL-2.0 text is in `third_party/licences/`. `docs/PRIOR_ART.md` has a row for each crate. These records follow "Reused work" in [`AGENTS.md`](../../AGENTS.md).
5. The binary gives the same notice. `weavon help licenses` prints it, and each release archive holds it. `weavon help licenses` is a name of the plan in [0001](0001-commands.md). It must exist before the first of these crates is a dependency.
6. The `deny.toml` entry comes with the change that adds the first of these crates. It permits MPL-2.0 only for the named crates, with one `[[licenses.exceptions]]` entry for each crate. It does not add MPL-2.0 to the general `allow` list. A new MPL-2.0 crate in the tree needs a new entry and a review.
7. An official WebAssembly pack can hold these crates, or other unchanged MPL-2.0 files from a published release, under the pack rules of [0004](0004-seams.md). The pack holds the MPL-2.0 notice, the licence text and a link to the source. `weavon help licenses` has a row for each such file. A changed MPL-2.0 file is not allowed in a pack or in the binary.
8. The general `allow` list of `deny.toml` for the core binary stays permissive. MPL-2.0 enters only through the named exceptions of rule 6.

## Reasons

- With unchanged files, the MPL-2.0 copyleft gives Weavon no source to release, and Weavon stays `MIT OR Apache-2.0`.
- An exception for named crates keeps each other MPL-2.0 crate out until it gets its own review.
- MPL-2.0 requires a notice, the licence text, and the place of the source code for each user of a binary. A user of the binary does not see the repository, so the binary and the release archive give them too.
- `lightningcss` depends on other MPL-2.0 crates. An exception for the names `cssparser` and `lightningcss` only would make `cargo-deny` fail on the others.
- The `deny.toml` entry waits for the first use, so that `deny.toml` permits no licence that no dependency needs.

## Rejected options

- **MPL-2.0 in the general `allow` list.** Each MPL-2.0 crate could enter with no review.
- **The notice only in the repository.** A user who gets only the binary would not get the notice.
- **A vendored and changed copy of the crates.** Each changed file would stay under MPL-2.0 in the Weavon repository. Weavon would have to release those changes under MPL-2.0.
- **A new CSS parser written for Weavon.** The CSS syntax and its error recovery rules are large, and `cssparser` and `lightningcss` already implement them.

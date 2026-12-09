# Architecture decision records

Each record in this folder answers where code goes or what a public output promises. Each record states a decision, its reasons, and the options that the project rejected. The older short records are in [`docs/ADR.md`](../ADR.md).

| Record | Question that it answers |
| --- | --- |
| [0001. Commands](0001-commands.md) | Which commands are on the first help screen, and what happens to the old names? |
| [0002. Locators](0002-locators.md) | How does a user or a program name one part of a document, and which fields does a chunk have? |
| [0003. Stability of structured output](0003-stability.md) | What can change in JSON output, boxes and MCP schemas between versions? |
| [0004. Seams](0004-seams.md) | Which four homes can code have, and which licence and size rules apply? |
| [0005. Four planes](0005-four-planes.md) | Which document models exist, and how do they connect? |
| [0006. Crates and layers](0006-crates.md) | Which crate owns what, and which crate can depend on which crate? |
| [0007. Layout input](0007-layout-input.md) | Where does the layout of a Word, PowerPoint or Excel source stay, and how does it find its block after a filter? |
| [0008. Storage modes](0008-storage-modes.md) | How does a command hold a document in memory? |
| [0009. Scope guard](0009-scope-guard.md) | Which products does Weavon not build? |
| [0010. CSS crates under MPL-2.0](0010-css-licence.md) | Under which rules can Weavon use `cssparser` and `lightningcss`? |

[`review-sheet.md`](review-sheet.md) has example locators and placement questions with their answers. A reviewer answers it from the records only.

## Checks

Two scripts check that the records and the workspace agree. Each script needs no compile.

- `python3 tools/check_adrs.py` checks the records. It fails when this index names a missing file, or when a record is not in this index. It also fails when a record has no `## Decision` section or no `## Rejected options` section. It also fails when [0008](0008-storage-modes.md) has no section for one of the three storage modes.
- `python3 tools/adr/check_crates.py` compares the tables of [0006](0006-crates.md) with `cargo metadata --format-version 1 --no-deps`. It fails when a crate has no row, or when a dependency goes up a layer. It also fails when a link between formats is not in the fixed list.

The tests of both scripts are in `tools/adr/`. Run them with `python3 -m unittest discover -s tools/adr`.

## Add a record

1. Use the sections `Context`, `Decision`, `Reasons` and `Rejected options` of an existing record. Add `Not decided` when a part of the question stays open.
2. Give the file the next free number, for example `0011-name.md`.
3. Add a row for the file to the table of this index.
4. Run `python3 tools/check_adrs.py`.

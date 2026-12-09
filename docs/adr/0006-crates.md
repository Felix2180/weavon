# 0006. Crates and layers

Status. Accepted. Recorded on 2026-12-09. The owner settled the names of the planned crates on 2026-12-08.

## Context

The workspace has many crates. A contributor must know which crate owns new code, and which crates that crate can depend on. Cargo stops a dependency cycle, but it does not stop a low crate from depending on a high crate through a long path. Such a path makes a small crate pull in most of the workspace. This record gives each crate one row, and [`tools/adr/check_crates.py`](../../tools/adr/check_crates.py) compares the rows with `cargo metadata`.

## Decision

### Planned crates

Each planned crate has a plane of [0005](0005-four-planes.md). A planned crate with no folder in `crates/` is not built yet. When its folder exists, its `weavon-*` dependencies must be in the column "Allowed dependencies".

| Crate | Plane | Inputs | Outputs | Allowed dependencies |
| --- | --- | --- | --- | --- |
| `weavon-scene` | P2 | The page setup, styles, runs, tables and floats that a reader of a page format (DOCX, PPTX, XLSX) finds in the source | `SceneDoc`, and the draw order of `link`, which `weavon-typeset` reads | `weavon-ast`, `weavon-core` |
| `weavon-pages` | P3 | None. It is a data model | Positioned pages | none |
| `weavon-cos` | P6 | PDF files | PDF objects | not decided |
| `weavon-typeset` | P3, as its producer | The document tree (P1) and the typed layers (P2) | Positioned pages (P3) | not decided |
| `weavon-understand` | From P3 to P1 | Positioned pages (P3) | The document tree (P1) | not decided |
| `weavon-align` | P1 and P2 | The document tree (P1) and the typed layers (P2) | The links between the tree and each layer | not decided |
| `weavon-trust` | P6 | PDF objects | Signatures of PDF objects | not decided |

### Layers

Each crate has a layer. A dependency goes down. A crate can depend on a crate in a lower layer or in its own layer, and it cannot depend on a crate in a higher layer. The order is 0, 1, 2, 3, 4, 5. Layer 2 has two parts, 2a and 2b. These rules also apply.

1. Layer 2 holds the format crates.
2. A 2a crate is a leaf format. It has no link to a different format crate.
3. A 2b crate is a composite format, or `weavon-pdf`. It links only to the format crates in its column "Format links". The list is fixed. A new link needs a change of this table in the same change as the code.
4. A split crate of [ADR 36](../ADR.md#adr-36-hot-and-cold-split-crates) has the layer of its parent crate. The name of a split crate is the name of a different `weavon-*` crate, its parent, with `-core` or `-cold` after it. Only the parent crate can depend on a split crate. A crate and its split crates count as one format.
5. A link is a normal dependency or a build dependency. A dev dependency is not a link, because only tests use it and it is not in the library.
6. Each entry of the allowlist below is an exception to rules 2 to 4 and to the direction rule.

This table has one row for each crate, and the check reads it. The row of a planned crate gives its layer before its folder exists.

| Crate | Layer | Format links |
| --- | --- | --- |
| `weavon-ast` | 0 |  |
| `weavon-ast-core` | 0 |  |
| `weavon-buildutil` | 0 |  |
| `weavon-data` | 0 |  |
| `weavon-layout` | 0 |  |
| `weavon-layout-core` | 0 |  |
| `weavon-yaml` | 0 |  |
| `weavon-archive` | 1 |  |
| `weavon-citeproc` | 1 |  |
| `weavon-core` | 1 |  |
| `weavon-embed` | 1 |  |
| `weavon-font` | 1 |  |
| `weavon-highlight` | 1 |  |
| `weavon-highlight-core` | 1 |  |
| `weavon-math` | 1 |  |
| `weavon-native` | 1 |  |
| `weavon-scene` | 1 |  |
| `weavon-tagsoup` | 1 |  |
| `weavon-tagsoup-core` | 1 |  |
| `weavon-templates` | 1 |  |
| `weavon-vector` | 1 |  |
| `weavon-commonmark` | 2a |  |
| `weavon-commonmark-cold` | 2a |  |
| `weavon-djot` | 2a |  |
| `weavon-docx` | 2a |  |
| `weavon-html` | 2a |  |
| `weavon-html-core` | 2a |  |
| `weavon-html-reader` | 2a |  |
| `weavon-html-reader-cold` | 2a |  |
| `weavon-latex` | 2a |  |
| `weavon-latex-core` | 2a |  |
| `weavon-latex-reader` | 2a |  |
| `weavon-latex-reader-core` | 2a |  |
| `weavon-org` | 2a |  |
| `weavon-pod` | 2a |  |
| `weavon-roff` | 2a |  |
| `weavon-rst` | 2a |  |
| `weavon-rtf` | 2a |  |
| `weavon-tabular` | 2a |  |
| `weavon-typst` | 2a |  |
| `weavon-asciidoc` | 2b | `weavon-html-reader` |
| `weavon-bibtex` | 2b | `weavon-latex`, `weavon-latex-reader` |
| `weavon-epub` | 2b | `weavon-html`, `weavon-html-reader` |
| `weavon-ipynb` | 2b | `weavon-markdown`, `weavon-markdown-writer` |
| `weavon-light` | 2b | `weavon-html`, `weavon-markdown`, `weavon-markdown-writer` |
| `weavon-markdown` | 2b | `weavon-latex-reader` |
| `weavon-markdown-core` | 2b | none |
| `weavon-markdown-writer` | 2b | `weavon-html` |
| `weavon-odt` | 2b | `weavon-html` |
| `weavon-office` | 2b | `weavon-docx` |
| `weavon-pdf` | 2b | none |
| `weavon-tail-writers` | 2b | `weavon-html` |
| `weavon-wiki` | 2b | `weavon-html` |
| `weavon-xmlformats` | 2b | `weavon-html` |
| `weavon-lua` | 3 |  |
| `weavon-wasm-filter` | 3 |  |
| `weavon` | 4 |  |
| `weavon-c` | 5 |  |
| `weavon-cli` | 5 |  |
| `weavon-harness` | 5 |  |
| `weavon-server` | 5 |  |
| `weavon-wasm` | 5 |  |

### Allowlist

| From | To | Reason |
| --- | --- | --- |
| `weavon-latex-core` | `weavon-layout-core` | The hot LaTeX writer loops use the hot layout sink directly. [`docs/ARCHITECTURE.md`](../ARCHITECTURE.md#internal-hot-and-cold-crates) names this one exception to the parent rule of split crates. |

## Reasons

- One row for each crate answers "which crate owns X" from one table.
- Dependencies that go only down keep a low crate small. A test of `weavon-ast` does not build a format crate.
- A leaf format with no link to a different format can move to a WebAssembly pack or a Cargo feature alone.
- A fixed list of links makes each new link between formats a visible change in this table.
- A split crate is a part of its parent crate. When Rust can set the optimization level of one function, its code moves back into the parent, and no other crate must change.
- The check runs on `cargo metadata --no-deps`, so it needs no compile.

## Rejected options

- **No layers, only the rule of Cargo that stops cycles.** A low crate could still pull in most of the workspace through a long path.
- **One layer for all format crates, with no 2a and 2b parts.** Each format could link to each other format, and a format could not move out alone.
- **Free links between 2b crates with no list.** A new link between formats would not be visible in a review.
- **Dev dependencies as links.** A test of `weavon-lua` uses the `weavon` crate. That use does not put `weavon` into the library of `weavon-lua`.
- **A layer for each split crate of its own.** The split is temporary. It must not change the place of the code in the layers.
- **Different names for the planned crates.** The owner settled the names on 2026-12-08.

## Not decided

- The allowed dependencies of the planned crates that have "not decided" in the table. The check fails when the folder of such a crate exists, so the decision comes with the first code of the crate.
- Whether a 2b crate can link to a different 2b crate. Today `weavon-ipynb` and `weavon-light` link to `weavon-markdown` and to `weavon-markdown-writer`, which are 2b crates. The table records these links as they are.

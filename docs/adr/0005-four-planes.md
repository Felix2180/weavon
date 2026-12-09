# 0005. Four planes

Status. Accepted. Recorded on 2026-12-09.

## Context

Weavon reads and writes text formats, office formats and PDF. Each kind of format holds a document at a different level. Markdown holds structure. A Word file holds structure and page layout. A PDF holds positioned glyphs inside file objects. Code that mixes these levels in one model is hard to test, and each new format adds special cases to it. A plane is one level of this kind, with its own model.

## Decision

1. Weavon has four planes. P0 Runtime is under the other three planes.

   | Plane | What it holds | Model in the code |
   | --- | --- | --- |
   | P0 Runtime | System access, limits and deadlines for each other plane | `Context`, `Host` and `Limits` in `weavon-core` |
   | P6 Objects | The objects of a file container, for example the objects of a PDF file and their signatures | `weavon-cos` and `weavon-trust` of [0006](0006-crates.md) |
   | P3 Scene | Positioned pages, with each glyph, line and image at its place on a page | `weavon-pages` of [0006](0006-crates.md) |
   | P1 Semantic Tree, with P2 Typed Layers | P1 is the document tree. P2 is the typed data beside the tree that the tree cannot hold, for example source spans and source layout | P1 is `weavon_ast::Pandoc`. P2 is `SpanTable`, `OfficeShadow` and `SceneDoc` of [0007](0007-layout-input.md) |

2. There is no fifth document model. A new feature uses one of the planes, or it adds a typed layer to P2.
3. These arrows connect the planes. The crate that owns each arrow is in [0006](0006-crates.md).

   | Arrow | Crate |
   | --- | --- |
   | P1 and P2 to P3 (typesetting) | `weavon-typeset` |
   | P3 to P1 (structure from positioned pages) | `weavon-understand` |
   | Between P1 and P2 (alignment) | `weavon-align` |

## Reasons

- Each plane has one model, so a test of one plane needs no other plane.
- The document tree stays as Pandoc gives it. Compat mode, `-t json` and Lua filters see the same tree as Pandoc. Data that the tree cannot hold goes into P2 and not into the tree.
- A fifth model would need its own readers, writers and tests. Each feature would have to say which model it uses.
- P0 under each plane keeps system access in one place, so `--sandbox`, the C library, the server and the WebAssembly module stay safe in each plane.

## Rejected options

- **One model for all formats, with layout fields in the document tree.** The tree would differ from the Pandoc tree, and compat output would change.
- **A separate document model for each output format.** Each format pair would need its own conversion code.
- **System access in each plane.** A plane could read a file or the clock without the limits of `Host`.

## Not decided

This record does not give the rule that admits a new arrow between planes.

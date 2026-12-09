# 0007. Layout input

Status. Accepted. Recorded on 2026-12-09.

## Context

A page writer must draw a Word, PowerPoint or Excel source as it looks in the source. The Pandoc document tree has no field for page size, paragraph style, run format or table borders. Filters run between the reader and the writer, and a filter can add, remove or change blocks. So the layout of the source must stay outside the tree, and the writer must find the source layout of each block again after the filters ran.

## Decision

1. The document tree stays as Pandoc gives it. `-t native`, `-t json` and Lua filters see no layout field.
2. `SceneDoc` in the crate `weavon-scene` holds what the source says about layout. Its types are format-neutral. One `Section` is one Word section, one slide or one sheet. `SceneDoc` is a typed layer of P2 in [0005](0005-four-planes.md).
3. `SceneDoc::blocks` holds the hash (`BlockHash`) of each top-level block that the reader made. A body node links to its block by `BlockRef { ordinal }`, the index of the block in that list. `BlockRef` holds no hash, because `SceneDoc::blocks` owns each hash.
4. `SceneDoc::new` is the only constructor. It refuses parts that have one of these faults.
   - two nodes that have one identifier
   - an ordinal that is lower than the ordinal of an earlier node
   - an ordinal outside the block list
   - a frame that is not an earlier text box of the same story
5. After the filters ran, the function `link` aligns the source block hashes with the hashes of the tree blocks by longest common subsequence, as `diff` aligns lines. The common blocks at the start and at the end match one to one first.
6. `link` returns the draw order. Each tree block occurs once, in tree order.
   - A source span with a match styles its tree block (`Placement::Styled`).
   - A source span with no match is not drawn. When the next tree block also has no match, that block takes the place of the span with the default style.
   - A tree block with no match gets the default style (`Placement::Default`).
   - A body node with no `BlockRef` outside a span stays between its neighbours (`Placement::Loose`).
7. With no filter, the alignment is the identity. Each span styles the block at its ordinal.
8. A source with no `SceneDoc`, for example Markdown, gives the default style to each block.

## Reasons

- Compat mode must give the same tree as Pandoc. Layout fields in the tree would change `-t native` and `-t json` output and the input of each filter.
- Format-neutral types let one page writer draw a Word, PowerPoint or Excel source with one code path.
- A hash alignment finds each block after a filter moved, removed or added blocks. An index alone points at the wrong block after a filter removes one block.
- The common start and end match first, so a small change to a large document stays fast and gives the identity where no block changed.
- One constructor that checks each rule means `link` can trust each `SceneDoc` it gets.

## Rejected options

- **Layout fields in the document tree.** Compat output and filter input would differ from Pandoc.
- **A different layout model for each source format.** Each page writer would need code for each format.
- **A link by block index only.** A filter that removes one block moves each later style to the wrong block.
- **A link by hash only, with no order.** Two blocks with the same text have the same hash, so the link could pick the wrong one. The common subsequence keeps the order.
- **A hash in each `BlockRef`.** Each hash would be stored twice, and the two copies could differ.

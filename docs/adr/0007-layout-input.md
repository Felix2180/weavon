# 0007. Layout input

Status. Accepted. Recorded on 2026-12-09. The code is not on `main` yet. This record lands with the crates `weavon-scene` and `weavon-align`, or after them.

## Context

A page writer must draw a Word, PowerPoint or Excel source as it looks in the source. The Pandoc document tree has no field for page size, paragraph style, run format or table borders. Filters run between the reader and the writer, and a filter can add, remove or change blocks. So the layout of the source must stay outside the tree. The writer must find the source layout of each block again after the filters ran.

## Decision

### The model

1. The document tree stays as Pandoc gives it. `-t native`, `-t json` and Lua filters see no layout field.
2. `SceneDoc` in the crate `weavon-scene` holds what the source says about layout. Its types are format-neutral. One `Section` is one Word section, one slide or one sheet. `SceneDoc` is a typed layer of P2 in [0005](0005-four-planes.md). `weavon-scene` holds only the data model.
3. `SceneDoc::blocks` holds the hash and the kind of each top-level block that the reader made. The kind is the block variant. For a `Div` that holds exactly one block, the kind is the kind of that block.
4. A body node links to its block by `BlockRef { ordinal }`, the index of the block in `SceneDoc::blocks`. `BlockRef` holds no hash, because `SceneDoc::blocks` owns each hash.
5. `SceneDoc::new` is the only constructor. It refuses parts that have one of these faults.
   - two nodes that have one identifier
   - an ordinal that is lower than the ordinal of an earlier node
   - an ordinal outside the block list
   - a frame that is not an earlier text box of the same story

### The link

6. The function `link` in the crate `weavon-align` connects the tree and `SceneDoc` after the filters ran. It is the alignment arrow between P1 and P2 of [0005](0005-four-planes.md).
7. `link` aligns the source blocks with the tree blocks by hash, with a longest common subsequence, as `diff` aligns lines. When two alignments have the same length, a tie rule picks one. The rule takes the smallest sum of the distances between tree index and ordinal. When that is equal, it takes the largest sum of ordinals, and then the smallest sum of tree indices.
   - The hash is exact. A block with one changed word has a different hash, so it does not match. It pairs inside its gap by rule 8.
   - `link` aligns only the top-level blocks of rule 3. A block inside a `Div` or a callout does not align alone.
8. The unmatched blocks pair inside each gap. A gap is the part before the first match, between two matches, or after the last match. The last unmatched tree block of a gap pairs with the last unmatched source block, the one before with the one before. Extra tree blocks pair with the first source block of the gap.
9. `link` returns the draw order. Each tree block occurs once, in tree order.
   - A matched block with a source span gets the format of the span (`Placement::Styled`).
   - A paired block whose kind is the kind of the span gets the format of that span (`Placement::Replaced`). So a filter that changes the text of a paragraph keeps its format.
   - Each other tree block gets the default format (`Placement::Default`).
   - A span that gets no styled and no replaced block is not drawn.
   - A body node with no `BlockRef` outside a span stays between its neighbours (`Placement::Loose`).
10. With no filter, the alignment is the identity. Each span styles the block at its ordinal.
11. A source with no `SceneDoc`, for example Markdown, gives the default format to each block.
12. A block that a filter moves to a different gap does not keep the format of its source span. It gets the format of the span that it pairs with in its new gap, when the kinds are the same, or the default format.
13. The DOCX writer of today keeps the format of a moved block, because its replay looks up each block by hash alone. That replay moves to `link` in a later step of the Word work. That step adds a test in which a filter moves a block.

## Reasons

- Compat mode must give the same tree as Pandoc. Layout fields in the tree would change `-t native` and `-t json` output and the input of each filter.
- Format-neutral types let one page writer draw a Word, PowerPoint or Excel source with one code path.
- A data model with no alignment code lets each reader fill a `SceneDoc` without the alignment code. The alignment has one owner, `weavon-align`, which can also align the other P2 layers.
- A hash alignment finds each block after a filter moved, removed or added blocks. An index alone points at the wrong block after a filter removes one block.
- The tie rule makes the result the same on each run when equal blocks repeat.
- The pairing in a gap keeps the format of a paragraph whose text a filter changed. The kind test stops a table from getting the format of a paragraph.
- One alignment rule for each writer gives the same result for the same filter. Two rules give two results for a moved block.
- One constructor that checks each rule means `link` can trust each `SceneDoc` it gets.

## Rejected options

- **Layout fields in the document tree.** Compat output and filter input would differ from Pandoc.
- **A different layout model for each source format.** Each page writer would need code for each format.
- **`link` in `weavon-scene`.** Each reader that fills a `SceneDoc` would also build the alignment code, and the alignment of P1 and P2 would have two owners.
- **A link by block index only.** A filter that removes one block moves each later style to the wrong block.
- **A link by hash only, with no order.** Two blocks with the same text have the same hash, so the link could pick the wrong one. The common subsequence keeps the order.
- **A hash in each `BlockRef`.** Each hash would be stored twice, and the two copies could differ.

## Later records

A later record decides whether `link` aligns the inlines inside a block, so that a format of a word can follow a change of the block.

# 0008. Storage modes

Status. Accepted. Recorded on 2026-12-09.

## Context

The commands of [0001](0001-commands.md) use a document in different ways. A conversion reads the full document and writes a new one. A search in a large PDF needs only one page at a time. An edit of a signed PDF must not change the bytes that the signature covers. One way to hold a document in memory cannot serve each of these uses. A storage mode is one way to hold a document while a command works on it.

## Decision

Weavon has three storage modes. Each command uses one of them.

### WholeDocument

`WholeDocument` holds the full document tree, and its typed layers of [0005](0005-four-planes.md), in memory.

It applies when any part of the output can depend on any part of the input. Each conversion uses this mode. For example, a table of contents, a footnote list, a citation list and a filter each read the full tree. Compat mode always uses this mode, because Pandoc gives each filter the full tree.

### WindowedStream

`WindowedStream` holds one window of the input at a time, for example one page or one sheet. Weavon reads the next window after it releases the previous one. Memory depends on the size of the largest window, not on the size of the file.

It applies when the result for one window does not depend on the other windows. The input is too large to hold in memory, or the command needs only some windows. A locator of [0002](0002-locators.md) names the window of each result.

### EditOverlay

`EditOverlay` keeps the bytes of the source file and holds each change beside them. The writer copies the bytes that did not change and adds the changes.

It applies when a command changes a document and each byte that the change does not touch must stay the same. For example, a PDF signature covers a byte range of the file. A change that the writer adds after that range, as a PDF incremental update, keeps the earlier signature valid.

## Reasons

- A conversion needs the full tree, because Pandoc semantics let each part of the output read each part of the input.
- A file of many gigabytes can be larger than the memory of the machine. A window keeps memory bounded by the window.
- A full rewrite of a signed PDF makes each earlier signature invalid. An overlay keeps the signed bytes.
- Three named modes let each command state its memory use and its write behaviour in one word.

## Rejected options

- **`WholeDocument` for each command.** A search in a very large file would need memory for the full file.
- **`WindowedStream` for conversions.** A table of contents or a citation list needs the full document.
- **A full rewrite for each edit.** Each earlier signature of a PDF would become invalid, and each unchanged byte of the file could change.

## Not decided

This record gives the storage mode of the convert form only. It does not give the storage mode of the other commands of [0001](0001-commands.md).

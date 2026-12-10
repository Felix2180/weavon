### Fixed

- `weavon.compat.convert_file` with no `format` picks the reader from the file extension with the table of the `weavon` command. For example, `page.1` is read as man, `a.lhs` as literate Haskell Markdown, and `a.ctx` as ConTeXt.

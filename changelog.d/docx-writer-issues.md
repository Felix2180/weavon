### DOCX writer

- Write no `w:tbl` element for a figure with no content or a table with no
  row (issue 95). Word reported unreadable content for such a table. The
  caption stays. Pandoc writes the table, see `I-DOCX-W02`.
- End a table cell that ends with a nested table with an empty paragraph, as
  Pandoc does. Word reported unreadable content for such a cell.
- Keep the caption and the bookmark of a table with no column. Before, the
  writer dropped the full table.

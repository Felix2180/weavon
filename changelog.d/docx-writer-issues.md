### DOCX writer

- Write no `w:tbl` element for a figure with no content or a table with no
  row (issue 95). Word reported unreadable content for such a table. The
  caption stays. Pandoc writes the table, see `I-DOCX-W02`.
- End a table cell that ends with a nested table with an empty paragraph, as
  Pandoc does. Word reported unreadable content for such a cell.
- Keep the caption and the bookmark of a table with no column. Before, the
  writer dropped the full table.
- Define the `Bibliography` style in the default `styles.xml` (issue 102).
  Before, `--citeproc` output used the style but did not define it.
- In compat mode without `--reference-doc`, define each style ID of the
  Pandoc default, and write the title and the headings of levels 1 to 3 in
  28, 20, 16 and 14 points, not bold, as Pandoc does (issue 102). The styles
  are hand-written. Captions are italic.
- In compat mode, give a block quote in a footnote the `FootnoteBlockText`
  style, as Pandoc does.

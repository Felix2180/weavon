### DOCX writer

- In native mode, write no `w:tbl` element for a figure with no content or a
  table with no row or no column (issue 95). The caption stays. Compat mode
  writes the table with no row, as Pandoc does.
- End a table cell that ends with a nested table with an empty paragraph, as
  Pandoc does. MS-OI29500 section 17.4.65 says that Word cannot open a file
  whose cell does not end with a paragraph.
- Write a table with no column, with its caption and its bookmark, as Pandoc
  does. Before, the writer dropped the full table.
- In compat mode, number a list item as Pandoc does. An item that starts with
  a table or a figure has no number and no empty numbered paragraph. A table
  in a list item is indented to the level of the item. A plain block at any
  depth of a list item takes the `Compact` style.
- In compat mode, give the paragraphs of a nested table cell the alignment of
  each outer cell and of a figure, as Pandoc does. Pandoc writes one `w:jc`
  element for each distinct alignment.
- Define the `Bibliography` style in the default `styles.xml` (issue 102).
  Before, `--citeproc` output used the style but did not define it.
- In compat mode without `--reference-doc`, define each style ID of the
  Pandoc default with the values that Word shows for Pandoc output (issue
  102). Body text is 12 point Aptos with 10 points of space after each
  paragraph, the title is 28 point Aptos Display and centred, and headings
  have the colours, sizes and spacing of Pandoc output. The `lang` field sets
  the default language of the styles, as in Pandoc output. The styles are
  hand-written.
- Apply the `lang` field to the default language of `styles.xml` as Pandoc
  does, also with `--reference-doc`. The tag keeps its subtags up to the first
  one that does not parse, so `en-x-a"b` gives `en-x`.
- In native mode without `--reference-doc`, write `w:docDefaults` with the
  native body text (11 point Calibri) and base each paragraph style on
  `Normal`. Before, list items, table cells, the bibliography and the headings
  had no font and fell back to 10 points in Word.
- In compat mode, give a block quote in a footnote the `FootnoteBlockText`
  style, as Pandoc does.

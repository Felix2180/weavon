### AsciiDoc

- The AsciiDoc writers put `{empty}` before a paragraph that starts like an
  ordered list item, as <!-- fact:pandoc_version -->Pandoc 3.14<!-- /fact -->
  does. This now covers letters, roman numerals, the delimiters `)` and
  `(…)`, and the first paragraph of a list item, so Asciidoctor no longer
  reads a paragraph such as `a. x` or `iv) x` as a list. A simple table cell
  or a tight list item keeps text such as `1. Sing.` without `{empty}`.
- In native mode the AsciiDoc writers also put `{empty}` before a `Plain`
  block on its own lines and before text that Asciidoctor reads as an
  ordered list but Pandoc leaves alone, such as `A. Smith` or `. x`.

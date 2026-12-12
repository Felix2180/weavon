### AsciiDoc

- In native mode the AsciiDoc writers put `{empty}` before a paragraph that
  starts with `-` or `•` and a blank, such as `- x`, with a roman numeral
  and `)` in any case and length, such as `Iv) x`, or with six or more
  dots. They also put `{empty}` after a description list delimiter, as in
  `term::{empty} def`. So Asciidoctor no longer reads such a paragraph as a
  list. Compat mode writes these as
  <!-- fact:pandoc_version -->Pandoc 3.14<!-- /fact --> does.

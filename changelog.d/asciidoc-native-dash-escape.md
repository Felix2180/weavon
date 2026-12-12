### AsciiDoc

- In native mode the AsciiDoc writers put `{empty}` before a paragraph that
  starts with `-` and a blank, such as `- x`, so Asciidoctor no longer reads
  it as a bullet list item. Compat mode writes it without `{empty}`, as
  <!-- fact:pandoc_version -->Pandoc 3.14<!-- /fact --> does.

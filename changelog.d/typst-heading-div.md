### <!-- fact:pandoc_version -->Pandoc 3.14<!-- /fact --> compatibility

- The Typst writer writes a div that starts with a heading with no
  identifier as a section. It drops the `#block[...]`, and the heading takes
  the label of the div (#125).

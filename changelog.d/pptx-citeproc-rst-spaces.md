### <!-- fact:pandoc_version -->Pandoc 3.14<!-- /fact --> compatibility

- Match <!-- fact:pandoc_version -->Pandoc 3.14<!-- /fact --> in the PPTX reader for spaces. A line break in a slide
  title reads as a space, and a body paragraph keeps one space at its end.
- Match <!-- fact:pandoc_version -->Pandoc 3.14<!-- /fact --> in citations for a period or a comma after an italic,
  bold or span part that ends with a quote. With `punctuation-in-quote`, the
  character moves into that quote, for example `*Notes on "the Sea."*`.
- Match <!-- fact:pandoc_version -->Pandoc 3.14<!-- /fact --> in the RST reader for the `math` directive. Each block
  of the directive loses the leading spaces of its first line and keeps the
  relative indent of its other lines.

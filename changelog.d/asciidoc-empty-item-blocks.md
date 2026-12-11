### AsciiDoc

- The AsciiDoc writers drop an empty paragraph before the text of a list
  item, as <!-- fact:pandoc_version -->Pandoc 3.14<!-- /fact --> does. They
  wrote `* ` and then a `+` continuation, which Asciidoctor printed as text.
- In compat mode, nothing follows the `+` of a list item block that renders
  empty, such as an empty `div`, as in Pandoc. Native mode keeps a blank line
  there, because Asciidoctor prints a second `+` before a paragraph as text.

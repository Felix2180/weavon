### AsciiDoc

- In native mode, the AsciiDoc writer writes a trailing hard break after the
  closing mark of a quote, a superscript and a subscript, as in `^a^ +`. A
  quote has no unconstrained mark and a superscript or subscript cannot hold a
  line break, so Asciidoctor printed the marks as text when the closing mark
  started a line. A paragraph that starts with a hard break starts with
  `{empty} +`, because Asciidoctor read ` +` at the start of a paragraph as a
  literal block. Compat mode is unchanged.

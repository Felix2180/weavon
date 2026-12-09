### <!-- fact:pandoc_version -->Pandoc 3.14<!-- /fact --> compatibility

- The Djot writer writes `{_` and `_}` and the braced forms of `*`, `^`, `~`
  and quotes when the content is empty, starts or ends with a space, or sits
  inside the same delimiter. Before, Djot read the bare delimiters back as
  text (#107).
- The Djot writer keeps a span without attributes as `[x]{}`. Before, it
  wrote only the span content, so a round trip lost the span (#108).

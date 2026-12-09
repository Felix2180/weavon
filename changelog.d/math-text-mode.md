### <!-- fact:pandoc_version -->Pandoc 3.14<!-- /fact --> compatibility

- Match <!-- fact:pandoc_version -->Pandoc 3.14<!-- /fact --> for the text mode of TeX math in each writer that shows math.
  The text accents (`$\text{caf\'e}$`), the text symbols (`\ss`, `\ae`, `\euro`,
  `\textbackslash`, `\quad`), `---`, `%` and `\char` now convert in text and in
  math. A formula that Pandoc refuses gives the same warning and the same TeX
  fallback in DocBook, JATS, TEI, ms, man, RTF and PPTX (#97).

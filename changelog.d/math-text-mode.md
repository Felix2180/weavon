### <!-- fact:pandoc_version -->Pandoc 3.14<!-- /fact --> compatibility

- Match <!-- fact:pandoc_version -->Pandoc 3.14<!-- /fact --> for text in TeX math, such as `$\text{caf\'e}$`, in each writer that shows math.
  Text accents, text symbols (`\ss`, `\ae`, `\euro`, `\textbackslash`,
  `\quad`), `---`, `%` and `\char` now convert inside `\text{}` and in math.
  A formula that Pandoc refuses gives the same warning and the same TeX in
  DocBook, JATS, ms, man, RTF and PPTX. TEI writes the TeX with no escapes, as
  Pandoc does (#97).

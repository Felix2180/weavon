### <!-- fact:pandoc_version -->Pandoc 3.14<!-- /fact --> compatibility

- Match <!-- fact:pandoc_version -->Pandoc 3.14<!-- /fact --> in the Org reader for drawers. A line `:END:` opens a drawer
  when a later `:END:` line closes it. A drawer name is any text without a
  space or a colon. A drawer runs past a headline. The reader hides a
  `LOGBOOK` drawer unless the `d` option names it.
- Match <!-- fact:pandoc_version -->Pandoc 3.14<!-- /fact --> in the Org reader for counter cookies. A cookie such as `[@x]`
  with one letter sets the number of an ordered list, and a bullet item drops
  its cookie.
- Match <!-- fact:pandoc_version -->Pandoc 3.14<!-- /fact --> in the Org reader for `#+options`. A word without a colon now
  gives the warning `Ignoring unknown Org export option`.
- Match <!-- fact:pandoc_version -->Pandoc 3.14<!-- /fact --> in the Org reader for the last line of an included file
  without a final newline. A comment line or a fixed-width line there is a
  plain block of text. A file of only comment lines is not included.

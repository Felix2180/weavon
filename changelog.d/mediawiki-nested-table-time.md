### Fixed

- The MediaWiki reader no longer takes time that grows with the nesting depth
  times the text of a table cell. A table nested 4,000 deep around 800 KB of
  text read in more than 5 minutes and now reads in about 4 seconds.

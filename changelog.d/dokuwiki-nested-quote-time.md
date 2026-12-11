### Fixed

- The DokuWiki reader no longer takes time that grows with the square of the
  quote depth. A quote nested 16,000 deep read in 37 seconds and now reads in
  less than a second, and a quote nested 4,000 deep around 800 KB of text no
  longer hangs.

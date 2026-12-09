### Fixed

- The Org reader checks for a keyword block in a list item only on a line that
  starts with `#+`. Since #91 it read the indentation of each item line three
  more times at each list level, so a deep list took longer to read.

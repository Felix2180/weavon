### <!-- fact:pandoc_version -->Pandoc 3.14<!-- /fact --> compatibility

- The HTML reader keeps the default column widths of a table that has `col`
  elements whose widths it cannot read, such as `<col width="30">`. It used to
  give each column an equal fixed share of the width when a cell held a line
  break or more than one block, as it does for a table with no `col` element.
  Pandoc does that only for a table with no `col`.

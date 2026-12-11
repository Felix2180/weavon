### Fixed

- The MediaWiki reader reads deeply nested tables in time that grows with the
  text. Before, the time grew with the nesting depth times the text of a cell,
  so a deep table around a long text could hang.

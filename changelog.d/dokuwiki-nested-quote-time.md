### Fixed

- The DokuWiki reader reads deeply nested quotes in time that grows with the
  depth. Before, the time grew with the square of the depth, so a deep quote
  could hang.

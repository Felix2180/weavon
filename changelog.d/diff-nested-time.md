### Fixed

- `weavon diff` compares deeply nested blocks in time that grows with the
  depth. Before, each level compared and hashed the whole tree below it again,
  so a change inside a deep quote or list could hang.

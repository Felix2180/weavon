### Security

- The Lua garbage collector owns the compiled code of an LPeg pattern. A
  script that keeps, brings back or changes a pattern gets the match result
  or a Lua error, also with `--sandbox`.
- An LPeg pattern that is too deep for the C stack or too large for LPeg
  gives a Lua error, also with `--sandbox`. The work of LPeg on a pattern
  counts against the limits of the script.
- LPeg checks the Lua stack before it gives each value of a match.

### Fixed

- The `weavon` program compiles each LPeg pattern of nested captures that
  <!-- fact:pandoc_version -->Pandoc 3.14<!-- /fact --> compiles.

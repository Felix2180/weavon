### Fixed

- The ANSI writer writes deeply nested quotes faster. Before, each quote
  walked the whole quote inside it again to drop its trailing blank line.

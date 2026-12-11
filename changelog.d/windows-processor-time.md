### Fixed

- On Windows, `os.clock` and `pandoc.system.cputime` in a Lua script give
  the processor time of the process. Before, they gave the time since the
  start of the process.
- With `--sandbox`, `os.clock` reads the same processor clock as without
  `--sandbox`.

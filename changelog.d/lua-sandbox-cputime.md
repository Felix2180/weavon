### Fixed

- In native mode with `--sandbox`, a Lua script has `pandoc.system.cputime`.
  It reads the same processor clock as `os.clock`.

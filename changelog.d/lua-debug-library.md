### Security

- In a Lua filter outside `--sandbox`, a hook of `debug.sethook` runs after
  the instruction limit, the deadline and the cancel check of the filter,
  and does not replace them.
- In a Lua filter outside `--sandbox`, `debug.setupvalue` on a C function
  gives a Lua error for an upvalue that exists. Each other function of the
  `debug` library gives the result of <!-- fact:pandoc_version -->Pandoc 3.14<!-- /fact -->.
- An internal value of Weavon that a Lua script reaches has no metatable
  that the script can read or change, and its finalizer works only when the
  garbage collector calls it.

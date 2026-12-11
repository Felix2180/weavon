### Security

- A match with an `lpeg.utfR` pattern of a negative code point no longer
  crashes.
- A Lua filter that does a long string operation in each step of a loop no
  longer stops with `error in error handling`.
- LPeg captures, substitutions and the build of a large pattern count against
  the instruction limit. A string or substitution capture nested deeper than
  the C stack allows gives a Lua error.
- Each `warn`, `pandoc.log.info` and `pandoc.log.warn` message counts against
  the instruction limit and the memory limit of a Lua filter.
- A Lua function that a program keeps after its Lua runtime ends stays safe
  to call.
- In `--sandbox`, `io.open`, `file:read`, `os.date`, `require`, `loadfile`
  and `package.searchpath` accept text longer than the pattern limit.
- `tonumber`, a plain `string.find` and `pandoc.zip` count their work against
  the instruction limit. `pandoc.zip` counts its buffers against the memory
  limit.
- In `--sandbox`, a field that a script sets on a file does not change the
  file.
- The work of a Lua filter counts against its instruction limit also after a
  different Lua runtime on the same thread ends.

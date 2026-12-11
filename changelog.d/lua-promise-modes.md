### Security

- With `--sandbox`, and in `weavon server`, a Lua filter, reader or writer
  cannot leave the sandbox. It has no `debug` library, and it cannot load C
  code, load a binary Lua chunk or start a program.
- With `--sandbox`, and in `weavon server`, each document gets a new Lua
  state. The output of `print`, `io.write` and `warn` goes through the host
  of the conversion, and `pandoc.cli.repl` gives a Lua error. `weavon server`
  drops the output and keeps each warning in the messages of the reply.
- Without `--sandbox`, and with `--compat=pandoc`, a Lua script has the same
  access as Weavon itself, as in <!-- fact:pandoc_version -->Pandoc 3.14<!-- /fact -->.
- Each long loop in a function of the Lua string, table, utf8, os and base
  libraries counts against the instruction limit of the script and stops
  at its deadline. Examples are `string.pack`, `table.unpack`,
  `utf8.codes` and `os.date`.
- The work inside one Lua instruction counts against the instruction limit
  of the script and stops at its deadline. Examples are a compare, a hash
  or a copy of a long string, the conversion of a string to a number, a
  call with many values and the parse of a chunk.
- With `--sandbox`, and in `weavon server`, the text that a Lua script
  reads or writes through the host counts against the instruction limit
  of the script. This includes `print`, `warn` and the finalizer of a file.
- With `--sandbox`, and in `weavon server`, the work of `os.date` counts
  against the instruction limit, and its text counts against the memory
  limit before the host makes it.
- With `--sandbox`, and in `weavon server`, each warning of a Lua script
  counts against the memory limit of the script, because the log of the
  conversion keeps the warning until the conversion ends.

### Fixed

- A Lua state that `weavon build` uses again for the next document now
  starts with a new random seed, the default settings of the garbage
  collector and no file of the earlier document. A filter that uses the
  `debug` library, changes the hook or changes the locale gets a new state
  for the next document.
- A Lua filter that changes the locale no longer changes the locale of the
  next document. This includes each category of the locale, a filter that
  fails, and a change in a finalizer.
- A Lua filter that `weavon build` runs on more than one document now has
  `warn`, `pandoc.read`, `pandoc.write`, `pandoc.utils.citeproc`,
  `pandoc.template.compile`, the system functions, `pandoc.pipe` and
  `pandoc.path.exists` for each document. Each document starts with the
  `Lua warning` text off.
- With `--sandbox`, `os.clock` gives 0.0 when the host has no processor
  clock, and `os.tmpname` takes its folder only from the host.
- With `--sandbox`, `os.date` keeps each byte of the format, gives a table
  only for the format `*t`, and raises the error of the C library as a
  string, as in <!-- fact:pandoc_version -->Pandoc 3.14<!-- /fact -->.
- A finalizer that runs at the end of a Lua filter, reader or writer can
  call the functions of `pandoc`, as in <!-- fact:pandoc_version -->Pandoc 3.14<!-- /fact -->.
- An `init.lua` file in the data folder that holds a NUL byte, for example
  a compiled Lua chunk, now runs, as in <!-- fact:pandoc_version -->Pandoc 3.14<!-- /fact -->.
- `pandoc.json.encode` and `pandoc.json.decode` now work for each element
  within the nesting limit, also for nested tables and definition lists,
  as in <!-- fact:pandoc_version -->Pandoc 3.14<!-- /fact -->.

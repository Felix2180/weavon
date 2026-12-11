### Security

- In a Lua filter outside `--sandbox`, the `debug` library refuses a change
  to a C function, to the metatable or the user values of a userdata, and
  to the locals of a C function. `debug.getregistry` gives a table of the
  filter.
- A hook of `debug.sethook` runs after the instruction limit, the deadline
  and the cancel check of a filter, and does not replace them.

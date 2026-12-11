### Fixed

- `weavon mcp` runs each call of a document tool in a child process with a memory limit. A call above the limit gets a named tool error, and the session continues. `--max-memory MIB` sets the limit.

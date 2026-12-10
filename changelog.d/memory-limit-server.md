### Fixed

- `weavon server` runs each conversion in a child process with a memory limit. A conversion above the limit gets HTTP 413 with a named error, and the server continues with the next request. `--max-memory MIB` sets the limit.

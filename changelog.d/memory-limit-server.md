### Fixed

- `weavon server` runs each conversion in a child process with a memory limit. A conversion above the limit gets HTTP 413 with a named error, and the server continues with the next request. `--max-memory MIB` sets the limit.
- `/healthz` of `weavon server` gives HTTP 503 when no conversion process can start, for example after an upgrade moved the program. The server log names each process that did not start.

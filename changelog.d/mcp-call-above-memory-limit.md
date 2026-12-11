### Fixed

- `weavon mcp` refuses a tool call that is larger than the memory limit of a child before the parent copies the call for the child, so the parent needs less memory for that call.

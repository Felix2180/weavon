### Fixed

- Store and reuse the parsed document of `weavon build` on Windows when the document includes a file with `x_include`. Before, the build parsed the document again on each run.

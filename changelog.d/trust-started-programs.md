### Security

- In a project with a trusted `weavon.yaml`, a program in the project folder
  starts only when `weavon trust` recorded it. This includes the interpreter
  of a filter, the PDF engine of the output format, and the LaTeX engines of
  `pdf-fallback: fragment`. `weavon trust` prints each such program.
- In a project with a trusted `weavon.yaml`, a folder of the `PATH` with a
  relative path never gives a program.
- A remote fetch starts `curl` only from a folder of the `PATH` with an
  absolute path.
- Before each start of a trusted program, Weavon checks who can change the
  program first, and then its hash.

### Fixed

- On macOS, an access control list entry that only the children of a folder
  inherit no longer makes `weavon trust` refuse the folder.

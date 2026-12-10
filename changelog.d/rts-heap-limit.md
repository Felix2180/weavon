### Fixed

- Compat mode accepts the run time system options of Pandoc in `+RTS ... -RTS` and `GHCRTS`. The heap limit `-M<size>` stops the conversion with the heap message of Pandoc and exit code 251. The other options have no effect.

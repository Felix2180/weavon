### <!-- fact:pandoc_version -->Pandoc 3.14<!-- /fact --> compatibility

- Compat mode accepts the run time system options of Pandoc, so Quarto and R Markdown can start Weavon with them. It removes each `+RTS ... -RTS` block, a final `+RTS` block with no `-RTS`, and `--RTS` from the command line, and it reads `GHCRTS`.
- The heap limit `-M<size>` stops the conversion with the heap message of Pandoc and exit code 251.
- An unknown option, a profiling option, a stray word and a value out of range give the error of Pandoc with exit code 1. The other options have no effect.

### <!-- fact:pandoc_version -->Pandoc 3.14<!-- /fact --> compatibility

- Compat mode accepts the run time system options of Pandoc. It removes each
  `+RTS ... -RTS` block, a final `+RTS` block with no `-RTS`, and `--RTS`
  from the command line, and it reads `GHCRTS`. The options have no effect.
  Before, `pandoc +RTS -K512m -RTS in.md` stopped with `Unknown option`, so
  Quarto and R Markdown could not start Weavon.

### Changed

- The conformance harness compares the 21 DOCX, ODT, FODT, PPTX and EPUB units that need a data file of Pandoc. A case names the files in `oracle_data`, and `weavon-harness run` gets them from the declared Pandoc at run time. Without Pandoc, these units count as skipped and the run fails.
- `weavon-harness run --baseline` also fails when a unit has no current oracle result, and `--matrix` needs `--baseline`.

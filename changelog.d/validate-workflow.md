### Added

- Add the `Validate` workflow. It converts each input of `tools/validate/inputs.txt` to PDF or EPUB. veraPDF checks each PDF against PDF/A-2u and PDF/UA-1, and EPUBCheck checks each EPUB.
- The job fails when a conversion fails, when a checker gives no result, or when an output has no record for one of its profiles. A compliance violation does not fail the job. The receipt `bench/verapdf/result.json` records each violation. `verapdf_check.py --fail-on-claimed` also fails on a violation of a standard that the output claims.
- The visual gate fails on a missing glyph, and on a page that changes when a `--pdf-standard` option is added. A change of one 8x8 pixel tile, for example one deleted word, is enough to fail. The receipts are a workflow artifact.

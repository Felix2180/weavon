### Added

- Add the `Validate` workflow. It converts each input of `tools/validate/inputs.txt` to PDF or EPUB. veraPDF checks each PDF against PDF/A-2u and PDF/UA-1, and EPUBCheck checks each EPUB. The visual gate fails on a missing glyph and on a page that a `--pdf-standard` option changes. The receipts are a workflow artifact.

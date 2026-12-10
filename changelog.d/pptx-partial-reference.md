### Fixed

- A PPTX `--reference-doc` with no presentation part is joined with the default deck, as in <!-- fact:pandoc_version -->Pandoc 3.14<!-- /fact -->. Each part of the reference replaces the default part with the same path, and each layout gets the warning that Pandoc gives.
- The warnings for the layouts that a PPTX reference lacks come in the order of <!-- fact:pandoc_version -->Pandoc 3.14<!-- /fact -->.

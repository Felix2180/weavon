### Fixed

- `weavon mcp` converts a long DOCX file that it refused before with "DOCX XML DOM allocation exceeded limit". The XML node limit is now the setting `Limits::max_xml_nodes` (1,000,000), not a value calculated from the table cell limit. PPTX and XLSX files already had this limit, and now DOCX, ODT and EPUB files have the same limit.

### Added

- `weavon mcp --max-input MIB` sets the largest input file (64 MiB by default). The output limit is 2 times this value, and a package can unpack to 4 times this value. The library gives this profile as `Limits::local_server`.

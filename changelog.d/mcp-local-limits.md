### Fixed

- `weavon mcp` converts a long DOCX file that it refused before with "DOCX XML DOM allocation exceeded limit". The XML node limit is now the setting `Limits::max_xml_nodes` (1,000,000), not a value calculated from the table cell limit. PPTX and XLSX files already had this limit, and now DOCX, ODT and EPUB files have the same limit.
- `weavon mcp` reads a password-protected DOCX, PPTX, XLSX, ODT or EPUB file with the reader of its extension when the call has no `from`. Before, it read the file as Markdown and refused it as binary data, and now it says that the file is encrypted.

### Added

- `weavon mcp --max-input MIB` sets the largest input file in mebibytes. The default value is 64. The output limit is 2 times this value, and a package can unpack to 4 times this value. The library gives this profile as `Limits::local_server`.

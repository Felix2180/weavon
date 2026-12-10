### Fixed

- The DOCX reader drops an empty paragraph while it reads, when the paragraph changes no output. A 73 MB `document.xml` of 12 million empty paragraphs now converts with a peak of 76 MiB, not 2,318 MiB.

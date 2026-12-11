### Fixed

- The reStructuredText writer puts the blank lines of Pandoc around the body in a template and between blocks after a plain block or a raw reStructuredText block.
- The reStructuredText writer drops the title div of a generic admonition, as Pandoc does.
- The reStructuredText writer puts a blank line after the marker of a list item or a note when its first block starts with one, as Pandoc does.
- The reStructuredText writer puts an empty comment before a block quote that follows a table, a raw block or a figure.
- The reStructuredText writer starts a figure without an image with a blank line, as it does for a div.
- The reStructuredText writer gives a container header the width of Pandoc in a table cell, and breaks a long class list to the next line as Pandoc does.

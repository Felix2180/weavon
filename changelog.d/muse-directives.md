### Fixed

- The Muse reader reads directives as <!-- fact:pandoc_version -->Pandoc 3.14<!-- /fact --> does. A value continues on the next lines up to a blank line or the next `#` line, a name can be empty or hold `-`, and directives must start on the first line.
- A bad Muse directive, such as `#` alone or `#title` with no value, stops with the parse error of <!-- fact:pandoc_version -->Pandoc 3.14<!-- /fact -->, with the file name and the line in that file.

### <!-- fact:pandoc_version -->Pandoc 3.14<!-- /fact --> compatibility

- Match <!-- fact:pandoc_version -->Pandoc 3.14<!-- /fact --> on Windows in each function of the Lua module
  `pandoc.path`. The module now uses the Windows rules for drive letters,
  `UNC` and `\\?\` paths, both separators and case in `make_relative`, and
  `pandoc.path.separator` is `\` and `pandoc.path.search_path_separator` is `;`.
  Before, the module used the POSIX rules on each platform.

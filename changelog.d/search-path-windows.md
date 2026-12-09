### <!-- fact:pandoc_version -->Pandoc 3.14<!-- /fact --> compatibility

- Match <!-- fact:pandoc_version -->Pandoc 3.14<!-- /fact --> on Windows when Weavon splits `--resource-path`,
  `PANDOC_DATA_DIRS` and `pandoc.path.split_search_path`. A semicolon
  separates the entries, a colon belongs to an entry, an empty entry is
  dropped, and quotes around a whole entry are removed. Before, a colon cut
  `C:\work\proj` in two and a list that used `;` was not searched (`#94`). The
  `PATH` of a filter search now splits on semicolons only, so a `PATH` with
  one drive entry works.

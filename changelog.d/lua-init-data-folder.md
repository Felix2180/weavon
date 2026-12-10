### <!-- fact:pandoc_version -->Pandoc 3.14<!-- /fact --> compatibility

- Each Lua filter, custom reader and custom writer runs `init.lua` of the
  data folder first, as Pandoc does. Weavon takes the file from the first
  folder that has it: `--data-dir` or the user data folder, then each folder
  of `PANDOC_DATA_DIRS`. Quarto uses the file to set `package.path` and
  global functions for its Lua reader. `pandoc lua` and native `--sandbox`
  do not run the file.

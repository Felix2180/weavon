### Fixed

- Add `.csl` to a `--csl` path only when the whole path has no dot, as Pandoc does. A path under a dotted folder, such as `~/.config/dir`, now keeps its name.

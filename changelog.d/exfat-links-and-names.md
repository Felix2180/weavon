### CLI and packaging

- Replace a symbolic link at the output marker `.weavon-output` of
  `weavon build`. Before, the build wrote the marker through the link into
  the file that the link points to.
- Write each output of a `weavon build` folder build as a new file. Before,
  `--force` wrote into a hard-linked output, so the other name of that file
  changed too.
- Match file names that differ only in Unicode normal form in `weavon build`.
  Before, on an exFAT drive, the glob `src/café*.md` found no file, and a book
  link to `café.md` did not go to its chapter.

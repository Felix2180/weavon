### CLI and packaging

- Match file names that differ only in Unicode normal form in `weavon build`.
  Before, on an exFAT drive, the glob `src/café*.md` found no file, and a book
  link to `café.md` did not go to its chapter.

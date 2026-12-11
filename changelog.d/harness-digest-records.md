### Changed

- A stored conformance result of a unit with `oracle_data` keeps only a digest of its output. The digest is the SHA-256 and the length, and for a ZIP archive also the SHA-256 of each entry. So the repository holds no part of the GPL data files of Pandoc. `weavon-harness record` writes this form, and the record check of the harness fails on a stored result in the other form. `weavon-harness show` runs Pandoc again to print the expected output.
- The cases `fodt-empty`, `fodt-title` and `fodt-many` of `templates/defaults` are in the conformance suite again (`I-TPL-05`).
- Without Pandoc, `cargo test` checks that the skipped units are exactly the units whose cases name `oracle_data`. With Pandoc, a unit that passes without its data files fails. The read unit of such a case gets no data file, so it runs without Pandoc.

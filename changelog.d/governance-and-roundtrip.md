### Added

- Add `GOVERNANCE.md` with the roles, the decision rules, and the maintainer rules of the project.
- Add the response times for a private vulnerability report to `SECURITY.md`.
- Add `tools/roundtrip/run.py`, which scores the round trip of DOCX, ODT, EPUB, HTML, LaTeX, and Markdown files through Markdown. A nightly workflow fails when a score is lower or a conversion fails more often than in the stored baseline.
- Each format has 100 inputs. HTML, LaTeX, and Markdown use only repository files. DOCX uses 13 repository files, ODT 10, and EPUB 9, and synthetic documents fill the rest. The baseline gives the scores of the two kinds of input apart.

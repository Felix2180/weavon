# Embedded PDF and DOCX

Weavon generates PDF 1.7 files directly with its pure Rust engine (no TeX installation needed), validates PDF/A-2u and PDF/UA-1 compliance, writes and reads Word DOCX packages, and produces semantic DOCX redlines with tracked changes.

## Sub-features

- `pdf-default` writes a valid `%PDF-1.7` file from Markdown with no external PDF engine.
- `pdf-a2u` applies the `report` preset, emits PDF/A-2u, and passes `--pdf-check=pdfa-2u`.
- `pdf-ua1-stamped` applies a diagonal watermark and sequential Bates numbers and passes `--pdf-check=pdfua-1`.
- `pdf-compat-boundary` keeps <!-- fact:pandoc_version -->Pandoc 3.14<!-- /fact --> compat mode looking for `pdflatex` (exit code 47 when absent) rather than silently switching to the embedded engine.
- `docx-roundtrip` writes a valid DOCX ZIP archive containing `word/document.xml` and converts it back to Markdown without losing headings, table values, or text.
- `docx-redline` compares two DOCX files and writes tracked changes (`<w:ins` and `<w:del`) into `word/document.xml`, alongside CriticMarkup diff output for Markdown.

## How to get to it (user POV)

- Run `weavon notes.md -o notes.pdf` with optional `--pdf-preset`, `--pdf-standard`, `--pdf-watermark`, `--pdf-bates`, and `--pdf-check`.
- Run `weavon notes.md -o notes.docx` and `weavon notes.docx -t markdown`.
- Run `weavon diff old.docx new.docx --author NAME -o redline.docx` or `weavon diff old.md new.md -t criticmarkup`.

## Driving it with verify-weavon

Preconditions:

- `WEAVON_BIN` points to a compiled `weavon` binary.
- `.claude/skills/verify/scripts/verify-weavon doctor` confirms `"embedded": "built-in (pure Rust)"`.

- **Run PDF suite.** Execute `.claude/skills/verify/scripts/verify-weavon drive pdf`. All 4 checks report `PASS`, and `<evidence-dir>/pdf/basic.pdf`, `pdfa-2u-check.txt`, `pdfua-1-check.txt`, and `compat-pdf.txt` are saved.
- **Verify embedded PDF bytes and compliance.** Confirm `basic.pdf` starts with `%PDF-1.7` and ends with `%%EOF`. Confirm `--pdf-check=pdfa-2u` and `--pdf-check=pdfua-1` print `PASS` and exit 0.
- **Verify compat PDF boundary.** Running `PATH=/usr/bin:/bin weavon --compat=pandoc-<!-- fact:pandoc_version_num -->3.14<!-- /fact --> sample.md -o compat.pdf` exits with code 47, names `pdflatex` on stderr, and creates no output file.
- **Run DOCX suite.** Execute `.claude/skills/verify/scripts/verify-weavon drive docx`. All 4 checks report `PASS`, and `<evidence-dir>/docx/roundtrip.md`, `redline-document.xml`, and `diff.criticmarkup.md` are saved.
- **Verify DOCX tracked changes.** Inspect `word/document.xml` inside `redline.docx` for both `<w:ins` and `<w:del` containing the old (`98.50%`) and new (`99.99%`) values.

## Gotchas

- The compat PDF check requires `pdflatex` to be absent from `PATH`. The driver sets `PATH=/usr/bin:/bin` for that command so a host TeX installation in `/opt/homebrew/bin` or `/Library/TeX/texbin` does not mask the check.
- `weavon diff` uses `-t criticmarkup`, not `--format criticmarkup`. Passing `--format` exits non-zero with `unknown option --format`.
- A DOCX file that exits 0 is not enough proof. Always unzip the archive and verify `word/document.xml` content directly.

# Review sheet for the decision records

Use this sheet to check that the records of this folder answer their questions alone. Answer each item from the records only. The project keeps the expected answers outside the repository, so that a reviewer does not see them first. An item that you cannot answer from the records shows a gap in a record.

## Locators

Give the part of the document that each locator selects, or the error and its reason. [0002](0002-locators.md) defines the grammar. Give the record of each answer.

| Item | Locator or question |
| --- | --- |
| L1 | `report.pdf#p12` |
| L2 | `report.pdf#p12/b3` |
| L3 | `report.pdf#page=12`. Which locator does Weavon print for this input? |
| L4 | `deck.pptx#p3` |
| L5 | `notes.docx#p2` |
| L6 | `notes.docx#h1`, in a file whose headings show 1, 1.1, 1.2 and 2, in that order, with the levels 1, 2, 2 and 1 |
| L7 | `contract.pdf#h4`, in a contract whose clause headings show 4, 4.1, 4.2 and 5, in that order, with the levels 1, 2, 2 and 1 |
| L8 | `contract.pdf#h1.1`, in a contract with a clause 1.1 in the body and a clause 1.1 in a schedule |
| L9 | `minutes.pdf#h2.10`, in a file with the clauses 2.1 and 2.10 |
| L10 | `notes.docx#h3`, in a file whose headings show no numbers |
| L11 | `notes#2.pdf#p3` |
| L12 | `book.xlsx#Sheet1/B4:F20` |
| L13 | `book.xlsx#Sheet1!B4:F20` |
| L14 | `book.xlsx#Totals/C2:C2` |
| L15 | `report.pdf#p0` |
| L16 | The sixth page of `report.pdf` prints the page label "iv". Which locator names this page? |
| L17 | Which locator names the first page of the output of a command with `--pages 5-7` on `report.pdf`? |
| L18 | Which pages does `--pages 1,3,5-7` select? |
| L19 | A chunk of `report.pdf` starts on page 4 and ends on page 5. Which page fields does the chunk have, and with which values? |
| L20 | A user types `weavon read report.pdf#p12` in zsh with the option `EXTENDED_GLOB`. What must the user change? |
| L21 | `notes.md#b12` |
| L22 | A chunk of `notes.docx` starts at the 40th top-level block. What is its `address`? |
| L23 | A chunk of `report.pdf` starts at block 7 of page 4 and ends on page 5. What are its `address`, `page` and `page_end`? |
| L24 | `book.xlsx#Q1#2026/A1:B2`. How does a user name the range `A1:B2` on the sheet `Q1#2026`? |
| L25 | `report.pdf#page=12&zoom=50`. Which locator does Weavon print? |
| L26 | `book.xlsx#p1/b2` |
| L27 | `contract.pdf#hA.1`, for an appendix heading that shows "A.1" |
| L28 | `notes.docx#h1.1`, in a file with two headings that show "1.1". What does the error list? |

## Errors

Give the `code`, `loc` and `fix` of each diagnostic, or say which field is absent and why. [0011](0011-errors.md) defines the fields. Give the record of each answer.

| Item | Diagnostic |
| --- | --- |
| E1 | `weavon in.md -t htlm`. The nearest output format is `html`. |
| E2 | `weavon notes.md -o out.html` with no file `notes.md` |
| E3 | `weavon lint notes.md`. Block 12 of `notes.md` is the paragraph `See [the title](#titel).` The only identifier of the document is `title`, from the heading `# Title`. The diagnostic has a `location` for the text `#titel`. |
| E4 | `weavon report.pdf -o report.md`. The PDF reader cannot decode a content stream of page 12 of `report.pdf`, so it skips the stream. |
| E5 | `weavon notes.md -o out.pdf --pdf-engine=pdflatex`, with no program `pdflatex` on the `PATH` |

## Placement questions

Give the answer and the record that gives it.

| Item | Question |
| --- | --- |
| Q1 | Which crate parses the objects of a PDF file? |
| Q2 | Which crate holds `link`, which finds the block of the tree for each block of a `SceneDoc` after a filter? |
| Q3 | A new crate in layer 1 depends on `weavon-ast` and `weavon-pages`. What must the same change hold, so that the check passes? |
| Q4 | A DOCX reader fills the document tree and a `SceneDoc`. Must the reader own an arrow? |
| Q5 | `weavon-ipynb` links to `weavon-markdown`. Can a new 2b crate link to `weavon-ipynb`? |
| Q6 | A test of `weavon-docx` uses `weavon-markdown` as a dev dependency. Does the check count this link, and what happens to its allowlist entry? |
| Q7 | Can `weavon-typeset` download an image that a document names by its URL? |
| Q8 | Which crate makes the document tree from the structure tree of a tagged PDF, and through which plane? |
| Q9 | Can `weavon redact` write its change to a signed PDF as an incremental update? |
| Q10 | A contributor wants to add "chat with your documents". Which crate owns it? |

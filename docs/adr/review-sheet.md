# Review sheet for the decision records

Use this sheet to check that the records of this folder answer their questions alone. Answer each item from the records only, then compare your answers with the section "Answers". An item that you cannot answer from the records shows a gap in a record.

## Locators

Give the part of the document that each locator selects. [0002](0002-locators.md) defines the grammar.

| Item | Locator |
| --- | --- |
| L1 | `report.pdf#p1` |
| L2 | `report.pdf#p12` |
| L3 | `report.pdf#p12/b3` |
| L4 | `report.pdf#p12/b1` |
| L5 | `report.pdf#p3/b10` |
| L6 | `scan.pdf#p2/b7` |
| L7 | `contract.pdf#h4.2` |
| L8 | `contract.pdf#h4` |
| L9 | `contract.pdf#h4.2.1` |
| L10 | `minutes.pdf#h2.10` |
| L11 | `notes.docx#h1` |
| L12 | `book.xlsx#Sheet1/B4:F20` |
| L13 | `book.xlsx#Sheet2/A1:A10` |
| L14 | `book.xlsx#Totals/C2:C2` |
| L15 | `book.xlsx#Sheet1!B4:F20` |
| L16 | `contract.pdf#4.2` |
| L17 | `report.pdf#p0` |
| L18 | `report.pdf#p12/b0` |
| L19 | `report.pdf#p6`, in the output of a command with `--pages 5-7` |
| L20 | The locator of the first page of the output of a command with `--pages 5-7` on `report.pdf` |

## Placement questions

Give the answer and the record that gives it.

| Item | Question |
| --- | --- |
| Q1 | Which crate parses the objects of a PDF file? |
| Q2 | Which crate holds the page setup and the paragraph styles that a DOCX reader finds in the source? |
| Q3 | Which crate makes positioned pages from the document tree and its typed layers? |
| Q4 | Which crate makes a document tree from positioned pages? |
| Q5 | Which crate owns the signatures of PDF objects? |
| Q6 | Can `weavon-pages` depend on `weavon-core`? |
| Q7 | A new format crate reads one format and links to no other format crate. Which layer is it in? |
| Q8 | Can `weavon-tagsoup` depend on `weavon-html`? |
| Q9 | Which crate other than `weavon-layout` can depend on `weavon-layout-core`? |
| Q10 | A contributor wants to add "chat with your documents". Which crate owns it? |

## Answers

| Item | Answer | Record |
| --- | --- | --- |
| L1 | Page 1, the first page of `report.pdf` | 0002 |
| L2 | Page 12 of `report.pdf` | 0002 |
| L3 | Block 3 on page 12 of `report.pdf` | 0002 |
| L4 | The first block on page 12 of `report.pdf` | 0002 |
| L5 | Block 10 on page 3 of `report.pdf` | 0002 |
| L6 | Block 7 on page 2 of `scan.pdf` | 0002 |
| L7 | The heading or clause with the number 4.2 in `contract.pdf`, and the content under it up to the next heading of the same level or a higher level. The text "4.2" in body text does not match. | 0002 |
| L8 | The heading or clause with the number 4 in `contract.pdf`, and the content under it up to the next heading of the same level or a higher level. The content includes the clauses 4.1 and 4.2. | 0002 |
| L9 | The clause with the number 4.2.1 in `contract.pdf`, and the content under it up to the next heading of the same level or a higher level | 0002 |
| L10 | The clause with the number 2.10 in `minutes.pdf`, not the clause 2.1 | 0002 |
| L11 | The heading with the number 1 in `notes.docx`, and the content under it up to the next heading of the same level or a higher level | 0002 |
| L12 | The cells from B4 to F20 on the sheet `Sheet1`. That is the columns B to F of the rows 4 to 20. | 0002 |
| L13 | The cells from A1 to A10 on the sheet `Sheet2` | 0002 |
| L14 | The one cell C2 on the sheet `Totals` | 0002 |
| L15 | Nothing. It is not a locator, because a cell range uses `/` and not `!`. | 0002 |
| L16 | Nothing. It is not a locator, because a heading part starts with `h`. | 0002 |
| L17 | Nothing. It is not a locator, because page numbers count from 1. | 0002 |
| L18 | Nothing. It is not a locator, because block numbers count from 1. | 0002 |
| L19 | Page 6 of the original `report.pdf`, which is the second page of the output | 0002, 0003 |
| L20 | `report.pdf#p5` | 0002, 0003 |
| Q1 | `weavon-cos` | 0006 |
| Q2 | `weavon-scene`, in `SceneDoc` | 0006, 0007 |
| Q3 | `weavon-typeset` | 0005, 0006 |
| Q4 | `weavon-understand` | 0005, 0006 |
| Q5 | `weavon-trust` | 0006 |
| Q6 | No. `weavon-pages` has no dependency on a `weavon-*` crate. | 0006 |
| Q7 | Layer 2a | 0006 |
| Q8 | No. `weavon-tagsoup` is in layer 1 and `weavon-html` is in layer 2a, so the dependency would go up. | 0006 |
| Q9 | Only `weavon-latex-core`, through the allowlist | 0006 |
| Q10 | No crate. Weavon does not build chat with your documents. | 0009 |

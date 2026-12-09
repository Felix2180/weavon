# 0002. Locators

Status. Proposed. Recorded on 2026-12-09. The owner makes it accepted, because users and agents type locators.

## Context

A locator is a short text that names one part of a document. The `read`, `grep`, `extract` and `index` commands of [0001](0001-commands.md) print locators and take them as input. Each chunk that `extract` writes holds one locator. One grammar must serve each of these places, so that a locator that one command prints works as input to a different command.

## Decision

1. A locator is `PATH#PART`. `PATH` is the file. `PART` has one of these forms.

   | Form | Example | What it selects |
   | --- | --- | --- |
   | `pN` | `report.pdf#p12` | Page `N` of the file |
   | `pN/bM` | `report.pdf#p12/b3` | Block `M` on page `N` |
   | `hNUMBER` | `contract.pdf#h4.2` | The section of the heading or clause with the number `NUMBER` |
   | `SHEET/CELL:CELL` | `book.xlsx#Sheet1/B4:F20` | The cell range from the first cell to the second cell on the sheet `SHEET` |

2. `PATH` ends at the last `#` that a valid `PART` follows. A file name can hold `#`. For example, `notes#2.pdf#p3` is page 3 of the file `notes#2.pdf`.

### Pages and blocks

3. Page numbers and block numbers count from 1. `p0` and `b0` are not valid.
4. `N` is the position of the page in the file, not the page label that the page prints.
5. `pN` is valid only on a format with fixed pages. A PDF page is a page. A PPTX slide is a page, so `deck.pptx#p3` is slide 3. On a format with no fixed pages, Weavon refuses `pN` and `pN/bM`. These formats include DOCX, ODT, EPUB, HTML and Markdown. The error message suggests an `hNUMBER` locator, or a conversion to PDF first.
6. Weavon accepts `#page=N` as input, as the PDF media type defines it in RFC 8118. Weavon prints the same page as `pN`. For example, the input `report.pdf#page=12` gives the output `report.pdf#p12`.
7. `--pages` takes page positions in the count of `pN`. It takes a number, a range `N-M`, and a list of these, separated by commas. For example, `--pages 5-7` and `--pages 1,3,5-7`. A locator in the output of a command with `--pages` names the page in the original file. With `--pages 5-7`, the first page of the output is `p5`, not `p1`.

### Headings and clauses

8. `hNUMBER` matches the number that a heading or a clause shows in the document. It does not match the same text in body text. A heading that shows no number has no `hNUMBER` locator.
9. The section of a heading is the heading and the content under it, up to the next heading of the same level or a higher level. For example, `h4` holds the clauses 4.1 and 4.2, and it stops at heading 5.
10. When a number matches two or more headings, Weavon refuses the locator. The error message lists the locator of each candidate. For example, a contract with the clause 1.1 in the body and a clause 1.1 in a schedule gives two candidates.

### Cell ranges

11. A cell range uses `/` between the sheet and the cells. It does not use `!`. A sheet name cannot hold `/`, because spreadsheet programs refuse that character in a sheet name. So `/` needs no escape.

### Shell use

12. `#` needs no quotes in bash and in zsh with its default options. In zsh with the option `EXTENDED_GLOB`, an unquoted `#` is a pattern character. The documents show the locator in quotes for that case, for example `weavon read "report.pdf#p12"`.

### Chunks

13. `--tokens N` is the size limit of a chunk. `--max-tokens`, the current name, stays as a hidden alias of `--tokens`. There is no option `--budget`.
14. A chunk has these fields.

   | Field | Required | Content |
   | --- | --- | --- |
   | `id` | Yes | The identifier of the chunk. It is different for each chunk of one output, and the same for the same input and the same options. |
   | `text` | Yes | The text of the chunk |
   | `address` | Yes | The locator of the chunk |
   | `tokens` | Yes | The token count of `text`, in the count that `--tokens` limits |
   | `source_path` | Yes | The path of the source file |
   | `page` | Only on a format with fixed pages | The first page of the chunk in the original file |
   | `page_end` | Only when the chunk continues on a later page | The last page of the chunk in the original file |
   | `bbox` | No | The box of the chunk on its page, in the form of [0003](0003-stability.md) |
   | `heading_path` | No | The heading texts from the top level down to the section of the chunk |

## Reasons

- One grammar lets the output of one command be the input of the next command.
- A page label can repeat or be absent, so it cannot be an address. PDF tools and RFC 8118 count page positions from 1.
- The pages of a DOCX file depend on the installed fonts. The same `notes.docx#p3` would name different text on two machines.
- A browser and a user copy PDF links in the form `#page=N`. One printed form keeps the output the same for each input form.
- A clause number such as "4.2" also occurs in body text, for example "see 4.2". A text search finds those places too. `h4.2` finds only the heading or the clause.
- A locator that picks one of two matches with no warning reads the wrong clause. A list of the candidates lets the user choose.
- bash and zsh expand `!` in a command line (history expansion), also inside double quotes. `#` breaks only with an option that the user turns on, and quotes stop it.
- A page number that changes with `--pages` would point at a different page in the original file. The original number stays true.
- The required `address` field lets a program go from each chunk back to its place in the source.
- `--tokens` names the unit of the limit. `--budget` does not say which unit it counts. The alias keeps current scripts working.

## Rejected options

- **A different grammar for each command.** A locator from one command would not work in a different command.
- **The printed page label as `N`.** Two pages can have the same label.
- **`pN` on a DOCX file now.** The pages change with the installed fonts.
- **A text search for a clause number.** It also finds the number in body text.
- **The first match of an ambiguous `hNUMBER`.** The user would read the wrong clause with no warning.
- **`!` between sheet and cells, as spreadsheet programs write it.** The shell expands it.
- **A different character than `#` because of `EXTENDED_GLOB`.** The option is off by default, and quotes solve it.
- **Page numbers that start again at 1 after `--pages`.** They do not name the page in the original file.
- **`--budget` as the name of the size limit.** The name does not give the unit.
- **`address` as an optional field.** A chunk with no address cannot go back to its source.
- **A required `page` field on each format.** A Markdown or DOCX chunk has no page.

## Later records

- A later record can add `pN` for a DOCX file that holds the page breaks that Word recorded (`w:lastRenderedPageBreak`).
- A later record decides a short form for one cell and for a whole sheet.

# 0002. Locators

Status. Accepted. Recorded on 2026-12-09.

## Context

A locator is a short text that names one part of a document. The `read`, `grep`, `extract` and `index` commands of [0001](0001-commands.md) print locators and take them as input. Each chunk that `extract` writes holds one locator. One grammar must serve each of these places, so that a locator that one command prints works as input to a different command.

## Decision

1. A locator is `PATH#PART`. `PATH` is the file. `PART` has one of these forms.

   | Form | Example | What it selects |
   | --- | --- | --- |
   | `pN` | `report.pdf#p12` | Page `N` of the file |
   | `pN/bM` | `report.pdf#p12/b3` | Block `M` on page `N` |
   | `hNUMBER` | `contract.pdf#h4.2` | The heading or clause that has the number `NUMBER`, and the content under it up to the next heading of the same level or a higher level |
   | `SHEET/CELL:CELL` | `book.xlsx#Sheet1/B4:F20` | The cell range from the first cell to the second cell on the sheet `SHEET` |

2. Page numbers and block numbers count from 1. `N` is the position of the page in the file, not the page label that the page prints.
3. `hNUMBER` matches the number of a heading or a clause. It does not match the same text in body text.
4. A cell range uses `/` between the sheet and the cells. It does not use `!`.
5. `--pages` uses the page numbers of this grammar. A locator in the output of a command with `--pages` names the page in the original file. For example, with `--pages 5-7`, the first page of the output is `p5`, not `p1`.
6. `--tokens N` is the size limit of a chunk. There is no option `--budget`.
7. A chunk has these fields.

   | Field | Required | Content |
   | --- | --- | --- |
   | `id` | Yes | The identifier of the chunk |
   | `text` | Yes | The text of the chunk |
   | `address` | Yes | The locator of the chunk |
   | `tokens` | Yes | The token count of `text` |
   | `source_path` | Yes | The path of the source file |
   | `page` | Yes | The page of the chunk in the original file |
   | `bbox` | No | The box of the chunk on its page, with the coordinate origin of [0003](0003-stability.md) |
   | `heading_path` | No | The heading texts from the top level down to the section of the chunk |

## Reasons

- One grammar lets the output of one command be the input of the next command.
- A clause number such as "4.2" also occurs in body text, for example "see 4.2". A text search finds those places too. `h4.2` finds only the heading or the clause.
- bash and zsh expand `!` in a command line (history expansion). `Sheet1!B4:F20` would need quotes each time. `/` needs no quotes.
- A page number that changes with `--pages` would point at a different page in the original file. The original number stays true.
- The required `address` field lets a program go from each chunk back to its place in the source.
- `--tokens` names the unit of the limit. `--budget` does not say which unit it counts.

## Rejected options

- **A different grammar for each command.** A locator from one command would not work in a different command.
- **A text search for a clause number.** It also finds the number in body text.
- **`!` between sheet and cells, as spreadsheet programs write it.** The shell expands it.
- **Page numbers that start again at 1 after `--pages`.** They do not name the page in the original file.
- **`--budget` as the name of the size limit.** The name does not give the unit.
- **`address` as an optional field.** A chunk with no address cannot go back to its source.

# Make Anki cards, a chapter report, a table of authorities, and preview cards

This page has four small tools for writers. Each tool reads a document that `weavon` can read.

## Anki cards

The Lua filter `tools/recipes/anki.lua` writes an Anki deck as a tab-separated file. Each level-2 heading is the front of a note, and the blocks under the heading are the back.

```markdown
---
deck: Geography
---

## Capital of France?

Paris

## The capital of {{c1::Italy}} is Rome.

It is also the largest city of Italy.
```

```sh
weavon cards.md -L tools/recipes/anki.lua -t plain -o cards.txt
```

The file starts with the Anki import headers and has one line for each note: the note id, the note type, the deck, the front, and the back, as HTML. A note with `{{c1::...}}` is a `Cloze` note, and other notes are `Basic` notes. The deck is the `deck` metadata field, else the title. The note id is the SHA-1 of the deck and the front. When you change the back and import the file again, Anki updates the same note and keeps its review history.

Import the file in Anki with **File > Import**.

## Chapter report

The Lua filter `tools/recipes/chapter_report.lua` counts the words of each level-1 chapter and gives the reading time in minutes, rounded up. The default speed is 238 words per minute. Change it with `-M words-per-minute=N`.

```sh
weavon book.docx -L tools/recipes/chapter_report.lua -t plain
```

```text
| Chapter | Words | Minutes |
| --- | ---: | ---: |
| One | 300 | 2 |
| Two | 10 | 1 |
| Total | 310 | 2 |
```

## Table of authorities

`tools/recipes/authorities.py` lists the cases, the United States Code sections, and the Code of Federal Regulations sections of a legal brief. It finds a case only when the case name is in italics, as in `*Monroe v. Pape*, 365 U.S. 167 (1961)`. For each authority, it lists the headings of the brief where the citation is.

```sh
weavon brief.docx -t gfm --wrap=none -o brief.md
python3 tools/recipes/authorities.py brief.md -o authorities.md
```

```markdown
# Table of authorities

## Cases

- *Monroe v. Pape*, 365 U.S. 167 (1961): Statement of the case, The claim

## Statutes

- 42 U.S.C. § 1983: Statement of the case, The claim

## Regulations

- 29 C.F.R. § 1630.2(g): Standard of review
```

A pin cite, such as `477 U.S. 242, 248`, goes to the first page of the case in the table. The script does not read short forms, such as `Id.` or `Monroe, 365 U.S. at 170`.

## Preview cards

The template `tools/recipes/card.html` makes a card of 600 by 315 pixels from the `title`, `description`, `author`, and `date` metadata fields of a document. The card has no body text.

```sh
weavon post.md -s --template tools/recipes/card.html -o post-card.html
```

Make one card for each post:

```sh
for post in posts/*.md; do weavon "$post" -s --template tools/recipes/card.html -o "cards/$(basename "$post" .md).html"; done
```

## Test

`tools/recipes/tests/test_writing_tools.py` checks each note of a test deck and that a changed back keeps the note ids. It checks the full chapter table, the full table of authorities from Markdown and from a Word file, and the title, the description, and the byline of a card.

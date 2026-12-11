# Convert the clipboard to Markdown and dates to a calendar

## Clipboard text to Markdown

`tools/recipes/clip.py` reads the clipboard and converts its text to Markdown with `weavon`.

```sh
python3 tools/recipes/clip.py -o note.md
```

The script reads the clipboard with the command of the system:

| System | Command |
| --- | --- |
| macOS | `pbpaste` |
| Linux with Wayland | `wl-paste --no-newline` |
| Windows | `powershell -NoProfile -Command "Get-Clipboard -Raw"` |

Put a different command after `--`, for example on Linux with X11:

```sh
python3 tools/recipes/clip.py -o note.md -- xclip -selection clipboard -o
```

Text that starts with an HTML tag is read as HTML. Other text is read as Markdown. The default output is GitHub Flavored Markdown. Use `-t FORMAT` for a different format. With no `-o`, the script writes to standard output.

For the clipboard text `<p>Hello <b>bold</b> and <a href="https://example.org/a">a link</a>.</p>`, the output is:

```markdown
Hello **bold** and [a link](https://example.org/a).
```

## Dates to an iCalendar file

`tools/recipes/dates_ics.py` writes each explicit date of a text to an iCalendar (`.ics`) file. Convert the document to plain text first:

```sh
weavon plan.docx -t plain --wrap=none -o plan.txt
python3 tools/recipes/dates_ics.py plan.txt -o plan.ics
```

The script finds dates in these forms:

- `2027-03-14` and `2027-03-14 09:30`
- `14 March 2027`
- `March 14, 2027`

Each date is one event. The summary of the event is the line of the date. A date with a time is an event of 60 minutes. Change the length with `--minutes N`. A date with no time is an all-day event. The script skips a date that does not exist, such as `2027-02-30`.

The event id is the SHA-1 of the date and the summary. When you import a new file, a calendar program updates the events of an earlier import. Set `SOURCE_DATE_EPOCH` to fix the `DTSTAMP` time of each event for a reproducible file.

For the line `Draft due 14 March 2027; review on March 21, 2027.`, the file has two all-day events, on 14 March and on 21 March, with this summary:

```text
SUMMARY:Draft due 14 March 2027\; review on March 21\, 2027.
```

## Test

`tools/recipes/tests/test_clip_and_dates.py` runs `clip.py` with a stub clipboard command for HTML and for Markdown, and checks the command of each system. It checks the start and the end of each event, the summary, the line length of 75 octets, the CRLF line ends, the stable event ids, and the dates of a Word file.

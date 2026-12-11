# Make output for a device or a service

Each profile is a `weavon` defaults file in `tools/recipes/profiles/`. Give the profile with `-d` and the output file with `-o`:

```sh
weavon -d tools/recipes/profiles/remarkable.yaml notes.md -o notes.pdf
```

| Profile | Output | What the profile sets |
| --- | --- | --- |
| `tools/recipes/profiles/remarkable.yaml` | PDF | A page of 157 mm by 210 mm, the size of the reMarkable 2 screen |
| `tools/recipes/profiles/phone.yaml` | PDF | A page of 90 mm by 160 mm, which a phone shows at full width |
| `tools/recipes/profiles/kindle.yaml` | EPUB 3 | One chapter for each level-1 heading and a table of contents. Send to Kindle accepts EPUB. |
| `tools/recipes/profiles/word.yaml` | DOCX | Only built-in Word styles. Raw HTML and raw TeX stay visible as text. |
| `tools/recipes/profiles/gdocs.yaml` | ODT | An OpenDocument file, which Google Drive opens as a Google Doc. Raw HTML and raw TeX stay visible as text. |
| `tools/recipes/profiles/slack.yaml` | Text | Slack mrkdwn for a message, a webhook, or the Slack API |
| `tools/recipes/profiles/arxiv.yaml` | LaTeX | One standalone `.tex` file for the arXiv TeX build |

The PDF profiles set the page with CSS Paged Media in `pdf-css`. To change the page, copy the profile and change the `@page` rule. [Native features](../NATIVE_FEATURES.md) lists the CSS that the PDF engine supports.

## Slack output

The Slack profile runs the Lua filter `tools/recipes/profiles/slack.lua`. The filter writes `*bold*`, `_italic_`, `~strike~`, `` `code` ``, code blocks between two ```` ``` ```` lines, `>` quotes, and `<URL|text>` links. A mark inside a mark keeps both marks. A heading becomes a bold line, because Slack has no headings. The filter writes `&`, `<`, and `>` as `&amp;`, `&lt;`, and `&gt;`.

```sh
weavon -d tools/recipes/profiles/slack.yaml release.md
```

For this input:

```markdown
# First chapter

Some **bold** text and a [link](https://example.org/notes).
```

The output is:

```text
*First chapter*

Some *bold* text and a <https://example.org/notes|link>.
```

## Test

`tools/recipes/tests/test_device_profiles.py` converts `tools/recipes/tests/fixtures/profile.md` with each profile. It reads the page size of each PDF, the package type and the chapters of the EPUB, the heading styles of the DOCX, the package type of the ODT, the full Slack text, and the `\documentclass` and `\end{document}` lines of the LaTeX file.

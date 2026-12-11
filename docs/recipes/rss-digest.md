# Make one digest from saved RSS and Atom files

`tools/recipes/rss_digest.py` reads saved RSS 2.0 and Atom files and writes one Markdown digest. `weavon` then converts the digest to EPUB or PDF. The script reads only local files and uses no network.

## Make the digest

```sh
python3 tools/recipes/rss_digest.py feeds/*.xml --title "Morning news" -o digest.md
weavon digest.md -o digest.epub
```

Use `-o digest.pdf` in the second command for a PDF.

The script does these steps:

1. It groups the items by the UTC date of publication, with the newest day first. Items with no date go to the `Undated` group at the end.
2. It removes an item when an earlier item has the same id or the same link, also across feeds.
3. It keeps the link of each item and puts the feed title after it.

For two feeds, the digest looks like this:

```markdown
---
title: "Morning news"
---

# 2026-12-02

- [Harbour bridge opens](<https://news.example.org/bridge>) (Example News)
- [Rain all week](<https://weather.example.org/rain>) (Weather Notes)

# 2026-12-01

- [Library adds Sunday hours](<https://news.example.org/library>) (Example News)
```

The script refuses a file that has a `DOCTYPE` or an `ENTITY` declaration and exits with code 2. A normal feed has neither.

## Test

`tools/recipes/tests/test_rss_digest.py` makes a digest from the RSS file `tools/recipes/tests/fixtures/feed.rss` and the Atom file `tools/recipes/tests/fixtures/feed.atom`, which share one item, and compares the full Markdown text. It then converts the digest to EPUB and finds each link once.

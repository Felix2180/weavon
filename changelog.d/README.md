# Changelog fragments

Each pull request with a change that a user can see adds one fragment file to this folder. Do not edit the `[Unreleased]` section of `CHANGELOG.md` in a pull request. Two pull requests that edit that section conflict in Git, so the gate check `changelog-fragments` fails on the edit.

## Write a fragment

1. Give the file a short name that names the change, for example `org-checkbox-space.md`.
2. Start the file with a `###` heading that names the section, for example `### Fixed`.
3. Under the heading, write one list item for each change.

```markdown
### Fixed

- Keep the space after an Org checkbox that has no item text (#49).
```

Use a heading that `python3 tools/changelog/join.py --check` already prints, or use `Added`, `Changed`, `Fixed`, or `Removed`. One file can have more than one section.

Write the text as [`AGENTS.md`](../AGENTS.md#text-style) tells. `join.py` stops when a fragment has an em dash, an en dash, an exclamation mark, a curly quote, a colon in the middle of a sentence, or a marketing word such as `hardened`. It does not check code spans, URLs, and HTML comments. A colon at the end of a paragraph can introduce a list. The release notes of a tag follow the same rules.

## Read and release the fragments

- `python3 tools/changelog/join.py --check` prints the `[Unreleased]` text that the next release gets. The `[Unreleased]` lines of `CHANGELOG.md` come first, then the fragments in the order of their file names. The entries of one heading stay together under that heading.
- `python3 tools/changelog/join.py --release VERSION` writes that text as the section of `VERSION` in `CHANGELOG.md` and deletes the fragments. Run the command in the release commit, before you make the tag. The release gate fails when a fragment or an `[Unreleased]` line remains.

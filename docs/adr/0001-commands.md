# 0001. Commands

Status. Accepted. Recorded on 2026-12-09.

## Context

The current help screen lists each command word on its own line. Some words name parts of one job. For example, `chunk` is a part of extraction, and `lint` and `audit` both check a document. A new user must read many lines to find the command for a job.

## Decision

1. The first help screen has one line for each of these 17 commands, in this order.

   | Command | It also holds | Old names that stay as aliases |
   | --- | --- | --- |
   | convert, written `weavon IN -o OUT` with no command word | | |
   | `inspect` | | |
   | `grep` | | |
   | `read` | | |
   | `extract` | Chunking | `chunk` |
   | `index` | | |
   | `edit` | Signing, as `edit --sign` | |
   | `fill` | | |
   | `redact` | | |
   | `pdf` | | |
   | `check` | Lint and audit | `lint`, `audit` |
   | `diff` | | |
   | `build` | Many inputs to one output | `pack`, `mux` |
   | `serve` | | `server` |
   | `mcp` | | |
   | `lsp` | | |
   | `setup` | Init and shell completions | `init`, `completions` |

2. An old name works as an alias of its new command. The help screen does not show the old name.
3. `weavon help licenses` is a help topic. It is not a command.
4. `-F` stays the Pandoc option `--filter`. No command gives `-F` a different meaning.
5. Each example in the help and in the documents writes a copy with `-o`.
6. `--in-place` (`-i`) writes the result back to the input file. `--expect-sha256 HEX` guards that write. Weavon writes the file only when the SHA-256 of the input is `HEX`.
7. In the convert form, `-i` stays the Pandoc option `--incremental`. `-i` means `--in-place` only after a command word.

## Reasons

- One line for each job makes the first screen short. A user finds the command for a job in one read.
- An alias keeps each script that uses an old name working.
- Weavon is a drop-in replacement for Pandoc. A Pandoc command line must keep its meaning, so `-F` and the convert form of `-i` keep the Pandoc meaning.
- A copy keeps the original file when a result is wrong. The SHA-256 guard stops an in-place write when a different program changed the file after the user read it.
- Most command words are verbs (`read`, `check`, `build`). `serve` follows that form.

## Rejected options

- **Show the old names on the help screen.** Two words for one job make the user ask which word to use.
- **Remove the old names.** Scripts that use them would fail.
- **Give `-F` a Weavon meaning, for example a format.** A Pandoc command line with `-F` would run a different operation.
- **Examples that write the input file.** A user who copies an example could lose the original file.
- **A `licenses` command.** It only prints text, so it is a help topic.
- **`server` as the main name.** It is a noun among verbs. It stays as an alias.

## Not decided

The current commands `watch`, `fmt`, `doctor`, `preview`, `git-setup` and `merge` are not in the list of 17. This record does not say which command holds each of them.

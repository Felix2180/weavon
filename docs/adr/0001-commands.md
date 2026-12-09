# 0001. Commands

Status. Proposed. Recorded on 2026-12-09. The owner makes it accepted, because each name in it is a word that users type.

## Context

The current help screen lists each command word on its own line. Some words name parts of one job. For example, `chunk` is a part of extraction, and `lint` and `audit` both check a document. A new user must read many lines to find the command for a job.

## Decision

1. The first help screen has one line for each of these 17 commands, in this order.

   | Command | It also holds | Old names that stay as aliases |
   | --- | --- | --- |
   | convert, written `weavon IN -o OUT` with no command word, or `weavon convert IN -o OUT` | Repeated conversion after each change, as `--watch` | `watch` |
   | `inspect` | | |
   | `grep` | | |
   | `read` | | |
   | `extract` | Chunking | `chunk` |
   | `index` | | |
   | `edit` | Signing, as `edit --sign`. Markdown formatting, as `edit --fmt` | `fmt` |
   | `fill` | Data in a template: a document template or a PDF form | `merge` |
   | `redact` | | |
   | `pdf` | | |
   | `check` | Lint and audit | `lint`, `audit` |
   | `diff` | | |
   | `build` | Many inputs to one output, and `--watch` | `pack`, `mux` |
   | `serve` | The HTTP conversion server with no file. The live preview of a file, as `serve FILE` | `server`, `preview` |
   | `mcp` | | |
   | `lsp` | | |
   | `setup` | Init, shell completions, Git setup as `setup git`, and the environment check as `setup --check` | `init`, `completions`, `git-setup`, `doctor` |

2. The help screen shows a command only when its code exists. The list of 17 is the target. A command that does not exist yet is not on the screen.
3. An old name works as an alias of its new command. The help screen does not show the old name. An alias gives the same exit code and the same file state as the old command. It also gives the same bytes on standard output and on standard error. For example:
   - `weavon fmt f.md` prints the formatted text and does not change `f.md`. The exit code is 0.
   - `weavon fmt --check f.md` prints `would reformat` and the path when the file would change. The exit code is then 1.
   - `weavon fmt -w f.md` is `weavon edit --fmt --in-place f.md`.
4. `fill` puts data into one template. One data row gives one output. Many rows need `--output-dir`.
5. `weavon help licenses` is a help topic. It is not a command.
6. `-F` stays the Pandoc option `--filter`. No command gives `-F` a different meaning.
7. Each example in the help and in the documents writes a copy with `-o`.
8. `--in-place` writes the result back to the input file. It writes a temporary file and renames it over the input. It refuses standard input. `--expect-sha256 HEX` guards the write. Weavon writes the file only when the SHA-256 of the input is `HEX`.
9. `-i` has three meanings, one for each kind of command.

   | Where | `-i` means |
   | --- | --- |
   | A command that writes a document: `edit`, `redact`, `fill`, and the `pdf` operations that change a file | `--in-place` |
   | `grep` and `read` | `--ignore-case` |
   | A conversion, with or without the word `convert` | The Pandoc option `--incremental` |

## Reasons

- One line for each job makes the first screen short. A user finds the command for a job in one read.
- A command on the screen that does not work makes the user distrust the screen.
- An alias with the same bytes and exit code keeps each script and each Git hook that uses an old name working. For example, a pre-commit hook runs `weavon fmt --check`.
- Formatting writes a document, so it belongs to `edit`, the command that writes. `check` writes no file, and its standard output is a report.
- `merge` fills one template with each row of a data file. That is the job of `fill`. `build` takes many inputs.
- `--watch` is a flag of the command that it repeats, as in many build tools.
- `serve FILE` serves one document, and `serve` with no file serves the conversion API.
- `doctor` and `git-setup` check and change the environment, which is the job of `setup`.
- Weavon is a drop-in replacement for Pandoc. A Pandoc command line must keep its meaning, so `-F` and the `-i` of a conversion keep the Pandoc meaning.
- `-i` is `--ignore-case` in each well-known search tool, and `grep` and `read` write no file.
- A copy keeps the original file when a result is wrong. A rename over the input never leaves a half-written file. The SHA-256 guard stops an in-place write when a different program changed the file after the user read it.

## Rejected options

- **Show the old names on the help screen.** Two words for one job make the user ask which word to use.
- **Remove the old names.** Scripts that use them would fail.
- **Show a command before its code exists.** The user would get an error from a command that the screen offers.
- **`fmt` as `check --fix`.** `check` writes no file today, and its standard output is a report in human, JSON or SARIF form. A formatted document on the same output would mix two things.
- **`merge` as a part of `build`.** `merge` has one template and many outputs. `build` has many inputs.
- **Give `-F` a Weavon meaning, for example a format.** A Pandoc command line with `-F` would run a different operation.
- **`-i` as `--in-place` after each command word.** `weavon grep -i` would not ignore case, and `weavon convert -i` would not be the Pandoc option.
- **Examples that write the input file.** A user who copies an example could lose the original file.
- **A `licenses` command.** It only prints text, so it is a help topic.
- **`server` as the main name.** It is a noun among verbs. It stays as an alias.

## Later records

A later record decides how `--in-place` handles a symbolic link, the file mode of the input, and a crash between the write and the rename.

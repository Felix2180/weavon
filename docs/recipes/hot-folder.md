# Convert each file that lands in a folder

`tools/recipes/hot_folder.py` watches an inbox folder and converts each new file with `weavon` into an outbox folder. It converts each file once. After a kill and a restart, it converts the open job again and starts no finished job again. It needs no broker and no database.

## Start the hot folder

```sh
python3 tools/recipes/hot_folder.py inbox/ outbox/ --to pdf
```

The script converts `inbox/report.md` to `outbox/report.pdf` and prints one line for each job:

```text
done report.md -> report.pdf
```

Put more `weavon` options for each job after `--`:

```sh
python3 tools/recipes/hot_folder.py inbox/ outbox/ --to docx -- --toc --reference-doc=house.docx
```

Add `--once` to convert the files that are in the inbox and then exit. Stop the script with Ctrl+C. The exit code is 1 when a job failed in the run. The exit code is 2 when the `--weavon` program does not exist, or when a different process holds the lock of the outbox.

| Option | Default | Effect |
| --- | --- | --- |
| `--to FORMAT` | required | The `weavon` output format |
| `--ext EXT` | the `--to` value | The extension of the output file |
| `--weavon PATH` | `$WEAVON_BIN`, then `weavon` | The program that converts |
| `--state DIR` | `OUTBOX/.hot-folder` | The folder of the journal, the lock, and the staging files |
| `--settle SECONDS` | `2` | The time that the size and the modification time of a file must stay the same |
| `--poll SECONDS` | `0.5` | The time between two scans of the inbox |
| `--timeout SECONDS` | `600` | The time limit of one conversion |

## Copy files into the inbox

The script takes a file only when its size and its modification time stay the same for `--settle` seconds. It also reads the file again when the file changes during the read. A slow copy is safe for these two reasons.

To make each file appear in one step, copy it to a hidden name in the inbox and then rename it. The script does not take a name that starts with `.` or ends with `.part`, `.tmp`, `.crdownload`, or `~`.

```sh
cp report.md inbox/.report.md && mv inbox/.report.md inbox/report.md
```

## How a restart works

Each job has a key. The key is the SHA-256 of three values: the bytes of the input, the recipe version with the `--to`, `--ext`, and extra options, and the output file name. The journal `OUTBOX/.hot-folder/journal.jsonl` has one JSON line for each job event: `start`, `done`, `failed`, or `retry`. Each line has the key, the input SHA-256, the recipe, and the output name.

A job runs in this order:

1. The script copies the input bytes to the staging folder and writes the `start` line.
2. `weavon` converts the staged copy to a staging file.
3. The script renames the staging file to the output name in one step and writes the `done` line.

A job that has a `start` line and no later line is open. After a kill, the restart converts each open job again. The conversion writes the same output, so a second run of a job is safe.

When `weavon` exits with an error, the script writes a `failed` line with the error and does not try that key again. Change the file or remove the line to try again. Other errors write a `retry` line, and the script tries the job again at the next start or when the file changes. Examples are an input that the script cannot read, an output path that is a folder, and a conversion that is longer than `--timeout`. A job error does not stop the script. It continues with the next file.

The same input with the same settings is the same key, so a second copy of a file is not a new job. A changed file or a changed `--to` value is a new key and a new job. Two inputs with the same name and different extensions, for example `a.md` and `a.txt`, write the same output file.

The script writes each journal line with `fsync`. When a kill cuts the last line, the next start removes the cut part. The lock is an operating system lock on `OUTBOX/.hot-folder/lock`, so the system removes it when the process stops.

## Test

`tools/recipes/tests/test_hot_folder.py` writes 100 files slowly into the inbox, kills the script with `SIGKILL` (`TerminateProcess` on Windows) after output 50, and starts it again. The test passes when the outbox has 100 complete outputs and the journal has one `done` line for each of the 100 keys. The test runs with a stub converter, and with the real `weavon` program when `WEAVON_BIN` is set.

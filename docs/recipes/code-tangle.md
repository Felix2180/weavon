# Write the code blocks of a document to files

The Lua filter `tools/recipes/tangle.lua` writes each fenced code block that has a `file` attribute to that file. The blocks of one file join in document order, with one empty line between two blocks. A check run writes nothing and fails when a file differs from the document, so CI can find drift.

## Mark the blocks

````markdown
```{.python file="src/tool.py"}
import sys
```

```{.python file="src/tool.py"}
print(sys.argv)
```
````

A path must be relative and must stay in the current folder. The filter stops with an error for a path such as `../tool.py` or `/tmp/tool.py`.

## Write the files

Run the command in the folder where the files go:

```sh
weavon README.md -L tools/recipes/tangle.lua -t plain
```

The output has one line for each file. The filter writes only a file that changed.

```text
wrote src/tool.py
```

`src/tool.py` then has this text:

```python
import sys

print(sys.argv)
```

## Find drift

Add `-M tangle-check`:

```sh
weavon README.md -L tools/recipes/tangle.lua -M tangle-check -t plain
```

When each file is the same as the document, the output is `same src/tool.py` and the exit code is 0. When a file differs or is missing, `weavon` exits with code 83 and prints the file names:

```text
tangle: these files differ from the document: src/tool.py
```

Add this command as a step of a CI job to fail the job on drift. The filter reads and writes files, so do not use `--sandbox` with it.

## Test

`tools/recipes/tests/test_code_tangle.py` writes the files of a test document, checks their text, runs the check on equal files and on changed files, and gives three paths that leave the folder.

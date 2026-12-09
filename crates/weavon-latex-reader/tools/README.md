# LaTeX reader tools

`extra_audit.py` compares Weavon with the oracle on the open rows of
`docs/ISSUES.md` and on common LaTeX packages. It uses `latex_diff.py`.

Run one suite with `issues`, `packages`, or `both`.

```sh
python3 crates/weavon-latex-reader/tools/extra_audit.py both
```

The exit code is 1 when a case differs.

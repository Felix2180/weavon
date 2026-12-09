# Command-line case tools

`gen_cases.py` writes the generated case files of the `cli` suite in
`conformance/cases/cli/`. The header of each file names the tool.

Write the case files from the repository root.

```sh
python3 crates/weavon-cli/tools/gen_cases.py WORKTREE_ROOT
```

Then set `WEAVON_ORACLE_PANDOC` and record the oracle results.

```sh
cargo run -q -p weavon-harness -- record --filter cli/
```

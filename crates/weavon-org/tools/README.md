# Org reader tools

`org_probe.py` compares the Org reader with the oracle on drawers, counter
cookies and the last line of an included file. It also writes the two
conformance case files for these inputs.

Run the probe after a change to `crates/weavon-org/src/reader/`. Build
`target/debug/weavon` and set `WEAVON_ORACLE_PANDOC` first.

```sh
python3 crates/weavon-org/tools/org_probe.py --set all
```

The exit code is 1 when a case differs or is inconclusive. Add
`--self-check` to show that the comparison finds a changed output.

When you add a case to the probe, write the case files again, then record
the oracle results:

```sh
python3 crates/weavon-org/tools/org_probe.py --toml --set drawers > conformance/cases/reader-baseline/org-drawers.toml
python3 crates/weavon-org/tools/org_probe.py --toml --set lists > conformance/cases/reader-baseline/org-include-tails.toml
cargo run -q -p weavon-harness -- record --filter reader-baseline/org-drawers/ --filter reader-baseline/org-include-tails/
```

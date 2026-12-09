# Org reader tools

`org_probe.py` compares the Org reader with the oracle on drawers, counter
cookies and the last line of an included file. It also writes the two
conformance case files for these inputs.

Run the probe after a change to `crates/weavon-org/src/reader/`. Build
`weavon` and set `WEAVON_ORACLE_PANDOC` first. The probe finds the program
in the Cargo build folder, also when `CARGO_TARGET_DIR` moves it. Give
another program with `--weavon PATH`.

```sh
python3 crates/weavon-org/tools/org_probe.py --set all
```

When you add a case to the probe, write the case files again, then record
the oracle results:

```sh
python3 crates/weavon-org/tools/org_probe.py --toml --set drawers > conformance/cases/reader-baseline/org-drawers.toml
python3 crates/weavon-org/tools/org_probe.py --toml --set lists > conformance/cases/reader-baseline/org-include-tails.toml
cargo run -q -p weavon-harness -- record --filter reader-baseline/org-drawers/ --filter reader-baseline/org-include-tails/
```

`scaling.py` measures how the work of the reader grows with the input size.
It counts instructions, so machine load does not change its result. A
linear reader gives an exponent of about 1.0. The test
`deep_lists_cost_about_as_much_per_byte_as_flat_lists` in
`crates/weavon-org/tests/scaling.rs` checks the same growth by time.

```sh
cargo build -p weavon-org --example read_org
python3 crates/weavon-org/tools/scaling.py generate DIR
python3 crates/weavon-org/tools/scaling.py run DIR BIN [HEAD_BIN]
```

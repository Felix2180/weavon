# Citeproc tools

`csl-corpus.sh` parses the Citation Style Language (CSL) styles and locales
of the citeproc test suite with Weavon and with the oracle. It writes only
counts and case names to `tests/csl-corpus-status.txt`.

Set `WEAVON_ORACLE_PANDOC`, then run the script from the repository root.

```sh
crates/weavon-citeproc/tools/csl-corpus.sh
```

`wave10_author_date.py` records synthetic probes of the default author-date
behaviour of the oracle. It writes the probe log and the specification to
`docs/csl/`.

Set `WEAVON_ORACLE_PANDOC` and `GHCRTS="-M3g"`, then run the script from the
repository root.

```sh
python3 -B crates/weavon-citeproc/tools/wave10_author_date.py
```

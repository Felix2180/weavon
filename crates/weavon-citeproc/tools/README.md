# Citeproc tools

`csl-corpus.sh` parses the Citation Style Language (CSL) styles and locales
of the citeproc test suite with Weavon and with the oracle. It writes only
counts and case names to `tests/csl-corpus-status.txt`.

Set `WEAVON_ORACLE_PANDOC`, then run the script from the repository root.

```sh
crates/weavon-citeproc/tools/csl-corpus.sh
```

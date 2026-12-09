# Math parity tools

`make_golden.py` and `make_audit_golden.py` write golden files from the
oracle. They stop when the version or the SHA-256 of the oracle differs
from `spec/inventory/oracle.json`.

`starmath_rows.py` adds StarMath annotations to
`crates/weavon-math/tests/starmath.tsv`. `FORMULAS` is a file with one TeX
formula on each line.

```sh
python3 tools/math-parity/starmath_rows.py FORMULAS [PANDOC]
python3 tools/math-parity/starmath_rows.py --all [PANDOC]
```

`--all` runs the oracle again for each row of the file.

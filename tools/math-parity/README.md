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

`writer_diff.py` compares Weavon with the oracle on TeX math formulas in
each writer that shows math. It reads `text_mode.txt` by default.
`text_mode.py` writes `text_mode.txt`, the formula set of the text mode of
TeX math.

```sh
python3 tools/math-parity/text_mode.py
python3 tools/math-parity/writer_diff.py [--weavon PROGRAM] [--jobs N] [FORMULAS]
```

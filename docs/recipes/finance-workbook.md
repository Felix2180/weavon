# Write an account list to XLSX and reconcile two tables

Two scripts work with account data. `tools/recipes/finance_workbook.py` writes a CSV or YAML account list to an XLSX workbook and keeps the type of each column. `tools/recipes/reconcile.py` joins a bank statement and a ledger on exact keys and lists each difference.

## Write the workbook

```sh
python3 tools/recipes/finance_workbook.py accounts.csv -o accounts.xlsx
```

For this input:

```text
account,name,balance
00123,Cash,12.50
00456,=SUM(A1:A9),-3.10
```

The workbook has these cells:

| Value | Cell type | Why |
| --- | --- | --- |
| `00123` | Text | A value with a leading zero is text, so the zeros stay. |
| `12.50`, `-3.10` | Number with the format `0.00` | Each value of the column is a decimal. The format keeps two places. |
| `=SUM(A1:A9)` | Text with the quote prefix | A text cell is never a formula. The quote prefix also keeps the cell as text after an edit in Excel. |

A column is a number column only when each value has the form `123` or `123.45`, has no leading zero, and has at most 15 digits. Excel keeps 15 digits of a number, so a longer account number stays text. A text cell that starts with `=`, `+`, `-`, `@`, a tab, or a carriage return gets the quote prefix. Add `--text COLUMN` to keep a number column as text, and `--sheet NAME` to name the sheet.

A CSV row with more cells than the header is an input error. A row with fewer cells has empty cells at the end. A control character that XML does not allow, such as a vertical tab, becomes the Excel escape `_x000B_`, and Excel shows the original character. Weavon and Pandoc show the escape as text when they read the workbook back.

The YAML input is a list of flat mappings. A quoted value is always text.

```yaml
- account: "00123"
  name: Cash
  balance: 12.50
```

The script reads only this form of YAML: `- key: value` starts a record, and `key: value` adds a field. Use CSV for other data.

Read the workbook back with `weavon accounts.xlsx -t gfm` to see each value.

## Reconcile a statement with a ledger

```sh
python3 tools/recipes/reconcile.py statement.csv ledger.csv --key ref --compare amount -o report.md
weavon report.md -o report.pdf
```

Give `--key` once for each key column and `--compare` once for each column to compare. A key must be unique in each table. Two values are the same when they are the same decimal number, so `12.5` and `12.50` match. Other values must be the same text.

The report lists the counts, then the rows that are only in the statement, the rows that are only in the ledger, and the values that differ:

```markdown
# Reconciliation

- Matched: 2
- Only in the statement: 1
- Only in the ledger: 1
- Different values: 1

## Only in the statement

| ref |
| --- |
| A3 |

## Only in the ledger

| ref |
| --- |
| B9 |

## Different values

| ref | Column | Statement | Ledger |
| --- | --- | --- | --- |
| A1 | amount | 10.00 | 10.01 |
```

The exit code is 0 when all rows match, 1 when a row is missing or different, and 2 for an input error, such as a key that is in two rows or a row with a different number of cells than the header.

## Test

`tools/recipes/tests/test_finance_workbook.py` reads the cell type, the value, and the number format of each cell from the XLSX package. It also checks the full reconciliation report and its exit codes, reads the workbook back with `weavon`, and converts the report to HTML.

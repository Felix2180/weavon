### <!-- fact:pandoc_version -->Pandoc 3.14<!-- /fact --> compatibility

- Match <!-- fact:pandoc_version -->Pandoc 3.14<!-- /fact --> in the LaTeX reader for a table float or a longtable that
  takes its id from a label. The empty span of that label and the space after it
  leave the table (#111).
- Match <!-- fact:pandoc_version -->Pandoc 3.14<!-- /fact --> in the LaTeX reader for the label of a theorem. The theorem
  takes its id from the first label in the paragraphs of its body, also when
  text comes before the label, and drops each empty span of that label (#112).

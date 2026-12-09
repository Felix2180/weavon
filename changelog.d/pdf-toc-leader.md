### Embedded PDF

- Fill the gap before a table of contents page number with CSS `leader('.')`
  or `leader(" ")` in a link `::after` rule, for example
  `a::after { content: leader('.') target-counter(attr(href), page); }`. The
  page number then ends at the right edge of the entry line, and the PDF text
  keeps the label, the dots and the page number in reading order.

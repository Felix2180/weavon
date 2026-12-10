### Embedded PDF

- Start the text of a named page at the top margin of the `@page` rule of
  its own name. Before, the page used the top margin and the height of the
  name of the page before it, or of `@page` on the first page. With
  `@page cover { size: A5 }`, the cover text sat above the A5 page, and the
  page after the cover took the top margin of the cover.

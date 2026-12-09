### Embedded PDF

- Add the native `counter(group-pages)` content counter. It prints the page
  count of the current named page group, so a body footer can read
  `counter(page) " / " counter(group-pages)`. A page without a name reports
  the document page count. No CSS specification defines this counter, so it
  is a Weavon extension.

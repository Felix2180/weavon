### Fixed

- Draw a `<symbol>` that an SVG `<use>` element references, in embedded PDF
  output and in SVG images that Weavon rasterizes to PNG. The `width` and
  `height` of the `<use>` element set the size of the symbol, or the symbol
  fills the current viewport when they are missing, and the `viewBox` of the
  symbol maps into that size. Before, the symbol was left out, so the icons
  of an SVG sprite did not appear.

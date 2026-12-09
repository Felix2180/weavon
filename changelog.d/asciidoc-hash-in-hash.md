### AsciiDoc

- In native mode, the AsciiDoc writer nests a highlight, span, strikeout,
  underline or small caps inside another of these formats so that
  Asciidoctor renders both. They all use `#`, and the marks ran together, as
  in `x[line-through]###a###y`, so Asciidoctor printed a `#`. The inner
  format now takes the other form of the mark, with an empty passthrough
  `pass:[]` where a neighbour would stop it. Compat mode is unchanged.

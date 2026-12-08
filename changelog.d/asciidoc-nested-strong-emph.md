### AsciiDoc

- In native mode, the AsciiDoc writer drops strong inside strong and emphasis
  inside emphasis, so `x***y***z` becomes `x**y**z`. AsciiDoc shows two levels
  the same as one, and Asciidoctor printed a stray `*` or `_` for the repeated
  marks. Compat mode is unchanged.

### Embedded PDF

- Apply CSS `vertical-align` to inline images. `baseline`, `middle`, `top`,
  `bottom`, `text-top`, `text-bottom`, a length such as `2pt`, `-0.2em` or
  `2ex`, and a percentage of the line height move the image relative to the
  text baseline. The line grows to hold a tall image instead of clipping it, so
  a MathJax SVG formula inserted as a Markdown image sits on the text baseline.
  Block images ignore the property, and existing image and formula fixtures
  keep the same page count.

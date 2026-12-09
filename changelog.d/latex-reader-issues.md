### <!-- fact:pandoc_version -->Pandoc 3.14<!-- /fact --> compatibility

- Match <!-- fact:pandoc_version -->Pandoc 3.14<!-- /fact --> in the LaTeX reader for `\subtitle`, `\address` and the
  KOMA-Script title-page commands (`\dedication`, `\publishers`, `\subject`,
  `\titlehead`, `\extratitle`, `\uppertitleback`, `\lowertitleback`). Each
  argument goes to the metadata field of the same name (#98, #100).
- Match <!-- fact:pandoc_version -->Pandoc 3.14<!-- /fact --> in the LaTeX reader for `\sep`. It gives the text `,`
  in the same way as `\slash` gives `/` (#100).
- Match <!-- fact:pandoc_version -->Pandoc 3.14<!-- /fact --> in the LaTeX reader for a `\label` directly after
  `\caption` outside a float, for example in `wrapfigure`. The reader drops the
  label and adds no empty label paragraph (#101).
- Match <!-- fact:pandoc_version -->Pandoc 3.14<!-- /fact --> in the LaTeX reader for `\centerline{...}`. The
  argument becomes a paragraph. Before, the reader dropped the text or the image
  with no warning (#95).
- Match <!-- fact:pandoc_version -->Pandoc 3.14<!-- /fact --> in the LaTeX reader for natbib `\citetext{...}`. It
  becomes one citation that holds the citations of each citation command in the
  group, so `--citeproc` renders them. Before, the reader dropped the command and
  its citations (#99).

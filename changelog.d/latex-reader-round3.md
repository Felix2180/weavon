### <!-- fact:pandoc_version -->Pandoc 3.14<!-- /fact --> compatibility

- Match <!-- fact:pandoc_version -->Pandoc 3.14<!-- /fact --> in the LaTeX reader for a table float or a longtable that
  takes its id from a label. The empty span of that label and the space after it
  leave the table (#111).
- Match <!-- fact:pandoc_version -->Pandoc 3.14<!-- /fact --> in the LaTeX reader for the label of a theorem. The theorem
  takes its id from the first label in the paragraphs of its body, also when
  text comes before the label, and drops each empty span of that label (#112).
- Match <!-- fact:pandoc_version -->Pandoc 3.14<!-- /fact --> in the LaTeX reader for an environment from
  `\newenvironment` at the start of a block whose body starts on a new line. The
  body is plain text with no span, and the line ends at its edges go. A body
  with a declaration such as `\em` also gives no span (#113).
- Match <!-- fact:pandoc_version -->Pandoc 3.14<!-- /fact --> in the LaTeX reader for Beamer overlay specifications such
  as `<2>` or `<+->` after a command name. The reader skips them, so
  `\uncover<2>{u}`, `\only<1>{o}` and `\visible<2->{v}` leave no text, and
  `\textbf<2>{u}` is bold text.
- Match <!-- fact:pandoc_version -->Pandoc 3.14<!-- /fact --> in the LaTeX reader for `\begin{otherlanguage}` without an
  option or a group directly after it. It is an unknown environment. Before, the
  reader took the first letter of the body as the language and lost it.
- Match <!-- fact:pandoc_version -->Pandoc 3.14<!-- /fact --> in the LaTeX reader for metadata arguments. `\title`,
  `\date`, `\subtitle`, `\address` and the KOMA-Script title-page commands keep
  the spaces and line ends at the ends of the argument. The commands other than
  `\title` and `\author` stop with the Pandoc error for a missing argument and
  for a blank line in the argument.
- Match <!-- fact:pandoc_version -->Pandoc 3.14<!-- /fact --> in the LaTeX reader for `\label*{x}` and `\label *{x}`. In a
  float, the label stays as an empty span and also names the float, and with
  raw_tex it stays as `\label{x}`. Before, the reader dropped the label or
  stopped with an error.

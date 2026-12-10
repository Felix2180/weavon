### Fixed

- The plain, Markdown, reStructuredText, Org, AsciiDoc, Djot, Typst, Textile, txt2tags, Haddock, Vimdoc, Muse, ConTeXt and BBCode writers lay out the body one top-level block at a time, so a long document needs much less memory.
- The native writer prints the document one top-level block at a time. It needs much less memory and is faster.
- A standalone document with a long body needs much less memory. The template lays out the body in parts, and the Markdown and plain writers add each top-level block when it is ready.
- The program frees the layout memory of a long document while it writes, so man and ms output also needs less memory.

### Fixed

- The plain, Markdown, reStructuredText, Org, AsciiDoc, Djot, Typst, Textile, txt2tags, Haddock, Vimdoc, Muse, ConTeXt and BBCode writers lay out the body in parts while they write it, so a long document needs much less memory.
- The native writer prints the document one top-level block at a time. It needs much less memory and is faster.
- A standalone document with a long body needs much less memory. The template lays out the body in parts, and the Markdown, plain and reStructuredText writers add each top-level block when it is ready.
- Standalone HTML and LaTeX output is faster and needs much less memory. The template and the body are laid out in one pass.
- The program frees the layout memory of a long document while it writes, so man and ms output also needs less memory.
- The man, ms, reStructuredText, Org, Djot, Typst, Textile, Muse, Haddock and Vimdoc writers are faster. They copy a word only when its text changes.

### Changed

- `weavon_layout::set_skip_drop_on_exit` is deprecated. Use `weavon_layout::keep_dropped_documents`, which frees the layout memory of a long output.
- `Context::render_template_owned` renders a template with a large body in parts. `Context::render_template` keeps its signature.

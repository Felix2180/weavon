### CLI and packaging

- Print the current Pandoc compatibility version (`3.14`) in
  `weavon setup --as-pandoc`.
- Package self-contained third-party `NOTICE.md` files in all split and ported
  crates.
- Keep the Lua heap and the host memory of a Lua script together inside one
  memory limit (256 MiB in native `--sandbox` mode). Before, a script that
  filled host memory first could then fill the Lua heap to the full limit
  again.

### AsciiDoc

- In native mode, the AsciiDoc writer selects the constrained mark (`_a_`)
  only where Asciidoctor reads it, and the unconstrained mark (`__a__`) in
  other places. Formats next to a combining mark, `{plus}`, `;`, `:`, a macro
  such as `image:` or a format of another kind now show as formats in
  Asciidoctor. `tools/asciidoc-grid/grid.py` checks this in CI.

### <!-- fact:pandoc_version -->Pandoc 3.14<!-- /fact --> compatibility

- Match <!-- fact:pandoc_version -->Pandoc 3.14<!-- /fact --> in the Org reader for two blank lines in a list item. They end
  the item only when it holds only its marker line. An item with more content
  stays open (#91).
- Match <!-- fact:pandoc_version -->Pandoc 3.14<!-- /fact --> in the Org reader for definition text before a block, a comment
  or a silent block in a definition list item. The text stays a paragraph
  (#92).
- Match <!-- fact:pandoc_version -->Pandoc 3.14<!-- /fact --> in the AsciiDoc writer for short table rows, omitting
  trailing empty `|` cells instead of padding them to the column count.
- Match <!-- fact:pandoc_version -->Pandoc 3.14<!-- /fact --> in the AsciiDoc writer for table cell wrapping under
  `--wrap=auto` and `--columns`, separating body rows with a blank line when
  any row exceeds the column width.
- Match <!-- fact:pandoc_version -->Pandoc 3.14<!-- /fact --> in the AsciiDoc writer for list items starting with a
  table or other non-paragraph block, emitting `{blank}` and `+` list
  continuations.
- Match <!-- fact:pandoc_version -->Pandoc 3.14<!-- /fact --> in the AsciiDoc writer for non-image `Figure` blocks,
  rendering their inner blocks without adding the figure caption or anchor.
- Match <!-- fact:pandoc_version -->Pandoc 3.14<!-- /fact --> in the AsciiDoc writer for table cell `RowSpan` values,
  preserving spans exceeding the row count and emitting split continuation
  cells across multi-row headers and footers.
- Match <!-- fact:pandoc_version -->Pandoc 3.14<!-- /fact --> in TeX math scripts and symbols. Unbraced superscripts
  and subscripts now consume one token (`x^23` sets `2` as the exponent), and
  `upgreek` letters, `\fint`, and amsmath spacing aliases such as `\thinspace`,
  `\medspace`, `\thickspace`, `\negthinspace`, `\negmedspace`, and
  `\negthickspace` now convert in MathML, OMML, and HTML (`#29`, `#36`).
- Match <!-- fact:pandoc_version -->Pandoc 3.14<!-- /fact --> in the HTML and LaTeX writers. The HTML writer now adds the
  `U+FE0E` text presentation selector after `↔` (`#35`), and the LaTeX writer
  separates a literal hyphen from a following dash so `\---` writes `-\/--`
  (`#31`).
- Match <!-- fact:pandoc_version -->Pandoc 3.14<!-- /fact --> in the Markdown reader. Raw TeX commands validate Beamer
  overlay syntax before consuming `<...>` (`#30`), unindented code fences after
  a nested list item stay in the outer item when not preceded by a blank line
  (`#32`), smart quotes track the innermost open quote type and accept quotes
  after `|| ` (`#33`, `#34`), and a lone trailing backslash line after a list
  item emits `LineBreak` without an extra `SoftBreak` (`#41`).
- Match <!-- fact:pandoc_version -->Pandoc 3.14<!-- /fact --> syntax highlighting in `bash`, `sh`, `haskell`, and `lua`.
  Shell bracket expressions handle hyphens and option names keep punctuation
  such as colons (`#37`, `#38`), Haskell matches known function names ahead of
  type signatures (`#39`), and Lua highlights bare library methods after `:`
  (`#40`).
- Match <!-- fact:pandoc_version -->Pandoc 3.14<!-- /fact --> for all 351 ranked commands and environments of the
  LaTeX reader in 15 fixed probe contexts, each with one fixed argument list
  (usually `{word}`). Argument validation, `\cites` key parsing, metadata commands,
  float and subfloat captions and labels, `booktabs` and `longtable` rules,
  `siunitx` v3 units and uncertainties, `listings` and `minted` attributes,
  macro expansion depth and error locations, `\def` parameter delimiters,
  verbatim conditionals, iterative smart quotes, `\input` and `\include`
  boundaries, local `.sty` loading, and `--verbose` diagnostics align with
  <!-- fact:pandoc_version -->Pandoc 3.14<!-- /fact -->.
- Match <!-- fact:pandoc_version -->Pandoc 3.14<!-- /fact --> in Lua filter error handling, tracebacks, metadata cycles,
  and system calls (`#60`). `pandoc` module errors raise `PandocError` userdata,
  C closures preserve caller frames across tail calls and nested `walk` calls,
  `pandoc.system.command` and `with_temporary_directory` OS failures exit with
  code 1 outside `pcall`, POSIX symlink and NUL-byte errors match <!-- fact:pandoc_version -->Pandoc 3.14<!-- /fact -->,
  environment-less `xdg` and temporary directory helpers resolve user defaults,
  pre-1970 file timestamps preserve negative Unix seconds, cyclic metadata
  tables report stack overflow errors, and deep changed-object chains surface
  inner errors.
- Share copy-on-write AST subtrees across Lua filter walks, account shared Rust
  AST memory against `RuntimeLimits::max_memory`, and interrupt long Lua and
  LPeg C loops (`string.*`, `table.*`, `lpeg`, and `re`) on deadlines,
  cancellation tokens, and instruction limits (`#60`).
- Keep AsciiDoc table cells that end in a hard break on their row (`#42`).
- Write CRLF line endings for `--eol=native` on Windows (`#43`).
- Keep `U+2018` and `U+201D` curly quotes in Djot writer text (`#44`).
- Complete <!-- fact:pandoc_version -->Pandoc 3.14<!-- /fact --> Lua scripting parity (`#66`): classic custom writers
  (`-t script.lua` and `pandoc.write_classic` including `CaptionedImage`),
  `pandoc lua` CLI options (`-e`, `-i`, `-l`, `-v`, `-W`, `-E`, stdin, and
  interactive terminal REPL), `pandoc.read` with non-empty `read_env`, source
  list joining, format-table extension validation, and `Sources` userdata in
  custom readers, legacy text encodings (`CP1250`–`CP1258`, `ISO-8859-2`..`16`,
  `KOI8-R`/`U`, `MacRoman`, `Shift_JIS`, `EUC-JP`, `GBK`, `Big5`, `EUC-KR` with
  `//IGNORE` and `//TRANSLIT`), `ReaderOptions`/`WriterOptions` abbreviations,
  skylighting style tables, and `tostring`, trailing newlines in fragment
  writers (`asciidoc`, `asciidoctor`, `asciidoc_legacy`, `context`, `haddock`,
  `muse`, `t2t`, `textile`, `vimdoc`, and `org`), and `pandoc.utils.make_sections`
  without a fixed 1,000-level distance cap.
- Reuse per-worker-thread Lua states across documents in parallel `weavon build`
  and `weavon watch` runs, with compiled filter chunks and full reset of
  globals, metatables, `package.loaded`, registry entries, open files,
  `PANDOC_STATE`, option tables, and resource counters between documents (`#66`).
- Match <!-- fact:pandoc_version -->Pandoc 3.14<!-- /fact --> in the Org reader for lists in footnotes,
  definition items, blocks in list items, indented LaTeX environments, captioned
  images, blocks on a footnote label line, and included files without a final
  newline.

### Embedded PDF

- Support CSS Paged Media named pages and page groups. `@page <name>`,
  `@page <name>:first`, and `@page :nth(An+B of <name>)` select page rules
  through the inherited `page` property, and `counter-reset: page N` restarts
  the page counter at the first page of a group. The `page` property applies
  to divs, paragraphs, and headings. `counter(page, style)` and
  `target-counter(attr(href), page, style)` format counters as `decimal`,
  `upper-roman`, `lower-roman`, `upper-alpha`, or `lower-alpha`, and
  `counter(pages)` still counts the whole document. A document without named
  pages prints the same page numbers and footers as before.
- Find installed system CJK fonts in native mode when the font pack for the
  document's language is absent. The search covers the standard font folders
  of Windows, macOS and Linux, chooses the face of the document's language
  from a CJK collection such as Noto Sans CJK, and keeps an installed font
  pack first. `--sandbox` and `WEAVON_NO_SYSTEM_FONTS=1` disable the search.
- Match Simplified and Traditional Chinese separately, and choose the Regular
  weight in a collection that also holds lighter or heavier faces. Font names
  are normalized to NFC, so decomposed macOS names match.
- Embed fonts with CFF outlines as subsets: OpenType CFF, CID-keyed CFF (such
  as Noto Sans CJK and Hiragino), CFF2 variable fonts at their default
  instance, and faces of `.otc` collections. A short Chinese, Japanese or
  Korean document with Noto Sans CJK or Hiragino gives a PDF of 16 to 22 KB
  instead of 5 to 18 MB. A CID-keyed font with a charset that gives two
  glyphs one CID now also loads.
- A CFF font that the subsetter refuses no longer goes into the PDF. The
  warning `W_PDF_FONT_DAMAGED` names the font and the cause, and the text
  uses the next font. Only a valid font that is too large for the CFF format
  embeds whole, with `W_PDF_FONT_NOT_SUBSET`.
- Typeset Chinese, Japanese, and Korean paragraphs and table cells with
  Knuth-Plass line breaking using stretchable and shrinkable inter-character
  spacing (`kanjiskip`) without horizontal glyph distortion.
- Add automatic quarter-em spacing between CJK ideographs or kana and Latin
  letters or digits (`text-autospace`, enabled by default and skipping Korean
  Hangul particles, superscript footnote markers, punctuation, explicit source
  spaces, and line edges).
- Compress adjacent fullwidth punctuation pairs and trim opening and closing
  punctuation at line starts and line ends (`text-spacing-trim`), using the
  freed width as first-priority justification space, and preserve balanced
  centering for Traditional Chinese punctuation glyphs.
- Enforce CLReq, JLReq, and KLReq kinsoku line-start, line-end, and
  indivisible-sequence rules (`——`, `……`, `！？`), with CSS and `-V` controls
  for `text-autospace`, `text-spacing-trim`, `line-break` (`loose`, `normal`,
  `strict`), `word-break` (`normal`, `keep-all`), `text-indent` (including
  `ic`), `text-emphasis` (`dot`, `circle`, `double-circle`, `triangle`,
  `sesame`, `filled`/`open`, `over`/`under`), and HTML `<ruby>`/`<rb>`/`<rt>`/`<rp>`
  annotations.
- Distribute `col_span` widths across spanned columns in tables, adapt cell
  padding and readable table font size for wide portrait tables, and split
  wider merged-column tables across span-safe horizontal bands without
  overflow or dropped cells.

### Deprecated

- `weavon build --clean` is deprecated because it deletes planned outputs in
  book mode and cleans markup in batch mode. It keeps its v0.3.0 behaviour and
  prints a deprecation warning naming `--clean-output` and `--clean-markup`.

### CLI and onboarding

- Add a tested C99 quick start in `crates/weavon-c/README.md` and bundle it in
  `weavon-c` release archives.
- Add top-level `weavon::convert` and `weavon::convert_bytes` convenience
  functions and a tested quick start in `crates/weavon/README.md`.
- Standardize documentation, `weavon doctor`, and CLI help on `--compat=pandoc`
  and use one consistent Docker command (`notes.md -o notes.pdf` without the
  redundant `--pdf-engine=embedded`) across `README.md`, `docs/INTEGRATIONS.md`,
  and `site/install.html`.
- Use `-s` in the README and `weavon --help` HTML quick-start examples so they
  write a complete HTML page with `<meta charset="utf-8">`, and document in
  `weavon setup --as-pandoc`, `README.md`, and the install page that `pandoc`
  keeps Pandoc's `pdflatex` default while `weavon` uses the built-in PDF engine.
- Add automatic shell `PATH` registration to `install.sh` (with
  `--no-modify-path` and `WEAVON_NO_MODIFY_PATH=1` opt-outs) and shorten the
  Windows PowerShell drop-in command to
  `irm https://weavon.org/install.ps1 | iex; weavon setup --as-pandoc`.
- Standardize `--pdf-standard` and `--pdf-check` help text, diagnostics, and
  documentation on `pdfa-2u`, `pdfa-2b`, and `pdfua-1` while continuing to
  accept the short `a-2u`, `a-2b`, and `ua-1` spellings.
- Print concrete next commands in `weavon setup` and `weavon setup --as-pandoc`
  when a Homebrew `pandoc` or an earlier writable `PATH` directory is detected
  (including `brew unlink pandoc && weavon setup --as-pandoc`).
- Report `filters` (the key written in `weavon.yaml`) instead of `lua-filters`
  when an untrusted project file lists `.lua` entries under `filters:`.
- Point unknown option errors in native mode to `weavon --help-all` and
  `weavon help convert` instead of `weavon --help`, and note in `weavon --help`
  that `--compat=pandoc` disables native options and subcommands.
- Point unknown input and output format errors in native mode to
  `weavon --list-input-formats` and `weavon --list-output-formats` alongside
  any near-match suggestion.
- Print the Weavon version for `weavon version` in native mode when no file
  named `version` exists in the working directory.
- Skip rendered sibling outputs (such as `.html` and `.docx` next to `.md`)
  when `weavon build .` walks a folder into a separate output directory, print
  a stderr notice naming each skipped file, and report real CLI options instead
  of `output-file` on batch output collisions.
- Protect existing untracked files from being overwritten or deleted by
  `weavon build` (and `--clean-output`) unless `--force` is passed. Generated
  outputs are recorded by SHA-256 in `.weavon-generated`; output folders made
  by v0.3.0 (marked with `.weavon-output` and holding no source files) are
  adopted once with a notice and recorded in `.weavon-generated` on the first
  build.
- `weavon build` removes the output of a source file that you deleted, and
  `--clean-output` also removes each recorded output that the build does not
  make. A file that changed after Weavon wrote it stays, and each refusal says
  whether Weavon did not write the file or the file changed. The next build
  records the outputs of an interrupted build, and no build writes through a
  symbolic link. `weavon build -o FILE` now stops with a hint to use
  `--output-dir`.

### Fixed

- Native `--sandbox` mode no longer gives a Lua filter the host working
  directory in `PANDOC_WRITER_OPTIONS.variables.curdir`. Compatibility mode
  still gives the working directory, as <!-- fact:pandoc_version -->Pandoc 3.14<!-- /fact --> does.

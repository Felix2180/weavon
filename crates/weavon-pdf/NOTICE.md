# Third-party notices for `weavon-pdf`

## Hyphenation patterns (`src/embedded/hyphen_data/patterns.bin`)

`weavon-pdf` embeds compact, zlib-compressed Liang/Knuth hyphenation patterns
and exceptions for 11 languages derived from `hyphenation/tex-hyphen`
(`https://github.com/hyphenation/tex-hyphen`, commit
`5684c0f51c0b81133db2efbe60a408b4155a3ff5`).

Only strictly permissive pattern files compatible with `MIT OR Apache-2.0` are
included. Where an upstream pattern file is dual-licensed, Weavon elects the
MIT licence option:

- `en-us` (`hyph-en-us`): Copyright (C) 1990, 2004, 2005 Gerard D.C. Kuiken (incorporating Knuth/Liang patterns). All-permissive notice ("Copying and distribution of this file, with or without modification, are permitted in any medium without royalty provided the copyright notice and this notice are preserved.").
- `en-gb` (`hyph-en-gb`): Copyright (C) 1992, 1996, 2005, 2016 Dominik Wujastyk, Graham Toal. MIT.
- `de` (`hyph-de-1996`): Copyright (c) 2013-2024 Stephan Hennig, Werner Lemberg, Günter Milde, Sander van Geloven, Georg Pfeiffer, Gisbert W. Selke, Tobias Wendorf, Keno Wehr. MIT.
- `fr` (`hyph-fr`): Copyright (C) 1994-2002 Daniel Flipo, Bernard Gaulle, 2016 Arthur Reutenauer. MIT.
- `es` (`hyph-es`): Copyright (C) 1993, 1997 Javier Bezos, 2001-2019 Javier Bezos, CervanTeX. MIT/X11.
- `it` (`hyph-it`): Copyright (C) 2008-2011 Claudio Beccari. MIT (elected from LPPL 1.3+ OR MIT).
- `pt` (`hyph-pt`): Copyright (C) 1987, 1994, 1996, 2015 Pedro J. de Rezende, 1996, 2015 J. Joao Dias Almeida, 2024 Leonardo Araujo and Aline Benevides. BSD-3-Clause.
- `nl` (`hyph-nl`): Copyright (C) 1996 Piet Tutelaers. MIT.
- `pl` (`hyph-pl`): Copyright (C) 1987-1995 Hanna Kołodziejska, Bogusław Jackowski, Marek Ryćko. MIT (elected from MIT OR TeX PD).
- `da` (`hyph-da`): Copyright (C) 1994 Frank Jensen. MIT (elected from LPPL 1.3+ OR MIT).
- `la` (`hyph-la`): Copyright (C) 1999-2016 Claudio Beccari. MIT (elected from MIT OR LPPL).

The full verbatim copyright notices and licence texts appear in
`third_party/licences/tex-hyphen.txt` at the repository root.

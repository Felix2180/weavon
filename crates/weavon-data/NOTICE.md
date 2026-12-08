# Notice

This crate contains data files from other projects. Each item below gives the
material, its source and its licence. The full licence texts follow.

| Material | Source | Licence |
| --- | --- | --- |
| The default templates and partials in `data/templates` | Pandoc 3.13, `data/templates` (dual-licensed GPL or BSD-3-Clause; Weavon uses the BSD-3-Clause option) | BSD-3-Clause |
| The dzslides template in `data/dzslides` | Pandoc 3.13, `data/dzslides/template.html`, from https://github.com/paulrouget/dzslides | WTFPL |
| The font subsets `data/fonts/arimo-regular.ttf` and `data/fonts/arimo-bold.ttf` | Croscore Arimo, version 1.23, Google Fonts `google/fonts@5e49edbd1875f214e0decae1e24b200066780fa8`, `apache/arimo` | Apache-2.0 |
| The font subset `data/fonts/cousine-regular.ttf` | Croscore Cousine, version 1.21, Google Fonts `google/fonts@cd5d13b13143e7bced4f6b358a6f910b585d33bb`, `apache/cousine` | Apache-2.0 |
| The sRGB profile `data/srgb_v2.icc` | Weavon, `tools/icc_gen.py` | MIT |

## Document labels and language aliases

Weavon prepared `data/terms.tsv` and `data/babel_aliases.tsv` under
`MIT OR Apache-2.0`. The labels use independent linguistic knowledge and
standard LaTeX caption conventions. The aliases use documented language
names. The Pandoc checks used only the command fixture and the installed
Pandoc executable. The tag list matches the `translations/*.yaml` file names
in `crates/weavon-cli/src/data_files.rs`. The `nko` table repeats the English
labels until a speaker of N'Ko writes them.

- [Babel locale naming](https://latex3.github.io/babel/guides/locale-naming.html)
- [Babel German language guide](https://latex3.github.io/babel/guides/locale-german.html)
- [Babel user guide and language list](https://tug.ctan.org/macros/latex2e/required/babel/base/babel.pdf)
- [Polyglossia manual, language names and tags](https://github.com/reutenauer/polyglossia/blob/master/doc/polyglossia.tex#L2721-L2845)

## Croscore fonts

The files in `data/fonts` are subsets of the Croscore fonts Arimo Regular,
Arimo Bold and Cousine Regular. Google made these fonts. The copyright
string of each font is "Digitized data copyright (c) 2010-2012 Google
Corporation." The fonts use the Apache License, Version 2.0. The full
licence text is in `third_party/licences/croscore-apache2.txt` at the root
of the repository and at https://www.apache.org/licenses/LICENSE-2.0.

| Source file | SHA-256 of the source file |
| --- | --- |
| `apache/arimo/Arimo-Regular.ttf` | `eafef8c99e94d10f17506c125e24d98a84256e0e665e6c659498eca96b19e148` |
| `apache/arimo/Arimo-Bold.ttf` | `89a9a8f88a1da4cc2a96238a19239ef85e12205ea06122e226dd36932cbd482e` |
| `apache/cousine/Cousine-Regular.ttf` | `69e1ea59eb770014204e5174f805750f9a793db4a2531e6516b30b7460d470b3` |

Weavon changed the fonts. The `croscore_subset` example of the
`weavon-font` crate kept WGL4, Vietnamese, Romanian, Latin Extended Additional,
Greek and Greek Extended, Hebrew, and common math symbols across the core
faces, plus Latin Extended-B, Combining Diacritical Marks, and extended
Cyrillic in Arimo Regular (the fallback face). It removed the hinting
instructions and the tables `fpgm`, `prep`, `cvt `, `gasp`, `hdmx`, `VDMX`,
`LTSH`, `kern`, `GDEF`, `GPOS` and `GSUB`. It numbered the glyphs again and
wrote new `cmap`, `hmtx`, `loca`, `glyf` and `post` tables. The `name` table is
not changed.

Optional font packs (`fonts::FONT_PACKS`) are not part of this crate. The
program downloads them from the pinned URLs and checks their SHA-256 digests.

## sRGB profile

Weavon wrote `tools/icc_gen.py`, which generates `data/srgb_v2.icc`, under
the MIT licence. The profile uses only the public primaries, white point and
transfer function of IEC 61966-2-1, and the Bradford chromatic adaptation.

```text
Copyright (c) 2026 Weavon contributors

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

## Pandoc templates

```text
Copyright (c) 2014--2024, John MacFarlane

These files come from the data/templates directory of Pandoc 3.13. COPYRIGHT of Pandoc
says that they are dual-licensed as GPL (v2 or higher) or, at the option of the
recipient, the BSD 3-clause license. Weavon uses the BSD 3-clause option.

All rights reserved.

Redistribution and use in source and binary forms, with or without
modification, are permitted provided that the following conditions are met:

    * Redistributions of source code must retain the above copyright
      notice, this list of conditions and the following disclaimer.

    * Redistributions in binary form must reproduce the above
      copyright notice, this list of conditions and the following
      disclaimer in the documentation and/or other materials provided
      with the distribution.

    * Neither the name of John MacFarlane nor the names of other
      contributors may be used to endorse or promote products derived
      from this software without specific prior written permission.

THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS
"AS IS" AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT
LIMITED TO, THE IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR
A PARTICULAR PURPOSE ARE DISCLAIMED. IN NO EVENT SHALL THE COPYRIGHT
OWNER OR CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL,
SPECIAL, EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT
LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE,
DATA, OR PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY
THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT
(INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE
OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.
```

## dzslides

```text
The dzslides template of Pandoc contains JavaScript and CSS from Paul Rouget's
dzslides template (https://github.com/paulrouget/dzslides).

COPYRIGHT of Pandoc 3.13 says: "Released under the Do What the Fuck You Want
To Public License." It does not name a version. The text below is the WTFPL
version 2 text (http://www.wtfpl.net/).

            DO WHAT THE FUCK YOU WANT TO PUBLIC LICENSE
                    Version 2, December 2004

 Copyright (C) 2004 Sam Hocevar <sam@hocevar.net>

 Everyone is permitted to copy and distribute verbatim or modified
 copies of this license document, and changing it is allowed as long
 as the name is changed.

            DO WHAT THE FUCK YOU WANT TO PUBLIC LICENSE
   TERMS AND CONDITIONS FOR COPYING, DISTRIBUTION AND MODIFICATION

  0. You just DO WHAT THE FUCK YOU WANT TO.
```

## Citation data

Weavon prepared `data/csl/terms.tsv`, `data/csl/locales.tsv` and
`data/csl/weavon-author-date.csl` under `MIT OR Apache-2.0`.

The locale tables use the term identifiers and syntax from the
[CSL 1.0.2 specification](https://docs.citationstyles.org/en/stable/specification.html).
Rows marked `linguistic` use independent linguistic knowledge and
bibliographic conventions. An empty author label lets a style print the
author name alone. Rows marked `observed` use targeted tests with
Pandoc 3.14. The `L-<tag>` rows in the
[probe log](../../docs/csl/probe-log.tsv) record these values.

The Weavon Author–Date style uses independent macros and rules from the
[author-date behaviour specification](../../docs/csl/author-date-behaviour.md).
The specification records Pandoc 3.14 output for synthetic inputs.

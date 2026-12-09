# Office font metrics

Word breaks a line where the advance widths of the characters fill the line. An advance width is the distance that the pen moves after a character. When an open font has the same advance widths as the Office font of a document, Weavon can use the open font and get the line breaks of Word. `metric_widths.py` measures which open fonts have the same advance widths.

## Run the measurement

Run the tool on a machine that has the Office fonts. The tool needs Python 3.11 or later and no other package.

```sh
python3 tools/fonts/metric_widths.py --all --json result.json
python3 tools/fonts/metric_widths.py --pair Arial/Arimo
python3 tools/fonts/metric_widths.py --pair NAME --ref office.ttf --open open.ttf
python3 -m unittest discover tools/fonts/tests
```

- `--all` measures each pair in `open_fonts.json`. `--pair` measures one pair.
- The tool searches the system font folders for the Office fonts. `--ref-dir DIR` replaces these folders.
- The tool downloads each open font into `--cache DIR` and stops when the SHA-256 is not the pinned value.
- The exit code is 0 when each selected pair and style is equal on all 1,000 strings. The exit code is 1 when a pair differs or when a font is missing, and 2 for a tool error.

The workflow `.github/workflows/font-metrics.yml` runs `scripts/gate.py --profile font-metrics` on `windows-latest`, where Calibri, Cambria, and Segoe UI are installed. It uploads the result as the artifact `font-metrics`.

## What the tool compares

The tool compares one face of the Office font with the same face of the open font. The faces are Regular, Bold, Italic, and Bold Italic. The tool finds each face by its family name (name ID 1) and its subfamily name (name ID 2). For each pair of faces the tool reports three numbers.

- **Characters.** Each code point that both `cmap` tables map. `sfnt.py` reads the advance width from `hmtx`, and the tool scales it to 1,000 units per em. On the 803 faces of this Mac that `sfnt.py` can read, it gives the same widths as fontTools 4.60.1. A width is equal when the difference is less than 0.5 units. `exact` counts the widths with no difference.
- **Strings.** 1,000 strings: the 50 words in `WORDS` that both fonts map, and random strings with the fixed seed 20261209. The characters of the random strings come from a set of 361 code points: ASCII, Latin-1, Latin Extended-A, and the WGL4 Latin and punctuation characters in `WGL4_LATIN_AND_PUNCTUATION`. A string is equal when the sums of the widths differ by less than 0.5 units. The string check finds small differences that add up along a line.
- **Missing.** The characters of the set of 361 that the Office font maps and the open font does not map.

The numbers do not cover:

- kerning (`kern`, `GPOS`), ligatures, and other OpenType features,
- hinting, which can round widths to whole pixels on screen,
- Unicode ranges outside the 361 characters of the strings, other than in the character count,
- faces other than the four faces above, for example Selawik Semibold,
- versions of the Office fonts other than the measured versions. The result file gives the version and the SHA-256 of each file.

## Results on macOS

`metric_widths.macos.json` is the result on macOS 27. The Office fonts are the files in `/System/Library/Fonts/Supplemental/`: Arial 5.01 and 5.00, Times New Roman 5.01 and 5.00, Courier New 5.00, and Georgia 5.00. Two runs gave the same file.

| Office font | Open font | Strings equal (Regular, Bold, Italic, Bold Italic) | Differences in the set of 361 |
| --- | --- | --- | --- |
| Arial | Liberation Sans 2.1.5 | 1000, 1000, 1000, 1000 | none |
| Arial | Arimo 1.33 | 972, 942, 972, 972 | U+0192 `ƒ` in each face, U+00B5 `µ` in Bold |
| Times New Roman | Liberation Serif 2.1.5 | 1000, 1000, 1000, 1000 | none |
| Times New Roman | Tinos 1.340 | 1000, 1000, 1000, 1000 | none |
| Courier New | Liberation Mono 2.1.5 | 1000, 1000, 1000, 1000 | none |
| Courier New | Cousine 1.241 | 1000, 1000, 1000, 1000 | none |
| Georgia | Gelasio 1.008 | 783, 777, 701, 681 | 8 to 13 widths, and 4 characters missing |

The pairs with 1,000 of 1,000 strings in each face are equal on the set of 361 characters. Outside that set they differ on 83 to 185 characters. The differences are Hebrew letters and Hebrew presentation forms, a few Cyrillic letters, combining marks, and bidirectional control characters. Courier New gives a combining mark a width of 600 units, and Liberation Mono and Cousine give it 0 units.

This Mac has no Calibri, Cambria, Segoe UI, or Aptos, so these fonts are not measured here. Only the `font-metrics` workflow on Windows measures Calibri, Cambria, and Segoe UI. Windows does not include Aptos, and no open font with the widths of Aptos is known, so `open_fonts.json` has no pair for Aptos.

## Licences of the open fonts

Each open font is licensed under the SIL Open Font License 1.1 (OFL-1.1). The OFL permits bundling with a program under a different licence and embedding in documents. The OFL is not copyleft for a linked program. A modified font must not use a Reserved Font Name, for example "Liberation". `open_fonts.json` gives the version, the home page, and the pinned files with SHA-256 for each font. Arimo, Tinos, and Cousine were Apache-2.0 in earlier versions. The pinned versions state OFL-1.1 in `OFL.txt` and in name ID 13.

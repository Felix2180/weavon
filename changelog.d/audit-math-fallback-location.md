### Added

- `weavon audit` and `--loss-report` give one `W_PDF_MATH_FALLBACK` event for each formula that the embedded PDF engine cannot typeset. The event has the category `math` and the full TeX of the formula as its subject. When the reader records source spans, the event also has the exact source range of that occurrence (#166).

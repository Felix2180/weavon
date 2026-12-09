"""Read the values that Word shows for each style of a DOCX file.

Usage:
  default_style_values.py record ORACLE.docx > ../tests/data/pandoc-default-style-values.tsv
  default_style_values.py compare ORACLE.docx WEAVON.docx

`record` writes the values of each style of a file that the oracle writes
with no `--reference-doc`. The test `compat_default_style_values_match_pandoc`
compares the default styles of Weavon with that file, so it runs with no
oracle. `compare` prints one line for each style of the first file, with the
values of both files.

Each value goes through `w:docDefaults` and the `w:basedOn` chain. A theme
font or a theme colour goes through `word/theme/theme1.xml` of the same file,
because Word shows the theme value and not the `w:val` value.
"""

import colorsys
import math
import sys
import zipfile
import xml.etree.ElementTree as ET

W = "{http://schemas.openxmlformats.org/wordprocessingml/2006/main}"
A = "{http://schemas.openxmlformats.org/drawingml/2006/main}"
COLUMNS = ["type", "size", "font", "colour", "bold", "italic", "before", "after", "line", "jc", "ind"]
# Word uses these values when a file gives no value.
WORD_DEFAULTS = {
    "size": "20",
    "font": "-",
    "colour": "000000",
    "bold": "0",
    "italic": "0",
    "before": "0",
    "after": "0",
    "line": "240",
    "jc": "left",
    "ind": "-",
}


def theme(archive):
    root = ET.fromstring(archive.read("word/theme/theme1.xml"))
    fonts = {}
    for kind in ("major", "minor"):
        latin = root.find(f".//{A}{kind}Font/{A}latin")
        fonts[kind] = latin.get("typeface") if latin is not None else "-"
    colours = {}
    for child in root.find(f".//{A}clrScheme"):
        value = child[0].get("lastClr") or child[0].get("val")
        colours[child.tag.replace(A, "")] = value.upper()
    for name, alias in (("text1", "dk1"), ("background1", "lt1"), ("text2", "dk2"), ("background2", "lt2")):
        colours[name] = colours.get(alias)
    return fonts, colours


def theme_colour(rgb_hex, shade, tint):
    """Applies `w:themeShade` or `w:themeTint` to the luminance, as Word does."""
    r, g, b = (int(rgb_hex[i : i + 2], 16) / 255 for i in (0, 2, 4))
    hue, light, saturation = colorsys.rgb_to_hls(r, g, b)
    if shade:
        light *= int(shade, 16) / 255
    if tint:
        factor = int(tint, 16) / 255
        light = light * factor + (1 - factor)
    rgb = colorsys.hls_to_rgb(hue, light, saturation)
    return "".join(f"{math.floor(c * 255 + 1e-9):02X}" for c in rgb)


def toggle(element):
    if element is None:
        return None
    return "0" if element.get(W + "val", "true") in ("0", "false", "off") else "1"


def run_values(rpr, fonts, colours):
    values = {}
    if rpr is None:
        return values
    size = rpr.find(W + "sz")
    if size is not None:
        values["size"] = size.get(W + "val")
    rfonts = rpr.find(W + "rFonts")
    if rfonts is not None:
        if rfonts.get(W + "asciiTheme"):
            values["font"] = fonts["major" if rfonts.get(W + "asciiTheme").startswith("major") else "minor"]
        elif rfonts.get(W + "ascii"):
            values["font"] = rfonts.get(W + "ascii")
    colour = rpr.find(W + "color")
    if colour is not None:
        name = colour.get(W + "themeColor")
        if name:
            values["colour"] = theme_colour(colours[name], colour.get(W + "themeShade"), colour.get(W + "themeTint"))
        else:
            values["colour"] = colour.get(W + "val").upper()
    for key, tag in (("bold", "b"), ("italic", "i")):
        value = toggle(rpr.find(W + tag))
        if value is not None:
            values[key] = value
    return values


def paragraph_values(ppr):
    values = {}
    if ppr is None:
        return values
    spacing = ppr.find(W + "spacing")
    if spacing is not None:
        for key in ("before", "after", "line"):
            if spacing.get(W + key) is not None:
                values[key] = spacing.get(W + key)
    jc = ppr.find(W + "jc")
    if jc is not None:
        values["jc"] = jc.get(W + "val")
    ind = ppr.find(W + "ind")
    if ind is not None:
        parts = [f"{key}={ind.get(W + key)}" for key in ("left", "right", "firstLine", "hanging") if ind.get(W + key)]
        values["ind"] = ",".join(parts) or "-"
    return values


def resolve(path):
    archive = zipfile.ZipFile(path)
    fonts, colours = theme(archive)
    root = ET.fromstring(archive.read("word/styles.xml"))
    defaults = dict(WORD_DEFAULTS)
    doc_defaults = root.find(W + "docDefaults")
    if doc_defaults is not None:
        defaults.update(run_values(doc_defaults.find(f"{W}rPrDefault/{W}rPr"), fonts, colours))
        defaults.update(paragraph_values(doc_defaults.find(f"{W}pPrDefault/{W}pPr")))
    styles = {style.get(W + "styleId"): style for style in root.findall(W + "style")}

    def effective(style_id, seen):
        style = styles[style_id]
        parent = style.find(W + "basedOn")
        parent_id = parent.get(W + "val") if parent is not None else None
        if parent_id in styles and parent_id not in seen:
            values = effective(parent_id, seen | {style_id})
        else:
            values = dict(defaults)
        values.update(run_values(style.find(W + "rPr"), fonts, colours))
        values.update(paragraph_values(style.find(W + "pPr")))
        values["type"] = style.get(W + "type")
        return values

    return {style_id: effective(style_id, set()) for style_id in styles if not style_id.endswith("Tok")}


def record(path):
    print("# Effective values of the default styles of the oracle, read by tools/default_style_values.py record.")
    print("id\t" + "\t".join(COLUMNS))
    for style_id, values in resolve(path).items():
        print(style_id + "\t" + "\t".join(values[column] for column in COLUMNS))


def compare(oracle_path, weavon_path):
    oracle, weavon = resolve(oracle_path), resolve(weavon_path)
    print("id\t" + "\t".join(COLUMNS) + "\tresult")
    equal = 0
    for style_id, expected in oracle.items():
        actual = weavon.get(style_id)
        if actual is None:
            print(f"{style_id}\t" + "\t".join(expected[column] for column in COLUMNS) + "\tmissing in Weavon")
            continue
        cells = []
        for column in COLUMNS:
            cells.append(expected[column] if expected[column] == actual[column] else f"{expected[column]} / {actual[column]}")
        same = all(expected[column] == actual[column] for column in COLUMNS)
        equal += same
        print(f"{style_id}\t" + "\t".join(cells) + ("\tequal" if same else "\tdifferent"))
    print(f"# {equal}/{len(oracle)} style ids equal")


if __name__ == "__main__":
    if len(sys.argv) == 3 and sys.argv[1] == "record":
        record(sys.argv[2])
    elif len(sys.argv) == 4 and sys.argv[1] == "compare":
        compare(sys.argv[2], sys.argv[3])
    else:
        sys.exit(__doc__)

"""Prints Windows facts for the Windows test fixes. Temporary."""
import glob
import os
import re
import subprocess
import sys

from fontTools.ttLib import TTCollection, TTFont

CHARS = "（「）」例"
FEATURES = {"halt", "palt", "chws", "kern"}


def faces(path):
    if path.lower().endswith(".ttc"):
        return list(TTCollection(path).fonts)
    return [TTFont(path)]


def single_values(lookup, glyphs):
    found = {}
    for sub in lookup.SubTable:
        if lookup.LookupType == 9:
            sub = sub.ExtSubTable
        if sub.__class__.__name__ != "SinglePos":
            continue
        cov = sub.Coverage.glyphs
        for i, g in enumerate(cov):
            if g in glyphs:
                v = sub.Value if sub.Format == 1 else sub.Value[i]
                found[g] = {k: getattr(v, k) for k in ("XPlacement", "XAdvance") if hasattr(v, k)}
    return found


def pair_values(lookup, glyphs):
    found = []
    for sub in lookup.SubTable:
        if lookup.LookupType == 9:
            sub = sub.ExtSubTable
        if sub.__class__.__name__ != "PairPos" or sub.Format != 1:
            continue
        for i, g in enumerate(sub.Coverage.glyphs):
            if g not in glyphs:
                continue
            for rec in sub.PairSet[i].PairValueRecord:
                if rec.SecondGlyph in glyphs:
                    v = rec.Value1
                    found.append((g, rec.SecondGlyph, getattr(v, "XAdvance", None), getattr(v, "XPlacement", None)))
    return found


def font_report(path):
    for face in faces(path):
        name = face["name"].getDebugName(4)
        cmap = face.getBestCmap()
        upem = face["head"].unitsPerEm
        glyphs = {cmap.get(ord(c)): c for c in CHARS if cmap.get(ord(c))}
        print(f"== {path} | {name} | upem {upem}")
        glyf = face["glyf"] if "glyf" in face else None
        for g, c in glyphs.items():
            box = ""
            if glyf is not None:
                gl = glyf[g]
                box = f" ink {getattr(gl, 'xMin', None)}..{getattr(gl, 'xMax', None)}"
            print(f"  {c} U+{ord(c):04X} {g} advance {face['hmtx'][g][0]}{box}")
        if "GPOS" not in face:
            print("  no GPOS")
            continue
        gpos = face["GPOS"].table
        for fr in gpos.FeatureList.FeatureRecord:
            if fr.FeatureTag not in FEATURES:
                continue
            for li in fr.Feature.LookupListIndex:
                lookup = gpos.LookupList.Lookup[li]
                s = single_values(lookup, glyphs)
                p = pair_values(lookup, glyphs)
                if s or p:
                    print(f"  {fr.FeatureTag} lookup {li}: single {s} pair {p}")


for pattern in ("malgun*.tt?", "batang*.tt?", "gulim*.tt?", "dotum*.tt?", "gungsuh*.tt?"):
    for path in glob.glob(os.path.join(r"C:\Windows\Fonts", pattern)):
        try:
            font_report(path)
        except Exception as error:  # noqa: BLE001
            print(f"== {path}: {error}")

if len(sys.argv) > 1:
    pdf = open(sys.argv[1], "rb").read()
    print("PDF fonts:", sorted(set(re.findall(rb"/BaseFont\s*/([^\s/>\]]+)", pdf))))

pandoc = os.environ.get("PROBE_PANDOC")
if pandoc:
    for target in ("http://127.0.0.1:1/a b.md", "http://127.0.0.1:1/a.md"):
        r = subprocess.run([pandoc, target], capture_output=True, text=True)
        print(f"pandoc {target!r}: exit {r.returncode} stderr {r.stderr!r}")

"""Show how Pandoc 3.14 and weavon read DOCX paragraphs with a tracked
paragraph mark (w:pPr/w:rPr/w:ins or w:del). Usage: paragraph_marks_probe.py OUT_DIR.
Environment: WEAVON_ORACLE_PANDOC and WEAVON_BIN."""
import os, subprocess, sys, zipfile
W = "http://schemas.openxmlformats.org/wordprocessingml/2006/main"
R = "http://schemas.openxmlformats.org/officeDocument/2006/relationships"
PK = "http://schemas.openxmlformats.org/package/2006/relationships"
STY = f'<w:styles xmlns:w="{W}"><w:style w:type="paragraph" w:styleId="Heading1"><w:name w:val="heading 1"/></w:style><w:style w:type="paragraph" w:styleId="Heading2"><w:name w:val="heading 2"/></w:style><w:style w:type="paragraph" w:styleId="Quote"><w:name w:val="Block Text"/></w:style></w:styles>'
NUM = f'<w:numbering xmlns:w="{W}"><w:abstractNum w:abstractNumId="0"><w:lvl w:ilvl="0"><w:numFmt w:val="bullet"/><w:lvlText w:val="*"/></w:lvl></w:abstractNum><w:num w:numId="1"><w:abstractNumId w:val="0"/></w:num></w:numbering>'
TBL = '<w:tbl><w:tr><w:tc><w:p><w:r><w:t>T</w:t></w:r></w:p></w:tc></w:tr></w:tbl>'
def p(text, style=None, mark=None, ins=False, dele=False, num=False):
    ppr = '<w:numPr><w:ilvl w:val="0"/><w:numId w:val="1"/></w:numPr>' if num else ""
    if style: ppr += f'<w:pStyle w:val="{style}"/>'
    if mark: ppr += f'<w:rPr><w:{mark} w:id="1" w:author="A"/></w:rPr>'
    run = f'<w:r><w:t xml:space="preserve">{text}</w:t></w:r>' if text else ""
    if ins and text: run = f'<w:ins w:id="2" w:author="A">{run}</w:ins>'
    if dele and text: run = f'<w:del w:id="2" w:author="A"><w:r><w:delText xml:space="preserve">{text}</w:delText></w:r></w:del>'
    return f"<w:p><w:pPr>{ppr}</w:pPr>{run}</w:p>"
def docx(path, body):
    with zipfile.ZipFile(path, "w") as z:
        z.writestr("_rels/.rels", f'<Relationships xmlns="{PK}"><Relationship Id="rId1" Type="{R}/officeDocument" Target="word/document.xml"/></Relationships>')
        z.writestr("word/_rels/document.xml.rels", f'<Relationships xmlns="{PK}"><Relationship Id="r1" Type="{R}/styles" Target="styles.xml"/><Relationship Id="r2" Type="{R}/numbering" Target="numbering.xml"/></Relationships>')
        z.writestr("word/styles.xml", STY)
        z.writestr("word/numbering.xml", NUM)
        z.writestr("word/document.xml", f'<w:document xmlns:w="{W}"><w:body>{body}</w:body></w:document>')
def run(prog, path, track):
    r = subprocess.run(prog + ["-f", "docx", f"--track-changes={track}", "-t", "native", "--columns=200", path], capture_output=True, text=True, env=dict(os.environ, GHCRTS="-M3g"))
    return " ".join((r.stdout + r.stderr).split())
cases = {
 "A1 del-mark body + para": ("accept", p("Body", mark="del") + p("Next")),
 "A2 del-mark body + h2": ("accept", p("Body", mark="del") + p("Next", "Heading2")),
 "A3 del-mark h1 + h2": ("accept", p("First", "Heading1", mark="del") + p("Second", "Heading2")),
 "A4 del-mark body alone": ("accept", p("Body", mark="del")),
 "A5 para + del-mark body + para": ("accept", p("A") + p("B", mark="del") + p("C")),
 "A6 del-mark h2 + para": ("accept", p("Head", "Heading2", mark="del") + p("Next")),
 "A7 del-mark empty + h2": ("accept", p("", mark="del") + p("Next", "Heading2")),
 "A8 del-mark deleted-text + h2": ("accept", p("Old", mark="del", dele=True) + p("Next", "Heading2")),
 "A9 del-mark body + quote": ("accept", p("Body", mark="del") + p("Next", "Quote")),
 "A10 del-mark body + del-mark body + para": ("accept", p("X", mark="del") + p("Y", mark="del") + p("Z")),
 "A11 del-mark quote + para": ("accept", p("Q", "Quote", mark="del") + p("Next")),
 "R1 ins-mark h2 ins-text + para": ("reject", p("Added", "Heading2", mark="ins", ins=True) + p("Next")),
 "R2 ins-mark body + para": ("reject", p("Body", mark="ins") + p("Next")),
 "R3 ins-mark body ins-text + para": ("reject", p("Body", mark="ins", ins=True) + p("Next")),
 "R4 ins-mark h2 plain-text + para": ("reject", p("Added", "Heading2", mark="ins") + p("Next")),
 "R5 para + ins-mark body ins + h2": ("reject", p("A") + p("B", mark="ins", ins=True) + p("Next", "Heading2")),
 "R6 ins-mark body + h2": ("reject", p("Body", mark="ins") + p("Next", "Heading2")),
 "B1 del-mark body + table": ("accept", p("Body", mark="del") + TBL + p("After")),
 "B2 del-mark body + item": ("accept", p("Body", mark="del") + p("Item", num=True)),
 "B3 del-mark item + para": ("accept", p("Item", mark="del", num=True) + p("Next")),
 "B4 item + del-mark item alone": ("accept", p("I1", num=True) + p("I2", mark="del", num=True)),
 "B5 del-mark item + item": ("accept", p("I1", mark="del", num=True) + p("I2", num=True)),
 "B6 del-mark body + empty para + para": ("accept", p("Body", mark="del") + p("") + p("Z")),
 "B7 del-mark empty + para": ("accept", p("", mark="del") + p("Next")),
 "B8 del-mark body + del-mark h2 + para": ("accept", p("Body", mark="del") + p("H", "Heading2", mark="del") + p("Z")),
 "B9 para + del-mark body (last) ": ("accept", p("A") + p("Body", mark="del")),
 "B10 del-mark body + table (last)": ("accept", p("Body", mark="del") + TBL),
 "B11 del-mark del-text + para": ("accept", p("Old", mark="del", dele=True) + p("Next")),
 "B12 h2 + del-mark body + h2": ("accept", p("H", "Heading2") + p("Body", mark="del") + p("N", "Heading2")),
 "B13 all-mode del-mark body + h2": ("all", p("Body", mark="del") + p("Next", "Heading2")),
 "B14 del-mark body + item(last)": ("accept", p("Body", mark="del") + p("I", num=True)),
 "B15 reject ins-mark item ins + nothing": ("reject", p("I1", num=True) + p("I2", mark="ins", ins=True, num=True)),
}
oracle = [os.environ["WEAVON_ORACLE_PANDOC"]]; weavon = [os.environ["WEAVON_BIN"], "--compat=pandoc-3.14"]
for name, (track, body) in cases.items():
    path = f"{sys.argv[1]}/{name.split()[0]}.docx"; docx(path, body)
    o = run(oracle, path, track); w = run(weavon, path, track)
    print(("SAME " if o == w else "DIFF ") + name + "\n   O: " + o + ("" if o == w else "\n   W: " + w))

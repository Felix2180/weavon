#!/usr/bin/env python3
"""Check the Pandoc number texts of a CSL citation id against Pandoc and weavon.

The cases are those of the test `integer_ids_stay_exact` in
crates/weavon-docx/src/csl.rs. For each case the script writes a DOCX file
with one `ADDIN CSL_CITATION` field whose item id is the JSON number, reads it
with `-f docx+citations -t json`, and compares the citation id with the
expected text. It prints one row for each case and a total, and exits with 1
on a mismatch or when a program gives no citation.

Environment: WEAVON_ORACLE_PANDOC (the Pandoc 3.14 binary) and WEAVON_BIN
(the weavon binary).
"""

import json
import os
import subprocess
import sys
import tempfile
import zipfile
from pathlib import Path

CASES = [
    ("9007199254740993", "9007199254740993"),
    ("12345678901234567890", "-6101065172474983726"),
    ("1e20", "7766279631452241920"),
    ("1e400", "0"),
    ("-9223372036854775809", "9223372036854775807"),
    ("-3", "-3"),
    ("-0", "0"),
    ("5.0", "5"),
    ("1.5e3", "1500"),
    ("0.5e1", "5"),
    ("12.5e-1", "1.25"),
    ("0.1", "0.1"),
    ("1e-400", "0.0"),
    ("1.00000000000000000001", "1.0"),
    ("12345678901234567.5", "1.2345678901234568e16"),
]

W = "http://schemas.openxmlformats.org/wordprocessingml/2006/main"
R = "http://schemas.openxmlformats.org/officeDocument/2006/relationships"
PACKAGE = "http://schemas.openxmlformats.org/package/2006/relationships"


def docx(path, number):
    instruction = 'ADDIN CSL_CITATION {"citationItems":[{"id":%s}]}' % number
    escaped = instruction.replace("&", "&amp;").replace("<", "&lt;").replace('"', "&quot;")
    body = (
        '<w:p><w:r><w:fldChar w:fldCharType="begin"/></w:r>'
        f'<w:r><w:instrText xml:space="preserve">{escaped}</w:instrText></w:r>'
        '<w:r><w:fldChar w:fldCharType="separate"/></w:r><w:r><w:t>(X)</w:t></w:r>'
        '<w:r><w:fldChar w:fldCharType="end"/></w:r></w:p>'
    )
    with zipfile.ZipFile(path, "w", zipfile.ZIP_DEFLATED) as archive:
        archive.writestr(
            "_rels/.rels",
            f'<Relationships xmlns="{PACKAGE}"><Relationship Id="rId1" Type="{R}/officeDocument" Target="word/document.xml"/></Relationships>',
        )
        archive.writestr("word/_rels/document.xml.rels", f'<Relationships xmlns="{PACKAGE}"></Relationships>')
        archive.writestr("word/document.xml", f'<w:document xmlns:w="{W}"><w:body>{body}</w:body></w:document>')


def citation_ids(program, path):
    env = dict(os.environ, GHCRTS="-M3g")
    result = subprocess.run(
        program + ["-f", "docx+citations", "-t", "json", str(path)], env=env, capture_output=True, timeout=60
    )
    if result.returncode != 0:
        return f"exit {result.returncode}"
    ids = []

    def walk(value):
        if isinstance(value, dict):
            if value.get("t") == "Cite":
                ids.extend(citation["citationId"] for citation in value["c"][0])
            for child in value.values():
                walk(child)
        elif isinstance(value, list):
            for child in value:
                walk(child)

    walk(json.loads(result.stdout)["blocks"])
    return ids


def main():
    oracle = os.environ.get("WEAVON_ORACLE_PANDOC")
    weavon = os.environ.get("WEAVON_BIN")
    if not oracle or not weavon:
        sys.exit("set WEAVON_ORACLE_PANDOC and WEAVON_BIN")
    seed_bad = "--seed-bad" in sys.argv[1:]
    failures = 0
    with tempfile.TemporaryDirectory() as tmp:
        for index, (number, expected) in enumerate(CASES):
            if seed_bad and index == 0:
                expected += "seed"
            path = Path(tmp) / f"case{index}.docx"
            docx(path, number)
            got_oracle = citation_ids([oracle], path)
            got_weavon = citation_ids([weavon, "--compat=pandoc-3.14"], path)
            ok = got_oracle == [expected] and got_weavon == [expected]
            failures += not ok
            print(f"{'PASS' if ok else 'FAIL'}\t{number}\texpected {expected!r}\toracle {got_oracle!r}\tweavon {got_weavon!r}")
    print(f"total: PASS {len(CASES) - failures} FAIL {failures}")
    sys.exit(1 if failures else 0)


if __name__ == "__main__":
    main()

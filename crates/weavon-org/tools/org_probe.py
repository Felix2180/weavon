#!/usr/bin/env python3
"""Runs Org inputs through Pandoc and Weavon and prints each input that differs.

Usage: org_probe.py [--set drawers|lists|all] [--weavon PATH] [--self-check | --toml]

Each case runs `-f org -t native`, and the first 20 cases of each set also run
`-f org -t html`. The comparison uses the exit code, standard output and
standard error. A case with files runs `#+include:` lines in a new folder
that holds those files.

The oracle is `$WEAVON_ORACLE_PANDOC`, with `GHCRTS=-M3g`. A run that takes
more than `SECONDS` is inconclusive, not a match. An oracle run that fails
with exit code 251 (heap exhausted) is inconclusive too.

`--self-check` adds one byte to each Weavon output and requires a
difference for each run. A pass shows that the comparison finds a changed
output.

`--toml` prints the cases as a conformance case file with read units only.
From the list set, it prints only the cases that `CONFORMANCE` selects.

Exit code: 0 when each case is equal, 1 when a case differs or is inconclusive.
With `--self-check`, 0 when each run differs. With `--toml`, 0.
"""

import argparse
import json
import re
import os
import subprocess
import sys
import tempfile
from pathlib import Path

WT = Path(__file__).resolve().parents[3]
sys.path.insert(0, str(WT / "tools"))
from paths import cargo_binary  # noqa: E402

HTML_CASES = 20
SECONDS = 30


def drawer_cases():
    cases = []

    def add(name, text, files=None):
        cases.append((f"drawer/{name}", text, files or {}))

    for name in ["FOO", "foo", "Foo", "foo1", "a-b", "a_b", "", "END", "end", "LOGBOOK", "logbook",
                 "PROPERTIES", "properties", "NOTES", "a b", "a.b", "é"]:
        add(f"name[{name}]", f":{name}:\nx\n:END:\n")
    for end in [":end:", ":End:", ":END: x", "  :END:", "\t:END:", ":END:  "]:
        add(f"end[{end}]", f":foo:\nx\n{end}\n")
    add("no-end", ":foo:\nx\n")
    add("no-end-then-heading", ":foo:\nx\n* H\n:END:\n")
    add("end-alone", ":END:\nx\n")
    add("end-twice", ":END:\nx\n:END:\n")
    add("end-three", ":END:\nx\n:END:\ny\n:END:\n")
    add("end-then-para", "a\n:END:\nb\n")
    add("end-after-drawer", ":foo:\nx\n:END:\n:END:\n")
    add("end-empty-drawer", ":END:\n:END:\n")
    add("empty-drawer", ":foo:\n:END:\n")
    add("blank-in-drawer", ":foo:\nx\n\ny\n:END:\n")
    add("text-after", ":foo: bar\nx\n:END:\n")
    add("leading-spaces", "  :foo:\nx\n  :END:\n")
    add("leading-tab", "\t:foo:\nx\n\t:END:\n")
    add("crlf", ":foo:\r\nx\r\n:END:\r\n")
    add("crlf-end-name", ":END:\r\nx\r\n:END:\r\n")
    add("eof-inside", ":foo:\nx")
    add("eof-on-end", ":foo:\nx\n:END:")
    add("eof-on-open", ":foo:")
    add("nested", ":foo:\nx\n:bar:\ny\n:END:\nz\n:END:\n")
    add("nested-end-name", ":foo:\n:END:\nx\n:END:\n")
    add("para-before", "a\n:foo:\nx\n:END:\n")
    add("para-before-end-name", "a\n:END:\nx\n:END:\n")
    add("list-item", "- a\n  :foo:\n  x\n  :END:\n")
    add("list-item-end-name", "- a\n  :END:\n  x\n  :END:\n")
    add("list-item-unindented-end", "- a\n  :foo:\n  x\n:END:\n")
    add("list-marker-line", "- :foo:\n  x\n  :END:\n")
    add("quote", "#+begin_quote\n:foo:\nx\n:END:\n#+end_quote\n")
    add("quote-end-name", "#+begin_quote\n:END:\nx\n:END:\n#+end_quote\n")
    add("quote-no-end", "#+begin_quote\n:foo:\nx\n#+end_quote\n:END:\n")
    add("table-cell", "| :foo: |\n| x |\n| :END: |\n")
    add("footnote", "a[fn:1]\n\n[fn:1] :foo:\nx\n:END:\n")
    add("footnote-next-line", "a[fn:1]\n\n[fn:1] b\n:foo:\nx\n:END:\n")
    add("footnote-end-name", "a[fn:1]\n\n[fn:1] :END:\nx\n:END:\n")
    add("heading-properties", "* H\n:PROPERTIES:\n:a: b\n:END:\n")
    add("heading-properties-lower", "* H\n:properties:\n:a: b\n:end:\n")
    add("heading-properties-far", "* H\ntext\n\n:PROPERTIES:\n:a: b\n:END:\n")
    add("top-properties", ":PROPERTIES:\n:a: b\n:END:\n")
    add("heading-logbook", "* H\n:LOGBOOK:\nx\n:END:\n")
    add("heading-drawer", "* H\n:foo:\nx\n:END:\n")
    add("heading-between", ":foo:\nx\n* H\ny\n:END:\n")
    add("heading-end-name", "* H\n:END:\nx\n:END:\n")
    add("drawers-off", "#+options: d:nil\n:foo:\nx\n:END:\n")
    add("drawers-list", "#+options: d:(\"FOO\")\n:foo:\nx\n:END:\n:bar:\ny\n:END:\n")
    add("drawers-not", "#+options: d:(not \"FOO\")\n:foo:\nx\n:END:\n:bar:\ny\n:END:\n")
    add("drawers-end-off", "#+options: d:nil\n:END:\nx\n:END:\n")
    add("drawers-end-list", "#+options: d:(\"END\")\n:END:\nx\n:END:\n")
    add("include-end", "#+include: \"f.org\"\n", {"f.org": ":END:\nx\n:END:\n"})
    add("include-open", "#+include: \"f.org\"\n:END:\n", {"f.org": ":foo:\nx\n"})
    add("example-inside", ":foo:\n#+begin_example\n:END:\n#+end_example\n:END:\n")
    add("src-around", "#+begin_src\n:foo:\n#+end_src\n:END:\n")
    add("para-cut-by-dotted-name", "a\n:x.y:\nb\n")
    add("para-cut-by-dotted-drawer", "a\n:x.y:\nb\n:END:\n")
    add("heading-properties-dotted", "* H\n:PROPERTIES:\n:a.b: c\n:END:\n")
    add("heading-in-list-drawer", "- a\n  :foo:\n  x\n* H\n  :END:\n")
    add("end-name-lower-twice", ":end:\nx\n:end:\n")
    return cases


LIST_TAILS = ["# c", ": x", " #+macro: m", " #+link: a b", " #+options: x", "#+macro: m",
              " #+title: t", " # c", " : x", "#", "-----", ":foo:", ":END:"]
LIST_HEADS = ["", "x\n", "- a\n", "- a\n\n", "- a\n  - b\n", "- a\n  #+begin_quote\n  q\n  #+end_quote\n",
              "- [ ] a\n", "- [@3] a\n", "1. a\n", "- a :: b\n", "- [X] a\n  b\n", "| t |\n"]


def list_cases():
    cases = [
        ("lists/LIM-251", "#+include: \"f.org\"\n", {"f.org": "# c"}),
        ("lists/LIM-251b", "#+include: \"f.org\"\n", {"f.org": "x\n# c"}),
        ("lists/LIM-253", "#+include: \"f.org\"\n", {"f.org": ": x"}),
        ("lists/LIM-254", "#+include: \"f.org\"\n", {"f.org": "- a\n #+macro: m"}),
    ]
    for h, head in enumerate(LIST_HEADS):
        for t, tail in enumerate(LIST_TAILS):
            body = head + tail
            for newline in ["", "\n"]:
                tag = f"h{h}t{t}{'n' if newline else ''}"
                cases.append((f"lists/include/{tag}", "#+include: \"f.org\"\nafter\n", {"f.org": body + newline}))
                cases.append((f"lists/include-last/{tag}", "#+include: \"f.org\"\n", {"f.org": body + newline}))
            cases.append((f"lists/direct/{tag}", body, {}))
    return cases


CONFORMANCE = re.compile(r"lists/(LIM-|include-last/h\d+t\d+$|direct/h7|direct/h\d+t4)")


def toml(cases, selected):
    print('from = "org"\nto = []')
    for number, (name, text, files) in enumerate(cases):
        if not selected(name):
            continue
        case_id = f"{number:03}-" + re.sub(r"[^A-Za-z0-9-]+", "-", name).strip("-").lower()
        print(f'\n[[case]]\nid = "{case_id}"\ninput = {json.dumps(text, ensure_ascii=False)}')
        if files:
            pairs = ", ".join(f"{json.dumps(k)} = {json.dumps(v, ensure_ascii=False)}" for k, v in files.items())
            print(f"files = {{ {pairs} }}")


def run(program, args, text, folder):
    env = dict(os.environ, GHCRTS="-M3g")
    try:
        done = subprocess.run([program, *args], input=text.encode(), capture_output=True,
                              cwd=folder, env=env, timeout=SECONDS)
    except subprocess.TimeoutExpired:
        return None
    return done.returncode, done.stdout, done.stderr


def compare(cases, weavon, self_check):
    oracle = os.environ.get("WEAVON_ORACLE_PANDOC")
    if not oracle or not Path(oracle).is_file():
        sys.exit("org_probe: set WEAVON_ORACLE_PANDOC to the oracle binary")
    differ = inconclusive = 0
    for number, (name, text, files) in enumerate(cases):
        targets = ["native", "html"] if number < HTML_CASES else ["native"]
        for target in targets:
            args = ["-f", "org", "-t", target]
            with tempfile.TemporaryDirectory(prefix="org-probe-") as folder:
                for file, body in files.items():
                    Path(folder, file).write_bytes(body.encode())
                expected = run(oracle, args, text, folder)
                actual = run(weavon, args, text, folder)
            if expected is None or expected[0] == 251 or actual is None:
                inconclusive += 1
                print(f"INCONCLUSIVE {name} -t {target}")
                continue
            if self_check:
                actual = (actual[0], actual[1] + b"!", actual[2])
            if expected != actual:
                differ += 1
                if not self_check:
                    print(f"DIFF {name} -t {target}\n  input: {text!r} files: {files!r}"
                          f"\n  oracle: {expected!r}\n  weavon: {actual!r}")
    runs = sum(2 if i < HTML_CASES else 1 for i in range(len(cases)))
    print(f"{len(cases)} cases, {runs} runs, {differ} differ, {inconclusive} inconclusive")
    if self_check:
        return differ == runs
    return differ == 0 and inconclusive == 0


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--set", choices=["drawers", "lists", "all"], default="all")
    parser.add_argument("--weavon", default=str(cargo_binary()))
    parser.add_argument("--self-check", action="store_true")
    parser.add_argument("--toml", action="store_true")
    options = parser.parse_args()
    sets = {"drawers": [drawer_cases], "lists": [list_cases], "all": [drawer_cases, list_cases]}
    if options.toml:
        for make in sets[options.set]:
            toml(make(), lambda name: name.startswith("drawer/") or CONFORMANCE.match(name))
        return
    ok = all([compare(make(), options.weavon, options.self_check) for make in sets[options.set]])
    sys.exit(0 if ok else 1)


if __name__ == "__main__":
    main()

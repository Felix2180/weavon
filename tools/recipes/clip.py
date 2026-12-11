#!/usr/bin/env python3
"""Convert the text on the clipboard to Markdown with weavon.

    python3 tools/recipes/clip.py -o note.md

The script reads the clipboard with pbpaste on macOS, wl-paste on Wayland and
PowerShell Get-Clipboard on Windows. Put a different command after --, for
example -- xclip -selection clipboard -o. Text that starts with an HTML tag is
read as HTML, and other text is read as Markdown.
"""

from __future__ import annotations

import argparse
import os
import re
import subprocess
import sys

HTML_START = re.compile(r"^\s*(<!DOCTYPE html|<html|<meta|<[a-zA-Z][a-zA-Z0-9]*[\s>])", re.IGNORECASE)


def clipboard_command() -> list[str]:
    if sys.platform == "darwin":
        return ["pbpaste"]
    if os.name == "nt":
        return ["powershell", "-NoProfile", "-Command", "Get-Clipboard -Raw"]
    return ["wl-paste", "--no-newline"]


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(
        description="Convert the clipboard text to Markdown with weavon.", epilog="Put a different clipboard command after --."
    )
    parser.add_argument("-o", "--output", help="Markdown file (default: standard output)")
    parser.add_argument("-t", "--to", default="gfm", help="weavon output format (default: gfm)")
    parser.add_argument("--weavon", default=os.environ.get("WEAVON_BIN", "weavon"), help="weavon program (default: $WEAVON_BIN or weavon)")
    argv = sys.argv[1:] if argv is None else argv
    split = argv.index("--") if "--" in argv else len(argv)
    args = parser.parse_args(argv[:split])
    command = argv[split + 1 :] or clipboard_command()
    try:
        text = subprocess.run(command, capture_output=True, check=True, stdin=subprocess.DEVNULL).stdout
    except (OSError, subprocess.CalledProcessError) as error:
        print(f"clip: cannot read the clipboard with {command[0]}: {error}", file=sys.stderr)
        return 2
    source = "html" if HTML_START.match(text.decode("utf-8", errors="replace")) else "markdown"
    weavon = [args.weavon, "-f", source, "-t", args.to, "--wrap=none"]
    if args.output:
        weavon += ["-o", args.output]
    return subprocess.run(weavon, input=text).returncode


if __name__ == "__main__":
    sys.exit(main())

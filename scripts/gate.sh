#!/bin/sh
# Runs the unified Weavon verification gate (`scripts/gate.py`).
# The full merge gate in docs/CONTRIBUTING.md also asks for mutation tests,
# coverage, fuzzing, benchmarks and independent review of major changes.
#
# Usage: scripts/gate.sh                 the local profile checks
#        scripts/gate.sh --update-spec   the checks, then update spec/baseline.json and spec/capabilities.json
#        scripts/gate.sh --profile NAME  run a specific profile (local, ci, platform, windows, pages, release, publish, ...)
#        scripts/gate.sh --list          list all checks and profiles
set -eu
cd "$(dirname "$0")/.."

if ! command -v python3 >/dev/null 2>&1; then
  echo "gate: Python 3.11 or later is required, and python3 is not on PATH" >&2
  exit 1
fi
if ! python3 -c 'import sys; sys.exit(0 if sys.version_info >= (3, 11) else 1)'; then
  python_version="$(python3 -c 'import sys; print("%d.%d" % sys.version_info[:2])')"
  echo "gate: Python 3.11 or later is required (found Python $python_version)" >&2
  exit 1
fi

exec python3 -B scripts/gate.py "$@"

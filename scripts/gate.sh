#!/bin/sh
# Runs the unified Weavon verification gate (`scripts/gate.py`).
#
# Usage: scripts/gate.sh                 the local profile checks
#        scripts/gate.sh --update-spec   the checks, then update spec/baseline.json and spec/capabilities.json
#        scripts/gate.sh --profile NAME  run a specific profile (local, ci, platform, windows, pages, release, publish, ...)
#        scripts/gate.sh --list          list all checks and profiles
set -eu
cd "$(dirname "$0")/.."
exec python3 -B scripts/gate.py "$@"

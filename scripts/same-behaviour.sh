#!/bin/sh
set -eu
here=$(cd "$(dirname "$0")" && pwd)
exec python3 "$here/../tools/same_behaviour/same_behaviour.py" "$@"

#!/bin/sh
set -eu
exec "$(dirname "$0")/gate.sh" --profile precheck --keep-going "$@"

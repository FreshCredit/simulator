#!/usr/bin/env bash
set -euo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
LEAN_BIN="$(command -v lean || echo "${HOME}/.elan/bin/lean")"
if [ ! -x "$LEAN_BIN" ]; then
    echo "lean binary not found" >&2
    exit 1
fi
SPEC_DIR="${ROOT}/spec/lean"
BUILD_DIR="${SPEC_DIR}/build"
mkdir -p "${BUILD_DIR}/FreshCredit/Simulator"
for f in "${SPEC_DIR}/FreshCredit/Simulator"/*.lean; do
    base="$(basename "$f" .lean)"
    "$LEAN_BIN" -t 0 -R "$SPEC_DIR" -o "${BUILD_DIR}/FreshCredit/Simulator/${base}.olean" "$f"
done
LEAN_PATH="$BUILD_DIR" "$LEAN_BIN" -t 0 --run "${SPEC_DIR}/Check.lean"

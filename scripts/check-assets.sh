#!/usr/bin/env bash
# check-assets.sh — binary assets hygiene (docs/03-building.md, docs/04-development.md):
# - every asset source file must have a license entry in assets/LICENSES.md
# - no opaque generated binaries committed under assets/ (xtask builds them)
set -euo pipefail
cd "$(dirname "$0")/.."

fail=0
err() { echo "check-assets: FAIL: $*" >&2; fail=1; }

any_assets=0
while IFS= read -r -d '' f; do
  any_assets=1
  base=$(basename "$f")
  if ! grep -q "$base" assets/LICENSES.md 2>/dev/null; then
    err "$f has no entry in assets/LICENSES.md"
  fi
done < <(find assets/fonts assets/icons assets/strings -type f -not -name '.gitkeep' -print0 2>/dev/null)

if [ "$any_assets" -eq 1 ] && [ ! -f assets/LICENSES.md ]; then
  err "assets/LICENSES.md is missing while assets exist"
fi

# generated binaries must never be committed (built by `cargo xtask assets`)
while IFS= read -r -d '' f; do
  err "generated artifact committed: $f (build it with cargo xtask assets)"
done < <(find assets -type f \( -name '*.glf' -o -name '*.gli' -o -name '*.glstr' -o -name 'msg-*.bin' -o -name '*.bin' \) -print0 2>/dev/null)

if [ "$fail" -ne 0 ]; then
  echo "check-assets: FAILED" >&2
  exit 1
fi
echo "check-assets: OK"

#!/usr/bin/env bash
# check-write-paths.sh — the write path belongs to gl-promote only.
# spec: docs/04-development.md + docs/04-development.md
# - the `write` feature of gl-hal may be enabled only by gl-promote
# - the trait `BlockWrite` may be mentioned only in gl-hal (definition) and
#  gl-promote (use); gl-drivers/boards may only `impl` it
# - PromoteToken may only appear in gl-hal (type) and gl-promote (construction)
set -euo pipefail
cd "$(dirname "$0")/.."

fail=0
err() { echo "check-write-paths: FAIL: $*" >&2; fail=1; }

# 1) feature `write` enabled only by gl-promote
while IFS= read -r -d '' toml; do
  if grep -q 'gl-hal' "$toml" && grep -q 'write' "$toml"; then
    if ! grep -Eq 'gl-hal[^\n]*features[^\n]*"write"' "$toml" \
       && ! grep -q 'features = \["write"\]' "$toml"; then
      continue
    fi
    case "$toml" in
      crates/gl-promote/*) ;;
      *) err "$toml enables the gl-hal 'write' feature (only gl-promote may)" ;;
    esac
  fi
done < <(find crates host boards arch -name Cargo.toml -print0 2>/dev/null)

# 2) BlockWrite mentions (doc comments are informational and allowed)
while IFS= read -r line; do
  file="${line%%:*}"
  content="${line#*:*:}"
  trimmed=$(echo "$content" | sed 's/^[[:space:]]*//')
  case "$trimmed" in
    //*|\**) continue ;;
  esac
  case "$file" in
    crates/gl-hal/*) ;;                 # definition
    crates/gl-promote/*) ;;             # the only consumer
    crates/gl-drivers/*|boards/*)
      # implementation only
      if ! echo "$line" | grep -q 'impl'; then
        err "$line (drivers/boards may only impl BlockWrite)"
      fi
      ;;
    *) err "$line (BlockWrite outside gl-hal/gl-promote)" ;;
  esac
done < <(grep -rn 'BlockWrite' --include='*.rs' crates host boards arch guest 2>/dev/null || true)

# 3) PromoteToken outside gl-hal/gl-promote
while IFS= read -r line; do
  file="${line%%:*}"
  case "$file" in
    crates/gl-hal/*|crates/gl-promote/*) ;;
    *) err "$line (PromoteToken outside gl-hal/gl-promote)" ;;
  esac
done < <(grep -rn 'PromoteToken' --include='*.rs' crates host boards arch guest 2>/dev/null || true)

if [ "$fail" -ne 0 ]; then
  echo "check-write-paths: FAILED" >&2
  exit 1
fi
echo "check-write-paths: OK"

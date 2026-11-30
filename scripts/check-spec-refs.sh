#!/usr/bin/env bash
# check-spec-refs.sh — spec-rule traceability (docs/docs/14 §5): every `// spec: …`
# reference must point at an existing document, and logic crates should carry
# spec references so rules stay traceable to tests.
# Reference forms: `spec: 05-ghost §7` (numeric-prefix shorthand for
# docs/docs/NN-*.md), `spec: docs/docs/10 §1`, `spec: ADR-0015`, full names too.
set -euo pipefail
cd "$(dirname "$0")/.."

fail=0
err() { echo "check-spec-refs: FAIL: $*" >&2; fail=1; }
warn() { echo "check-spec-refs: WARN: $*" >&2; }

doc_exists() {
  local ref="$1"
  case "$ref" in
    ADR-*)
      ls docs/adr/"$ref"-*.md >/dev/null 2>&1 && return 0
      return 1
      ;;
    docs/*) ref="${ref#docs/}" ;;
  esac
  # numeric-prefix shorthand: "05-ghost" -> docs/docs/05-*.md
  local nn="${ref%%-*}"
  ls docs/docs/"$nn"-*.md >/dev/null 2>&1 && return 0
  # exact names
  ls docs/docs/"$ref".md >/dev/null 2>&1 && return 0
  ls agent-docs/plans/"$ref".md >/dev/null 2>&1 && return 0
  ls docs/"$ref".md >/dev/null 2>&1 && return 0
  return 1
}

refs_seen=0
while IFS= read -r line; do
  file="${line%%:*}"
  ref=$(echo "$line" | sed -E 's/.*spec:[[:space:]]*([^§[:space:]]+).*/\1/')
  refs_seen=$((refs_seen + 1))
  if ! doc_exists "$ref"; then
    err "$line — referenced document '$ref' not found"
  fi
done < <(grep -rnE '(//|//!|///) spec:' --include='*.rs' crates host boards arch guest 2>/dev/null || true)

# every logic crate should carry spec references (progressive: warn for now)
for crate in crates/*/; do
  name=$(basename "$crate")
  if ! grep -rqE '(//|//!|///) spec:' "$crate" 2>/dev/null; then
    warn "$name has no '// spec:' references yet"
  fi
done

if [ "$fail" -ne 0 ]; then
  echo "check-spec-refs: FAILED" >&2
  exit 1
fi
echo "check-spec-refs: OK ($refs_seen references checked)"

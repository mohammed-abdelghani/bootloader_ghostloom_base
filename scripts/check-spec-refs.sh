#!/usr/bin/env bash
# check-spec-refs.sh — spec-reference traceability: every `// spec: …`
# or `# spec: …` comment must point at an existing document under docs/.
# Reference form after the docs rewrite: `spec: docs/NN-name.md`
# (numeric-prefix shorthand `NN-name` is also accepted and resolved
# through the old->new number map below).
set -euo pipefail
cd "$(dirname "$0")/.."

fail=0
err() { echo "check-spec-refs: FAIL: $*" >&2; fail=1; }
warn() { echo "check-spec-refs: WARN: $*" >&2; }

# old doc number -> new doc slug (docs/docs/NN-* -> docs/NN-*-*.md)
new_doc_for_nn() {
  case "$1" in
    00) echo "12-glossary" ;;
    01|02|03|04|05) echo "01-architecture" ;;
    06) echo "09-security-model" ;;
    07) echo "06-device-profile-reference" ;;
    08|09|12|18|19) echo "02-components" ;;
    10|11) echo "07-gl-link-and-host-tools" ;;
    13|14) echo "04-development" ;;
    15) echo "11-licensing" ;;
    16|17|24) echo "08-hardware-bring-up" ;;
    20|21) echo "03-building" ;;
    22|23) echo "05-device-porting" ;;
    *) return 1 ;;
  esac
}

doc_exists() {
  local ref="$1"
  ref="${ref%\"}"; ref="${ref#\"}"
  ref="${ref%,}";  ref="${ref%.}";  ref="${ref%;}"
  ref="${ref%)}";  ref="${ref%(}"
  # already a docs/ path
  if [[ "$ref" == docs/* ]]; then
    [ -f "$ref" ] && return 0
    [ -f "$ref.md" ] && return 0
    return 1
  fi
  # NN-slug or bare NN shorthand (old numbering -> new doc)
  if [[ "$ref" =~ ^([0-9]{2})(-[A-Za-z0-9-]+)?$ ]]; then
    local nn="${BASH_REMATCH[1]}"
    # new-numbered refs resolve directly under docs/
    compgen -G "docs/${nn}-*.md" >/dev/null && return 0
    local new
    new="$(new_doc_for_nn "$nn")" || return 1
    compgen -G "docs/${new}.md" >/dev/null && return 0
    return 1
  fi
  return 1
}

checked=0
while IFS= read -r line; do
  file="${line%%:*}"; rest="${line#*:}"
  # only comment references count
  [[ "$rest" =~ (//|#)[[:space:]]*spec: ]] || continue
  specpart="${rest#*spec:}"
  for tok in $specpart; do
    case "$tok" in
      docs/*|[0-9][0-9]-*|+|,|'+'|',') ;;
      [0-9][0-9])
        # bare numbers are doc refs only for the old doc range 00-24
        [ "$tok" -le 24 ] 2>/dev/null || continue ;;
      *) continue ;;
    esac
    case "$tok" in
      +|,|'+'|',') continue ;;
    esac
    checked=$((checked+1))
    if ! doc_exists "$tok"; then
      err "$file: unresolvable spec ref '$tok' (line: $rest)"
    fi
  done
done < <(grep -rnE '(//|#)[[:space:]]*spec:' \
    crates host boards arch guest examples policies --include='*.rs' \
    --include='*.S' --include='*.s' --include='*.toml' --include='*.yaml' \
    --include='*.py' 2>/dev/null || true)

echo "check-spec-refs: $checked spec references checked"
[ "$fail" -ne 0 ] && exit 1
echo "check-spec-refs: OK"

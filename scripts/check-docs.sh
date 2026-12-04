#!/usr/bin/env bash
# check-docs.sh — documentation lint for the bilingual doc set.
#
# Fails when any published Markdown file under docs/ or a root-level
# *.md file:
#   - contains emoji or decorative symbols
#   - contains the section sign (§)
#   - contains banned words (AI tool names, agent/prompt, agent-docs,
#     TASKS.yaml)
#   - contains work-plan / task identifiers (P0-01, O-14, Phase N)
#   - lacks both an English section and an Arabic <div dir="rtl"> section
#   - contains a broken relative link to a repo file
#   - is not linked from README.md
#
# README.md gets additional structural checks:
#   - English and Arabic halves must have equal H2 counts and equal
#     fenced-code-block counts
#   - at most two badges per language half
#   - every link to a .md file must use the target's actual title
#   - every .md file tracked in git must be linked from the index
#
# Scope: docs/**/*.md plus root *.md (README, CONTRIBUTING, SECURITY,
# TRADEMARK) for content lint. The README index check covers every
# tracked .md file. Excludes .agents/ (tooling skills), the local
# agent-docs tree (gitignored internal notes), and .github/.
set -euo pipefail
cd "$(dirname "$0")/.."

fail=0
err() { echo "check-docs: ERROR: $*" >&2; fail=1; }
warn() { echo "check-docs: WARN: $*" >&2; }

# ── collect files ────────────────────────────────────────────────────────────
mapfile -t FILES < <(
  { find docs -name '*.md' -type f 2>/dev/null; ls *.md 2>/dev/null; } \
    | grep -v '^$' | sort -u
)
[ "${#FILES[@]}" -eq 0 ] && { echo "check-docs: no markdown files found" >&2; exit 1; }

# ── per-file checks ──────────────────────────────────────────────────────────
for f in "${FILES[@]}"; do
  # banned words / plan ids / section sign / emoji (UTF-8 aware)
  if grep -nP '[\x{1F300}-\x{1FAFF}\x{2600}-\x{27BF}\x{2190}-\x{21FF}\x{2713}\x{2717}\x{2705}\x{274C}]' "$f" >/dev/null 2>&1; then
    err "$f: emoji or decorative symbol"
    grep -nP '[\x{1F300}-\x{1FAFF}\x{2600}-\x{27BF}\x{2190}-\x{21FF}\x{2713}\x{2717}\x{2705}\x{274C}]' "$f" | head -3 | sed 's/^/    /' >&2
  fi
  if grep -n '§' "$f" >/dev/null; then
    err "$f: contains §"
    grep -n '§' "$f" | head -3 | sed 's/^/    /' >&2
  fi
  if grep -niE 'Claude|Anthropic|Devin|Copilot|\bGPT\b|\bLLM\b|agent-docs|TASKS\.yaml' "$f" >/dev/null; then
    err "$f: banned word"
    grep -niE 'Claude|Anthropic|Devin|Copilot|\bGPT\b|\bLLM\b|agent-docs|TASKS\.yaml' "$f" | head -3 | sed 's/^/    /' >&2
  fi
  # \bagent\b and \bprompt\b as standalone words (not inside identifiers)
  if grep -nwiE 'agent|prompt' "$f" >/dev/null; then
    err "$f: banned word (agent/prompt)"
    grep -nwiE 'agent|prompt' "$f" | head -3 | sed 's/^/    /' >&2
  fi
  if grep -nE 'P[0-9]-[0-9]+|O-[0-9]+|\bPhase[ -]?[0-9]' "$f" >/dev/null; then
    err "$f: work-plan / task identifier"
    grep -nE 'P[0-9]-[0-9]+|O-[0-9]+|\bPhase[ -]?[0-9]' "$f" | head -3 | sed 's/^/    /' >&2
  fi
  # bilingual structure: English heading + Arabic rtl div
  grep -q '<div dir="rtl" lang="ar">' "$f" || err "$f: missing Arabic <div dir=\"rtl\" lang=\"ar\"> section"
  # English section must precede the Arabic div
  awk '/<div dir="rtl" lang="ar">/{exit} /^#/{e=1} END{exit !e}' "$f" \
    || err "$f: no English heading before the Arabic section"
  # internal relative links must resolve
  { grep -oE '\]\(([^)#]+)(#[^)]*)?\)' "$f" || true; } \
    | sed -E 's/^\]\(//; s/\)$//' | cut -d'#' -f1 \
    | { grep -vE '^(https?://|mailto:|#)' || true; } | sort -u > /tmp/check-docs-links.$$
  while read -r link; do
    [ -z "$link" ] && continue
    if [[ "$f" == */* ]]; then
      target="$(dirname "$f")/$link"
    else
      target="./$link"
    fi
    [ -e "$target" ] || err "$f: broken link -> $link"
  done < /tmp/check-docs-links.$$
  rm -f /tmp/check-docs-links.$$
  # README must link every published doc (checked globally below)
done

# ── README structural parity ─────────────────────────────────────────────────
if [ -f README.md ]; then
  readme="README.md"
  # split at the Arabic anchor: part1 = English, part2 = Arabic
  awk '/<a id="arabic"><\/a>/{exit} {print}' "$readme" > /tmp/check-docs-en.$$
  awk 'f{print} /<a id="arabic"><\/a>/{f=1}' "$readme" > /tmp/check-docs-ar.$$

  en_h2=$(grep -c '^## ' /tmp/check-docs-en.$$ || true)
  ar_h2=$(grep -c '^## ' /tmp/check-docs-ar.$$ || true)
  [ "$en_h2" -eq "$ar_h2" ] \
    || err "README.md: H2 count differs EN ($en_h2) vs AR ($ar_h2)"

  en_cb=$(grep -c '^```' /tmp/check-docs-en.$$ || true)
  ar_cb=$(grep -c '^```' /tmp/check-docs-ar.$$ || true)
  [ "$en_cb" -eq "$ar_cb" ] \
    || err "README.md: code-block count differs EN ($en_cb) vs AR ($ar_cb)"

  # badges: at most two badge URLs per language half
  for part in en ar; do
    nb=$(grep -oE 'https://[^)"'"'"' ]*badge[^)"'"'"' ]*' "/tmp/check-docs-$part.$$" | sort -u | wc -l)
    [ "$nb" -le 2 ] || err "README.md: $part section has $nb badges (max 2)"
  done

  # index-table links to .md files must match the target's actual H1 title
  grep -E '^\|' "$readme" | grep -oE '\[[^]]+\]\([^)]+\.md(#[^)]*)?\)' \
    | sed -E 's/^\[([^]]+)\]\(([^)#]+).*/\1\t\2/' > /tmp/check-docs-idx.$$ || true
  while IFS=$'\t' read -r text target; do
    [ -z "$target" ] && continue
    [ -f "$target" ] || continue   # broken links already reported above
    title=$(grep -m1 '^# ' "$target" | sed -E 's/^# +//; s/`//g' | sed -E 's/[[:space:]]+$//')
    [ -z "$title" ] && continue    # file has no H1; nothing to match
    norm() { printf '%s' "$1" | sed -E 's/`//g; s/[[:space:]]+/ /g; s/^ //; s/ $//'; }
    [ "$(norm "$text")" = "$(norm "$title")" ] \
      || err "README.md: link text '$text' != title of $target ('$title')"
  done < /tmp/check-docs-idx.$$
  rm -f /tmp/check-docs-idx.$$

  # every tracked .md file must be linked from the README index
  while IFS= read -r f; do
    case "$f" in agent-docs/*|.agents/*|.github/*) continue;; esac
    grep -qF "]($f)" "$readme" \
      || err "README.md: tracked file $f not linked in index"
  done < <(git ls-files '*.md' | grep -v '^README.md$')
fi
rm -f /tmp/check-docs-en.$$ /tmp/check-docs-ar.$$

# ── README linkage ───────────────────────────────────────────────────────────
if [ -f README.md ]; then
  for f in "${FILES[@]}"; do
    [ "$f" = "README.md" ] && continue
    base="${f#docs/}"
    grep -qF "$base" README.md || grep -qF "$f" README.md \
      || err "README.md: no link to $f"
  done
else
  err "README.md missing"
fi

if [ "$fail" -ne 0 ]; then
  echo "check-docs: FAILED" >&2
  exit 1
fi
echo "check-docs: OK (${#FILES[@]} files checked)"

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
# Scope: docs/**/*.md plus root *.md (README, CONTRIBUTING, SECURITY,
# TRADEMARK). Excludes .agents/ (tooling skills), the local agent-docs
# tree (gitignored internal notes), and scripts/closure/ (internal
# closure-tracking data, not documentation).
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

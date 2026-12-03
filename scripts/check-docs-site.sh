#!/usr/bin/env bash
# Verify the mdbook site skeleton: SUMMARY links resolve, no orphan src files.
set -eu
cd "$(dirname "$0")/.."
fail=0
summary=docs-site/src/SUMMARY.md
[ -f "$summary" ] || { echo "FAIL: $summary missing"; exit 1; }
# every linked .md must exist
grep -oE '\]\([a-z0-9./_-]+\.md\)' "$summary" | tr -d ']()' | while read -r f; do
    [ -f "docs-site/src/$f" ] || { echo "FAIL: broken SUMMARY link -> $f"; fail=1; }
done
# every src/*.md must be reachable from SUMMARY (no orphans)
for f in docs-site/src/*.md; do
    b=$(basename "$f")
    [ "$b" = "SUMMARY.md" ] && continue
    grep -q "]($b)" "$summary" || { echo "FAIL: orphan page $b not in SUMMARY"; fail=1; }
done
[ "$fail" = 0 ] && echo "docs-site: OK ($(ls docs-site/src/*.md | wc -l) pages)"
exit "$fail"

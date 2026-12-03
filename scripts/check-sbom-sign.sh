#!/usr/bin/env bash
# check-sbom-sign.sh — P5-06 pipeline proof: SBOM generates + parses,
# test-key signature verifies. Runs in CI.
set -eu
cd "$(dirname "$0")/.."
tmp="$(mktemp -d)"; trap 'rm -rf "$tmp"' EXIT
python3 scripts/sbom.py > "$tmp/sbom.json"
python3 - "$tmp/sbom.json" <<'PY'
import json, sys
d = json.load(open(sys.argv[1]))
assert d["bomFormat"] == "CycloneDX" and d["specVersion"] == "1.5"
names = {c["name"] for c in d["components"]}
for want in ("gl-link", "gl-ghost", "gl-profile", "gl-cli"):
    assert want in names, f"missing {want} in SBOM"
print(f"sbom OK: {len(d['components'])} components")
PY
echo "ghostloom release artifact" > "$tmp/artifact.txt"
scripts/sign.sh "$tmp/artifact.txt" --key keys/test-signing.key >/dev/null
scripts/verify.sh "$tmp/artifact.txt" "$tmp/artifact.txt.sig" --pub keys/test-signing.pub
# negative: tampered artifact must fail
cp "$tmp/artifact.txt" "$tmp/tampered.txt"; echo x >> "$tmp/tampered.txt"
if scripts/verify.sh "$tmp/tampered.txt" "$tmp/artifact.txt.sig" --pub keys/test-signing.pub 2>/dev/null; then
    echo "FAIL: tampered artifact verified"; exit 1
fi
echo "sign/verify OK (tamper rejected)"

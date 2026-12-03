#!/usr/bin/env bash
# sign.sh <file> [--key keys/test-signing.key] — detached RSA-SHA256 signature.
set -eu
file="$1"; key="${3:-keys/test-signing.key}"
[ -f "$file" ] || { echo "no such file: $file" >&2; exit 1; }
openssl dgst -sha256 -sign "$key" -out "$file.sig" "$file"
echo "signed: $file.sig"

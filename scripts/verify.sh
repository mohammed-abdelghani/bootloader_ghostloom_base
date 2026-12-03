#!/usr/bin/env bash
# verify.sh <file> <file.sig> [--pub keys/test-signing.pub]
set -eu
file="$1"; sig="$2"; pub="${4:-keys/test-signing.pub}"
openssl dgst -sha256 -verify "$pub" -signature "$sig" "$file"

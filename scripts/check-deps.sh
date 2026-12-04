#!/usr/bin/env bash
# check-deps.sh — crate dependency rules (docs/04-development.md): logic crates depend only
# on gl-hal (plus gl-fdt/gl-profile where the architecture table says so), never
# on gl-drivers or boards. host/ tools touch only gl-link and gl-profile.
set -euo pipefail
cd "$(dirname "$0")/.."

fail=0
err() { echo "check-deps: FAIL: $*" >&2; fail=1; }

allowed_for() {
  case "$1" in
    gl-hal|gl-fdt|gl-bootimg)          echo "" ;;
    gl-ghost|gl-link|gl-fs|gl-ui|gl-stub|gl-drivers) echo "gl-hal" ;;
    gl-profile)                        echo "gl-hal gl-fdt" ;;
    gl-guard)                          echo "gl-hal gl-fdt gl-profile" ;;
    gl-loader)                         echo "gl-hal gl-fdt" ;;
    gl-diag)                           echo "gl-hal gl-profile" ;;
    gl-core)                           echo "gl-hal gl-fdt gl-profile gl-ghost gl-guard gl-link gl-fs gl-loader gl-diag" ;;
    gl-promote)                        echo "gl-hal gl-core" ;;
    gl-grm)                            echo "gl-hal gl-guard" ;;
    gl-runtime)                        echo "gl-hal gl-fdt gl-profile gl-ghost gl-guard gl-link gl-fs gl-loader gl-diag gl-core gl-drivers gl-promote gl-bootimg" ;;
    ghost-kernel)                      echo "gl-hal gl-fs" ;;
    *)                                 echo "UNKNOWN_CRATE" ;;
  esac
}

check_toml() {
  local toml="$1" kind="$2" name
  name=$(basename "$(dirname "$toml")")
  local allowed deps dep
  case "$kind" in
    crate)   allowed=$(allowed_for "$name") ;;
    # Board packages are the firmware crate root (docs/10-design-decisions.md): the payload bin
    # deps on gl-runtime; benches may pull gl-guard/gl-fdt. The lib itself
    # stays glue-only (gl-hal + gl-drivers).
    board)   allowed="gl-hal gl-drivers gl-runtime gl-guard gl-fdt" ;;
    host)
      case "$name" in
        gl-cli)    allowed="gl-profile gl-bootimg gl-link gl-ghost gl-diag gl-core" ;;
        gl-simdev) allowed="gl-hal gl-link gl-profile" ;;
        *)         allowed="gl-link gl-profile" ;;
      esac
      ;;
  esac
  if [ "$allowed" = "UNKNOWN_CRATE" ]; then
    err "unknown crate '$name' — add it to check-deps.sh allowlist (and docs/04-development.md)"
    return
  fi
  # extract gl-* entries from [dependencies] (path deps only)
  deps=$(awk '/^\[dependencies\]/{on=1;next} /^\[/{on=0} on && /^gl-/ {print $1}' "$toml" || true)
  for dep in $deps; do
    if ! echo "$allowed" | grep -qw "$dep"; then
      err "$toml depends on '$dep' — not allowed by docs/04-development.md for '$name'"
    fi
  done
  # forbid unexpected features on gl-hal (write is gl-promote-only)
  if grep -q 'gl-hal' "$toml" && grep -q 'features' "$toml"; then
    if ! echo "$toml" | grep -q 'gl-promote'; then
      if grep -Eq 'gl-hal[^]]*features[^]]*"write"' "$toml"; then
        err "$toml enables gl-hal 'write' feature (only gl-promote may)"
      fi
    fi
  fi
}

for toml in crates/*/Cargo.toml; do [ -e "$toml" ] && check_toml "$toml" crate; done
for toml in guest/*/Cargo.toml;  do [ -e "$toml" ] && check_toml "$toml" crate; done
for toml in host/*/Cargo.toml;  do [ -e "$toml" ] && check_toml "$toml" host;  done
for toml in boards/*/Cargo.toml; do [ -e "$toml" ] && check_toml "$toml" board; done

if [ "$fail" -ne 0 ]; then
  echo "check-deps: FAILED" >&2
  exit 1
fi
echo "check-deps: OK"

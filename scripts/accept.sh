#!/usr/bin/env bash
# scripts/accept.sh — معيار الإقفال (closure gate)
#
# يتحقق من:
#   1. cargo test --workspace أخضر وعدد الاختبارات >= min_workspace_tests
#      في scripts/closure/TASKS.yaml
#   2. cargo xtask conformance لكل جهاز (boards/*/profile.yaml) — بلا FAIL،
#      وكل SKIP سببه من قائمة الأسباب المسموحة (أدناه) أو موثَّق في
#      boards/<device>/tests/conformance.yaml
#   3. scripts/closure/TASKS.yaml متطابق مع scripts/closure/STATUS.md (نفس الـ91 مهمة ونفس الحالة)
#   4. لا مهمة blocked_hw بدون reason_class من القائمة المسموحة
#
# يطبع ملخصًا ويخرج 0 عند النجاح، 1 عند أي فشل.
set -u
cd "$(dirname "$0")/.."

FAIL=0
note() { printf '%s\n' "$*"; }
bad()  { printf 'FAIL: %s\n' "$*"; FAIL=1; }

TASKS_YAML=scripts/closure/TASKS.yaml
STATUS_MD=scripts/closure/STATUS.md

# ── 1) cargo test --workspace ────────────────────────────────────────────────
note "== accept: cargo test --workspace =="
TEST_OUT="$(mktemp)"
if cargo test --workspace >"$TEST_OUT" 2>&1; then
    TESTS_PASSED="$(grep -oE '[0-9]+ passed' "$TEST_OUT" | awk '{s+=$1} END {print s+0}')"
    TESTS_FAILED="$(grep -oE '[0-9]+ failed' "$TEST_OUT" | awk '{s+=$1} END {print s+0}')"
    MIN_TESTS="$(grep -E '^min_workspace_tests:' "$TASKS_YAML" | awk '{print $2}')"
    note "tests passed: $TESTS_PASSED (floor: ${MIN_TESTS:-?}), failed: $TESTS_FAILED"
    if [ "${TESTS_FAILED:-0}" != "0" ]; then
        bad "cargo test --workspace has failures"
        grep -B2 -A8 'FAILED\|panicked' "$TEST_OUT" | head -40
    fi
    if [ -n "${MIN_TESTS:-}" ] && [ "$TESTS_PASSED" -lt "$MIN_TESTS" ]; then
        bad "test count $TESTS_PASSED < floor $MIN_TESTS"
    fi
else
    bad "cargo test --workspace failed"
    tail -40 "$TEST_OUT"
fi

# ── 2) conformance لكل جهاز ─────────────────────────────────────────────────
note "== accept: conformance =="
# الأسباب المسموحة لكل SKIP (مطابقة لـ auto_skip في
# host/xtask/src/conformance.rs) — أي سبب خارجها أو خارج
# boards/<dev>/tests/conformance.yaml مرفوض.
ALLOWED_SKIPS=(
    "software sim has no firmware console"
    "device declares no console (type: none)"
    "software device has no firmware verify path"
    "no sd/virtio storage — firmware verify has no read driver for the declared kinds"
    "software device has no firmware guest handoff"
    "ghost exposure M0 — no materialized layer to fill"
    "layer-full fault injection not implemented"
    "retention test needs reset injection — phase 3"
    "device does not claim dram_retention"
    "software device has no firmware panic path"
)

skip_allowed() { # $1=device $2=reason
    local dev="$1" reason="$2" a
    for a in "${ALLOWED_SKIPS[@]}"; do
        [ "$reason" = "$a" ] && return 0
    done
    # أسباب موثقة في conformance.yaml الخاص بالجهاز
    local y="boards/$dev/tests/conformance.yaml"
    [ -f "$y" ] && grep -Fq "$reason" "$y" && return 0
    return 1
}

DEVICES="$(for p in boards/*/profile.yaml; do basename "$(dirname "$p")"; done | grep -v '^_template$' | sort)"
for dev in $DEVICES; do
    note "-- conformance: $dev"
    LOG="$(mktemp)"
    if ! cargo xtask conformance --device "$dev" >"$LOG" 2>&1; then
        bad "conformance $dev exited non-zero"
        tail -25 "$LOG"
        continue
    fi
    if grep -qE '^\s*FAIL' "$LOG"; then
        bad "conformance $dev reports FAIL"
        grep -E '^\s*FAIL' "$LOG"
        continue
    fi
    # كل SKIP لازم يكون سببه مسموحًا — السبب سطر مُزاح بعد سطر SKIP.
    # (النتائج تُجمع في ملف لأن الأنبوب يعمل في subshell.)
    VIOL="$(mktemp)"
    awk '
        /^[[:space:]]+SKIP C-[0-9]+/ { skip=1; next }
        /^[[:space:]]+(PASS|FAIL) C-/ { skip=0; next }
        skip && /^[[:space:]]+[^[:space:]]/ { print $0; skip=0 }
    ' "$LOG" | sed 's/^[[:space:]]*//' | while IFS= read -r reason; do
        skip_allowed "$dev" "$reason" || printf '%s\n' "$reason" >> "$VIOL"
    done
    if [ -s "$VIOL" ]; then
        bad "conformance $dev: SKIP reason(s) not allowed:"
        sed 's/^/    /' "$VIOL"
    fi
done

# ── 3+4) TASKS.yaml ↔ STATUS.md + reason_class ───────────────────────────────
note "== accept: TASKS.yaml ↔ STATUS.md =="
python3 - "$TASKS_YAML" "$STATUS_MD" <<'PYEOF'
import re, sys

tasks_yaml, status_md = sys.argv[1], sys.argv[2]
ALLOWED_STATUS = {"done_sim", "done_pending_hw", "blocked_lawyer", "blocked_hw"}
ALLOWED_CLASS = {"needs_hardware", "needs_external_human"}

# --- parse TASKS.yaml (simple flat structure, no pyyaml needed) ---
yaml = {}
cur = None
for ln in open(tasks_yaml, encoding='utf8'):
    m = re.match(r'^  - id: (P\d-\d{2})\s*$', ln)
    if m:
        cur = m.group(1); yaml[cur] = {}; continue
    if cur is None: continue
    m = re.match(r'^    (\w+): "(.*)"\s*$', ln) or re.match(r'^    (\w+): (\S+)\s*$', ln)
    if m:
        yaml[cur][m.group(1)] = m.group(2)

# --- parse STATUS.md ---
expected = {}
for ln in open(status_md, encoding='utf8'):
    m = re.match(r'^\| (P[1-5]-\d{2})\s+.+?\s*\| (.+?) \| (.+?) \|\s*$', ln)
    if not m: continue
    tid, st, ev = m.group(1), m.group(2), m.group(3)
    if tid in expected: continue
    if 'verified on simulator' in st: s = 'done_sim'
    elif 'pending hardware' in st: s = 'done_pending_hw'
    elif 'lawyer' in st.lower(): s = 'blocked_lawyer'
    elif 'بلا تنفيذ' in st: s = 'blocked_hw'
    else: s = 'UNKNOWN:' + st
    expected[tid] = s

errors = []
if set(yaml) != set(expected):
    errors.append(f"id sets differ: yaml-only={sorted(set(yaml)-set(expected))} status-only={sorted(set(expected)-set(yaml))}")
for tid in sorted(set(yaml) & set(expected)):
    y = yaml[tid]
    if y.get('status') not in ALLOWED_STATUS:
        errors.append(f"{tid}: illegal status {y.get('status')!r}")
    if y.get('status') != expected[tid]:
        errors.append(f"{tid}: TASKS.yaml={y.get('status')} STATUS.md={expected[tid]}")
    if y.get('status') == 'blocked_hw':
        if not y.get('reason'):
            errors.append(f"{tid}: blocked_hw without reason")
        if y.get('reason_class') not in ALLOWED_CLASS:
            errors.append(f"{tid}: blocked_hw reason_class {y.get('reason_class')!r} not allowed")
        if not y.get('hardware_fact_needed'):
            errors.append(f"{tid}: blocked_hw without hardware_fact_needed")

if errors:
    print("TASKS.yaml ↔ STATUS.md MISMATCH:")
    for e in errors: print("  -", e)
    sys.exit(1)
print(f"TASKS.yaml ↔ STATUS.md consistent: {len(expected)} tasks, "
      f"{sum(1 for s in expected.values() if s=='done_sim')} done_sim, "
      f"{sum(1 for s in expected.values() if s=='done_pending_hw')} done_pending_hw, "
      f"{sum(1 for s in expected.values() if s=='blocked_lawyer')} blocked_lawyer, "
      f"{sum(1 for s in expected.values() if s=='blocked_hw')} blocked_hw")
PYEOF
[ $? -ne 0 ] && FAIL=1

# ── 5) docs lint ────────────────────────────────────────────────────────────
note "== accept: check-docs =="
if ! bash scripts/check-docs.sh; then
    bad "check-docs.sh failed"
fi

# ── summary ─────────────────────────────────────────────────────────────────
echo "────────────────────────────────────────────"
if [ "$FAIL" -eq 0 ]; then
    note "accept: ALL CHECKS PASSED"
    exit 0
else
    note "accept: FAILED"
    exit 1
fi

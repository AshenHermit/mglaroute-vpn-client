#!/usr/bin/env bash
# Live validation harness for the desync engine. Re-exec under bash when the
# caller uses `sh script` (dash has no pipefail).
if [ -z "${BASH_VERSION:-}" ]; then
  exec bash "$0" "$@"
fi
set -euo pipefail

cd "$(dirname "$0")/.."

RST_DROP=(-p tcp --tcp-flags RST RST -j DROP)
ADDED_RST_DROP=0

if [ ! -e /dev/net/tun ]; then
  echo "missing /dev/net/tun" >&2
  exit 1
fi
iptables -S >/dev/null

cleanup() {
  if [ "$ADDED_RST_DROP" = 1 ]; then
    iptables -D OUTPUT "${RST_DROP[@]}" 2>/dev/null || true
  fi
}
trap cleanup EXIT

if ! iptables -C OUTPUT "${RST_DROP[@]}" 2>/dev/null; then
  iptables -A OUTPUT "${RST_DROP[@]}"
  ADDED_RST_DROP=1
fi

echo "=== deterministic suites ==="
cargo test --release

LIVE_FAILED=0

echo "=== live none (ignored test) ==="
if ! cargo test --release --test handshake_local -- --ignored --nocapture; then
  LIVE_FAILED=1
  echo "LIVE_IGNORED_TEST_FAILED (continuing to soak for evidence)"
fi

for strategy in none 429 480; do
  echo "=== soak strategy $strategy ==="
  soak_log="$(mktemp)"
  if ! cargo run --release --bin soak -- \
    --input tests/data/endpoints.txt --strategy "$strategy" --timeout 5 2>&1 | tee "$soak_log"; then
    LIVE_FAILED=1
  fi
  if grep -q '^FAIL ' "$soak_log"; then
    LIVE_FAILED=1
  fi
  rm -f "$soak_log"
done

if [ "$LIVE_FAILED" -ne 0 ]; then
  echo "=== LIVE VALIDATION FAILED ==="
  echo "Live raw handshake did not pass; deterministic suites are reported separately above."
  exit 1
fi

echo "=== live validation passed ==="

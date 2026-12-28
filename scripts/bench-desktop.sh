#!/usr/bin/env bash
set -euo pipefail

BIN="${BIN:-target/release/alolite-desktop}"
CUSTOM_BIN=false
WARMUP_SECS=30

usage() {
  cat <<'EOF'
Usage: scripts/bench-desktop.sh [--bin PATH] [--warmup SECONDS]

Measures idle CPU%/RSS and peak RSS for the AloLite desktop release binary
and prints a Markdown summary table ready for PRs or documentation.

Options:
  --bin PATH        Path to a prebuilt desktop binary (skips cargo build)
  --warmup SECONDS  Seconds to wait before sampling idle CPU/RSS (default: 30)
  -h, --help        Show this help message and exit
EOF
}

while [[ $# -gt 0 ]]; do
  case "$1" in
    --bin)
      BIN="$2"
      CUSTOM_BIN=true
      shift 2
      ;;
    --warmup)
      WARMUP_SECS="$2"
      shift 2
      ;;
    -h|--help)
      usage
      exit 0
      ;;
    *)
      echo "Unknown option: $1" >&2
      usage >&2
      exit 2
      ;;
  esac
done

if [[ "$CUSTOM_BIN" == false || ! -x "$BIN" ]]; then
  echo "Building release binary..." >&2
  cargo build --release -p alolite-desktop
fi

CPU_MODEL=$(LC_ALL=C lscpu 2>/dev/null | awk -F: '/Model name/ {gsub(/^ +/, "", $2); print $2; exit}' || echo "unknown")
OS_INFO=$(uname -srm)
COMMIT_SHA=$(git rev-parse --short HEAD 2>/dev/null || echo "unknown")
START_MS=$(date +%s%3N)

LOG_FILE=$(mktemp /tmp/alolite-bench-XXXXXX.log)
TIME_FILE=$(mktemp /tmp/alolite-bench-time-XXXXXX.log)
trap 'rm -f "$LOG_FILE" "$TIME_FILE"' EXIT

if [[ -x /usr/bin/time ]]; then
  /usr/bin/time -v -o "$TIME_FILE" "$BIN" >"$LOG_FILE" 2>&1 &
else
  "$BIN" >"$LOG_FILE" 2>&1 &
fi
APP_PID=$!

PEAK_RSS_KB=""
sleep "$WARMUP_SECS"
if kill -0 "$APP_PID" 2>/dev/null; then
  PS_LINE=$(ps -p "$APP_PID" -o pcpu=,rss= | tr -s ' ')
  IDLE_CPU=$(echo "$PS_LINE" | awk '{print $1}')
  IDLE_RSS_KB=$(echo "$PS_LINE" | awk '{print $2}')
  if [[ -r "/proc/${APP_PID}/status" ]]; then
    PEAK_RSS_KB=$(awk '/^VmHWM:/ {print $2}' "/proc/${APP_PID}/status")
  fi
  kill "$APP_PID" 2>/dev/null || true
else
  IDLE_CPU="n/a"
  IDLE_RSS_KB="n/a"
fi
wait "$APP_PID" 2>/dev/null || true

END_MS=$(date +%s%3N)
ELAPSED_MS=$((END_MS - START_MS))
if [[ -s "$TIME_FILE" ]]; then
  TIME_PEAK=$(awk -F: '/Maximum resident set size/ {gsub(/[^0-9]/, "", $2); print $2}' "$TIME_FILE")
  if [[ -n "$TIME_PEAK" ]]; then
    PEAK_RSS_KB="$TIME_PEAK"
  fi
fi

cat <<EOF
| Metric | Value |
|---|---|
| Commit | \`${COMMIT_SHA}\` |
| OS | ${OS_INFO} |
| CPU | ${CPU_MODEL} |
| Binary | \`${BIN}\` |
| Warmup | ${WARMUP_SECS}s |
| Elapsed | ${ELAPSED_MS} ms |
| Peak RSS | ${PEAK_RSS_KB:-n/a} KB |
| Idle CPU | ${IDLE_CPU}% |
| Idle RSS | ${IDLE_RSS_KB} KB |
EOF

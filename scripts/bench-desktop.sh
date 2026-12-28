#!/usr/bin/env bash
set -euo pipefail

BIN="${BIN:-target/release/alolite-desktop}"
WARMUP_SECS=30

usage() {
  cat <<'EOF'
Usage: scripts/bench-desktop.sh [--bin PATH] [--warmup SECONDS]

Measures idle CPU%/RSS and peak RSS for the AloLite desktop release binary
and prints a Markdown summary table ready for PRs or documentation.

Options:
  --bin PATH        Path to the desktop binary (default: target/release/alolite-desktop)
  --warmup SECONDS  Seconds to wait before sampling idle CPU/RSS (default: 30)
  -h, --help        Show this help message and exit
EOF
}

while [[ $# -gt 0 ]]; do
  case "$1" in
    --bin)
      BIN="$2"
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

if [[ ! -x "$BIN" ]]; then
  echo "Binary not found or not executable: $BIN" >&2
  echo "Build it first with: cargo build --release -p alolite-desktop" >&2
  exit 1
fi

CPU_MODEL=$(lscpu 2>/dev/null | awk -F: '/Model name/ {gsub(/^ +/, "", $2); print $2; exit}' || echo "unknown")
OS_INFO=$(uname -srm)
START_MS=$(date +%s%3N)

LOG_FILE=$(mktemp /tmp/alolite-bench-XXXXXX.log)
TIME_FILE=$(mktemp /tmp/alolite-bench-time-XXXXXX.log)
trap 'rm -f "$LOG_FILE" "$TIME_FILE"' EXIT

/usr/bin/time -v -o "$TIME_FILE" "$BIN" >"$LOG_FILE" 2>&1 &
APP_PID=$!

sleep "$WARMUP_SECS"
if kill -0 "$APP_PID" 2>/dev/null; then
  PS_LINE=$(ps -p "$APP_PID" -o pcpu=,rss= | tr -s ' ')
  IDLE_CPU=$(echo "$PS_LINE" | awk '{print $1}')
  IDLE_RSS_KB=$(echo "$PS_LINE" | awk '{print $2}')
  kill "$APP_PID" 2>/dev/null || true
else
  IDLE_CPU="n/a"
  IDLE_RSS_KB="n/a"
fi
wait "$APP_PID" 2>/dev/null || true

END_MS=$(date +%s%3N)
ELAPSED_MS=$((END_MS - START_MS))
PEAK_RSS_KB=$(awk -F: '/Maximum resident set size/ {gsub(/[^0-9]/, "", $2); print $2}' "$TIME_FILE")

cat <<EOF
| Metric | Value |
|---|---|
| OS | ${OS_INFO} |
| CPU | ${CPU_MODEL} |
| Binary | \`${BIN}\` |
| Warmup | ${WARMUP_SECS}s |
| Elapsed | ${ELAPSED_MS} ms |
| Peak RSS | ${PEAK_RSS_KB:-n/a} KB |
| Idle CPU | ${IDLE_CPU}% |
| Idle RSS | ${IDLE_RSS_KB} KB |
EOF

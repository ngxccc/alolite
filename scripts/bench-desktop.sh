#!/usr/bin/env bash
set -euo pipefail

BIN="${BIN:-target/release/alolite-desktop}"
CUSTOM_BIN=false
WARMUP_SECS=30
SAMPLE_SECS=5

usage() {
  cat <<'EOF'
Usage: scripts/bench-desktop.sh [--bin PATH] [--warmup SECONDS] [--sample SECONDS]

Measures idle CPU% (delta over process tree including WebKit child processes),
idle RSS/PSS (tree total), peak RSS (main process and process tree), and
cold-start timing markers (enabled via ALOLITE_BENCH=1) for the AloLite
desktop release binary.

Options:
  --bin PATH        Path to a prebuilt desktop binary (skips cargo build)
  --warmup SECONDS  Seconds to wait before sampling idle CPU/RSS (default: 30)
  --sample SECONDS  Sampling window for delta idle CPU (default: 5)
  -h, --help        Show this help message and exit
EOF
}

require_arg() {
  if [[ "$2" -lt 2 ]]; then
    echo "Option $1 requires a value" >&2
    usage >&2
    exit 2
  fi
}

while [[ $# -gt 0 ]]; do
  case "$1" in
    --bin)
      require_arg "$1" "$#"
      BIN="$2"
      CUSTOM_BIN=true
      shift 2
      ;;
    --warmup)
      require_arg "$1" "$#"
      WARMUP_SECS="$2"
      shift 2
      ;;
    --sample)
      require_arg "$1" "$#"
      SAMPLE_SECS="$2"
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

if [[ ! "$WARMUP_SECS" =~ ^[1-9][0-9]*$ ]]; then
  echo "--warmup must be a positive integer (got: ${WARMUP_SECS})" >&2
  exit 2
fi
if [[ ! "$SAMPLE_SECS" =~ ^[1-9][0-9]*$ ]]; then
  echo "--sample must be a positive integer (got: ${SAMPLE_SECS})" >&2
  exit 2
fi

if [[ "$CUSTOM_BIN" == false || ! -x "$BIN" ]]; then
  echo "Building release binary..." >&2
  cargo build --release -p alolite-desktop
fi

CPU_MODEL=$(LC_ALL=C lscpu 2>/dev/null | awk -F: '/Model name/ {gsub(/^ +/, "", $2); print $2; exit}' || echo "unknown")
OS_INFO=$(uname -srm)
COMMIT_SHA=$(git rev-parse --short HEAD 2>/dev/null || echo "unknown")
START_SECS=$(date +%s)
START_MS=$(date +%s%3N)

LOG_FILE=$(mktemp /tmp/alolite-bench-XXXXXX.log)
TIME_FILE=$(mktemp /tmp/alolite-bench-time-XXXXXX.log)
WRAPPER_PID=""
APP_PID=""

cleanup() {
  if [[ -n "$APP_PID" ]] && kill -0 "$APP_PID" 2>/dev/null; then
    kill "$APP_PID" 2>/dev/null || true
  fi
  if [[ -n "$WRAPPER_PID" && "$WRAPPER_PID" != "$APP_PID" ]] && kill -0 "$WRAPPER_PID" 2>/dev/null; then
    kill "$WRAPPER_PID" 2>/dev/null || true
  fi
  rm -f "$LOG_FILE" "$TIME_FILE"
}
trap cleanup EXIT INT TERM

if [[ -x /usr/bin/time ]]; then
  ALOLITE_BENCH=1 /usr/bin/time -v -o "$TIME_FILE" "$BIN" >"$LOG_FILE" 2>&1 &
  WRAPPER_PID=$!
  for _ in $(seq 1 40); do
    CHILD_PID=$(pgrep -P "$WRAPPER_PID" 2>/dev/null | head -n1 || true)
    if [[ -n "$CHILD_PID" ]]; then
      APP_PID="$CHILD_PID"
      break
    fi
    sleep 0.05
  done
  if [[ -z "$APP_PID" ]]; then
    APP_PID="$WRAPPER_PID"
  fi
else
  ALOLITE_BENCH=1 "$BIN" >"$LOG_FILE" 2>&1 &
  WRAPPER_PID=$!
  APP_PID="$WRAPPER_PID"
fi

collect_tree_pids() {
  local root="$1"
  local queue=("$root")
  local seen=()
  while [[ ${#queue[@]} -gt 0 ]]; do
    local p="${queue[0]}"
    queue=("${queue[@]:1}")
    seen+=("$p")
    local child
    while read -r child; do
      [[ -n "$child" ]] && queue+=("$child")
    done < <(pgrep -P "$p" 2>/dev/null || true)
  done
  echo "${seen[*]}"
}

sum_tree_cpu_ticks() {
  local total=0
  local p
  for p in $1; do
    if [[ -r "/proc/${p}/stat" ]]; then
      local ticks
      # Parse after the last ')' so process names containing spaces do not shift field indices.
      ticks=$(awk -F')' '{split($NF, a, " "); print a[12] + a[13]}' "/proc/${p}/stat" 2>/dev/null || echo 0)
      total=$((total + ${ticks:-0}))
    fi
  done
  echo "$total"
}

sum_tree_rss_kb() {
  local total=0
  local p
  for p in $1; do
    if [[ -r "/proc/${p}/status" ]]; then
      local rss
      rss=$(awk '/^VmRSS:/ {print $2}' "/proc/${p}/status" 2>/dev/null || echo 0)
      total=$((total + ${rss:-0}))
    fi
  done
  echo "$total"
}

sum_tree_hwm_kb() {
  local total=0
  local p
  for p in $1; do
    if [[ -r "/proc/${p}/status" ]]; then
      local hwm
      hwm=$(awk '/^VmHWM:/ {print $2}' "/proc/${p}/status" 2>/dev/null || echo 0)
      total=$((total + ${hwm:-0}))
    fi
  done
  echo "$total"
}

read_smaps_kb() {
  local pid="$1"
  local field="$2"
  if [[ -r "/proc/${pid}/smaps_rollup" ]]; then
    awk -v key="${field}:" '$1 == key {print $2; exit}' "/proc/${pid}/smaps_rollup" 2>/dev/null || true
  fi
}

sum_tree_smaps_kb() {
  local total=0
  local p
  for p in $1; do
    local val
    val=$(read_smaps_kb "$p" "$2")
    total=$((total + ${val:-0}))
  done
  echo "$total"
}

PEAK_RSS_KB=""
PEAK_TREE_RSS_KB=""
MAIN_PSS_KB=""
MAIN_PRIV_DIRTY_KB=""
TREE_PSS_KB=""
IDLE_CPU="n/a"
IDLE_CPU_NORM="n/a"
IDLE_CPU_MS="n/a"
NPROCS=$(nproc 2>/dev/null || echo 1)
IDLE_RSS_KB="n/a"
TREE_COUNT=0
sleep "$WARMUP_SECS"
if kill -0 "$APP_PID" 2>/dev/null; then
  CLK_TCK=$(getconf CLK_TCK 2>/dev/null || echo 100)
  TREE_PIDS=$(collect_tree_pids "$APP_PID")
  TREE_COUNT=$(wc -w <<<"$TREE_PIDS")
  T0_TICKS=$(sum_tree_cpu_ticks "$TREE_PIDS")
  T0_MS=$(date +%s%3N)
  sleep "$SAMPLE_SECS"
  TREE_PIDS=$(collect_tree_pids "$APP_PID")
  TREE_COUNT=$(wc -w <<<"$TREE_PIDS")
  T1_TICKS=$(sum_tree_cpu_ticks "$TREE_PIDS")
  T1_MS=$(date +%s%3N)
  IDLE_RSS_KB=$(sum_tree_rss_kb "$TREE_PIDS")
  DT_MS=$((T1_MS - T0_MS))
  if [[ "$DT_MS" -gt 0 ]]; then
    DTICKS=$((T1_TICKS - T0_TICKS))
    IDLE_CPU_MS=$(awk -v dticks="$DTICKS" -v clk="$CLK_TCK" 'BEGIN { printf "%.0f", (dticks * 1000.0) / clk }')
    IDLE_CPU=$(awk -v dticks="$DTICKS" -v clk="$CLK_TCK" -v dtms="$DT_MS" \
      'BEGIN { printf "%.1f", (dticks * 100000.0) / (clk * dtms) }')
    IDLE_CPU_NORM=$(awk -v dticks="$DTICKS" -v clk="$CLK_TCK" -v dtms="$DT_MS" -v np="$NPROCS" \
      'BEGIN { printf "%.2f", (dticks * 100000.0) / (clk * dtms * np) }')
  fi
  if [[ -r "/proc/${APP_PID}/status" ]]; then
    PEAK_RSS_KB=$(awk '/^VmHWM:/ {print $2}' "/proc/${APP_PID}/status")
  fi
  PEAK_TREE_RSS_KB=$(sum_tree_hwm_kb "$TREE_PIDS")
  MAIN_PSS_KB=$(read_smaps_kb "$APP_PID" "Pss")
  MAIN_PRIV_DIRTY_KB=$(read_smaps_kb "$APP_PID" "Private_Dirty")
  TREE_PSS_KB=$(sum_tree_smaps_kb "$TREE_PIDS" "Pss")
  kill "$APP_PID" 2>/dev/null || true
fi
wait "$WRAPPER_PID" 2>/dev/null || true

END_MS=$(date +%s%3N)
ELAPSED_MS=$((END_MS - START_MS))
if [[ -s "$TIME_FILE" ]]; then
  TIME_PEAK=$(awk -F: '/Maximum resident set size/ {gsub(/[^0-9]/, "", $2); print $2}' "$TIME_FILE")
  if [[ -n "$TIME_PEAK" ]]; then
    PEAK_RSS_KB="$TIME_PEAK"
  fi
fi

extract_metric() {
  local key="$1"
  local val
  val=$(awk -F"${key}=" 'NF>1 {sub(/[^0-9].*/, "", $2); print $2; exit}' "$LOG_FILE" 2>/dev/null || true)
  local latest_log="${HOME}/.local/share/alolite/logs/latest.log"
  if [[ -z "$val" && -r "$latest_log" ]]; then
    local mtime
    mtime=$(stat -c %Y "$latest_log" 2>/dev/null || echo 0)
    if [[ "$mtime" -ge "$START_SECS" ]]; then
      val=$(awk -F"${key}=" 'NF>1 {sub(/[^0-9].*/, "", $2); print $2; exit}' "$latest_log" 2>/dev/null || true)
    fi
  fi
  echo "$val"
}

FIRST_UI_MS=$(extract_metric "bench:first_ui_ms")
FIRST_MSGS_MS=$(extract_metric "bench:first_messages_load_ms")
FIRST_MSGS_EPOCH_MS=$(extract_metric "bench:first_messages_loaded_epoch_ms")

TOTAL_MS="n/a"
if [[ -n "$FIRST_MSGS_EPOCH_MS" && "$FIRST_MSGS_EPOCH_MS" -ge "$START_MS" ]]; then
  TOTAL_MS=$((FIRST_MSGS_EPOCH_MS - START_MS))
fi

cat <<EOF
| Metric | Value |
|---|---|
| Commit | \`${COMMIT_SHA}\` |
| OS | ${OS_INFO} |
| CPU | ${CPU_MODEL} (${NPROCS} threads) |
| Binary | \`${BIN}\` |
| Warmup | ${WARMUP_SECS}s |
| Sample window | ${SAMPLE_SECS}s (${TREE_COUNT} procs) |
| Elapsed | ${ELAPSED_MS} ms |
| Peak RSS (tree total) | ${PEAK_TREE_RSS_KB:-n/a} KB (main: ${PEAK_RSS_KB:-n/a} KB) |
| Idle CPU (tree delta) | ${IDLE_CPU_NORM}% of total (${IDLE_CPU}% 1-core, ${IDLE_CPU_MS} ms) |
| Idle RSS (tree total) | ${IDLE_RSS_KB} KB |
| Idle PSS (tree total) | ${TREE_PSS_KB:-n/a} KB (main: ${MAIN_PSS_KB:-n/a} KB, private dirty: ${MAIN_PRIV_DIRTY_KB:-n/a} KB) |
| Time to first UI | ${FIRST_UI_MS:-n/a} ms |
| First messages load | ${FIRST_MSGS_MS:-n/a} ms |
| Total (open to messages load done) | ${TOTAL_MS} ms |
EOF

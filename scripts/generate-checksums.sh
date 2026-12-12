#!/usr/bin/env bash
# Generate SHA256SUMS.txt for release assets
set -euo pipefail

TARGET_DIR="${1:-dist}"
if [ ! -d "$TARGET_DIR" ]; then
  echo "Error: Target directory does not exist: $TARGET_DIR" >&2
  exit 1
fi
cd "$TARGET_DIR"

rm -f SHA256SUMS.txt

shopt -s nullglob
files=()
for entry in *; do
  if [ -f "$entry" ] && [ ! -L "$entry" ] && [ "$entry" != "SHA256SUMS.txt" ]; then
    files+=("$entry")
  fi
done

if [ "${#files[@]}" -eq 0 ]; then
  echo "Error: No release artifacts found in $TARGET_DIR" >&2
  exit 1
fi

echo "=== Generating SHA256SUMS.txt ==="
sha256sum -- "${files[@]}" > SHA256SUMS.txt
cat SHA256SUMS.txt

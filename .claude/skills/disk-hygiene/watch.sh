#!/bin/bash
# Background disk watch for generals-rust: runs cleanup.sh every 10 minutes and prints a
# line only when free disk is under 100 GB, or when the cleanup removed something.
# Usage: watch.sh [SCRATCH_DIR]   (stop it with kill when the session ends)
DIR=$(cd "$(dirname "$0")" && pwd)
while true; do
  out=$(bash "$DIR/cleanup.sh" "$@" 2>&1)
  free_gb=$(df -g /System/Volumes/Data 2>/dev/null | awk 'NR==2{print $4}')
  if echo "$out" | grep -qE "^(removed|trimmed)" || [ "${free_gb:-999}" -lt 100 ]; then
    echo "$(date +%H:%M) $(echo "$out" | grep -E '^(removed|trimmed|cleanup:)' | tr '\n' ' ')"
  fi
  sleep 600
done

#!/bin/bash
# Keep generals-rust's disk use bounded: finished worktrees, build output and scratch.
#
# Usage: cleanup.sh [SCRATCH_DIR]
#   SCRATCH_DIR  this session's scratchpad (optional); its folders untouched for 12 hours go.
# Env:   KEEP_WORKTREE  a worktree name never to remove (the coordinator's own).
#        TARGET_CAP_GB  shared build folder size that triggers a trim (default 35).
#
# Touches only this repository's worktrees and build folders, and the given scratch dir.
# Never deletes anything a running process has open, and never another session's scratch.
REPO=$(git -C "$(dirname "$0")" rev-parse --path-format=absolute --git-common-dir 2>/dev/null)
REPO=${REPO%/.git}
[ -d "$REPO/crates" ] || { echo "cleanup: cannot find the repository"; exit 1; }
SCRATCH=${1:-}
CAP=${TARGET_CAP_GB:-35}
before=$(df -h /System/Volumes/Data 2>/dev/null | awk 'NR==2{print $4}')

# Paths that running build, game or script processes have open, or run in.
open=$(for p in $(pgrep -f "cargo|rustc|zh-sim|zh-app|lldb|GeneralsXZH|gen_games|crc_diff|obj_trace|rng_trace|heap_trace"); do
  lsof -p "$p" 2>/dev/null | awk '{print $NF}'
  lsof -a -p "$p" -d cwd -Fn 2>/dev/null | sed -n 's/^n//p'
done | sort -u)
in_use() { echo "$open" | grep -qF "$1"; }

# 1. Worker worktrees: remove when merged into integrate/load9 with nothing uncommitted
#    (the vendor link and build output aside) and no file changed for three hours: a
#    worker that has just started looks finished otherwise. Branches are kept.
cd "$REPO" || exit 1
for w in .claude/worktrees/agent-*; do
  [ -d "$w" ] || continue
  n=$(basename "$w"); [ "$n" = "${KEEP_WORKTREE:-}" ] && continue
  in_use "$REPO/$w" && continue
  [ -n "$(find "$w" -path "$w/target" -prune -o -path "$w/vendor" -prune -o -type f -mmin -180 -print -quit 2>/dev/null)" ] && continue
  dirty=$(git -C "$w" status --porcelain 2>/dev/null | grep -vE " (vendor|target/|tests/cpp_harness/target/)" | wc -l | tr -d ' ')
  br=$(git -C "$w" rev-parse --abbrev-ref HEAD 2>/dev/null)
  unmerged=$(git log --oneline "integrate/load9..$br" 2>/dev/null | wc -l | tr -d ' ')
  if [ "$dirty" = 0 ] && [ "$unmerged" = 0 ]; then
    git worktree unlock "$w" 2>/dev/null; git worktree remove --force "$w" && echo "removed worktree $n"
  else
    rm -rf "$w/target" "$w/tests/cpp_harness/target"
  fi
done
git worktree prune

# 2. Per-worker build folders (target-w-*, target-<id>) that nothing has open and nothing
#    has written for two hours.
for t in "$REPO"/target-*; do
  [ -d "$t" ] || continue
  case "$(basename "$t")" in target-shared|target-gate) continue;; esac
  in_use "$t" && continue
  [ -n "$(find "$t" -maxdepth 3 -mmin -120 -print -quit 2>/dev/null)" ] && continue
  rm -rf "$t" && echo "removed build folder $(basename "$t")"
done

# 3. Shared build folders: drop incremental state and debug output untouched for two
#    hours whenever a folder is over the cap and nothing has files open in it.
for TS in "$REPO/target-shared" "$REPO/target-gate"; do
  [ -d "$TS" ] || continue
  in_use "$TS" && continue
  # Nothing has a library open between two test binaries, so the open-file test alone let
  # a trim delete a merge gate's old rlibs mid-run (2026-12-05). Never trim while any cargo
  # or gate process runs.
  pgrep -q -f "gate_push.sh|cargo (test|build|check|run)" && continue
  gb=$(du -sg "$TS" 2>/dev/null | awk '{print $1}')
  if [ "${gb:-0}" -gt "$CAP" ]; then
    rm -rf "$TS/debug/incremental" "$TS/release/incremental"
    find "$TS/debug/deps" "$TS/debug/build" -mindepth 1 -maxdepth 1 -mmin +120 -exec rm -rf {} + 2>/dev/null
    echo "trimmed $(basename "$TS") from ${gb} GB to $(du -sg "$TS" | awk '{print $1}') GB"
  fi
done

# 4. This session's scratch: folders untouched for 12 hours and not in use.
if [ -n "$SCRATCH" ] && [ -d "$SCRATCH" ]; then
  find "$SCRATCH" -mindepth 1 -maxdepth 1 -type d -mmin +720 | while read -r d; do
    in_use "$d" || { rm -rf "$d" && echo "removed scratch $(basename "$d")"; }
  done
fi

after=$(df -h /System/Volumes/Data 2>/dev/null | awk 'NR==2{print $4}')
echo "cleanup: free $before -> $after; repository $(du -sh "$REPO" 2>/dev/null | awk '{print $1}')"

---
name: disk-hygiene
description: Keep generals-rust's disk use bounded. Use after every merge, when starting or ending a worker, when free disk drops, or when the owner mentions disk, space, cleanup or temp files. Removes finished worktrees, per-worker build folders, stale build output and old scratch, and runs a background disk watch.
---

# Disk hygiene for generals-rust

The owner wants no mess left behind and the project kept under about 80 GB in total
(repository, worktrees, build folders, `/tmp` scratch). Disk use has grown by about 12 GB
every half hour when nobody trims it.

## Rules

- **Run the cleanup after every merge, and when a worker finishes:**
  `bash .claude/skills/disk-hygiene/cleanup.sh <this session's scratchpad>`
  with `KEEP_WORKTREE=<the coordinator's own worktree name>` set.
- **Keep a background watch running** for the whole session:
  `bash .claude/skills/disk-hygiene/watch.sh <scratchpad> &`. It runs the cleanup every
  10 minutes and prints only when free disk falls under 100 GB.
- **Build folders:**
  - Workers share `target-shared`; the merge gate uses `target-gate`.
  - A worker that changes `zh_logic` gets its own `target-w-<task>` (cargo's hash ignores the checkout path, so a shared folder can serve another worktree's code), and the cleanup deletes it once it has been idle for two hours.
  - Never give a worktree its own `target/`.
- **Scratch:** delete triage and record dumps as soon as their results are committed. The stock engine's per-object dumps reached 144 GB once.
- **What it never touches:** another session's scratchpad, other repositories, Time Machine or snapshots. Run `lsof` first; the script skips anything a running process has open.
- **Worker briefs** say: delete your scratch dumps and your own build folder when done, and leave no background loops running.

## What the script does

1. Removes worker worktrees whose branch is merged into `integrate/load9`, that have nothing uncommitted but the `vendor` link and build output, and no file changed for three hours. Branches are kept.
2. Deletes per-worker build folders (`target-*` other than `target-shared` and `target-gate`) idle for two hours.
3. When a shared build folder is over `TARGET_CAP_GB` (35) and nothing has it open, drops its incremental state and debug output older than two hours.
4. Deletes the session's scratch folders untouched for 12 hours.
5. Prints free disk before and after.

# The merge gate

Every code push to `main` from the local coordinator goes through this gate. It ran outside the
repository, in the coordinator's worktree, so this page records it for whoever runs the
next push. It is a local check on the reference Mac. CI runs on Linux only and cannot run
it, because it needs retail data and `vendor/GeneralsX`.

## Tiers (since 2026-12-11)

Running every step on every push took about three hours, most of it the 300 generated games,
which a change outside the simulation, or one that only touches saving and loading, cannot
alter. The gate now runs what the change needs; the owner decided this on 2026-12-11.

| Change (files against `origin/main`) | Steps | About |
|---|---|---|
| Documents only (nothing under `crates/`, `tests/`, `scripts/`, `Cargo.*`, `clippy.toml`, `.github/`) | 1, then push | minutes |
| Code outside `zh_logic`, `zh_common`, `zh_assets` and `zh_sim` | 1 and 2 | 20 min |
| Simulation code | 1 to 5, step 4 only when the diff mentions saving or loading (`xfer`, `load_post_process`, `save_extra`, `load_game`, `save_game`, `exact_xfer`), step 5 on the next 50 of the 300 generated games | 1 to 1.5 h |
| `GATE_TIER=full` | every step, all 300 generated games | 3 h |

Run the full tier overnight, or before a milestone or a release, when the Mac is free. A rare
regression that only some generated games reach is then found by the next full run, not
before the push.

## What it runs, in order

1. **Script checks.** Every `python3 scripts/` line of `scripts/bootstrap_repo.sh`, which
   are the checks CI runs.
2. **Workspace tests.** `ZH_REQUIRE_RETAIL=1 cargo test --workspace --no-fail-fast --
   --test-threads=2`. With `ZH_REQUIRE_RETAIL=1`, a test that needs retail data fails when
   the data is missing instead of skipping. If any test fails, or a test binary crashes,
   the gate stops here. `GATE_SKIP_TESTS="name name"` skips tests by name, only for a
   named reason outside the change: on 2026-12-11 the two `lan_real_interface` tests,
   because a VPN was the Mac's default route and the Mac could not hear its own subnet
   broadcast.
3. **The 24 recorded games.** `ZH_LONG_CRC=1 ZH_LONG_CRC_JOBS=2 cargo test --release -p
   zh_logic --test golden_game_crc_long`. Every game must equal the reference CRC at every
   checkpoint, and no game may reach a hidden gap (see step 5). The gate also needs the
   test to pass, not only the 24 matching lines.
4. **Saves.** `ZH_GEN_SAVES_GATE=1 ZH_LONG_CRC_JOBS=2 cargo test --release -p zh_logic
   --test golden_game_crc_long generated_games_save_gate`. The generated games of
   `GATE_SAVE_GAMES` (26 since 2026-12-10, at least one for each kind of save defect
   found), saved at three checkpoints each. Each save must save again to the same blocks
   and play on matching, and neither the whole game nor a loaded one may reach a hidden
   gap. It takes about 25 minutes.
5. **Generated games.** `python3 tests/cpp_harness/gen_games.py compare --seed 1|2
   --only <games> --jobs 2`, on the next 50 games of a rotation through all 300 (seed 1,
   then seed 2), or all of them in the full tier. The table is compared with the baseline
   (`.gate/games_base_all.txt`). No game may first differ earlier than it did before. A
   row that says `gaps reached:` counts as worse than `match`: the game reached a hidden
   gap, meaning a re-entrant dispatch refused and not on the allow-list
   (`reentry_is_accounted` in `crates/zh_logic/src/sim/mod.rs`), or a seam stand-in.
6. **Push.** The gate runs `git push origin HEAD:main` only if every step of its tier
   passed and `HEAD` did not move while it ran. After a push, the games' rows replace
   their rows in the baseline, and the rotation moves on by 50 (`.gate/rotation`).

The gate's script, the baseline and the rotation are not in the repository. They live in the
coordinator's worktree, in `.gate/`. If that folder is lost, rebuild the script from this
page. The baseline needs no rebuilding while every game matches: since 2026-12-06 every row
is `match`, so a new table passes only if every row is `match` too.

## Before starting it

These catch most gate failures in minutes instead of hours:
- every `python3 scripts/` line of `bootstrap_repo.sh`;
- `cargo test --workspace --no-run`;
- `cargo test -p zh_logic --test world_data_mirrors`, because every new `SimWorld` field
  must be classified;
- `python3 scripts/check_retail_skips.py`;
- `python3 scripts/unported_inventory.py --check`, because removing a "not ported" comment
  leaves a stale inventory row;
- the clippy line of `bootstrap_repo.sh` (Gate V1 with types, `clippy.toml`).

## Rules while it runs

- **One game run at a time.** The machine lock `$TMPDIR/zh_game_frames.lock` serialises
  every whole-game run. Never set `ZH_GAMES_NO_LOCK`. Don't start long game batches
  elsewhere: they hold the lock and stall the gate.
- **Don't kill processes by name.** A `pkill` by name kills the gate's test binaries. A
  row that says `not run` means the run died. It is not a port difference: rerun it.
- **Memory.** Since the `zh_logic` suites are grouped into eight large test binaries, the
  gate's first build of them peaks higher: one took the Mac to 14% free. If other work is
  running, lower `CARGO_BUILD_JOBS` in the gate script.
- **Don't trim its build folder.** The disk cleanup (`.claude/skills/disk-hygiene/`)
  never trims a build folder while cargo or the gate runs.

## Comparing two tables

The comparison reads each `g<seed>_<n>` row. A row ending in `match` matches to the end.
A row with `frame N` first differs at frame N. Any other row, such as `not run` or
`gaps reached:`, counts as differing from the start. The comparison fails when any game
is earlier than in the baseline, or when the new table has fewer games.

```python
import re, sys

def load(path):
    out = {}
    for line in open(path):
        m = re.match(r"(g\d+_\d+)\s", line)
        if not m:
            continue
        if re.search(r"\bmatch\s*$", line):
            out[m.group(1)] = None  # matches to the end
        else:
            f = re.search(r"frame (\d+)", line)
            out[m.group(1)] = int(f.group(1)) if f else -1
    return out

base, new = load(sys.argv[1]), load(sys.argv[2])
inf = float("inf")
key = lambda v: inf if v is None else v
earlier = [g for g in sorted(new) if g in base and key(new[g]) < key(base[g])]
print(f"games: {sum(v is None for v in new.values())} of {len(new)} match")
print(f"earlier {earlier}")
sys.exit(1 if earlier or len(new) < len(base) else 0)
```

## The last run

The gate on 2026-12-07 ran the grouped `zh_logic` test binaries (`c893d31b`); the run
before it, the observation sink and the debug slot checks (`ba29d999`).
Every run since the fixes that count every refused call (`2afbe770`, 2026-12-06) has had
these results; that one was the first in which the recorded games and the save games fail
on a hidden gap:
- every script check and every workspace test passed (1,437 in the last run);
- all 24 recorded games matched, with no gap;
- all 17 save games passed, with no gap;
- seed 1 matched 200 of 200 and seed 2 matched 100 of 100, with no gap.

An earlier run found a stale inventory row in its script check. Run
`unported_inventory.py --check` before the gate.

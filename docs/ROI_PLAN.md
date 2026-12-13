# How the simulation is checked and finished

This page sets out how Stage 1, the bit-exact simulation, is checked, and when it counts as
done. It began on 2026-11-30 as the order of work. All five steps below are now built and in
daily use. Scripts cite them by number ("step 2 of `docs/ROI_PLAN.md`"). What is left to do is
in [STATUS.md](STATUS.md). The plan as first written is in the git history of this file.

**The rule: find with compute, fix with tokens.** Script and engine runs cost no tokens.
Spend tokens only on a difference that a run has already shown, never on searching for one by
reading C++.

## Step 1: generated games

`tests/cpp_harness/gen_games.py` chooses games from a seed:
- any of the multiplayer maps in `MapsZH.big`;
- 2 to 8 players;
- every faction and general;
- easy, medium and hard computer players.

Most games are computer-only, with the human slot an observer. The stock engine records each
game's CRC digests. `gen_games.py compare` runs the port against those digests and prints one
row per game. A row is either `match` or the frame where the game first differs.

**Now:** seed 1 (200 games) and seed 2 (100 games) both match over every game's whole length.

## Step 2: the first difference, down to the field

These scripts report a difference down to the field that caused it:
- `scripts/crc_diff.py` finds the first checkpoint that differs. It then names the section,
  object id, template, module and field, and groups failing games by that signature.
- `scripts/obj_trace.py` traces one object frame by frame.
- `scripts/rng_trace.py` is for a game whose `seed` section differs while every object matches.
- `scripts/heap_trace.py` follows the sleepy-update heap.

## Step 3: fix by signature, largest group first

- Give each worker one signature, its report, the failing games and the C++ function. Don't
  give it a list of gaps to explore.
- A worker that hasn't moved the game past the frame within its budget writes down what it
  found and stops. The coordinator then decides whether to try again.

## Step 4: saved games

`gen_games.py saves` runs `generated_games_save_and_continue` in
`crates/zh_logic/tests/golden_game_crc_long.rs`. For each game it does the following:
1. Save at 25, 50 and 75 percent of the game.
2. Load each save into a fresh game.
3. Save again and compare the blocks.
4. Play on to the end against the stock digests.

To diagnose a failing save:
- `ZH_GEN_SAVES_PROBE=a,b` saves at those frames and prints the first block that differs.
- `ZH_GEN_SAVES_DUMP` writes the saves and each object's record.

State that no C++ `xfer` writes, but that a loaded game needs, goes into the port's own save
chunks: `CHUNK_ZhExtra`, and the hidden AI state.

**Now:** all 300 generated games pass (seed 1: 200, seed 2: 100). The merge gate runs 26 of
them (`generated_games_save_gate`), at least one for each kind of defect found.

## Step 5: games with scripted human orders

Computer-only games can't exercise human orders such as building placement, special powers,
selection groups and garrisons. `tests/cpp_harness/gen_orders.py` writes those games instead:
1. A first stock run lists the objects and their ids.
2. The generator adds the human player's commands to the replay, using message shapes taken
   from real recordings.

No game window is used.

**Now:** all 24 scripted-order games match.

## When Stage 1 is done

| Condition | State |
|---|---|
| At least 200 generated games and every scripted-order game match over their whole length, run by `zh-sim` | Done: 300 of 300 generated, 24 of 24 scripted. |
| Saves at three checkpoints per game compare block by block, load, and play on matching | Done: 300 of 300 generated games. |
| Every game-state marker in [UNPORTED_INVENTORY.md](UNPORTED_INVENTORY.md) is ported or shown to be out of reach of every generated game, with campaign-only items named | Done (2026-12-13): none is reachable in skirmish; 12 are campaign-only and 23 out of reach. |

## Standing practice

- Run `mutate_check.py` over merged code when the machine is free. Spend tokens only on
  mutations that survive, in code that no game reaches.
- Regenerate the games' digests after any change to the reference build.
- Don't port inventory items that no game reaches; campaign-only items wait for campaign games.
- Don't record vectors for behaviour the games already check.

## Owner decisions

These were answered from 2026-11-30 to 2026-12-03 and still hold:
1. Engine runs may keep the Mac busy for hours. Since 2026-12-05 other agents record game
   footage on this Mac, so run only one memory-heavy task at a time.
2. Nobody records games by hand. Agents script the human orders instead (step 5).
3. `vendor/ref` is a read-only copy of the reference, made by `scripts/make_ref_copy.py`. In it
   `Source` becomes `src`, and nothing else changes, line numbers included. Search it from the
   shell, but cite the `vendor/GeneralsX` path.
4. External crates are allowed only where approved: `wgpu` and `fontdue` in `zh_render`, `winit` in `zh_app`, and `cpal` and `symphonia` in `zh_audio`. `wgpu` and `winit` were
   approved on 2026-12-02, and the other three on 2026-12-03. Every other crate stays
   dependency-free. Ask before adding any other crate.
5. macOS comes first: the client is built and verified on this Mac (Metal). Windows and Linux
   are a planned extension, deferred.
6. From 2026-12-03, speed comes before per-slice proof. Slices are larger, and unit tests and
   frame checks replace per-slice C++ oracles. The merge gate is the safety net
   ([MERGE_GATE.md](MERGE_GATE.md)).

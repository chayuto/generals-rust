# Finishing the port: the plan by return on tokens (2026-11-30)

This sets the order of work from `27cafc9` on. It replaces the ordering in
`FULL_PORT_PLAN.md` §4–5, `STAGE1_COMPLETION_PLAN.md` §4–5 and the old list in
`HANDOFF.md` "What to do next". Those documents keep the architecture, the history and
the detail of each slice.

**The rule: find with compute, fix with tokens.** Script and engine runs cost no tokens.
Spend tokens only on a difference that a run has already shown, never on searching for
one by reading C++.

## Where things stand

- `main` is `27cafc9`. 569 tests pass locally; the retail save, load and late-save tests
  pass.
- All 24 replay games match the stock engine's `GameLogic::getCRC` every 100 frames over
  their whole length. But they are 6 recordings and 18 variants of one recording, which
  is narrow coverage: 14 of about 60 retail multiplayer maps, random factions, mostly easy
  computer players and games of about 11,000 frames (6 minutes).
- `docs/UNPORTED_INVENTORY.md` lists 107 game-state markers and 47 not yet examined.
- Saved games: `defcon6` loaded at frame 9000 differs from its first frame, and loaded at
  frame 300 it differs after 124 frames. `load_game` refuses whole files. Debris object 519
  dies again after loading (`InactiveBody::xfer`, `PKT-175`).
- Several merged branches have no test of their own (`HANDOFF.md` lists them).

## Where the tokens went

Workers used 260k to 640k tokens each (`HANDOFF.md` "Cost seen"). The context of a long
worker is paid again on every turn, so the cost of one worker grows faster than its length.

| Work | Return |
|---|---|
| A replay that differs, then a fix that moves it further | Best. Each fix was proved by the game itself, and one fix often closed several games. |
| Focused C++ vectors for a module the replays reach | Good, but each harness costs a worker. |
| Ports found by reading the inventory, with no game that reaches them | Worst. Expensive to find, unproved when merged, and several merged without a test. |
| Workers that fought the `Source/` isolation check or ran past budget | Wasted. One small fix took about 300 tool calls against a budget of 90. |

Returns fell late in the run because the 24 games ran out of differences. Once all of them
matched, the only way left to find work was reading C++, which is the costliest way.

## Step 1: generate many more test games, at no token cost

`tests/cpp_harness/gen_game_start.py` already makes a game by swapping the options string of
`macos_2p_vanilla_map.rep` (`VARIANTS`). `gen_game_crc.py --long` records the stock engine's
CRC for each one. Extend it into a generator:

- Choose the games from a seed rather than a hand-written list: the 60 multiplayer maps in
  `MapsZH.big`, each of the 12 faction templates set explicitly instead of random (every
  general), easy, medium and hard players, and 2 to 8 players.
- Make most games computer-only: the human slot as observer (template `-2`, as the
  `observer` variant does), so the recorded human orders do not matter.
- Try making games longer by adding a later no-op command to the replay, so that hard
  players reach superweapons and general powers. Without that, games stay at 11,000 frames.
- Run the stock engine unattended overnight with `--jobs`. Commit digests only, one file per
  game, and the generator with a self-test.

Cost: about 100k to 200k tokens, once. Then every game is a test that cost nothing.

Built (2026-11-30, about 220k tokens): `tests/cpp_harness/gen_games.py` (`list`, `record`,
`compare`, `maps --check`; self-test `scripts/test_gen_games.py`). It picks from 61
multiplayer maps and all 12 factions, and moving the replay's last command later gives games
of up to 45,000 frames. Stock digests are one file per game in
`docs/golden_vectors/generated/`. The first batch, `--count 40 --seed 1`, took about 35
minutes on the stock engine. 3 games match and 37 differ, most first between frames 1,500
and 4,500 (`generated/RESULTS.txt`).

## Step 2: report the first difference down to the field

A script that, for a game that differs:

1. finds the first checkpoint that differs and narrows it to the frame;
2. names the section, object id, template, module and the byte offset in its transfer;
3. maps the offset to a field name (the port can record field names in a debug `Xfer` mode);
4. groups failing games by that signature (template, module, field), so that one fix can
   close many games.

It prints no more than 30 lines. `gen_game_crc.py --long <replay>` already leaves the stock
engine's per-object dumps. The work is the port side, the comparison and the grouping.

Cost: about 200k to 400k tokens, once. It should halve the reading each fix needs.

Built: `python3 scripts/crc_diff.py <replay>...` (self-test `scripts/test_crc_diff.py`). The
port side is `zh-sim --trace-crc DIR --trace-frame N`, built with `--features call-sites`:
under that feature every `Xfer` method is `#[track_caller]`, so the recording `Xfer` in
`game_crc.rs` knows the source line that made each transfer, and the script turns the line
into a module and field name. Without the feature nothing is compiled in. The first
differing frame is a checkpoint (every 100 frames), because the stock engine hashes only
there; the change arose in the 100 frames before it.

Per-frame trace: `python3 scripts/obj_trace.py <replay> --frames A:B [--objects 519,520]`
(self-test `scripts/test_obj_trace.py`) narrows that to the frame. Give it the checkpoint's
window (`8601:8700` for a difference at checkpoint 8700). It records the stock engine's
transfers of the chosen objects (all if none) at every frame of the window, by running
`gen_game_crc.py --window A:B` (lldb stops once a frame where `GameLogic::update` decides
whether a CRC is due, and `zh_dump_objects` in `gen_game_crc.cpp` writes them), and the
port's with `zh-sim --trace-crc DIR --trace-frame A:B --trace-objects IDS`. It prints the
first differing frame, the object, module and field with both values (a transform's
differing words by row and column), and the frame at which each other object first
differs. A 100-frame window takes about 30 seconds; `--no-stock` / `--no-port` reuse the
dumps in `<scratch>/{stock,port}/<replay>.win`.

Random draws: when only the `seed` section differs (every object's transfers agree), the
logic generator was called a different number of times or with other ranges. `python3
scripts/rng_trace.py <replay> --frames A:B` (self-test `scripts/test_rng_trace.py`) logs
every `GetGameLogicRandomValue[Real]` call of the window on both sides and prints the first
frame whose seed or draws differ, the index of the first differing draw, the caller on each
side and five draws of context. The stock side is `gen_game_crc.py --window A:B --rng`: lldb
breakpoints on the two functions record the range, the result (at the return address), the
`file`/`line` arguments and three frames of callers, and the engine's per-frame stop writes
`<scratch>/stock/<replay>.rng/f<frame>.rng`. The port side is `zh-sim --trace-crc DIR
--trace-frame A:B --trace-rng` (build with `--features call-sites`: the logic random
functions, `rng_logic_int`/`rng_logic_real`, `logic_random`, `find_position_around` and
`compute_approach_position` are `#[track_caller]`; a draw reports the outermost such caller,
so a draw named after a wrapper means the next function up needs the attribute). Draws are
those made between one frame's CRC point and the next, labelled with the frame they lead to;
a 100-frame window takes about 15 seconds. Draws are compared by range and result, not by
caller (C++ names functions, the port lines), so compare the callers of the draws just
before the difference by eye: a draw that matches in value may come from another call site.

## Step 3: fix by signature, largest group first

- Give each worker one signature, its report, the failing games and the C++ function. Do not
  give it a list of gaps to explore.
- Aim at 150k tokens. A worker that has not moved the game past the frame by then writes
  what it found and stops; the coordinator decides on a second attempt.
- Use the cheaper worker tier by default and the costliest one only for a second attempt or a
  difference that crosses modules. Set the tier on each worker explicitly, because a worker
  takes the coordinator's otherwise.
- Write a focused vector only where the game cannot say why, or for a save format.
- Merging is unchanged: local checks decide, CI is advisory (`AGENTS.md` §4.4).

The best signature turned out not to be the field but the unported code a game reaches just
before its first difference (`crc_diff.py` reports it): the field is usually a knock-on
effect, such as a unit's position. Group by that first, by field only for games that reach
no unported code.

Round 1 (2026-11-30, three workers in parallel, about 600k tokens in all): ported
`AssaultTransportAIUpdate`, `AnimationSteeringUpdate`, `WanderAIUpdate`, script actions
`TEAM_GARRISON_NEAREST_BUILDING`, `TEAM_INCREASE_PRIORITY` and `TEAM_DECREASE_PRIORITY`, and
the upgrade branch of `CommandButton::isValidToUseOn`. Joined, 8 of 40 games match (3
before), 15 differ later, none earlier, and the 24 corpus games still match
(`generated/RESULTS.txt`). Each worker went over the 150k target (170k to 250k), largely
waiting on the shared game lock and rerunning the 40 games.

Round 2 (2026-11-30, about 870k tokens): no unported code was the cause this time. The
script engine was never told of special powers triggered or upgrades completed, so the
skirmish scripts that wait on them never built demo traps and units; a destroyed team's
sequential scripts ran once more and made AI groups the stock engine never makes; the
rebuild hole masked the object for 16 players, not 15; the port drew random numbers for
EMP sparks that the headless stock engine, which has no particle systems, never draws.
Joined, 13 of 40 games match, 19 differ later, none earlier. A physics difference in
sliding debris (g1_002, g1_005) was traced to physics but not fixed: the stock engine hashes
only every 100 frames, so a cheap per-frame trace of chosen objects in the stock engine
should come before the next physics fix.

Round 3 (2026-12-01, about 1.4M tokens, three of them tracers): the per-frame object tracer
(`scripts/obj_trace.py`), the random-draw tracer (`scripts/rng_trace.py`) and the update-order
tracer (`scripts/heap_trace.py`) each pinned a difference to its frame and its cause on the
first try, where reading had failed. Fixes: `MobMemberSlavedUpdate`, `TEAM_WANDER`; pilots and
crates compare the controlling player, not the team; when a building being rebuilt dies, its
hole restarts and attackers transfer back to the hole (`Object::onDie`); `BaseRegenerateUpdate`
runs while underpowered (its disabled mask was missing, which shifted the update heap and so
the order of every later tie). Joined, 21 of 40 games match (13 before), none earlier. The
debris "physics" group was a knock-on effect: by frame, a building's health differed first.
Most workers still ran 130k-230k tokens; the machine ran out of memory with three workers, a
gate and the stock engine at once, so the limit is now two workers beside a gate.

Round 4 (2026-12-01, three workers, about 860k tokens): no game reached unported code first,
so each worker took a list of games, earliest first, and used the tracers to find the first
difference in time. Seven bugs in ported code: computer dozers build without judging the place
(only workers check); `hasCountermeasures` needs the upgrade active; the AI team queue loops
step over the first team after a restart, as the C++ iterator does; height above terrain is
measured from the object's layer (bridges); `GarrisonContain` station bones were a stub;
`OCLSpecialPower` started deliveries at the source, not the map edge; dropped payload missiles
were never fired. Joined, 26 of 40 games match (21 before), none earlier. Workers report
their own token use low: by the harness count they used 215k to 350k, against 150k.

Round 5 (2026-12-01, three workers, about 500k tokens, capped at about 100 tool calls each):
two fixes, each worth one worker's whole budget. `WeaponSet::isAbleToUseWeaponAgainstTarget`
calls the range check that does not hold back a quarter cell (moved seven games, three to a
match); `Pathfinder::updatePos` and `updateGoal` also mark the ground cells for an object at a
bridge end (the port passed "never"). Joined, 30 of 40 games match (26 before), none earlier.
Each remaining difference now takes one worker's budget to find, so the next lever is a tracer
for whatever the remaining games share, not more workers.

## Step 4: saved games from the same games

The stock engine saves at three checkpoints in each generated game (the `SaveGame.json`
path does this for frame 300). The port compares the file block by block, then loads the
stock file and plays on beside the stock engine. Group and fix by signature as in step 3.
This is how the open load defects and `load_game`'s refusals get closed.

## Step 5: games with scripted human orders

Computer-only games cannot exercise human orders: building placement, special powers chosen
by a player, selection groups, garrisons ordered by hand. The owner will not record games
(2026-11-30), so the generator writes them: a first run of the stock engine lists the
objects and their ids, then the generator adds the human player's commands to the replay
(build, attack, garrison, special power, group), with the message shapes taken from the six
real recordings. No game window is used. Check that each scripted game runs to its end and that its
orders took effect (the object list changes as ordered). 8 to 12 such scripts, each run
over several maps and seeds, close Gate 0's corpus item.

Built (2026-12-04): `tests/cpp_harness/gen_orders.py` (`list`, `record`, `compare`,
`effects`; self-test `scripts/test_gen_orders.py`). Game `i` of a seed plays script
`i mod 10` (`build`, `train`, `infantry`, `garrison`, `attack_move`, `attack_object`,
`power`, `groups`, `sell`, `combined`), the human a faction dealt from a deck, on a map
dealt from the 61, against one to three easy or medium computers. A stock start dump
(`gen_game_start.cpp`, `ZH_DUMP_ORDERS=1`) lists the human's objects, command buttons,
special powers, what its structures train and the garrisonable buildings; the first
orders go in, a stock run to frame 2700 (`gen_game_crc.cpp`, `ZH_WHO=only`: owners and
holders, no hashing) finds the new barracks, power plant and workers, the second orders
go in, a run to 4500 finds the trained infantry, and the last orders go in. The record
run adds `ZH_WHO=1` rows, from which `effects` checks each order (structure built, units
trained, at the rally point, inside the building, closer to the target, power's objects
made, group at its goal, structure sold). The orders use the corpus's message shapes,
and the replay keeps the base replay's camera and CRC messages but not its human orders.
Files are `docs/golden_vectors/generated_orders/<game>.json`: the rows, the orders and
the effects, so `compare` rebuilds the replay with no stock run (`ZH_GEN_DIR`,
`ZH_GEN_REPLAYS` in `golden_game_crc_long.rs`). China, GLA and the toxin and demolition
generals start with no power a rank 1 player can use, so the `power` and `combined`
scripts deal from the other eight factions. A game takes about 70 seconds of stock time.
The first batch, `--count 24 --seed 1` (`generated_orders/RESULTS.txt`), took about 30
minutes of stock time in pieces of six. Of the orders, 63 of 70 took effect. Seven did not.
Two `garrison` games had no civilian building on the map. Two `garrison` orders into a
`QuonsetHut01` and a `WoodTower` were never obeyed. One `build` order lost a superweapon
general's barracks: the dozer found the spot illegal to build on and made nothing. The probe
now follows a `build` too and moves a missing barracks to the next of `BARRACKS_SPOTS`;
o1_020 was re-recorded with it (barracks built at 2200). A squad that never entered its building is
walked to it first and told to enter 1200 frames later (`Plan.walk_to_garrison`: a building
in the shroud refuses a player's enter order); re-recorded, o1_023's squad enters the
`QuonsetHut01` at 5900, while o1_019's walked squad still never enters the `WoodTower`. The spy drone and two emergency repairs made no new object, so their
effect is unconfirmed. On the port, 19 games matched to the end at first. The other five
(o1_003 from frame 6500, o1_020 7700, o1_014 8100, o1_009 9200, o1_010 10400) had one
cause: the replays' retail-shaped `MSG_ENABLE_RETALIATION_MODE` (player index, flag), read
by the non-retail dispatch as a `boolean`, stores the byte 2, which the reference build
takes as off (it tests the byte against 1). The port took it as on, so the human's idle
units retaliated. All 24 games now match.

## When Stage 1 is done

- At least 200 generated games and every scripted-order game match the stock CRC over their
  whole length, run by `zh-sim`.
- Saves at three checkpoints per game compare block by block, load, and play on matching.
  Tool (2026-12-04): `python3 tests/cpp_harness/gen_games.py saves --count 200 --seed 1 --jobs 2
  [--only a,b] [--log FILE]` runs `generated_games_save_and_continue` of
  `crates/zh_logic/tests/golden_game_crc_long.rs`: save at 25, 50 and 75 percent of the game
  (down to 100 frames), load into a fresh game, save again and compare block by block, play to
  the end against the stock digests. `ZH_GAMES_NO_LOCK=1` skips the machine lock. Fixed by it:
  the next team and prototype ids (lowered by `TeamFactory::loadPostProcess`) and the victory
  conditions' defeated players (a loaded game revealed the map to a defeated player twice) are
  now kept in `CHUNK_ZhExtra` (versions 8 and 9). The byte comparison puts back the script
  fade first (the reference's load starts a fade); an exact load keeps the file's upgrade
  order itself. 2026-12-05: `CHUNK_ZhExtra` version 10 holds the player and AI player members
  no `xfer` writes (attacked frame, retaliation mode, enemy check frame and current enemy,
  supply source check, repair dozer origin), the frame an object was last made or destroyed
  (the counting conditions' cache key), each team prototype's copy of its production
  condition, and version 11 each object's cached heights above the ground (valid ones outlive
  a building lowering the ground). The hidden AI state (version 6) adds `m_guardMode` and a
  dozer's idle state, and version 7 the attack-move state's command source (it gives that
  source back after an auto-acquired attack; a load left it from the player, so a loaded AI
  unit stopped obeying its group); the guard and retaliate machines (version 2) their exit
  conditions. A
  load copies each AI's last command source to the object, which other modules read.
  `ZH_GEN_SAVES_PROBE=a,b` saves both games at those frames and prints the first differing
  block; with `ZH_GEN_SAVES_DUMP` it writes the saves and each object's record. A load gives each
  weapon the template its saved name finds (`Weapon::xfer`; a weapon the new object was made
  with kept its plain template, so an upgraded Dragon Tank fired plain flames after a load),
  and an exact load keeps each propaganda tower's list in the file's order. The six saves of
  g1_001 (4500, 9000, 13500) and g1_002 (2700, 5500, 8200) now play on to their ends matching. A load gives the object's
  copy of its layer to the height cache (a unit on a bridge measured its height from the
  ground), and an exact load puts each unit's pathfinder goal back on its saved destination
  layer. 2026-12-05 (later): a save writes each team's `m_currentWaypoint` from the sim's
  copy and a load gives it back (a team on a path as a team went idle); a load runs
  `TurretAI::loadPostProcess` and copies the AI's locomotor set to the object; an exact
  load keeps the saved object id counter and runs the destroy list before the teams get
  their order back (an Avenger's constructor turret, destroyed again by the load, stayed
  listed and raised the counter). The hidden AI state keeps the guard, retaliate and
  tunnel guard return states' moves (their `xfer` saves only a scan time) and a jet's
  pause before takeoff (`m_canTurnInPlace`, its timer flags). `CHUNK_ZhExtra` version 12
  holds the sequential scripts queued behind each head (`ScriptEngine::xfer` saves heads
  only, so a looping team script ended), 13 each horde member's refresh frame and true
  membership, 14 the integers of the script conditions' parameters (the next frame
  `evaluateSkirmishSpecialPowerIsReady` asks again). All three saves of g1_001, g1_002,
  g1_004, g1_005, g1_007 and g1_028 now play on to their ends matching.
  Gate: `ZH_GEN_SAVES_GATE=1 ZH_LONG_CRC_JOBS=1 cargo test --release -p zh_logic --test
  golden_game_crc_long generated_games_save_gate -- --nocapture` saves those six games
  (`GATE_SAVE_GAMES`) at their three checkpoints and fails on any save that differs after
  a load or plays on differently; without the variable it is skipped.
- Every game-state marker in the inventory is ported or shown to be out of reach of every
  generated game, with campaign-only items named.

## Unattended runs

- `mutate_check.py` over every merged slice, overnight. Spend tokens only on survivors in
  code the games do not reach.
- Regenerate the games' digests after any change to the reference build.

## Stop doing

- Porting inventory items that no game reaches. Campaign items wait for campaign games.
- Recording vectors for behaviour the games already check.
- Long coordinator sessions: one batch per session, with state in `HANDOFF.md`.
- A GitHub comment per slice: one batched update per milestone.

## Stages 2 to 6: most of the remaining cost

C++ code lines are from `FULL_PORT_PLAN.md` §2. At the rate seen so far, roughly 300 to 450
tokens per C++ line ported, the client is about three quarters of what remains.

| Stage | Size | Free check | Order and levers |
|---|---|---|---|
| 2. Assets and client INI | small | parse every retail archive, 0 errors | Run beside Stage 1 when a slot is free, cheaper tier. |
| 6. Network | about 20,700 lines (LAN and lockstep) | Rust against Rust under loss, and the game CRC | After Stage 1. |
| 3–5. Renderer, interface, audio, video | `GameClient` about 88,600 lines; the device layer is rewritten, not translated | screenshots against the stock engine at the same replay frame | Build a thin path first: a replay viewer with terrain and plain shapes, then models. After that, each slice is checked by watching a replay instead of a hand-built harness. Needs decision #12 (client crates) before `R2`. |

## Owner decisions (answered 2026-11-30)

1. Overnight engine runs for steps 1 and 4 may keep the Mac busy for hours: yes.
2. Record games by hand: no. Agents script the human orders instead (step 5).
3. A read-only copy of the reference without `Source/` in its paths: yes. It is
   `vendor/ref`, made by `scripts/make_ref_copy.py`; `Source` becomes `src`, and
   everything else, line numbers included, is unchanged. Search it from the shell; cite the
   `vendor/GeneralsX` path.
4. Client crates (decision #12): they wait until Stage 3.
5. (2026-12-01) Tokens move to porting new code: one capped worker keeps fixing the generated games that differ earliest; the rest port the client, zero-crate slices first (`A2` client INI, then `A1`, `A3`, `R1`). Reason: about 5M tokens of fixing since 2026-11-30 ported 646 C++ lines while 305k remain, and each fix now costs a worker's whole budget.
6. (2026-12-02) `wgpu` and `winit` are approved for the renderer and window (`zh_render`, `zh_app`); every other crate stays dependency-free, and audio and font crates are asked for later.
7. (2026-12-02) macOS first: the client is built and verified on this Mac (Metal). Windows and Linux are a planned extension, deferred.
8. (2026-12-03) `fontdue`, `cpal` and `symphonia` are approved for text and sound, in `zh_render` and `zh_app` only.
9. (2026-12-03) Final stretch: speed over per-slice proof. Up to three workers, larger slices, unit tests and frame checks instead of per-slice C++ oracles; the merge gate (workspace tests, the 24 corpus games, and the 200 generated games when the simulation changes) stays the safety net. Fixing generated-game differences is paused for new code.

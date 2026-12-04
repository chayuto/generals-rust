# What has no port

Everything the sources say is not ported, so that it is ported on purpose and not when
a replay or a map first hits it.

`python3 scripts/unported_inventory.py --check` fails when a marker under `crates/*/src`
is missing from the index at the end, or is listed and gone. After adding, rewording or
removing a marker run `--write` and give each `unclassified` line a class: `state` (the
logic CRC or a save holds the effect), `client`, `not-needed` (compiled out, a test
stand-in, a stale or descriptive remark) or `unknown` (not examined).

## Game-state gaps, ranked

Ranked by likely effect on a skirmish or campaign game. Uses are retail script uses
(`SCRIPT_USAGE_COUNTS.json`; its ported flags are stale, so ported types were taken from
`PORTED_ACTIONS` and `PORTED_CONDITIONS`). The ranking is a judgement, not a measurement.

| # | Gap | C++ | Reach |
|---|---|---|---|
| 1 | Ported (`sell_list.rs`, the replays, and `golden_script_team_transfer.rs` for the sale a skirmish computer player makes of a faction building it captures): selling a structure, the sell list and its save bytes, `PLAYER_SELL_EVERYTHING`. Not exercised: production refunds, containers, parked units, mines, a saved game with a sale under way | `BuildAssistant::sellObject`, `Object::onCapture` | captures by computer players |
| 2 | Behaviours with module data only | `AssaultTransportAIUpdate`. `MobMemberSlavedUpdate` is ported (unit tests in the module; the Angry Mob games of `gen_games.py`; its `DEBUG_ASSERTCRASH` and colour tint are left out). `DeployStyleAIUpdate` is ported (`golden_s18_deploy_style.rs`); its saved module loads (no saved file with a deployer has checked it); not exercised by its vectors: the sounds, the drawable frame of manual animations, a `retail-crc` build, a deployer under construction, the Nuke Cannon's own retail data | Troop Crawler, Angry Mob |
| 3 | The Chinook combat drop (`DO_COMBAT_DROP` fails on entering; it needs the `RopeStart` and `RopeEnd` bones and the ropes, saved with drawable ids) | `ChinookCombatDropState`. The rappel state it orders is ported (`rappel.rs`, `golden_s11_container_states.rs`); not ported: the score and experience for the enemies killed inside (`scoreTheKill`; the vectors' sides are not playable, so nothing held it); not exercised: bridges, stealthed enemies inside, garrison and tunnel targets, loading a save. Get-repaired needs no state: no machine defines `AI_GET_REPAIRED` or `AI_COMBATDROP`, and the order docks (`privateGetRepaired`; jets and Chinooks have their own). Guard-retaliate is ported (`S18_RetaliateStates.json`); its enter and hijack paths still reach the seams. Killing loaded holders is held by the rappel and wreck scenes (a rider thrown out of a dead transport now ignores it as an obstacle) | Chinook drops |
| 4 | Ported (`golden_script_reinforce.rs`): reinforcements by script. Not exercised by its vectors: sloped ground, team create actions, a rider the parachute refuses, anything after the frame of the action (the flight, the drop, the unloading) | `ScriptActions::doCreateReinforcements` | `CREATE_REINFORCEMENT_TEAM` 842 |
| 5 | Attack priority set on a team | `AIUpdateInterface::setAttackInfo`. Skipped only for `AssaultTransport` and `Wander` AI, which have module data and no module (items 2 and 12), so porting those classes closes this (`RailedTransport` is ported, in `railed_transport_ai_update.rs`; `DeployStyle` takes it: `golden_s18_deploy_style.rs` holds the saved name and the targets that follow) | `TEAM_APPLY_ATTACK_PRIORITY_SET` 744 |
| 6 | Ported (`golden_script_kill.rs`): removing and killing by script. Not exercised by its vectors: a default team emptying its containers, beacons | `Team::deleteTeam`, `Team::killTeam`, `Object::kill` | `TEAM_DELETE` 697, `NAMED_KILL` 335, `TEAM_KILL` 26 |
| 7 | Partly ported (`golden_script_named_orders.rs`): command buttons pressed by script on a unit or team, alone, on a named object or at a waypoint, and a named unit's special power at a waypoint or object. Also ported: a button along a waypoint path, part of a team, the `doTeamUseCommandButtonOn...` searches and the most valuable object. Left: `canDoSpecialPowerAtLocation` (a button with a position option only), reported as missing where a search or a partial team asks it; a dozer button at a position (reported as missing); a path power hands the module no waypoint, so an update module that follows the path (particle cannon) does not. `TEAM_ALL_USE_COMMANDBUTTON_ON_NAMED` reads a third parameter its reference template does not declare; the vectors add one as a map would carry it. Not exercised by the vectors: equal distances or build costs, a button source off the map, a reskinned template, upgrade buttons in a search, where a fired power lands (only its recharge is seen), control bar overrides, team override relationships (the lookup itself is held by item 9) | `Object::doCommandButton*`, `ScriptActions` | ported 449, 288, 137, 49, 16, 16, 13 |
| 8 | Ported (`golden_script_team_transfer.rs`): giving a team to another player. Not exercised by its vectors: shroud, containers that kick riders out on capture, a team transferred in a game built with `retail-crc` | `doTransferTeamToPlayer`, `Object::onCapture` | `TEAM_TRANSFER_TO_PLAYER` 201 |
| 9 | Partly ported (`golden_script_relations.rs`): the seven override relation actions, and `Object`, `Team` and `Player::getRelationship` reading the overrides. The science actions `PLAYER_SCIENCE_AVAILABILITY` and `PLAYER_PURCHASE_SCIENCE` are ported too (`golden_script_science.rs`); a science name no code has used is skipped here, where the reference keeps a key for it. Which `getRelationship` is asked by the stealth filter (targeting and the command button hunt, disguise included) and the booby trap is held by `golden_relation_filters.rs`. `canGarrison` and `canPlayerGarrison` ask the player about the target's own team (`golden_garrison_relations.rs`; no game code calls them yet). `TransportContain::onCapture` reads the old player's entry for the new player's default team and then its player entries, as the reference does (read, no vector). The other calls found in the packets ask at the same level here. Left: the other places that read `m_playerRelations` directly (`SimWorld::player_relation`), which do not see `Player::setTeamRelationship`, and the calls in reference files that have no packet (not checked). Not exercised by its vectors: an undetected defector, a saved game with overrides | `Player::setTeamRelationship`, `Team::setOverride*` | 179, 116, 66, 65 |
| 10 | Ported (`golden_script_shroud.rs`): the eight script reveal and shroud actions. Not done: in a `retail-crc` build a reveal or shroud of a waypoint for the human players is counted as missing, because the reference ANDs an uninitialised player mask. Not exercised by its vectors: objects looking on the same cells, a saved game; the per-object shroud status is not invalidated when a cell changes (see `partition_shroud.rs`) | `ScriptActions::doRevealMap*`, `doShroudMap*`, `ScriptEngine::doNamedMapReveal` | `MAP_REVEAL_PERMANENTLY_AT_WAYPOINT` 159, `MAP_REVEAL_ALL_PERM` 100 |
| 11 | Ported (`golden_player_update.rs`, `golden_player_holdings.rs`): `Player::update` (the end of a power sabotage, the academy statistics poll, the local player's retaliation mode message, the income bucket) and `onPowerBrownOutChange` (radar and `POWERED` objects). Left: the academy records of a unit entering a tunnel network, a garrisoned building, a guard order, salvage, a sniped vehicle, a mine laid and the selection and control group messages (found by searching the port for their callers), and the dozer command set's supply center cost; the statistics are neither saved nor in a CRC, only the advice after a game reads them. Not exercised by its vectors: an academy record of a mine or a sniped vehicle, a game without a replay | `AcademyStats::record*`, `findDozerCommandSet` | the advice screen only |
| 12 | Ported (`wander_steering_update.rs`): `WanderAIUpdate` (two logic draws, then the move, then `AIUpdateInterface::update`; its `RETAIL_COMPATIBLE_CRC` offsets are behind `retail-crc`) and `AnimationSteeringUpdate` (the turn animation states; nothing saved beyond the version and the update header). Not exercised by the guards: the move the wanderer's draw leads to on retail locomotors, and a drawable's turn animations on retail art. `WaveGuideUpdate`, `RailedTransportAIUpdate` and `RailedTransportDockUpdate` are ported as before (unit tests in the modules; `canDockAt` takes vehicles and infantry at the dock). Not exercised: a full run on retail art, the unload walk to the `DOCKWAITING07` bone (skipped where the art has none; the reference moves to an uninitialised point), and a saved game with a train | `WanderAIUpdate`, `AnimationSteeringUpdate` | particular maps and models |
| 13 | Smaller script stubs. Ported: `aiGuardPosition` of a named unit or one that guards for a count of frames (`object_ai_guard_here`), `createCraterInTerrain` and the pathfind map entry of a blast crater a script places (`place_object`), `Player::createAi`, `deleteAi`, `AIPlayer::setAIDifficulty` for a script that makes a player a computer player (the frame runs its `update`), `setReceivingDifficultyBonus` (`doEnableOrDisableObjectDifficultyBonuses`), `setCustomIndicatorColor` (`NAMED_CUSTOM_COLOR` 491, and the colour a transferred name carries; `script_custom_color.rs`), `TEAM_FACE_NAMED`, `UNIT_MOVE_TOWARDS_NEAREST_OBJECT_TYPE`, `RESUME_SUPPLY_TRUCKING`, `DELETE_ALL_UNMANNED`, `SET_CAVE_INDEX` and `TEAM_AFFECT_OBJECT_PANEL_FLAGS` (`golden_script_kill.rs` holds the face and unmanned guards; no vector covers the others: the reference harness never ran them). Left: `WATER_CHANGE_HEIGHT_OVER_TIME` (4; `TerrainLogic::changeWaterHeightOverTime` is ported but the frame loop never runs the terrain's update, so the water would not move), the interface-only `HIDE_COUNTER`, `HIDE_COUNTDOWN_TIMER`, `CAMEO_FLASH`, `TEAM_FLASH_WHITE`, `SET_INFANTRY_LIGHTING_OVERRIDE`, and `SKIRMISH_WAIT_FOR_COMMANDBUTTON_AVAILABLE_ALL` | campaign maps |
| 14 | Ported (`load_logic.rs` unit test `object_field_tests`): what `Object::xfer` saves of these: `m_indicatorColor`, `m_singleUseCommandUsed` (nothing in the reference sets it) and `m_originalTeamName` (kept as an override only when a save names a team other than the object's own; `setTemporaryTeam`, the brainwash of `PropagandaCenterBehavior`, has no port, so no game makes one). Not exercised: a saved game from the reference with a coloured object or a brainwashed unit; the client does not read the colour yet | saved games |
| 15 | Ported (`golden_garrison_fire_points.rs`, `garrison_fire_sim.rs`): garrison fire points, loaded from the `FIREPOINT` bones per damage state, asked by weapon choice and the attack aim. Left: the `STATION` bones of a non-enclosing garrison. Not exercised by its vectors: retail art (the vectors give both sides the same bones), and a target that only a fire point reaches, which the port's approach test refuses first (not checked against the reference) | `GarrisonContain::loadGarrisonPoints`, `loadStationGarrisonPoints`, `attemptBestFirePointPosition` | any game with garrisoned buildings |

Conditions with no port that retail maps use (2 types, 24 uses):
`CAMERA_MOVEMENT_FINISHED` 14 (`TheTacticalView->isCameraMovementFinished()`) and
`NAMED_SELECTED` 10 (the local player's selection; false in a multiplayer session). Both
read client state that scripts act on, so they are not client-only. They rank beside
item 7: campaign progress depends on them.

The discovered and sighted conditions (`NAMED_DISCOVERED` 121, `TYPE_SIGHTED` 81,
`TEAM_DISCOVERED` 20, `ENEMY_SIGHTED` 18) are ported (`golden_script_sighted.rs`). Not
exercised by its vectors: a team of several instances, a saved game, an alliance value
other than the three, a condition saved without its player. The port asks the cells
afresh and keeps no per-object shroud status, so the reference's side effects of asking
(the status remembered for a player and "ever seen") are not made.

The attacker, object status, container, completed waypoint path, garrison and destroyed
buildings conditions are ported (`golden_script_conditions.rs`). Not exercised by its
vectors: a team of several instances, an object without a body, damage that destroys,
an AI other than `AIUpdateInterface` (its completed waypoint is tallied as missing), a
waypoint reached by moving (the vectors set it), a saved game (the port does not save the
transport statuses of `UNIT_EMPTIED`; whether the reference does was not checked).

Actions with no port: 147 types, 11261 uses. Most uses are camera, sound and interface.

## Retail module usage

`cargo test -p zh_app --test retail_module_usage -- --nocapture` loads the retail
`ThingTemplate`s and lists each behavior module with no create function, with the
number of templates that list it. Result: 2115 templates, 183 distinct behavior
modules, none without a port. `WaveGuideUpdate` (the flood wave of the GLA dam mission) is
the last one: it ports with `aiFollowWaypointPath` and `setPathExtraDistance` on another
object's AI (`SimApi::ai_follow_waypoint_path`, `ai_set_path_extra_distance`) and
`TerrainLogic::deleteBridge` (`SimApi::delete_bridge`: the bridge leaves the list, its
pathfind layer closes and its object is destroyed, which takes the towers). Its particles,
sounds, water velocity and shore effects are said to `ClientSink::on_wave_guide` and not
drawn; the saved particle system ids of the wave front are 0. Unit tests:
`crates/zh_logic/tests/wave_guide_sim.rs`. What remains in the `state` list is script
seams, saved-game parts and descriptions, ranked above.

Team create actions at game start (`TeamExecutesActionsOnCreate`, `MD_GLA05`) are
ported: the singleton teams of `PlayerList::newGame` queue their script and the start
runs it before `ScriptEngine::newMap`, as the reference does; teams that the map's
objects make run theirs after the objects are placed (the reference runs them as each is
made). Not exercised: what the script of `MD_GLA05` does before the map has objects.

## What the check cannot see

- A default method of a seam trait that nothing overrides (`NoAiSeams` is what a game
  runs with).
- An empty method body with no remark, as several in `script_world.rs`.
- A script type missing from `PORTED_ACTIONS` or `PORTED_CONDITIONS`.
- A function that was never written and that no remark mentions.

## Marker index

<!-- index:begin -->

### `crates/zh_app/src/app.rs`

- client: comment: The scripts' calls into the client (the camera, the input lock); `None` for a stand-in.
- not-needed: comment: The simulation, for the client to read; `None` for a stand-in.

### `crates/zh_app/src/campaign_menus.rs`

- client: comment: The objective lines in the game text's words (empty lines left out).

### `crates/zh_app/src/control_bar_ui.rs`

- client: comment: A push button never does: its image draw function draws nothing without an image, and the images of the command buttons come from the control bar's co

### `crates/zh_app/src/host.rs`

- client: comment: The selection can shoot at an enemy it can see (`CanAttackResult` of the weapon sets is not ported to the client side yet): any enemy, with at least o

### `crates/zh_app/src/input_chain.rs`

- client: comment: Left out: the window translator (10), which the app replaces with its own control bar routing (`App::input`).

### `crates/zh_app/src/program.rs`

- client: comment: The challenge has its own load screen (not ported): straight to the match.

### `crates/zh_app/src/script_ui.rs`

- client: comment: A tether (`CAMERA_TETHER_NAMED`, `doCameraTetherNamed`) keeps the view on the unit each frame until `CAMERA_STOP_TETHER_NAMED`; the `play` slack of th
- client: comment: Each ignored action is still taken as handled, so it is not reported as unported.
- client: comment: The path's first waypoint stands in for the whole path.

### `crates/zh_app/src/shell_menus.rs`

- client: comment: The button flash style that shows each button of a panel is not ported either.
- client: comment: The flash styles of the groups hide a panel they run backwards over, and the styles that are not ported move nothing, so the end state is made here on

### `crates/zh_app/src/sound.rs`

- not-needed: comment: The first object with a select voice and its owner, for a script that stands in for a click.

### `crates/zh_app/src/view.rs`

- client: comment: Not ported here: the scripted camera (waypoint paths, shake, letterbox, `useRealZoomCam`), the camera area constraints and the clip above the terrain.

### `crates/zh_app/src/window.rs`

- client: comment: Left out: the cursor image, fullscreen and the window's options, a pause when the window loses focus, and text input.

### `crates/zh_assets/src/model.rs`

- not-needed: comment: Past the end of LOD 0 it reads out of bounds; the sub-object's bone stands in.
- not-needed: comment: `exists` says whether the asset manager can create a sub-object; missing ones are left out, as in the engine.

### `crates/zh_audio/src/mixer.rs`

- not-needed: comment: This stands in for the Miles Sound System's digital driver (`AIL_open_digital_driver`, the 2D and 3D sample pools of `MilesAudioManager::initSamplePoo

### `crates/zh_client_core/src/camera.rs`

- client: comment: Terrain-height picking (`screenToTerrain`) is not here: it needs the height map of the terrain reader and a ray march.

### `crates/zh_client_core/src/command_xlat.rs`

- client: comment: Not ported (the host seam): the arguments of `issueSpecialPowerCommand`, `issueFireWeaponCommand` and `issueCombatDropCommand` ([`CommandHost::issue_g

### `crates/zh_client_core/src/control_bar.rs`

- client: comment: Not ported here: the purchase-science window, the special power shortcut bar, the observer info and list contents, the control bar schemes and the too
- not-needed: comment: The windows are not here: the bar keeps, for each of the 18 command slots, what the C++ does to the window (hidden, enabled, not-ready and always-colo

### `crates/zh_client_core/src/derived_draw.rs`

- not-needed: comment: The state the draw modules derived from `W3DModelDraw` compute each frame, with the rendering left out: tread scrolling (`W3DTankDraw`, also what `W3D

### `crates/zh_client_core/src/frame_scene.rs`

- client: comment: Stand-in for a box without a model: a multiplicative blob the size of its footprint, under the decal pipeline.
- client: comment: The layers: the terrain (not here, it is the mesh), the roads (`W3DRoadBuffer`), the decal shadows (`W3DProjectedShadowManager`), the objects' models

### `crates/zh_client_core/src/fx_nuggets.rs`

- client: comment: * `RayEffectFXNugget` and `FXListAtBonePosFXNugget` need an object's bones and the ray effect system and are not here.

### `crates/zh_client_core/src/gadget.rs`

- client: comment: Left out: drawing, fonts and the audio (a click asks the host to play `GUIClick`), the tooltips, and the IME.

### `crates/zh_client_core/src/gadget_list.rs`

- client: comment: Left out: drawing, the audio (the host is asked for `GUIComboBoxClick` and `GUIClick`), images in a cell beyond keeping their handle, the text colour

### `crates/zh_client_core/src/in_game_ui.rs`

- client: comment: Not ported here: drawing (the text is a string and a colour, the display strings are `zh_render` work), the mouse-over and command hint trees that pic

### `crates/zh_client_core/src/input.rs`

- client: comment: Left out: the cursor, tooltip, capture and drawing parts of `Mouse`, which do not touch the message stream, and the non-US key name tables of `initKey

### `crates/zh_client_core/src/look_at.rs`

- not-needed: comment: Reference: `vendor/GeneralsX/Core/GameEngine/Source/GameClient/MessageStream/LookAtXlat.cpp` (Release build: the `RTS_DEBUG` pitch, field-of-view and

### `crates/zh_client_core/src/particle_sys.rs`

- client: comment: Not ported: `crc`/`xfer`/`loadPostProcess` (save games), `preloadAssets`, the smudge pass and the per-frame `drawSystems` caller (`TheFramePacer`); a

### `crates/zh_client_core/src/roads.rs`

- client: comment: Not ported (the pieces are left as plain overlapping strips): `insertTeeIntersections` and the `loadTee`, `loadY`, `loadH` and four way pieces, `inser

### `crates/zh_client_core/src/roads/junction.rs`

- client: comment: Not ported: `adjustStacking` (the stacking order of road types when they join: the layers are drawn in type id order) and the dynamic light pass.

### `crates/zh_client_core/src/scorch.rs`

- client: comment: Not ported: the static list of scorches the map's scripts add (no deduplication) and the vertex and index buffer budget (`MAX_SCORCH_VERTEX`).

### `crates/zh_client_core/src/shadow.rs`

- client: comment: Not ported: volume shadows (`W3DVolumetricShadow`), projected shadows (`W3DProjectedShadow` render-to-texture and the sun-direction projection), decal

### `crates/zh_client_core/src/shadow_volume.rs`

- client: comment: Not ported: the neighbour test of `buildPolygonNeighbors` drops edges between polygons whose normals are opposite (a fold), vertices are welded by pos

### `crates/zh_client_core/src/shroud.rs`

- client: comment: Not ported: `DO_FOG_INTERPOLATION` is undefined in the reference, so cells change at once, and the debug-only `m_fogOfWarOn` 4-4-4-4 format is not bui

### `crates/zh_client_core/src/tracer.rs`

- client: comment: Not ported: the tracer's `ThingTemplate` (it is always the plain line), `BoneName`, and the shroud test of a drawable.

### `crates/zh_client_core/src/transitions.rs`

- client: comment: A style whose behaviour is not ported (see the module doc), by its number.
- client: comment: The other twelve styles (`BUTTONFLASH`, `WINSCALEUP`, `MAINMENUSCALEUP`, `TYPETEXT`, `SCREENFADE`, `COUNTUP`, `FULLFADE`, `TEXTONFRAME`, `MAINMENUMEDI

### `crates/zh_client_core/src/water.rs`

- client: comment: Not here: the pixel shader's sparkle and noise stages, the soft shore edge (`ShowSoftWaterEdge` with the destination alpha), reflections, the shroud's

### `crates/zh_common/src/io/map_object.rs`

- client: comment: The render objects, the editor colour and the tree id are client data and are left out.

### `crates/zh_common/src/io/recorder.rs`

- unknown: comment: Not ported: archiving, stats logs, the LAN name truncation of `GameInfoToAsciiString`, and the user-interface side of `RecorderClass`.

### `crates/zh_common/src/runtime/game_logic_dispatch.rs`

- client: comment: Not modelled: the statistics collector, and the replay camera.

### `crates/zh_common/src/xfer/game_state.rs`

- unknown: comment: A challenge campaign also stores its `SkirmishGameInfo`, which has no port: that is an error.

### `crates/zh_common/src/xfer/game_state_map.rs`

- unknown: comment: A skirmish game's `SkirmishGameInfo` has no port.
- unknown: comment: Not ported: what loading then does with them (unpacking the map into the save folder and starting a game on it), and the `SkirmishGameInfo` that follo

### `crates/zh_ffi/src/default_production_exit.rs`

- not-needed: comment: The stand-in producer sits at (100, 200, 10), unrotated, on layer 2.

### `crates/zh_ffi/src/engine_sim.rs`

- not-needed: comment: The stand-in handles for "the one object and module this call is about".

### `crates/zh_ffi/src/radar_update.rs`

- not-needed: comment: The stand-in engine is at frame 100.

### `crates/zh_ffi/src/test_engine.rs`

- not-needed: comment: A recording stand-in for the engine, shared by the module entry-point tests.

### `crates/zh_logic/src/ai/ai.rs`

- not-needed: comment: Part of PKT-421 (`AI`, no packet document yet), slice S12 of `docs/AI_PORT_PLAN.md`; the rest of the class is not here.
- unknown: comment: The answers targeting needs from code that is not ported.
- unknown: comment: What these functions ask of code that is not ported goes through [`TargetingSeams`].
- not-needed: seam: trait TargetingSeams

### `crates/zh_logic/src/ai/ai_group.rs`

- state: comment: Not ported: `groupDoCommandButton*`, `groupGoProne` (no such AI command here), `groupSetEmoticon` (client), and the surrender orders (not compiled in
- not-needed: comment: The resident AI module; `None` for a module stand-in.
- unknown: comment: What the groups ask of code that is not ported is behind [`crate::ai::seams::AiSeams`].

### `crates/zh_logic/src/ai/ai_guard.rs`

- state: comment: Not ported: a guard that enters what it finds (`EnterGuard`, `HijackGuard`) never finds anything, because its filters are the action manager's, and it

### `crates/zh_logic/src/ai/ai_guard_retaliate.rs`

- state: comment: Not ported: what `loadPostProcess` of the three attack states enters again.

### `crates/zh_logic/src/ai/ai_player.rs`

- state: call: ScriptEngine::runObjectScript
- unknown: comment: Not ported and not reached: team building queues (`doTeamBuilding`, `checkReadyTeams`, `checkQueuedTeams`, `queueUnits`, `selectTeamToBuild`, `startTr
- state: comment: Not ported, each counted in `BuildContext::unported` where it is reached: `queueDozer` and science purchase.

### `crates/zh_logic/src/ai/ai_skirmish_player.rs`

- state: call: aiResumeConstruction without resident AI
- state: comment: `queueDozer`'s override is counted in `BuildContext::unported`.

### `crates/zh_logic/src/ai/ai_states/hunt.rs`

- state: comment: No unit has an attack priority set here (`AIUpdateInterface::getAttackInfo` is not ported), so the priority branches of the hunt and area searches are
- state: comment: `ScriptEngine::getChooseVictimAlwaysUsesNormal` is not wired.

### `crates/zh_logic/src/ai/ai_states/movement.rs`

- unknown: comment: The attack state of the sub machine, unless the seams stand in for it.

### `crates/zh_logic/src/ai/ai_states/rappel.rs`

- state: comment: Not ported: the reference credits `killer` here (`scoreTheKill`).
- state: comment: Not ported: the score and experience the rappeller gets for the enemies it kills inside, which no vector holds.
- client: comment: `CombatDropKillFX` is client only and left out.

### `crates/zh_logic/src/ai/ai_states/waypoint.rs`

- not-needed: comment: The speed of the unit's group and where the unit stands in it.

### `crates/zh_logic/src/ai/ai_tn_guard.rs`

- state: comment: Not ported: what `loadPostProcess` of the three attack states enters again.

### `crates/zh_logic/src/ai/command_button_order.rs`

- not-needed: comment: Returns one entry for each press that reached an unported call.

### `crates/zh_logic/src/ai/command_button_target.rs`

- not-needed: comment: The error names the call that has no port.

### `crates/zh_logic/src/ai/seams.rs`

- not-needed: comment: What `AIUpdateInterface` and its states ask of code that is not ported yet.
- not-needed: comment: What the AI asks of code that is not ported yet.
- not-needed: comment: `onEnter` of a state that is not ported.
- not-needed: comment: `onExit` of a state that is not ported.
- not-needed: comment: `update` of a state that is not ported.
- not-needed: comment: `xfer` of a state that is not ported.
- not-needed: seam: trait AiSeams

### `crates/zh_logic/src/combat/locomotor.rs`

- unknown: comment: What movement asks of code that is not ported yet.
- unknown: comment: What they ask of code that is not ported yet goes through [`LocomotorSeams`].
- unknown: seam: trait LocomotorSeams

### `crates/zh_logic/src/economy/energy.rs`

- not-needed: seam: trait EnergyOwnerCallbacks

### `crates/zh_logic/src/economy/money.rs`

- not-needed: seam: trait MoneyCallbacks

### `crates/zh_logic/src/gamelogic/command_target.rs`

- unknown: comment: Calls a carried out order made into code that is not ported, by name.

### `crates/zh_logic/src/gamelogic/frame.rs`

- not-needed: comment: A frame with every unported part empty.
- not-needed: comment: Left out because it is not world state: the replay CRC message, the stats collector, the client frame number and profiling, and the empty `LocomotorSt
- not-needed: comment: The unported parts of the frame, in call order.
- not-needed: comment: What is not ported is a method of [`FrameSeams`], called where the reference calls it.
- not-needed: seam: trait FrameSeams

### `crates/zh_logic/src/gamelogic/game_engine.rs`

- not-needed: string: unported

### `crates/zh_logic/src/gamelogic/game_logic.rs`

- state: call: ScriptEngine::runScript
- unknown: call: bridge model not supplied
- unknown: call: mobile starting unit without AI
- state: call: team generic script
- not-needed: comment: Calls into code that is not ported, by name.
- not-needed: comment: Everything the start left out, by reason.
- unknown: comment: The reference gives every mobile starting unit an AI; the port has none for a class it has not ported.
- not-needed: comment: The terrain, whose waypoints stand in for `TheMapCache` too.
- not-needed: string: module not ported

### `crates/zh_logic/src/gamelogic/load_game.rs`

- unknown: comment: The mission number has no port.
- client: string: client state, not ported

### `crates/zh_logic/src/gamelogic/load_logic.rs`

- state: comment: A name other than the team's own is kept: `setTemporaryTeam` has no port to make one, but a save can hold it.
- state: string: no port

### `crates/zh_logic/src/gamelogic/save_game.rs`

- client: comment: The file this writes lacks the `UNWRITTEN_BLOCKS` (they have no port), some module blocks in `GameLogic` differ, and it ends with the port's own block

### `crates/zh_logic/src/gamelogic/save_logic.rs`

- state: comment: The reference keeps both override maps in hash maps, whose order for more than one entry is not ported, and the names of control bar overrides are not

### `crates/zh_logic/src/gamelogic/save_object.rs`

- state: comment: A module that has no port, or cannot save, is listed with its error: an object with one is not written at all.
- state: comment: The class has no port.
- state: comment: `m_originalTeamName`: the name of the team the object is on, unless a save said otherwise (`setTemporaryTeam` has no port).

### `crates/zh_logic/src/gamelogic/session.rs`

- not-needed: comment: The steps of a frame with no port.
- not-needed: comment: The unported parts of a frame the session does carry out.
- not-needed: comment: What a game reaches and the port cannot do is tallied ([`GameSession::unported`]); the steps no tally can see are named in [`UNPORTED_FRAME_STEPS`].

### `crates/zh_logic/src/modules/behavior/bridge_behavior.rs`

- client: comment: Sounds and the radar refresh are client work and are left out.

### `crates/zh_logic/src/modules/behavior/bunker_buster_behavior.rs`

- not-needed: comment: Not modelled: the seismic simulation (`DO_SEISMIC_SIMULATIONS` is off in the reference build).

### `crates/zh_logic/src/modules/behavior/dumb_projectile_behavior.rs`

- client: comment: Hiding the drawable after detonation is client only and not modelled.

### `crates/zh_logic/src/modules/behavior/flight_deck_behavior.rs`

- state: comment: The healing, parking cleanup, replacement and launches are not ported.
- state: comment: The healing, parking cleanup, replacement and launches of `update` are not ported.

### `crates/zh_logic/src/modules/behavior/jet_slow_death_behavior.rs`

- client: comment: The looping death sound is client audio and is not modelled.

### `crates/zh_logic/src/modules/behavior/minefield_behavior.rs`

- state: comment: Not ported: firing the detonation weapon and creating the object creation list only record the request (`fire_weapon_template`, `spawn_ocl`).

### `crates/zh_logic/src/modules/behavior/neuton_blast_behavior.rs`

- unknown: comment: Not modelled: the off-map scan filter and the client terrain decal.

### `crates/zh_logic/src/modules/behavior/overcharge_behavior.rs`

- client: comment: Not modelled: the "overcharge exhausted" message and radar event shown to the local player.

### `crates/zh_logic/src/modules/behavior/poisoned_behavior.rs`

- client: comment: Not modelled: the drawable's poisoned tint (client only).

### `crates/zh_logic/src/modules/behavior/rebuild_hole_behavior.rs`

- state: comment: Not ported: the script engine's `transferObjectName` (the simulation holds no object names).

### `crates/zh_logic/src/modules/behavior/supply_warehouse_crippling_behavior.rs`

- unknown: comment: The dock update it cripples is not ported; the call is recorded through `SimApi::set_dock_crippled`.

### `crates/zh_logic/src/modules/contain/garrison_contain.rs`

- client: comment: Unported subsystems this module touches: - Client effects: the `GarrisonGun` muzzle drawables and occlusion frames are not modelled, so effect drawabl

### `crates/zh_logic/src/modules/contain/open_contain.rs`

- not-needed: comment: Not ported: `PassengersInTurret`.
- unknown: comment: `OpenContain::scatterToNearbyPosition` (`AIUpdateInterface::ignoreObstacle` is unported).

### `crates/zh_logic/src/modules/contain/overlord_contain.rs`

- client: comment: Not ported: pips, control bar display and the selection flash (client only).

### `crates/zh_logic/src/modules/contain/parachute_contain.rs`

- client: comment: Drawable-only work (hiding the closed chute, the sway instance matrices and the opening sound) is not modelled.

### `crates/zh_logic/src/modules/contain/transport_contain.rs`

- not-needed: comment: Not modelled: the combat-bike weapon reload transfer for salvager heroes.

### `crates/zh_logic/src/modules/contain/tunnel_contain.rs`

- state: comment: Not modelled: `Object::setSafeOcclusionFrame` (client occlusion) and the academy count of units that entered a tunnel network.
- not-needed: comment: `healObjects` runs once per tunnel per update, as the reference builds it (`PRESERVE_TUNNEL_HEAL_STACKING`), so `updateFullHealTime` is compiled out a

### `crates/zh_logic/src/modules/module.rs`

- not-needed: comment: Placeholder `ModuleData` recorded for unported modules during phased `WP-5.x` bring-up.

### `crates/zh_logic/src/modules/module_data.rs`

- not-needed: comment: Gives the built-in stubs of [`DATA_ONLY_MODULES`] their data parsers.
- not-needed: comment: `ModuleData` of the logic modules whose behaviour is not ported: the field tables, so that the retail object data parses completely.

### `crates/zh_logic/src/modules/module_factory.rs`

- not-needed: comment: Parses module INI data into `store` via its registered parser, or skips the block and stores [`StubModuleData`] when the module is not yet ported.
- not-needed: comment: Registers the 19 `W3D*Draw` stubs from `W3DModuleFactory::init()` for retail `Object` INI parsing.

### `crates/zh_logic/src/modules/update/ai_update.rs`

- state: comment: Not here: mood targets (S12); the derived AI classes (S15, S17, S18; the dozer and worker are in `dozer_ai_update.rs` and `worker_ai_update.rs`, see [
- state: comment: The flight deck builds its spaces and runways before it loads over them, which has no port: its members are written only.
- not-needed: comment: `AIUpdateInterface` itself, which also stands in for the unported classes.

### `crates/zh_logic/src/modules/update/ai_update/allies.rs`

- state: comment: The search for the way aside, `getMoveAwayFromPath`, is not ported (S6) and is asked through [`crate::ai::seams::AiSeams`].

### `crates/zh_logic/src/modules/update/assisted_targeting_update.rs`

- state: comment: The caller is the assistance request weapon firing makes (`Weapon.cpp`, unported); it reaches this module through `SimApi::request_assist_from`.

### `crates/zh_logic/src/modules/update/battle_plan_update.rs`

- unknown: comment: Turret orders go to `AIUpdateInterface` ([`AiUpdateFacet`]), which is unported.
- not-needed: comment: `createVisionObject` has no caller in the reference (its only call is commented out), so it is not ported.

### `crates/zh_logic/src/modules/update/chinook_ai_update.rs`

- state: comment: Left out: the rotor wash (client random stream and particles); healing at an airfield (no `ParkingPlaceBehavior` facet, so the airfield is always forg

### `crates/zh_logic/src/modules/update/command_button_hunt_update.rs`

- not-needed: comment: Kept quirks: - The timed charge / TNT mine check of the scan is unreachable (it is nested in the capture-building branch), so it is not here.

### `crates/zh_logic/src/modules/update/deletion_update.rs`

- not-needed: comment: The `RTS_DEBUG && CRISS_CROSS_GEOMETRY` developer branch is not ported.

### `crates/zh_logic/src/modules/update/deliver_payload_ai_update.rs`

- state: comment: Not ported: the delivery decal, the dive sound and `StrafeWeaponFX`, and loading a save.

### `crates/zh_logic/src/modules/update/deploy_style_ai_update.rs`

- client: comment: The sounds and the drawable's animation frame of manual animations are client state and are left out.

### `crates/zh_logic/src/modules/update/dock_update.rs`

- not-needed: comment: Past ten it reads beyond the array; zero stands in for that.

### `crates/zh_logic/src/modules/update/dozer_ai_update.rs`

- state: comment: Not here: the repair of bridges (`canRepairObject` refuses a bridge and its towers), loading a save, building sounds, the idle worker list, messages,
- unknown: comment: The order to start building (`DozerAIInterface::construct`) is not here: its caller creates the building and hands it to [`new_task`].

### `crates/zh_logic/src/modules/update/emp_update.rs`

- client: comment: Left out because nothing in the simulation reads them: the tints, the drawable's scale and the particle systems.

### `crates/zh_logic/src/modules/update/enemy_near_update.rs`

- client: comment: The `ENEMYNEAR` model condition is set on the drawable only, so it is client state and is not here.

### `crates/zh_logic/src/modules/update/float_update.rs`

- client: comment: Not modelled: the client-only drawable bobbing (instance matrix).

### `crates/zh_logic/src/modules/update/hack_internet_ai_update.rs`

- state: comment: Finding the waypoint again has no port.
- client: comment: Left out: the sounds, the animation durations and the floating cash text.

### `crates/zh_logic/src/modules/update/helicopter_slow_death_update.rs`

- client: comment: Client only and not modelled: the ambient and death sounds, the ejected pilot's voice lines and the attached particle system (`AttachParticle*` is par

### `crates/zh_logic/src/modules/update/hijacker_update.rs`

- client: comment: Hiding and showing the drawable is client state and is not here.

### `crates/zh_logic/src/modules/update/horde_update.rs`

- not-needed: comment: `joinOrLeaveHorde` has no caller in the reference and is not ported.

### `crates/zh_logic/src/modules/update/jet_ai_update.rs`

- client: comment: Drawable only effects (minimum height offset, sounds) are left out.
- client: comment: The lock-on drawable is not ported: no name.
- not-needed: comment: The rewrite for a build without either retail switch has no reference to be checked against and is not ported.

### `crates/zh_logic/src/modules/update/missile_ai_update.rs`

- client: comment: Not here: the exhaust particle system, whose id is client state and stays 0, and hiding the drawable on detonation.

### `crates/zh_logic/src/modules/update/mod.rs`

- not-needed: comment: Replaces the built-in stubs of the ported update modules.

### `crates/zh_logic/src/modules/update/neutron_missile_slow_death_update.rs`

- client: comment: Left out because nothing in the simulation reads them: the scrub of a shrub's shadow and the debug circles of the radii.

### `crates/zh_logic/src/modules/update/neutron_missile_update.rs`

- client: comment: Left out because nothing in the simulation reads them: the delivery decal (its `xfer` writes nothing), the drawable's hiding and jitter matrix (the ji

### `crates/zh_logic/src/modules/update/particle_uplink_cannon_update.rs`

- state: comment: Not ported: a launch along a waypoint path (the facet passes no waypoint), and so the waypoint advance of the beam; the client bone positions of the c

### `crates/zh_logic/src/modules/update/physics_update.rs`

- client: comment: Not ported: the bounce sound (`setBounceSound`, `doBounceSound`; client audio only), `TheScriptEngine->transferObjectName` and the AI's side of `proce

### `crates/zh_logic/src/modules/update/production_update.rs`

- client: comment: Not modelled, none of which reaches saved state or the logic PRNG: the voice and research sounds, the Eva message, the "upgrade complete" text and rad

### `crates/zh_logic/src/modules/update/projectile_stream_update.rs`

- unknown: comment: `add_projectile` is called by weapon code that is not ported yet, so nothing in the simulation calls it.

### `crates/zh_logic/src/modules/update/radius_decal_update.rs`

- unknown: comment: Decal templates are not ported; `create_radius_decal` takes the template name and radius that decide whether the reference decal is empty.
- unknown: comment: Its callers, and the callers of `set_kill_when_no_longer_attacking`, are not ported yet.

### `crates/zh_logic/src/modules/update/special_ability_update.rs`

- unknown: comment: `AIUpdateInterface` is unported: the module orders it through [`crate::modules::module::AiUpdateFacet`] and reads `isIdle`/`isMoving` back.

### `crates/zh_logic/src/modules/update/stealth_detector_update.rs`

- client: comment: Left out because they are client only and reach neither saved state nor the logic PRNG: the radar events, messages, EVA and sounds on a discovery, the

### `crates/zh_logic/src/modules/update/stealth_update.rs`

- client: comment: Left out because they are client only and reach neither saved state nor the logic PRNG: drawable opacity and stealth look, the second material pass hi

### `crates/zh_logic/src/modules/update/sticky_bomb_update.rs`

- client: comment: The creation and ping sounds are client audio and are not modelled.

### `crates/zh_logic/src/modules/update/structure_topple_update.rs`

- not-needed: comment: The reference never fills `m_fxbones` (no INI field), so its particle-system loop is dead and not ported.

### `crates/zh_logic/src/modules/update/supply_truck_ai_update.rs`

- client: comment: Left out: the supplies-depleted voice and the drawable's supply status.

### `crates/zh_logic/src/modules/update/supply_warehouse_dock_update.rs`

- client: comment: `Drawable::updateDrawableSupplyStatus` (`onObjectCreated`, `loadPostProcess`, `setCashValue`, `action`) only changes how the model looks, so it is lef

### `crates/zh_logic/src/modules/update/tensile_formation_update.rs`

- client: comment: The crack sound is client audio and is not modelled.

### `crates/zh_logic/src/modules/update/topple_update.rs`

- client: comment: Client-only calls of the reference are not modelled: `SwayClientUpdate::stopSway` and `Drawable::setShadowsEnabled`.

### `crates/zh_logic/src/object/model_draw.rs`

- not-needed: comment: The reference also rejects ill-formed module data (a second default state, repeated or ignored condition bits, a state without a model); retail data h

### `crates/zh_logic/src/object/ocl_runtime.rs`

- state: comment: `DeliverPayloadAIUpdate` behavior is not ported yet (`DATA_ONLY_MODULES`), so read the normal locomotor template directly from the transport's templat

### `crates/zh_logic/src/object/weapon_queries.rs`

- unknown: comment: Questions only unported code can answer go through [`crate::ai::seams::AiSeams`]: bridge records and the destination adjustment of aircraft.

### `crates/zh_logic/src/pathfinder/ai_pathfind/goals.rs`

- not-needed: comment: The cell a unit with this footprint stands in at `pos`.
- not-needed: comment: The walk never stops early, so the cells can be listed first; who stands in each is read when its turn comes.
- state: comment: `Pathfinder::checkPathCost`, a search of its own that is not ported (S5): the cost of a path from a group's destination to a candidate cell.
- not-needed: comment: `adjustToPossibleDestination`: moves `dest` to a free cell in the zone the unit stands in.

### `crates/zh_logic/src/pathfinder/ai_pathfind/queries.rs`

- not-needed: comment: `checkForMovement`: fills in `info` and answers false when the footprint leaves the map or an ally without an AI stands in it.
- not-needed: comment: `getRadiusAndCenter`: the footprint radius in cells and whether the object stands in the middle of a cell.

### `crates/zh_logic/src/player/action_manager.rs`

- state: comment: Not ported: `canDoSpecialPower`, `canOverrideSpecialPowerDestination`, `canFireWeapon` and its forms (client questions, and the last needs the attack

### `crates/zh_logic/src/player/build_assistant.rs`

- state: call: Player::onUnitCreated in buildObjectNow
- state: call: aiIdle without resident AI
- state: call: aiMoveToPositionEvenIfSleeping without resident AI
- state: call: buildObjectNow by a builder that is not a dozer
- not-needed: comment: A stand-in terrain without a map has no place to judge.
- not-needed: comment: Calls into code that is not ported, by name.
- state: comment: Not ported: building along a line, a constructor that is not a dozer.
- client: comment: The client's faction bibs are left out.

### `crates/zh_logic/src/player/player.rs`

- state: comment: Pruning of dead ones is `findBestSupplyWarehouse`, which is not ported.

### `crates/zh_logic/src/player/player_snapshots.rs`

- state: comment: `onUpgradeRemoved` is not ported.

### `crates/zh_logic/src/player/seams.rs`

- unknown: comment: A sub-snapshot of `Player::xfer` owned by an unported system.

### `crates/zh_logic/src/scripts/script_action_create.rs`

- state: comment: Reinforcement teams are not here: they need the transport partition solver and payload delivery, which are not ported.

### `crates/zh_logic/src/scripts/script_actions.rs`

- not-needed: comment: [`PORTED_ACTIONS`] lists both; any other type goes to the host as unported.
- not-needed: comment: `ScriptActions::executeAction`; `false` if the type is not ported.

### `crates/zh_logic/src/scripts/script_button_search.rs`

- not-needed: comment: Asks `isValidToUseOn`, counting a question that has no port as a refusal.

### `crates/zh_logic/src/scripts/script_conditions.rs`

- not-needed: comment: [`PORTED_CONDITIONS`] lists what is evaluated here or by the engine; any other type returns `None` and goes to the host as unported.
- not-needed: comment: `ScriptConditions::evaluateCondition`; `None` if the type is not ported.

### `crates/zh_logic/src/scripts/script_engine.rs`

- state: comment: (The reference also cancels the upgrades `from` has in production that `to` has already; that is not ported.)
- not-needed: comment: A condition or action that is not ported is not answered here: it goes to [`ScriptWorld::unported_condition`] or [`ScriptWorld::unported_action`] and
- not-needed: comment: Action type to the times it went to the host as unported.
- not-needed: comment: Condition type to the times it went to the host as unported.
- client: comment: Left out because it is not game state: the debug window and particle editor hooks, debug messages, profiling, and `ScriptActions::update` and `ScriptC
- unknown: comment: Not ported.
- not-needed: comment: The field-setting actions of [`PlayerStateChange`]; a world that keeps no such state has nothing to change (`true`), `false` would count the action as
- not-needed: comment: The single-call state changes of [`ScriptStateChange`]; a world that keeps no such state has nothing to change (`true`), `false` would count the actio
- not-needed: macro: unimplemented!
- not-needed: macro: unimplemented!
- not-needed: macro: unimplemented!

### `crates/zh_logic/src/scripts/script_orders.rs`

- not-needed: comment: A transport without a container is left out of both lists.
- not-needed: comment: `doMoveUnitTowardsNearest`, once the unit and the area are found: the unit's own position stands in for the team's, and it keeps its group.

### `crates/zh_logic/src/scripts/script_world.rs`

- state: call: AIPlayer::buildSpecificAIBuilding of a non-skirmish player
- state: call: AIPlayer::newMap
- not-needed: call: AIUpdateInterface::setAttackInfo
- not-needed: call: AIUpdateInterface::setAttackInfo
- state: call: AcademyStats::recordIncome
- state: call: BodyModule::getInitialHealth
- state: call: Object::setTeam
- state: call: Player::initFromDict
- state: call: Player::onPowerBrownOutChange
- state: call: ScriptEngine::runScript
- state: call: completed waypoint of another AI module
- not-needed: call: getHumanPlayerMask of a retail build
- state: call: team generic script
- state: call: team generic script
- state: call: team generic script
- not-needed: comment: Anything the adapter cannot do is counted by name in [`GameScripts::unported`].
- unknown: comment: Campaigns are not ported; the games here are skirmish and multiplayer.
- not-needed: comment: Conditions and actions the engine does not port are counted by the engine (`ScriptEngine::unported_conditions` and `unported_actions`); an unported co
- not-needed: comment: Known differences: - the reference interns a team or player name when a script looks it up (`NameKeyGenerator::nameToKey`); the lookups here do not; -
- not-needed: comment: Where `runScript` calls wait for the engine; `None` where no engine runs them, which counts them as unported.

### `crates/zh_logic/src/sim/mod.rs`

- not-needed: comment: A player whose default team is the one that moved gets a stand-in for the call.
- unknown: comment: An `aiFollowExitProductionPath` order; the AI state it drives is unported.
- unknown: comment: An entry in `attack_abilities` answers for weapons that are not ported; without one the object is asked.
- not-needed: comment: Flat zero-altitude terrain stub implementing [`ThingTerrainAccess`] for unit/headless tests.
- unknown: comment: In the reference an AI unit's height was already read, from the old layer, when it was positioned (`Pathfinder::updatePos`, unported).
- unknown: comment: The answers of `Object`'s attack queries (`WeaponSet`, unported).
- client: comment: The level gain animation is left out.
- unknown: comment: Unported detonation damage: source, weapon, position, extra bonus flags.
- unknown: comment: What each object's weapons answer; stands in for the unported `WeaponSet` queries.
- unknown: comment: What the unit AI asks of code that is not ported yet.
- unknown: comment: `AIPlayer::onUnitProduced` calls (factory, unit); the AI player is unported.
- unknown: comment: `AIUpdateInterface::m_lastCommandSource`; the AI update is unported.
- state: comment: `Object::setTeam` writes the new team's name and `setTemporaryTeam` (the brainwash of `PropagandaCenterBehavior`, which has no port) does not, so `Non
- unknown: comment: `chooseBestLocomotorForPosition` is unported: the first entry stays current.
- unknown: comment: `false`, and nothing done, for a module stand-in.
- unknown: comment: `getAI()->getCurLocomotor()`, from the AI module or the stand-in record.

### `crates/zh_logic/src/sim/radar_objects.rs`

- state: comment: Not ported: the re-adds of a car bomb conversion, a disguise and a map boundary change, a script's own indicator color, and the events the simulation

### `crates/zh_logic/src/sim/script_queries.rs`

- not-needed: comment: A power button is ready once the power has recharged; members without the power are left out, and all of none are ready.
- not-needed: comment: The first trigger area of the name, and where it stands in the list.

### `crates/zh_logic/src/spatial/partition_grid.rs`

- state: comment: Not ported: threat and value maps, ghost objects, cached terrain heights.

### `crates/zh_logic/src/spatial/partition_query.rs`

- not-needed: comment: The predicate cannot start a search on the same grid in the C++ (the routine is not reentrant); that case is not modelled.

### `crates/zh_logic/src/spatial/partition_shroud.rs`

- unknown: comment: Not ported: the display and radar updates, and invalidating the per-object shroud status when a cell changes (stage 4c).
- not-needed: comment: Who is in a mask is the caller's business (`Object::look` and friends, not ported).

### `crates/zh_logic/src/terrain/terrain_logic.rs`

- unknown: comment: Seams, each a callee that is not ported: - [`ElevatedLayers`]: the pathfinder's wall and the bridges.

### `crates/zh_net/src/disconnect_manager.rs`

- not-needed: comment: The GameSpy pinger (`ThePinger`) is not here: the ping counters read zero.
- client: comment: `TheDisconnectMenu`: what the screen shows, per other player in the menu's order (the local slot is left out, so menu position `i` is slot `i` below t
- not-needed: comment: `getPingFrame`, `getPingsSent`, `getPingsReceived`: the GameSpy pinger is not ported.

### `crates/zh_render/src/atlas.rs`

- not-needed: comment: A flat stand-in colour for a class without an image.

### `crates/zh_render/src/font.rs`

- client: comment: Not ported: the sentence of the reference is built in 4-bit textures of at most 2048 pixels, and a string wider than its texture is split into chunks;
- not-needed: comment: The font file of a family: the bold file when `bold` is asked and one exists (the second result is `true` when the regular file stands in for it).

### `crates/zh_render/src/renderer.rs`

- client: comment: A stand-in for the time-of-day object lighting (`TerrainObjectsLighting` of `GlobalData`): one sun and an ambient term, applied to the vertex normals.

### `crates/zh_render/src/view.rs`

- client: comment: A stand-in for the game's default tactical view: looking north at `target` from the south, 35 degrees down at `distance`, with a 50 degree horizontal

### `crates/zh_sim/src/main.rs`

- not-needed: comment: A checkpoint of the frame that first reached unported code is already suspect, and without `--keep-going` it is not printed.
- not-needed: comment: Reports each kind of unported code the first time the game reaches it.
- not-needed: comment: The exit status of a game that reached unported code.
- not-needed: comment: `Ok(true)` when it reached unported code.
- not-needed: string: zh-sim: UNPORTED at {at}: {what}
- not-needed: string: zh-sim: frame steps with no port: {}
- not-needed: string: zh-sim: unported code reached (kind: times):

<!-- index:end -->

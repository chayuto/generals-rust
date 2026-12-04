//! The running game behind the script engine: the [`ScriptWorld`] over the sim,
//! the players and the teams, and what `ScriptEngine` is told between frames.
//! `PKT-433`; the reference reaches all of it through its singletons.
//! Golden test: `tests/golden_script_world.rs`.
//!
//! Anything the adapter cannot do is counted by name in [`GameScripts::unported`].
//! Conditions and actions the engine does not port are counted by the engine
//! (`ScriptEngine::unported_conditions` and `unported_actions`); an unported
//! condition answers false.
//!
//! Known differences:
//! - the reference interns a team or player name when a script looks it up
//!   (`NameKeyGenerator::nameToKey`); the lookups here do not;
//! - team creation, idle, sighting and destroyed scripts run inside
//!   `updateTeamStates` there; here they are counted as unported.

use super::script_area::{AreaUnit, PowerModuleState, UnitArea};
use super::script_condition_state::{ConditionObject, ContainReading, LastDamage, Sighting};
use super::script_engine::{skirmish_enemy_of, AttackOrder, MapChange, ScriptStateChange};
use crate::gamelogic::global_data::PlayerType;
use crate::ai::ai_group::send_order;
use crate::ai::command_button_order::group_do_command_button;
use crate::ai::ai_group::{
    add as add_to_group, create_group, group_attack_object, group_attack_team, group_hunt,
    group_idle, group_order_on_area, is_ai_dead, is_idle, leave_group, GroupId,
};
use crate::combat::locomotor_set::LocomotorSetType;
use crate::rules::command_button::{
    CommandButton, GuiCommandType, COMMAND_OPTION_NEED_OBJECT_TARGET, MAX_COMMANDS_PER_SET,
};
use crate::modules::module::CommandSourceType;
use crate::modules::update::ai_update::{AiCommandParms, AiCommandType};
use crate::object::weapon::NO_MAX_SHOTS_LIMIT;
use std::cell::RefCell;
use std::collections::BTreeMap;

use zh_common::math::{Coord2D, Coord3D};
use zh_common::types::{
    Bool, Int, ObjectId, Real, Relationship, TeamId, UnsignedInt, UnsignedShort, FALSE, TRUE,
};
use zh_common::xfer::{Xfer, XferError};

use super::script_engine::{ButtonOrder, ScriptAim, 
    PowerReading, ScriptEngine, ScriptPlayer, ScriptTeamId, ScriptUiCommand, ScriptWorld,
    AttackPriorityInfo, TeamPrototypeInfo,
};
use super::scripts::{Condition, Parameter, Script, ScriptAction, ScriptList};
use crate::player::team::{TeamPrototypeId, MAX_GENERIC_SCRIPTS};
use crate::economy::score_keeper::ScoreTemplateDesc;
use crate::ai::ai_player::{build_by_supplies, AiPlayer, SupplyOrder};
use crate::ai::ai_player_ops::{
    build_ai_base_defense, build_ai_base_defense_structure, build_specific_building_nearest_team,
    build_upgrade, guard_supply_center, is_supply_source_attacked, is_supply_source_safe,
    repair_structure, select_skillset, supply_guard_enemy_center,
};
use crate::ai::ai_skirmish_player::{build_specific_ai_building, get_ai_enemy, EnemyView};
use crate::ai::ai_team_queue::{
    ai_pre_team_destroy, build_specific_ai_team_with_env, recruit_specific_ai_team_with_env,
};
use crate::arena::{with_module_dispatch, ModuleSlot};
use crate::modules::update::ai_update::AiUpdate;
use crate::modules::update::supply_warehouse_dock_update::SupplyWarehouseDockUpdate;
use crate::arena::ObjectSlot;
use crate::gamelogic::game_engine::StartupStores;
use crate::gamelogic::global_data::GameDifficulty;
use crate::player::science_purchase::{attempt_to_purchase_science, science_added_to_world};
use crate::object::thing_factory::ThingFactory;
use crate::player::player_list::PlayerList;
use crate::player::player_snapshots::PlayerParts;
use crate::player::seams::{
    AiKind, PlayerEnv, PlayerIndex, PlayerPart, PlayerWorld, SkirmishScripts,
};
use crate::player::team::{
    flush_pending_team_member_moves, remove_team_from_sim_world, sync_team_to_sim_world,
    TeamFactory,
};
use crate::rules::kind_of::KindOfType;
use crate::rules::object_status_types::ObjectStatusType;
use crate::rules::science::{ScienceType, SCIENCE_INVALID};
use crate::rules::upgrade::{UpgradeCenter, UpgradeMaskType};
use crate::sim::{ObjectRecord, SimApi, SimContext, SimView, SimWorld};
use crate::spatial::sides_list::SidesList;
use crate::spatial::DistanceCalculationType;

/// The script engine of a game and what it keeps outside `ScriptEngine`.
#[derive(Default)]
pub struct GameScripts {
    pub engine: ScriptEngine,
    /// Calls the world could not answer or carry out, by name.
    pub unported: BTreeMap<&'static str, u64>,
    /// Client calls of the scripts, in order.
    pub ui: Vec<ScriptUiCommand>,
    pub exit_requested: bool,
    /// What `AudioManager::getAudioLengthMS` said. A headless game has none, as the
    /// reference's headless build answers 0.
    pub audio_lengths: AudioLengths,
    /// `(id, team)` of every object at the last update, to tell the engine of
    /// objects made, destroyed or moved to another team since.
    seen: Vec<(ObjectId, TeamId)>,
    /// `Object::getNextObjectID` at the last update.
    seen_next_id: Int,
    seen_any: bool,
    /// `TeamPrototype::m_genericScriptsToRun`: each prototype's own copies, made
    /// when its first team asks.
    generic: BTreeMap<TeamPrototypeId, Vec<Option<Script>>>,
    /// What a loaded game says its copies were: `(is_active, frame_to_evaluate_at)`,
    /// put on a prototype's copies when they are made.
    generic_pending: BTreeMap<TeamPrototypeId, Vec<Option<(u8, u32)>>>,
}

/// The lengths of audio events, as the client answers them. The client reads
/// [`Self::requests`] between frames and answers with [`Self::answer`]; until it has, a
/// speech-finished condition is false. Without a client (`answering` unset) every event is 0
/// ms long.
#[derive(Debug, Default, Clone)]
pub struct AudioLengths {
    /// A client answers the questions.
    pub answering: bool,
    known: BTreeMap<String, Real>,
    requests: Vec<String>,
}

impl AudioLengths {
    /// The events asked about that the client has not answered.
    pub fn requests(&mut self) -> Vec<String> {
        std::mem::take(&mut self.requests)
    }

    /// The length of an event in milliseconds.
    pub fn answer(&mut self, event: &str, length_ms: Real) {
        self.known.insert(event.to_ascii_lowercase(), length_ms);
    }
}

/// The parts of a game outside the sim that the scripts reach.
pub struct ScriptGame<'a> {
    pub teams: &'a mut TeamFactory,
    pub stores: &'a StartupStores,
    /// `(name, location)`, newest first.
    pub waypoints: &'a [(String, Coord3D)],
    /// Objects with a script name.
    pub named_objects: &'a mut Vec<(String, ObjectId)>,
}

impl GameScripts {
    /// `ScriptEngine::newMap` with the script lists of the sides.
    pub fn new_map(
        &mut self,
        sim: &mut SimContext,
        game: ScriptGame<'_>,
        sides: Vec<Option<ScriptList>>,
    ) {
        let Self {
            engine,
            unported,
            ui,
            exit_requested,
            audio_lengths,
            ..
        } = self;
        let mut world = LiveWorld::new(sim, game, unported, ui, exit_requested, audio_lengths);
        engine.new_map(&mut world, sides);
    }

    /// `ScriptEngine::notifyOfTriggeredSpecialPower` and `notifyOfCompletedUpgrade`.
    /// The reference tells the engine at once (`SpecialPowerModule.cpp:562`); the sim
    /// records what happened, and the engine is told before it next looks.
    fn deliver_events(&mut self, sim: &mut SimContext) {
        for (team, name, source) in std::mem::take(&mut sim.world.special_power_triggered_events) {
            if let Some(player) = sim.controlling_player(team) {
                self.engine
                    .notify_of_triggered_special_power(player, &name, source);
            }
        }
        for (player, name, source) in std::mem::take(&mut sim.world.completed_upgrades) {
            self.engine
                .notify_of_completed_upgrade(player, &name, source);
        }
    }

    /// `TheScriptEngine->UPDATE()`.
    pub fn update(&mut self, sim: &mut SimContext, game: ScriptGame<'_>) {
        self.deliver_events(sim);
        flush_pending_team_member_moves(sim, game.teams);
        self.notify_object_changes(sim, game.named_objects);
        let Self {
            engine,
            unported,
            ui,
            exit_requested,
            audio_lengths,
            ..
        } = self;
        let mut world = LiveWorld::new(sim, game, unported, ui, exit_requested, audio_lengths);
        deliver_name_transfers(engine, &mut world);
        engine.update(&mut world);
        let destroyed = std::mem::take(&mut world.destroyed_teams);
        drop(world);
        for team in destroyed {
            engine.notify_of_team_destruction(team.0 as ScriptTeamId);
        }
    }

    /// The state of every made copy of a prototype's generic scripts, for the port's
    /// extra save block: the copies are made when first asked, so a loaded game would
    /// make them again from the engine's scripts, which have not run.
    pub fn generic_state(&self) -> Vec<(TeamPrototypeId, Vec<Option<(u8, u32)>>)> {
        self.generic
            .iter()
            .map(|(&id, copies)| {
                let state = copies
                    .iter()
                    .map(|c| c.as_ref().map(|s| (s.is_active as u8, s.frame_to_evaluate_at)))
                    .collect();
                (id, state)
            })
            .collect()
    }

    /// Sets what [`Self::generic_state`] gave, as the copies are made.
    pub fn restore_generic_state(&mut self, state: Vec<(TeamPrototypeId, Vec<Option<(u8, u32)>>)>) {
        self.generic.clear();
        self.generic_pending = state.into_iter().collect();
    }

    /// `Team::updateGenericScripts` for every team of the player, in the order
    /// `Player::update` takes them.
    pub fn update_generic_scripts(&mut self, sim: &mut SimContext, game: ScriptGame<'_>, player: Int) {
        self.deliver_events(sim);
        // `Player::update` runs after the objects' updates, and the reference heard
        // of every object made or starting to die there as it happened: a count
        // condition of a generic script sees this frame's changes.
        self.notify_counted_changes(sim);
        let Some(prototypes) = sim
            .world
            .players
            .player_mut(player)
            .map(|p| p.team_prototypes.clone())
        else {
            return;
        };
        let Self {
            engine,
            unported,
            ui,
            exit_requested,
            generic,
            audio_lengths,
            generic_pending,
            ..
        } = self;
        let mut world = LiveWorld::new(sim, game, unported, ui, exit_requested, audio_lengths);
        deliver_name_transfers(engine, &mut world);
        for prototype in prototypes {
            for team in world.game.teams.instance_ids(prototype) {
                for i in 0..MAX_GENERIC_SCRIPTS {
                    let wanted = world
                        .game
                        .teams
                        .team(team)
                        .is_some_and(|t| t.should_attempt_generic_script[i]);
                    if !wanted {
                        continue;
                    }
                    let copies = generic.entry(prototype).or_insert_with(|| {
                        let names = world.game.teams.prototype(prototype);
                        let mut made: Vec<Option<Script>> = names.map_or_else(Vec::new, |p| {
                            p.template
                                .generic_scripts
                                .iter()
                                .map(|name| {
                                    let found = (!name.is_empty())
                                        .then(|| engine.find_script(name))
                                        .flatten();
                                    found.and_then(|r| engine.script(r).cloned())
                                })
                                .collect()
                        });
                        if let Some(saved) = generic_pending.remove(&prototype) {
                            for (copy, state) in made.iter_mut().zip(saved) {
                                if let (Some(copy), Some((active, frame))) = (copy, state) {
                                    copy.is_active = active as _;
                                    copy.frame_to_evaluate_at = frame;
                                }
                            }
                        }
                        made
                    });
                    let Some(Some(script)) = copies.get_mut(i) else {
                        // A script that is not there is not looked for again.
                        if let Some(t) = world.game.teams.team_mut(team) {
                            t.should_attempt_generic_script[i] = false;
                        }
                        continue;
                    };
                    let id = team.0 as ScriptTeamId;
                    let verdict = engine.evaluate_script_conditions(&mut world, script, Some(id), None);
                    if verdict {
                        if let Some(t) = world.game.teams.team_mut(team) {
                            t.should_attempt_generic_script[i] = script.is_one_shot == 0;
                        }
                        engine.execute_script_for_team(&mut world, script, id);
                    }
                }
            }
        }
        let destroyed = std::mem::take(&mut world.destroyed_teams);
        drop(world);
        for team in destroyed {
            engine.notify_of_team_destruction(team.0 as ScriptTeamId);
        }
    }

    /// Hands `f` the world the engine sees, as `update` does.
    pub fn with_world<R>(
        &mut self,
        sim: &mut SimContext,
        game: ScriptGame<'_>,
        f: impl FnOnce(&mut ScriptEngine, &mut dyn ScriptWorld) -> R,
    ) -> R {
        self.deliver_events(sim);
        let Self {
            engine,
            unported,
            ui,
            exit_requested,
            audio_lengths,
            ..
        } = self;
        let mut world = LiveWorld::new(sim, game, unported, ui, exit_requested, audio_lengths);
        f(engine, &mut world)
    }

    /// `with_world` for loading a saved game: `objects` are the ids the file's
    /// `GameLogic` block holds.
    pub(crate) fn with_loading_world<R>(
        &mut self,
        sim: &mut SimContext,
        game: ScriptGame<'_>,
        objects: &std::collections::BTreeSet<ObjectId>,
        f: impl FnOnce(&mut ScriptEngine, &mut dyn ScriptWorld) -> R,
    ) -> R {
        let Self {
            engine,
            unported,
            ui,
            exit_requested,
            audio_lengths,
            ..
        } = self;
        let mut world = LiveWorld::new(sim, game, unported, ui, exit_requested, audio_lengths);
        world.loading_objects = Some(objects);
        f(engine, &mut world)
    }

    /// `TheGameEngine->isTimeFrozen()` as far as scripts decide it.
    pub fn is_time_frozen(&self) -> bool {
        self.engine.is_time_frozen()
    }

    /// `notifyOfObjectDestruction` for what happened since the last update, which
    /// was in the frame before. `notifyOfObjectCreationOrDestruction` is not told
    /// from the object list: the sim keeps the frame of each call the reference
    /// makes (`Object::initObject` and `~Object` for anything but a projectile or an
    /// inert thing, `Player::onUnitCreated`, `onStructureConstructionComplete`, the
    /// dying state), and [`Self::notify_counted_changes`] hands it on.
    fn notify_object_changes(&mut self, sim: &SimContext, named: &mut [(String, ObjectId)]) {
        let now: Vec<(ObjectId, TeamId)> = sim
            .world
            .objects
            .world_iter()
            .filter_map(|slot| sim.world.objects.get(slot).map(|o| (o.id, o.team_id)))
            .collect();
        let changed = now != self.seen || sim.world.next_object_id != self.seen_next_id;
        if self.seen_any && changed {
            for (name, id) in named.iter() {
                if sim.world.objects.slot_by_id(*id).is_none() {
                    self.engine.notify_of_object_destruction(name, *id);
                }
            }
        }
        self.seen = now;
        self.seen_next_id = sim.world.next_object_id;
        self.notify_counted_changes(sim);
        self.seen_any = true;
    }

    /// The notifications the sim kept a frame for. The reference hears them as
    /// they happen, so a caller that evaluates counts outside `update` asks for
    /// them first.
    pub fn notify_counted_changes(&mut self, sim: &SimContext) {
        // The later of the two changes is the one the engine holds.
        let counted = sim.world.object_count_changed_frame;
        if counted > self.engine.frame_object_count_changed {
            self.engine.notify_of_object_creation_or_destruction(counted);
        }
    }
}

/// `ScriptEngine::transferObjectName` for the pairs the simulation recorded
/// ([`crate::sim::SimApi::transfer_object_name`]), in the order they were made.
/// The reference renames at once; nothing reads a name between the change and
/// here, and a later pair whose source is an earlier pair's target reads the
/// name that pair passed on.
fn deliver_name_transfers(engine: &mut ScriptEngine, world: &mut LiveWorld<'_>) {
    for (from, to) in std::mem::take(&mut world.sim.world.transferred_object_names) {
        let name = world.object_name(from);
        engine.transfer_object_name(world, &name, to);
    }
}

/// [`ScriptWorld`] for the length of one engine call.
struct LiveWorld<'a> {
    sim: &'a mut SimContext,
    game: ScriptGame<'a>,
    /// Queries count here too, and they take `&self`.
    unported: RefCell<&'a mut BTreeMap<&'static str, u64>>, // determinism-ok: single-threaded adapter, counters only
    ui: &'a mut Vec<ScriptUiCommand>,
    exit_requested: &'a mut bool,
    /// Questions about audio take `&self`.
    audio_lengths: RefCell<&'a mut AudioLengths>, // determinism-ok: single-threaded adapter, answers of the client
    destroyed_teams: Vec<TeamId>,
    /// While a game is loaded, the object ids of its `GameLogic` block, which
    /// count as existing until the objects themselves are loaded.
    loading_objects: Option<&'a std::collections::BTreeSet<ObjectId>>,
    /// `(script, team)` the team updates under way asked to run.
    team_scripts: Vec<(String, TeamId)>,
    /// The world's computer players, put back when the adapter is dropped:
    /// asking one for its enemy may make it choose one.
    ai_players: RefCell<BTreeMap<Int, AiPlayer>>, // determinism-ok: single-threaded take-and-restore for a &self query
}

#[path = "script_world_actions.rs"]
mod actions;
#[path = "script_button_search.rs"]
mod button_search;
#[path = "script_orders.rs"]
mod orders;
#[path = "script_reinforce.rs"]
mod reinforce;
pub use orders::MoveOrder;

impl Drop for LiveWorld<'_> {
    fn drop(&mut self) {
        self.sim.world.ai_players = std::mem::take(self.ai_players.get_mut());
    }
}

fn team_id(team: ScriptTeamId) -> TeamId {
    TeamId(team as Int)
}

fn difficulty(value: Int) -> GameDifficulty {
    match value {
        0 => GameDifficulty::Easy,
        2 => GameDifficulty::Hard,
        _ => GameDifficulty::Normal,
    }
}

impl<'a> LiveWorld<'a> {
    fn new(
        sim: &'a mut SimContext,
        game: ScriptGame<'a>,
        unported: &'a mut BTreeMap<&'static str, u64>,
        ui: &'a mut Vec<ScriptUiCommand>,
        exit_requested: &'a mut bool,
        audio_lengths: &'a mut AudioLengths,
    ) -> Self {
        let ai_players = RefCell::new(std::mem::take(&mut sim.world.ai_players));
        Self {
            ai_players,
            sim,
            loading_objects: None,
            game,
            unported: RefCell::new(unported),
            ui,
            exit_requested,
            audio_lengths: RefCell::new(audio_lengths),
            destroyed_teams: Vec::new(),
            team_scripts: Vec::new(),
        }
    }

    /// The frames keep the member lists in the world.
    fn read_team_members(&mut self) {
        for index in 0..self.sim.world.players.player_count() {
            for team in self.player_teams(index) {
                let members: Vec<ObjectId> = self.team_members(team.0 as ScriptTeamId);
                if let Some(t) = self.game.teams.team_mut(team) {
                    t.members = members;
                }
            }
        }
    }

    /// Carries out the scripts the team updates asked for.
    fn run_team_scripts(&mut self, run: &mut dyn FnMut(&mut dyn ScriptWorld, &str, ScriptTeamId)) {
        let scripts = std::mem::take(&mut self.team_scripts);
        if scripts.is_empty() {
            return;
        }
        for (name, team) in scripts {
            run(self, &name, team.0 as ScriptTeamId);
        }
        flush_pending_team_member_moves(self.sim, self.game.teams);
        self.read_team_members();
    }

    fn missing(&self, call: &'static str) {
        *self.unported.borrow_mut().entry(call).or_insert(0) += 1;
    }

    /// Stores the build list a computer player's order changed on `copy`.
    fn keep_build_list(&mut self, player: ScriptPlayer, copy: crate::player::player::Player) {
        if let Some(p) = self.sim.world.players.player_mut(player) {
            p.build_list = copy.build_list;
        }
    }

    fn player(&self, player: ScriptPlayer) -> Option<&crate::player::player::Player> {
        self.sim.world.players.player(player)
    }

    fn default_team(&self, player: ScriptPlayer) -> Option<TeamId> {
        self.player(player)?.default_team
    }

    fn slot(&self, id: ObjectId) -> Option<ObjectSlot> {
        self.sim.world.objects.slot_by_id(id)
    }

    fn object(&self, id: ObjectId) -> Option<&ObjectRecord> {
        self.sim.world.objects.get(self.slot(id)?)
    }

    fn members(&self, team: TeamId) -> &[ObjectSlot] {
        self.sim
            .world
            .team_members
            .get(&team)
            .map_or(&[], Vec::as_slice)
    }

    /// The team instances of the player in `Player::iterateObjects` order.
    fn player_teams(&self, player: ScriptPlayer) -> Vec<TeamId> {
        self.player(player).map_or_else(Vec::new, |p| {
            p.team_prototypes
                .iter()
                .flat_map(|&proto| self.game.teams.instance_ids(proto))
                .collect()
        })
    }

    fn player_objects<'s>(
        &'s self,
        player: ScriptPlayer,
    ) -> impl Iterator<Item = &'s ObjectRecord> + use<'s, 'a> {
        self.player_teams(player)
            .into_iter()
            .flat_map(move |team| self.members(team).iter())
            .filter_map(move |&slot| self.sim.world.objects.get(slot))
    }

    fn template_of<'s>(
        &'s self,
        object: &ObjectRecord,
    ) -> Option<&'s crate::object::thing_template::ThingTemplate> {
        object
            .thing
            .template_override()
            .get_final(&self.sim.rules.thing_factory)
    }

    fn is_kind(&self, object: &ObjectRecord, kind: KindOfType) -> bool {
        self.template_of(object)
            .is_some_and(|t| t.is_kind_of(kind) != FALSE)
    }

    /// `Team::hasAnyObjects` and `Team::hasAnyUnits`.
    fn counts_as_present(&self, object: &ObjectRecord, units_only: bool) -> bool {
        if object.is_effectively_dead() != FALSE || object.is_destroyed() {
            return false;
        }
        if self.is_kind(object, KindOfType::Projectile) || self.is_kind(object, KindOfType::Mine) {
            return false;
        }
        let left_out = if units_only {
            KindOfType::Structure
        } else {
            KindOfType::Inert
        };
        !self.is_kind(object, left_out)
    }

    fn team_has(&self, team: ScriptTeamId, units_only: bool) -> bool {
        self.members(team_id(team))
            .iter()
            .filter_map(|&slot| self.sim.world.objects.get(slot))
            .any(|o| self.counts_as_present(o, units_only))
    }

    /// Runs `f` with the player environment, over a [`FramePlayers`].
    fn with_players(
        &mut self,
        f: impl FnOnce(&mut PlayerList, &mut TeamFactory, &mut PlayerEnv<'_>),
    ) {
        let SimContext { rules, world, .. } = &mut *self.sim;
        // `f` gets the list alongside a host over the rest of the world.
        let mut players = std::mem::take(&mut world.players);
        let ai_players = self.ai_players.get_mut();
        let mut host = FramePlayers {
            world,
            ai_players,
            waypoints: self.game.waypoints,
            unported: &mut **self.unported.get_mut(),
            destroyed_teams: &mut self.destroyed_teams,
            team_scripts: Some(&mut self.team_scripts),
            save_sources: None,
            team_seconds: rules.ai_data.team_seconds as Int,
        };
        let mut env = PlayerEnv {
            templates: &self.game.stores.player_templates,
            ranks: &self.game.stores.ranks,
            sciences: &rules.science_store,
            name_keys: &mut rules.name_keys,
            world: &mut host,
        };
        f(&mut players, self.game.teams, &mut env);
        self.sim.world.players = players;
    }
}

/// The commands `doTeamHuntWithCommandButton` accepts: a special power only with
/// an object to aim at.
fn can_hunt_with(button: &CommandButton) -> bool {
    match button.command {
        GuiCommandType::SpecialPower => {
            button.special_power_id.is_some()
                && button.options & COMMAND_OPTION_NEED_OBJECT_TARGET != 0
        }
        GuiCommandType::SwitchWeapon
        | GuiCommandType::FireWeapon
        | GuiCommandType::HijackVehicle
        | GuiCommandType::ConvertToCarBomb
        | GuiCommandType::SabotageBuilding => true,
        _ => false,
    }
}

impl LiveWorld<'_> {
    /// `getTeamAsAIGroup` into a new group. With `RETAIL_COMPATIBLE_AIGROUP`
    /// nobody destroys it.
    fn team_group(&mut self, team: ScriptTeamId) -> GroupId {
        let members = self.team_members(team);
        let group = create_group(self.sim);
        for member in members {
            add_to_group(self.sim, group, member);
        }
        group
    }

    /// `doTeamHuntWithCommandButton`: every member whose command set holds the
    /// button hands it to its `CommandButtonHuntUpdate`.
    fn team_hunt_with_button(&mut self, team: ScriptTeamId, name: &str) {
        let store = &self.sim.rules.command_store;
        let Some(wanted) = store.find_command_button(name) else {
            return;
        };
        if !store.button(wanted).is_some_and(can_hunt_with) {
            return;
        }
        for member in self.team_members(team) {
            let Some(slot) = self.sim.find_object(member) else {
                continue;
            };
            if self.sim.has_ai(slot) == FALSE {
                continue;
            }
            let set = self.sim.object_command_set_string(slot);
            if self.sim.rules.command_store.find_command_set(&set).is_none() {
                continue;
            }
            if (0..MAX_COMMANDS_PER_SET)
                .any(|i| self.sim.command_set_button(&set, i) == Some(wanted))
            {
                self.sim.set_command_button_hunt(slot, name);
            }
        }
    }

    /// A named unit's order: the normal locomotors first, and out of its group
    /// where the action says so.
    fn order_unit(&mut self, unit: ObjectId, parms: AiCommandParms, leaves_group: bool) {
        let Some(slot) = self.sim.find_object(unit) else {
            return;
        };
        if self.sim.object(slot).is_none_or(|o| o.ai_slot.is_none()) {
            return;
        }
        if leaves_group {
            leave_group(self.sim, unit);
        }
        self.sim
            .ai_choose_locomotor_set(slot, LocomotorSetType::Normal);
        send_order(self.sim, slot, parms);
    }

    /// The area an attack order carries; the caller qualified the name.
    fn attack_area_named(&self, name: &str) -> Option<(String, Coord3D)> {
        self.sim.terrain.trigger_area(name)?;
        Some((name.to_owned(), Coord3D::default()))
    }

    /// What `Team::updateState` asks of the members of a team that checks for enemies in sight:
    /// the closest live enemy on the same map status within the member's vision range, from the
    /// member's center, for each member up to the first that sees one.
    fn cache_enemy_sightings(&mut self, team: TeamId) {
        self.sim.world.team_sightings.clear();
        let Some(t) = self.game.teams.team(team) else {
            return;
        };
        if !t.check_enemy_sighted {
            return;
        }
        for member in t.members.clone() {
            let Some(slot) = self.sim.find_object(member) else {
                continue;
            };
            if self
                .sim
                .object(slot)
                .is_none_or(|o| o.is_effectively_dead() != FALSE)
            {
                continue;
            }
            let range = self.sim.object_vision_range(slot);
            let sim: &SimContext = self.sim;
            let sees = sim
                .closest_object_from(
                    slot,
                    range,
                    DistanceCalculationType::FromCenter2d,
                    &mut |other| crate::ai::ai::allow_live_map_enemy(sim, slot, other),
                )
                .is_some();
            self.sim.world.team_sightings.insert(member, sees);
            if sees {
                break;
            }
        }
    }

    /// `TheRadar->createEvent(pos, (RadarEventType)kind)`. A value that is no event has no
    /// color in the reference's table and is not made here.
    fn radar_event_at(&mut self, pos: Coord3D, kind: Int) {
        use crate::player::radar::RadarEventType;
        use crate::sim::{RadarEventCall, SimApi};
        if let Some(kind) = RadarEventType::from_i32(kind).filter(|k| *k != RadarEventType::Invalid)
        {
            self.sim.radar_event(RadarEventCall::Create { pos, kind });
        }
    }

    /// The single-call state changes of the script actions.
    fn change_state_now(&mut self, change: ScriptStateChange<'_>) {
        use super::script_engine::ScriptStateChange as C;
        use crate::rules::disabled_types::DisabledType;
        match change {
            C::RadarEventAt(pos, kind) => {
                self.radar_event_at(pos, kind);
            }
            C::RadarEventAtUnit(id, kind) => {
                let pos = self
                    .slot(id)
                    .and_then(|s| self.sim.object(s).map(|o| *o.thing.get_position()));
                if let Some(pos) = pos {
                    self.radar_event_at(pos, kind);
                }
            }
            C::RadarEventAtTeam(team, kind) => {
                let first = self.members(team_id(team)).first().copied();
                let pos = first.and_then(|s| self.sim.object(s).map(|o| *o.thing.get_position()));
                if let Some(pos) = pos {
                    self.radar_event_at(pos, kind);
                }
            }
            C::Repulsor(id, on) => {
                let Some(slot) = self.slot(id) else {
                    return;
                };
                if on {
                    self.sim.set_status(slot, ObjectStatusType::Repulsor);
                } else {
                    self.sim.clear_status(slot, ObjectStatusType::Repulsor);
                }
            }
            C::DeleteAllUnmanned => {
                let slots: Vec<_> = self.sim.world.objects.world_iter().collect();
                for slot in slots {
                    let unmanned = self.sim.object(slot).is_some_and(|o| {
                        o.is_disabled_by_type(DisabledType::Unmanned) != FALSE
                    });
                    if unmanned {
                        self.sim.destroy_object(slot);
                    }
                }
            }
            C::CaveIndex(id, index) => {
                let Some(slot) = self.slot(id) else {
                    return;
                };
                // `findCave`: the first behaviour module that is a cave.
                let modules: Vec<_> = self
                    .sim
                    .object(slot)
                    .map(|o| o.behaviors.iter().map(|(m, _)| *m).collect())
                    .unwrap_or_default();
                for module in modules {
                    let done = self
                        .sim
                        .dispatch_module(module, |m, sim, ctx| {
                            m.as_cave_mut().map(|c| c.try_to_set_cave_index(sim, ctx, index))
                        })
                        .ok()
                        .flatten()
                        .is_some();
                    if done {
                        break;
                    }
                }
            }
            C::IndicatorColor(id, color) => {
                if let Some(slot) = self.slot(id) {
                    self.sim.set_custom_indicator_color(slot, color);
                }
            }
            C::BoobyTrap(template, id) => {
                let (Some(slot), Some(template)) = (
                    self.slot(id),
                    self.sim.rules.thing_factory.find_template_id(template),
                ) else {
                    return;
                };
                self.sim.boobytrap_object(template, slot);
            }
            C::Unmanned(id) => {
                let Some(slot) = self.slot(id) else {
                    return;
                };
                self.sim.set_disabled(slot, DisabledType::Unmanned);
                self.sim
                    .deselect_object(slot, crate::combat::damage::PLAYERMASK_ALL, TRUE);
                // Neutral, so that it is drawn gray.
                let neutral = self.neutral_player().and_then(|p| self.player_default_team(p));
                if let Some(team) = neutral {
                    self.set_object_team(id, team);
                }
            }
            C::EvacDisposition(id, value) => {
                use crate::modules::module::EvacDisposition;
                let Some(contain) = self.object(id).and_then(|o| o.contain_slot) else {
                    return;
                };
                // Any other value is the default.
                let disposition = match value {
                    1 => EvacDisposition::ToLeft,
                    2 => EvacDisposition::ToRight,
                    3 => EvacDisposition::BurstFromCenter,
                    _ => EvacDisposition::Invalid,
                };
                let _ = self.sim.dispatch_module(contain, |m, _, _| {
                    if let Some(c) = m.as_contain_mut() {
                        c.set_evac_disposition(disposition);
                    }
                });
            }
            C::TrainHeld(id, held) => {
                let Some(slot) = self.slot(id) else {
                    return;
                };
                if let Some(train) = self
                    .sim
                    .world
                    .objects
                    .get_mut(slot)
                    .and_then(|o| o.railroad.as_deref_mut())
                {
                    train.held = Bool::from(held);
                }
            }
            C::HulkLifetimeOverride(frames) => self.sim.world.hulk_max_lifetime_override = frames,
            C::StoppingDistance(id, distance) => {
                if distance < 0.5 {
                    return;
                }
                let Some(module) = self.object(id).and_then(|o| o.ai_slot) else {
                    return;
                };
                if let Some(locomotor) = self
                    .sim
                    .world
                    .modules
                    .payload_mut(module)
                    .and_then(|m| m.as_any_mut())
                    .and_then(|a| a.downcast_mut::<AiUpdate>())
                    .and_then(|ai| ai.cur_locomotor_mut())
                {
                    locomotor.set_close_enough_dist(distance);
                }
            }
            C::PanelFlag(id, flag, value) => self.panel_flag(id, flag, value),
            C::SpecialPowerPause(id, power, pause) => {
                let Some(slot) = self.slot(id) else {
                    return;
                };
                let Some(template) = self
                    .sim
                    .rules
                    .special_power_store
                    .find_special_power_template(power)
                    .map(|t| t.id())
                else {
                    return;
                };
                self.sim.pause_special_power(slot, template, Bool::from(pause));
            }
            C::SpecialPowerReadyIn(id, power, seconds) => {
                let Some(slot) = self.slot(id) else {
                    return;
                };
                let Some(template) = self
                    .sim
                    .rules
                    .special_power_store
                    .find_special_power_template(power)
                    .map(|t| t.id())
                else {
                    return;
                };
                let Some(module) = self.sim.find_special_power_module(slot, template) else {
                    return;
                };
                let frame = self
                    .sim
                    .world
                    .frame
                    .wrapping_add(30i32.wrapping_mul(seconds) as UnsignedInt);
                let _ = self.sim.dispatch_module(module, |m, sim, ctx| {
                    if let Some(sp) = m.as_special_power_mut() {
                        sp.set_ready_frame(sim, ctx, frame);
                    }
                });
            }
            C::RankLevel(player, level) => self.set_rank_level(player, level),
            C::StealthEnabled(id, enabled) => {
                use crate::object::object_script_status_bits::OBJECT_STATUS_SCRIPT_UNSTEALTHED;
                if let Some(slot) = self.slot(id) {
                    crate::gamelogic::game_logic::set_object_script_status(
                        self.sim,
                        slot,
                        OBJECT_STATUS_SCRIPT_UNSTEALTHED,
                        !enabled,
                    );
                }
            }
            C::BuildableOverride(name, status) => {
                use crate::object::thing_template::BuildableStatus;
                let template = self
                    .sim
                    .rules
                    .thing_factory
                    .find_template(name)
                    .map(|t| t.name_string.clone());
                if let (Some(template), Some(status)) = (template, BuildableStatus::from_i32(status))
                {
                    self.sim.world.buildable_overrides.insert(template, status);
                }
            }
            C::AddRankLevel(player, delta) => {
                let Some(current) = self.sim.world.players.player(player).map(|p| p.rank_level)
                else {
                    return;
                };
                self.set_rank_level(player, current.wrapping_add(delta));
            }
            C::TeamRecruitable(team, recruitable) => {
                if let Some(t) = self.game.teams.team_mut(team_id(team)) {
                    t.is_recruitability_set = true;
                    t.is_recruitable = recruitable;
                }
            }
            C::RankLevelLimit(level) => self.sim.world.rank_level_limit = level,
        }
    }

    /// `ScriptActions::changeObjectPanelFlagForSingleObject`, by the flag's name in
    /// `TheObjectFlagsNames`.
    fn panel_flag(&mut self, id: ObjectId, flag: &str, value: bool) {
        use crate::gamelogic::game_logic::set_object_script_status as set_status;
        use crate::object::object_script_status_bits::{
            OBJECT_STATUS_SCRIPT_DISABLED, OBJECT_STATUS_SCRIPT_TARGETABLE,
            OBJECT_STATUS_SCRIPT_UNPOWERED, OBJECT_STATUS_SCRIPT_UNSELLABLE,
        };
        let Some(slot) = self.slot(id) else {
            return;
        };
        match flag {
            "Enabled" => set_status(self.sim, slot, OBJECT_STATUS_SCRIPT_DISABLED, !value),
            "Powered" => set_status(self.sim, slot, OBJECT_STATUS_SCRIPT_UNPOWERED, !value),
            "Indestructible" => {
                if let Some(body) = self.object(id).and_then(|o| o.body_slot) {
                    let _ = self.sim.dispatch_module(body, |m, sim, ctx| {
                        if let Some(b) = m.as_body_mut() {
                            b.set_indestructible(sim, ctx, Bool::from(value));
                        }
                    });
                }
            }
            "Unsellable" => set_status(self.sim, slot, OBJECT_STATUS_SCRIPT_UNSELLABLE, value),
            "Selectable" => {
                if let Some(o) = self.sim.world.objects.get_mut(slot) {
                    o.selectable = Some(Bool::from(value));
                }
            }
            "AI Recruitable" => {
                let Some(module) = self.object(id).and_then(|o| o.ai_slot) else {
                    return;
                };
                if let Some(ai) = self
                    .sim
                    .world
                    .modules
                    .payload_mut(module)
                    .and_then(|m| m.as_any_mut())
                    .and_then(|a| a.downcast_mut::<AiUpdate>())
                {
                    ai.is_recruitable = Bool::from(value);
                }
            }
            "Player Targetable" => {
                set_status(self.sim, slot, OBJECT_STATUS_SCRIPT_TARGETABLE, value);
            }
            _ => {}
        }
    }

    /// `Player::setRankLevel`: the level is held to the rank count and the mission's limit; a
    /// lower one starts the rank over first.
    fn set_rank_level(&mut self, player: ScriptPlayer, level: Int) {
        let count = self.sim.rules.ranks.get_rank_level_count();
        let mut new_level = level;
        if new_level < 1 {
            new_level = 1;
        } else if new_level > count {
            new_level = count;
        }
        new_level = new_level.min(self.sim.world.rank_level_limit);
        let Some(current) = self.sim.world.players.player(player).map(|p| p.rank_level) else {
            return;
        };
        if new_level == current {
            return;
        }
        if new_level < current {
            // "When downgrading in rank, you lose everything."
            self.with_players(|players, _, env| {
                let Some(p) = players.player_mut(player) else {
                    return;
                };
                let templates = env.templates;
                let template = p
                    .template_name_key
                    .and_then(|key| templates.find_player_template(key, env.name_keys));
                p.reset_rank(template, env);
            });
        }
        self.sim.raise_rank_level(player, new_level);
    }

    /// `Player::setUnitsShouldHunt`.
    fn player_hunt(&mut self, player: ScriptPlayer) {
        let Some(record) = self.sim.world.players.player_mut(player) else {
            return;
        };
        record.units_should_hunt = true;
        for slot in self.sim.player_object_slots(player) {
            let kind = |k| self.sim.object_is_kind_of(slot, k) != 0;
            if kind(KindOfType::Dozer)
                || kind(KindOfType::Harvester)
                || kind(KindOfType::IgnoresSelectAll)
            {
                continue;
            }
            let Some(id) = self.sim.object(slot).map(|o| o.id) else {
                continue;
            };
            leave_group(self.sim, id);
            self.sim.ai_hunt(slot, CommandSourceType::FromScript);
        }
    }
}

impl ScriptWorld for LiveWorld<'_> {
    fn frame(&self) -> UnsignedInt {
        self.sim.world.frame
    }

    fn object_count_changed_frame(&self) -> UnsignedInt {
        self.sim.world.object_count_changed_frame
    }

    #[cfg_attr(feature = "call-sites", track_caller)]
    fn logic_random(&mut self, lo: Int, hi: Int) -> Int {
        self.sim.world.rng.get_game_logic_random_value(lo, hi)
    }

    fn player_count(&self) -> Int {
        self.sim.world.players.player_count()
    }

    fn find_player(&self, name: &str) -> Option<ScriptPlayer> {
        // `findPlayerWithNameKey`: a renamed skirmish player keeps its key.
        let key = self.sim.rules.name_keys.lookup_key(name)?;
        self.sim.world.players.find_player_with_name_key(key)
    }

    fn local_player(&self) -> ScriptPlayer {
        self.sim.world.players.local_player()
    }

    fn is_challenge_campaign(&self) -> bool {
        // Campaigns are not ported; the games here are skirmish and multiplayer.
        false
    }

    fn player_default_team(&self, player: ScriptPlayer) -> Option<ScriptTeamId> {
        self.default_team(player).map(|t| t.0 as ScriptTeamId)
    }

    fn player_name(&self, player: ScriptPlayer) -> String {
        self.player(player).map_or_else(String::new, |p| p.name.clone())
    }

    fn player_is_human(&self, player: ScriptPlayer) -> bool {
        self.player(player)
            .is_some_and(|p| p.player_type == crate::gamelogic::global_data::PlayerType::Human)
    }

    fn player_is_skirmish_ai(&self, player: ScriptPlayer) -> bool {
        self.player(player)
            .is_some_and(|p| p.ai == Some(AiKind::Skirmish))
    }

    fn player_is_active(&self, player: ScriptPlayer) -> bool {
        self.player(player)
            .is_some_and(|p| !p.observer && !p.is_dead)
    }

    fn player_difficulty(&self, player: ScriptPlayer) -> Option<GameDifficulty> {
        self.ai_players
            .borrow()
            .get(&player)
            .map(|ai| difficulty(ai.difficulty))
    }

    fn player_current_enemy(&self, player: ScriptPlayer) -> Option<ScriptPlayer> {
        let frame = self.sim.world.frame;
        get_ai_enemy(&mut self.ai_players.borrow_mut(), self, frame, player)
    }

    fn player_start_index(&self, player: ScriptPlayer) -> Int {
        self.player(player).map_or(0, |p| p.mp_start_index)
    }

    fn player_side(&self, player: ScriptPlayer) -> String {
        self.player(player).map_or_else(String::new, |p| p.side.clone())
    }

    fn player_money(&self, player: ScriptPlayer) -> UnsignedInt {
        self.sim.money_of(player)
    }

    fn player_power(&self, player: ScriptPlayer) -> PowerReading {
        let frame = self.sim.world.frame;
        let energy = self
            .sim
            .world
            .players
            .player(player)
            .map(|p| p.energy.clone())
            .unwrap_or_default();
        PowerReading {
            production: energy.get_production(frame),
            consumption: energy.get_consumption(),
            sufficient: energy.has_sufficient_power(frame) != FALSE,
            supply_ratio: energy.get_energy_supply_ratio(frame),
        }
    }

    fn player_has_any_objects(&self, player: ScriptPlayer) -> bool {
        self.player_teams(player)
            .into_iter()
            .any(|t| self.team_has(t.0 as ScriptTeamId, false))
    }

    fn player_has_any_build_facility(&self, player: ScriptPlayer) -> bool {
        self.player_objects(player).any(|o| {
            self.template_of(o)
                .is_some_and(|t| t.is_build_facility() != FALSE)
        })
    }

    fn player_count_buildings(&self, player: ScriptPlayer) -> Int {
        self.player_objects(player)
            .filter(|o| self.is_kind(o, KindOfType::Structure))
            .count() as Int
    }

    fn player_count_faction_buildings(&self, player: ScriptPlayer) -> Int {
        self.player_objects(player)
            .filter(|o| {
                self.is_kind(o, KindOfType::Structure)
                    && self.is_kind(o, KindOfType::MpCountForVictory)
            })
            .count() as Int
    }

    fn player_count_objects_by_template(
        &self,
        player: ScriptPlayer,
        templates: &[String],
        ignore_dead: bool,
    ) -> Vec<Int> {
        let factory = &self.sim.rules.thing_factory;
        let wanted: Vec<_> = templates
            .iter()
            .map(|n| factory.find_template_final(n))
            .collect();
        let mut counts = vec![0; templates.len()];
        for object in self.player_objects(player) {
            let Some(own) = self.template_of(object) else {
                continue;
            };
            for (i, template) in wanted.iter().enumerate() {
                let Some(template) = template else { continue };
                if own.is_equivalent_to(template) == FALSE {
                    continue;
                }
                if ignore_dead && object.is_effectively_dead() != FALSE {
                    continue;
                }
                // `ignoreUnderConstruction` defaults to true, and no condition
                // passes it.
                if object.status.test(ObjectStatusType::UnderConstruction.as_i32()) != FALSE {
                    continue;
                }
                counts[i] += 1;
                break;
            }
        }
        counts
    }

    fn player_attacked_by(&self, player: ScriptPlayer, attacker: ScriptPlayer) -> bool {
        self.player(player).is_some_and(|p| {
            usize::try_from(attacker)
                .ok()
                .and_then(|a| p.attacked_by.get(a))
                .copied()
                .unwrap_or(false)
        })
    }

    fn transfer_player_assets(&mut self, to: ScriptPlayer, from: ScriptPlayer) {
        let Some(default_team) = self.default_team(to) else {
            return;
        };
        let templates = &self.game.stores.player_templates;
        let beacon = self
            .player(from)
            .and_then(|p| p.template_name_key)
            .and_then(|key| templates.find_player_template(key, &self.sim.rules.name_keys))
            .and_then(|t| {
                self.sim
                    .rules
                    .thing_factory
                    .find_template_final(t.beacon_template())
            });
        // Beacons stay, the rest is moved after the walk over the teams.
        let mut moving = Vec::new();
        for team in self.player_teams(from) {
            for &slot in self.members(team) {
                let Some(o) = self.sim.world.objects.get(slot) else {
                    continue;
                };
                let is_beacon = self
                    .template_of(o)
                    .zip(beacon)
                    .is_some_and(|(own, b)| own.is_equivalent_to(b) != FALSE);
                if !is_beacon {
                    moving.push(o.id);
                }
            }
        }
        for id in moving {
            self.set_object_team(id, default_team.0 as ScriptTeamId);
        }
        let money = self.player_money(from);
        self.money_withdraw(from, money);
        self.money_deposit(to, money, true, false);
    }

    fn money_withdraw(&mut self, player: ScriptPlayer, amount: UnsignedInt) {
        self.sim.withdraw_from_player(player, amount);
    }

    fn money_deposit(
        &mut self,
        player: ScriptPlayer,
        amount: UnsignedInt,
        _play_sound: bool,
        count_in_score: bool,
    ) {
        self.sim
            .deposit_to_player(player, amount, Bool::from(count_in_score));
    }

    fn set_can_build_units(&mut self, player: ScriptPlayer, can: bool) {
        if let Some(p) = self.sim.world.players.player_mut(player) {
            p.can_build_units = can;
        }
    }

    fn set_can_build_base(&mut self, player: ScriptPlayer, can: bool) {
        if let Some(p) = self.sim.world.players.player_mut(player) {
            p.can_build_base = can;
        }
    }

    fn change_override(&mut self, change: crate::sim::relations::OverrideChange) {
        self.sim.world.change_override(self.game.teams, change);
    }

    fn set_player_relationship(&mut self, from: ScriptPlayer, to: ScriptPlayer, relationship: Int) {
        let relationship = match relationship {
            0 => Relationship::Enemies,
            2 => Relationship::Allies,
            _ => Relationship::Neutral,
        };
        if let Some(p) = self.sim.world.players.player_mut(from) {
            p.player_relations.set(to as u32, relationship);
        }
    }

    fn grant_science(&mut self, player: ScriptPlayer, science: ScienceType) -> bool {
        if !self.sim.rules.science_store.is_science_grantable(science) {
            return false;
        }
        let mut added = false;
        self.with_players(|players, _, env| {
            if let Some(p) = players.player_mut(player) {
                added = p.add_science(science, env.world);
            }
        });
        if added {
            science_added_to_world(self.sim, player, science);
        }
        added
    }

    fn purchase_science(&mut self, player: ScriptPlayer, science: ScienceType) -> bool {
        attempt_to_purchase_science(self.sim, None, player, science)
    }

    fn set_science_availability(
        &mut self,
        player: ScriptPlayer,
        science: ScienceType,
        availability: Int,
    ) {
        if let Some(p) = self.sim.world.players.player_mut(player) {
            p.set_science_availability(science, availability);
        }
    }

    fn sell_everything(&mut self, player: ScriptPlayer) {
        crate::player::build_assistant::sell_everything(self.sim, player);
    }

    fn kill_player(&mut self, player: ScriptPlayer) {
        crate::scripts::victory_conditions::kill_player(
            self.sim,
            self.game.teams,
            &self.game.stores.player_templates,
            player,
        );
    }

    fn victory_conditions(
        &self,
    ) -> Option<&crate::scripts::victory_conditions::VictoryConditions> {
        Some(&self.sim.world.victory_conditions)
    }

    fn team_prototype(&self, name: &str) -> Option<TeamPrototypeInfo> {
        let teams = &*self.game.teams;
        let proto = teams
            .listed_prototypes()
            .filter_map(|id| teams.prototype(id))
            .find(|p| p.name == name)?;
        Some(TeamPrototypeInfo {
            singleton: proto.singleton,
            max_instances: proto.template.max_instances,
            instances: proto
                .instances
                .iter()
                .map(|t| t.id.0 as ScriptTeamId)
                .collect(),
        })
    }

    fn team_name(&self, team: ScriptTeamId) -> String {
        self.game
            .teams
            .prototype_of(team_id(team))
            .map_or_else(String::new, |p| p.name.clone())
    }

    fn team_exists(&self, team: ScriptTeamId) -> bool {
        self.game.teams.team(team_id(team)).is_some()
    }

    fn team_is_active(&self, team: ScriptTeamId) -> bool {
        self.game.teams.team(team_id(team)).is_some_and(|t| t.active)
    }

    fn team_is_created(&self, team: ScriptTeamId) -> bool {
        self.game.teams.team(team_id(team)).is_some_and(|t| t.created)
    }

    fn team_state(&self, team: ScriptTeamId) -> String {
        self.game
            .teams
            .team(team_id(team))
            .map_or_else(String::new, |t| t.state.clone())
    }

    fn team_controlling_player(&self, team: ScriptTeamId) -> Option<ScriptPlayer> {
        self.game.teams.controlling_player(team_id(team))
    }

    fn team_has_any_objects(&self, team: ScriptTeamId) -> bool {
        self.team_has(team, false)
    }

    fn team_has_any_units(&self, team: ScriptTeamId) -> bool {
        self.team_has(team, true)
    }

    fn team_members(&self, team: ScriptTeamId) -> Vec<ObjectId> {
        self.members(team_id(team))
            .iter()
            .filter_map(|&slot| self.sim.world.objects.id_of(slot))
            .collect()
    }

    fn update_team_states(
        &mut self,
        run: &mut dyn FnMut(&mut dyn ScriptWorld, &str, ScriptTeamId),
    ) {
        // `updateState` clears `m_enteredOrExited`.
        self.sim.world.teams_entered_exited.clear();
        self.read_team_members();
        // `PlayerList::updateTeamStates`, stopping for the scripts the teams ask for.
        for at in 0..self.sim.world.players.player_count() {
            let mut n = 0;
            while let Some(&prototype) = self
                .sim
                .world
                .players
                .player(at)
                .and_then(|p| p.team_prototypes.get(n))
            {
                for team in self.game.teams.instance_ids(prototype) {
                    self.cache_enemy_sightings(team);
                    let mut created = None;
                    self.with_players(|players, teams, env| {
                        created = teams.begin_team_state(team, players, env);
                    });
                    self.run_team_scripts(run);
                    if let Some(created) = created {
                        self.with_players(|players, teams, env| {
                            teams.finish_team_state(team, created, players, env);
                        });
                        self.run_team_scripts(run);
                    }
                }
                self.with_players(|players, teams, env| {
                    teams.delete_empty_teams(prototype, players, env);
                });
                self.run_team_scripts(run);
                n += 1;
            }
        }
        for &team in &self.destroyed_teams {
            remove_team_from_sim_world(&mut self.sim.world, team);
        }
    }

    fn take_destroyed_teams(&mut self) -> Vec<ScriptTeamId> {
        std::mem::take(&mut self.destroyed_teams)
            .into_iter()
            .map(|team| team.0 as ScriptTeamId)
            .collect()
    }

    fn team_group_is_idle(&mut self, team: ScriptTeamId) -> bool {
        let group = self.team_group(team);
        is_idle(self.sim, group)
    }

    /// Asked of the group `team_group_is_idle` has just made, the newest one: the
    /// reference makes no other group for this question.
    fn team_group_is_ai_dead(&mut self, _team: ScriptTeamId) -> bool {
        let group = self.sim.world.ai_groups.next_group_id;
        is_ai_dead(self.sim, group)
    }

    fn attack_order(&mut self, order: AttackOrder<'_>) {
        match order {
            AttackOrder::TeamHunt(team) => {
                let group = self.team_group(team);
                group_hunt(self.sim, group, CommandSourceType::FromScript);
            }
            AttackOrder::TeamHuntWithButton(team, button) => {
                self.team_hunt_with_button(team, button)
            }
            AttackOrder::UnitHunt(unit) => {
                let hunt = AiCommandParms::new(AiCommandType::Hunt, CommandSourceType::FromScript);
                self.order_unit(unit, hunt, false);
            }
            AttackOrder::PlayerHunt(player) => self.player_hunt(player),
            AttackOrder::TeamArea(team, name) => {
                // The group is formed even when the map lacks the area.
                let group = self.team_group(team);
                let Some(area) = self.attack_area_named(name) else {
                    return;
                };
                group_order_on_area(
                    self.sim,
                    group,
                    AiCommandType::AttackArea,
                    area,
                    0,
                    CommandSourceType::FromScript,
                );
            }
            AttackOrder::UnitArea(unit, name) => {
                let Some(area) = self.attack_area_named(name) else {
                    return;
                };
                let mut parms = AiCommandParms::new(
                    AiCommandType::AttackArea,
                    CommandSourceType::FromScript,
                );
                parms.area = Some(area);
                self.order_unit(unit, parms, true);
            }
            AttackOrder::TeamTeam(team, victim) => {
                let group = self.team_group(team);
                group_attack_team(
                    self.sim,
                    group,
                    Some(team_id(victim)),
                    NO_MAX_SHOTS_LIMIT,
                    CommandSourceType::FromScript,
                );
            }
            AttackOrder::UnitTeam(unit, victim) => {
                let mut parms = AiCommandParms::new(
                    AiCommandType::AttackTeam,
                    CommandSourceType::FromScript,
                );
                parms.team = Some(team_id(victim));
                parms.int_value = NO_MAX_SHOTS_LIMIT;
                self.order_unit(unit, parms, true);
            }
            AttackOrder::TeamUnit(team, victim) => {
                let group = self.team_group(team);
                group_attack_object(
                    self.sim,
                    group,
                    false,
                    victim,
                    NO_MAX_SHOTS_LIMIT,
                    CommandSourceType::FromScript,
                );
            }
            AttackOrder::UnitUnit(unit, victim) => {
                let mut parms = AiCommandParms::new(
                    AiCommandType::ForceAttackObject,
                    CommandSourceType::FromScript,
                );
                parms.obj = Some(victim);
                parms.int_value = NO_MAX_SHOTS_LIMIT;
                self.order_unit(unit, parms, true);
            }
        }
    }

    fn move_order(&mut self, order: MoveOrder<'_>) {
        self.move_order_now(order);
    }

    fn create_team(&mut self, name: &str) -> Option<ScriptTeamId> {
        flush_pending_team_member_moves(self.sim, self.game.teams);
        let mut created = None;
        self.with_players(|players, teams, env| created = teams.create_team(name, players, env));
        created.map(|t| t.0 as ScriptTeamId)
    }

    fn find_team(&mut self, name: &str) -> Option<ScriptTeamId> {
        flush_pending_team_member_moves(self.sim, self.game.teams);
        let mut found = None;
        self.with_players(|players, teams, env| found = teams.find_team(name, players, env));
        found.map(|t| t.0 as ScriptTeamId)
    }

    fn set_object_team(&mut self, id: ObjectId, team: ScriptTeamId) {
        let Some(slot) = self.sim.find_object(id) else {
            return;
        };
        let mut team = team_id(team);
        // A dead player's team is redirected to the neutral default team.
        if SimView::player_is_active(self.sim, team) == FALSE {
            let neutral = SimView::neutral_team_id(self.sim);
            team = SimView::player_default_team(self.sim, neutral);
        }
        self.sim.set_object_team_same_player(slot, team);
        self.sim.update_upgrade_modules(slot);
        flush_pending_team_member_moves(self.sim, self.game.teams);
    }

    fn create_reinforcement_team(&mut self, team: &str, waypoint: &str) {
        self.create_reinforcements(team, waypoint);
    }

    fn transfer_team_to_player(&mut self, team: ScriptTeamId, player: ScriptPlayer) {
        flush_pending_team_member_moves(self.sim, self.game.teams);
        let team = team_id(team);
        if self.player(player).is_none() {
            return;
        }
        self.with_players(|players, teams, env| {
            teams.set_controlling_player(team, player, players, env);
        });
        self.sim.set_team_controlling_player(team, player);
        let members = self.members(team).to_vec();
        for slot in members {
            self.sim.update_upgrade_modules(slot);
        }
        flush_pending_team_member_moves(self.sim, self.game.teams);
    }

    fn set_team_active(&mut self, team: ScriptTeamId) {
        if let Some(t) = self.game.teams.team_mut(team_id(team)) {
            t.set_active();
        }
    }

    fn adjust_team_ai_priority(&mut self, team: ScriptTeamId, success: bool) {
        let Some(prototype) = self.game.teams.team(team_id(team)).map(|t| t.prototype) else {
            return;
        };
        if let Some(proto) = self.game.teams.prototype_mut(prototype) {
            if success {
                proto.increase_ai_priority_for_success();
            } else {
                proto.decrease_ai_priority_for_failure();
            }
        }
    }

    fn create_object(&mut self, template: &str, team: ScriptTeamId) -> Option<ObjectId> {
        let template = self.sim.rules.thing_factory.find_template_id(template)?;
        let slot = self
            .sim
            .spawn_object(template, team_id(team), Coord3D::default(), 0.0);
        // `Object::initObject`: the player's completed upgrades apply at once.
        self.sim.update_upgrade_modules(slot);
        self.sim.object(slot).map(|o| o.id)
    }

    fn place_object(&mut self, id: ObjectId, angle: Option<Real>, at: &Coord3D) {
        let Some(slot) = self.slot(id) else {
            return;
        };
        if let Some(angle) = angle {
            self.sim.set_object_orientation(slot, angle);
        }
        self.sim.set_object_position(slot, at);
        // A blast crater also reshapes the terrain and the pathfind map
        // (`ScriptActions::doCreateObject`).
        if angle.is_some() && self.object_is_kind(id, KindOfType::BlastCrater as Int) {
            if let Some(shape) = crate::object::ocl_runtime::terrain_shape_of(self.sim, slot) {
                if let Some(terrain) = self.sim.terrain.terrain_logic_mut() {
                    terrain.create_crater_in_terrain(&shape);
                }
            }
            self.sim.pathfinder_add_object(slot);
        }
    }

    fn team_use_command_button(&mut self, team: ScriptTeamId, ability: &str) {
        // The group is formed only for a button that exists.
        if let Some(button) = self.sim.rules.command_store.find_command_button(ability) {
            let group = self.team_group(team);
            for call in group_do_command_button(self.sim, group, button) {
                self.missing(call);
            }
        }
    }

    fn team_use_command_button_at(&mut self, team: ScriptTeamId, ability: &str, aim: ScriptAim) {
        self.team_press_at(team, ability, aim);
    }

    fn named_use_command_button(&mut self, unit: ObjectId, ability: &str, aim: Option<ScriptAim>) {
        self.named_press(unit, ability, aim);
    }

    fn named_fire_special_power(&mut self, unit: ObjectId, power: &str, aim: ScriptAim) {
        self.named_power(unit, power, aim);
    }

    fn button_order(&mut self, order: ButtonOrder<'_>) {
        self.button_order_now(order);
    }

    fn team_group_idle(&mut self, team: ScriptTeamId) {
        let group = self.team_group(team);
        group_idle(self.sim, group, CommandSourceType::FromScript);
    }

    fn disband_team(&mut self, team: ScriptTeamId) {
        let members: Vec<ObjectSlot> = self
            .team_members(team)
            .into_iter()
            .filter_map(|id| self.sim.find_object(id))
            .collect();
        for &member in &members {
            let Some(ai) = self.sim.object(member).and_then(|o| o.ai_slot) else {
                continue;
            };
            if let Some(ai) = self
                .sim
                .world
                .modules
                .payload_mut(ai)
                .and_then(|m| m.as_any_mut())
                .and_then(|a| a.downcast_mut::<AiUpdate>())
            {
                ai.is_recruitable = TRUE;
            }
        }
        // `doMergeTeamIntoTeam`, whose `deleteTeam` finds the team empty.
        let Some(default) = self
            .team_controlling_player(team)
            .and_then(|p| self.player(p))
            .and_then(|p| p.default_team)
        else {
            return;
        };
        if default != team_id(team) {
            for member in members {
                self.sim.set_object_team_same_player(member, default);
                self.sim.update_upgrade_modules(member);
            }
            flush_pending_team_member_moves(self.sim, self.game.teams);
        }
        if let Some(t) = self.game.teams.team_mut(default) {
            t.set_active();
        }
    }

    fn set_team_state(&mut self, team: ScriptTeamId, state: &str) {
        if let Some(t) = self.game.teams.team_mut(team_id(team)) {
            t.state = state.to_owned();
        }
    }

    fn delete_team(&mut self, team: ScriptTeamId, ignore_dead: bool) {
        let team = team_id(team);
        let player = self.sim.world.team_players.get(&team).copied();
        crate::scripts::victory_conditions::delete_team(
            self.sim,
            team,
            player.unwrap_or(team.0),
            if ignore_dead { TRUE } else { FALSE },
        );
    }

    fn kill_team(&mut self, team: ScriptTeamId) {
        let team = team_id(team);
        let player = self.sim.world.team_players.get(&team).copied();
        crate::scripts::victory_conditions::kill_team(
            self.sim,
            team,
            player.unwrap_or(team.0),
            &self.game.stores.player_templates,
        );
    }

    fn named_objects(&self) -> Vec<(String, ObjectId)> {
        self.sim
            .world
            .objects
            .world_iter()
            .filter_map(|slot| self.sim.world.objects.id_of(slot))
            .filter_map(|id| {
                let name = self.game.named_objects.iter().find(|(_, n)| *n == id)?;
                Some((name.0.clone(), id))
            })
            .collect()
    }

    fn object_exists(&self, id: ObjectId) -> bool {
        self.object(id).is_some() || self.loading_objects.is_some_and(|ids| ids.contains(&id))
    }

    fn object_name(&self, id: ObjectId) -> String {
        self.game
            .named_objects
            .iter()
            .find(|(_, n)| *n == id)
            .map_or_else(String::new, |(name, _)| name.clone())
    }

    fn object_is_effectively_dead(&self, id: ObjectId) -> bool {
        self.object(id)
            .is_some_and(|o| o.is_effectively_dead() != FALSE)
    }

    fn object_controlling_player(&self, id: ObjectId) -> Option<ScriptPlayer> {
        self.game.teams.controlling_player(self.object(id)?.team_id)
    }

    fn object_health(&self, id: ObjectId) -> Option<(Real, Real)> {
        let slot = self.slot(id)?;
        let body = self.sim.world.objects.get(slot)?.body_slot?;
        // An object with no body module has no health here: `evaluateUnitHealth` is false
        // for it (`script_unit_health_sim.rs`). A body slot is always a body.
        let initial = self
            .sim
            .world
            .modules
            .payload(body)
            .and_then(|p| p.as_body())
            .map(|b| b.get_initial_health())?;
        Some((self.sim.object_health(slot), initial))
    }

    fn object_ai_is_idle(&self, id: ObjectId) -> Option<bool> {
        let slot = self.slot(id)?;
        self.sim.world.objects.get(slot)?.ai_slot?;
        Some(self.sim.ai_is_idle(slot) != FALSE)
    }

    fn set_player_state(&mut self, change: super::script_engine::PlayerStateChange) -> bool {
        use super::script_engine::PlayerStateChange as C;
        match change {
            C::Scoring(on) => self.sim.world.scoring_enabled = Bool::from(on),
            C::ListInScoreScreen(player, on) => {
                let Some(p) = self.sim.world.players.player_mut(player) else {
                    return true;
                };
                p.list_in_score_screen = on;
            }
            C::SkillPointsModifier(player, modifier) => {
                let Some(p) = self.sim.world.players.player_mut(player) else {
                    return true;
                };
                p.skill_points_modifier = modifier;
            }
            C::RadarForceOnLocal => {
                let local = self.sim.world.players.local_player();
                self.sim.world.radar.force_on(local, zh_common::types::TRUE);
            }
        }
        true
    }

    fn change_state(&mut self, change: ScriptStateChange<'_>) -> bool {
        self.change_state_now(change);
        true
    }

    fn object_ai_idle(&mut self, id: ObjectId) {
        if let Some(slot) = self.slot(id) {
            self.sim
                .ai_idle(slot, crate::modules::module::CommandSourceType::FromScript);
        }
    }

    /// `doNamedGuard` and `doUnitGuardForFramecount`: leave the group, take the normal
    /// locomotor set and guard the place the unit stands on.
    fn object_ai_guard_here(&mut self, id: ObjectId, _choose_normal_locomotor: bool) {
        let Some(at) = self.position_of_unit(id) else {
            return;
        };
        let parms = AiCommandParms::guard_position(
            at,
            crate::ai::ai_guard::GUARDMODE_NORMAL,
            crate::modules::module::CommandSourceType::FromScript,
        );
        self.order_unit(id, parms, true);
    }

    fn set_object_name(&mut self, id: ObjectId, name: &str) {
        self.game.named_objects.retain(|(_, n)| *n != id);
        if !name.is_empty() {
            self.game.named_objects.push((name.to_owned(), id));
        }
    }

    fn copy_indicator_color(&mut self, from: ObjectId, to: ObjectId) {
        if let (Some(from), Some(to)) = (self.slot(from), self.slot(to)) {
            self.sim.copy_custom_indicator_color(from, to);
        }
    }

    fn destroy_object(&mut self, id: ObjectId) {
        if let Some(slot) = self.slot(id) {
            self.sim.destroy_object(slot);
        }
    }

    fn kill_object(&mut self, id: ObjectId) {
        if let Some(slot) = self.sim.world.objects.slot_by_id(id) {
            crate::modules::contain::open_contain::kill_object(
                self.sim,
                slot,
                crate::rules::combat_types::DamageType::Unresistable,
                crate::rules::combat_types::DeathType::Normal,
            );
        }
    }

    fn set_object_held(&mut self, id: ObjectId, held: bool) {
        use crate::rules::disabled_types::DisabledType;
        let Some(slot) = self.sim.world.objects.slot_by_id(id) else {
            return;
        };
        if held {
            self.sim.set_disabled(slot, DisabledType::Held);
        } else {
            self.sim.clear_disabled(slot, DisabledType::Held);
        }
    }

    fn damage_object(&mut self, id: ObjectId, amount: Int) {
        if let Some(slot) = self.sim.world.objects.slot_by_id(id) {
            let mut dmg = crate::combat::damage::DamageInfo::default();
            dmg.input.damage_type = crate::rules::combat_types::DamageType::Unresistable;
            dmg.input.death_type = crate::rules::combat_types::DeathType::Normal;
            dmg.input.source_id = ObjectId::INVALID;
            dmg.input.amount = amount as zh_common::types::Real;
            self.sim.attempt_damage(slot, &mut dmg);
        }
    }

    fn set_all_difficulty_bonuses(&mut self, enable: bool) {
        // `ScriptActions::doEnableOrDisableObjectDifficultyBonuses`: every object, then the
        // engine's choice for the objects made later.
        let slots: Vec<_> = self.sim.world.objects.world_iter().collect();
        for slot in slots {
            self.sim.set_receiving_difficulty_bonus(slot, enable as _);
        }
        self.sim.world.objects_should_receive_difficulty_bonus = enable as _;
    }

    fn has_thing_template(&self, name: &str) -> bool {
        self.sim.rules.thing_factory.find_template(name).is_some()
    }

    fn thing_template_index(&self, name: &str) -> Option<u32> {
        self.sim
            .rules
            .thing_factory
            .find_template(name)
            .map(|t| u32::from(t.get_template_id()))
    }

    fn thing_template_name(&self, index: u32) -> String {
        self.sim
            .rules
            .thing_factory
            .find_by_template_id(index as UnsignedShort)
            .map_or_else(String::new, |t| t.get_name().to_owned())
    }

    fn attack_priority_changed(&mut self, info: &AttackPriorityInfo) {
        let set = crate::ai::ai::AttackPriorityInfo {
            name: info.name.clone(),
            default_priority: info.default_priority,
            priorities: info
                .priorities
                .iter()
                .map(|(&id, &priority)| (self.thing_template_name(id), priority))
                .collect(),
        };
        let sets = &mut self.sim.world.attack_priorities;
        match sets.iter_mut().find(|s| s.name == set.name) {
            Some(old) => *old = set,
            None => sets.push(set),
        }
    }

    fn thing_templates_of_kind(&self, kind: Int) -> Vec<u32> {
        let kind = KindOfType::from_i32(kind);
        if kind == KindOfType::Invalid {
            return Vec::new();
        }
        let factory = &self.sim.rules.thing_factory;
        (1..=u32::from(UnsignedShort::MAX))
            .map(|id| (id, factory.find_by_template_id(id as UnsignedShort)))
            .take_while(|(_, t)| t.is_some())
            .filter(|(_, t)| t.is_some_and(|t| t.is_kind_of(kind) != FALSE))
            .map(|(id, _)| id)
            .collect()
    }

    fn science_from_name(&self, name: &str) -> Option<ScienceType> {
        // `getScienceFromInternalName` without interning an unknown name.
        let science = self
            .sim
            .rules
            .name_keys
            .lookup_key(name)
            .map_or(SCIENCE_INVALID, |key| key.0);
        (science != SCIENCE_INVALID).then_some(science)
    }

    fn science_name(&self, science: ScienceType) -> String {
        self.sim
            .rules
            .science_store
            .get_internal_name_for_science(science, &self.sim.rules.name_keys)
            .to_owned()
    }

    fn waypoint_location(&self, name: &str) -> Option<Coord3D> {
        self.game
            .waypoints
            .iter()
            .find(|(n, _)| n == name)
            .map(|&(_, p)| p)
    }

    fn change_map(&mut self, change: MapChange, player: Option<ScriptPlayer>) {
        let count = self.sim.partition_player_count();
        let players: Vec<ScriptPlayer> = match player {
            Some(player) => vec![player],
            None => {
                // `getHumanPlayerMask` of a retail build ANDs an uninitialised
                // mask, so which players it names is not known.
                if cfg!(feature = "retail-crc")
                    && matches!(change, MapChange::Look(..) | MapChange::Cover(..))
                {
                    self.missing("getHumanPlayerMask of a retail build");
                    return;
                }
                (0..count as ScriptPlayer)
                    .filter(|&i| {
                        self.sim
                            .world
                            .players
                            .player(i)
                            .is_some_and(|p| p.player_type == PlayerType::Human)
                    })
                    .collect()
            }
        };
        let partition = &mut self.sim.world.partition;
        for player in players {
            let Ok(index) = usize::try_from(player) else {
                continue;
            };
            let mask = 1 << index;
            match change {
                MapChange::Look(at, radius) => {
                    partition.do_shroud_reveal(at.x, at.y, radius, mask, count);
                    partition.undo_shroud_reveal(at.x, at.y, radius, mask, count);
                }
                MapChange::Cover(at, radius) => {
                    partition.do_shroud_cover(at.x, at.y, radius, mask, count);
                    partition.undo_shroud_cover(at.x, at.y, radius, mask, count);
                }
                MapChange::RevealAll => partition.reveal_map_for_player(index),
                MapChange::ShroudAll => partition.shroud_map_for_player(index, count),
                MapChange::RevealAllPermanently => {
                    partition.reveal_map_for_player_permanently(index)
                }
                MapChange::UndoRevealAllPermanently => {
                    partition.undo_reveal_map_for_player_permanently(index, count)
                }
            }
        }
    }

    fn do_shroud_reveal(&mut self, at: Coord3D, radius: Real, player: ScriptPlayer) {
        let count = self.sim.partition_player_count();
        self.sim
            .world
            .partition
            .do_shroud_reveal(at.x, at.y, radius, 1 << player, count);
    }

    fn undo_shroud_reveal(&mut self, at: Coord3D, radius: Real, player: ScriptPlayer) {
        let count = self.sim.partition_player_count();
        self.sim
            .world
            .partition
            .undo_shroud_reveal(at.x, at.y, radius, 1 << player, count);
    }

    fn music_track_completed(&self, _track: &str, _times: Int) -> bool {
        // The reference build's `MiniAudioManager` answers FALSE whatever plays,
        // as does the `MilesAudioManagerDummy` of a Windows headless game.
        false
    }

    fn set_unit_attack_priority(&mut self, id: ObjectId, set: &str) {
        let Some(ai) = self.sim.find_object(id).and_then(|slot| {
            self.sim.world.objects.get(slot).and_then(|o| o.ai_slot)
        }) else {
            return;
        };
        let given = self
            .sim
            .world
            .modules
            .payload_mut(ai)
            .and_then(|m| m.as_any_mut())
            .and_then(|a| a.downcast_mut::<AiUpdate>())
            .map(|ai| ai.attack_info = set.to_owned());
        if given.is_none() {
            self.missing("AIUpdateInterface::setAttackInfo");
        }
    }

    fn set_team_attack_priority(&mut self, team: ScriptTeamId, set: Option<&str>, members: &str) {
        let team = team_id(team);
        if let (Some(name), Some(prototype)) =
            (set, self.game.teams.team(team).map(|t| t.prototype))
        {
            if let Some(p) = self.game.teams.prototype_mut(prototype) {
                p.attack_priority_name = name.to_owned();
            }
            for instance in self.game.teams.instance_ids(prototype) {
                self.sim
                    .world
                    .team_attack_priorities
                    .insert(instance, name.to_owned());
            }
        }
        for slot in self.members(team).to_vec() {
            let Some(ai) = self.sim.world.objects.get(slot).and_then(|o| o.ai_slot) else {
                continue;
            };
            let given = self
                .sim
                .world
                .modules
                .payload_mut(ai)
                .and_then(|m| m.as_any_mut())
                .and_then(|a| a.downcast_mut::<AiUpdate>())
                .map(|ai| ai.attack_info = members.to_owned());
            if given.is_none() {
                self.missing("AIUpdateInterface::setAttackInfo");
            }
        }
    }

    fn set_warehouse_cash(&mut self, id: ObjectId, cash: Int) {
        let Some(slot) = self.slot(id) else {
            return;
        };
        let modules: Vec<ModuleSlot> = self.sim.world.objects.get(slot).map_or_else(Vec::new, |o| {
            o.behaviors.iter().map(|&(module, _)| module).collect()
        });
        for module in modules {
            // `findUpdateModule` takes the first.
            let found = with_module_dispatch(
                &mut *self.sim,
                module,
                |sim| &mut sim.world.modules,
                |payload, sim, _| {
                    let dock = payload
                        .as_any_mut()
                        .and_then(|a| a.downcast_mut::<SupplyWarehouseDockUpdate>());
                    match dock {
                        Some(dock) => {
                            dock.set_cash_value(sim, cash);
                            true
                        }
                        None => false,
                    }
                },
            );
            if found == Ok(true) {
                return;
            }
        }
    }

    fn audio_length_ms(&self, event: &str) -> Real {
        let lengths = self.audio_lengths.borrow();
        if !lengths.answering {
            return 0.0;
        }
        lengths
            .known
            .get(&event.to_ascii_lowercase())
            .copied()
            .unwrap_or(0.0)
    }

    fn audio_length_known(&self, event: &str) -> bool {
        let mut lengths = self.audio_lengths.borrow_mut();
        if !lengths.answering || lengths.known.contains_key(&event.to_ascii_lowercase()) {
            return true;
        }
        if !lengths.requests.iter().any(|r| r == event) {
            lengths.requests.push(event.to_owned());
        }
        false
    }

    fn ui(&mut self, command: ScriptUiCommand) {
        self.ui.push(command);
    }

    fn exit_game(&mut self) {
        *self.exit_requested = true;
    }

    fn trigger_area_exists(&self, name: &str) -> bool {
        self.sim.terrain.trigger_area(name).is_some()
    }

    fn player_teams_in_order(&self, player: ScriptPlayer) -> Vec<ScriptTeamId> {
        self.player_teams(player)
            .into_iter()
            .map(|t| t.0 as ScriptTeamId)
            .collect()
    }

    fn team_entered_or_exited(&self, team: ScriptTeamId) -> bool {
        let id = team_id(team);
        self.sim.world.teams_entered_exited.contains(&id)
            || self
                .game
                .teams
                .team(id)
                .is_some_and(|t| t.entered_or_exited)
    }

    fn area_units(&self, team: ScriptTeamId, area: &str) -> Vec<AreaUnit> {
        self.team_members(team)
            .into_iter()
            .filter_map(|id| self.sim.script_area_unit(id, area))
            .collect()
    }

    fn unit_area(&self, unit: ObjectId, area: &str) -> UnitArea {
        self.sim.script_unit_area(unit, area)
    }

    fn object_is_kind(&self, id: ObjectId, kind: Int) -> bool {
        // `m_templates` order is the kind's bit.
        self.object(id).is_some_and(|o| {
            self.template_of(o)
                .is_some_and(|t| t.is_kind_of(KindOfType::from_i32(kind)) != 0)
        })
    }

    fn neutral_player(&self) -> Option<ScriptPlayer> {
        (self.sim.world.players.player_count() > 0).then_some(0)
    }

    fn player_from_mask(&self, mask: UnsignedShort) -> Option<ScriptPlayer> {
        self.sim.world.players.player_from_mask(mask)
    }

    fn object_is_discovered(&self, id: ObjectId, player: ScriptPlayer) -> bool {
        self.sim.script_discovered(id, player)
    }

    fn object_sights(&self, id: ObjectId, player: ScriptPlayer, wanted: &Sighting<'_>) -> bool {
        self.sim.script_sighted(id, player, wanted)
    }

    fn condition_object(&self, id: ObjectId) -> Option<ConditionObject> {
        let slot = self.slot(id)?;
        let record = self.sim.world.objects.get(slot)?;
        let module = |at| self.sim.world.modules.payload(at);
        let damage = record
            .body_slot
            .and_then(module)
            .and_then(|m| m.as_body())
            .and_then(|body| body.get_last_damage_info())
            .map(|info| LastDamage {
                source_id: info.input.source_id,
                source_template: info.input.source_template.clone(),
                source_player_mask: info.input.source_player_mask,
            });
        let contain = self.sim.contain_module(slot).and_then(|(m, ctx)| {
            let contain = m.as_contain()?;
            Some(ContainReading {
                count: contain.get_contain_count(&*self.sim, ctx),
                max: contain.get_contain_max(&*self.sim, ctx),
                entered_mask: contain.get_player_entered_mask(),
                garrisonable: contain.is_garrisonable(&*self.sim, ctx) != 0,
            })
        });
        let completed_path = record.ai_slot.map(|at| {
            let ai = module(at)
                .and_then(|m| m.as_any())
                .and_then(|a| a.downcast_ref::<AiUpdate>());
            if ai.is_none() {
                self.missing("completed waypoint of another AI module");
            }
            let id = ai?.completed_waypoint?;
            let logic = self.sim.terrain().terrain_logic()?;
            Some(logic.waypoint_by_id(id)?.path_labels.clone())
        });
        Some(ConditionObject {
            template: self
                .template_of(record)
                .map_or_else(String::new, |t| t.get_name().to_string()),
            status: record.status.clone(),
            damage,
            contain,
            completed_path,
        })
    }

    fn has_special_power(&self, name: &str) -> bool {
        self.sim
            .rules
            .special_power_store
            .find_special_power_template(name)
            .is_some()
    }

    fn special_power_modules(&mut self, player: ScriptPlayer, name: &str) -> Vec<PowerModuleState> {
        let objects: Vec<ObjectId> = self
            .player_teams(player)
            .into_iter()
            .flat_map(|t| self.team_members(t.0 as ScriptTeamId))
            .collect();
        self.sim.script_special_power_modules(&objects, name)
    }

    fn fire_special_power_at_most_cost(
        &mut self,
        player: ScriptPlayer,
        power: &str,
        enemy: ScriptPlayer,
    ) {
        self.fire_at_most_cost(player, power, enemy);
    }

    fn tech_building_within(&self, player: ScriptPlayer, area: &str, distance: Real) -> bool {
        self.sim.script_tech_building_within(player, area, distance)
    }

    fn command_button_ready(
        &mut self,
        _team: &Parameter,
        found: Option<ScriptTeamId>,
        button: &Parameter,
        all: bool,
    ) -> bool {
        let Some(team) = found else {
            return false;
        };
        let members = self.team_members(team);
        self.sim
            .script_command_button_ready(&members, &button.string_val, all)
    }

    fn team_is_contained(
        &mut self,
        found: Option<ScriptTeamId>,
        _team: &Parameter,
        all: bool,
    ) -> bool {
        // `ScriptConditions::evaluateTeamIsContained`. (Its test for a unit that is leaving
        // is `contained && AI_EXIT`, which adds nothing to `contained`.)
        let Some(team) = found else {
            return false;
        };
        let members: Vec<_> = self.members(team_id(team)).to_vec();
        let mut any_considered = false;
        for slot in members {
            let contained = self
                .sim
                .world
                .objects
                .get(slot)
                .is_some_and(|o| o.contained_by.is_some());
            if contained {
                if !all {
                    return true;
                }
            } else if all {
                return false;
            }
            any_considered = true;
        }
        any_considered && all
    }

    fn unported_condition(&mut self, _condition: &Condition) -> bool {
        // The engine counts them by type.
        false
    }

    fn unported_action(&mut self, _action: &ScriptAction) {}

    fn ai_build_building(&mut self, player: ScriptPlayer, template: &str) {
        let ai_players = self.ai_players.get_mut();
        let (Some(ai), Some(p)) = (
            ai_players.get_mut(&player),
            self.sim.world.players.player_mut(player),
        ) else {
            return;
        };
        if ai.skirmish.is_none() {
            self.missing("AIPlayer::buildSpecificAIBuilding of a non-skirmish player");
            return;
        }
        let mut list = std::mem::take(&mut p.build_list);
        build_specific_ai_building(self.sim, ai, &mut list, template);
        if let Some(p) = self.sim.world.players.player_mut(player) {
            p.build_list = list;
        }
    }

    fn ai_build_by_supplies(
        &mut self,
        player: ScriptPlayer,
        current: Option<ScriptPlayer>,
        minimum_cash: Int,
        template: &str,
    ) {
        if !self.ai_players.get_mut().contains_key(&player) {
            return;
        }
        // `findSupplyCenter` weighs candidates against `getAiEnemy()`, which only a
        // skirmish AI has.
        let frame = self.sim.world.frame;
        let enemy = get_ai_enemy(&mut self.ai_players.borrow_mut(), self, frame, player);
        let enemy_center = enemy.map(|enemy| middle(&self.structure_positions(enemy)));
        // Anything but a cash generator goes up on the side facing
        // `TheScriptEngine->getSkirmishEnemyPlayer()`: the *script engine's* current
        // player's enemy, else the first human player. Not `player`'s `getAiEnemy`.
        let cash_generator = self
            .sim
            .rules
            .thing_factory
            .find_template_final(template)
            .is_none_or(|t| t.is_kind_of(KindOfType::CashGenerator) != FALSE);
        let towards_enemy = if cash_generator {
            None
        } else {
            current
                .and_then(|current| skirmish_enemy_of(current, self))
                .map(|enemy| middle(&self.structure_positions(enemy)))
        };
        let pathfind_extent = self
            .sim
            .terrain
            .terrain_logic()
            .map_or_else(Default::default, |t| t.maximum_pathfind_extent());
        let ai_players = self.ai_players.get_mut();
        let (Some(ai), Some(p)) = (
            ai_players.get_mut(&player),
            self.sim.world.players.player(player),
        ) else {
            return;
        };
        let mut copy = p.clone();
        let mut order = SupplyOrder {
            sim: self.sim,
            ai,
            player: &mut copy,
            enemy_center,
            towards_enemy,
            pathfind_extent,
        };
        build_by_supplies(&mut order, minimum_cash, template);
        self.keep_build_list(player, copy);
    }

    fn ai_build_building_nearest_team(
        &mut self,
        player: ScriptPlayer,
        template: &str,
        team: ScriptTeamId,
    ) {
        let pathfind_extent = self
            .sim
            .terrain
            .terrain_logic()
            .map_or_else(Default::default, |t| t.maximum_pathfind_extent());
        let ai_players = self.ai_players.get_mut();
        let (Some(ai), Some(p)) = (
            ai_players.get_mut(&player),
            self.sim.world.players.player(player),
        ) else {
            return;
        };
        let mut copy = p.clone();
        build_specific_building_nearest_team(
            self.sim,
            ai,
            &mut copy,
            template,
            team_id(team),
            &pathfind_extent,
        );
        self.keep_build_list(player, copy);
    }

    fn ai_build_upgrade(&mut self, player: ScriptPlayer, upgrade: &str) {
        let Some(p) = self.sim.world.players.player(player) else {
            return;
        };
        if !self.ai_players.get_mut().contains_key(&player) {
            return;
        }
        let list = p.build_list.clone();
        build_upgrade(self.sim, player, &list, upgrade);
    }

    fn ai_repair_structure(&mut self, player: ScriptPlayer, structure: ObjectId) {
        if let Some(ai) = self.ai_players.get_mut().get_mut(&player) {
            repair_structure(self.sim, ai, structure);
        }
    }

    fn ai_select_skillset(&mut self, player: ScriptPlayer, skillset: Int) {
        if let Some(ai) = self.ai_players.get_mut().get_mut(&player) {
            select_skillset(ai, skillset);
        }
    }

    fn ai_set_team_delay_seconds(&mut self, player: ScriptPlayer, delay: Int) {
        if let Some(ai) = self.ai_players.get_mut().get_mut(&player) {
            ai.team_seconds = delay;
        }
    }

    fn ai_guard_supply_center(
        &mut self,
        player: ScriptPlayer,
        current: Option<ScriptPlayer>,
        team: ScriptTeamId,
        min_supplies: Int,
    ) {
        if !self.ai_players.get_mut().contains_key(&player) {
            return;
        }
        let enemy_center =
            supply_guard_enemy_center(self.sim, &mut self.ai_players.borrow_mut(), self, player);
        // `guardSupplyCenter` faces `getSkirmishEnemyPlayer()`, not `getAiEnemy()`.
        let towards_enemy = current
            .and_then(|current| skirmish_enemy_of(current, self))
            .map(|enemy| middle(&self.structure_positions(enemy)));
        let pathfind_extent = self
            .sim
            .terrain
            .terrain_logic()
            .map_or_else(Default::default, |t| t.maximum_pathfind_extent());
        let ai_players = self.ai_players.get_mut();
        let (Some(ai), Some(p)) = (
            ai_players.get_mut(&player),
            self.sim.world.players.player(player),
        ) else {
            return;
        };
        let mut copy = p.clone();
        guard_supply_center(
            self.sim,
            ai,
            &mut copy,
            enemy_center,
            towards_enemy,
            pathfind_extent,
            team_id(team),
            min_supplies,
        );
        self.keep_build_list(player, copy);
    }

    fn ai_build_base_defense(&mut self, player: ScriptPlayer, flank: bool) {
        let pathfind_extent = self
            .sim
            .terrain
            .terrain_logic()
            .map_or_else(Default::default, |t| t.maximum_pathfind_extent());
        if let Some(ai) = self.ai_players.get_mut().get_mut(&player) {
            build_ai_base_defense(
                self.sim,
                ai,
                player,
                flank,
                &pathfind_extent,
            );
        }
    }

    fn ai_build_base_defense_structure(
        &mut self,
        player: ScriptPlayer,
        template: &str,
        flank: bool,
    ) {
        let pathfind_extent = self
            .sim
            .terrain
            .terrain_logic()
            .map_or_else(Default::default, |t| t.maximum_pathfind_extent());
        if let Some(ai) = self.ai_players.get_mut().get_mut(&player) {
            build_ai_base_defense_structure(
                self.sim,
                ai,
                player,
                template,
                flank,
                &pathfind_extent,
            );
        }
    }

    fn ai_is_supply_source_safe(&self, player: ScriptPlayer, min_supplies: Int) -> bool {
        if !self.ai_players.borrow().contains_key(&player) {
            return true;
        }
        let frame = self.sim.world.frame;
        let enemy = get_ai_enemy(&mut self.ai_players.borrow_mut(), self, frame, player);
        let enemy_center = enemy.map(|enemy| middle(&self.structure_positions(enemy)));
        let pathfind_extent = self
            .sim
            .terrain
            .terrain_logic()
            .map_or_else(Default::default, |t| t.maximum_pathfind_extent());
        let mut ai_players = self.ai_players.borrow_mut();
        let Some(ai) = ai_players.get_mut(&player) else {
            return true;
        };
        let Some(p) = self.sim.world.players.player(player) else {
            return true;
        };
        let mut player_copy = p.clone();
        let order = SupplyOrder {
            sim: self.sim,
            ai,
            player: &mut player_copy,
            enemy_center,
            towards_enemy: None,
            pathfind_extent,
        };
        is_supply_source_safe(&order, min_supplies)
    }

    fn ai_is_supply_source_attacked(&self, player: ScriptPlayer) -> bool {
        self.ai_players
            .borrow_mut()
            .get_mut(&player)
            .is_some_and(|ai| is_supply_source_attacked(self.sim, ai))
    }

    fn ai_build_team(&mut self, team_name: &str) {
        flush_pending_team_member_moves(self.sim, self.game.teams);
        let Some(proto_id) = self
            .game
            .teams
            .find_team_prototype(team_name, &mut self.sim.rules.name_keys)
        else {
            return;
        };
        let Some(player) = self.game.teams.prototype(proto_id).map(|p| p.owner) else {
            return;
        };
        if !self.ai_players.get_mut().contains_key(&player) {
            return;
        }
        build_specific_ai_team_with_env(
            self.sim,
            self.ai_players.get_mut(),
            self.game.teams,
            self.game.stores,
            self.game.waypoints,
            &mut self.destroyed_teams,
            player,
            proto_id,
            true,
        );
    }

    fn ai_recruit_team(&mut self, team_name: &str, recruit_radius: Real) {
        flush_pending_team_member_moves(self.sim, self.game.teams);
        let Some(proto_id) = self
            .game
            .teams
            .find_team_prototype(team_name, &mut self.sim.rules.name_keys)
        else {
            return;
        };
        let Some(player) = self.game.teams.prototype(proto_id).map(|p| p.owner) else {
            return;
        };
        if !self.ai_players.get_mut().contains_key(&player) {
            return;
        }
        recruit_specific_ai_team_with_env(
            self.sim,
            self.ai_players.get_mut(),
            self.game.teams,
            self.game.stores,
            self.game.waypoints,
            &mut self.destroyed_teams,
            player,
            proto_id,
            recruit_radius,
        );
    }

    fn take_pending_team_actions(&mut self) -> Vec<(String, Option<ScriptTeamId>)> {
        std::mem::take(&mut self.sim.world.pending_team_actions)
            .into_iter()
            .map(|(name, team)| (name, team.map(|t| t.0 as ScriptTeamId)))
            .collect()
    }
}

/// The middle of `getPlayerStructureBounds`, all zero without structures.
fn middle(positions: &[Coord3D]) -> Coord2D {
    let first = positions.first().copied().unwrap_or_default();
    let (mut lo, mut hi) = ((first.x, first.y), (first.x, first.y));
    for p in positions {
        if p.x < lo.0 {
            lo.0 = p.x;
        }
        if p.y < lo.1 {
            lo.1 = p.y;
        }
        if p.x > hi.0 {
            hi.0 = p.x;
        }
        if p.y > hi.1 {
            hi.1 = p.y;
        }
    }
    Coord2D {
        x: (lo.0 + hi.0) * 0.5,
        y: (lo.1 + hi.1) * 0.5,
    }
}

impl EnemyView for LiveWorld<'_> {
    fn player_count(&self) -> Int {
        self.sim.world.players.player_count()
    }

    fn is_enemy(&self, player: PlayerIndex, other: PlayerIndex) -> bool {
        let (Some(own), Some(team)) = (self.player(player), self.default_team(other)) else {
            return false;
        };
        own.relationship(Some(team), Some(other)) == Relationship::Enemies
    }

    fn has_any_objects(&self, player: PlayerIndex) -> bool {
        self.player_has_any_objects(player)
    }

    fn has_any_units(&self, player: PlayerIndex) -> bool {
        self.player_teams(player)
            .into_iter()
            .any(|t| self.team_has(t.0 as ScriptTeamId, true))
    }

    fn has_any_build_facility(&self, player: PlayerIndex) -> bool {
        self.player_has_any_build_facility(player)
    }

    fn structure_positions(&self, player: PlayerIndex) -> Vec<Coord3D> {
        self.player_objects(player)
            .filter(|o| self.is_kind(o, KindOfType::Structure))
            .map(|o| *o.thing.get_position())
            .collect()
    }
}

/// What `updateTeamStates` and `addScience` need during a frame. Everything of
/// the game start is not reached from them and is counted if it is.
pub(crate) struct FramePlayers<'a> {
    pub(crate) world: &'a mut SimWorld,
    pub(crate) ai_players: &'a mut BTreeMap<Int, AiPlayer>,
    pub(crate) waypoints: &'a [(String, Coord3D)],
    pub(crate) unported: &'a mut BTreeMap<&'static str, u64>,
    pub(crate) destroyed_teams: &'a mut Vec<TeamId>,
    /// Where `runScript` calls wait for the engine; `None` where no engine runs
    /// them, which counts them as unported.
    pub(crate) team_scripts: Option<&'a mut Vec<(String, TeamId)>>,
    /// What saving a player's AI and tunnels also reads; `None` outside a save.
    pub(crate) save_sources: Option<SaveSources<'a>>,
    /// `AIData::m_teamSeconds`, which a new `AIPlayer` starts with.
    pub(crate) team_seconds: Int,
}

/// What `FramePlayers` answers from while a game is saved or loaded.
#[derive(Clone, Copy)]
pub(crate) struct SaveSources<'a> {
    pub(crate) things: &'a ThingFactory,
    /// `None` while the team factory itself is saved or loaded.
    pub(crate) teams: Option<&'a TeamFactory>,
    pub(crate) upgrades: &'a UpgradeCenter,
    pub(crate) terrain: Option<&'a crate::terrain::terrain_logic::TerrainLogic>,
}

impl FramePlayers<'_> {
    fn missing(&mut self, call: &'static str) {
        *self.unported.entry(call).or_insert(0) += 1;
    }

    fn member(&self, object: ObjectId) -> Option<(ObjectSlot, &ObjectRecord)> {
        let slot = self.world.objects.slot_by_id(object)?;
        Some((slot, self.world.objects.get(slot)?))
    }
}

impl PlayerWorld for FramePlayers<'_> {
    fn frame(&self) -> UnsignedInt {
        self.world.frame
    }
    fn starting_cash(&self) -> UnsignedInt {
        0
    }
    fn is_network(&self) -> bool {
        false
    }
    fn game_slot_occupied(&self, _slot: usize) -> bool {
        false
    }
    fn global_difficulty(&self) -> Int {
        self.world.global_difficulty
    }
    fn force_skirmish_ai(&self) -> bool {
        false
    }
    fn general_name(&self) -> Vec<u16> {
        Vec::new()
    }
    fn waypoint_location(&self, name: &str) -> Option<Coord3D> {
        self.waypoints
            .iter()
            .find(|(n, _)| n == name)
            .map(|&(_, p)| p)
    }
    fn waypoint_exists(&self, id: UnsignedInt) -> bool {
        // Only a load asks.
        self.save_sources
            .and_then(|s| s.terrain)
            .is_some_and(|t| t.waypoint_by_id(id).is_some())
    }
    fn becoming_local_player(&mut self, _player: PlayerIndex, _yes: bool) {}
    fn local_player_update(&mut self, _player: PlayerIndex) {}
    /// `Player::setPlayerType` makes the computer player's `AIPlayer` (the frame runs its
    /// `update` through the session's player hook, so `ai_update` has nothing to do).
    fn create_ai(&mut self, player: PlayerIndex, kind: AiKind) {
        let frame = self.world.frame as Int;
        let difficulty = self.world.global_difficulty;
        let ai = AiPlayer::new(kind, player, frame, difficulty, self.team_seconds);
        self.ai_players.insert(player, ai);
    }
    /// `Player::deleteAi`.
    fn delete_ai(&mut self, player: PlayerIndex) {
        self.ai_players.remove(&player);
    }
    /// `AIPlayer::setAIDifficulty`.
    fn set_ai_difficulty(&mut self, player: PlayerIndex, difficulty: Int) {
        if let Some(ai) = self.ai_players.get_mut(&player) {
            ai.difficulty = difficulty;
        }
    }
    fn ai_update(&mut self, _player: PlayerIndex) {}
    fn ai_new_map(&mut self, _player: PlayerIndex) {
        self.missing("AIPlayer::newMap");
    }
    fn ai_pre_team_destroy(&mut self, player: PlayerIndex, team: TeamId) {
        ai_pre_team_destroy(self.ai_players, player, team);
    }
    fn qualify_skirmish_scripts(&mut self, _sides: &mut SidesList, _copy: &SkirmishScripts<'_>) {
        self.missing("Player::initFromDict");
    }
    fn create_economy_trackers(&mut self, _player: PlayerIndex) {}
    fn delete_economy_trackers(&mut self, _player: PlayerIndex) {}
    fn academy_init(&mut self, _player: PlayerIndex) {}
    fn academy_update(&mut self, _player: PlayerIndex) {}
    fn academy_record_income(&mut self, _player: PlayerIndex) {
        self.missing("AcademyStats::recordIncome");
    }
    fn power_brownout_changed(&mut self, _player: PlayerIndex, _brownout: bool) {
        self.missing("Player::onPowerBrownOutChange");
    }
    // `grant_science` brings the world up to date itself.
    fn science_added(&mut self, _player: PlayerIndex, _science: ScienceType) {}
    // Only a load asks.
    fn score_template(&self, name: &str) -> Option<ScoreTemplateDesc> {
        let t = self.save_sources?.things.find_template(name)?;
        let id = u32::from(t.get_template_id());
        Some(ScoreTemplateDesc {
            id,
            name: t.get_name().to_owned(),
            kind_of: t.kindof.clone(),
            equivalent_root_id: t.reskinned_from_id.map_or(id, u32::from),
        })
    }
    fn upgrade_masks(&self) -> Vec<(String, UpgradeMaskType)> {
        // Only a save or load asks, so nothing is listed outside one.
        let templates = self.save_sources.map(|s| s.upgrades.templates());
        templates
            .unwrap_or_default()
            .iter()
            .map(|u| (u.upgrade_name().to_owned(), u.upgrade_mask().clone()))
            .collect()
    }
    fn notify_team_created(&mut self, players: &PlayerList, teams: &TeamFactory, team: TeamId) {
        sync_team_to_sim_world(self.world, players, teams, team);
    }
    fn notify_team_destroyed(&mut self, team: TeamId) {
        self.destroyed_teams.push(team);
    }
    /// `~Team`: `while ((tm = getFirstItemIn_TeamMemberList()) != nullptr) tm->setTeam(nullptr)`.
    /// The members left are the dead ones `TEAM_DELETE_LIVING` spares and what a team that
    /// is dropped still holds; the frame detaches them (`detach_destroyed_team_members`),
    /// as the objects are the simulation's.
    fn detach_member(&mut self, object: ObjectId) {
        let team = self
            .world
            .objects
            .slot_by_id(object)
            .and_then(|s| self.world.objects.get(s))
            .map(|o| o.team_id);
        if let Some(team) = team {
            self.world.detached_team_members.push((object, team));
        }
    }
    fn member_changed_player(&mut self, _object: ObjectId, _old: PlayerIndex, _new: PlayerIndex) {
        // `SimContext::set_team_controlling_player` runs the captures once the
        // player lists have moved.
    }
    fn execute_team_create_actions(
        &mut self,
        _players: &mut PlayerList,
        _teams: &mut TeamFactory,
        condition: &str,
    ) {
        if !condition.is_empty() {
            self.world
                .pending_team_actions
                .push((condition.to_owned(), None));
        }
    }
    fn duplicate_script(&mut self, _name: &str) -> Option<UnsignedInt> {
        self.missing("team generic script");
        None
    }
    fn evaluate_script(
        &mut self,
        _players: &mut PlayerList,
        _teams: &mut TeamFactory,
        _script: UnsignedInt,
        _team: TeamId,
    ) -> bool {
        self.missing("team generic script");
        false
    }
    fn script_is_one_shot(&self, _script: UnsignedInt) -> bool {
        false
    }
    fn execute_script_action(
        &mut self,
        _players: &mut PlayerList,
        _teams: &mut TeamFactory,
        _script: UnsignedInt,
        _team: TeamId,
    ) {
        self.missing("team generic script");
    }
    fn run_script(
        &mut self,
        _players: &mut PlayerList,
        _teams: &mut TeamFactory,
        name: &str,
        team: TeamId,
    ) {
        // The reference asks for every unset script name too.
        if name.is_empty() {
            return;
        }
        match &mut self.team_scripts {
            Some(scripts) => scripts.push((name.to_owned(), team)),
            None => self.missing("ScriptEngine::runScript"),
        }
    }
    fn member_is_effectively_dead(&self, object: ObjectId) -> bool {
        self.member(object)
            .is_some_and(|(_, o)| o.is_effectively_dead() != FALSE)
    }
    fn member_ai_idle(&self, object: ObjectId) -> Option<bool> {
        let (_, record) = self.member(object)?;
        let ai = record.ai_slot?;
        self.world
            .modules
            .payload(ai)
            .and_then(|m| m.as_ai())
            .map(|ai| ai.is_idle() != FALSE)
    }
    fn member_sees_enemy(&mut self, object: ObjectId) -> bool {
        self.world.team_sightings.get(&object).copied().unwrap_or(false)
    }
    fn xfer_player_part(
        &mut self,
        player: PlayerIndex,
        part: PlayerPart,
        xfer: &mut dyn Xfer,
    ) -> Result<(), XferError> {
        let sources = self.save_sources.ok_or(XferError::InvalidData)?;
        let thing_factory = sources.things;
        let teams = sources.teams.ok_or(XferError::InvalidData)?;
        PlayerParts {
            ai_players: self.ai_players,
            tunnel_trackers: &mut self.world.tunnel_trackers,
            thing_factory: Some(thing_factory),
            teams: Some(teams),
        }
        .xfer(player, part, xfer)
    }
}

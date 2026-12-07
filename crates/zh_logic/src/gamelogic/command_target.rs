//! The world side of `PKT-044` (`GameLogic::logicMessageDispatcher`): the
//! [`CommandTarget`] over a [`SimContext`], with the `AIGroup` the dispatcher
//! builds for each in-game command and the handlers of the group orders. The
//! dispatcher itself is `zh_common`, which cannot see the world.
//!
//! Golden vectors: `docs/golden_vectors/PKT-423.json` runs commands through the
//! unmodified dispatcher with real selections
//! (`crates/zh_logic/tests/ai/golden_pkt423_ai_group.rs`).
//!
//! The selections and hotkey squads are `Player` members; they are held in
//! `SimWorld::player_squads`, which [`deselect_object`] also changes. What
//! nothing carries out is listed in [`CommandState::not_carried_out`].

use crate::ai::ai_group::{self, GroupId, PowerTarget, NO_MAX_SHOTS_LIMIT};
use crate::arena::{ObjectSlot, ThingTemplateId};
use crate::economy::MAX_PLAYER_COUNT;
use crate::modules::module::CommandSourceType;
use crate::modules::update::ai_update::{AiCommandParms, AiCommandType};
use crate::object::weapon_set::{WeaponLockType, WeaponSlotType};
use crate::player::build_assistant::{build_object_line_now, build_object_with_dozer};
use crate::player::science_purchase::attempt_to_purchase_science;
use crate::player::squad::{self, PlayerSquads};
use crate::player::team::TeamFactory;
use crate::rules::player_template::PlayerTemplateStore;
use crate::scripts::victory_conditions::{
    are_allies, beacon_template_name, kill_player, transfer_player_assets,
};
use crate::rules::kind_of::KindOfType;
use crate::scripts::script_engine::ScriptEngine;
use crate::sim::SimContext;
use std::collections::BTreeMap;
use zh_common::io::recorder::{
    ReplayCommand, MSG_BEGIN_NETWORK_MESSAGES, MSG_END_NETWORK_MESSAGES, MSG_LOGIC_CRC,
};
use zh_common::math::Coord3D;
use zh_common::runtime::game_logic_dispatch::{self as dispatcher, CommandTarget};
use zh_common::types::{Bool, Int, NameKeyType, ObjectId, Relationship, UnsignedShort, FALSE};
use crate::rules::object_status_types::ObjectStatusType;
use crate::sim::BeaconEvent;
use crate::sim::prelude::*;

pub const MSG_DO_WEAPON: Int = 1037;
pub const MSG_DO_WEAPON_AT_LOCATION: Int = 1038;
pub const MSG_DO_WEAPON_AT_OBJECT: Int = 1039;
pub const MSG_DOZER_CONSTRUCT: Int = 1049;
pub const MSG_DOZER_CONSTRUCT_LINE: Int = 1050;
pub const MSG_DOZER_CANCEL_CONSTRUCT: Int = 1051;
pub const MSG_PLACE_BEACON: Int = 1089;
pub const MSG_REMOVE_BEACON: Int = 1090;
pub const MSG_SET_BEACON_TEXT: Int = 1091;
pub const MSG_SELF_DESTRUCT: Int = 1093;
pub const MSG_EXIT: Int = 1053;
pub const MSG_EVACUATE: Int = 1054;
pub const MSG_EXECUTE_RAILED_TRANSPORT: Int = 1055;
pub const MSG_COMBATDROP_AT_LOCATION: Int = 1056;
pub const MSG_COMBATDROP_AT_OBJECT: Int = 1057;
pub const MSG_DO_ATTACK_OBJECT: Int = 1059;
pub const MSG_DO_FORCE_ATTACK_OBJECT: Int = 1060;
pub const MSG_DO_FORCE_ATTACK_GROUND: Int = 1061;
pub const MSG_GET_REPAIRED: Int = 1062;
pub const MSG_GET_HEALED: Int = 1063;
pub const MSG_DO_REPAIR: Int = 1064;
pub const MSG_RESUME_CONSTRUCTION: Int = 1065;
pub const MSG_ENTER: Int = 1066;
pub const MSG_DOCK: Int = 1067;
pub const MSG_DO_MOVETO: Int = 1068;
pub const MSG_DO_ATTACKMOVETO: Int = 1069;
pub const MSG_DO_FORCEMOVETO: Int = 1070;
pub const MSG_ADD_WAYPOINT: Int = 1071;
pub const MSG_DO_GUARD_POSITION: Int = 1072;
pub const MSG_DO_GUARD_OBJECT: Int = 1073;
pub const MSG_DO_STOP: Int = 1074;
pub const MSG_DO_SCATTER: Int = 1075;
pub const MSG_INTERNET_HACK: Int = 1076;
pub const MSG_DO_CHEER: Int = 1077;
pub const MSG_TOGGLE_OVERCHARGE: Int = 1078;
pub const MSG_SWITCH_WEAPONS: Int = 1079;
pub const MSG_DO_SPECIAL_POWER_OVERRIDE_DESTINATION: Int = 1086;
pub const MSG_DO_SALVAGE: Int = 1087;
pub const MSG_CREATE_FORMATION: Int = 1094;
pub const MSG_SET_MINE_CLEARING_DETAIL: Int = 1096;
pub const MSG_ENABLE_RETALIATION_MODE: Int = 1097;

/// Network messages the dispatcher gets and changes nothing in the simulation for:
/// `SELECTED_GROUP_COMMAND`, `DO_ATTACKSQUAD`, the deprecated area selection, the
/// ability hints (1080 to 1085), closing a popup and the replay camera. The ones
/// but the camera still make and destroy the command's group.
const NO_LOGIC_MESSAGES: [Int; 11] = [
    1005, 1036, 1058, 1080, 1081, 1082, 1083, 1084, 1085, 1088, 1092,
];

/// What the dispatcher keeps between commands.
#[derive(Debug, Clone)]
pub struct CommandState {
    /// `isInGame`.
    pub in_game: bool,
    /// The types of the commands nothing here carries out, in arrival order.
    pub not_carried_out: Vec<Int>,
    /// `(message type, number)` of every order naming a science or upgrade key,
    /// or a thing template id, that the loaded rules do not have. The reference
    /// ignores such an order, which in a replay of the same data means the
    /// port's numbering differs.
    pub unknown_names: Vec<(Int, Int)>,
    /// Calls a carried out order made into code that is not ported, by name.
    pub unported: BTreeMap<&'static str, u32>,
}

impl Default for CommandState {
    fn default() -> Self {
        Self {
            in_game: true,
            not_carried_out: Vec::new(),
            unknown_names: Vec::new(),
            unported: BTreeMap::new(),
        }
    }
}

/// The selections `startNewGame` made (`GameStart::selections`), into
/// `SimWorld::player_squads`.
pub fn select_at_start(squads: &mut BTreeMap<Int, PlayerSquads>, selections: &[(Int, ObjectId)]) {
    for &(player, object) in selections {
        let selection = &mut squads.entry(player).or_default().selection;
        selection.ids.push(object.0 as u32);
    }
}

/// The part of `GameLogic::selectObject` the simulation sees. An object that is not
/// mass-selectable joins no selection; otherwise, for every player the mask names, in
/// list order, a new group is made holding the object (which leaves the group it was
/// in), and it becomes that player's selection (`setCurrentlySelectedAIGroup`) or is
/// added to it (`addAIGroupToCurrentSelection`); then the group is emptied, and so
/// destroyed. Each player takes a group id.
pub fn select_object(
    sim: &mut SimContext,
    object: ObjectId,
    create_new: Bool,
    player_mask: UnsignedShort,
) {
    let Some(slot) = sim.find_object(object) else {
        return;
    };
    let mass_selectable = squad::is_selectable(sim, object)
        && sim.object_is_kind_of(slot, KindOfType::Structure) == 0;
    if !mass_selectable && create_new == FALSE {
        return;
    }
    for player in 0..MAX_PLAYER_COUNT as Int {
        if player_mask & (1 << player) == 0 {
            continue;
        }
        let group = ai_group::create_group(sim);
        ai_group::add(sim, group, object);
        let members = ai_group::member_ids(sim, group);
        let selection = &mut sim.world.player_squads.entry(player).or_default().selection;
        if create_new != FALSE {
            selection.ids = members.iter().map(|id| id.0 as u32).collect();
        } else {
            selection.ids.extend(members.iter().map(|id| id.0 as u32));
        }
        ai_group::destroy_group(sim, group);
    }
}

/// The part of `GameLogic::deselectObject` the simulation sees. For every player
/// the mask names, in list order, a new group is made of that player's selection
/// and the object taken out of it; what is left becomes the selection and the
/// group is destroyed. Every slot of the player list counts, in the game or not,
/// so `PLAYERMASK_ALL` takes sixteen group ids, and every selected object leaves
/// the group it was in.
pub fn deselect_object(sim: &mut SimContext, object: ObjectId, player_mask: UnsignedShort) {
    for player in 0..UnsignedShort::BITS as Int {
        if player_mask & (1 << player) == 0 {
            continue;
        }
        let group = ai_group::create_group(sim);
        let mut selection = sim
            .world
            .player_squads
            .get(&player)
            .map(|s| s.selection.clone())
            .unwrap_or_default();
        squad::ai_group_from_squad(&mut selection, sim, group);
        if ai_group::remove(sim, group, object) {
            selection.ids.clear();
        } else {
            selection.ids.clear();
            squad::squad_from_ai_group(&mut selection, sim, group);
            ai_group::destroy_group(sim, group);
        }
        if let Some(squads) = sim.world.player_squads.get_mut(&player) {
            squads.selection = selection;
        }
    }
}

/// The parts of a game outside the sim that orders reach.
pub struct CommandGame<'a> {
    pub scripts: &'a mut ScriptEngine,
    /// What the orders that move a player's assets need: without it
    /// `MSG_SELF_DESTRUCT` and `MSG_REMOVE_BEACON` are not carried out.
    pub players: Option<CommandPlayers<'a>>,
}

/// The team instances and the player templates (`Player::getPlayerTemplate`).
pub struct CommandPlayers<'a> {
    pub teams: &'a mut TeamFactory,
    pub templates: &'a PlayerTemplateStore,
    /// `TheMultiplayerSettings->getMaxBeaconsPerPlayer()`.
    pub max_beacons_per_player: Int,
}

struct SimCommands<'a> {
    sim: &'a mut SimContext,
    game: Option<CommandGame<'a>>,
    state: &'a mut CommandState,
    /// `currentlySelectedGroup`.
    group: Option<GroupId>,
}

/// `logicMessageDispatcher` over the world alone: an order that needs the rest
/// of the game is listed in [`CommandState::not_carried_out`].
pub fn dispatch_command(sim: &mut SimContext, state: &mut CommandState, msg: &ReplayCommand) {
    dispatch(sim, None, state, msg);
}

/// `logicMessageDispatcher` over a whole game.
pub fn dispatch_game_command(
    sim: &mut SimContext,
    game: CommandGame<'_>,
    state: &mut CommandState,
    msg: &ReplayCommand,
) {
    dispatch(sim, Some(game), state, msg);
}

fn dispatch(
    sim: &mut SimContext,
    game: Option<CommandGame<'_>>,
    state: &mut CommandState,
    msg: &ReplayCommand,
) {
    let player = msg.player_index;
    // `PlayerList` holds a `Player` for every index in range, in the game or not.
    if !usize::try_from(player).is_ok_and(|p| p < MAX_PLAYER_COUNT) {
        return;
    }
    let mut group = None;
    if state.in_game
        && (MSG_BEGIN_NETWORK_MESSAGES..=MSG_END_NETWORK_MESSAGES).contains(&msg.msg_type)
        && msg.msg_type != MSG_LOGIC_CRC
        && msg.msg_type != dispatcher::MSG_SET_REPLAY_CAMERA
    {
        let new = ai_group::create_group(sim);
        if let Some(mut squads) = sim.world.player_squads.remove(&player) {
            squad::ai_group_from_squad(&mut squads.selection, sim, new);
            sim.world.player_squads.insert(player, squads);
        }
        if ai_group::member_ids(sim, new).is_empty() {
            ai_group::destroy_group(sim, new);
        } else if !ai_group::remove_any_not_owned_by(sim, new, player) {
            group = Some(new);
        }
    }
    dispatcher::dispatch(
        &mut SimCommands {
            sim,
            game,
            state,
            group,
        },
        msg,
    );
    // Retail destroys the group of the command once it has been carried out.
    if let Some(group) = group {
        ai_group::destroy_group(sim, group);
    }
}

/// The messages `onDoMoveto`, `onDoForcemoveto` and `onAddWaypoint` handle.
fn is_move_order(msg_type: Int) -> bool {
    matches!(
        msg_type,
        MSG_DO_MOVETO | MSG_DO_SALVAGE | MSG_DO_FORCEMOVETO | MSG_ADD_WAYPOINT
    )
}

fn object_id(raw: u32) -> ObjectId {
    ObjectId(raw as Int)
}

fn coord(raw: [f32; 3]) -> Coord3D {
    Coord3D::new(raw[0], raw[1], raw[2])
}

impl SimCommands<'_> {
    fn slot(&self, id: u32) -> Option<ObjectSlot> {
        self.sim.find_object(object_id(id))
    }

    /// The live object an argument names.
    fn target(&self, msg: &ReplayCommand, index: usize) -> Option<ObjectId> {
        let id = msg.arg(index).as_object_id();
        self.slot(id).map(|_| object_id(id))
    }

    fn owned_by(&self, id: ObjectId, player: Int) -> bool {
        self.sim
            .find_object(id)
            .and_then(|slot| self.sim.object(slot))
            .and_then(|o| self.sim.controlling_player(o.team_id))
            == Some(player)
    }

    fn skip(&mut self, msg: &ReplayCommand) {
        self.state.not_carried_out.push(msg.msg_type);
    }

    fn unknown(&mut self, msg: &ReplayCommand, number: Int) {
        self.state.unknown_names.push((msg.msg_type, number));
    }

    /// `TheUpgradeCenter->findUpgradeByKey` for an order; reports an unknown key.
    fn upgrade_key(&mut self, msg: &ReplayCommand, raw: u32) -> Option<NameKeyType> {
        let key = NameKeyType(raw as Int);
        let upgrades = &self.sim.rules.upgrade_center;
        if upgrades.find_upgrade_by_key(key).is_none() {
            self.unknown(msg, key.0);
            return None;
        }
        Some(key)
    }

    /// `TheThingFactory->findByTemplateID` for an order (an `UnsignedShort`);
    /// reports an unknown id.
    fn template_id(&mut self, msg: &ReplayCommand, raw: Int) -> Option<ThingTemplateId> {
        let id = raw as UnsignedShort;
        if self.sim.rules.thing_factory.find_by_template_id(id).is_none() {
            self.unknown(msg, raw);
            return None;
        }
        Some(ThingTemplateId(u32::from(id)))
    }

    fn release_locks(&mut self, group: GroupId) {
        ai_group::release_weapon_lock(self.sim, group, WeaponLockType::LockedTemporarily);
    }

    fn lock(&mut self, group: GroupId, weapon: Int, lock: WeaponLockType) -> bool {
        WeaponSlotType::from_i32(weapon)
            .is_some_and(|w| ai_group::set_weapon_lock(self.sim, group, w, lock))
    }

    /// A group of the one object a command names, destroyed afterwards.
    fn with_group_of(&mut self, source: ObjectId, f: impl FnOnce(&mut SimContext, GroupId)) {
        let group = ai_group::create_group(self.sim);
        ai_group::add(self.sim, group, source);
        f(self.sim, group);
        ai_group::destroy_group(self.sim, group);
    }

    fn special_power(&mut self, source: u32, power: u32, target: PowerTarget, options: u32) {
        if self.slot(source).is_some() {
            self.with_group_of(object_id(source), |sim, group| {
                ai_group::group_do_special_power(sim, group, power, target, options);
            });
        } else if let Some(group) = self.group {
            ai_group::group_do_special_power(self.sim, group, power, target, options);
        }
    }

    /// `onEnableRetaliationMode`. Retail takes the player from the message's first
    /// argument; without retail compatibility a player sets only their own mode.
    fn enable_retaliation(&mut self, msg: &ReplayCommand) {
        if !self.is_player(msg.player_index) {
            return;
        }
        let (player, on) = if cfg!(feature = "retail-crc") {
            (msg.arg(0).as_int(), msg.arg(1).bytes[0])
        } else {
            // `getArgument(0)->boolean` is the union's first byte, kept as it is: a
            // retail-shaped message (player index, flag) read here stores the index.
            (msg.player_index, msg.arg(0).bytes[0])
        };
        self.sim.set_retaliation_mode(player, on);
    }

    /// `onDozerConstruct`: the first object of the selection builds.
    fn dozer_construct(&mut self, msg: &ReplayCommand) {
        let Some(template) = self.template_id(msg, msg.arg(0).as_int()) else {
            return;
        };
        let Some(dozer) = self
            .group
            .and_then(|g| ai_group::member_ids(self.sim, g).first().copied())
            .and_then(|id| self.sim.find_object(id))
        else {
            return;
        };
        let location = coord(msg.arg(1).as_location());
        let angle = msg.arg(2).as_real();
        let unported = &mut self.state.unported;
        if msg.msg_type == MSG_DOZER_CONSTRUCT {
            build_object_with_dozer(self.sim, unported, dozer, template, &location, angle);
        } else {
            // The end of the line is the fourth argument.
            let end = coord(msg.arg(3).as_location());
            build_object_line_now(self.sim, unported, dozer, template, &location, &end, angle);
        }
    }

    /// The player whose beacon the object is: its controller, when the object is
    /// the beacon of that player's template.
    fn beacon_owner(&self, templates: &PlayerTemplateStore, slot: ObjectSlot) -> Option<Int> {
        let sim = &*self.sim;
        let object = sim.object(slot)?;
        let owner = sim.controlling_player(object.team_id)?;
        let name = beacon_template_name(sim, templates, owner)?;
        let factory = &sim.rules.thing_factory;
        let beacon = factory.find_template_final(&name)?;
        let own = object.thing.template_override().get_final(factory)?;
        (own.is_equivalent_to(beacon) != FALSE).then_some(owner)
    }

    /// `onPlaceBeacon`: the player's beacon is made at the place (the nearest point of the map's
    /// edge when it is off the map), unless the player has the most the settings allow, has been
    /// defeated, or has no beacon template. The messages, sounds and radar event the reference
    /// raises are [`BeaconEvent`]s for the client; an enemy's beacon is hidden from the local
    /// player (`BeaconClientUpdate::hideBeacon`).
    fn place_beacon(&mut self, msg: &ReplayCommand) {
        let player = msg.player_index;
        let Some(players) = self.game.as_mut().and_then(|g| g.players.as_mut()) else {
            self.skip(msg);
            return;
        };
        let (sim, teams, templates) = (&mut *self.sim, &mut *players.teams, players.templates);
        let max = players.max_beacons_per_player;
        // `getPlayerTemplate() == nullptr`: nothing happens, not even a message.
        let Some(name) = beacon_template_name(sim, templates, player) else {
            return;
        };
        let at = msg.arg(0).as_location();
        let mut pos = Coord3D::new(at[0], at[1], at[2]);
        let extent = CoreView::terrain_extent(sim);
        if extent.contains_within_coord2d(&zh_common::math::Coord2D { x: pos.x, y: pos.y }) == FALSE {
            pos = crate::spatial::terrain::find_closest_edge_point(&*sim.terrain, &extent, &pos);
        }
        let local = sim.world.players.local_player();
        let thing = sim.rules.thing_factory.find_template_id(&name);
        let defeated = sim
            .world
            .victory_conditions
            .has_single_player_been_defeated(sim, teams, player);
        let (Some(thing), false) = (thing, defeated) else {
            sim.world
                .beacon_events
                .push(BeaconEvent::PlacementFailed { player, pos });
            return;
        };
        // `Player::countObjectsByThingTemplate( 1, &thing, false, &count )`: objects under
        // construction do not count.
        let count = sim
            .player_object_slots(player)
            .into_iter()
            .filter(|&slot| {
                sim.world.objects.get(slot).is_some_and(|o| {
                    o.status
                        .test(ObjectStatusType::UnderConstruction.as_i32())
                        == FALSE
                })
            })
            .filter(|&slot| {
                let factory = &sim.rules.thing_factory;
                let Some(own) = sim
                    .world
                    .objects
                    .get(slot)
                    .and_then(|o| o.thing.template_override().get_final(factory))
                else {
                    return false;
                };
                let Some(target) = factory.find_by_template_id_final(thing.0 as u16) else {
                    return false;
                };
                own.is_equivalent_to(target) != FALSE
            })
            .count() as Int;
        if count >= max {
            if player == local {
                sim.world
                    .beacon_events
                    .push(BeaconEvent::TooMany { player, pos });
            }
            return;
        }
        let Some(&team) = sim.world.player_default_teams.get(&player) else {
            return;
        };
        let slot = sim.factory_new_object(thing, team);
        sim.set_object_position(slot, &pos);
        let Some(id) = sim.object(slot).map(|o| o.id) else {
            return;
        };
        let local_team = sim.world.players.player(local).and_then(|p| p.default_team);
        let local_observer = sim.world.players.player(local).is_some_and(|p| p.observer);
        let allied = player == local
            || sim.world.players.player(player).is_some_and(|p| {
                p.relationship(local_team, Some(local)) == Relationship::Allies
            });
        if allied || local_observer {
            let local_allied = are_allies(sim, local, player) || player == local;
            sim.world.beacon_events.push(BeaconEvent::Placed {
                player,
                beacon: id,
                pos,
                eva: local_allied,
            });
        } else {
            sim.world.hidden_beacons.insert(id);
        }
    }

    /// `onRemoveBeacon`: each beacon in the player's whole selection (so a teammate's
    /// beacon too) goes if it is the player's own, and is hidden from the local player
    /// otherwise.
    fn remove_beacon(&mut self, msg: &ReplayCommand) {
        let player = msg.player_index;
        let Some(templates) = self
            .game
            .as_ref()
            .and_then(|g| g.players.as_ref())
            .map(|p| p.templates)
        else {
            self.skip(msg);
            return;
        };
        // `getCurrentSelectionAsAIGroup`: the whole selection, not the owned part of it.
        let all = ai_group::create_group(self.sim);
        if let Some(mut squads) = self.sim.world.player_squads.remove(&player) {
            squad::ai_group_from_squad(&mut squads.selection, self.sim, all);
            self.sim.world.player_squads.insert(player, squads);
        }
        let selected: Vec<u32> = ai_group::member_ids(self.sim, all)
            .into_iter()
            .map(|id| id.0 as u32)
            .collect();
        ai_group::destroy_group(self.sim, all);
        for id in selected {
            let Some(slot) = self.slot(id) else {
                continue;
            };
            let Some(owner) = self.beacon_owner(templates, slot) else {
                continue;
            };
            if owner == player {
                // The owner is telling it to go away.
                LifecycleApi::destroy_object(self.sim, slot);
            } else if player == self.sim.world.players.local_player() {
                self.sim.world.hidden_beacons.insert(object_id(id));
            }
        }
    }

    /// `onSetBeaconText`: the text of the arguments (a wide character each; the
    /// terminating null adds nothing) is the caption of each selected object; no
    /// text clears it.
    fn set_beacon_text(&mut self, msg: &ReplayCommand) {
        let Some(group) = self.group else {
            return;
        };
        let units: Vec<u16> = (0..usize::from(msg.argument_count()))
            .map(|i| msg.arg(i).word(0) as u16)
            .filter(|&c| c != 0)
            .collect();
        let text = String::from_utf16_lossy(&units);
        for id in ai_group::member_ids(self.sim, group) {
            if self.sim.find_object(id).is_none() {
                continue;
            }
            if text.is_empty() {
                self.sim.world.drawable_captions.remove(&id);
            } else {
                self.sim.world.drawable_captions.insert(id, text.clone());
            }
        }
    }

    /// `onSelfDestruct`: the player dies. With the flag set, a living ally takes the
    /// assets over first.
    fn self_destruct(&mut self, msg: &ReplayCommand) {
        let player = msg.player_index;
        let Some(players) = self.game.as_mut().and_then(|g| g.players.as_mut()) else {
            self.state.not_carried_out.push(msg.msg_type);
            return;
        };
        let (sim, teams, templates) = (&mut *self.sim, &mut *players.teams, players.templates);
        if msg.arg(0).as_bool() {
            // Transfer control to any living ally.
            let ally = (0..sim.world.players.player_count()).find(|&i| {
                i != player
                    && are_allies(sim, player, i)
                    && !sim
                        .world
                        .victory_conditions
                        .has_single_player_been_defeated(sim, teams, i)
            });
            if let Some(ally) = ally {
                transfer_player_assets(sim, teams, templates, ally, player);
            }
        }
        // Just to be safe, and to kill the beacons that do not transfer.
        kill_player(sim, teams, templates, player);
        // `m_shouldValidateCRCs = -1` belongs to the checksum comparison of the recorder.
    }

    /// The orders that act on the selection.
    fn group_order(&mut self, msg: &ReplayCommand, group: GroupId) {
        let source = CommandSourceType::FromPlayer;
        let int = |i: usize| msg.arg(i).as_int();
        let loc = |i: usize| coord(msg.arg(i).as_location());
        let on_object = match msg.msg_type {
            MSG_GET_REPAIRED => Some((AiCommandType::GetRepaired, 0, false)),
            MSG_GET_HEALED => Some((AiCommandType::GetHealed, 0, false)),
            MSG_DO_REPAIR => Some((AiCommandType::Repair, 0, false)),
            MSG_RESUME_CONSTRUCTION => Some((AiCommandType::ResumeConstruction, 0, false)),
            MSG_DOCK => Some((AiCommandType::Dock, 0, false)),
            MSG_ENTER => Some((AiCommandType::Enter, 1, true)),
            _ => None,
        };
        if let Some((cmd, index, release)) = on_object {
            if let Some(target) = self.target(msg, index) {
                if release {
                    self.release_locks(group);
                }
                ai_group::group_order_on_object(self.sim, group, cmd, target, source);
            }
            return;
        }
        match msg.msg_type {
            MSG_DO_MOVETO | MSG_DO_SALVAGE | MSG_DO_FORCEMOVETO | MSG_ADD_WAYPOINT => {
                self.release_locks(group);
                let waypoint = msg.msg_type == MSG_ADD_WAYPOINT;
                ai_group::group_move_to_position(self.sim, group, &loc(0), waypoint, source);
            }
            MSG_DO_ATTACKMOVETO => {
                self.release_locks(group);
                ai_group::group_attack_move_to_position(
                    self.sim,
                    group,
                    &loc(0),
                    NO_MAX_SHOTS_LIMIT,
                    source,
                );
            }
            MSG_DO_ATTACK_OBJECT | MSG_DO_FORCE_ATTACK_OBJECT => {
                if let Some(victim) = self.target(msg, 0) {
                    self.release_locks(group);
                    ai_group::group_attack_object(
                        self.sim,
                        group,
                        msg.msg_type == MSG_DO_FORCE_ATTACK_OBJECT,
                        victim,
                        NO_MAX_SHOTS_LIMIT,
                        source,
                    );
                }
            }
            MSG_DO_FORCE_ATTACK_GROUND => {
                let pos = loc(0);
                // A busy group keeps to its primary weapon for this order.
                let primary = !ai_group::is_idle(self.sim, group);
                if primary {
                    ai_group::set_weapon_lock(
                        self.sim,
                        group,
                        WeaponSlotType::Primary,
                        WeaponLockType::LockedTemporarily,
                    );
                } else {
                    self.release_locks(group);
                }
                ai_group::group_attack_position(
                    self.sim,
                    group,
                    Some(&pos),
                    NO_MAX_SHOTS_LIMIT,
                    source,
                );
                if primary {
                    self.release_locks(group);
                }
            }
            MSG_DO_WEAPON => {
                if self.lock(group, int(0), WeaponLockType::LockedTemporarily) {
                    ai_group::group_attack_position(self.sim, group, None, int(1), source);
                }
            }
            MSG_DO_WEAPON_AT_LOCATION => {
                if self.lock(group, int(0), WeaponLockType::LockedTemporarily) {
                    let pos = loc(1);
                    ai_group::group_attack_position(self.sim, group, Some(&pos), int(2), source);
                }
            }
            MSG_DO_WEAPON_AT_OBJECT => {
                if let Some(victim) = self.target(msg, 1) {
                    if self.lock(group, int(0), WeaponLockType::LockedTemporarily) {
                        ai_group::group_attack_object(
                            self.sim,
                            group,
                            false,
                            victim,
                            int(2),
                            source,
                        );
                    }
                }
            }
            MSG_SWITCH_WEAPONS => {
                self.lock(group, int(0), WeaponLockType::LockedPermanently);
            }
            MSG_DO_GUARD_POSITION => {
                ai_group::group_guard_position(self.sim, group, &loc(0), int(1), source);
            }
            MSG_DO_GUARD_OBJECT => {
                if let Some(target) = self.target(msg, 0) {
                    ai_group::group_guard_object(self.sim, group, target, int(1), source);
                }
            }
            MSG_DO_STOP => ai_group::group_idle(self.sim, group, source),
            MSG_DO_SCATTER => ai_group::group_scatter(self.sim, group, source),
            MSG_CREATE_FORMATION => ai_group::group_create_formation(self.sim, group),
            MSG_DO_CHEER => ai_group::group_cheer(self.sim, group),
            MSG_EVACUATE => {
                self.release_locks(group);
                ai_group::group_evacuate(self.sim, group, source);
            }
            MSG_EXECUTE_RAILED_TRANSPORT => {
                ai_group::group_execute_railed_transport(self.sim, group, source);
            }
            MSG_INTERNET_HACK => {
                self.release_locks(group);
                ai_group::group_hack_internet(self.sim, group, source);
            }
            MSG_TOGGLE_OVERCHARGE => ai_group::group_toggle_overcharge(self.sim, group),
            MSG_SET_MINE_CLEARING_DETAIL => {
                ai_group::set_mine_clearing_detail(self.sim, group, true);
            }
            MSG_COMBATDROP_AT_LOCATION => {
                ai_group::group_combat_drop(self.sim, group, None, &loc(0), source);
            }
            MSG_COMBATDROP_AT_OBJECT => {
                if let Some(target) = self.target(msg, 0) {
                    let pos = self
                        .sim
                        .find_object(target)
                        .and_then(|s| self.sim.object(s))
                        .map_or_else(Coord3D::default, |o| *o.thing.get_position());
                    ai_group::group_combat_drop(self.sim, group, Some(target), &pos, source);
                }
            }
            _ => self.skip(msg),
        }
    }
}

impl CommandTarget for SimCommands<'_> {
    fn is_player(&self, player: i32) -> bool {
        self.sim.world.player_default_teams.contains_key(&player)
    }

    fn is_in_game(&self) -> bool {
        self.state.in_game
    }

    fn object_exists(&self, id: u32) -> bool {
        self.slot(id).is_some()
    }

    fn is_selectable(&self, id: u32) -> bool {
        squad::is_selectable(self.sim, object_id(id))
    }

    fn is_mass_selectable(&self, id: u32) -> bool {
        self.is_selectable(id)
            && self
                .slot(id)
                .is_some_and(|s| self.sim.object_is_kind_of(s, KindOfType::Structure) == 0)
    }

    fn can_join_group(&self, id: u32) -> bool {
        ai_group::can_join(self.sim, object_id(id))
    }

    fn is_controlled_by(&self, id: u32, player: i32) -> bool {
        self.owned_by(object_id(id), player)
    }

    fn squads(&mut self, player: i32) -> &mut PlayerSquads {
        self.sim.world.player_squads.entry(player).or_default()
    }

    fn transient_group(&mut self, members: &[u32]) {
        let group = ai_group::create_group(self.sim);
        for &member in members {
            ai_group::add(self.sim, group, object_id(member));
        }
        ai_group::destroy_group(self.sim, group);
    }

    /// `doSetRallyPoint`: the point is taken only where a man on foot could walk
    /// to it. The locomotor made to ask that draws from the logic stream.
    fn set_rally_point(&mut self, _msg: &ReplayCommand, object: u32, pos: [f32; 3]) {
        let Some(slot) = self.sim.find_object(object_id(object)) else {
            return;
        };
        let Some(locomotor) = AiOrderApi::new_locomotor(self.sim, "BasicHumanLocomotor") else {
            return;
        };
        let surfaces = locomotor.get_legal_surfaces();
        let to = Coord3D::new(pos[0], pos[1], pos[2]);
        let Some(obj) = self.sim.object(slot) else {
            return;
        };
        let from = *obj.thing.get_position();
        let exit = obj.exit_slot.or(obj.contain_slot);
        let reachable = self.sim.world.pathfinder.as_ref().is_none_or(|p| {
            p.quick_path_exists(self.sim.terrain.as_ref(), surfaces, &from, &to)
        });
        if !reachable {
            return;
        }
        let module = exit.and_then(|m| self.sim.world.modules.payload_mut(m));
        if let Some(exit) = module.and_then(|m| m.as_exit_mut()) {
            exit.set_rally_point(&to);
        }
    }

    fn do_special_power(&mut self, msg: &ReplayCommand, _group: &[u32], power: u32, options: u32) {
        let source = msg.arg(2).as_object_id();
        self.special_power(source, power, PowerTarget::None, options);
    }

    fn do_special_power_at_location(
        &mut self,
        msg: &ReplayCommand,
        _group: &[u32],
        power: u32,
        location: [f32; 3],
        angle: f32,
        object_in_way: Option<u32>,
        options: u32,
    ) {
        let last = usize::from(msg.argument_count()).saturating_sub(1);
        let source = msg.arg(last).as_object_id();
        let target = PowerTarget::Location {
            location: coord(location),
            angle,
            object_in_way: object_in_way.map(object_id),
        };
        self.special_power(source, power, target, options);
    }

    fn do_special_power_at_object(
        &mut self,
        msg: &ReplayCommand,
        _group: &[u32],
        power: u32,
        target: u32,
        options: u32,
    ) {
        let source = msg.arg(3).as_object_id();
        self.special_power(
            source,
            power,
            PowerTarget::Object(object_id(target)),
            options,
        );
    }

    fn purchase_science(&mut self, msg: &ReplayCommand, player: i32, science: i32) {
        if !self.sim.rules.science_store.is_valid_science(science) {
            self.unknown(msg, science);
        }
        let Some(game) = &mut self.game else {
            self.skip(msg);
            return;
        };
        attempt_to_purchase_science(
            self.sim,
            Some(&mut *game.scripts),
            player,
            science,
        );
    }

    fn queue_upgrade(&mut self, msg: &ReplayCommand, _group: &[u32], upgrade: u32) {
        let Some(key) = self.upgrade_key(msg, upgrade) else {
            return;
        };
        if let Some(group) = self.group {
            ai_group::queue_upgrade(self.sim, group, key);
        }
    }

    fn cancel_upgrade(&mut self, msg: &ReplayCommand, producer: u32, upgrade: u32) {
        let Some(key) = self.upgrade_key(msg, upgrade) else {
            return;
        };
        if let Some(slot) = self.slot(producer) {
            let _ = self.sim.with_production(slot, |production, sim, ctx| {
                production.cancel_upgrade(sim, ctx, key)
            });
        }
    }

    /// `onQueueUnitCreate`. Ownership is not checked here.
    fn queue_unit_create(
        &mut self,
        msg: &ReplayCommand,
        producer: u32,
        template: i32,
        production_id: i32,
    ) {
        let Some(template) = self.template_id(msg, template) else {
            return;
        };
        if let Some(slot) = self.slot(producer) {
            let _ = self.sim.with_production(slot, |production, sim, ctx| {
                production.queue_create_unit(sim, ctx, template, production_id)
            });
        }
    }

    fn cancel_unit_create(&mut self, _msg: &ReplayCommand, producer: u32, production_id: i32) {
        if let Some(slot) = self.slot(producer) {
            let _ = self.sim.with_production(slot, |production, sim, ctx| {
                production.cancel_unit_create(sim, ctx, production_id)
            });
        }
    }

    fn sell(&mut self, _msg: &ReplayCommand, _group: &[u32]) {
        if let Some(group) = self.group {
            ai_group::group_sell(self.sim, group);
        }
    }

    /// The checksum comparison belongs to the recorder.
    fn logic_crc(&mut self, _player: i32, _crc: u32) {}

    fn playback_logic_crc(&mut self, _crc: u32) {}

    fn unhandled(&mut self, msg: &ReplayCommand, _group: Option<&[u32]>) {
        let source = CommandSourceType::FromPlayer;
        match msg.msg_type {
            t if NO_LOGIC_MESSAGES.contains(&t) => {}
            MSG_ENABLE_RETALIATION_MODE => self.enable_retaliation(msg),
            MSG_DOZER_CANCEL_CONSTRUCT => {
                // The first object of the selection.
                let building = self
                    .group
                    .and_then(|g| ai_group::member_ids(self.sim, g).first().copied())
                    .and_then(|id| self.sim.find_object(id));
                if let Some(building) = building {
                    self.sim.cancel_construction(msg.player_index, building);
                }
            }
            MSG_DOZER_CONSTRUCT | MSG_DOZER_CONSTRUCT_LINE => self.dozer_construct(msg),
            MSG_PLACE_BEACON => self.place_beacon(msg),
            MSG_REMOVE_BEACON => self.remove_beacon(msg),
            MSG_SET_BEACON_TEXT => self.set_beacon_text(msg),
            MSG_SELF_DESTRUCT => self.self_destruct(msg),
            MSG_EXIT => {
                // The selected container puts out the object the command names.
                let rider = self.target(msg, 0);
                let container = self
                    .group
                    .and_then(|g| ai_group::member_ids(self.sim, g).first().copied());
                let (Some(rider), Some(container)) = (rider, container) else {
                    return;
                };
                if !self.owned_by(rider, msg.player_index) {
                    return;
                }
                let Some(slot) = self.sim.find_object(rider) else {
                    return;
                };
                if let Some(object) = self.sim.object_mut(slot) {
                    object
                        .weapon_set
                        .release_weapon_lock(WeaponLockType::LockedTemporarily);
                }
                let mut command = AiCommandParms::new(AiCommandType::Exit, source);
                command.obj = Some(container);
                ai_group::send_order(self.sim, slot, command);
            }
            MSG_DO_SPECIAL_POWER_OVERRIDE_DESTINATION => {
                let location = coord(msg.arg(0).as_location());
                let power_type = msg.arg(1).as_int();
                match self.target(msg, 2) {
                    Some(from) => {
                        if !cfg!(feature = "retail-crc") && !self.owned_by(from, msg.player_index) {
                            return;
                        }
                        self.with_group_of(from, |sim, group| {
                            ai_group::group_override_special_power_destination(
                                sim, group, power_type, &location,
                            );
                        });
                    }
                    None => {
                        if let Some(group) = self.group {
                            ai_group::group_override_special_power_destination(
                                self.sim, group, power_type, &location,
                            );
                        }
                    }
                }
            }
            _ => match self.group {
                Some(group) => self.group_order(msg, group),
                // `onDoMoveto`, `onDoForcemoveto` and `onAddWaypoint` do nothing
                // without a selection.
                None if is_move_order(msg.msg_type) => {}
                None => self.skip(msg),
            },
        }
    }
}

//! The control bar's host: the questions `zh_client_core::control_bar` and `control_bar_cmd` ask
//! of `TheInGameUI`, `ThePlayerList`, `TheBuildAssistant` and the rules, answered over the
//! live simulation (read only) and the interface state ([`UiState`]).
//!
//! Reference: `vendor/GeneralsX/Core/GameEngine/Source/GameClient/GUI/ControlBar/ControlBar.cpp`,
//! `ControlBarCommand.cpp` and `ControlBarCommandProcessing.cpp`, which read `Object`,
//! `Player`, `ThingTemplate`, `ProductionUpdateInterface` and the `CommandButton` store.
//!
//! The command buttons come from `rules.command_store` (what the logic's INI loader keeps of
//! `CommandButton`); the art of a button (`ButtonImage`) is not in the logic's rules, so
//! [`ButtonArt`] reads it from the same INI text.
//!
//! Answered for the general (`general_ui`): sciences, the purchase-science command sets, special
//! power readiness and the most ready object of a shortcut power.
//!
//! Not answered (the defaults of the traits stand): weapons, the inventory panel of a container (`isDisplayedOnControlBar`), rally points,
//! the upgrade store (a player or object upgrade button is shown and always affordable), the
//! `isMoving` and dozer-task questions, and the voice responses.

use std::collections::BTreeMap;

use zh_client_core::control_bar::{
    Buildable, ButtonId, CbButton, CbContain, CbContained, CbObject, CbProduction, CbProductionQueue, ControlBarHost,
    PowerState, ThingId, UpgradeId, SCIENCE_INVALID,
};
use zh_client_core::control_bar_cmd::CommandUiHost;
use zh_common::types::{DrawableId, Int, ObjectId, Relationship, UnsignedInt};
use zh_logic::arena::{FacetMask, ThingTemplateId};
use zh_logic::modules::module::CanMakeType;
use zh_logic::modules::update::production_update::{
    ProductionUpdate, PRODUCTION_UNIT, PRODUCTION_UPGRADE,
};
use zh_logic::object::thing_template::BuildableStatus;
use zh_logic::rules::command_button::{CommandButtonId, GuiCommandType, MAX_COMMANDS_PER_SET};
use zh_logic::rules::kind_of::KindOfType;
use zh_logic::rules::object_status_types::ObjectStatusType;
use zh_logic::sim::{prelude::*, ObjectRecord, SimContext};

use crate::host::{kind_mask, PendingPlace, UiState};

/// The `ButtonImage` of each `CommandButton`, by the button's name
/// (`CommandButton::getButtonImage`).
#[derive(Debug, Clone, Default)]
pub struct ButtonArt {
    images: BTreeMap<String, String>,
    /// `TextLabel` and `DescriptLabel` of each button, the string table's labels for its
    /// tooltip (`CommandButton::getTextLabel`, `getDescriptionLabel`).
    labels: BTreeMap<String, (String, String)>,
    /// The `Science` names of each button (`CommandButton::getScienceVec`), which the logic's
    /// loader does not keep.
    sciences: BTreeMap<String, Vec<String>>,
    /// What the control bar reads of each `PlayerTemplate`, by the template's name.
    templates: BTreeMap<String, TemplateInfo>,
    /// The `ButtonImage` of each `Upgrade` (`UpgradeTemplate::getButtonImage`), for the upgrade
    /// cameos.
    upgrade_images: BTreeMap<String, String>,
}

/// What the control bar reads of a `PlayerTemplate`: the purchase-science command sets of the
/// three ranks and the special power shortcut bar.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TemplateInfo {
    pub rank1: String,
    pub rank3: String,
    pub rank8: String,
    pub shortcut_set: String,
    pub shortcut_window: String,
    pub shortcut_count: Int,
    /// `EnabledImage`: the observer list's button art.
    pub enabled_image: String,
    /// `FlagWaterMark`: the observer info window's flag.
    pub flag_image: String,
}

impl ButtonArt {
    /// Reads the `CommandButton` blocks of an INI file's text: the name after the keyword and
    /// the `ButtonImage` line inside the block. Blocks of the same name later in the file
    /// replace earlier ones' image, as a button defined again does.
    pub fn parse(text: &str) -> Self {
        let mut images = BTreeMap::new();
        let mut labels: BTreeMap<String, (String, String)> = BTreeMap::new();
        let mut sciences: BTreeMap<String, Vec<String>> = BTreeMap::new();
        let mut current: Option<String> = None;
        for raw in text.lines() {
            let line = raw.split(';').next().unwrap_or("").trim();
            if line.is_empty() {
                continue;
            }
            let mut words = line.split_whitespace();
            let first = words.next().unwrap_or("");
            match &current {
                None => {
                    if first == "CommandButton" {
                        current = words.next().map(str::to_owned);
                    }
                }
                Some(name) => {
                    if first.eq_ignore_ascii_case("End") {
                        current = None;
                    } else if first == "TextLabel" || first == "DescriptLabel" {
                        let value = line
                            .split_once('=')
                            .map_or("", |(_, v)| v)
                            .split_whitespace()
                            .next()
                            .unwrap_or("")
                            .to_owned();
                        let e = labels.entry(name.clone()).or_default();
                        if first == "TextLabel" {
                            e.0 = value;
                        } else {
                            e.1 = value;
                        }
                    } else if first == "Science" {
                        let names = line
                            .split_once('=')
                            .map_or("", |(_, v)| v)
                            .split_whitespace()
                            .map(str::to_owned)
                            .collect();
                        sciences.insert(name.clone(), names);
                    } else if first == "ButtonImage" {
                        let value = line
                            .split_once('=')
                            .map_or("", |(_, v)| v)
                            .split_whitespace()
                            .next()
                            .unwrap_or("");
                        if !value.is_empty() && !value.eq_ignore_ascii_case("None") {
                            images.insert(name.clone(), value.to_owned());
                        }
                    }
                }
            }
        }
        Self {
            images,
            labels,
            sciences,
            templates: BTreeMap::new(),
            upgrade_images: BTreeMap::new(),
        }
    }

    /// Reads the `Upgrade` blocks of an INI file's text for their `ButtonImage`.
    pub fn parse_upgrades(text: &str) -> Self {
        let mut art = Self::default();
        let mut current: Option<String> = None;
        for raw in text.lines() {
            let line = raw.split(';').next().unwrap_or("").trim();
            let mut words = line.split_whitespace();
            let first = words.next().unwrap_or("");
            match &current {
                None => {
                    if first == "Upgrade" {
                        current = words.next().map(str::to_owned);
                    }
                }
                Some(name) => {
                    if first.eq_ignore_ascii_case("End") {
                        current = None;
                    } else if first == "ButtonImage" {
                        if let Some(v) = line
                            .split_once('=')
                            .and_then(|(_, v)| v.split_whitespace().next())
                        {
                            art.upgrade_images.insert(name.clone(), v.to_owned());
                        }
                    }
                }
            }
        }
        art
    }

    /// The `ButtonImage` of an upgrade.
    pub fn upgrade_image(&self, upgrade: &str) -> Option<&str> {
        self.upgrade_images.get(upgrade).map(String::as_str)
    }

    /// The `Science` names of a button.
    pub fn sciences(&self, button: &str) -> &[String] {
        self.sciences.get(button).map_or(&[], Vec::as_slice)
    }

    /// Records a player template's control bar settings.
    pub fn add_template(&mut self, name: &str, info: TemplateInfo) {
        self.templates.insert(name.to_owned(), info);
    }

    /// The control bar settings of a player template.
    pub fn template(&self, name: &str) -> Option<&TemplateInfo> {
        self.templates.get(name)
    }

    /// Adds another file's buttons over these.
    pub fn extend(&mut self, other: ButtonArt) {
        self.images.extend(other.images);
        self.labels.extend(other.labels);
        self.sciences.extend(other.sciences);
        self.templates.extend(other.templates);
        self.upgrade_images.extend(other.upgrade_images);
    }

    /// The text label and description label of a button, as the string table knows them.
    pub fn labels(&self, button: &str) -> Option<(&str, &str)> {
        self.labels
            .get(button)
            .map(|(t, d)| (t.as_str(), d.as_str()))
    }

    /// The image name of a button.
    pub fn image(&self, button: &str) -> Option<&str> {
        self.images.get(button).map(String::as_str)
    }

    pub fn len(&self) -> usize {
        self.images.len()
    }

    pub fn is_empty(&self) -> bool {
        self.images.is_empty()
    }
}

/// The bar's view of the world for one call.
pub struct BarHost<'a> {
    pub sim: &'a SimContext,
    pub ui: &'a mut UiState,
    /// The art and the template settings the logic's rules do not keep.
    pub art: &'a ButtonArt,
}

/// How ready a special power module is, read without changing anything
/// (`SpecialPowerModule::isReady`, `getPercentReady` and `getReadyFrame`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PowerReady {
    pub ready: bool,
    pub percent: f32,
    pub ready_frame: UnsignedInt,
}

/// `Player::findMostReadyShortcutSpecialPowerOfType`, for the power with this template id: the
/// first object of the player whose power is ready, or else the one that is ready soonest (a
/// disabled one only as a last resort).
pub fn most_ready_power_object(
    sim: &SimContext,
    player: Int,
    power_id: u32,
) -> Option<ObjectId> {
    let team = sim.world.players.player(player)?.default_team?;
    let now = sim.world.frame;
    let mut best: Option<(u32, ObjectId)> = None;
    for slot in sim.controlling_player_objects(team) {
        let Some(rec) = sim.world.objects.get(slot) else {
            continue;
        };
        if rec.status.test(ObjectStatusType::UnderConstruction.as_i32()) != 0
            || rec.status.test(ObjectStatusType::Sold.as_i32()) != 0
            || rec.is_effectively_dead() != 0
        {
            continue;
        }
        let Some(r) = power_ready(sim, slot, power_id) else {
            continue;
        };
        let frame = if rec.is_disabled() != 0 {
            u32::MAX - 10
        } else {
            r.ready_frame
        };
        if frame < now {
            return Some(rec.id);
        }
        if best.map_or(true, |(f, _)| frame < f) {
            best = Some((frame, rec.id));
        }
    }
    best.map(|(_, id)| id)
}

/// The readiness of the power with this template id on an object, when it has the module.
pub fn power_ready(
    sim: &SimContext,
    slot: zh_logic::arena::ObjectSlot,
    power_id: UnsignedInt,
) -> Option<PowerReady> {
    let ms = sim.find_special_power_module(slot, power_id)?;
    let facet = sim.world.modules.payload(ms)?.as_special_power()?;
    let template = sim
        .rules
        .special_power_store
        .find_special_power_template_by_id(power_id)?;
    let now = sim.world.frame;
    if sim.special_power_uses_delay() == 0 {
        return Some(PowerReady {
            ready: true,
            percent: 1.0,
            ready_frame: 0,
        });
    }
    let ready_frame = if template.is_shared_n_sync() != 0 {
        // The player's timer; a power with none starts ready.
        let team = sim.world.objects.get(slot)?.team_id;
        sim.player_of_team(team)
            .and_then(|p| {
                p.special_power_timers
                    .iter()
                    .find(|t| t.template_id == power_id)
                    .map(|t| t.ready_frame)
            })
            .unwrap_or(now)
    } else {
        facet.get_raw_ready_frame()
    };
    let ready = now >= ready_frame;
    let percent = if ready {
        1.0
    } else {
        1.0 - (ready_frame.wrapping_sub(now) as f32) / (template.reload_time().max(1) as f32)
    };
    Some(PowerReady {
        ready,
        percent,
        ready_frame,
    })
}

impl BarHost<'_> {
    fn local(&self) -> Int {
        self.sim.world.players.local_player()
    }

    fn record(&self, id: ObjectId) -> Option<&ObjectRecord> {
        let w = &self.sim.world;
        w.objects.slot_by_id(id).and_then(|s| w.objects.get(s))
    }

    /// The local player's team (`getDefaultTeam`).
    fn local_team(&self) -> Option<zh_common::types::TeamId> {
        self.sim
            .world
            .players
            .player(self.local())
            .and_then(|p| p.default_team)
    }

    /// The object the bar is working on: the first selected one.
    fn builder(&self) -> Option<ObjectId> {
        self.ui.selected.first().copied()
    }

    /// The production queue of an object: its entries (head first) and the module's next id.
    fn production(
        &self,
        rec: &ObjectRecord,
    ) -> Option<(
        Vec<zh_logic::modules::update::production_update::ProductionEntry>,
        Int,
    )> {
        let (ms, _) = rec
            .behaviors
            .iter()
            .find(|(_, m)| m.contains(FacetMask::PRODUCTION_UPDATE))?;
        let any = self.sim.world.modules.payload(*ms)?.as_any()?;
        let pu = any.downcast_ref::<ProductionUpdate>()?;
        Some((pu.queue.clone(), pu.unique_id))
    }

    /// The `Object` questions the bar asks, as a record.
    pub fn cb_object(&self, id: ObjectId) -> Option<CbObject> {
        let sim = self.sim;
        let rec = self.record(id)?;
        let template = rec.thing.get_template(&sim.rules.thing_factory);
        let owner = sim.player_of_team(rec.team_id).map(|p| p.index);
        let local = self.local();
        let locally_controlled = owner == Some(local);
        let relationship = if locally_controlled {
            Relationship::Allies
        } else {
            sim.world
                .players
                .player(local)
                .map_or(Relationship::Neutral, |p| {
                    p.relationship(Some(rec.team_id), owner)
                })
        };
        let kinds = kind_mask(template);
        let command_set = if rec.command_set_override.is_empty() {
            template.friend_get_command_set_string().to_owned()
        } else {
            rec.command_set_override.clone()
        };
        let status = |s: ObjectStatusType| rec.status.test(s.as_i32()) != 0;
        let production = self.production(rec).map(|(queue, _)| CbProductionQueue {
            entries: queue
                .iter()
                .filter_map(|e| {
                    let percent = e.percent_complete as Int;
                    match e.production_type {
                        PRODUCTION_UNIT => Some(CbProduction::Unit {
                            production_id: e.production_id,
                            thing: e.object?.0,
                            percent,
                        }),
                        PRODUCTION_UPGRADE => Some(CbProduction::Upgrade {
                            upgrade: e.upgrade?.0 as UpgradeId,
                            percent,
                        }),
                        _ => None,
                    }
                })
                .collect(),
        });
        // `OCLUpdate::getRemainingFrames` and `getCountdownPercent`.
        let ocl = rec.behaviors.iter().find_map(|(ms, _)| {
            self.sim
                .world
                .modules
                .payload(*ms)?
                .as_any()?
                .downcast_ref::<zh_logic::modules::update::ocl_update::OclUpdate>()
        });
        let now = self.sim.world.frame;
        let ocl_total = ocl.map_or(0, |o| o.next_creation_frame.wrapping_sub(o.timer_started_frame));
        let has_ai = rec.ai_slot.is_some();
        let dozer = template.is_kind_of(KindOfType::Dozer) != 0;
        // The `ContainModuleInterface` questions of the bar: what an evacuate button, the
        // transport's slots and the garrison's occupants read.
        let contain = sim
            .world
            .objects
            .slot_by_id(id)
            .filter(|&s| sim.object_has_contain(s) != 0)
            .map(|s| CbContain {
                contain_max: sim.contain_max(s),
                contain_count: sim.contain_count(s) as Int,
                garrisonable: sim.contain_is_garrisonable(s) != 0,
                contained: sim
                    .contain_items(s)
                    .into_iter()
                    .map(|inside| CbContained {
                        id: inside,
                        veterancy: sim
                            .world
                            .objects
                            .slot_by_id(inside)
                            .map_or(0, |o| sim.object_veterancy_level(o) as Int),
                    })
                    .collect(),
                ..CbContain::default()
            });
        Some(CbObject {
            id,
            drawable: Some(DrawableId(id.0)),
            kinds,
            locally_controlled,
            relationship: Some(relationship),
            sold: status(ObjectStatusType::Sold),
            under_construction: status(ObjectStatusType::UnderConstruction),
            construction_percent: if rec.construction_percent < 0.0 {
                100
            } else {
                rec.construction_percent as Int
            },
            command_set,
            disabled: rec.is_disabled() != 0,
            has_ai,
            has_dozer_ai: has_ai && dozer,
            production,
            controller_is_computer: sim.player_is_human(rec.team_id) == 0,
            template: u32::from(template.get_template_id()),
            dead: rec.is_effectively_dead() != 0,
            is_beacon: owner
                .and_then(|p| sim.world.players.player(p))
                .filter(|p| !p.beacon_template.is_empty())
                .and_then(|p| sim.rules.thing_factory.find_template_final(&p.beacon_template))
                .is_some_and(|beacon| template.is_equivalent_to(beacon) != 0),
            caption: sim
                .world
                .drawable_captions
                .get(&id)
                .cloned()
                .unwrap_or_default(),
            contain,
            has_ocl_update: ocl.is_some(),
            ocl_remaining_frames: ocl.map_or(0, |o| o.next_creation_frame.wrapping_sub(now)),
            ocl_percent: ocl.map_or(0.0, |o| {
                if ocl_total > 0 {
                    1.0 - (o.next_creation_frame.wrapping_sub(now) as f32) / ocl_total as f32
                } else {
                    1.0
                }
            }),
            ..CbObject::default()
        })
    }

    /// The player the bar is for.
    fn local_player(&self) -> Option<&zh_logic::player::player::Player> {
        self.sim.world.players.player(self.local())
    }

    /// The settings of the local player's template.
    pub fn template(&self) -> Option<&TemplateInfo> {
        let key = self.local_player()?.template_name_key?;
        self.art.template(self.sim.rules.name_keys.key_to_name(key))
    }

    /// `CommandButton::getScienceVec`.
    fn science_vec(&self, button: &str) -> Vec<Int> {
        self.art
            .sciences(button)
            .iter()
            .map(|n| {
                self.sim
                    .rules
                    .name_keys
                    .lookup_key(n)
                    .map_or(SCIENCE_INVALID, |k| k.0 as Int)
            })
            .collect()
    }

    /// `Player::findMostReadyShortcutSpecialPowerOfType` for the local player.
    pub fn most_ready_power_object(&self, power_id: u32) -> Option<ObjectId> {
        most_ready_power_object(self.sim, self.local(), power_id)
    }

    fn thing_by_id(
        &self,
        thing: ThingId,
    ) -> Option<&zh_logic::object::thing_template::ThingTemplate> {
        self.sim
            .rules
            .thing_factory
            .find_by_template_id_final(thing as zh_common::types::UnsignedShort)
    }
}

impl ControlBarHost for BarHost<'_> {
    fn select_count(&self) -> Int {
        self.ui.selected.len() as Int
    }
    fn selected_drawables(&self) -> Vec<DrawableId> {
        self.ui.selected.iter().map(|o| DrawableId(o.0)).collect()
    }
    fn selected_objects_controllable(&self) -> bool {
        self.ui
            .selected
            .iter()
            .all(|&o| self.cb_object(o).is_some_and(|c| c.locally_controlled))
    }
    fn deselect_drawable(&mut self, id: DrawableId) {
        self.ui.selected.retain(|o| o.0 != id.0);
    }
    fn object_of_drawable(&self, id: DrawableId) -> Option<ObjectId> {
        let o = ObjectId(id.0);
        self.record(o).map(|_| o)
    }
    fn object(&self, id: ObjectId) -> Option<CbObject> {
        self.cb_object(id)
    }
    fn logic_frame(&self) -> UnsignedInt {
        self.sim.world.frame
    }
    fn button(&self, id: ButtonId) -> Option<CbButton> {
        let sim = self.sim;
        let b = sim.rules.command_store.button(id as CommandButtonId)?;
        let mut out = CbButton::new(&b.name, b.command);
        out.options = b.options;
        out.weapon_slot = b.weapon_slot;
        out.max_shots_to_fire = b.max_shots_to_fire;
        out.special_power = b.special_power_id.map(|p| p as Int);
        if !b.object.is_empty() {
            out.thing = sim
                .rules
                .thing_factory
                .find_template(&b.object)
                .map(|t| u32::from(t.get_template_id()));
        }
        if !b.upgrade.is_empty() {
            out.upgrade = sim
                .rules
                .name_keys
                .lookup_key(&b.upgrade)
                .map(|k| k.0 as UpgradeId);
        }
        out.sciences = self.science_vec(&b.name);
        out.power_required_science = b
            .special_power_id
            .and_then(|id| {
                sim.rules
                    .special_power_store
                    .find_special_power_template_by_id(id)
            })
            .map_or(SCIENCE_INVALID, |t| t.required_science());
        Some(out)
    }
    fn local_has_science(&self, science: Int) -> bool {
        self.local_player().is_some_and(|p| p.has_science(science))
    }
    fn power_state(&self, obj: ObjectId, button: &CbButton) -> PowerState {
        let (Some(power), Some(slot)) = (
            button.special_power,
            self.sim.world.objects.slot_by_id(obj),
        ) else {
            return PowerState::NoModule;
        };
        match power_ready(self.sim, slot, power as u32) {
            None => PowerState::NoModule,
            Some(r) if !r.ready => PowerState::NotReady((r.percent * 100.0) as Int),
            Some(_) => PowerState::Ready,
        }
    }
    fn shortcut_power_object(&self, button: &CbButton) -> Option<ObjectId> {
        self.most_ready_power_object(button.special_power? as u32)
    }
    fn purchase_button_for_science(&self, science: Int) -> Option<ButtonId> {
        let t = self.template()?;
        let store = &self.sim.rules.command_store;
        [&t.rank1, &t.rank3, &t.rank8].into_iter().find_map(|set| {
            store.find_command_set(set)?.buttons.iter().flatten().copied().find(|&b| {
                store.button(b).is_some_and(|btn| {
                    btn.command == GuiCommandType::PurchaseScience
                        && self.science_vec(&btn.name).first() == Some(&science)
                })
            })
        })
    }
    fn command_set(&self, name: &str) -> Option<[Option<ButtonId>; MAX_COMMANDS_PER_SET]> {
        self.sim
            .rules
            .command_store
            .find_command_set(name)
            .map(|s| s.buttons)
    }
    fn find_button(&self, name: &str) -> Option<ButtonId> {
        self.sim.rules.command_store.find_command_button(name)
    }
    fn local_can_build(&self, thing: ThingId) -> bool {
        // `Player::canBuild`: the prerequisites and the limit on the number of the type.
        let Some(builder) = self.builder() else {
            return true;
        };
        !matches!(
            self.can_make_unit(builder, thing),
            CanMakeType::NoPrereq | CanMakeType::MaxedOutForPlayer
        )
    }
    fn local_can_afford_build(&self, thing: ThingId) -> bool {
        let Some(team) = self.local_team() else {
            return true;
        };
        self.sim.unit_cost_to_build(team, ThingTemplateId(thing)) as UnsignedInt
            <= self.sim.player_money(team)
    }
    fn buildable(&self, thing: ThingId) -> Buildable {
        let Some(t) = self.thing_by_id(thing) else {
            return Buildable::Yes;
        };
        match t.get_buildable(Some(&self.sim.world.buildable_overrides)) {
            BuildableStatus::Yes => Buildable::Yes,
            BuildableStatus::IgnorePrerequisites => Buildable::IgnorePrerequisites,
            BuildableStatus::No => Buildable::No,
            BuildableStatus::OnlyByAi => Buildable::OnlyByAi,
        }
    }
    fn can_make_unit(&self, obj: ObjectId, thing: ThingId) -> CanMakeType {
        let Some(slot) = self.sim.world.objects.slot_by_id(obj) else {
            return CanMakeType::NoPrereq;
        };
        self.sim
            .production_can_make_unit(slot, ThingTemplateId(thing), None)
    }
}

impl CommandUiHost for BarHost<'_> {
    fn ui_message(&mut self, label: &str) {
        self.ui.messages.push(label.to_owned());
    }
    fn eva_insufficient_funds(&mut self) {
        self.ui.eva_insufficient_funds += 1;
    }
    fn ui_set_gui_command(&mut self, button: Option<ButtonId>) {
        self.ui.gui_command = button;
    }
    fn ui_place_build_available(&mut self, thing: Option<ThingId>, source: Option<DrawableId>) {
        self.ui.place_start = None;
        self.ui.place_angle = thing
            .and_then(|t| {
                self.sim
                    .rules
                    .thing_factory
                    .find_by_template_id_final(t as zh_common::types::UnsignedShort)
            })
            .map_or(0.0, |t| t.get_placement_view_angle());
        self.ui.pending_build = match (thing, source) {
            (Some(t), Some(s)) => Some(PendingPlace {
                template_id: t as Int,
                source: ObjectId(s.0),
            }),
            _ => None,
        };
    }
    fn request_unique_unit_id(&mut self, obj: ObjectId) -> Option<Int> {
        // `ProductionUpdate::requestUniqueUnitID` hands out the module's counter and counts up;
        // the module here is the logic's, so the client keeps its own next id above it.
        let (_, unique) = self.record(obj).and_then(|r| self.production(r))?;
        let next = self
            .ui
            .next_unit_id
            .get(&obj)
            .copied()
            .unwrap_or(0)
            .max(unique);
        self.ui.next_unit_id.insert(obj, next + 1);
        Some(next)
    }
    fn ui_deselect_all_drawables(&mut self) {
        self.ui.selected.clear();
    }
    fn ui_select_object_drawable(&mut self, obj: ObjectId) {
        if !self.ui.selected.contains(&obj) {
            self.ui.selected.push(obj);
        }
    }
    fn object_exists(&self, id: ObjectId) -> bool {
        self.record(id).is_some()
    }
    fn can_purchase_science(&self, science: Int) -> bool {
        // `!hasScience && playerHasPrereqsForScience && cost <= purchase points`.
        self.local_player().is_some_and(|p| {
            !p.has_science(science)
                && self
                    .sim
                    .rules
                    .science_store
                    .player_has_prereqs_for_science(p, science)
                && self.sim.rules.science_store.get_science_purchase_cost(science)
                    <= p.science_purchase_points
        })
    }
    fn local_objects_equivalent_to(&self, thing: ThingId) -> Vec<ObjectId> {
        let Some(team) = self.local_team() else {
            return Vec::new();
        };
        self.sim
            .controlling_player_objects(team)
            .into_iter()
            .filter_map(|s| self.sim.world.objects.get(s))
            .filter(|r| {
                u32::from(r.thing.get_template(&self.sim.rules.thing_factory).get_template_id())
                    == thing
            })
            .map(|r| r.id)
            .collect()
    }
}

/// Whether a command is one the bar turns into a message at once (a click on it needs no
/// target): the ones this slice's tests drive.
pub fn is_direct(command: GuiCommandType) -> bool {
    matches!(
        command,
        GuiCommandType::UnitBuild | GuiCommandType::PlayerUpgrade | GuiCommandType::ObjectUpgrade
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn button_images_are_read_from_the_blocks() {
        let text = "\
CommandButton Command_ConstructAmericaPowerPlant
  Command       = DOZER_CONSTRUCT
  Object        = AmericaPowerPlant
  ButtonImage   = SAPowerPlant ; the image
End

CommandButton Command_Stop
  Command = STOP
End

CommandButton Command_AttackMove
  ButtonImage = SSAttackMove
End
";
        let art = ButtonArt::parse(text);
        assert_eq!(
            art.image("Command_ConstructAmericaPowerPlant"),
            Some("SAPowerPlant")
        );
        assert_eq!(art.image("Command_Stop"), None);
        assert_eq!(art.image("Command_AttackMove"), Some("SSAttackMove"));
        assert_eq!(art.len(), 2);
    }

    #[test]
    fn the_science_lines_of_a_button_and_the_upgrade_images_are_read() {
        let text = "\
CommandButton Command_PurchaseScienceParadrop1
  Command = PURCHASE_SCIENCE
  Science = SCIENCE_Paradrop1 SCIENCE_Paradrop2 ; a chain
  ButtonImage = SAParadrop1
End

Upgrade Upgrade_AmericaRadar
  DisplayName = UPGRADE:Radar
  ButtonImage = SARadarUp
End
";
        let art = ButtonArt::parse(text);
        assert_eq!(
            art.sciences("Command_PurchaseScienceParadrop1"),
            ["SCIENCE_Paradrop1", "SCIENCE_Paradrop2"]
        );
        assert!(art.sciences("Command_Stop").is_empty());
        let ups = ButtonArt::parse_upgrades(text);
        assert_eq!(ups.upgrade_image("Upgrade_AmericaRadar"), Some("SARadarUp"));
        assert_eq!(ups.upgrade_image("Upgrade_Missing"), None);
    }

    #[test]
    fn template_settings_are_kept_by_name() {
        let mut art = ButtonArt::default();
        let info = TemplateInfo {
            rank1: "SCIENCE_AMERICA_CommandSetRank1".into(),
            shortcut_count: 10,
            ..TemplateInfo::default()
        };
        art.add_template("FactionAmerica", info.clone());
        assert_eq!(art.template("FactionAmerica"), Some(&info));
        assert_eq!(art.template("FactionChina"), None);
    }
}

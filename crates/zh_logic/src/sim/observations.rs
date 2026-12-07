//! What the logic reports to tests: the [`ObservationSink`] of [`SimContext`].
//!
//! The logic tells the sink of calls the reference makes into code the port does not have or
//! that a golden suite wants to see: a weapon fired, an AI order given, an OCL created, a unit
//! produced. Nothing in the logic reads any of it: not the CRC, not a save, not a later frame.
//! A game, the client and the headless drivers keep the no-op [`NoopObservationSink`] that
//! [`SimContext::new`] installs, so they pay one virtual call per report and allocate nothing.
//! A test that reads the reports builds its context with [`SimContext::recording`] (or calls
//! [`SimContext::record_observations`]) and reads them from [`SimContext::observed`], an
//! [`ObservationLog`] with one list per kind of report.
//!
//! A report that feeds the CRC, a save or a later frame (`sell_list`, `completed_upgrades`,
//! `pending_*`, `transferred_object_names`, `special_power_triggered_events`, ...) stays in
//! `SimWorld` and must never come here. The client's logs (`triggered_fx_lists`, `scorches`,
//! `radar_feedback`, ...) stay in `SimWorld` too; `sim/client_events.rs` drains them.

use super::SimContext;
use crate::modules::CommandSourceType;
use crate::object::ocl_runtime::DeliveredPayloadRecord;
use crate::rules::special_power_types::SpecialPowerType;
use zh_common::math::Coord3D;
use zh_common::types::{Bool, ObjectId, Real, TeamId, UnsignedInt, UnsignedShort};

/// An `aiFollowExitProductionPath` order, as logged.
#[derive(Debug, Clone, PartialEq)]
pub struct ExitPathOrder {
    pub object: ObjectId,
    pub path: Vec<Coord3D>,
    pub ignore: ObjectId,
    pub cmd_source: CommandSourceType,
}

/// One report to the [`ObservationSink`]. It borrows what it carries: only a recording sink
/// copies it.
#[derive(Debug, Clone, Copy)]
pub enum Observation<'a> {
    /// `ObjectCreationList::create`: list, creator, position, target position.
    SpawnedOcl(&'a str, ObjectId, Coord3D, Coord3D),
    /// A payload delivery order given to `DeliverPayloadAIUpdate`.
    DeliveredPayload(&'a DeliveredPayloadRecord),
    /// A kill credited: killer, victim.
    KillScored(ObjectId, ObjectId),
    /// `AcademyStats::recordUpgrade`: team, upgrade.
    UpgradeRecorded(TeamId, &'a str),
    /// `BoneFXUpdate::stopAllBoneFX`.
    BoneFxStop(ObjectId),
    /// A car bomb made: target, owner.
    CarBombed(ObjectId, ObjectId),
    /// A vehicle hijacked: target, hijacker.
    Hijacked(ObjectId, ObjectId),
    DamBreak(ObjectId),
    /// A rebuild hole exposed: dead structure, hole, hole maximum health.
    RebuildHole(ObjectId, ObjectId, Real),
    SpecialPowerCompleted(ObjectId, SpecialPowerType),
    /// A public timer: object, special power template, ready frame, added.
    PublicTimer(ObjectId, UnsignedInt, UnsignedInt, Bool),
    /// A weapon fired: source, weapon, target, position.
    WeaponFire(ObjectId, &'a str, Option<ObjectId>, Coord3D),
    /// A crate made: crate template, victim, killer.
    CrateSpawn(&'a str, ObjectId, Option<ObjectId>),
    /// A special ability triggered: owner, target object, target position.
    SpecialAbility(ObjectId, Option<ObjectId>, Option<Coord3D>),
    CleanupArea(ObjectId, Coord3D),
    BaikonurLaunch(ObjectId),
    /// Demoralized: object, frames.
    Demoralized(ObjectId, UnsignedInt),
    SupplyDropzoneReset(ObjectId),
    /// A mine detonated: mine, trigger.
    MineDetonation(ObjectId, ObjectId),
    /// A projectile launched: projectile, victim, victim position.
    ProjectileLaunch(ObjectId, Option<ObjectId>, Coord3D),
    /// Countermeasures asked: target, missile.
    CountermeasureReport(ObjectId, ObjectId),
    /// An order to a passenger: passenger, order.
    PassengerOrder(ObjectId, &'a str),
    /// `GameLogic::deselectObject`: object, player mask, affect drag selection.
    Deselected(ObjectId, UnsignedShort, Bool),
    /// Stealth detected: object, frames.
    StealthDetected(ObjectId, UnsignedInt),
    /// A detonation `record_weapon_fire` logged: source, weapon, position, extra bonus flags.
    ProjectileDetonation(ObjectId, &'a str, Coord3D, UnsignedInt),
    /// An exit order: rider, container, command source.
    AiExitOrder(ObjectId, ObjectId, CommandSourceType),
    /// An AI order: object, order name.
    AiCommand(ObjectId, &'a str),
    /// `GameLogic::selectObject`: object, new selection, player mask, local.
    Selected(ObjectId, Bool, UnsignedShort, Bool),
    /// `aiFollowExitProductionPath`.
    ExitPath {
        object: ObjectId,
        path: &'a [Coord3D],
        ignore: ObjectId,
        cmd_source: CommandSourceType,
    },
    /// `AIPlayer::onUnitProduced`: factory, unit.
    UnitProduced(ObjectId, ObjectId),
}

/// Where the logic sends its [`Observation`]s. Write-only, like `ClientSink`.
pub trait ObservationSink: Send {
    fn observe(&mut self, _event: Observation<'_>) {}
    /// The recorded log, for a sink that keeps one.
    fn recorded(&self) -> Option<&ObservationLog> {
        None
    }
    fn recorded_mut(&mut self) -> Option<&mut ObservationLog> {
        None
    }
}

/// The sink of every game: drops each report.
#[derive(Debug, Default)]
pub struct NoopObservationSink;

impl ObservationSink for NoopObservationSink {}

/// The recording sink tests install: one list per kind of [`Observation`], in order.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct ObservationLog {
    pub spawned_ocls: Vec<(String, ObjectId, Coord3D, Coord3D)>,
    pub delivered_payloads: Vec<DeliveredPayloadRecord>,
    pub kills_scored: Vec<(ObjectId, ObjectId)>,
    pub upgrades_recorded: Vec<(TeamId, String)>,
    pub bone_fx_stops: Vec<ObjectId>,
    pub car_bombed_objects: Vec<(ObjectId, ObjectId)>,
    pub hijacked_objects: Vec<(ObjectId, ObjectId)>,
    pub dam_break_events: Vec<ObjectId>,
    pub rebuild_hole_events: Vec<(ObjectId, ObjectId, Real)>,
    pub special_power_completed_events: Vec<(ObjectId, SpecialPowerType)>,
    pub public_timer_events: Vec<(ObjectId, UnsignedInt, UnsignedInt, Bool)>,
    pub weapon_fires: Vec<(ObjectId, String, Option<ObjectId>, Coord3D)>,
    pub crate_spawns: Vec<(String, ObjectId, Option<ObjectId>)>,
    pub special_ability_events: Vec<(ObjectId, Option<ObjectId>, Option<Coord3D>)>,
    pub cleanup_area_events: Vec<(ObjectId, Coord3D)>,
    pub baikonur_launch_events: Vec<ObjectId>,
    pub demoralized_events: Vec<(ObjectId, UnsignedInt)>,
    pub supply_dropzone_resets: Vec<ObjectId>,
    pub mine_detonations: Vec<(ObjectId, ObjectId)>,
    pub projectile_launches: Vec<(ObjectId, Option<ObjectId>, Coord3D)>,
    pub countermeasure_reports: Vec<(ObjectId, ObjectId)>,
    pub passenger_orders: Vec<(ObjectId, String)>,
    pub deselected_objects: Vec<(ObjectId, UnsignedShort, Bool)>,
    pub stealth_detected_events: Vec<(ObjectId, UnsignedInt)>,
    pub projectile_detonations: Vec<(ObjectId, String, Coord3D, UnsignedInt)>,
    pub ai_exit_orders: Vec<(ObjectId, ObjectId, CommandSourceType)>,
    pub ai_commands: Vec<(ObjectId, String)>,
    pub selected_objects: Vec<(ObjectId, Bool, UnsignedShort, Bool)>,
    pub exit_path_orders: Vec<ExitPathOrder>,
    pub units_produced: Vec<(ObjectId, ObjectId)>,
}

impl ObservationSink for ObservationLog {
    fn observe(&mut self, event: Observation<'_>) {
        use Observation as O;
        match event {
            O::SpawnedOcl(n, c, p, t) => self.spawned_ocls.push((n.to_owned(), c, p, t)),
            O::DeliveredPayload(r) => self.delivered_payloads.push(r.clone()),
            O::KillScored(k, v) => self.kills_scored.push((k, v)),
            O::UpgradeRecorded(t, u) => self.upgrades_recorded.push((t, u.to_owned())),
            O::BoneFxStop(id) => self.bone_fx_stops.push(id),
            O::CarBombed(t, o) => self.car_bombed_objects.push((t, o)),
            O::Hijacked(t, h) => self.hijacked_objects.push((t, h)),
            O::DamBreak(id) => self.dam_break_events.push(id),
            O::RebuildHole(d, h, m) => self.rebuild_hole_events.push((d, h, m)),
            O::SpecialPowerCompleted(id, t) => self.special_power_completed_events.push((id, t)),
            O::PublicTimer(id, t, f, a) => self.public_timer_events.push((id, t, f, a)),
            O::WeaponFire(s, w, t, p) => self.weapon_fires.push((s, w.to_owned(), t, p)),
            O::CrateSpawn(n, v, k) => self.crate_spawns.push((n.to_owned(), v, k)),
            O::SpecialAbility(o, t, p) => self.special_ability_events.push((o, t, p)),
            O::CleanupArea(id, p) => self.cleanup_area_events.push((id, p)),
            O::BaikonurLaunch(id) => self.baikonur_launch_events.push(id),
            O::Demoralized(id, f) => self.demoralized_events.push((id, f)),
            O::SupplyDropzoneReset(id) => self.supply_dropzone_resets.push(id),
            O::MineDetonation(m, t) => self.mine_detonations.push((m, t)),
            O::ProjectileLaunch(p, v, at) => self.projectile_launches.push((p, v, at)),
            O::CountermeasureReport(t, m) => self.countermeasure_reports.push((t, m)),
            O::PassengerOrder(id, o) => self.passenger_orders.push((id, o.to_owned())),
            O::Deselected(id, m, d) => self.deselected_objects.push((id, m, d)),
            O::StealthDetected(id, f) => self.stealth_detected_events.push((id, f)),
            O::ProjectileDetonation(s, w, p, f) => {
                self.projectile_detonations.push((s, w.to_owned(), p, f))
            }
            O::AiExitOrder(r, c, s) => self.ai_exit_orders.push((r, c, s)),
            O::AiCommand(id, o) => self.ai_commands.push((id, o.to_owned())),
            O::Selected(id, n, m, l) => self.selected_objects.push((id, n, m, l)),
            O::ExitPath {
                object,
                path,
                ignore,
                cmd_source,
            } => self.exit_path_orders.push(ExitPathOrder {
                object,
                path: path.to_vec(),
                ignore,
                cmd_source,
            }),
            O::UnitProduced(f, u) => self.units_produced.push((f, u)),
        }
    }
    fn recorded(&self) -> Option<&ObservationLog> {
        Some(self)
    }
    fn recorded_mut(&mut self) -> Option<&mut ObservationLog> {
        Some(self)
    }
}

const NOT_RECORDING: &str =
    "observations are not recorded: build the context with `SimContext::recording()`";

impl SimContext {
    /// Sends `event` to the observation sink.
    #[inline]
    pub(crate) fn observe(&mut self, event: Observation<'_>) {
        self.observations.observe(event);
    }

    /// Installs an empty [`ObservationLog`] as the observation sink.
    pub fn record_observations(&mut self) {
        self.observations = Box::new(ObservationLog::default());
    }

    /// The context with an [`ObservationLog`] installed, for a test.
    pub fn recording(mut self) -> Self {
        self.record_observations();
        self
    }

    /// The reports recorded so far. Panics unless an [`ObservationLog`] is installed.
    pub fn observed(&self) -> &ObservationLog {
        self.observations.recorded().expect(NOT_RECORDING)
    }

    /// [`SimContext::observed`], to clear or take what a test has read.
    pub fn observed_mut(&mut self) -> &mut ObservationLog {
        self.observations.recorded_mut().expect(NOT_RECORDING)
    }
}

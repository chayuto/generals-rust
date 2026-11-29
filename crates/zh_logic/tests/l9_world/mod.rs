//! The small world shared by the golden tests of the stage 1 slice L9 modules: three
//! players (A, B, neutral), flat ground and an AI stand-in that records orders.

#![allow(dead_code)]

use std::any::Any;
use std::cell::RefCell;
use std::collections::BTreeSet;
use std::fmt::Write;

use zh_common::golden_json::get_str;
use zh_common::ini::{IniError, IniLoadType, IniReader};
use zh_common::math::{Coord3D, Region3D};
use zh_common::types::{Bool, NameKeyType, Relationship, TeamId, FALSE, TRUE};
use zh_common::xfer::{Xfer, XferCrc, XferError, XferSave};
use zh_logic::arena::{FacetMask, ModuleContext, ModuleSlot, ObjectSlot};
use zh_logic::modules::module::AiUpdateFacet;
use zh_logic::modules::module_factory::ModuleParseContext;
use zh_logic::modules::{BehaviorModule, CommandSourceType, ModuleData, ModuleType};
use zh_logic::scheduler::SleepyUpdatePhase;
use zh_logic::sim::{RulesRegistry, SimApi, SimContext, SimView};

/// A, B, neutral.
pub const TEAMS: [TeamId; 3] = [TeamId(1), TeamId(2), TeamId(3)];
pub const PLAYERS: [i32; 3] = [1, 2, 0];

thread_local! {
    pub static ORDERS: RefCell<String> = const { RefCell::new(String::new()) }; // determinism-ok: test spy, not simulation state
    pub static IN_BUSY_STATE: RefCell<BTreeSet<i32>> = const { RefCell::new(BTreeSet::new()) }; // determinism-ok: test spy, not simulation state
    pub static BUSY: RefCell<BTreeSet<i32>> = const { RefCell::new(BTreeSet::new()) }; // determinism-ok: test spy, not simulation state
}

pub fn set_in_busy_state(id: i32, busy: bool) {
    IN_BUSY_STATE.with(|b| {
        if busy {
            b.borrow_mut().insert(id);
        } else {
            b.borrow_mut().remove(&id);
        }
    });
}

pub fn order(text: std::fmt::Arguments<'_>) {
    ORDERS.with(|o| o.borrow_mut().write_fmt(text).expect("order"));
}

pub fn take_orders() -> String {
    ORDERS.with(|o| std::mem::take(&mut *o.borrow_mut()))
}

pub fn set_busy(id: i32, busy: bool) {
    BUSY.with(|b| {
        if busy {
            b.borrow_mut().insert(id);
        } else {
            b.borrow_mut().remove(&id);
        }
    });
}

pub fn is_busy(id: i32) -> bool {
    BUSY.with(|b| b.borrow().contains(&id))
}

#[derive(Debug, Clone)]
struct AiData {
    tag_key: NameKeyType,
    module_name_key: NameKeyType,
}

impl ModuleData for AiData {
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn tag_key(&self) -> NameKeyType {
        self.tag_key
    }
    fn module_name_key(&self) -> NameKeyType {
        self.module_name_key
    }
    fn facet_mask(&self) -> FacetMask {
        FacetMask(0x001 | FacetMask::AI_UPDATE.0)
    }
}

struct Ai {
    data: AiData,
    owner: i32,
}

impl AiUpdateFacet for Ai {
    fn is_idle(&self) -> Bool {
        Bool::from(!is_busy(self.owner))
    }

    fn is_busy(&self) -> Bool {
        Bool::from(IN_BUSY_STATE.with(|b| b.borrow().contains(&self.owner)))
    }

    fn ai_busy(&mut self, _sim: &mut dyn SimApi, ctx: ModuleContext, cmd_source: CommandSourceType) {
        order(format_args!(" B {} {}", ctx.owner_id.0, cmd_source as i32));
    }

    fn ai_enter(
        &mut self,
        sim: &mut dyn SimApi,
        ctx: ModuleContext,
        target: ObjectSlot,
        cmd_source: CommandSourceType,
    ) {
        let target = sim.object(target).expect("target").id;
        order(format_args!(
            " E {} {} {}",
            ctx.owner_id.0, target.0, cmd_source as i32
        ));
    }

    fn ai_move_to_position(
        &mut self,
        _sim: &mut dyn SimApi,
        ctx: ModuleContext,
        pos: &Coord3D,
        cmd_source: CommandSourceType,
    ) {
        order(format_args!(
            " M {} {} {} {} {}",
            ctx.owner_id.0,
            pos.x.to_bits(),
            pos.y.to_bits(),
            pos.z.to_bits(),
            cmd_source as i32
        ));
    }

    fn ai_attack_object(
        &mut self,
        sim: &mut dyn SimApi,
        ctx: ModuleContext,
        target: ObjectSlot,
        max_shots: i32,
        cmd_source: CommandSourceType,
    ) {
        let target = sim.object(target).expect("target").id;
        order(format_args!(
            " A {} {} {max_shots} {}",
            ctx.owner_id.0, target.0, cmd_source as i32
        ));
    }

    fn ai_attack_position(
        &mut self,
        _sim: &mut dyn SimApi,
        ctx: ModuleContext,
        pos: &Coord3D,
        max_shots: i32,
        cmd_source: CommandSourceType,
    ) {
        order(format_args!(
            " P {} {} {} {} {max_shots} {}",
            ctx.owner_id.0,
            pos.x.to_bits(),
            pos.y.to_bits(),
            pos.z.to_bits(),
            cmd_source as i32
        ));
    }
}

impl BehaviorModule for Ai {
    fn module_name_key(&self) -> NameKeyType {
        self.data.module_name_key
    }
    fn on_construct(&mut self, sim: &mut dyn SimApi, ctx: ModuleContext) {
        self.owner = ctx.owner_id.0;
        sim.ai_construct(ctx.owner_slot);
    }
    fn on_object_created(&mut self, sim: &mut dyn SimApi, ctx: ModuleContext) {
        sim.ai_init_state_machine(ctx.owner_slot);
    }
    fn xfer(&mut self, _xfer: &mut dyn Xfer, _sim: &dyn SimView) -> Result<(), XferError> {
        Ok(())
    }
    fn as_ai(&self) -> Option<&dyn AiUpdateFacet> {
        Some(self)
    }
    fn as_ai_mut(&mut self) -> Option<&mut dyn AiUpdateFacet> {
        Some(self)
    }
    fn as_any_mut(&mut self) -> Option<&mut dyn Any> {
        Some(self)
    }
}

fn parse_ai(
    reader: &mut IniReader<'_>,
    tag_key: NameKeyType,
    module_name_key: NameKeyType,
    _ctx: &mut ModuleParseContext<'_>,
) -> Result<Box<dyn ModuleData>, IniError> {
    reader.read_block_fields(|_, _| Err(IniError::UnknownToken))?;
    Ok(Box::new(AiData {
        tag_key,
        module_name_key,
    }))
}

fn create_ai(data: &dyn ModuleData, _ctx: ModuleContext) -> Box<dyn BehaviorModule> {
    let data = data.as_any().downcast_ref::<AiData>().expect("ai data");
    Box::new(Ai {
        data: data.clone(),
        owner: 0,
    })
}

pub fn register_ai(rules: &mut RulesRegistry, name: &str) {
    rules.module_registry.register_module(
        &mut rules.name_keys,
        name,
        ModuleType::Behavior,
        FacetMask(0x001 | FacetMask::AI_UPDATE.0),
        SleepyUpdatePhase::Initial,
        true,
        parse_ai,
        create_ai,
    );
}

/// The world of the oracle: the vector file's `objects` INI on flat ground.
pub fn world(vectors: &str, ai_name: &str, prepare: impl FnOnce(&mut RulesRegistry)) -> SimContext {
    let mut sim = SimContext::new();
    register_ai(&mut sim.rules, ai_name);
    prepare(&mut sim.rules);
    let ini = get_str(vectors, "objects")
        .expect("objects")
        .replace("\\n", "\n");
    let mut reader = IniReader::new("object.ini", ini.as_bytes(), IniLoadType::Overwrite);
    if let Err(e) = sim.rules.load_thing_templates_from_ini(&mut reader) {
        panic!("templates, line {}: {e:?}", reader.get_line_num());
    }
    sim.init_partition(
        20.0,
        Region3D {
            lo: Coord3D::new(0.0, 0.0, 0.0),
            hi: Coord3D::new(1000.0, 1000.0, 100.0),
        },
    );
    let w = &mut sim.world;
    for (team, player) in TEAMS.into_iter().zip(PLAYERS) {
        w.team_players.insert(team, player);
        w.player_default_teams.insert(player, team);
        w.set_team_human(team, FALSE);
    }
    w.team_is_neutral.insert(TEAMS[2], TRUE);
    w.neutral_team_id = TEAMS[2];
    w.local_player_index = 5;
    for i in 0..3 {
        for j in 0..3 {
            let relation = if i == j {
                Relationship::Allies
            } else if i == 0 || j == 0 {
                Relationship::Neutral
            } else {
                Relationship::Enemies
            };
            w.set_player_relation(i, j, relation);
        }
    }
    sim
}

pub fn spawn(sim: &mut SimContext, template: &str, team: usize, x: f32, y: f32) -> ObjectSlot {
    let id = sim
        .rules
        .thing_factory
        .find_template_id(template)
        .expect("template");
    sim.spawn_object(id, TEAMS[team], Coord3D::new(x, y, 0.0), 0.0)
}

/// The owner's module of type `T`.
pub fn module_of<T: 'static>(sim: &mut SimContext, slot: ObjectSlot) -> Option<ModuleSlot> {
    let modules: Vec<ModuleSlot> = sim
        .object(slot)?
        .behaviors
        .iter()
        .map(|&(m, _)| m)
        .collect();
    modules.into_iter().find(|&m| {
        sim.dispatch_module(m, |m, _, _| m.as_any().is_some_and(|a| a.is::<T>())) == Ok(true)
    })
}

/// `<crc>,<save bytes>` of a module.
pub fn state(sim: &mut SimContext, module: ModuleSlot) -> String {
    sim.dispatch_module(module, |m, sim, _| {
        let mut save = XferSave::new();
        m.xfer(&mut save, sim).expect("save");
        let mut crc = XferCrc::new();
        m.crc(&mut crc);
        let mut out = format!("{:08x},", crc.get_crc());
        for byte in save.as_bytes() {
            let _ = write!(out, "{byte:02x}");
        }
        out
    })
    .expect("dispatch")
}

/// `<seed>;<did>` and then `;<id>[:m<state>]` for every object by id.
pub fn row<T: 'static>(sim: &mut SimContext, did: &str) -> String {
    let mut out = format!(
        "{:08x};{did}",
        sim.world.rng.get_game_logic_random_seed_crc()
    );
    let mut slots = sim.world_object_slots();
    slots.sort_by_key(|&slot| sim.object(slot).map(|o| o.id.0));
    for slot in slots {
        let _ = write!(out, ";{}", sim.object(slot).expect("record").id.0);
        if let Some(module) = module_of::<T>(sim, slot) {
            let state = state(sim, module);
            let _ = write!(out, ":m{state}");
        }
    }
    out
}

/// `<op><a>.<b>.<c>`.
pub fn parse_op(op: &str) -> (char, [u32; 3]) {
    let name = op.chars().next().expect("op");
    let mut args = [0u32; 3];
    for (slot, n) in args.iter_mut().zip(op[1..].split('.')) {
        *slot = n.parse().expect("argument");
    }
    (name, args)
}

pub fn clear(sim: &mut SimContext) {
    for slot in sim.world_object_slots() {
        sim.destroy_object(slot);
    }
    sim.process_destroy_list();
    sim.update_partition();
    BUSY.with(|b| b.borrow_mut().clear());
    IN_BUSY_STATE.with(|b| b.borrow_mut().clear());
}

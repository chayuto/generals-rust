//! What a loaded game does not get back in the reference either. Before
//! `golden_load_game` plays a saved game beside the one loaded from its file, the
//! saved game loses what the reference's reader loses or does again, and the
//! loaded game is given the values that no block of the file holds.

use std::collections::BTreeMap;

use zh_logic::ai::ai_group::destroy_group;
use zh_logic::arena::{ModuleSlot, ObjectSlot};
use zh_logic::gamelogic::load_logic::post_process_ai;
use zh_logic::gamelogic::session::GameSession;
use zh_logic::modules::update::ai_update::{AiUpdate, DerivedAi};
use zh_logic::modules::update::dozer_ai_update::DozerActionMachine;
use zh_logic::sim::SimContext;

/// `reader_effects` also does to the game that wrote the file what reading it does,
/// the port's own AI post-process included, so such a comparison cannot catch a
/// defect in that step. Leave it off wherever the games agree without it.
pub fn set_what_the_file_does_not_hold(
    original: &mut GameSession<'_>,
    loaded: &mut GameSession<'_>,
    reader_effects: bool,
) {
    let (from, _) = original.save_parts();
    let (to, _) = loaded.save_parts();
    if reader_effects {
        do_what_the_reader_does(from);
    }
    give_what_no_block_holds(from, to);
}

/// Runs `act` on the AI module of the object in `slot`, if it has one.
fn with_ai<R>(
    sim: &mut SimContext,
    slot: ObjectSlot,
    act: impl FnOnce(&mut AiUpdate) -> R,
) -> Option<R> {
    let modules = sim.world.objects.get(slot)?.behaviors.clone();
    let mut act = Some(act);
    modules.iter().find_map(|&(ms, _)| {
        sim.dispatch_module(ms, |module, _, _| {
            let ai = module.as_any_mut()?.downcast_mut::<AiUpdate>()?;
            act.take().map(|act| act(ai))
        })
        .ok()
        .flatten()
    })
}

/// What reading the file does to a game, done to the one that wrote it.
fn do_what_the_reader_does(sim: &mut SimContext) {
    // `AI::xfer` writes only a version (`AI.cpp` 1034 to 1042), so no block holds
    // a group; `AI::reset` destroys them and starts both ids again (329 to 350).
    let groups: Vec<_> = sim.world.ai_groups.list.iter().map(|g| g.id).collect();
    eprintln!("{} AI groups the file does not have", groups.len());
    for group in groups {
        destroy_group(sim, group);
    }
    sim.world.ai_groups = Default::default();

    // `Pathfinder::xfer` writes only a version (`AIPathfind.cpp` 7513 to 7521)
    // and `Pathfinder::reset` empties the queue (206 to 210).
    sim.world
        .pathfinder
        .as_mut()
        .expect("pathfinder")
        .forget_queue();

    // `Path::xfer` saves the nodes and not the point-on-path cache (`Path.cpp`
    // 104 sets it invalid; a new path has no recent start). Of the AI's own
    // fields, `AIUpdateInterface::xfer` leaves out the path timestamp and the
    // blocked state (commented out there, packet `PKT-301`), which a new module
    // has at zero.
    let slots: Vec<_> = sim.world.objects.world_iter().collect();
    for slot in slots {
        with_ai(sim, slot, |ai| {
            if let Some(path) = ai.path.as_mut() {
                path.forget_point_cache();
            }
            ai.path_timestamp = 0;
            ai.blocked_frames = 0;
            ai.cur_max_blocked_speed = 0.0;
            ai.is_blocked = 0;
            ai.is_blocked_and_stuck = 0;
        });
    }

    // `AIUpdateInterface::loadPostProcess` reserves the path goals again from the
    // middle of their cells and queues the units that wait for a path; before it,
    // the guard, retaliation and tunnel guard states that attack enter again.
    post_process_ai(sim);
}

/// The action machines of a dozer or worker, after setting them if `write` is
/// given.
fn dozer_actions(
    sim: &mut SimContext,
    slot: ObjectSlot,
    write: Option<[DozerActionMachine; 3]>,
) -> Option<[DozerActionMachine; 3]> {
    with_ai(sim, slot, |ai| {
        let brain = match &mut ai.derived {
            DerivedAi::Dozer(dozer) => &mut dozer.brain,
            DerivedAi::Worker(worker) => &mut worker.brain,
            _ => return None,
        };
        if let Some(actions) = write {
            brain.actions = actions;
        }
        Some(brain.actions)
    })
    .flatten()
}

/// The loaded game gets the saved game's:
///
/// * logic random seed, which no block holds;
/// * count of pathfind cells allocated, which `getCRC` takes (`AIPathfind.cpp`
///   7507) and `Pathfinder::xfer` does not write;
/// * cell each object was last filed in (`PartitionData::m_lastCell`, which has no
///   `xfer`), so that a loaded object looks again at its first filing
///   (`PartitionManager.cpp` 2127 to 2133);
/// * a dozer's action machines, of which `DozerActionStateMachine::xfer` writes
///   only the task in a retail transfer build (`DozerAIUpdate.cpp` 842 to 853);
/// * turret state machines: `TurretStateMachine::xfer` writes only a version in a
///   retail transfer build (`TurretAI.cpp`, packet `PKT-145`);
/// * source of a jet's last command: `AICommandParmsStorage::doXfer` writes the
///   command twice and never the source (`AIStates.cpp`);
/// * and loses the mine clearing weapon a new dozer is made with, which the file's
///   weapon set does not take away.
fn give_what_no_block_holds(from: &mut SimContext, to: &mut SimContext) {
    to.world.rng = from.world.rng.clone();

    let cells = from.world.pathfinder.as_ref().expect("pathfinder");
    let allocated = cells.cumulative_cells_allocated;
    let pathfinder = to.world.pathfinder.as_mut().expect("pathfinder");
    pathfinder.cumulative_cells_allocated = allocated;

    let slots: Vec<_> = to.world.objects.world_iter().collect();
    let (mut kept, mut dozers, mut turrets) = (0, 0, 0);
    for slot in slots {
        let id = to.world.objects.id_of(slot).expect("id");
        let cell = from.world.partition.object_center_cell(id);
        to.world.partition.set_object_center_cell(id, cell);
        let source = from.world.objects.slot_by_id(id).expect("saved object");

        if let Some(actions) = dozer_actions(from, source, None) {
            dozer_actions(to, slot, Some(actions)).expect("the same dozer");
            dozers += 1;
        }

        let held = with_ai(from, source, |ai| {
            let machines: Vec<_> = ai.turrets.iter().flatten().map(|t| t.sm.clone()).collect();
            let command = match &ai.derived {
                DerivedAi::Jet(jet) => Some(jet.most_recent_command.source),
                _ => None,
            };
            (machines, command)
        });
        if let Some((machines, command)) = held {
            turrets += machines.len();
            with_ai(to, slot, |ai| {
                let mut machines = machines.into_iter();
                for turret in ai.turrets.iter_mut().flatten() {
                    turret.sm = machines.next().expect("the same turret");
                }
                if let DerivedAi::Jet(jet) = &mut ai.derived {
                    jet.most_recent_command.source = command.expect("the same jet");
                }
            })
            .expect("the same unit");
        }

        let source = from.world.objects.get(source).expect("saved object");
        let object = to.world.objects.get_mut(slot).expect("object");
        for (weapon, saved) in object
            .weapon_set
            .weapons
            .iter_mut()
            .zip(&source.weapon_set.weapons)
        {
            if saved.is_none() && weapon.take().is_some() {
                kept += 1;
            }
        }
    }
    eprintln!("{kept} weapons taken away, {dozers} dozers, {turrets} turrets");
    order_updates_as(from, to);
}

/// The update modules in heap order: object id, module and priority.
fn updates(sim: &SimContext) -> Vec<((i32, usize, u32), ModuleSlot)> {
    let mut owners = BTreeMap::new();
    for slot in sim.world.objects.world_iter() {
        let id = sim.world.objects.id_of(slot).expect("id");
        let object = sim.world.objects.get(slot).expect("object");
        for (at, &(ms, _)) in object.behaviors.iter().enumerate() {
            owners.insert(ms, (id.0, at));
        }
    }
    let heap = sim.world.sleepy_updates.as_slice();
    heap.iter()
        .map(|&ms| {
            let (id, at) = owners[&ms];
            let priority = sim.world.modules.meta(ms).schedule.priority();
            ((id, at, priority), ms)
        })
        .collect()
}

/// `GameLogic::loadPostProcess` makes the update heap again from the object list,
/// so modules due on the same frame and phase run in another order. Every module
/// must be there with its saved frame and phase; then the order is copied.
fn order_updates_as(from: &SimContext, to: &mut SimContext) {
    let saved = updates(from);
    let loaded: BTreeMap<_, _> = updates(to).into_iter().collect();
    let keys: Vec<_> = saved.iter().map(|u| u.0).collect();
    let mut sorted = keys.clone();
    sorted.sort_unstable();
    let differ: Vec<_> = sorted
        .iter()
        .filter(|key| !loaded.contains_key(key))
        .take(20)
        .collect();
    assert!(
        differ.is_empty(),
        "updates the loaded game lacks: {differ:?}"
    );
    assert_eq!(keys.len(), loaded.len(), "update modules");

    let world = &mut to.world;
    world.sleepy_updates.clear(&mut world.modules);
    for key in keys {
        world
            .sleepy_updates
            .push_raw_for_load(&mut world.modules, loaded[&key]);
    }
}

//! The Chinook combat drop (`ChinookCombatDropState`, `ChinookAIUpdate.cpp`): a
//! Chinook ordered to drop onto a spot flies there, hangs its ropes from the
//! `RopeStart` bones, puts its rappellers out one by one at the `RopeEnd` bones and
//! flies on when the last one is down. The bones are given to the world here, as
//! the art would. No vectors hold this; the world and its rules are written below.

use zh_common::ini::{IniLoadType, IniReader};
use zh_common::math::{Coord3D, Matrix3D, Region3D};
use zh_common::types::{DrawableId, TeamId, TRUE};
use zh_common::xfer::{XferLoad, XferSave};
use zh_logic::arena::{ModuleSlot, ObjectSlot};
use zh_logic::combat::locomotor::LocomotorTemplate;
use zh_logic::gamelogic::frame::{run_frame, NoFrameSeams};
use zh_logic::modules::update::ai_update::{
    self, AiCall, AiCommandParms, AiCommandType, AiUpdate, DerivedAi,
};
use zh_logic::modules::update::chinook_ai_update::{
    state_id, ChinookStates, RopeInfo, DOING_COMBAT_DROP, FLYING,
};
use zh_logic::modules::CommandSourceType;
use zh_logic::rules::disabled_types::DisabledType;
use zh_logic::sim::{SimApi, SimContext, SimView};

const TEAM: TeamId = TeamId(1);
const HEIGHT: f32 = 60.0;

fn world() -> SimContext {
    let extent = Region3D {
        lo: Coord3D::new(0.0, 0.0, 0.0),
        hi: Coord3D::new(400.0, 400.0, 100.0),
    };
    let mut sim = SimContext::new();
    for block in [
        "Locomotor Legs\n  Surfaces = GROUND\n  Appearance = TWO_LEGS\n  Speed = 20\n  \
         TurnRate = 360\n  Acceleration = 120\n  Braking = 120\n  MinSpeed = 0\nEnd\n",
        "Locomotor Rotor\n  Surfaces = AIR\n  Appearance = HOVER\n  Speed = 60\n  \
         TurnRate = 180\n  Acceleration = 60\n  Braking = 60\n  MinSpeed = 0\n  Lift = 100\n  \
         PreferredHeight = 60\nEnd\n",
    ] {
        let mut locomotor = LocomotorTemplate::new();
        locomotor.parse_ini_block(block).expect("locomotor");
        locomotor.name = block[10..block.find('\n').unwrap()].trim().to_owned();
        sim.rules.locomotor_store.add_template(locomotor);
    }
    let body =
        "  Body = ActiveBody ModuleTag_Body\n    MaxHealth = 100\n    InitialHealth = 100\n  End\n";
    let ini = format!(
        "Object Ranger\n  KindOf = SELECTABLE INFANTRY CAN_RAPPEL\n  TransportSlotCount = 1\n  \
         Geometry = CYLINDER\n  GeometryMajorRadius = 4\n  GeometryHeight = 10\n\
         {body}  Behavior = PhysicsBehavior ModuleTag_Phys\n    Mass = 5\n  End\n  \
         Behavior = AIUpdateInterface ModuleTag_AI\n  End\n  Locomotor = SET_NORMAL Legs\nEnd\n\
         Object Chinook\n  KindOf = SELECTABLE VEHICLE AIRCRAFT TRANSPORT\n  \
         Geometry = CYLINDER\n  GeometryMajorRadius = 10\n  GeometryHeight = 10\n\
         {body}  Behavior = PhysicsBehavior ModuleTag_Phys\n    Mass = 50\n  End\n  \
         Behavior = ChinookAIUpdate ModuleTag_AI\n    NumRopes = 2\n    \
         PerRopeDelayMin = 300\n    PerRopeDelayMax = 600\n    RopeDropSpeed = 600\n    \
         WaitForRopesToDrop = Yes\n  End\n  \
         Behavior = TransportContain ModuleTag_Contain\n    Slots = 5\n    \
         AllowInsideKindOf = INFANTRY\n  End\n  Locomotor = SET_NORMAL Rotor\nEnd\n\
         Object GenericRope\nEnd\n"
    );
    let mut reader = IniReader::new("object.ini", ini.as_bytes(), IniLoadType::Overwrite);
    sim.rules
        .load_thing_templates_from_ini(&mut reader)
        .expect("templates");
    sim.rules.global_data.partition_cell_size = 20.0;
    sim.world.player_default_teams.insert(1, TEAM);
    sim.world.team_players.insert(TEAM, 1);
    sim.world.set_team_human(TEAM, TRUE);
    sim.init_partition(20.0, extent);
    sim.new_pathfind_map(&extent, 12.0);
    sim
}

fn spawn(sim: &mut SimContext, name: &str, at: Coord3D) -> ObjectSlot {
    let template = sim
        .rules
        .thing_factory
        .find_template_id(name)
        .expect("template");
    let slot = sim.spawn_object(template, TEAM, Coord3D::default(), 0.0);
    sim.set_object_position(slot, &at);
    slot
}

fn bones(at: [[f32; 3]; 2]) -> Vec<Matrix3D> {
    at.iter()
        .map(|&[x, y, z]| {
            let mut m = Matrix3D::identity();
            m.rows[0][3] = x;
            m.rows[1][3] = y;
            m.rows[2][3] = z;
            m
        })
        .collect()
}

fn ai_slot(sim: &SimContext, slot: ObjectSlot) -> ModuleSlot {
    sim.object(slot).and_then(|o| o.ai_slot).expect("AI")
}

fn chinook_ai(sim: &mut SimContext, slot: ObjectSlot) -> &mut AiUpdate {
    let ms = ai_slot(sim, slot);
    sim.world
        .modules
        .payload_mut(ms)
        .and_then(|m| m.as_any_mut())
        .and_then(|a| a.downcast_mut::<AiUpdate>())
        .expect("chinook AI")
}

fn flight_status(sim: &mut SimContext, slot: ObjectSlot) -> i32 {
    match &chinook_ai(sim, slot).derived {
        DerivedAi::Chinook(c) => c.flight_status,
        _ => panic!("not a chinook"),
    }
}

/// A Chinook hovering over the spot, three rangers inside and the rope bones given.
fn loaded_chinook(sim: &mut SimContext) -> (ObjectSlot, Vec<ObjectSlot>) {
    sim.world.pristine_bones.insert(
        ("Chinook".to_owned(), "RopeStart".to_owned()),
        bones([[-6.0, 0.0, 0.0], [6.0, 0.0, 0.0]]),
    );
    sim.world.pristine_bones.insert(
        ("Chinook".to_owned(), "RopeEnd".to_owned()),
        bones([[-6.0, 0.0, -2.0], [6.0, 0.0, -2.0]]),
    );
    let chinook = spawn(sim, "Chinook", Coord3D::new(200.0, 200.0, HEIGHT));
    let rangers: Vec<ObjectSlot> = (0..3)
        .map(|i| {
            spawn(
                sim,
                "Ranger",
                Coord3D::new(100.0, 100.0 + 10.0 * i as f32, 0.0),
            )
        })
        .collect();
    for &ranger in &rangers {
        sim.contain_add(chinook, ranger);
    }
    run_frame(sim, &mut NoFrameSeams);
    (chinook, rangers)
}

fn order_drop(sim: &mut SimContext, chinook: ObjectSlot) {
    let mut parms = AiCommandParms::new(AiCommandType::CombatDrop, CommandSourceType::FromPlayer);
    let at = *sim.object(chinook).expect("chinook").thing.get_position();
    parms.pos = Coord3D::new(at.x, at.y, 0.0);
    let ms = ai_slot(sim, chinook);
    let ctx = sim.world.modules.meta(ms).context(ms);
    ai_update::execute(sim, ctx, &AiCall::Command(parms));
}

/// Runs frames until the Chinook is in the drop state, and returns how many it took.
fn run_until_dropping(sim: &mut SimContext, chinook: ObjectSlot) -> usize {
    for frame in 0..600 {
        if flight_status(sim, chinook) == DOING_COMBAT_DROP {
            return frame;
        }
        run_frame(sim, &mut NoFrameSeams);
    }
    panic!("the chinook never began its drop");
}

#[test]
fn a_chinook_drops_its_rangers_down_its_ropes() {
    let mut sim = world();
    let (chinook, rangers) = loaded_chinook(&mut sim);
    order_drop(&mut sim, chinook);
    run_until_dropping(&mut sim, chinook);

    // `onEnter`: held in place, one rope per bone pair, hanging to the ground.
    let held = sim
        .object(chinook)
        .expect("chinook")
        .is_disabled_by_type(DisabledType::Held);
    assert_eq!(held, TRUE);
    let z = sim.object(chinook).expect("chinook").thing.get_position().z;
    let ropes = chinook_ai(&mut sim, chinook)
        .machine
        .chinook_states
        .ropes
        .clone();
    assert_eq!(ropes.len(), 2);
    for rope in &ropes {
        assert_eq!(
            rope.rope_drawable,
            Some(DrawableId::INVALID),
            "the headless client makes none"
        );
        assert_eq!(rope.rope_len_max, z, "from the bone down to the ground");
        assert!(rope.rope_len <= 1.0 + 20.0);
    }

    // The rangers leave one by one down the ropes, and the Chinook flies on.
    let mut out_frames = Vec::new();
    for frame in 0..900 {
        run_frame(&mut sim, &mut NoFrameSeams);
        let out = rangers
            .iter()
            .filter(|&&r| sim.object(r).is_some_and(|o| o.contained_by.is_none()))
            .count();
        if out > out_frames.len() {
            out_frames.push(frame);
        }
        if flight_status(&mut sim, chinook) == FLYING {
            break;
        }
    }
    assert_eq!(out_frames.len(), 3, "every ranger went down a rope");
    assert_eq!(flight_status(&mut sim, chinook), FLYING, "the drop ended");
    let held = sim
        .object(chinook)
        .expect("chinook")
        .is_disabled_by_type(DisabledType::Held);
    assert_ne!(held, TRUE);
    assert!(chinook_ai(&mut sim, chinook)
        .machine
        .chinook_states
        .ropes
        .is_empty());
    for &ranger in &rangers {
        let o = sim.object(ranger).expect("ranger");
        let p = o.thing.get_position();
        assert!(p.z < 1.0, "the ranger reached the ground: {p:?}");
        assert!(
            (p.x - 194.0).abs() < 1.0 || (p.x - 206.0).abs() < 1.0,
            "under a rope: {p:?}"
        );
    }
}

#[test]
fn a_chinook_without_rope_bones_fails_the_drop_and_keeps_its_rangers() {
    let mut sim = world();
    let chinook = spawn(&mut sim, "Chinook", Coord3D::new(200.0, 200.0, HEIGHT));
    let ranger = spawn(&mut sim, "Ranger", Coord3D::new(100.0, 100.0, 0.0));
    sim.contain_add(chinook, ranger);
    run_frame(&mut sim, &mut NoFrameSeams);
    order_drop(&mut sim, chinook);
    // Over the spot already, it moves on to the drop at once, which fails on
    // entering: the Chinook is idle again (and, idle in this world, falls; so the
    // check is made now).
    for _ in 0..2 {
        run_frame(&mut sim, &mut NoFrameSeams);
    }
    assert_eq!(sim.ai_current_state_id(chinook), 0, "idle");
    assert!(sim.object(ranger).expect("ranger").contained_by.is_some());
    assert_eq!(flight_status(&mut sim, chinook), FLYING);
    let held = sim
        .object(chinook)
        .expect("chinook")
        .is_disabled_by_type(DisabledType::Held);
    assert_ne!(held, TRUE);
    assert!(chinook_ai(&mut sim, chinook)
        .machine
        .chinook_states
        .ropes
        .is_empty());
}

#[test]
fn the_drop_state_saves_its_ropes() {
    let mut sim = world();
    let (chinook, _) = loaded_chinook(&mut sim);
    order_drop(&mut sim, chinook);
    run_until_dropping(&mut sim, chinook);
    // Into the drop, with a rappeller on a rope.
    for _ in 0..40 {
        run_frame(&mut sim, &mut NoFrameSeams);
        let ropes = &chinook_ai(&mut sim, chinook).machine.chinook_states.ropes;
        if ropes.iter().any(|r| !r.rappeller_ids.is_empty()) {
            break;
        }
    }
    let mut states = chinook_ai(&mut sim, chinook).machine.chinook_states.clone();
    assert!(states.ropes.iter().any(|r| !r.rappeller_ids.is_empty()));
    // The drawable ids the client gave.
    for (i, rope) in states.ropes.iter_mut().enumerate() {
        rope.rope_drawable = Some(DrawableId(77 + i as i32));
    }

    let mut save = XferSave::new();
    states
        .xfer(state_id::DO_COMBAT_DROP, &mut save)
        .expect("save");
    let mut back = ChinookStates::default();
    back.xfer(
        state_id::DO_COMBAT_DROP,
        &mut XferLoad::new(save.as_bytes()),
    )
    .expect("load");
    assert_eq!(back.ropes, states.ropes);
    let mut again = XferSave::new();
    back.xfer(state_id::DO_COMBAT_DROP, &mut again)
        .expect("save again");
    assert_eq!(again.as_bytes(), save.as_bytes());

    // Version, count, then per rope: drawable id, matrix (versioned), three reals,
    // frame, ids.
    let per_rope = |r: &RopeInfo| 4 + 1 + 48 + 12 + 4 + 1 + 2 + 4 * r.rappeller_ids.len();
    let expected: usize = 1 + 4 + states.ropes.iter().map(per_rope).sum::<usize>();
    assert_eq!(save.as_bytes().len(), expected);
    assert_eq!(&save.as_bytes()[5..9], &77i32.to_le_bytes());

    // A load into a state that already has ropes is refused, as the reference's.
    let mut busy = states.clone();
    assert!(!busy.ropes.is_empty());
    assert!(busy
        .xfer(
            state_id::DO_COMBAT_DROP,
            &mut XferLoad::new(save.as_bytes())
        )
        .is_err());
}

/// The whole AI module of a Chinook in the middle of its drop loads into another
/// Chinook and saves the same bytes again.
#[test]
fn a_chinook_saved_during_its_drop_loads_and_saves_the_same() {
    let mut sim = world();
    let (chinook, _) = loaded_chinook(&mut sim);
    order_drop(&mut sim, chinook);
    run_until_dropping(&mut sim, chinook);
    for _ in 0..40 {
        run_frame(&mut sim, &mut NoFrameSeams);
    }
    assert_eq!(
        sim.ai_current_state_id(chinook),
        state_id::DO_COMBAT_DROP as i32
    );
    let other = spawn(&mut sim, "Chinook", Coord3D::new(100.0, 300.0, HEIGHT));

    let save = |sim: &mut SimContext, slot: ObjectSlot| {
        let ms = ai_slot(sim, slot);
        sim.dispatch_module(ms, |m, sim, _| {
            let mut save = XferSave::new();
            m.xfer(&mut save, sim).expect("save");
            save.as_bytes().to_vec()
        })
        .expect("dispatch")
    };
    let bytes = save(&mut sim, chinook);
    let ms = ai_slot(&sim, other);
    sim.dispatch_module(ms, |m, sim, _| {
        m.xfer(&mut XferLoad::new(&bytes), sim).expect("load");
    })
    .expect("dispatch");
    // Bytes 7..11 are the frame the module next wakes, which the scheduler of the
    // world it is loaded into keeps, not the load.
    let again = save(&mut sim, other);
    assert_eq!(again.len(), bytes.len());
    assert_eq!(again[..7], bytes[..7]);
    assert_eq!(again[11..], bytes[11..]);
    let ropes = chinook_ai(&mut sim, chinook)
        .machine
        .chinook_states
        .ropes
        .clone();
    let loaded = chinook_ai(&mut sim, other)
        .machine
        .chinook_states
        .ropes
        .clone();
    assert_eq!(loaded.len(), 2);
    for (a, b) in ropes.iter().zip(&loaded) {
        // The headless client made no drawable (id 0), which a load does not find.
        assert_eq!(a.rope_drawable, Some(DrawableId::INVALID));
        assert_eq!(b.rope_drawable, None);
        let logic = |r: &RopeInfo| RopeInfo {
            rope_drawable: None,
            ..r.clone()
        };
        assert_eq!(logic(a), logic(b));
    }
}

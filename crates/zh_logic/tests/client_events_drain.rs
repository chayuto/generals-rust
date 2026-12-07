//! The client-facing event logs of `SimWorld` (`sim/client_events.rs`): a drain keeps them
//! bounded, and no log it empties is part of the CRC. The same holds for the test-only reports
//! of the observation sink (`sim/observations.rs`), which a game does not keep at all.

use zh_common::math::Coord3D;
use zh_common::types::{ObjectId, Real};
use zh_logic::sim::{prelude::*, RadarFeedback, SimContext};

fn fill(sim: &mut SimContext, n: usize) {
    for i in 0..n {
        let pos = Coord3D {
            x: i as Real,
            y: 0.0,
            z: 0.0,
        };
        sim.trigger_fx_list("FX_Test", &pos);
        sim.world.scorches.push((pos, 1.0));
        sim.world.floating_money_texts.push((ObjectId(1), pos, 5));
        sim.world.radar_feedback.push(RadarFeedback::Eva {
            message: "EVA_Test",
        });
    }
}

#[test]
fn a_log_stays_bounded_over_many_frames_when_drained_each_frame() {
    let mut sim = SimContext::default();
    let mut peak = 0;
    for _frame in 0..10_000 {
        fill(&mut sim, 3);
        peak = peak.max(sim.world.client_event_count());
        sim.world.drain_client_events();
        assert_eq!(sim.world.client_event_count(), 0);
    }
    assert_eq!(peak, 12, "one frame's events are all that is ever held");

    // Without the drain the same run holds everything.
    for _frame in 0..1_000 {
        fill(&mut sim, 3);
    }
    assert_eq!(sim.world.client_event_count(), 12_000);
}

/// No log the drain empties, and no list of the observation log, may be hashed or saved: its
/// name appears in none of the files that walk the world for the CRC, a save or a load.
#[test]
fn no_drained_log_is_in_the_crc_or_a_save() {
    let drain = include_str!("../src/sim/client_events.rs");
    let observations = include_str!("../src/sim/observations.rs");
    let walkers = [
        ("game_crc.rs", include_str!("../src/gamelogic/game_crc.rs")),
        (
            "save_game.rs",
            include_str!("../src/gamelogic/save_game.rs"),
        ),
        (
            "save_logic.rs",
            include_str!("../src/gamelogic/save_logic.rs"),
        ),
        (
            "save_object.rs",
            include_str!("../src/gamelogic/save_object.rs"),
        ),
        (
            "save_extra.rs",
            include_str!("../src/gamelogic/save_extra.rs"),
        ),
        (
            "load_game.rs",
            include_str!("../src/gamelogic/load_game.rs"),
        ),
        (
            "load_logic.rs",
            include_str!("../src/gamelogic/load_logic.rs"),
        ),
    ];
    let mut names = Vec::new();
    for line in drain.lines() {
        if let Some(rest) = line.trim().strip_prefix("self.") {
            if let Some(name) = rest.strip_suffix(".clear();") {
                names.push(name.to_owned());
            }
        }
    }
    assert!(names.len() >= 5, "found {} logs in the drain", names.len());
    let log = observations
        .split_once("pub struct ObservationLog {")
        .and_then(|(_, rest)| rest.split_once("\n}"))
        .expect("the declaration of ObservationLog")
        .0;
    let before = names.len();
    for line in log.lines() {
        if let Some((name, _)) = line.trim().strip_prefix("pub ").and_then(|l| l.split_once(':')) {
            names.push(name.to_owned());
        }
    }
    assert!(names.len() - before >= 30, "found {} observation lists", names.len() - before);
    for name in &names {
        for (file, text) in &walkers {
            assert!(
                !text.contains(name.as_str()),
                "`{name}` is a client log or an observation but `{file}` reads it"
            );
        }
    }
}

#[test]
fn the_logs_the_logic_reads_are_not_drained() {
    let mut sim = SimContext::default();
    sim.world
        .completed_upgrades
        .push((1, "Upgrade".to_owned(), ObjectId(1)));
    sim.world.drain_client_events();
    assert_eq!(sim.world.completed_upgrades.len(), 1);
}

/// A game's context keeps no observation; a test's records each one.
#[test]
fn only_a_recording_context_keeps_observations() {
    let mut game = SimContext::new();
    game.record_mine_detonation(ObjectId(1), ObjectId(2));
    assert!(game.observations.recorded().is_none());

    let mut test = SimContext::new().recording();
    test.record_mine_detonation(ObjectId(1), ObjectId(2));
    assert_eq!(test.observed().mine_detonations, vec![(ObjectId(1), ObjectId(2))]);
    test.observed_mut().mine_detonations.clear();
    assert!(test.observed().mine_detonations.is_empty());
}

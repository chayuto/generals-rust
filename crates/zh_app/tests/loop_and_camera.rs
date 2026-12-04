//! The frame loop and the camera input, with no retail data: a stand-in logic counts the frames
//! the loop gives it, and scripted device events go through the real translator chain.

use zh_app::app::{App, Logic};
use zh_app::input_chain::InputEvent;
use zh_app::view::{TacticalView, ViewSettings};
use zh_client_core::input::{KEY_DOWN, KEY_RIGHT};
use zh_common::io::recorder::ReplayCommand;
use zh_common::math::Coord3D;
use zh_logic::sim::SimContext;

/// A game that only counts the frames it is stepped, and keeps the commands it was given.
#[derive(Default)]
struct Counting {
    frame: u32,
    commands: Vec<ReplayCommand>,
}

impl Logic for Counting {
    fn frame(&self) -> u32 {
        self.frame
    }
    fn step(&mut self, commands: Vec<ReplayCommand>) -> Result<(), String> {
        self.frame += 1;
        self.commands.extend(commands);
        Ok(())
    }
    fn sim(&self) -> Option<&SimContext> {
        None
    }
    fn is_replay(&self) -> bool {
        false
    }
}

fn app() -> App<Counting> {
    let view = TacticalView::new(
        ViewSettings::default(),
        1280,
        720,
        Coord3D::new(1000.0, 1000.0, 0.0),
    );
    App::new(Counting::default(), view)
}

#[test]
fn the_logic_runs_n_frames_at_the_fixed_rate_whatever_the_render_rate() {
    // Ten seconds of client frames at each render rate: the logic frames are 300, +-1.
    for fps in [20.0f32, 30.0, 60.0, 75.0, 120.0, 144.0, 240.0, 500.0] {
        let mut app = app();
        let dt = 1.0 / fps;
        let ticks = (10.0 * fps) as u32;
        for _ in 0..ticks {
            app.tick(dt).unwrap();
        }
        let frames = app.logic.frame;
        // A client slower than the logic cannot run it at 30: one logic frame per client frame.
        let want = if fps < 30.0 { ticks } else { 300 };
        assert!(
            frames.abs_diff(want) <= 1,
            "{fps} client fps: {frames} logic frames, wanted {want}"
        );
    }
}

#[test]
fn a_faster_client_frame_runs_many_client_frames_per_logic_frame_with_a_phase_between() {
    let mut app = app();
    let mut steps = 0;
    let mut phases = Vec::new();
    for _ in 0..240 {
        let r = app.tick(1.0 / 120.0).unwrap();
        steps += r.logic_stepped as u32;
        phases.push(app.logic_frame_phase());
    }
    assert_eq!(steps, 60, "two seconds at 30 logic frames a second");
    assert_eq!(app.client_frames, 240);
    assert!(phases.iter().all(|p| (0.0..=1.0).contains(p)));
    assert!(phases.iter().any(|p| *p < 0.5) && phases.iter().any(|p| *p > 0.5));
}

#[test]
fn the_logic_does_not_run_while_time_is_frozen_and_resumes_after() {
    let mut app = app();
    app.pacer.time_frozen = true;
    for _ in 0..30 {
        app.tick(1.0 / 30.0).unwrap();
    }
    assert_eq!(app.logic.frame, 30, "the loop ignores frozen time for the logic like the reference");
    app.pacer.game_halted = true;
    for _ in 0..30 {
        app.tick(1.0 / 30.0).unwrap();
    }
    assert_eq!(app.logic.frame, 30, "a halted game does not step");
    app.pacer.game_halted = false;
    app.tick(1.0 / 30.0).unwrap();
    assert_eq!(app.logic.frame, 31);
}

/// Client frames of `dt` with the scripted `events` given before the first.
fn run(app: &mut App<Counting>, events: &[InputEvent], ticks: u32) {
    for e in events {
        app.input(*e);
    }
    for _ in 0..ticks {
        app.tick(1.0 / 30.0).unwrap();
    }
}

#[test]
fn the_wheel_zooms_the_camera_in_and_out() {
    let mut app = app();
    let before = app.view.height_above_ground;
    // Away from the user (positive) zooms in: the camera comes down, to its limit.
    run(&mut app, &[InputEvent::Wheel { x: 640, y: 360, notches: 15 }], 2);
    let in_height = app.view.height_above_ground;
    assert!(in_height < before, "{before} -> {in_height}");
    run(&mut app, &[InputEvent::Wheel { x: 640, y: 360, notches: -3 }], 2);
    assert!(app.view.height_above_ground > in_height);
    // The camera never leaves its height limits.
    run(&mut app, &[InputEvent::Wheel { x: 640, y: 360, notches: 1000 }], 2);
    assert_eq!(app.view.height_above_ground, app.view.min_height);
}

#[test]
fn the_arrow_keys_scroll_the_view_until_they_are_released() {
    let mut app = app();
    let start = app.view.pos;
    run(&mut app, &[InputEvent::KeyDown(KEY_RIGHT)], 10);
    let moved = app.view.pos;
    assert!(moved.x > start.x + 1.0, "{start:?} -> {moved:?}");
    assert!((moved.y - start.y).abs() < 1e-3);
    // Released: the scrolling stops, and the view stays where it is.
    run(&mut app, &[InputEvent::KeyUp(KEY_RIGHT)], 2);
    let stopped = app.view.pos;
    run(&mut app, &[], 10);
    assert_eq!(app.view.pos, stopped);
    // Down scrolls the view south.
    run(&mut app, &[InputEvent::KeyDown(KEY_DOWN)], 10);
    assert!(app.view.pos.y < stopped.y - 1.0);
}

#[test]
fn dragging_with_the_right_button_scrolls_the_view_with_the_drag() {
    let mut app = app();
    let start = app.view.pos;
    run(
        &mut app,
        &[
            InputEvent::RightDown { x: 640, y: 360 },
            InputEvent::MouseMove { x: 760, y: 360 },
        ],
        10,
    );
    assert!(app.view.pos.x > start.x + 1.0, "{:?}", app.view.pos);
    run(&mut app, &[InputEvent::RightUp { x: 760, y: 360 }], 2);
    let stopped = app.view.pos;
    run(&mut app, &[], 5);
    assert_eq!(app.view.pos, stopped);
}

#[test]
fn dragging_with_the_middle_button_turns_the_view() {
    let mut app = app();
    let angle = app.view.angle;
    run(
        &mut app,
        &[
            InputEvent::MiddleDown { x: 640, y: 360 },
            InputEvent::MouseMove { x: 740, y: 360 },
        ],
        3,
    );
    // `LookAtTranslator`: 0.01 radian a pixel.
    assert!((app.view.angle - (angle + 1.0)).abs() < 1e-3, "{}", app.view.angle);
    // A middle click with no drag puts the angle back to the default.
    run(&mut app, &[InputEvent::MiddleUp { x: 740, y: 360 }], 2);
    let mut app = self::app();
    app.view.set_angle(1.0);
    run(
        &mut app,
        &[
            InputEvent::MiddleDown { x: 640, y: 360 },
            InputEvent::MiddleUp { x: 640, y: 360 },
        ],
        2,
    );
    assert_eq!(app.view.angle, app.view.default_angle);
}

#[test]
fn the_cursor_at_the_screen_edge_scrolls_only_when_the_window_allows_it() {
    let mut app = app();
    let start = app.view.pos;
    run(&mut app, &[InputEvent::MouseMove { x: 0, y: 360 }], 10);
    assert_eq!(app.view.pos, start, "an offscreen run has no edge scrolling");
    let mut app = self::app();
    app.edge_scroll = true;
    run(&mut app, &[InputEvent::MouseMove { x: 0, y: 360 }], 10);
    assert!(app.view.pos.x < start.x - 1.0, "{:?}", app.view.pos);
}

#[test]
fn camera_input_never_sends_a_command_to_the_logic() {
    let mut app = app();
    run(
        &mut app,
        &[
            InputEvent::KeyDown(KEY_RIGHT),
            InputEvent::Wheel { x: 640, y: 360, notches: 2 },
            InputEvent::RightDown { x: 640, y: 360 },
            InputEvent::MouseMove { x: 700, y: 360 },
            InputEvent::RightUp { x: 700, y: 360 },
        ],
        10,
    );
    assert!(app.logic.commands.is_empty(), "{:?}", app.logic.commands);
    assert_eq!(app.logic.frame, 10);
}

#[test]
fn the_surrender_reaches_the_logic_as_the_local_players_self_destruct() {
    use zh_logic::gamelogic::message_stream::GameMessageType;
    let mut app = app();
    app.local_player = 2;
    run(&mut app, &[], 2);
    assert!(app.logic.commands.is_empty());
    app.send_surrender();
    run(&mut app, &[], 2);
    let sent: Vec<_> = app
        .logic
        .commands
        .iter()
        .filter(|c| c.msg_type == GameMessageType::MsgSelfDestruct as i32)
        .collect();
    assert_eq!(sent.len(), 1, "{:?}", app.logic.commands);
    assert_eq!(sent[0].player_index, 2);
    // The flag that hands the assets to a living ally.
    assert!(sent[0].arg(0).as_bool());
}

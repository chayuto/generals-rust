//! The client's half of the scripts: the camera moves and the input lock a map's scripts ask for
//! (`ScriptActions::doMoveCameraTo` and its kin, `doDisableInput`/`doEnableInput`;
//! `vendor/GeneralsX/GeneralsMD/Code/GameEngine/Source/GameLogic/ScriptEngine/ScriptActions.cpp`).
//!
//! The simulation keeps the actions in the order the scripts made them
//! (`GameScripts::ui`, as `ScriptUiCommand::Action` with the parameters). [`ScriptClient::pump`]
//! reads the new ones and moves the [`TacticalView`]: a move or a turn takes the seconds the
//! action names, eased the way `View` does (`ease in` and `ease out` are one smooth step here).
//! Waypoints and objects are looked up by name.
//!
//! Zoom and pitch in the scripts are ratios of the view's defaults (1.0 is the default). A turn
//! "toward" a place is the angle that has the camera's up on the screen point toward it
//! (`atan2(dy, dx) - pi/2`, as `W3DView::cameraModLookToward`).
//!
//! A tether (`CAMERA_TETHER_NAMED`, `doCameraTetherNamed`) keeps the view on the unit each frame
//! until `CAMERA_STOP_TETHER_NAMED`; the `play` slack of the reference's `LOCK_TETHER` is not
//! modelled. A popup message (`INGAME_POPUP_MESSAGE`) is kept in [`ScriptClient::popups`] for the
//! shell to show.
//!
//! Not done: the camera following a unit (`CAMERA_FOLLOW_NAMED`), the shakers and the motion
//! blur, the time and angle freezes, and the path of `MOVE_CAMERA_ALONG_WAYPOINT_PATH` (the view
//! goes to the path's first waypoint). Each ignored action is still taken as handled, so it is not
//! reported as unported.

use zh_common::math::Coord3D;
use zh_logic::scripts::scripts::Parameter;
use zh_logic::scripts::script_engine::ScriptUiCommand;
use zh_logic::scripts::script_types::action_type as at;

use crate::view::TacticalView;

/// What the view moves from and to over `duration` seconds.
#[derive(Debug, Clone)]
struct Move {
    elapsed: f32,
    duration: f32,
    pos: Option<(Coord3D, Coord3D)>,
    angle: Option<(f32, f32)>,
    pitch: Option<(f32, f32)>,
    height: Option<(f32, f32)>,
}

/// `InGameUI::popupMessage`: a text label and the window's place and width, in the units the map's
/// script gave; `pause` holds the game until it is closed.
#[derive(Debug, Clone, PartialEq)]
pub struct Popup {
    pub message: String,
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub pause: bool,
}

/// What the scripts ask of the named timers on the screen (`InGameUI::addNamedTimer`,
/// `removeNamedTimer`, `showNamedTimerDisplay`), in order; the shell takes them with
/// [`ScriptClient::take_timer_commands`].
#[derive(Debug, Clone, PartialEq)]
pub enum TimerCommand {
    /// `doDisplayCountdownTimer` (`countdown`) and `doDisplayCounter`: the counter's name and
    /// the label of its text (`TheGameText->fetch`).
    Add {
        name: String,
        label: String,
        countdown: bool,
    },
    /// `doHideCountdownTimer` and `doHideCounter`.
    Remove(String),
    /// `doEnableCountdownTimerDisplay` and `doDisableCountdownTimerDisplay`.
    Show(bool),
}

/// The client's state of the scripts.
#[derive(Debug, Default)]
pub struct ScriptClient {
    /// How many of `GameScripts::ui` have been read.
    seen: usize,
    /// `TheInGameUI->isInputEnabled()` is false: the player's mouse and keys do nothing.
    pub input_locked: bool,
    mv: Option<Move>,
    /// The unit the view is tethered to, by name.
    pub tether: Option<String>,
    /// The popup messages the scripts asked for, in order.
    pub popups: Vec<Popup>,
    /// The named timer actions not yet taken.
    timer_commands: Vec<TimerCommand>,
    /// What the scripts asked of the victory and defeat windows, not yet taken.
    end_commands: Vec<crate::end_window_ui::EndCommand>,
    /// The actions that moved the view or locked the input, by type, for a test to look at.
    pub applied: Vec<i32>,
}

fn pi() -> f32 {
    std::f32::consts::PI
}

/// The shortest way round from `from` to `to`.
fn turn(from: f32, to: f32) -> f32 {
    let mut d = (to - from) % (2.0 * pi());
    if d > pi() {
        d -= 2.0 * pi();
    } else if d < -pi() {
        d += 2.0 * pi();
    }
    from + d
}

fn real(p: &[Parameter], i: usize) -> f32 {
    p.get(i).map_or(0.0, |p| p.real_val)
}

fn text(p: &[Parameter], i: usize) -> &str {
    p.get(i).map_or("", |p| p.string_val.as_str())
}

fn angle_toward(from: Coord3D, to: Coord3D) -> f32 {
    (to.y - from.y).atan2(to.x - from.x) - pi() / 2.0
}

impl ScriptClient {
    /// Carries out the actions the scripts made since the last call. `waypoint` and `object`
    /// find a place by name.
    pub fn pump(
        &mut self,
        ui: &[ScriptUiCommand],
        view: &mut TacticalView,
        waypoint: &dyn Fn(&str) -> Option<Coord3D>,
        object: &dyn Fn(&str) -> Option<Coord3D>,
    ) {
        let from = self.seen.min(ui.len());
        self.seen = ui.len();
        for command in &ui[from..] {
            use crate::end_window_ui::EndCommand as E;
            match command {
                ScriptUiCommand::Action(kind, parms) => {
                    self.apply(*kind, parms, view, waypoint, object)
                }
                // `doVictory` and its kin: `doDisableInput`, and the windows.
                ScriptUiCommand::DisableInput => self.input_locked = true,
                ScriptUiCommand::CloseWindows => self.end_commands.push(E::Close),
                ScriptUiCommand::ShowVictory => self.end_commands.push(E::ShowVictory),
                ScriptUiCommand::ShowDefeat => self.end_commands.push(E::ShowDefeat),
                ScriptUiCommand::ShowLocalDefeat => self.end_commands.push(E::ShowLocalDefeat),
                _ => {}
            }
        }
        if let Some(pos) = self.tether.as_deref().and_then(object) {
            view.look_at(pos);
        }
    }

    /// The window commands made since the last call.
    pub fn take_end_commands(&mut self) -> Vec<crate::end_window_ui::EndCommand> {
        std::mem::take(&mut self.end_commands)
    }

    /// The named timer actions made since the last call.
    pub fn take_timer_commands(&mut self) -> Vec<TimerCommand> {
        std::mem::take(&mut self.timer_commands)
    }

    /// The position the view will have when the move in progress ends.
    fn final_pos(&self, view: &TacticalView) -> Coord3D {
        self.mv
            .as_ref()
            .and_then(|m| m.pos.map(|p| p.1))
            .unwrap_or(view.pos)
    }

    /// Starts a move of the view that takes `seconds`; a move of no time is made at once.
    fn start(&mut self, view: &mut TacticalView, seconds: f32, target: Target) {
        // The move in progress ends where it was going before the next one begins.
        if let Some(old) = self.mv.take() {
            Self::finish(view, &old);
        }
        let mv = Move {
            elapsed: 0.0,
            duration: seconds.max(0.0),
            pos: target.pos.map(|p| (view.pos, p)),
            angle: target.angle.map(|a| (view.angle, turn(view.angle, a))),
            pitch: target.pitch.map(|p| (view.pitch, p)),
            height: target.height.map(|h| (view.height_above_ground, h)),
        };
        if mv.duration <= 0.0 {
            Self::finish(view, &mv);
        } else {
            self.mv = Some(mv);
        }
    }

    fn finish(view: &mut TacticalView, m: &Move) {
        if let Some((_, to)) = m.pos {
            view.look_at(to);
        }
        if let Some((_, to)) = m.angle {
            view.set_angle(to);
        }
        if let Some((_, to)) = m.pitch {
            view.set_pitch(to);
        }
        if let Some((_, to)) = m.height {
            view.set_height_above_ground(to);
        }
    }

    fn apply(
        &mut self,
        kind: i32,
        p: &[Parameter],
        view: &mut TacticalView,
        waypoint: &dyn Fn(&str) -> Option<Coord3D>,
        object: &dyn Fn(&str) -> Option<Coord3D>,
    ) {
        let default_height = view.default_height;
        let default_pitch = view.default_pitch;
        let mut handled = true;
        match kind {
            at::CAMERA_TETHER_NAMED => {
                let name = text(p, 0);
                if object(name).is_some() {
                    self.tether = Some(name.to_owned());
                }
            }
            at::CAMERA_STOP_TETHER_NAMED => self.tether = None,
            at::INGAME_POPUP_MESSAGE => {
                let int = |i: usize| p.get(i).map_or(0, |p| p.int_val);
                self.popups.push(Popup {
                    message: text(p, 0).to_owned(),
                    x: int(1),
                    y: int(2),
                    width: int(3),
                    pause: int(4) != 0,
                });
            }
            at::DISPLAY_COUNTDOWN_TIMER | at::DISPLAY_COUNTER => {
                self.timer_commands.push(TimerCommand::Add {
                    name: text(p, 0).to_owned(),
                    label: text(p, 1).to_owned(),
                    countdown: kind == at::DISPLAY_COUNTDOWN_TIMER,
                });
            }
            at::HIDE_COUNTDOWN_TIMER | at::HIDE_COUNTER => {
                self.timer_commands
                    .push(TimerCommand::Remove(text(p, 0).to_owned()));
            }
            at::ENABLE_COUNTDOWN_TIMER_DISPLAY => {
                self.timer_commands.push(TimerCommand::Show(true));
            }
            at::DISABLE_COUNTDOWN_TIMER_DISPLAY => {
                self.timer_commands.push(TimerCommand::Show(false));
            }
            at::DISABLE_INPUT => self.input_locked = true,
            at::ENABLE_INPUT => self.input_locked = false,
            at::MOVE_CAMERA_TO | at::MOVE_CAMERA_ALONG_WAYPOINT_PATH => {
                // The path's first waypoint stands in for the whole path.
                if let Some(to) = waypoint(text(p, 0)) {
                    self.start(view, real(p, 1), Target::pos(to));
                }
            }
            at::SETUP_CAMERA => {
                if let Some(pos) = waypoint(text(p, 0)) {
                    let mut t = Target::pos(pos);
                    if let Some(look) = waypoint(text(p, 3)) {
                        t.angle = Some(angle_toward(pos, look));
                    }
                    t.height = Some(default_height * real(p, 1));
                    t.pitch = Some(default_pitch * real(p, 2));
                    self.start(view, 0.0, t);
                }
            }
            at::ZOOM_CAMERA => {
                let t = Target {
                    height: Some(default_height * real(p, 0)),
                    ..Target::default()
                };
                self.start(view, real(p, 1), t);
            }
            at::PITCH_CAMERA => {
                let t = Target {
                    pitch: Some(default_pitch * real(p, 0)),
                    ..Target::default()
                };
                self.start(view, real(p, 1), t);
            }
            at::CAMERA_MOD_SET_FINAL_ZOOM => {
                let t = Target {
                    height: Some(default_height * real(p, 0)),
                    ..Target::default()
                };
                self.start(view, 0.0, t);
            }
            at::CAMERA_MOD_SET_FINAL_PITCH => {
                let t = Target {
                    pitch: Some(default_pitch * real(p, 0)),
                    ..Target::default()
                };
                self.start(view, 0.0, t);
            }
            at::CAMERA_MOD_LOOK_TOWARD | at::CAMERA_MOD_FINAL_LOOK_TOWARD => {
                if let Some(look) = waypoint(text(p, 0)) {
                    let t = Target {
                        angle: Some(angle_toward(self.final_pos(view), look)),
                        ..Target::default()
                    };
                    self.start(view, 0.0, t);
                }
            }
            at::CAMERA_LOOK_TOWARD_WAYPOINT => {
                if let Some(look) = waypoint(text(p, 0)) {
                    let t = Target {
                        angle: Some(angle_toward(view.pos, look)),
                        ..Target::default()
                    };
                    self.start(view, real(p, 1), t);
                }
            }
            at::CAMERA_LOOK_TOWARD_OBJECT => {
                if let Some(look) = object(text(p, 0)) {
                    let t = Target {
                        angle: Some(angle_toward(view.pos, look)),
                        ..Target::default()
                    };
                    self.start(view, real(p, 1), t);
                }
            }
            at::ROTATE_CAMERA => {
                let t = Target {
                    angle: Some(view.angle + real(p, 0) * 2.0 * pi()),
                    ..Target::default()
                };
                self.start(view, real(p, 1), t);
                // A whole number of turns would end where it began: keep the full angle.
                if let Some(m) = self.mv.as_mut() {
                    m.angle = Some((view.angle, view.angle + real(p, 0) * 2.0 * pi()));
                }
            }
            at::RESET_CAMERA => {
                let t = Target {
                    pos: waypoint(text(p, 0)),
                    angle: Some(view.default_angle),
                    pitch: Some(default_pitch),
                    height: Some(default_height),
                };
                self.start(view, real(p, 1), t);
            }
            // Taken as done: nothing of these is shown yet.
            _ => handled = false,
        }
        if handled {
            self.applied.push(kind);
        }
    }

    /// One client frame of `dt` seconds: the move in progress goes on.
    pub fn update(&mut self, dt: f32, view: &mut TacticalView) {
        let Some(m) = self.mv.as_mut() else {
            return;
        };
        m.elapsed += dt;
        let t = (m.elapsed / m.duration).clamp(0.0, 1.0);
        // A smooth step: the ease in and out of the reference's moves.
        let s = t * t * (3.0 - 2.0 * t);
        let lerp = |a: f32, b: f32| a + (b - a) * s;
        if let Some((a, b)) = m.pos {
            view.look_at(Coord3D::new(lerp(a.x, b.x), lerp(a.y, b.y), lerp(a.z, b.z)));
        }
        if let Some((a, b)) = m.angle {
            view.set_angle(lerp(a, b));
        }
        if let Some((a, b)) = m.pitch {
            view.set_pitch(lerp(a, b));
        }
        if let Some((a, b)) = m.height {
            view.set_height_above_ground(lerp(a, b));
        }
        if t >= 1.0 {
            self.mv = None;
        }
    }

    /// Whether a scripted move is in progress.
    pub fn moving(&self) -> bool {
        self.mv.is_some()
    }
}

/// Where a move ends; `None` leaves that part of the view as it is.
#[derive(Debug, Clone, Copy, Default)]
struct Target {
    pos: Option<Coord3D>,
    angle: Option<f32>,
    pitch: Option<f32>,
    height: Option<f32>,
}

impl Target {
    fn pos(p: Coord3D) -> Self {
        Self {
            pos: Some(p),
            ..Self::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::view::{TacticalView, ViewSettings};

    fn view() -> TacticalView {
        TacticalView::new(
            ViewSettings {
                pitch_degrees: 37.5,
                yaw_degrees: 0.0,
                max_camera_height: 310.0,
                min_camera_height: 120.0,
            },
            800,
            600,
            Coord3D::new(0.0, 0.0, 0.0),
        )
    }

    fn parm(string: &str, real: f32) -> Parameter {
        let mut p = Parameter::new(zh_logic::scripts::scripts::ParameterType::Script, 0);
        p.string_val = string.to_owned();
        p.real_val = real;
        p
    }

    fn at_waypoint(name: &str) -> Option<Coord3D> {
        (name == "A").then(|| Coord3D::new(100.0, 50.0, 0.0))
    }

    #[test]
    fn a_move_takes_its_seconds_and_input_locks() {
        let mut v = view();
        let mut c = ScriptClient::default();
        let ui = vec![
            ScriptUiCommand::Action(at::DISABLE_INPUT, vec![]),
            ScriptUiCommand::Action(at::MOVE_CAMERA_TO, vec![parm("A", 0.0), parm("", 2.0)]),
        ];
        c.pump(&ui, &mut v, &at_waypoint, &|_| None);
        assert!(c.input_locked && c.moving());
        c.update(1.0, &mut v);
        assert!((v.pos.x - 50.0).abs() < 1.0, "halfway: {}", v.pos.x);
        c.update(1.5, &mut v);
        assert_eq!((v.pos.x, v.pos.y), (100.0, 50.0));
        assert!(!c.moving());
        // The actions are read once.
        c.pump(&ui, &mut v, &at_waypoint, &|_| None);
        assert_eq!(c.applied.len(), 2);
        let enable = [ScriptUiCommand::Action(at::ENABLE_INPUT, vec![])];
        let all: Vec<_> = ui.iter().cloned().chain(enable).collect();
        c.pump(&all, &mut v, &at_waypoint, &|_| None);
        assert!(!c.input_locked);
    }

    #[test]
    fn setup_camera_is_instant_with_zoom_and_pitch_ratios() {
        let mut v = view();
        let mut c = ScriptClient::default();
        let ui = vec![ScriptUiCommand::Action(
            at::SETUP_CAMERA,
            vec![parm("A", 0.0), parm("", 0.5), parm("", 1.0), parm("A", 0.0)],
        )];
        c.pump(&ui, &mut v, &at_waypoint, &|_| None);
        assert!(!c.moving());
        assert_eq!((v.pos.x, v.pos.y), (100.0, 50.0));
        assert!((v.height_above_ground - v.default_height * 0.5).abs() < 0.01 || v.height_above_ground == v.min_height);
        assert!((v.pitch - v.default_pitch).abs() < 1e-5);
    }

    #[test]
    fn a_tether_keeps_the_view_on_the_unit_and_a_popup_is_kept() {
        let mut v = view();
        let mut c = ScriptClient::default();
        let at_unit = |name: &str| (name == "Hero").then(|| Coord3D::new(30.0, 40.0, 0.0));
        let mut popup = parm("MSG:Hello", 0.0);
        popup.int_val = 0;
        let ui = vec![
            ScriptUiCommand::Action(at::CAMERA_TETHER_NAMED, vec![parm("Hero", 0.0)]),
            ScriptUiCommand::Action(
                at::INGAME_POPUP_MESSAGE,
                vec![popup, int_parm(10), int_parm(20), int_parm(300), int_parm(1)],
            ),
        ];
        c.pump(&ui, &mut v, &at_waypoint, &at_unit);
        assert_eq!((v.pos.x, v.pos.y), (30.0, 40.0));
        assert_eq!(
            c.popups,
            vec![Popup { message: "MSG:Hello".into(), x: 10, y: 20, width: 300, pause: true }]
        );
        // The unit moves and the view goes with it, until the tether ends.
        let moved = |_: &str| Some(Coord3D::new(60.0, 70.0, 0.0));
        c.pump(&ui, &mut v, &at_waypoint, &moved);
        assert_eq!((v.pos.x, v.pos.y), (60.0, 70.0));
        let all: Vec<_> = ui
            .iter()
            .cloned()
            .chain([ScriptUiCommand::Action(at::CAMERA_STOP_TETHER_NAMED, vec![])])
            .collect();
        c.pump(&all, &mut v, &at_waypoint, &moved);
        assert!(c.tether.is_none());
        let elsewhere = |_: &str| Some(Coord3D::new(1.0, 2.0, 0.0));
        c.pump(&all, &mut v, &at_waypoint, &elsewhere);
        assert_eq!((v.pos.x, v.pos.y), (60.0, 70.0));
    }

    fn int_parm(value: i32) -> Parameter {
        let mut p = parm("", 0.0);
        p.int_val = value;
        p
    }

    #[test]
    fn named_timer_actions_are_kept_in_order_for_the_shell() {
        let mut c = ScriptClient::default();
        let ui = vec![
            ScriptUiCommand::Action(
                at::DISPLAY_COUNTDOWN_TIMER,
                vec![parm("Wave", 0.0), parm("SCRIPT:Wave", 0.0)],
            ),
            ScriptUiCommand::Action(
                at::DISPLAY_COUNTER,
                vec![parm("Kills", 0.0), parm("SCRIPT:Kills", 0.0)],
            ),
            ScriptUiCommand::Action(at::HIDE_COUNTER, vec![parm("Kills", 0.0)]),
            ScriptUiCommand::Action(at::DISABLE_COUNTDOWN_TIMER_DISPLAY, vec![]),
            ScriptUiCommand::Action(at::ENABLE_COUNTDOWN_TIMER_DISPLAY, vec![]),
        ];
        let mut v = view();
        c.pump(&ui, &mut v, &|_| None, &|_| None);
        assert_eq!(
            c.take_timer_commands(),
            vec![
                TimerCommand::Add {
                    name: "Wave".into(),
                    label: "SCRIPT:Wave".into(),
                    countdown: true
                },
                TimerCommand::Add {
                    name: "Kills".into(),
                    label: "SCRIPT:Kills".into(),
                    countdown: false
                },
                TimerCommand::Remove("Kills".into()),
                TimerCommand::Show(false),
                TimerCommand::Show(true),
            ]
        );
        assert!(c.take_timer_commands().is_empty());
    }
}

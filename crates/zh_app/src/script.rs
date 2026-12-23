//! `--script FILE`: the program played by a script, in a window or offscreen, for checking a
//! build on a machine with the game installed.
//!
//! A script sends the device events a player's mouse and keyboard would ([`InputEvent`]), so what
//! it exercises is the menus, the control bar and the input chain, not shortcuts into them. It
//! names menu buttons by their window names and buildings by a part of their template names, so
//! it does not depend on the window's size. While it runs, the real mouse and keyboard are
//! ignored; `hand-over` gives them back.
//!
//! In `--out DIR` it leaves `NN_name.png` for each `shot`, and `log.txt` with a line a step. A
//! shot that is nearly all one colour fails the script, as does any step that does not come true
//! in time. The pictures show retail content: write them outside the repository's tracked files.
//!
//! One command a line, `#` starts a comment. Times are seconds of game time:
//!
//! ```text
//! skip-movies              Escape until no movie is up
//! screen KIND              wait for a menu screen (MainMenu, Skirmish, Score, ...)
//! click NAME               click the window NAME of the top menu once it is shown
//! faction NAME             the human's faction in the skirmish lobby, by a part of its name
//! opponent LEVEL           the first opponent of the lobby: easy, medium or hard
//! map NAME                 pick a map in the open map list, by a part of its name
//! game FRAME               wait for the game to reach logic frame FRAME
//! wait SECONDS
//! key NAME                 press a key of the command map (KEY_ESC, KEY_F9, ...)
//! look home|enemy          put the camera over a base
//! build PART               a builder places the structure through the bar, and finishes it
//! train PART N             the structure trains N of the first unit it offers
//! army N                   wait for N units that are not builders
//! attack                   box the army and attack-move it to the enemy's base
//! fight SECONDS            wait until an enemy or own object is lost
//! frame-back FRAMES        the logic frame went back by at least FRAMES since the last save
//! speed N                  run N client frames a drawn frame
//! shot NAME                save a picture of the frame
//! differs A B PERCENT      shots A and B differ in at least PERCENT of their pixels
//! hand-over                give the game to the player and stop the script
//! quit
//! ```

use std::collections::{BTreeMap, VecDeque};
use std::io::Write;
use std::path::PathBuf;

use zh_client_core::input::KEY_ESC;
use zh_client_core::place_xlat::{PendingBuild, PlaceHost};
use zh_client_core::select_xlat::SelectionHost;
use zh_common::math::{Coord3D, ICoord2D};
use zh_common::types::ObjectId;
use zh_logic::player::build_assistant::LegalBuildCode;
use zh_logic::rules::command_button::GuiCommandType;
use zh_logic::rules::kind_of::KindOfType;
use zh_logic::rules::object_status_types::ObjectStatusType;
use zh_logic::sim::SimContext;
use zh_render::{Extras, Renderer, Scene};

use crate::app::{App, Logic, SessionLogic};
use crate::host::AppHost;
use crate::input_chain::InputEvent;
use crate::program::Program;
use crate::window::Drive;

/// The script that opens the menus and starts and leaves a game.
pub const SMOKE: &str = include_str!("../scripts/smoke.txt");
/// The script that plays a skirmish: build, train, attack, save and load.
pub const SKIRMISH: &str = include_str!("../scripts/skirmish.txt");

type Game = App<SessionLogic<'static>>;
type Expanded = Result<Vec<Task>, String>;

/// What a script is made of when it runs.
enum Task {
    /// The name of the command that follows, for the log.
    Begin(String),
    /// One device event.
    Event(InputEvent),
    /// Client frames to let pass.
    Frames(u32),
    /// Runs once, and may put more tasks in front of the rest.
    Do(Box<dyn FnOnce(&mut Program, &mut State) -> Expanded>),
    /// Runs every client frame until it is true, or fails after the seconds.
    Until(
        f32,
        String,
        Box<dyn FnMut(&mut Program) -> Result<bool, String>>,
    ),
    Shot(String),
    HandOver,
    Quit,
}

fn run(f: impl FnOnce(&mut Program, &mut State) -> Expanded + 'static) -> Task {
    Task::Do(Box::new(f))
}

fn until(
    seconds: f32,
    what: impl Into<String>,
    f: impl FnMut(&mut Program) -> Result<bool, String> + 'static,
) -> Task {
    Task::Until(seconds, what.into(), Box::new(f))
}

/// What the steps remember.
#[derive(Default)]
struct State {
    speed: u32,
    shots: BTreeMap<String, (u32, u32, Vec<u8>)>,
    saved_frame: Option<u32>,
}

/// How much of a picture is one colour, and how many colours it has.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PictureStats {
    pub colours: usize,
    pub dominant: f32,
}

impl PictureStats {
    pub fn of(rgba: &[u8]) -> PictureStats {
        let mut counts: BTreeMap<[u8; 3], u32> = BTreeMap::new();
        for px in rgba.chunks_exact(4) {
            *counts.entry([px[0], px[1], px[2]]).or_default() += 1;
        }
        let total = (rgba.len() / 4).max(1) as f32;
        PictureStats {
            colours: counts.len(),
            dominant: counts.values().copied().max().unwrap_or(0) as f32 / total,
        }
    }

    /// Whether a frame of the game could look like this: not one flat colour.
    pub fn is_blank(&self) -> bool {
        self.colours < 16 || self.dominant > 0.98
    }
}

/// The share of pixels that differ by more than a little, in percent; all, when the sizes differ.
pub fn difference(a: &(u32, u32, Vec<u8>), b: &(u32, u32, Vec<u8>)) -> f32 {
    if (a.0, a.1) != (b.0, b.1) || a.2.len() != b.2.len() || a.2.is_empty() {
        return 100.0;
    }
    let changed =
        a.2.chunks_exact(4)
            .zip(b.2.chunks_exact(4))
            .filter(|(p, q)| (0..3).any(|i| p[i].abs_diff(q[i]) > 8))
            .count();
    changed as f32 * 400.0 / a.2.len() as f32
}

// ---- reading the game ---------------------------------------------------------------------

struct Owned {
    id: ObjectId,
    name: String,
    structure: bool,
    unfinished: bool,
    builder: bool,
    owner: i32,
}

/// The live objects that belong to a player.
fn objects(sim: &SimContext) -> Vec<Owned> {
    let w = &sim.world;
    (1..w.next_object_id)
        .map(ObjectId)
        .filter_map(|id| {
            let rec = w.objects.slot_by_id(id).and_then(|s| w.objects.get(s))?;
            if rec.is_effectively_dead() != 0 {
                return None;
            }
            let owner = sim.player_of_team(rec.team_id)?.index;
            let t = rec.thing.get_template(&sim.rules.thing_factory);
            Some(Owned {
                id,
                name: t.get_name().to_owned(),
                structure: t.is_kind_of(KindOfType::Structure) != 0,
                unfinished: rec
                    .status
                    .test(ObjectStatusType::UnderConstruction.as_i32())
                    != 0,
                builder: t.is_kind_of(KindOfType::Dozer) != 0,
                owner,
            })
        })
        .collect()
}

fn mine(g: &Game) -> Vec<Owned> {
    let mut all = objects(&g.logic.session.state.sim);
    all.retain(|o| o.owner == g.local_player);
    all
}

fn position(g: &Game, id: ObjectId) -> Option<Coord3D> {
    let w = &g.logic.session.state.sim.world;
    let p = w
        .objects
        .slot_by_id(id)
        .and_then(|s| w.objects.get(s))?
        .thing
        .get_position();
    Some(Coord3D::new(p.x, p.y, p.z))
}

/// Another player's command centre, or any structure of a player that has one.
fn enemy_base(g: &Game) -> Option<Coord3D> {
    let all = objects(&g.logic.session.state.sim);
    let centre = all
        .iter()
        .find(|o| o.owner != g.local_player && o.structure && o.name.contains("CommandCenter"))?;
    position(g, centre.id)
}

fn game<'p>(p: &'p mut Program) -> Result<&'p mut Game, String> {
    p.game.as_mut().ok_or_else(|| "no game runs".to_owned())
}

/// A shown, enabled bar button of `command` whose object name has `part` in it.
fn bar_slot(g: &Game, command: GuiCommandType, part: &str) -> Option<usize> {
    let ui = g.control_bar.as_ref()?;
    let store = &g.logic.session.state.sim.rules.command_store;
    (0..18).find(|&i| {
        ui.command_button_state(i) == Some((true, true))
            && ui.bar.slots[i]
                .command
                .and_then(|b| store.button(b))
                .is_some_and(|b| b.command == command && b.object.contains(part))
    })
}

fn slot_centre(g: &Game, slot: usize) -> Result<(i32, i32), String> {
    let (x, y, w, h) = g
        .control_bar
        .as_ref()
        .and_then(|b| b.command_button_rect(slot))
        .ok_or("the bar has no such button")?;
    Ok((x + w / 2, y + h / 2))
}

// ---- what the commands do -----------------------------------------------------------------

/// A click a player could make: the cursor goes there, the button goes down, and up a frame later.
fn click_at((x, y): (i32, i32)) -> Vec<Task> {
    vec![
        Task::Event(InputEvent::MouseMove { x, y }),
        Task::Frames(1),
        Task::Event(InputEvent::LeftDown { x, y }),
        Task::Frames(2),
        Task::Event(InputEvent::LeftUp { x, y }),
        Task::Frames(4),
    ]
}

fn click_window(name: String) -> Vec<Task> {
    let shown = name.clone();
    vec![
        until(20.0, format!("{name} is shown"), move |p| {
            Ok(p.shell
                .find_window(&shown)
                .is_some_and(|w| p.shell.is_shown(w)))
        }),
        // The panel slides in: the button has stopped moving.
        Task::Frames(45),
        run(move |p, _| {
            let w = p
                .shell
                .find_window(&name)
                .ok_or(format!("no window {name}"))?;
            Ok(click_at(p.shell.centre_of(w)))
        }),
    ]
}

/// Puts the camera over an object and clicks it.
fn select(id: ObjectId) -> Vec<Task> {
    vec![
        run(move |p, _| {
            let g = game(p)?;
            let at = position(g, id).ok_or("the object is gone")?;
            g.view.look_at(at);
            Ok(vec![Task::Frames(4)])
        }),
        run(move |p, _| {
            let g = game(p)?;
            let w = &g.logic.session.state.sim.world;
            let rec = w
                .objects
                .slot_by_id(id)
                .and_then(|s| w.objects.get(s))
                .ok_or("the object is gone")?;
            let at = rec.thing.get_position();
            let half = rec.geometry.get_max_height_above_position() * 0.5;
            let mid = Coord3D::new(at.x, at.y, at.z + half);
            Ok(click_at(
                g.view
                    .world_to_screen(mid)
                    .ok_or("the object is off the screen")?,
            ))
        }),
        until(3.0, "the click selected the object", move |p| {
            Ok(game(p)?.ui.selected.contains(&id))
        }),
    ]
}

fn press_slot(command: GuiCommandType, part: String) -> Vec<Task> {
    let waited = part.clone();
    vec![
        until(
            120.0,
            format!("the bar offers {command:?} {part}"),
            move |p| Ok(bar_slot(game(p)?, command, &waited).is_some()),
        ),
        run(move |p, _| {
            let g = game(p)?;
            let slot = bar_slot(g, command, &part).ok_or("the button went away")?;
            Ok(click_at(slot_centre(g, slot)?))
        }),
    ]
}

/// A place in view where the pending structure may stand.
fn legal_spot(g: &Game, builder: ObjectId) -> Option<(i32, i32)> {
    let pending = g.ui.pending_build?;
    let mut ui = g.ui.clone();
    let mut view = g.view.clone();
    let (w, h) = (g.view.width, g.view.height);
    let mut host = AppHost {
        sim: Some(&g.logic.session.state.sim),
        ui: &mut ui,
        view: &mut view,
        time_ms: 0,
        edge_scroll: false,
        base_over_update_fps_ratio: 1.0,
        in_replay: false,
    };
    let build = PendingBuild {
        template_id: pending.template_id,
        is_line_build: false,
    };
    let angle = host.place_angle();
    // From the middle of the view out, above the control bar.
    let mut spots: Vec<(i32, i32)> = (h / 8..h * 3 / 5)
        .step_by(12)
        .flat_map(|y| (w / 10..w * 9 / 10).step_by(12).map(move |x| (x, y)))
        .collect();
    spots.sort_by_key(|&(x, y)| (x - w / 2).pow(2) + (y - h * 3 / 8).pow(2));
    spots.into_iter().find(|&(x, y)| {
        host.view_screen_to_terrain(ICoord2D { x, y })
            .is_some_and(|pos| {
                host.place_is_location_legal(builder, build, pos, angle) == LegalBuildCode::Ok
            })
    })
}

fn build(part: String) -> Vec<Task> {
    vec![run(move |p, _| {
        let g = game(p)?;
        let builder = mine(g)
            .into_iter()
            .find(|o| o.builder && !o.structure)
            .ok_or("no builder")?
            .id;
        let had: Vec<ObjectId> = mine(g)
            .iter()
            .filter(|o| o.structure)
            .map(|o| o.id)
            .collect();
        let mut t = select(builder);
        t.extend(press_slot(GuiCommandType::DozerConstruct, part.clone()));
        t.push(until(3.0, "the button started a placement", |p| {
            Ok(game(p)?.ui.pending_build.is_some())
        }));
        t.push(run(move |p, _| {
            Ok(click_at(
                legal_spot(game(p)?, builder).ok_or("no legal place in view")?,
            ))
        }));
        t.push(until(3.0, "the click placed the structure", |p| {
            Ok(game(p)?.ui.pending_build.is_none())
        }));
        t.push(until(240.0, format!("{part} is finished"), move |p| {
            Ok(mine(game(p)?).iter().any(|o| {
                o.structure && !o.unfinished && o.name.contains(&part) && !had.contains(&o.id)
            }))
        }));
        Ok(t)
    })]
}

fn train(part: String, n: usize) -> Vec<Task> {
    vec![run(move |p, _| {
        let id = mine(game(p)?)
            .into_iter()
            .find(|o| o.structure && !o.unfinished && o.name.contains(&part))
            .ok_or_else(|| format!("no {part}"))?
            .id;
        let mut t = select(id);
        for _ in 0..n {
            t.extend(press_slot(GuiCommandType::UnitBuild, String::new()));
        }
        Ok(t)
    })]
}

fn army(g: &Game) -> Vec<ObjectId> {
    mine(g)
        .into_iter()
        .filter(|o| !o.structure && !o.builder)
        .map(|o| o.id)
        .collect()
}

fn attack() -> Vec<Task> {
    vec![
        run(|p, _| {
            let g = game(p)?;
            let first = *army(g).first().ok_or("no army")?;
            let at = position(g, first).ok_or("the army is gone")?;
            g.view.look_at(at);
            let (w, h) = (g.view.width, g.view.height);
            let (from, to) = ((w / 12, h / 8), (w * 11 / 12, h * 11 / 20));
            let mut t = vec![
                Task::Frames(4),
                Task::Event(InputEvent::MouseMove {
                    x: from.0,
                    y: from.1,
                }),
                Task::Frames(2),
                Task::Event(InputEvent::LeftDown {
                    x: from.0,
                    y: from.1,
                }),
                Task::Frames(2),
            ];
            for i in 1..=10 {
                t.push(Task::Event(InputEvent::MouseMove {
                    x: from.0 + (to.0 - from.0) * i / 10,
                    y: from.1 + (to.1 - from.1) * i / 10,
                }));
                t.push(Task::Frames(2));
            }
            t.push(Task::Event(InputEvent::LeftUp { x: to.0, y: to.1 }));
            t.push(until(3.0, "the box selected units", |p| {
                Ok(game(p)?.ui.selected.len() >= 2)
            }));
            t.push(Task::Shot("army_selected".into()));
            Ok(t)
        }),
        run(|_, _| Ok(press_slot(GuiCommandType::AttackMove, String::new()))),
        run(|p, _| {
            let g = game(p)?;
            let at = enemy_base(g).ok_or("no enemy base")?;
            g.view.look_at(at);
            let (w, h) = (g.view.width, g.view.height);
            let sent = g.sent.len();
            let mut t = vec![Task::Frames(4)];
            t.extend(click_at((w / 2, h / 3)));
            t.push(until(3.0, "the click ordered the attack-move", move |p| {
                use zh_logic::gamelogic::message_stream::GameMessageType::MsgDoAttackmoveto;
                Ok(game(p)?.sent[sent..]
                    .iter()
                    .any(|(_, c)| c.msg_type == MsgDoAttackmoveto as i32))
            }));
            Ok(t)
        }),
    ]
}

/// The tasks of one script line.
fn parse_line(line: &str) -> Expanded {
    let words: Vec<&str> = line.split_whitespace().collect();
    let arg = |i: usize| -> Result<String, String> {
        words
            .get(i)
            .map(|w| (*w).to_owned())
            .ok_or(format!("`{line}` needs an argument"))
    };
    let number = |i: usize| -> Result<f32, String> {
        arg(i)?
            .parse::<f32>()
            .map_err(|_| format!("`{line}`: {} is not a number", words[i]))
    };
    let rest = || -> Result<String, String> { arg(1).map(|_| words[1..].join(" ")) };
    Ok(match words[0] {
        "skip-movies" => {
            let mut n = 0u32;
            vec![until(20.0, "no movie is up", move |p| {
                if !p.movie_up() {
                    return Ok(true);
                }
                n += 1;
                if n % 20 == 10 {
                    p.input(InputEvent::KeyDown(KEY_ESC));
                    p.input(InputEvent::KeyUp(KEY_ESC));
                }
                Ok(false)
            })]
        }
        "screen" => {
            let kind = arg(1)?;
            vec![until(30.0, format!("the {kind} screen"), move |p| {
                Ok(p.game.is_none()
                    && p.shell
                        .top()
                        .is_some_and(|t| format!("{:?}", t.kind) == kind))
            })]
        }
        "click" => click_window(arg(1)?),
        "faction" => {
            let name = rest()?;
            vec![run(move |p, _| {
                let factions = &p.shell.data.factions;
                let at = factions
                    .iter()
                    .position(|(_, n)| n.contains(&name))
                    .ok_or_else(|| format!("no faction {name} in {factions:?}"))?;
                // Row 0 is random.
                p.shell
                    .select_combo("ComboBoxPlayerTemplate0", at as i32 + 1);
                Ok(vec![Task::Frames(10)])
            })]
        }
        "opponent" => {
            let row = match arg(1)?.as_str() {
                "easy" => 2,
                "medium" => 3,
                "hard" => 4,
                other => return Err(format!("no level {other}")),
            };
            vec![run(move |p, _| {
                p.shell.select_combo("ComboBoxPlayer1", row);
                Ok(vec![Task::Frames(10)])
            })]
        }
        "map" => {
            let name = rest()?.to_lowercase();
            vec![run(move |p, _| {
                let listed = p.shell.menus.map_select.listed.clone();
                let at = listed
                    .iter()
                    .position(|m| m.to_lowercase().contains(&name))
                    .ok_or_else(|| format!("no map {name} in {listed:?}"))?;
                p.shell.select_list_row("ListboxMap", at as i32);
                Ok(vec![Task::Frames(10)])
            })]
        }
        "game" => {
            let frame = number(1)? as u32;
            // Loading the map is one long client frame, so it costs no game time.
            vec![until(
                60.0 + frame as f32 / 15.0,
                format!("game frame {frame}"),
                move |p| Ok(p.game.as_ref().is_some_and(|g| g.logic.frame() >= frame)),
            )]
        }
        "wait" => vec![Task::Frames((number(1)? * 30.0) as u32)],
        "key" => {
            let name = arg(1)?;
            let key = crate::keys::code_of(&name).ok_or(format!("no key {name}"))?;
            vec![
                run(move |p, s| {
                    if key == crate::saves::KEY_QUICK_SAVE {
                        s.saved_frame = Some(game(p)?.logic.frame());
                    }
                    Ok(Vec::new())
                }),
                Task::Event(InputEvent::KeyDown(key)),
                Task::Frames(3),
                Task::Event(InputEvent::KeyUp(key)),
                Task::Frames(10),
            ]
        }
        "look" => {
            let home = match arg(1)?.as_str() {
                "home" => true,
                "enemy" => false,
                other => return Err(format!("look home or enemy, not {other}")),
            };
            vec![run(move |p, _| {
                let g = game(p)?;
                let at = if home {
                    let own = mine(g);
                    let o = own.iter().find(|o| o.structure).or(own.first());
                    position(g, o.ok_or("nothing is left at home")?.id)
                } else {
                    enemy_base(g)
                };
                g.view.look_at(at.ok_or("no such base")?);
                Ok(vec![Task::Frames(15)])
            })]
        }
        "build" => build(arg(1)?),
        "train" => train(arg(1)?, number(2)? as usize),
        "army" => {
            let n = number(1)? as usize;
            vec![until(240.0, format!("{n} units"), move |p| {
                Ok(army(game(p)?).len() >= n)
            })]
        }
        "attack" => attack(),
        "fight" => {
            let seconds = number(1)?;
            vec![run(move |p, _| {
                let g = game(p)?;
                let before: Vec<ObjectId> = objects(&g.logic.session.state.sim)
                    .iter()
                    .map(|o| o.id)
                    .collect();
                Ok(vec![until(seconds, "something was destroyed", move |p| {
                    let now: Vec<ObjectId> = objects(&game(p)?.logic.session.state.sim)
                        .iter()
                        .map(|o| o.id)
                        .collect();
                    Ok(before.iter().any(|id| !now.contains(id)))
                })])
            })]
        }
        "frame-back" => {
            let by = number(1)? as u32;
            vec![run(move |p, s| {
                let saved = s.saved_frame.ok_or("nothing was saved")?;
                let now = game(p)?.logic.frame();
                if now <= saved + by {
                    Ok(Vec::new())
                } else {
                    Err(format!(
                        "the load left the game at frame {now}, saved at {saved}"
                    ))
                }
            })]
        }
        "speed" => {
            let n = number(1)?.max(1.0) as u32;
            vec![run(move |_, s| {
                s.speed = n;
                Ok(Vec::new())
            })]
        }
        "shot" => vec![Task::Shot(arg(1)?)],
        "differs" => {
            let (a, b, least) = (arg(1)?, arg(2)?, number(3)?);
            vec![run(move |_, s| {
                let get = |n: &String| s.shots.get(n).ok_or(format!("no shot {n}"));
                let d = difference(get(&a)?, get(&b)?);
                if d >= least {
                    Ok(Vec::new())
                } else {
                    Err(format!(
                        "{a} and {b} differ in {d:.1}% of their pixels, not {least}%"
                    ))
                }
            })]
        }
        "hand-over" => vec![Task::HandOver],
        "quit" => vec![Task::Quit],
        other => return Err(format!("unknown command {other}")),
    })
}

fn parse(text: &str) -> Result<VecDeque<Task>, String> {
    let mut out = VecDeque::new();
    for (i, line) in text.lines().enumerate() {
        let line = line.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        let tasks = parse_line(line).map_err(|e| format!("line {}: {e}", i + 1))?;
        out.push_back(Task::Begin(line.to_owned()));
        out.extend(tasks);
    }
    Ok(out)
}

/// The program with a script at its controls.
pub struct Pilot<'p, 'r> {
    program: &'p mut Program<'r>,
    tasks: VecDeque<Task>,
    state: State,
    out: PathBuf,
    log: std::fs::File,
    /// The renderer of the pictures, made with the first one.
    renderer: Option<Renderer>,
    shots: u32,
    /// Seconds the task in front has waited, and client frames it has let pass.
    waited: f32,
    passed: u32,
    /// The command that runs, and when it began.
    command: String,
    drawn: u32,
    started: std::time::Instant,
    /// The player has the game.
    handed_over: bool,
    /// Why the script failed.
    pub failure: Option<String>,
}

impl<'p, 'r> Pilot<'p, 'r> {
    pub fn new(program: &'p mut Program<'r>, script: &str, out: PathBuf) -> Result<Self, String> {
        let tasks = parse(script)?;
        std::fs::create_dir_all(&out).map_err(|e| format!("cannot make {}: {e}", out.display()))?;
        let log = std::fs::File::create(out.join("log.txt")).map_err(|e| e.to_string())?;
        Ok(Self {
            program,
            tasks,
            state: State {
                speed: 1,
                ..State::default()
            },
            out,
            log,
            renderer: None,
            shots: 0,
            waited: 0.0,
            passed: 0,
            command: String::new(),
            drawn: 0,
            started: std::time::Instant::now(),
            handed_over: false,
            failure: None,
        })
    }

    fn note(&mut self, line: &str) {
        let at = self.started.elapsed().as_secs_f32();
        let frame = self.program.game.as_ref().map(|g| g.logic.frame());
        let frame = frame.map_or("menu".to_owned(), |f| format!("frame {f}"));
        let line = format!("{at:7.1}s {frame:>12} {line}");
        eprintln!("{line}");
        let _ = writeln!(self.log, "{line}");
        let _ = self.log.flush();
    }

    fn fail(&mut self, why: String) {
        let screens = self.program.shell.stack_files().join(", ");
        let why = format!("{}: {why}", self.command);
        self.note(&format!("FAILED {why} (screens: {screens})"));
        self.failure = Some(why);
        // A last look at what was on the screen.
        self.tasks.clear();
        self.tasks.push_back(Task::Shot("failure".into()));
        self.tasks.push_back(Task::Quit);
        self.waited = 0.0;
        self.passed = 0;
    }

    fn next(&mut self) {
        self.tasks.pop_front();
        self.waited = 0.0;
        self.passed = 0;
    }

    /// Runs the tasks that are due before the next client frame. `false`: the program ends.
    fn advance(&mut self, dt: f32) -> bool {
        loop {
            let Some(task) = self.tasks.front_mut() else {
                return false;
            };
            match task {
                Task::Frames(n) => {
                    if self.passed >= *n {
                        self.next();
                        continue;
                    }
                    self.passed += 1;
                    return true;
                }
                Task::Until(limit, what, check) => match check(self.program) {
                    Ok(true) => self.next(),
                    Ok(false) if self.waited < *limit => {
                        self.waited += dt;
                        return true;
                    }
                    Ok(false) => {
                        let why = format!("not within {limit} s: {what}");
                        self.fail(why);
                    }
                    Err(e) => self.fail(e),
                },
                // The frame that is drawn next is the picture.
                Task::Shot(_) => return true,
                Task::HandOver => {
                    self.note("handed over to the player");
                    self.handed_over = true;
                    self.tasks.clear();
                    self.program.set_edge_scroll(true);
                    return true;
                }
                Task::Quit => {
                    let secs = self.started.elapsed().as_secs_f32().max(0.001);
                    let verdict = if self.failure.is_some() {
                        "FAILED"
                    } else {
                        "PASSED"
                    };
                    self.note(&format!(
                        "{verdict}: {} frames drawn in {secs:.1} s ({:.1} a second)",
                        self.drawn,
                        self.drawn as f32 / secs
                    ));
                    return false;
                }
                Task::Begin(_) | Task::Event(_) | Task::Do(_) => {
                    let task = self.tasks.pop_front().expect("checked");
                    self.waited = 0.0;
                    self.passed = 0;
                    match task {
                        Task::Begin(name) => {
                            self.note(&name);
                            self.command = name;
                        }
                        Task::Event(e) => self.program.input(e),
                        Task::Do(f) => match f(self.program, &mut self.state) {
                            Ok(more) => more
                                .into_iter()
                                .rev()
                                .for_each(|t| self.tasks.push_front(t)),
                            Err(e) => self.fail(e),
                        },
                        _ => unreachable!(),
                    }
                }
            }
        }
    }

    fn keep(&mut self, name: String, (w, h): (u32, u32), pixels: Vec<u8>) {
        self.shots += 1;
        let stats = PictureStats::of(&pixels);
        let file = format!("{:02}_{name}.png", self.shots);
        self.note(&format!(
            "  picture {file}: {w}x{h}, {} colours, {:.0}% the commonest",
            stats.colours,
            stats.dominant * 100.0
        ));
        let png = zh_render::png::encode_rgba_compressed(w, h, &pixels);
        let written = std::fs::write(self.out.join(&file), png);
        let blank = stats.is_blank() && self.failure.is_none();
        self.state.shots.insert(name, (w, h, pixels));
        self.next();
        if let Err(e) = written {
            self.fail(format!("{file}: {e}"));
        } else if blank {
            self.fail(format!("{file} is blank"));
        }
    }

    /// Plays the script with no window, a thirtieth of a second a client frame.
    pub fn run_offscreen(&mut self, (w, h): (u32, u32)) -> Result<(), String> {
        while self.tick(1.0 / 30.0)? {
            if matches!(self.tasks.front(), Some(Task::Shot(_))) {
                self.frame(w, h, |_, _| ())?;
            }
        }
        Ok(())
    }
}

impl Drive for Pilot<'_, '_> {
    fn resize(&mut self, width: i32, height: i32) {
        self.program.resize(width, height)
    }

    /// The player's own mouse and keyboard wait for the script.
    fn input(&mut self, event: InputEvent) {
        if self.handed_over {
            self.program.input(event)
        }
    }

    fn tick(&mut self, dt: f32) -> Result<bool, String> {
        if self.handed_over {
            return self.program.tick(dt);
        }
        for _ in 0..self.state.speed {
            if !self.advance(dt) {
                return Ok(false);
            }
            match self.program.tick(dt) {
                Ok(true) => {}
                // The script pressed Exit Game: that is the end it asked for.
                Ok(false) => {
                    self.note("the program ended");
                    return Ok(false);
                }
                Err(e) => {
                    self.note(&format!("FAILED {}: {e}", self.command));
                    return Err(e);
                }
            }
            if self.handed_over || matches!(self.tasks.front(), Some(Task::Shot(_))) {
                break;
            }
        }
        Ok(true)
    }

    fn frame_number(&self) -> u32 {
        0
    }

    fn frame<R>(
        &mut self,
        width: u32,
        height: u32,
        f: impl FnOnce(&Scene, &Extras) -> R,
    ) -> Result<R, String> {
        self.drawn += 1;
        let Some(Task::Shot(name)) = self.tasks.front() else {
            return self.program.frame(width, height, f);
        };
        let name = name.clone();
        if self.renderer.is_none() {
            let renderer = Renderer::new().ok_or("no GPU adapter")?;
            self.note(&format!("  pictures drawn on {}", renderer.adapter_name));
            self.renderer = Some(renderer);
        }
        let renderer = self.renderer.as_ref().expect("just made");
        let (pixels, shown) = self.program.frame(width, height, |scene, extras| {
            (renderer.render_with(scene, extras), f(scene, extras))
        })?;
        self.keep(name, (width, height), pixels);
        Ok(shown)
    }

    fn set_edge_scroll(&mut self, _on: bool) {
        // The cursor of the script rests anywhere: the edges scroll only for a player.
        self.program.set_edge_scroll(self.handed_over);
    }

    fn requested_size(&mut self) -> Option<(i32, i32)> {
        self.program.requested_size.take()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_scripts_that_come_with_the_program_parse() {
        for (name, text) in [("smoke", SMOKE), ("skirmish", SKIRMISH)] {
            let tasks = parse(text).unwrap_or_else(|e| panic!("{name}: {e}"));
            assert!(
                tasks.iter().any(|t| matches!(t, Task::Shot(_))),
                "{name} takes pictures"
            );
        }
    }

    #[test]
    fn a_bad_line_is_named() {
        let error = |text| parse(text).err().unwrap();
        assert!(error("wait 1\n\ndance").starts_with("line 3: unknown command"));
        assert!(error("click").contains("needs an argument"));
        assert!(error("wait soon").contains("is not a number"));
        assert!(error("key KEY_NOPE").contains("no key"));
        assert!(parse("# only a comment\n").unwrap().is_empty());
    }

    #[test]
    fn a_flat_picture_is_blank_and_a_varied_one_is_not() {
        let black = vec![0u8; 64 * 64 * 4];
        assert!(PictureStats::of(&black).is_blank());
        let varied: Vec<u8> = (0..64 * 64u32)
            .flat_map(|i| [(i % 251) as u8, (i % 13) as u8, 7, 255])
            .collect();
        assert!(!PictureStats::of(&varied).is_blank());
    }

    #[test]
    fn the_difference_counts_changed_pixels() {
        let a = (2, 2, vec![0u8; 16]);
        let mut b = a.clone();
        assert_eq!(difference(&a, &b), 0.0);
        b.2[0] = 200;
        assert_eq!(difference(&a, &b), 25.0);
        assert_eq!(difference(&a, &(1, 4, b.2)), 100.0);
    }
}

//! The animation logic of every retail model draw module against the reference
//! (`tests/cpp_harness/gen_model_anim_retail.cpp`, vector
//! `docs/golden_vectors/ModelAnim.json`): for each module, twenty condition flag
//! sets applied through `replaceModelConditionState`, each followed by three drawn
//! frames (`doDrawModule` of the base class, then the render object's transform
//! update) 33, 400 and 4000 ms apart, with `setAnimationLoopDuration` after every
//! fifth set. Each step records the current and pending state, the chosen animation,
//! and the render object's animation (name, frame count, mode, stored frame, frame
//! rate multiplier, computed frame, direction, completeness). The client random
//! stream is seeded from the FNV-1a 64 of `<template>#<module>`. One count and
//! FNV-1a 64 digest over the sorted `anim|<template>=...` lines. Packet: none (device
//! code, slice R1 of `docs/CLIENT_ARCHITECTURE_PLAN.md`).
//!
//! Needs the game (`ZH_DIR`, default `$HOME/Games/generalszh`); passes without
//! checking anything when it is absent. `DUMP_ANIM=<file>` writes the lines for a
//! diff with the oracle's `ORACLE_DUMP`.

mod common;

use zh_client_core::model_draw::{AnimInfo, DrawInputs, ModelDraw, RenderEnv, RenderKind};
use zh_common::io::file::OsDiskFileHost;
use zh_common::random_value::PrngState;
use zh_logic::gamelogic::game_engine::{mount_game_archives, GameDataLoader};
use zh_logic::object::model_bones::draw_specs;
use zh_logic::object::model_draw::StateId;

const JSON: &str = include_str!("../../../docs/golden_vectors/ModelAnim.json");

struct Env<'a, 'b>(&'a mut common::Assets<'b>);

impl RenderEnv for Env<'_, '_> {
    fn render_kind(&mut self, model: &str) -> RenderKind {
        if self.0.is_hlod(model) {
            RenderKind::Hlod
        } else if self.0.is_mesh(model) {
            RenderKind::Static
        } else {
            RenderKind::None
        }
    }

    fn anim(&mut self, name: &str) -> Option<AnimInfo> {
        let (a, _) = self.0.animation(name)?;
        Some(AnimInfo {
            num_frames: a.num_frames as u32,
            frame_rate: a.frame_rate as f32,
        })
    }
}

fn real(v: f32) -> String {
    format!("{:08x}", v.to_bits())
}

fn index(s: Option<StateId>) -> i64 {
    match s {
        None => -1,
        Some(StateId::Condition(i)) => i as i64,
        Some(StateId::Transition(_)) => -2,
    }
}

/// What the oracle's `record` writes.
fn record(d: &ModelDraw, now: u32) -> String {
    let mut v = format!(
        "{},{},{}",
        index(d.state.cur()),
        index(d.state.next()),
        d.which_anim
    );
    v += match d.render {
        RenderKind::None => ",n",
        RenderKind::Static => ",s",
        RenderKind::Hlod => ",h",
    };
    if d.render == RenderKind::Hlod {
        match &d.playing {
            Some(p) => {
                let (cf, dir) = p
                    .clock
                    .current_frame(p.anim.num_frames, p.anim.frame_rate, now);
                v += &format!(
                    ":{}/{}/{}/{}/{}/{}/{}{}",
                    p.name,
                    p.anim.num_frames,
                    p.clock.mode as i32,
                    real(p.clock.frame),
                    real(p.clock.frame_rate_multiplier),
                    real(cf),
                    real(dir),
                    if p.clock.is_complete(p.anim.num_frames) {
                        "!"
                    } else {
                        "."
                    }
                );
            }
            None => v += ":none",
        }
    }
    v + ";"
}

#[test]
fn every_retail_module_animates_as_the_reference() {
    let Some(dir) = common::game_dir() else {
        zh_common::retail_skip!("retail data absent");
        return;
    };
    let fs = mount_game_archives(&OsDiskFileHost, &dir);
    let mut loader = GameDataLoader::new();
    loader.load_startup(&fs);
    let rules = &loader.rules;
    let mut assets = common::Assets::new(&fs, &dir);

    let mut lines = Vec::new();
    let (mut templates, mut modules, mut steps) = (0, 0, 0);
    for template in rules.thing_factory.templates_in_first_order() {
        let specs: Vec<_> = draw_specs(rules, template).collect();
        if specs.is_empty() {
            continue;
        }
        let name = template.get_name();
        templates += 1;
        let mut all = String::new();
        for (i, (_, spec)) in specs.iter().enumerate() {
            modules += 1;
            let tag = format!("{name}#{i}");
            let mut rng = PrngState::new();
            let mut step = 0;
            // The stream is seeded again before every call, as the oracle does.
            let mut reseed = |rng: &mut PrngState| {
                let t = format!("{tag}@{step}");
                step += 1;
                rng.init_random_with_seed(common::fnv(common::FNV_BASIS, t.as_bytes()) as u32);
            };
            let mut d = ModelDraw::new();
            // The oracle runs inside a logic update, and the drawable's creation put the module
            // in the state for no flags, which validated it.
            d.state.in_logic_update = true;
            // Making the draw module validated its states for the normal time and weather, which sets
            // `TURRETS_VALID` in the module data (an oracle running inside a logic update).
            d.state.in_logic_update = true;
            d.state.validate_for_time_and_weather(spec, false, false);
            let mut now = 0u32;
            let mut v = format!("{i}{{");
            for (k, f) in common::flag_sets(spec, &tag).iter().enumerate() {
                reseed(&mut rng);
                d.replace_model_condition_state(spec, f, &mut Env(&mut assets), &mut rng, now);
                v += &format!(
                    "S{}|",
                    d.state
                        .cur()
                        .map_or(-1, |c| spec.state(c).animations.len() as i64)
                );
                v += &record(&d, now);
                let has_anims = d
                    .state
                    .cur()
                    .is_some_and(|c| !spec.state(c).animations.is_empty());
                if k % 5 == 2 && has_anims {
                    d.set_animation_loop_duration(15 + k as u32);
                    v += "D";
                    v += &record(&d, now);
                }
                for ms in [33u32, 400, 4000] {
                    now += ms;
                    reseed(&mut rng);
                    d.do_draw_module(
                        spec,
                        &DrawInputs::default(),
                        &mut Env(&mut assets),
                        &mut rng,
                        now,
                    );
                    d.update_transforms(now);
                    v += "F";
                    v += &record(&d, now);
                    steps += 1;
                }
            }
            v += "}";
            all += &v;
        }
        lines.push(format!("anim|{name}={all}"));
    }
    eprintln!("templates={templates} modules={modules} steps={steps}");
    common::check_digests("ANIM", lines, JSON);
}

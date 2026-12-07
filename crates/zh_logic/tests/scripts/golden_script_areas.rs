//! The trigger area conditions against the reference
//! (`tests/cpp_harness/gen_script_areas.cpp`): objects move through polygon
//! triggers, the port's [`TriggerState`] follows them and the engine evaluates
//! the same conditions. The world is a stand-in holding what the harness holds.

use zh_common::math::{Coord3D, ICoord3D};
use zh_common::types::{Int, ObjectId, Real, UnsignedInt};
use zh_logic::gamelogic::global_data::GameDifficulty;
use zh_logic::object::trigger_areas::TriggerState;
use zh_logic::rules::science::ScienceType;
use zh_logic::scripts::script_area::{AreaUnit, UnitArea};
use zh_logic::scripts::script_engine::{
    PowerReading, ScriptEngine, ScriptPlayer, ScriptTeamId, ScriptUiCommand, ScriptWorld,
    TeamPrototypeInfo,
};
use zh_logic::scripts::scripts::{Condition, Parameter, ParameterType, ScriptAction};
use zh_logic::spatial::PolygonTrigger;

const GOLDEN: &str = include_str!("../../../../docs/golden_vectors/SCRIPT_AREAS.json");
const PLAYERS: [&str; 3] = ["Neutral", "Alpha", "Bravo"];
const TEAMS: [&str; 3] = ["TeamN", "TeamA", "TeamB"];
/// Template, its kind (`KINDOF_INFANTRY`, `KINDOF_VEHICLE`) and build cost.
const TEMPLATES: [(&str, Int, Int); 4] = [
    ("SaUnit", 8, 200),
    ("SaCar", 9, 700),
    ("SaRock", -1, 5),
    ("SaBox", -1, 9),
];

struct Obj {
    team: usize,
    template: String,
    state: TriggerState,
    pos: Coord3D,
    dead: bool,
    unmanned: bool,
}

#[derive(Default)]
struct Scene {
    triggers: Vec<PolygonTrigger>,
    objects: Vec<Obj>,
    /// `Team::m_enteredOrExited`.
    crossed: [bool; 3],
    frame: UnsignedInt,
}

impl Scene {
    fn area(&self, name: &str) -> Option<usize> {
        self.triggers.iter().position(|t| t.trigger_name == name)
    }

    fn unit(&self, index: usize, name: &str) -> AreaUnit {
        let o = &self.objects[index];
        let area = self.area(name);
        AreaUnit {
            id: ObjectId(index as Int + 1),
            template_name: o.template.clone(),
            surfaces: None,
            effectively_dead: o.dead,
            inert: o.template == "SaRock",
            projectile: false,
            is_crate: o.template == "SaBox",
            build_cost: TEMPLATES.iter().find(|k| k.0 == o.template).unwrap().2,
            unmanned: o.unmanned,
            entered: area.is_some_and(|a| o.state.did_enter(a, self.frame)),
            exited: area.is_some_and(|a| o.state.did_exit(a, self.frame)),
            inside: area.is_some_and(|a| o.state.is_inside(a)),
        }
    }
}

impl ScriptWorld for Scene {
    // The three methods with no default (the 2026-12-06 review, finding 12): this test
    // world has no special powers, shroud or range search.
    fn fire_special_power_at_most_cost(&mut self, _: ScriptPlayer, _: &str, _: ScriptPlayer) {
        unimplemented!("no special powers in this world")
    }
    fn object_is_discovered(&self, _: ObjectId, _: ScriptPlayer) -> bool {
        unimplemented!("no shroud in this world")
    }
    fn object_sights(
        &self,
        _: ObjectId,
        _: ScriptPlayer,
        _: &zh_logic::scripts::script_condition_state::Sighting<'_>,
    ) -> bool {
        unimplemented!("no range search in this world")
    }
    fn frame(&self) -> UnsignedInt {
        self.frame
    }
    fn player_count(&self) -> Int {
        3
    }
    fn find_player(&self, name: &str) -> Option<ScriptPlayer> {
        PLAYERS.iter().position(|p| *p == name).map(|i| i as Int)
    }
    fn local_player(&self) -> ScriptPlayer {
        1
    }
    fn is_challenge_campaign(&self) -> bool {
        false
    }
    fn player_is_human(&self, player: ScriptPlayer) -> bool {
        player == 1
    }
    fn player_current_enemy(&self, _: ScriptPlayer) -> Option<ScriptPlayer> {
        None
    }
    fn player_start_index(&self, player: ScriptPlayer) -> Int {
        player
    }
    fn team_prototype(&self, name: &str) -> Option<TeamPrototypeInfo> {
        TEAMS
            .iter()
            .position(|t| *t == name)
            .map(|i| TeamPrototypeInfo {
                singleton: true,
                max_instances: 1,
                instances: vec![i as ScriptTeamId + 1],
            })
    }
    fn team_name(&self, team: ScriptTeamId) -> String {
        TEAMS[team as usize - 1].to_owned()
    }
    fn team_is_active(&self, _: ScriptTeamId) -> bool {
        true
    }
    fn team_has_any_objects(&self, team: ScriptTeamId) -> bool {
        self.objects
            .iter()
            .any(|o| o.team + 1 == team as usize && !o.dead && o.template != "SaRock")
    }
    fn object_exists(&self, id: ObjectId) -> bool {
        (id.0 as usize) <= self.objects.len()
    }

    fn trigger_area_exists(&self, name: &str) -> bool {
        self.area(name).is_some()
    }
    fn player_teams_in_order(&self, player: ScriptPlayer) -> Vec<ScriptTeamId> {
        vec![player as ScriptTeamId + 1]
    }
    fn team_entered_or_exited(&self, team: ScriptTeamId) -> bool {
        self.crossed[team as usize - 1]
    }
    fn area_units(&self, team: ScriptTeamId, area: &str) -> Vec<AreaUnit> {
        (0..self.objects.len())
            .filter(|&i| self.objects[i].team + 1 == team as usize)
            .map(|i| self.unit(i, area))
            .collect()
    }
    fn unit_area(&self, id: ObjectId, area: &str) -> UnitArea {
        let index = id.0 as usize - 1;
        let unit = self.unit(index, area);
        let p = self.objects[index].pos;
        let at = ICoord3D {
            x: p.x as Int,
            y: p.y as Int,
            z: 0,
        };
        UnitArea {
            position_inside: self
                .area(area)
                .is_some_and(|a| self.triggers[a].contains_point(at) != 0),
            entered: unit.entered,
            exited: unit.exited,
        }
    }
    fn object_is_kind(&self, id: ObjectId, kind: Int) -> bool {
        let template = &self.objects[id.0 as usize - 1].template;
        TEMPLATES.iter().any(|k| k.0 == template && k.1 == kind)
    }
    fn neutral_player(&self) -> Option<ScriptPlayer> {
        Some(0)
    }

    // Nothing below is asked for by the conditions under test.
    fn logic_random(&mut self, _: Int, _: Int) -> Int {
        unimplemented!()
    }
    fn player_default_team(&self, _: ScriptPlayer) -> Option<ScriptTeamId> {
        unimplemented!()
    }
    fn player_name(&self, _: ScriptPlayer) -> String {
        unimplemented!()
    }
    fn player_is_skirmish_ai(&self, _: ScriptPlayer) -> bool {
        unimplemented!()
    }
    fn player_is_active(&self, _: ScriptPlayer) -> bool {
        unimplemented!()
    }
    fn player_difficulty(&self, _: ScriptPlayer) -> Option<GameDifficulty> {
        unimplemented!()
    }
    fn player_side(&self, _: ScriptPlayer) -> String {
        unimplemented!()
    }
    fn player_money(&self, _: ScriptPlayer) -> UnsignedInt {
        unimplemented!()
    }
    fn player_power(&self, _: ScriptPlayer) -> PowerReading {
        unimplemented!()
    }
    fn player_has_any_objects(&self, _: ScriptPlayer) -> bool {
        unimplemented!()
    }
    fn player_has_any_build_facility(&self, _: ScriptPlayer) -> bool {
        unimplemented!()
    }
    fn player_count_buildings(&self, _: ScriptPlayer) -> Int {
        unimplemented!()
    }
    fn player_count_faction_buildings(&self, _: ScriptPlayer) -> Int {
        unimplemented!()
    }
    fn player_count_objects_by_template(&self, _: ScriptPlayer, _: &[String], _: bool) -> Vec<Int> {
        unimplemented!()
    }
    fn player_attacked_by(&self, _: ScriptPlayer, _: ScriptPlayer) -> bool {
        unimplemented!()
    }
    fn money_withdraw(&mut self, _: ScriptPlayer, _: UnsignedInt) {
        unimplemented!()
    }
    fn money_deposit(&mut self, _: ScriptPlayer, _: UnsignedInt, _: bool, _: bool) {
        unimplemented!()
    }
    fn set_can_build_units(&mut self, _: ScriptPlayer, _: bool) {
        unimplemented!()
    }
    fn set_can_build_base(&mut self, _: ScriptPlayer, _: bool) {
        unimplemented!()
    }
    fn set_player_relationship(&mut self, _: ScriptPlayer, _: ScriptPlayer, _: Int) {
        unimplemented!()
    }
    fn grant_science(&mut self, _: ScriptPlayer, _: ScienceType) -> bool {
        unimplemented!()
    }
    fn kill_player(&mut self, _: ScriptPlayer) {
        unimplemented!()
    }
    fn ai_build_building(&mut self, _: ScriptPlayer, _: &str) {
        unimplemented!()
    }
    fn ai_build_by_supplies(&mut self, _: ScriptPlayer, _: Option<ScriptPlayer>, _: Int, _: &str) {
        unimplemented!()
    }
    fn ai_build_building_nearest_team(&mut self, _: ScriptPlayer, _: &str, _: ScriptTeamId) {
        unimplemented!()
    }
    fn ai_build_upgrade(&mut self, _: ScriptPlayer, _: &str) {
        unimplemented!()
    }
    fn ai_repair_structure(&mut self, _: ScriptPlayer, _: ObjectId) {
        unimplemented!()
    }
    fn ai_select_skillset(&mut self, _: ScriptPlayer, _: Int) {
        unimplemented!()
    }
    fn ai_set_team_delay_seconds(&mut self, _: ScriptPlayer, _: Int) {
        unimplemented!()
    }
    fn ai_guard_supply_center(&mut self, _: ScriptPlayer, _: Option<ScriptPlayer>, _: ScriptTeamId, _: Int) {
        unimplemented!()
    }
    fn ai_build_base_defense(&mut self, _: ScriptPlayer, _: bool) {
        unimplemented!()
    }
    fn ai_build_base_defense_structure(&mut self, _: ScriptPlayer, _: &str, _: bool) {
        unimplemented!()
    }
    fn ai_is_supply_source_safe(&self, _: ScriptPlayer, _: Int) -> bool {
        unimplemented!()
    }
    fn ai_is_supply_source_attacked(&self, _: ScriptPlayer) -> bool {
        unimplemented!()
    }
    fn ai_build_team(&mut self, _: &str) {
        unimplemented!()
    }
    fn ai_recruit_team(&mut self, _: &str, _: Real) {
        unimplemented!()
    }
    fn team_exists(&self, _: ScriptTeamId) -> bool {
        unimplemented!()
    }
    fn team_is_created(&self, _: ScriptTeamId) -> bool {
        unimplemented!()
    }
    fn team_state(&self, _: ScriptTeamId) -> String {
        unimplemented!()
    }
    fn team_controlling_player(&self, _: ScriptTeamId) -> Option<ScriptPlayer> {
        unimplemented!()
    }
    fn team_has_any_units(&self, _: ScriptTeamId) -> bool {
        unimplemented!()
    }
    fn team_members(&self, _: ScriptTeamId) -> Vec<ObjectId> {
        unimplemented!()
    }
    fn update_team_states(&mut self, _: &mut dyn FnMut(&mut dyn ScriptWorld, &str, ScriptTeamId)) {
        unimplemented!()
    }
    fn team_group_is_idle(&mut self, _: ScriptTeamId) -> bool {
        unimplemented!()
    }
    fn team_group_is_ai_dead(&mut self, _: ScriptTeamId) -> bool {
        unimplemented!()
    }
    fn team_group_idle(&mut self, _: ScriptTeamId) {
        unimplemented!()
    }
    fn disband_team(&mut self, _: ScriptTeamId) {
        unimplemented!()
    }
    fn set_team_state(&mut self, _: ScriptTeamId, _: &str) {
        unimplemented!()
    }
    fn delete_team(&mut self, _: ScriptTeamId, _: bool) {
        unimplemented!()
    }
    fn kill_team(&mut self, _: ScriptTeamId) {
        unimplemented!()
    }
    fn named_objects(&self) -> Vec<(String, ObjectId)> {
        unimplemented!()
    }
    fn object_name(&self, _: ObjectId) -> String {
        unimplemented!()
    }
    fn object_is_effectively_dead(&self, _: ObjectId) -> bool {
        unimplemented!()
    }
    fn object_controlling_player(&self, _: ObjectId) -> Option<ScriptPlayer> {
        unimplemented!()
    }
    fn object_health(&self, _: ObjectId) -> Option<(Real, Real)> {
        unimplemented!()
    }
    fn object_ai_is_idle(&self, _: ObjectId) -> Option<bool> {
        unimplemented!()
    }
    fn object_ai_idle(&mut self, _: ObjectId) {
        unimplemented!()
    }
    fn object_ai_guard_here(&mut self, _: ObjectId, _: bool) {
        unimplemented!()
    }
    fn set_object_name(&mut self, _: ObjectId, _: &str) {
        unimplemented!()
    }
    fn copy_indicator_color(&mut self, _: ObjectId, _: ObjectId) {
        unimplemented!()
    }
    fn destroy_object(&mut self, _: ObjectId) {
        unimplemented!()
    }
    fn kill_object(&mut self, _: ObjectId) {
        unimplemented!()
    }
    fn set_all_difficulty_bonuses(&mut self, _: bool) {
        unimplemented!()
    }
    fn has_thing_template(&self, _: &str) -> bool {
        unimplemented!()
    }
    fn thing_template_index(&self, _: &str) -> Option<u32> {
        unimplemented!()
    }
    fn thing_template_name(&self, _: u32) -> String {
        unimplemented!()
    }
    fn thing_templates_of_kind(&self, _: Int) -> Vec<u32> {
        unimplemented!()
    }
    fn science_from_name(&self, _: &str) -> Option<ScienceType> {
        unimplemented!()
    }
    fn science_name(&self, _: ScienceType) -> String {
        unimplemented!()
    }
    fn waypoint_location(&self, _: &str) -> Option<Coord3D> {
        unimplemented!()
    }
    fn do_shroud_reveal(&mut self, _: Coord3D, _: Real, _: ScriptPlayer) {
        unimplemented!()
    }
    fn undo_shroud_reveal(&mut self, _: Coord3D, _: Real, _: ScriptPlayer) {
        unimplemented!()
    }
    fn audio_length_ms(&self, _: &str) -> Real {
        unimplemented!()
    }
    fn music_track_completed(&self, _: &str, _: Int) -> bool {
        unimplemented!()
    }
    fn set_team_attack_priority(&mut self, _: ScriptTeamId, _: Option<&str>, _: &str) {
        unimplemented!()
    }
    fn set_warehouse_cash(&mut self, _: ObjectId, _: Int) {
        unimplemented!()
    }
    fn ui(&mut self, _: ScriptUiCommand) {
        unimplemented!()
    }
    fn exit_game(&mut self) {
        unimplemented!()
    }
    fn command_button_ready(
        &mut self,
        _: &Parameter,
        _: Option<ScriptTeamId>,
        _: &Parameter,
        _: bool,
    ) -> bool {
        unimplemented!()
    }
    fn team_is_contained(&mut self, _: Option<ScriptTeamId>, _: &Parameter, _: bool) -> bool {
        unimplemented!()
    }
    fn unported_condition(&mut self, _: &Condition) -> bool {
        panic!("a condition went to the host as unported")
    }
    fn unported_action(&mut self, _: &ScriptAction) {
        unimplemented!()
    }
}

/// `cond <type> <parameters>`: `i<int>` or `s<string>`.
fn condition(words: &[&str]) -> Condition {
    let parms = words[2..]
        .iter()
        .map(|w| {
            let mut p = Parameter::new(ParameterType::Int, 0);
            if let Some(n) = w.strip_prefix('i') {
                p.int_val = n.parse().unwrap();
            } else {
                p.string_val = w[1..].to_string();
            }
            p
        })
        .collect();
    Condition {
        condition_type: words[1].parse().unwrap(),
        parms,
        has_warnings: 0,
        custom_data: 0,
        custom_frame: 0,
    }
}

#[test]
fn area_conditions_match_the_reference() {
    let mut scene = Scene::default();
    let mut engine = ScriptEngine::new();
    let mut conditions: Vec<Condition> = Vec::new();
    let mut changed = false;
    let (mut evaluations, mut ended) = (0usize, false);
    for line in GOLDEN.lines() {
        let Some(line) = line.strip_prefix('"') else {
            continue;
        };
        let line = line.trim_end_matches([',', '"']);
        let words: Vec<&str> = line.split(' ').collect();
        let index = || words[1].parse::<usize>().unwrap();
        match words[0] {
            "area" => {
                let mut t = PolygonTrigger::new(scene.triggers.len() as Int + 1);
                t.trigger_name = words[1].to_string();
                for pair in words[2..].chunks(2) {
                    t.add_point(ICoord3D {
                        x: pair[0].parse().unwrap(),
                        y: pair[1].parse().unwrap(),
                        z: 0,
                    });
                }
                t.update_bounds();
                // `addPolygonTrigger` puts it at the head of the list.
                scene.triggers.insert(0, t);
            }
            "scene" => {
                scene.objects.clear();
                scene.crossed = [false; 3];
                engine = ScriptEngine::new();
                conditions.clear();
            }
            "obj" => {
                scene.objects.push(Obj {
                    team: index(),
                    template: words[2].to_string(),
                    state: TriggerState::default(),
                    pos: Coord3D::default(),
                    dead: false,
                    unmanned: false,
                });
                if scene.objects.len() == 1 {
                    engine
                        .named_objects
                        .push(("U1".to_string(), Some(ObjectId(1))));
                }
            }
            "cond" => conditions.push(condition(&words)),
            "changed" => changed = true,
            "dead" => scene.objects[index()].dead = true,
            "unmanned" => scene.objects[index()].unmanned = true,
            // Moves belong to the logic frame of the evaluation before them.
            "move" => {
                let at = |w: &str| Real::from_bits(w.parse().unwrap());
                let pos = Coord3D {
                    x: at(words[2]),
                    y: at(words[3]),
                    z: 0.0,
                };
                let o = &mut scene.objects[index()];
                o.pos = pos;
                if o.template != "SaRock" && o.state.move_to(&pos, &scene.triggers, scene.frame) {
                    scene.crossed[o.team] = true;
                }
            }
            "eval" => {
                scene.frame = words[1].parse().unwrap();
                if std::mem::take(&mut changed) {
                    engine.notify_of_object_creation_or_destruction(scene.frame);
                }
                for (at, (c, want)) in conditions.iter_mut().zip(words[2].chars()).enumerate() {
                    let ours = engine.evaluate_condition(&mut scene, c);
                    assert_eq!(
                        ours,
                        want == '1',
                        "evaluation {evaluations}, condition {at}: {c:?}"
                    );
                }
                assert_eq!(conditions.len(), words[2].len());
                evaluations += 1;
                scene.crossed = [false; 3];
            }
            "end" => ended = true,
            other => panic!("unknown line {other}"),
        }
    }
    assert!(ended, "vector file cut short");
    assert!(evaluations > 600, "only {evaluations} evaluations");
}

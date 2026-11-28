//! The player host the script action tests share: only what making players and
//! teams needs.

use zh_common::math::Coord3D;
use zh_common::types::{Int, ObjectId, TeamId};
use zh_logic::economy::score_keeper::ScoreTemplateDesc;
use zh_logic::player::player_list::PlayerList;
use zh_logic::player::seams::{AiKind, PlayerIndex, PlayerPart, PlayerWorld, SkirmishScripts};
use zh_logic::player::team::TeamFactory;
use zh_logic::rules::science::ScienceType;
use zh_logic::rules::upgrade::UpgradeMaskType;
use zh_logic::sim::SimContext;
use zh_logic::spatial::sides_list::SidesList;

/// What making the players needs from the engine.
pub struct Making<'a>(pub &'a mut SimContext);

impl PlayerWorld for Making<'_> {
    fn frame(&self) -> u32 {
        0
    }
    fn starting_cash(&self) -> u32 {
        0
    }
    fn is_network(&self) -> bool {
        false
    }
    fn game_slot_occupied(&self, _: usize) -> bool {
        false
    }
    fn global_difficulty(&self) -> Int {
        1
    }
    fn force_skirmish_ai(&self) -> bool {
        false
    }
    fn general_name(&self) -> Vec<u16> {
        Vec::new()
    }
    fn waypoint_location(&self, _: &str) -> Option<Coord3D> {
        None
    }
    fn waypoint_exists(&self, _: u32) -> bool {
        false
    }
    fn score_template(&self, _: &str) -> Option<ScoreTemplateDesc> {
        None
    }
    fn upgrade_masks(&self) -> Vec<(String, UpgradeMaskType)> {
        Vec::new()
    }
    fn power_brownout_changed(&mut self, _: PlayerIndex, _: bool) {}
    fn science_added(&mut self, _: PlayerIndex, _: ScienceType) {}
    fn becoming_local_player(&mut self, _: PlayerIndex, _: bool) {}
    fn local_player_update(&mut self, _: PlayerIndex) {}
    fn create_ai(&mut self, _: PlayerIndex, _: AiKind) {}
    fn delete_ai(&mut self, _: PlayerIndex) {}
    fn set_ai_difficulty(&mut self, _: PlayerIndex, _: Int) {}
    fn ai_update(&mut self, _: PlayerIndex) {}
    fn ai_new_map(&mut self, _: PlayerIndex) {}
    fn ai_pre_team_destroy(&mut self, _: PlayerIndex, _: TeamId) {}
    fn qualify_skirmish_scripts(&mut self, _: &mut SidesList, _: &SkirmishScripts<'_>) {}
    fn create_economy_trackers(&mut self, _: PlayerIndex) {}
    fn delete_economy_trackers(&mut self, _: PlayerIndex) {}
    fn academy_init(&mut self, _: PlayerIndex) {}
    fn academy_update(&mut self, _: PlayerIndex) {}
    fn academy_record_income(&mut self, _: PlayerIndex) {}
    fn notify_team_created(&mut self, players: &PlayerList, teams: &TeamFactory, team: TeamId) {
        let Some(owner) = teams.controlling_player(team) else {
            return;
        };
        if players.player(owner).is_some() {
            self.0.world.team_players.insert(team, owner);
        }
    }
    fn notify_team_destroyed(&mut self, _: TeamId) {}
    fn detach_member(&mut self, _: ObjectId) {}
    fn member_changed_player(&mut self, _: ObjectId, _: PlayerIndex, _: PlayerIndex) {}
    fn execute_team_create_actions(&mut self, _: &mut PlayerList, _: &mut TeamFactory, _: &str) {}
    fn duplicate_script(&mut self, _: &str) -> Option<u32> {
        None
    }
    fn evaluate_script(
        &mut self,
        _: &mut PlayerList,
        _: &mut TeamFactory,
        _: u32,
        _: TeamId,
    ) -> bool {
        false
    }
    fn script_is_one_shot(&self, _: u32) -> bool {
        false
    }
    fn execute_script_action(
        &mut self,
        _: &mut PlayerList,
        _: &mut TeamFactory,
        _: u32,
        _: TeamId,
    ) {
    }
    fn run_script(&mut self, _: &mut PlayerList, _: &mut TeamFactory, _: &str, _: TeamId) {}
    fn member_is_effectively_dead(&self, _: ObjectId) -> bool {
        false
    }
    fn member_ai_idle(&self, _: ObjectId) -> Option<bool> {
        None
    }
    fn member_sees_enemy(&mut self, _: ObjectId) -> bool {
        false
    }
    fn xfer_player_part(
        &mut self,
        _: PlayerIndex,
        _: PlayerPart,
        _: &mut dyn zh_common::xfer::Xfer,
    ) -> Result<(), zh_common::xfer::XferError> {
        Ok(())
    }
}

//! `Player::update` after the computer player, the teams' generic scripts and the
//! end of a power sabotage (`player_sim.rs`): the academy statistics poll and the
//! local player's retaliation mode message. The income bucket is
//! `update_player_money`.
//!
//! Golden vectors: `docs/golden_vectors/PlayerUpdate.json`
//! (`tests/cpp_harness/gen_player_update.cpp`,
//! `crates/zh_logic/tests/world/golden_player_update.rs`).

use zh_common::types::{Bool, Int, UnsignedInt, FALSE};

use super::SimContext;
use crate::economy::academy_stats::AcademyPlayerContext;
use crate::economy::money::LOGICFRAMES_PER_SECOND;

impl SimContext {
    /// `getAcademyStats()->update()`. The statistics are neither saved nor in a
    /// CRC; the reference reads them for the advice after a game.
    pub fn update_player_academy(&mut self, player: Int) {
        let frame: UnsignedInt = self.world.frame;
        let Some(first) = self
            .world
            .players
            .player(player)
            .map(|p| p.academy.is_first_update())
        else {
            return;
        };
        // `iterateObjects(updateAcademyStats)` records only at the first poll.
        let objects = if first != FALSE {
            self.player_object_slots(player)
                .into_iter()
                .map(|slot| self.academy_object_info(slot))
                .collect()
        } else {
            Vec::new()
        };
        let Some(p) = self.world.players.player_mut(player) else {
            return;
        };
        let current_money = p.money.count_money();
        let has_sufficient_power: Bool = p.energy.has_sufficient_power(frame);
        // The members `update` does not read are left empty.
        p.academy.update(&AcademyPlayerContext {
            base_side: None,
            current_frame: frame,
            current_money,
            has_sufficient_power,
            objects: &objects,
            dozer_supply_center_cost: None,
            use_alternate_mouse: FALSE,
            local_player_mines: 0,
            neutral_player_vehicles_sniped: 0,
        });
    }

    /// Once a second the local player posts `MSG_ENABLE_RETALIATION_MODE` when
    /// the option differs from the mode the logic has. The message takes effect
    /// with the commands of a later frame (`deliver_local_messages`).
    pub fn post_retaliation_mode(&mut self, player: Int) {
        if self.world.local_player_index != player
            || self.world.frame % LOGICFRAMES_PER_SECOND != 0
        {
            return;
        }
        // `m_clientRetaliationModeEnabled != isLogicalRetaliationModeEnabled()` compares
        // the two bytes.
        let enabled = self.rules.global_data.client_retaliation_mode_enabled;
        let Some(p) = self.world.players.player(player) else {
            return;
        };
        if p.logical_retaliation_mode != enabled {
            self.world.pending_retaliation_mode = Some((player, enabled));
        }
    }

    /// The local player's own messages, with the commands of a frame.
    pub fn deliver_local_messages(&mut self) {
        if let Some((player, on)) = self.world.pending_retaliation_mode.take() {
            self.set_retaliation_mode(player, on);
        }
    }
}

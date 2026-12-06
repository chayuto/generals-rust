//! The client-facing event logs of `SimWorld`, and their drain.
//!
//! Each log below is appended to by the logic and read by nothing in it: not by the CRC, not by a
//! save, not by any later frame. They are the logic's `ClientSink`-style outputs and test taps.
//! The client reads `triggered_fx_lists`, `triggered_damage_fx` and `floating_money_texts` with a
//! cursor; the rest are read only by tests. Left alone they grow for as long as a game runs, so
//! the client calls [`SimWorld::drain_client_events`] once it has read a logic frame
//! (`Logic::drain_client_events` in `zh_app`), and then resets its cursors.
//!
//! The logic's own step never calls this: the golden suites read these logs after many frames.
//! The headless drivers, which read none of them, drain them after every frame: `zh-sim`
//! and the whole-game tests (`golden_game_crc_long.rs`).
//! A log that feeds the CRC, the save or another frame (`sell_list`, `attack_priorities`,
//! `completed_upgrades`, `pending_*`, `teams_entered_exited`, `objects_to_destroy`, ...) is not
//! listed here and must never be added. `tests/client_events_drain.rs` holds that line.

use super::SimWorld;

impl SimWorld {
    /// Empties every client-facing event log. Call it only where the client has read this frame.
    pub fn drain_client_events(&mut self) {
        self.triggered_fx_lists.clear();
        self.triggered_damage_fx.clear();
        self.scorches.clear();
        self.floating_money_texts.clear();
        self.kills_scored.clear();
        self.upgrades_recorded.clear();
        self.delivered_payloads.clear();
        self.bone_fx_stops.clear();
        self.car_bombed_objects.clear();
        self.hijacked_objects.clear();
        self.dam_break_events.clear();
        self.rebuild_hole_events.clear();
        self.special_power_completed_events.clear();
        self.public_timer_events.clear();
        self.weapon_fires.clear();
        self.crate_spawns.clear();
        self.special_ability_events.clear();
        self.cleanup_area_events.clear();
        self.baikonur_launch_events.clear();
        self.demoralized_events.clear();
        self.supply_dropzone_resets.clear();
        self.mine_detonations.clear();
        self.projectile_launches.clear();
        self.countermeasure_reports.clear();
        self.passenger_orders.clear();
        self.deselected_objects.clear();
        self.stealth_detected_events.clear();
        self.projectile_detonations.clear();
        self.slaved_die_notifications.clear();
        self.ai_exit_orders.clear();
        self.ai_commands.clear();
        self.selected_objects.clear();
        self.exit_path_orders.clear();
        self.units_produced.clear();
        self.radar_feedback.clear();
    }

    /// The number of entries in the client-facing event logs, for a bound check.
    pub fn client_event_count(&self) -> usize {
        0 + self.triggered_fx_lists.len()
            + self.triggered_damage_fx.len()
            + self.scorches.len()
            + self.floating_money_texts.len()
            + self.kills_scored.len()
            + self.upgrades_recorded.len()
            + self.delivered_payloads.len()
            + self.bone_fx_stops.len()
            + self.car_bombed_objects.len()
            + self.hijacked_objects.len()
            + self.dam_break_events.len()
            + self.rebuild_hole_events.len()
            + self.special_power_completed_events.len()
            + self.public_timer_events.len()
            + self.weapon_fires.len()
            + self.crate_spawns.len()
            + self.special_ability_events.len()
            + self.cleanup_area_events.len()
            + self.baikonur_launch_events.len()
            + self.demoralized_events.len()
            + self.supply_dropzone_resets.len()
            + self.mine_detonations.len()
            + self.projectile_launches.len()
            + self.countermeasure_reports.len()
            + self.passenger_orders.len()
            + self.deselected_objects.len()
            + self.stealth_detected_events.len()
            + self.projectile_detonations.len()
            + self.slaved_die_notifications.len()
            + self.ai_exit_orders.len()
            + self.ai_commands.len()
            + self.selected_objects.len()
            + self.exit_path_orders.len()
            + self.units_produced.len()
            + self.radar_feedback.len()
    }
}

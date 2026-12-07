//! The client-facing event logs of `SimWorld`, and their drain.
//!
//! Each log below is appended to by the logic and read by nothing in it: not by the CRC, not by a
//! save, not by any later frame. They are the logic's `ClientSink`-style outputs, and a client
//! crate reads each of them: `triggered_fx_lists`, `triggered_damage_fx` and
//! `floating_money_texts` with a cursor, `scorches` for the terrain decals and `radar_feedback`
//! for the radar's messages. Left alone they grow for as long as a game runs, so the client calls
//! [`SimWorld::drain_client_events`] once it has read a logic frame (`Logic::drain_client_events`
//! in `zh_app`), and then resets its cursors.
//!
//! The logic's own step never calls this: the golden suites read these logs after many frames.
//! The headless drivers, which read none of them, drain them after every frame: `zh-sim`
//! and the whole-game tests (`golden_game_crc_long.rs`).
//!
//! What only tests read (weapon fires, AI orders, created OCLs, kills, ...) is not kept in
//! `SimWorld` at all: the logic reports it to the observation sink of `SimContext`, a no-op in
//! every game and an `ObservationLog` in a test (`sim/observations.rs`). A log that a client
//! crate starts to read moves back here; one that only tests read goes there.
//!
//! A log that feeds the CRC, the save or another frame (`sell_list`, `attack_priorities`,
//! `completed_upgrades`, `pending_*`, `teams_entered_exited`, `objects_to_destroy`, ...) is
//! neither listed here nor reported as an observation, and must never be.
//! `tests/client_events_drain.rs` holds that line.

use super::SimWorld;

impl SimWorld {
    /// Empties every client-facing event log. Call it only where the client has read this frame.
    pub fn drain_client_events(&mut self) {
        self.triggered_fx_lists.clear();
        self.triggered_damage_fx.clear();
        self.scorches.clear();
        self.floating_money_texts.clear();
        self.radar_feedback.clear();
    }

    /// The number of entries in the client-facing event logs, for a bound check.
    pub fn client_event_count(&self) -> usize {
        self.triggered_fx_lists.len()
            + self.triggered_damage_fx.len()
            + self.scorches.len()
            + self.floating_money_texts.len()
            + self.radar_feedback.len()
    }
}

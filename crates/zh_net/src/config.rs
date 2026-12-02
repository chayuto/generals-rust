//! The network tunables the reference keeps in globals: `NetworkUtil.cpp`
//! (`MAX_FRAMES_AHEAD`, `MIN_RUNAHEAD`, `FRAME_DATA_LENGTH`, `FRAMES_TO_KEEP`, `MIN_LOGIC_FRAMES`)
//! and `GlobalData.cpp` (`m_network*`, `m_framesPerSecondLimit`).

/// One peer's settings. [`NetConfig::default`] is what the reference starts with.
#[derive(Debug, Clone, PartialEq)]
pub struct NetConfig {
    /// `MAX_FRAMES_AHEAD`.
    pub max_frames_ahead: i32,
    /// `MIN_RUNAHEAD`.
    pub min_runahead: i32,
    /// `MIN_LOGIC_FRAMES`.
    pub min_logic_frames: i32,
    /// `m_networkFPSHistoryLength`.
    pub fps_history_length: u32,
    /// `m_networkLatencyHistoryLength`.
    pub latency_history_length: u32,
    /// `m_networkCushionHistoryLength`.
    pub cushion_history_length: u32,
    /// `m_networkRunAheadMetricsTime`, milliseconds.
    pub run_ahead_metrics_time: i64,
    /// `m_networkRunAheadSlack`, percent.
    pub run_ahead_slack: i32,
    /// `m_framesPerSecondLimit`.
    pub frames_per_second_limit: i32,
    /// `m_networkDisconnectTime`: how long the game may be stuck on a frame before the
    /// disconnect screen comes up, milliseconds.
    pub disconnect_time_ms: i64,
    /// `m_networkPlayerTimeoutTime`: how long after a player's last sign of life it counts as
    /// disconnected, milliseconds.
    pub player_timeout_ms: i64,
    /// `m_networkDisconnectScreenNotifyTime`: how long the screen is up before the other
    /// players are told which frame this one is stuck on, milliseconds.
    pub disconnect_screen_notify_ms: i64,
}

impl Default for NetConfig {
    fn default() -> NetConfig {
        NetConfig {
            max_frames_ahead: 128,
            min_runahead: 4,
            min_logic_frames: 5,
            fps_history_length: 30,
            latency_history_length: 200,
            cushion_history_length: 10,
            run_ahead_metrics_time: 500,
            run_ahead_slack: 10,
            frames_per_second_limit: 60,
            disconnect_time_ms: 5000,
            player_timeout_ms: 60000,
            disconnect_screen_notify_ms: 15000,
        }
    }
}

impl NetConfig {
    /// `FRAME_DATA_LENGTH`: `MAX_FRAMES_AHEAD + 1` is the least that works, because a player on a
    /// different frame may send a frame's commands early; the reference doubles it.
    pub fn frame_data_length(&self) -> i32 {
        (self.max_frames_ahead + 1) * 2
    }

    /// `FRAMES_TO_KEEP`.
    pub fn frames_to_keep(&self) -> u32 {
        (self.max_frames_ahead / 2 + 1) as u32
    }
}

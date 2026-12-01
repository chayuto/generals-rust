//! `FrameMetrics.cpp`: the latency, frame-rate and packet cushion averages that the run-ahead
//! equation reads.
//!
//! The reference reads `timeGetTime()` and `TheDisplay->getAverageFPS()`; here the caller passes
//! both, so the averages are a function of the calls and nothing else.

use crate::config::NetConfig;

/// `FrameMetrics`. The arithmetic is `Real` (`f32`) throughout, in the reference's order.
#[derive(Debug, Clone)]
pub struct FrameMetrics {
    fps_history: u32,
    latency_history: u32,
    cushion_history: u32,
    max_frames_ahead: u32,
    fps_list: Vec<f32>,
    last_fps_time_thing: i64,
    fps_list_index: u32,
    average_fps: f32,
    latency_list: Vec<f32>,
    pending_latencies: Vec<i64>,
    average_latency: f32,
    cushion_index: u32,
    minimum_cushion: i32,
}

impl FrameMetrics {
    pub fn new(cfg: &NetConfig) -> FrameMetrics {
        FrameMetrics {
            fps_history: cfg.fps_history_length,
            latency_history: cfg.latency_history_length,
            cushion_history: cfg.cushion_history_length,
            max_frames_ahead: cfg.max_frames_ahead as u32,
            fps_list: vec![0.0; cfg.fps_history_length as usize],
            last_fps_time_thing: 0,
            fps_list_index: 0,
            average_fps: 0.0,
            latency_list: vec![0.0; cfg.latency_history_length as usize],
            pending_latencies: vec![0; cfg.max_frames_ahead as usize],
            average_latency: 0.0,
            cushion_index: 0,
            minimum_cushion: 0,
        }
    }

    /// `init`: 30 frames per second and 0.2 seconds of latency until measured otherwise.
    pub fn init(&mut self) {
        self.average_fps = 30.0;
        self.average_latency = 0.2;
        self.minimum_cushion = -1;
        for v in self.fps_list.iter_mut() {
            *v = 30.0;
        }
        self.fps_list_index = 0;
        for v in self.latency_list.iter_mut() {
            *v = 0.2;
        }
        self.cushion_index = 0;
    }

    pub fn reset(&mut self) {
        self.init();
    }

    /// `doPerFrameMetrics`: once a second takes the display's frame rate into the average, and
    /// stamps the time frame `frame`'s information goes out.
    pub fn do_per_frame_metrics(&mut self, frame: u32, now_ms: i64, display_fps: f32) {
        if now_ms - self.last_fps_time_thing >= 1000 {
            let len = self.fps_history as f32;
            let i = self.fps_list_index as usize;
            self.average_fps -= self.fps_list[i] / len;
            self.fps_list[i] = display_fps;
            self.average_fps += self.fps_list[i] / len;
            self.fps_list_index += 1;
            self.fps_list_index %= self.fps_history;
            self.last_fps_time_thing = now_ms;
        }
        let idx = (frame % self.max_frames_ahead) as usize;
        self.pending_latencies[idx] = now_ms;
    }

    /// `processLatencyResponse`: frame `frame`'s information was acknowledged; the round trip
    /// replaces the oldest entry of the latency history.
    pub fn process_latency_response(&mut self, frame: u32, now_ms: i64) {
        let pending = (frame % self.max_frames_ahead) as usize;
        let time_diff = now_ms - self.pending_latencies[pending];
        let li = (frame % self.latency_history) as usize;
        self.latency_list[li] = time_diff as f32 / 1000.0f32;
        let mut sum = 0.0f32;
        for v in &self.latency_list {
            sum += *v;
        }
        self.average_latency = sum / self.latency_history as f32;
    }

    /// `addCushion`: the history is a window of `cushion_history` calls; the minimum restarts at
    /// each window.
    pub fn add_cushion(&mut self, cushion: i32) {
        self.cushion_index += 1;
        self.cushion_index %= self.cushion_history;
        if self.cushion_index == 0 {
            self.minimum_cushion = -1;
        }
        if cushion < self.minimum_cushion || self.minimum_cushion == -1 {
            self.minimum_cushion = cushion;
        }
    }

    /// Sets the two averages as a session that already has history would hold them; the
    /// oracle for the run-ahead arithmetic does the same to the reference's members.
    pub fn set_averages(&mut self, fps: f32, latency: f32) {
        self.average_fps = fps;
        self.average_latency = latency;
    }

    pub fn average_fps(&self) -> i32 {
        self.average_fps as i32
    }

    pub fn average_latency(&self) -> f32 {
        self.average_latency
    }

    pub fn minimum_cushion(&self) -> i32 {
        self.minimum_cushion
    }
}

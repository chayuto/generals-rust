//! The movie player the game drives: the reference's `VideoStream` over a decoded `.bik`.
//!
//! The player owns a clock in seconds. [`MoviePlayer::advance`] moves it by a frame time (or
//! [`MoviePlayer::set_clock`] slaves it to the audio output) and decodes every frame up to the
//! clock; only the newest is converted to RGBA. The PCM of the audio track comes out of
//! [`MoviePlayer::take_audio`] in step with the frames decoded.

use crate::audio::AudioDecoder;
use crate::container::BinkFile;
use crate::tables::Tables;
use crate::video::VideoDecoder;
use std::path::Path;
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlayState {
    Stopped,
    Playing,
    Paused,
    /// Every frame has been shown.
    Finished,
}

pub struct MoviePlayer {
    file: BinkFile,
    video: VideoDecoder,
    audio: Option<AudioDecoder>,
    state: PlayState,
    clock: f64,
    /// The next frame to decode.
    next: u32,
    /// The next frame whose sound is decoded: at or ahead of `next`, because the sound can be
    /// decoded early ([`MoviePlayer::prefetch_audio`]) while the picture stays on its clock.
    audio_next: u32,
    /// The frame in `rgba`, if any.
    shown: Option<u32>,
    rgba: Vec<u8>,
    pcm: Vec<i16>,
    /// Decoding errors met so far (a bad frame is skipped, the picture holds).
    pub errors: u32,
}

impl MoviePlayer {
    pub fn open(path: &Path, tables: Arc<Tables>) -> Result<MoviePlayer, String> {
        let file = BinkFile::open(path).map_err(|e| e.to_string())?;
        MoviePlayer::from_file(file, tables)
    }

    pub fn from_file(file: BinkFile, tables: Arc<Tables>) -> Result<MoviePlayer, String> {
        let video = VideoDecoder::new(
            tables,
            file.revision,
            file.width,
            file.height,
            file.video_flags,
        )
        .map_err(|e| e.to_string())?;
        let audio = match file.tracks.first() {
            Some(t) => AudioDecoder::new(t.sample_rate, t.flags).ok(),
            None => None,
        };
        Ok(MoviePlayer {
            file,
            video,
            audio,
            state: PlayState::Stopped,
            clock: 0.0,
            next: 0,
            audio_next: 0,
            shown: None,
            rgba: Vec::new(),
            pcm: Vec::new(),
            errors: 0,
        })
    }

    pub fn width(&self) -> u32 {
        self.file.width
    }
    pub fn height(&self) -> u32 {
        self.file.height
    }
    pub fn frame_count(&self) -> u32 {
        self.file.frame_count
    }
    pub fn fps(&self) -> f64 {
        self.file.fps()
    }
    pub fn duration(&self) -> f64 {
        self.file.duration_secs()
    }
    pub fn state(&self) -> PlayState {
        self.state
    }
    pub fn is_playing(&self) -> bool {
        self.state == PlayState::Playing
    }
    pub fn is_finished(&self) -> bool {
        self.state == PlayState::Finished
    }
    pub fn clock(&self) -> f64 {
        self.clock
    }
    /// The index of the frame in [`MoviePlayer::rgba`].
    pub fn shown_frame(&self) -> Option<u32> {
        self.shown
    }
    /// Sample rate and channel count of the PCM, when the movie has sound.
    pub fn audio_format(&self) -> Option<(u32, usize)> {
        self.audio.as_ref().map(|a| (a.sample_rate, a.channels))
    }

    pub fn play(&mut self) {
        if self.state == PlayState::Finished {
            self.rewind();
        }
        self.state = PlayState::Playing;
    }

    pub fn pause(&mut self) {
        if self.state == PlayState::Playing {
            self.state = PlayState::Paused;
        }
    }

    /// Back to the start, not playing.
    pub fn stop(&mut self) {
        self.rewind();
        self.state = PlayState::Stopped;
    }

    fn rewind(&mut self) {
        self.clock = 0.0;
        self.next = 0;
        self.audio_next = 0;
        self.shown = None;
        self.pcm.clear();
        self.video.reset();
        if let Some(a) = self.audio.as_mut() {
            a.reset();
        }
    }

    /// Decode frame `next`, with its sound. The picture is converted only when `show` is set.
    fn decode_next(&mut self, show: bool) {
        let i = self.next;
        self.next += 1;
        let parts = match self.file.frame(i) {
            Ok(p) => p,
            Err(_) => {
                self.errors += 1;
                self.audio_next = self.audio_next.max(i + 1);
                return;
            }
        };
        // The sound of this frame, unless it was decoded early.
        if i >= self.audio_next {
            self.audio_next = i + 1;
            if let (Some(a), Some(pkt)) = (self.audio.as_mut(), parts.audio.first()) {
                if a.decode_packet(pkt, &mut self.pcm).is_err() {
                    self.errors += 1;
                }
            }
        }
        match self.video.decode(parts.video) {
            Ok(()) => {
                if show {
                    self.video.rgba(&mut self.rgba);
                    self.shown = Some(i);
                }
            }
            Err(_) => self.errors += 1,
        }
    }

    /// Move the clock by `dt` seconds when playing and decode up to it. Returns true when the
    /// picture changed.
    pub fn advance(&mut self, dt: f64) -> bool {
        if self.state != PlayState::Playing {
            return false;
        }
        let t = self.clock + dt.max(0.0);
        self.set_clock(t)
    }

    /// Put the clock at `t` seconds (forward only while playing) and decode up to it.
    pub fn set_clock(&mut self, t: f64) -> bool {
        self.clock = t.max(self.clock);
        let target = ((self.clock * self.fps()).floor() as i64 + 1)
            .clamp(0, self.file.frame_count as i64) as u32;
        let mut changed = false;
        while self.next < target {
            let last = self.next + 1 == target;
            self.decode_next(last);
            changed |= last;
        }
        if self.next >= self.file.frame_count && self.clock >= self.duration() {
            self.state = PlayState::Finished;
        }
        changed
    }

    /// The RGBA picture of the newest frame shown (`width * height * 4` bytes), empty before
    /// the first frame.
    pub fn rgba(&self) -> &[u8] {
        &self.rgba
    }

    /// The picture at time `t`, seeking (from the last key frame) when `t` is behind the
    /// player. The sound is dropped while seeking.
    pub fn frame_at_time(&mut self, t: f64) -> &[u8] {
        let f =
            ((t.max(0.0) * self.fps()).floor() as u32).min(self.file.frame_count.saturating_sub(1));
        if self.shown.is_some_and(|s| s > f) || self.next > f + 1 {
            let key = self.file.key_at_or_before(f);
            self.video.reset();
            if let Some(a) = self.audio.as_mut() {
                a.reset();
            }
            self.next = key;
            self.audio_next = key;
        }
        while self.next <= f {
            let last = self.next == f;
            self.decode_next(last);
        }
        self.pcm.clear();
        self.clock = t.max(0.0);
        &self.rgba
    }

    /// Decodes the sound of the frames up to `t` seconds, ahead of the picture, so an output that
    /// sets the clock by what it has played always has sound queued (the frame that is shown
    /// carries only one frame time of it). The pictures are not touched.
    pub fn prefetch_audio(&mut self, t: f64) {
        if self.audio.is_none() || self.state != PlayState::Playing {
            return;
        }
        let target =
            ((t * self.fps()).floor() as i64 + 1).clamp(0, self.file.frame_count as i64) as u32;
        while self.audio_next < target {
            let i = self.audio_next;
            self.audio_next += 1;
            if let (Some(a), Ok(parts)) = (self.audio.as_mut(), self.file.frame(i)) {
                if let Some(pkt) = parts.audio.first() {
                    if a.decode_packet(pkt, &mut self.pcm).is_err() {
                        self.errors += 1;
                    }
                }
            }
        }
    }

    /// Every frame's sound has been decoded (nothing more will come out of
    /// [`MoviePlayer::take_audio`]).
    pub fn audio_done(&self) -> bool {
        self.audio_next >= self.file.frame_count
    }

    /// The PCM decoded since the last call, interleaved 16 bit.
    pub fn take_audio(&mut self, out: &mut Vec<i16>) {
        out.append(&mut self.pcm);
    }
}

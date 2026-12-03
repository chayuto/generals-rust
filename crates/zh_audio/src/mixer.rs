//! The mixer: the samples being played, summed into one stereo buffer at the output's rate.
//!
//! This stands in for the Miles Sound System's digital driver (`AIL_open_digital_driver`, the 2D
//! and 3D sample pools of `MilesAudioManager::initSamplePools`, the streams of the music and the
//! speech). Each [`Voice`] is one playing sound: a queue of decoded buffers (the attack, the
//! sound and the decay of an `AudioEventRTS`, then the next loop), a volume and a pan, a pitch,
//! and a position. The manager chooses what plays and how loud; the mixer only plays it.

use std::collections::VecDeque;
use std::sync::Arc;

use crate::decode::Sound;

/// A handle to a voice of the mixer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct VoiceId(pub u64);

/// The left and right gain of a volume and a pan (`-1.0` left, `0.0` middle, `1.0` right). The
/// middle is unity on both sides, as Miles' 2D pan of `0.5` is.
pub fn pan_gains(volume: f32, pan: f32) -> (f32, f32) {
    let pan = pan.clamp(-1.0, 1.0);
    (volume * (1.0 - pan).min(1.0), volume * (1.0 + pan).min(1.0))
}

/// One playing sound.
#[derive(Debug)]
pub struct Voice {
    pub id: VoiceId,
    /// The buffers still to play; the first is playing.
    queue: VecDeque<Arc<Sound>>,
    /// Frames into the first buffer (a fraction, for the resampler).
    position: f64,
    /// The playback rate: the pitch shift of the event.
    pub pitch: f32,
    pub gain_left: f32,
    pub gain_right: f32,
    /// The queue's last buffer repeats until the voice is stopped.
    pub repeat_last: bool,
    pub paused: bool,
}

impl Voice {
    fn finished(&self) -> bool {
        self.queue.is_empty()
    }

    /// Moves past the buffers that have played out; the frame in the buffer the voice is in,
    /// when it has one (the last buffer wraps round when it repeats).
    fn normalize(&mut self) -> Option<usize> {
        loop {
            let front = self.queue.front()?;
            let length = front.frames();
            let i = self.position as usize;
            if i < length {
                return Some(i);
            }
            if length > 0 && self.repeat_last && self.queue.len() == 1 {
                self.position -= length as f64;
            } else {
                self.position = (self.position - length as f64).max(0.0);
                self.queue.pop_front();
            }
        }
    }
}

/// The mixer.
#[derive(Debug)]
pub struct Mixer {
    /// The output's rate in frames a second.
    pub rate: u32,
    voices: Vec<Voice>,
    next_id: u64,
    /// The master volume, `0.0` to `1.0`.
    pub master: f32,
    /// The largest sample written since the last [`take_peak`](Self::take_peak).
    peak: f32,
    /// Voices that ended since the last call of [`take_ended`](Self::take_ended).
    ended: Vec<VoiceId>,
    /// Frames mixed.
    pub frames_mixed: u64,
}

impl Mixer {
    pub fn new(rate: u32) -> Self {
        Mixer {
            rate: rate.max(1),
            voices: Vec::new(),
            next_id: 1,
            master: 1.0,
            peak: 0.0,
            ended: Vec::new(),
            frames_mixed: 0,
        }
    }

    /// Starts a voice on `first`.
    pub fn play(&mut self, first: Arc<Sound>, gain: (f32, f32), pitch: f32) -> VoiceId {
        let id = VoiceId(self.next_id);
        self.next_id += 1;
        self.voices.push(Voice {
            id,
            queue: VecDeque::from([first]),
            position: 0.0,
            pitch: if pitch > 0.0 { pitch } else { 1.0 },
            gain_left: gain.0,
            gain_right: gain.1,
            repeat_last: false,
            paused: false,
        });
        id
    }

    fn voice_mut(&mut self, id: VoiceId) -> Option<&mut Voice> {
        self.voices.iter_mut().find(|v| v.id == id)
    }

    /// Queues `sound` to play when the buffers before it have.
    pub fn enqueue(&mut self, id: VoiceId, sound: Arc<Sound>) {
        if let Some(v) = self.voice_mut(id) {
            v.queue.push_back(sound);
        }
    }

    /// The number of buffers a voice still has to play (the one playing included).
    pub fn queued(&self, id: VoiceId) -> usize {
        self.voices
            .iter()
            .find(|v| v.id == id)
            .map_or(0, |v| v.queue.len())
    }

    pub fn set_gain(&mut self, id: VoiceId, gain: (f32, f32)) {
        if let Some(v) = self.voice_mut(id) {
            v.gain_left = gain.0;
            v.gain_right = gain.1;
        }
    }

    pub fn set_repeat(&mut self, id: VoiceId, repeat: bool) {
        if let Some(v) = self.voice_mut(id) {
            v.repeat_last = repeat;
        }
    }

    pub fn set_paused(&mut self, id: VoiceId, paused: bool) {
        if let Some(v) = self.voice_mut(id) {
            v.paused = paused;
        }
    }

    pub fn stop(&mut self, id: VoiceId) {
        if let Some(i) = self.voices.iter().position(|v| v.id == id) {
            self.voices.remove(i);
            self.ended.push(id);
        }
    }

    pub fn stop_all(&mut self) {
        for v in self.voices.drain(..) {
            self.ended.push(v.id);
        }
    }

    pub fn is_playing(&self, id: VoiceId) -> bool {
        self.voices.iter().any(|v| v.id == id)
    }

    /// The frames of a voice's buffers still to play, counted at the buffers' own rates (a
    /// fraction, for the frame in progress); `None` when the voice has ended. A streaming source
    /// (a movie's sound) subtracts this from what it queued to know how much has been heard.
    pub fn remaining_source_frames(&self, id: VoiceId) -> Option<f64> {
        let v = self.voices.iter().find(|v| v.id == id)?;
        let total: usize = v.queue.iter().map(|s| s.frames()).sum();
        Some((total as f64 - v.position).max(0.0))
    }

    pub fn voice_count(&self) -> usize {
        self.voices.len()
    }

    /// The voices that have ended (played out or stopped) since the last call.
    pub fn take_ended(&mut self) -> Vec<VoiceId> {
        std::mem::take(&mut self.ended)
    }

    /// The largest absolute sample mixed since the last call.
    pub fn take_peak(&mut self) -> f32 {
        std::mem::take(&mut self.peak)
    }

    /// Mixes `out.len() / 2` frames of interleaved stereo, replacing the buffer's content.
    pub fn mix(&mut self, out: &mut [f32]) {
        out.fill(0.0);
        let frames = out.len() / 2;
        let rate = self.rate as f64;
        for voice in &mut self.voices {
            if voice.paused {
                continue;
            }
            for frame in 0..frames {
                let i = voice.normalize();
                let (Some(i), Some(sound)) = (i, voice.queue.front()) else {
                    break;
                };
                let length = sound.frames();
                let step = sound.rate as f64 / rate * voice.pitch as f64;
                let t = (voice.position - i as f64) as f32;
                let j = (i + 1).min(length - 1);
                let s = &sound.samples;
                let (l, r) = if sound.channels == 2 {
                    (
                        s[i * 2] + (s[j * 2] - s[i * 2]) * t,
                        s[i * 2 + 1] + (s[j * 2 + 1] - s[i * 2 + 1]) * t,
                    )
                } else {
                    let m = s[i] + (s[j] - s[i]) * t;
                    (m, m)
                };
                out[frame * 2] += l * voice.gain_left;
                out[frame * 2 + 1] += r * voice.gain_right;
                voice.position += step;
            }
            // A voice that has played its last frame ends now, not a frame later.
            voice.normalize();
        }
        let ended: Vec<VoiceId> = self
            .voices
            .iter()
            .filter(|v| v.finished())
            .map(|v| v.id)
            .collect();
        if !ended.is_empty() {
            self.voices.retain(|v| !v.finished());
            self.ended.extend(ended);
        }
        let master = self.master;
        let mut peak = self.peak;
        for s in out.iter_mut() {
            *s = (*s * master).clamp(-1.0, 1.0);
            peak = peak.max(s.abs());
        }
        self.peak = peak;
        self.frames_mixed += frames as u64;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(rate: u32, frames: usize, value: f32) -> Arc<Sound> {
        Arc::new(Sound {
            rate,
            channels: 1,
            samples: vec![value; frames],
        })
    }

    #[test]
    fn two_sources_are_summed_into_one_buffer() {
        let mut m = Mixer::new(1000);
        m.play(tone(1000, 100, 0.25), (1.0, 1.0), 1.0);
        m.play(tone(1000, 100, 0.5), (1.0, 1.0), 1.0);
        let mut out = vec![0.0; 2 * 50];
        m.mix(&mut out);
        assert!(out.iter().all(|s| (s - 0.75).abs() < 1e-6));
        assert_eq!(m.voice_count(), 2);
        m.mix(&mut out);
        // Both ran out at the 100th frame.
        assert_eq!(m.voice_count(), 0);
        assert_eq!(m.take_ended().len(), 2);
        assert!((m.take_peak() - 0.75).abs() < 1e-6);
    }

    #[test]
    fn pan_puts_a_sound_on_one_side() {
        let mut m = Mixer::new(1000);
        m.play(tone(1000, 100, 0.5), pan_gains(1.0, 1.0), 1.0);
        let mut out = vec![0.0; 20];
        m.mix(&mut out);
        assert!(out
            .chunks(2)
            .all(|f| f[0] == 0.0 && (f[1] - 0.5).abs() < 1e-6));
        assert_eq!(pan_gains(0.8, 0.0), (0.8, 0.8));
    }

    #[test]
    fn a_faster_pitch_ends_sooner_and_a_slower_rate_resamples() {
        let mut m = Mixer::new(1000);
        let id = m.play(tone(1000, 100, 0.5), (1.0, 1.0), 2.0);
        let mut out = vec![0.0; 2 * 60];
        m.mix(&mut out);
        assert!(!m.is_playing(id), "twice the speed plays 100 frames in 50");
        let mut m = Mixer::new(2000);
        let id = m.play(tone(1000, 100, 0.5), (1.0, 1.0), 1.0);
        let mut out = vec![0.0; 2 * 100];
        m.mix(&mut out);
        assert!(
            m.is_playing(id),
            "a 1000 Hz sound on a 2000 Hz output lasts twice as long"
        );
    }

    #[test]
    fn a_queue_plays_in_order_and_the_last_buffer_can_repeat() {
        let mut m = Mixer::new(1000);
        let id = m.play(tone(1000, 10, 0.1), (1.0, 1.0), 1.0);
        m.enqueue(id, tone(1000, 10, 0.3));
        let mut out = vec![0.0; 2 * 15];
        m.mix(&mut out);
        assert!((out[0] - 0.1).abs() < 1e-6 && (out[2 * 12] - 0.3).abs() < 1e-6);
        m.set_repeat(id, true);
        let mut out = vec![0.0; 2 * 100];
        m.mix(&mut out);
        assert!(m.is_playing(id));
        m.stop(id);
        assert!(!m.is_playing(id));
    }

    #[test]
    fn the_master_volume_scales_and_the_output_is_clamped() {
        let mut m = Mixer::new(1000);
        m.master = 0.5;
        m.play(tone(1000, 10, 0.8), (1.0, 1.0), 1.0);
        m.play(tone(1000, 10, 0.8), (1.0, 1.0), 1.0);
        let mut out = vec![0.0; 10];
        m.mix(&mut out);
        assert!((out[0] - 0.8).abs() < 1e-6);
        m.master = 1.0;
        m.play(tone(1000, 10, 0.8), (1.0, 1.0), 1.0);
        m.play(tone(1000, 10, 0.8), (1.0, 1.0), 1.0);
        m.mix(&mut out);
        assert_eq!(out[0], 1.0);
    }
}

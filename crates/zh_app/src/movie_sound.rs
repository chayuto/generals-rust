//! The sound of a movie over the audio mixer: [`zh_video`]'s PCM streamed into a mixer voice.
//!
//! The reference hands the movie's track to Bink's own audio output and sets its volume from the
//! speech volume (`BinkVideoPlayer::calculateMovieAudioVolume`). Here the decoded PCM goes into
//! the game's mixer as a voice that is fed chunk by chunk, at the movie's own sample rate (the
//! mixer resamples it to the output's rate, as it does every sound). The sink knows how much it
//! has queued and how much of that the mixer has still to play, so it can say how far the
//! listener has got; the movie's clock follows that, which keeps picture and sound together.

use std::sync::Arc;

use zh_audio::decode::Sound;
use zh_audio::manager::SharedMixer;
use zh_audio::mixer::VoiceId;

use crate::movie_ui::MovieAudioSink;

/// The gain of a movie's sound for a speech volume of `speech` (`0.0` to `1.0`):
/// `BinkVideoPlayer::calculateMovieAudioVolume`, `(int)(volume * 0.8 * 100) + 1` hundredths of the
/// full volume. It never reaches zero (Bink would take zero to mean full volume).
pub fn movie_gain(speech: f32) -> f32 {
    (((speech.clamp(0.0, 1.0) * 0.8 * 100.0) as i32) + 1) as f32 / 100.0
}

/// A movie's sound on the mixer.
pub struct MixerMovieSink {
    mixer: SharedMixer,
    voice: Option<VoiceId>,
    /// The sample rate of the sound queued so far (frames a second), for the position.
    rate: u32,
    /// Frames queued since the movie began, at the movie's rate.
    queued_frames: f64,
    gain: f32,
}

impl MixerMovieSink {
    /// A sink on `mixer`, at the gain a speech volume of `speech` gives.
    pub fn new(mixer: SharedMixer, speech: f32) -> Self {
        MixerMovieSink {
            mixer,
            voice: None,
            rate: 0,
            queued_frames: 0.0,
            gain: movie_gain(speech),
        }
    }
}

impl MovieAudioSink for MixerMovieSink {
    fn queue(&mut self, sample_rate: u32, channels: usize, pcm: &[i16]) {
        let channels = channels.max(1);
        if pcm.len() < channels {
            return;
        }
        // The mixer plays mono and stereo; a wider track keeps its first two channels.
        let out_channels: usize = if channels == 1 { 1 } else { 2 };
        let samples: Vec<f32> = pcm
            .chunks_exact(channels)
            .flat_map(|f| f[..out_channels].iter().map(|&s| s as f32 / 32768.0))
            .collect();
        let sound = Arc::new(Sound {
            rate: sample_rate.max(1),
            channels: out_channels as u16,
            samples,
        });
        self.rate = sample_rate.max(1);
        self.queued_frames += (pcm.len() / channels) as f64;
        let Ok(mut mixer) = self.mixer.lock() else {
            return;
        };
        match self.voice.filter(|&v| mixer.is_playing(v)) {
            Some(v) => mixer.enqueue(v, sound),
            // The first chunk, or the output ran dry (a stall): a new voice carries on.
            None => {
                self.voice = Some(mixer.play(sound, (self.gain, self.gain), 1.0));
            }
        }
    }

    fn stop(&mut self) {
        if let (Some(v), Ok(mut mixer)) = (self.voice.take(), self.mixer.lock()) {
            mixer.stop(v);
        }
        self.queued_frames = 0.0;
    }

    fn position_secs(&self) -> Option<f64> {
        if self.queued_frames <= 0.0 || self.rate == 0 {
            return None;
        }
        let remaining = match (self.voice, self.mixer.lock()) {
            (Some(v), Ok(mixer)) => mixer.remaining_source_frames(v).unwrap_or(0.0),
            _ => 0.0,
        };
        Some(((self.queued_frames - remaining) / self.rate as f64).max(0.0))
    }

    fn pending_secs(&self) -> f64 {
        match (self.voice, self.mixer.lock()) {
            (Some(v), Ok(mixer)) if self.rate > 0 => {
                mixer.remaining_source_frames(v).unwrap_or(0.0) / self.rate as f64
            }
            _ => 0.0,
        }
    }

    fn set_volume(&mut self, speech: f32) {
        let gain = movie_gain(speech);
        if (gain - self.gain).abs() > f32::EPSILON {
            self.gain = gain;
            if let (Some(v), Ok(mut mixer)) = (self.voice, self.mixer.lock()) {
                mixer.set_gain(v, (gain, gain));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use zh_audio::AudioOutput;

    #[test]
    fn the_gain_follows_the_references_volume_formula() {
        assert!((movie_gain(0.0) - 0.01).abs() < 1e-6);
        assert!((movie_gain(1.0) - 0.81).abs() < 1e-6);
        assert!((movie_gain(0.5) - 0.41).abs() < 1e-6);
    }

    #[test]
    fn the_position_is_what_the_mixer_has_played() {
        let mut out = AudioOutput::null(1000);
        let mut sink = MixerMovieSink::new(Arc::clone(&out.mixer), 1.0);
        assert_eq!(sink.position_secs(), None);
        // A second of a constant tone at 500 Hz (the mixer resamples it to 1000 Hz), in two
        // chunks, stereo.
        let chunk = vec![16384i16; 500 * 2];
        sink.queue(500, 2, &chunk);
        sink.queue(500, 2, &chunk);
        assert!((sink.position_secs().unwrap() - 0.0).abs() < 1e-9);
        out.advance_null(0.25);
        assert!((sink.position_secs().unwrap() - 0.25).abs() < 0.01);
        out.advance_null(0.5);
        assert!((sink.position_secs().unwrap() - 0.75).abs() < 0.01);
        // The sound was heard, scaled by the movie gain.
        assert!((out.null_peak - 0.5 * movie_gain(1.0)).abs() < 1e-3);
        // Played out: the position stops at what was queued, and more sound starts a new voice.
        out.advance_null(1.5);
        assert!((sink.position_secs().unwrap() - 2.0).abs() < 0.01);
        sink.queue(500, 2, &chunk);
        out.advance_null(0.5);
        assert!((sink.position_secs().unwrap() - 2.5).abs() < 0.01);
        sink.stop();
        assert_eq!(sink.position_secs(), None);
        assert_eq!(out.mixer.lock().unwrap().voice_count(), 0);
    }

    #[test]
    fn a_louder_speech_volume_raises_a_voice_in_place() {
        let mut out = AudioOutput::null(1000);
        let mut sink = MixerMovieSink::new(Arc::clone(&out.mixer), 0.0);
        sink.queue(1000, 1, &vec![32767i16; 1000]);
        sink.set_volume(1.0);
        out.advance_null(0.1);
        assert!((out.null_peak - movie_gain(1.0)).abs() < 1e-3);
    }
}

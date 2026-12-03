//! The output: a `cpal` stream on the default device (CoreAudio on macOS) that pulls from the
//! mixer, or a null output that mixes what time passes and throws the samples away (the headless
//! runs, the tests, `--mute`'s measuring).

use std::sync::{Arc, Mutex};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};

use crate::manager::SharedMixer;
use crate::mixer::Mixer;

/// What the mixer plays on.
pub struct AudioOutput {
    pub mixer: SharedMixer,
    /// The device stream, kept alive; `None` for the null output.
    stream: Option<cpal::Stream>,
    pub device: String,
    scratch: Vec<f32>,
    /// The largest sample the null output has mixed.
    pub null_peak: f32,
    /// The sum of the squares of the samples the null output mixed, and their count.
    pub null_energy: (f64, u64),
}

impl AudioOutput {
    /// The default output device, playing the mixer at the device's rate.
    pub fn open() -> Result<Self, String> {
        let host = cpal::default_host();
        let device = host
            .default_output_device()
            .ok_or("no audio output device")?;
        let config = device
            .default_output_config()
            .map_err(|e| format!("no output configuration: {e}"))?;
        if config.sample_format() != cpal::SampleFormat::F32 {
            return Err(format!(
                "the output wants {:?} samples; only f32 is made",
                config.sample_format()
            ));
        }
        let channels = config.channels() as usize;
        let rate = config.sample_rate();
        let stream_config: cpal::StreamConfig = config.into();
        let mixer: SharedMixer = Arc::new(Mutex::new(Mixer::new(rate)));
        let shared = Arc::clone(&mixer);
        let mut scratch: Vec<f32> = Vec::new();
        let stream = device
            .build_output_stream(
                &stream_config,
                move |out: &mut [f32], _| {
                    let frames = out.len() / channels.max(1);
                    scratch.resize(frames * 2, 0.0);
                    match shared.try_lock() {
                        Ok(mut m) => m.mix(&mut scratch),
                        Err(_) => scratch.fill(0.0),
                    }
                    for (frame, o) in scratch.chunks_exact(2).zip(out.chunks_mut(channels)) {
                        match o.len() {
                            1 => o[0] = (frame[0] + frame[1]) * 0.5,
                            _ => {
                                o[0] = frame[0];
                                o[1] = frame[1];
                                o[2..].fill(0.0);
                            }
                        }
                    }
                },
                |e| eprintln!("zh-audio: output stream error: {e}"),
                None,
            )
            .map_err(|e| format!("cannot open the output stream: {e}"))?;
        stream
            .play()
            .map_err(|e| format!("cannot start the output stream: {e}"))?;
        #[allow(deprecated)]
        let device_name = device.name().unwrap_or_else(|_| "default".into());
        Ok(AudioOutput {
            mixer,
            stream: Some(stream),
            device: format!("{device_name} at {rate} Hz"),
            scratch: Vec::new(),
            null_peak: 0.0,
            null_energy: (0.0, 0),
        })
    }

    /// An output that plays to nothing; [`advance_null`](Self::advance_null) lets time pass.
    pub fn null(rate: u32) -> Self {
        AudioOutput {
            mixer: Arc::new(Mutex::new(Mixer::new(rate))),
            stream: None,
            device: format!("null at {rate} Hz"),
            scratch: Vec::new(),
            null_peak: 0.0,
            null_energy: (0.0, 0),
        }
    }

    pub fn is_null(&self) -> bool {
        self.stream.is_none()
    }

    /// The null output mixes `seconds` of sound and discards it, measuring it.
    pub fn advance_null(&mut self, seconds: f32) {
        if self.stream.is_some() {
            return;
        }
        let Ok(mut m) = self.mixer.lock() else { return };
        let frames = (seconds.max(0.0) * m.rate as f32) as usize;
        self.scratch.resize(frames * 2, 0.0);
        m.mix(&mut self.scratch);
        for s in &self.scratch {
            self.null_peak = self.null_peak.max(s.abs());
            self.null_energy.0 += (*s as f64) * (*s as f64);
        }
        self.null_energy.1 += self.scratch.len() as u64;
    }

    /// The root mean square of everything the null output has mixed.
    pub fn null_rms(&self) -> f32 {
        if self.null_energy.1 == 0 {
            0.0
        } else {
            (self.null_energy.0 / self.null_energy.1 as f64).sqrt() as f32
        }
    }

    /// Sets the master volume.
    pub fn set_master(&self, v: f32) {
        if let Ok(mut m) = self.mixer.lock() {
            m.master = v.clamp(0.0, 1.0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_null_output_measures_what_it_mixes() {
        let mut out = AudioOutput::null(1000);
        assert!(out.is_null());
        let sound = Arc::new(crate::decode::Sound {
            rate: 1000,
            channels: 1,
            samples: vec![0.5; 500],
        });
        out.mixer.lock().unwrap().play(sound, (1.0, 1.0), 1.0);
        out.advance_null(0.25);
        assert!((out.null_peak - 0.5).abs() < 1e-6);
        assert!((out.null_rms() - 0.5).abs() < 1e-3);
        out.set_master(0.0);
        out.advance_null(0.25);
        assert_eq!(out.mixer.lock().unwrap().voice_count(), 0);
    }

    /// Opens the default device and lets the stream run with nothing to play (silence): the
    /// callback pulls from the mixer. Skips when there is no device.
    #[test]
    fn the_device_stream_pulls_from_the_mixer() {
        let Ok(out) = AudioOutput::open() else {
            eprintln!("skipped: no audio output device");
            return;
        };
        std::thread::sleep(std::time::Duration::from_millis(200));
        let mixed = out.mixer.lock().unwrap().frames_mixed;
        assert!(mixed > 0, "the stream pulled no frames from the mixer");
        eprintln!("{}: {mixed} frames in 200 ms", out.device);
    }
}

//! Decoding a sound file to samples: WAV (PCM and the IMA ADPCM the game's sound effects and
//! speech use) and MP3 (the music tracks), through `symphonia`.
//!
//! The reference hands the file to the Miles Sound System (`AIL_set_sample_file`,
//! `AIL_open_stream`, `MilesAudioManager::playSample`), which decodes while it plays. Here a file
//! is decoded whole, once, to interleaved `f32` samples (one or two channels), and the mixer reads
//! the buffer.

use std::io::Cursor;

use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::DecoderOptions;
use symphonia::core::errors::Error;
use symphonia::core::formats::FormatOptions;
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;

/// A decoded sound: interleaved samples in `-1.0..=1.0`.
#[derive(Debug, Clone, PartialEq)]
pub struct Sound {
    pub rate: u32,
    /// 1 or 2.
    pub channels: u16,
    pub samples: Vec<f32>,
}

impl Sound {
    pub fn frames(&self) -> usize {
        self.samples.len() / self.channels.max(1) as usize
    }

    pub fn duration_ms(&self) -> f32 {
        if self.rate == 0 {
            return 0.0;
        }
        self.frames() as f32 * 1000.0 / self.rate as f32
    }

    /// `ms` milliseconds of silence, for the delay between the loops of a sound.
    pub fn silence(ms: f32, rate: u32) -> Sound {
        let frames = (ms.max(0.0) * rate as f32 / 1000.0) as usize;
        Sound {
            rate,
            channels: 1,
            samples: vec![0.0; frames],
        }
    }

    pub fn byte_size(&self) -> usize {
        self.samples.len() * 4
    }

    /// The largest sample magnitude.
    pub fn peak(&self) -> f32 {
        self.samples.iter().fold(0.0, |m, s| m.max(s.abs()))
    }
}

/// Decodes `bytes`, a file with the extension `extension` ("wav", "mp3").
pub fn decode(bytes: Vec<u8>, extension: &str) -> Result<Sound, String> {
    let stream = MediaSourceStream::new(Box::new(Cursor::new(bytes)), Default::default());
    let mut hint = Hint::new();
    hint.with_extension(extension);
    let probed = symphonia::default::get_probe()
        .format(
            &hint,
            stream,
            &FormatOptions::default(),
            &MetadataOptions::default(),
        )
        .map_err(|e| format!("not a sound file: {e}"))?;
    let mut format = probed.format;
    let track = format.default_track().ok_or("no audio track")?;
    let track_id = track.id;
    let mut decoder = symphonia::default::get_codecs()
        .make(&track.codec_params, &DecoderOptions::default())
        .map_err(|e| format!("no decoder: {e}"))?;

    let mut rate = 0;
    let mut channels = 0usize;
    let mut samples: Vec<f32> = Vec::new();
    let mut scratch: Option<SampleBuffer<f32>> = None;
    loop {
        let packet = match format.next_packet() {
            Ok(p) => p,
            Err(Error::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => break,
            Err(Error::ResetRequired) => break,
            Err(e) => return Err(format!("read error: {e}")),
        };
        if packet.track_id() != track_id {
            continue;
        }
        let decoded = match decoder.decode(&packet) {
            Ok(d) => d,
            // A damaged packet is skipped, as a player would.
            Err(Error::DecodeError(_)) => continue,
            Err(e) => return Err(format!("decode error: {e}")),
        };
        let spec = *decoded.spec();
        rate = spec.rate;
        channels = spec.channels.count();
        if scratch
            .as_ref()
            .is_none_or(|b| b.capacity() < decoded.capacity() * channels)
        {
            scratch = Some(SampleBuffer::<f32>::new(decoded.capacity() as u64, spec));
        }
        let buffer = scratch.as_mut().ok_or("no buffer")?;
        buffer.copy_interleaved_ref(decoded);
        let data = buffer.samples();
        match channels {
            0 => {}
            1 | 2 => samples.extend_from_slice(data),
            n => {
                // More than two channels: the first two.
                for frame in data.chunks_exact(n) {
                    samples.extend_from_slice(&frame[..2]);
                }
            }
        }
    }
    if rate == 0 || channels == 0 {
        return Err("the file holds no audio".into());
    }
    Ok(Sound {
        rate,
        channels: channels.min(2) as u16,
        samples,
    })
}

/// The extension of a path, lower case.
pub fn extension_of(path: &str) -> String {
    path.rsplit('.')
        .next()
        .filter(|e| e.len() <= 4 && !e.contains(['\\', '/']))
        .unwrap_or("")
        .to_ascii_lowercase()
}

/// A canonical 16-bit PCM WAV file, for tests (and the mixer's tests).
pub fn wav_pcm16(rate: u32, channels: u16, samples: &[i16]) -> Vec<u8> {
    let data_len = (samples.len() * 2) as u32;
    let mut out = Vec::with_capacity(44 + data_len as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_len).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&channels.to_le_bytes());
    out.extend_from_slice(&rate.to_le_bytes());
    out.extend_from_slice(&(rate * channels as u32 * 2).to_le_bytes());
    out.extend_from_slice(&(channels * 2).to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());
    for s in samples {
        out.extend_from_slice(&s.to_le_bytes());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const STEP: [i32; 89] = [
        7, 8, 9, 10, 11, 12, 13, 14, 16, 17, 19, 21, 23, 25, 28, 31, 34, 37, 41, 45, 50, 55, 60,
        66, 73, 80, 88, 97, 107, 118, 130, 143, 157, 173, 190, 209, 230, 253, 279, 307, 337, 371,
        408, 449, 494, 544, 598, 658, 724, 796, 876, 963, 1060, 1166, 1282, 1411, 1552, 1707, 1878,
        2066, 2272, 2499, 2749, 3024, 3327, 3660, 4026, 4428, 4871, 5358, 5894, 6484, 7132, 7845,
        8630, 9493, 10442, 11487, 12635, 13899, 15289, 16818, 18500, 20350, 22385, 24623, 27086,
        29794, 32767,
    ];
    const INDEX: [i32; 16] = [-1, -1, -1, -1, 2, 4, 6, 8, -1, -1, -1, -1, 2, 4, 6, 8];

    /// A mono IMA ADPCM WAV (format 0x11) of `pcm`, a block of 256 bytes: the encoder the test
    /// needs to make a file the decoder can be checked against.
    fn wav_ima(rate: u32, pcm: &[i16]) -> Vec<u8> {
        let block_bytes = 256usize;
        let per_block = (block_bytes - 4) * 2 + 1;
        let mut data = Vec::new();
        let mut blocks = 0;
        for chunk in pcm.chunks(per_block) {
            let mut chunk = chunk.to_vec();
            chunk.resize(per_block, *chunk.last().unwrap_or(&0));
            let mut predictor = chunk[0] as i32;
            let mut index = 0i32;
            data.extend_from_slice(&(chunk[0]).to_le_bytes());
            data.push(index as u8);
            data.push(0);
            let mut nibbles = Vec::new();
            for &s in &chunk[1..] {
                let step = STEP[index as usize];
                let mut diff = s as i32 - predictor;
                let mut code = 0;
                if diff < 0 {
                    code = 8;
                    diff = -diff;
                }
                let mut delta = step >> 3;
                if diff >= step {
                    code |= 4;
                    diff -= step;
                    delta += step;
                }
                if diff >= step >> 1 {
                    code |= 2;
                    diff -= step >> 1;
                    delta += step >> 1;
                }
                if diff >= step >> 2 {
                    code |= 1;
                    delta += step >> 2;
                }
                predictor =
                    (predictor + if code & 8 != 0 { -delta } else { delta }).clamp(-32768, 32767);
                index = (index + INDEX[code as usize]).clamp(0, 88);
                nibbles.push(code as u8);
            }
            for pair in nibbles.chunks(2) {
                data.push(pair[0] | (pair[1] << 4));
            }
            blocks += 1;
        }
        let mut out = Vec::new();
        let fmt_len = 20u32;
        out.extend_from_slice(b"RIFF");
        out.extend_from_slice(&(4 + 8 + fmt_len + 8 + data.len() as u32).to_le_bytes());
        out.extend_from_slice(b"WAVEfmt ");
        out.extend_from_slice(&fmt_len.to_le_bytes());
        out.extend_from_slice(&0x11u16.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&rate.to_le_bytes());
        out.extend_from_slice(&(rate * block_bytes as u32 / per_block as u32).to_le_bytes());
        out.extend_from_slice(&(block_bytes as u16).to_le_bytes());
        out.extend_from_slice(&4u16.to_le_bytes());
        out.extend_from_slice(&2u16.to_le_bytes());
        out.extend_from_slice(&(per_block as u16).to_le_bytes());
        out.extend_from_slice(b"data");
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(&data);
        assert!(blocks > 0);
        out
    }

    fn sine(n: usize) -> Vec<i16> {
        (0..n)
            .map(|i| ((i as f32 * 0.02).sin() * 6000.0) as i16)
            .collect()
    }

    #[test]
    fn decodes_a_generated_pcm_wav() {
        let pcm = sine(2000);
        let sound = decode(wav_pcm16(22050, 1, &pcm), "wav").unwrap();
        assert_eq!((sound.rate, sound.channels), (22050, 1));
        assert_eq!(sound.frames(), 2000);
        for (a, b) in sound.samples.iter().zip(&pcm) {
            assert!((a - *b as f32 / 32768.0).abs() < 1e-3);
        }
        assert!((sound.duration_ms() - 2000.0 * 1000.0 / 22050.0).abs() < 0.01);
    }

    #[test]
    fn decodes_a_generated_stereo_wav() {
        let pcm: Vec<i16> = (0..400)
            .flat_map(|i| [i as i16 * 10, -(i as i16) * 10])
            .collect();
        let sound = decode(wav_pcm16(44100, 2, &pcm), "wav").unwrap();
        assert_eq!((sound.channels, sound.frames()), (2, 400));
        assert!(sound.samples[2] > 0.0 && sound.samples[3] < 0.0);
    }

    #[test]
    fn decodes_a_generated_ima_adpcm_wav_close_to_the_source() {
        let pcm = sine(3000);
        let sound = decode(wav_ima(22050, &pcm), "wav").unwrap();
        assert_eq!((sound.rate, sound.channels), (22050, 1));
        assert!(sound.frames() >= 3000);
        let err = sound
            .samples
            .iter()
            .zip(&pcm)
            .map(|(a, b)| (a - *b as f32 / 32768.0).abs())
            .fold(0.0f32, f32::max);
        // The first samples of a block lag while the step size grows from its smallest.
        assert!(err < 0.1, "the ADPCM error is {err}");
        let mean = sound
            .samples
            .iter()
            .zip(&pcm)
            .map(|(a, b)| (a - *b as f32 / 32768.0).abs())
            .sum::<f32>()
            / 3000.0;
        assert!(mean < 0.01, "the mean ADPCM error is {mean}");
        assert!(sound.peak() > 0.15);
    }

    #[test]
    fn rejects_what_is_not_a_sound() {
        assert!(decode(vec![1, 2, 3, 4, 5, 6, 7, 8], "wav").is_err());
    }

    #[test]
    fn extension_of_a_path() {
        assert_eq!(extension_of("Data\\Audio\\Tracks\\USA_01.MP3"), "mp3");
        assert_eq!(extension_of("noext"), "");
    }
}

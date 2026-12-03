//! The Bink file container: the header, the audio track headers, the frame index, and the split
//! of each frame into its audio packets and its video data.
//!
//! Layout (all integers little endian): `"BIK"` and a revision letter; file size minus 8; frame
//! count; largest frame; frame count again; width; height; frame rate numerator and denominator;
//! video flags; audio track count. Then, per audio track, a 4 byte maximum packet size, then per
//! track a sample rate (u16) and flags (u16), then per track an id (u32). Then `frames + 1`
//! offsets whose lowest bit marks a key frame. A frame is, per audio track, a u32 length and
//! that many bytes, followed by the video data.

use std::path::Path;

pub const VIDEO_FLAG_ALPHA: u32 = 0x0010_0000;
pub const VIDEO_FLAG_GRAY: u32 = 0x0002_0000;

pub const AUDIO_FLAG_DCT: u16 = 0x1000;
pub const AUDIO_FLAG_STEREO: u16 = 0x2000;
pub const AUDIO_FLAG_16BIT: u16 = 0x4000;

#[derive(Debug)]
pub enum ContainerError {
    Io(String),
    NotBink,
    Truncated(&'static str),
    BadIndex(u32),
}

impl std::fmt::Display for ContainerError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ContainerError::Io(e) => write!(f, "{e}"),
            ContainerError::NotBink => write!(f, "not a Bink file"),
            ContainerError::Truncated(what) => write!(f, "file truncated in the {what}"),
            ContainerError::BadIndex(i) => write!(f, "frame {i} lies outside the file"),
        }
    }
}

impl std::error::Error for ContainerError {}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AudioTrack {
    pub sample_rate: u32,
    pub flags: u16,
    pub id: u32,
}

impl AudioTrack {
    pub fn channels(&self) -> usize {
        if self.flags & AUDIO_FLAG_STEREO != 0 {
            2
        } else {
            1
        }
    }
    pub fn uses_dct(&self) -> bool {
        self.flags & AUDIO_FLAG_DCT != 0
    }
}

/// One frame cut into its parts.
pub struct FrameParts<'a> {
    pub key: bool,
    pub audio: Vec<&'a [u8]>,
    pub video: &'a [u8],
}

pub struct BinkFile {
    pub revision: u8,
    pub width: u32,
    pub height: u32,
    pub frame_count: u32,
    pub fps_num: u32,
    pub fps_den: u32,
    pub video_flags: u32,
    pub tracks: Vec<AudioTrack>,
    index: Vec<u32>,
    data: Vec<u8>,
}

fn u32_at(d: &[u8], o: usize, what: &'static str) -> Result<u32, ContainerError> {
    d.get(o..o + 4)
        .map(|b| u32::from_le_bytes(b.try_into().unwrap()))
        .ok_or(ContainerError::Truncated(what))
}

fn u16_at(d: &[u8], o: usize, what: &'static str) -> Result<u16, ContainerError> {
    d.get(o..o + 2)
        .map(|b| u16::from_le_bytes(b.try_into().unwrap()))
        .ok_or(ContainerError::Truncated(what))
}

impl BinkFile {
    pub fn open(path: &Path) -> Result<BinkFile, ContainerError> {
        let data = std::fs::read(path)
            .map_err(|e| ContainerError::Io(format!("{}: {e}", path.display())))?;
        BinkFile::parse(data)
    }

    pub fn parse(data: Vec<u8>) -> Result<BinkFile, ContainerError> {
        if data.len() < 44 || &data[0..3] != b"BIK" {
            return Err(ContainerError::NotBink);
        }
        let revision = data[3];
        let frame_count = u32_at(&data, 8, "header")?;
        let width = u32_at(&data, 20, "header")?;
        let height = u32_at(&data, 24, "header")?;
        let fps_num = u32_at(&data, 28, "header")?;
        let fps_den = u32_at(&data, 32, "header")?;
        let video_flags = u32_at(&data, 36, "header")?;
        let n_audio = u32_at(&data, 40, "header")? as usize;
        if n_audio > 64 || frame_count > 10_000_000 {
            return Err(ContainerError::Truncated("header"));
        }
        let mut o = 44 + 4 * n_audio;
        let mut tracks = Vec::with_capacity(n_audio);
        for _ in 0..n_audio {
            let sample_rate = u16_at(&data, o, "audio header")? as u32;
            let flags = u16_at(&data, o + 2, "audio header")?;
            tracks.push(AudioTrack {
                sample_rate,
                flags,
                id: 0,
            });
            o += 4;
        }
        for t in tracks.iter_mut() {
            t.id = u32_at(&data, o, "audio header")?;
            o += 4;
        }
        let mut index = Vec::with_capacity(frame_count as usize + 1);
        for _ in 0..=frame_count {
            index.push(u32_at(&data, o, "frame index")?);
            o += 4;
        }
        let len = data.len() as u32;
        // the last entry is the end of the file; every offset must be in order and inside it
        for i in 0..frame_count as usize {
            let (a, b) = (index[i] & !1, index[i + 1] & !1);
            if a > b || b > len || (a as usize) < o {
                return Err(ContainerError::BadIndex(i as u32));
            }
        }
        Ok(BinkFile {
            revision,
            width,
            height,
            frame_count,
            fps_num,
            fps_den,
            video_flags,
            tracks,
            index,
            data,
        })
    }

    pub fn has_alpha(&self) -> bool {
        self.video_flags & VIDEO_FLAG_ALPHA != 0
    }
    pub fn is_gray(&self) -> bool {
        self.video_flags & VIDEO_FLAG_GRAY != 0
    }

    /// Frames per second.
    pub fn fps(&self) -> f64 {
        if self.fps_den == 0 {
            30.0
        } else {
            self.fps_num as f64 / self.fps_den as f64
        }
    }

    pub fn duration_secs(&self) -> f64 {
        self.frame_count as f64 / self.fps()
    }

    pub fn is_key(&self, frame: u32) -> bool {
        self.index.get(frame as usize).is_some_and(|o| o & 1 != 0)
    }

    /// The last key frame at or before `frame`.
    pub fn key_at_or_before(&self, frame: u32) -> u32 {
        (0..=frame.min(self.frame_count.saturating_sub(1)))
            .rev()
            .find(|&f| self.is_key(f))
            .unwrap_or(0)
    }

    pub fn frame(&self, i: u32) -> Result<FrameParts<'_>, ContainerError> {
        if i >= self.frame_count {
            return Err(ContainerError::BadIndex(i));
        }
        let a = (self.index[i as usize] & !1) as usize;
        let b = (self.index[i as usize + 1] & !1) as usize;
        let body = self.data.get(a..b).ok_or(ContainerError::BadIndex(i))?;
        let mut o = 0;
        let mut audio = Vec::new();
        for _ in &self.tracks {
            let n = u32_at(body, o, "audio packet")? as usize;
            o += 4;
            audio.push(
                body.get(o..o + n)
                    .ok_or(ContainerError::Truncated("audio packet"))?,
            );
            o += n;
        }
        Ok(FrameParts {
            key: self.is_key(i),
            audio,
            video: &body[o..],
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn build(frames: &[(&[u8], bool)], audio: bool) -> Vec<u8> {
        let mut h = Vec::new();
        h.extend_from_slice(b"BIKi");
        h.extend_from_slice(&0u32.to_le_bytes());
        h.extend_from_slice(&(frames.len() as u32).to_le_bytes());
        h.extend_from_slice(&100u32.to_le_bytes());
        h.extend_from_slice(&(frames.len() as u32).to_le_bytes());
        h.extend_from_slice(&16u32.to_le_bytes());
        h.extend_from_slice(&8u32.to_le_bytes());
        h.extend_from_slice(&30u32.to_le_bytes());
        h.extend_from_slice(&1u32.to_le_bytes());
        h.extend_from_slice(&0u32.to_le_bytes());
        h.extend_from_slice(&(audio as u32).to_le_bytes());
        if audio {
            h.extend_from_slice(&1000u32.to_le_bytes());
            h.extend_from_slice(&44100u16.to_le_bytes());
            h.extend_from_slice(&0x7000u16.to_le_bytes());
            h.extend_from_slice(&7u32.to_le_bytes());
        }
        let mut off = (h.len() + 4 * (frames.len() + 1)) as u32;
        let mut body = Vec::new();
        let mut idx = Vec::new();
        for (f, key) in frames {
            idx.push(off | *key as u32);
            let mut fb = Vec::new();
            if audio {
                fb.extend_from_slice(&4u32.to_le_bytes());
                fb.extend_from_slice(&[9, 9, 9, 9]);
            }
            fb.extend_from_slice(f);
            fb.resize(fb.len().next_multiple_of(4), 0);
            off += fb.len() as u32;
            body.extend(fb);
        }
        idx.push(off);
        for i in idx {
            h.extend_from_slice(&i.to_le_bytes());
        }
        h.extend(body);
        h
    }

    #[test]
    fn parses_header_index_and_frames() {
        let f = BinkFile::parse(build(
            &[(&[1, 2], true), (&[3], false), (&[4, 5, 6], true)],
            true,
        ))
        .unwrap();
        assert_eq!(
            (f.revision, f.width, f.height, f.frame_count),
            (b'i', 16, 8, 3)
        );
        assert_eq!(
            f.tracks,
            vec![AudioTrack {
                sample_rate: 44100,
                flags: 0x7000,
                id: 7
            }]
        );
        assert_eq!(f.tracks[0].channels(), 2);
        assert!(f.tracks[0].uses_dct());
        assert!(f.is_key(0) && !f.is_key(1) && f.is_key(2));
        assert_eq!(f.key_at_or_before(1), 0);
        let p = f.frame(1).unwrap();
        assert_eq!(
            (&p.video[..1], p.audio.len(), p.audio[0], p.key),
            (&[3u8][..], 1, &[9u8, 9, 9, 9][..], false)
        );
        assert_eq!(&f.frame(2).unwrap().video[..3], &[4, 5, 6]);
        assert!(f.frame(3).is_err());
        assert!((f.duration_secs() - 0.1).abs() < 1e-9);
    }

    #[test]
    fn rejects_other_files_and_bad_indexes() {
        assert!(matches!(
            BinkFile::parse(vec![0; 100]),
            Err(ContainerError::NotBink)
        ));
        let mut b = build(&[(&[1], true)], false);
        let n = b.len();
        b[44..48].copy_from_slice(&((n as u32 + 50) | 1).to_le_bytes());
        assert!(BinkFile::parse(b).is_err());
    }
}

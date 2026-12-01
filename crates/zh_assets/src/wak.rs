//! `.wak` water track files: the breaking waves placed along a shore
//! (`WaterTracksRenderSystem::loadTracks` and `saveTracks` in
//! `vendor/GeneralsX/Core/GameEngineDevice/Source/W3DDevice/GameClient/Water/W3DWaterTracks.cpp`).
//!
//! A file is one record per track, `Vector2 start`, `Vector2 end` and an `Int`
//! `waveType`, followed by the `Int` track count. The engine reads the count from the
//! last four bytes and then that many records from the start.

use crate::chunk::{Cursor, Read, Truncated};

/// `waveTypeInfo[].m_waveName`, indexed by `waveType` (the last, stationary, has none).
pub const WAVE_TYPE_NAMES: [&str; 6] = [
    "Pond",
    "Ocean",
    "Close Ocean",
    "Close Ocean Double",
    "Radial",
    "",
];

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WaterTrack {
    /// `m_initStartPos`.
    pub start: [f32; 2],
    /// `m_initEndPos`.
    pub end: [f32; 2],
    /// `waveType`: an index of [`WAVE_TYPE_NAMES`] for a valid file.
    pub wave_type: i32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct WaterTracks {
    pub tracks: Vec<WaterTrack>,
    /// Bytes between the last record and the trailing count; the engine never reads them.
    pub unread: usize,
}

/// Reads a `.wak` file. `Truncated` when the count asks for more records than the file holds.
pub fn parse(data: &[u8]) -> Read<WaterTracks> {
    let mut tail = Cursor::new(data.get(data.len().wrapping_sub(4)..).ok_or(Truncated)?);
    let count = tail.i32()?;
    let body = data.len() - 4;
    if count < 0 || (count as usize).checked_mul(20).is_none_or(|n| n > body) {
        return Err(Truncated);
    }
    let mut c = Cursor::new(&data[..body]);
    let mut tracks = Vec::with_capacity(count as usize);
    for _ in 0..count {
        tracks.push(WaterTrack {
            start: c.floats()?,
            end: c.floats()?,
            wave_type: c.i32()?,
        });
    }
    Ok(WaterTracks {
        tracks,
        unread: c.remaining(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn records_then_count() {
        let mut d = Vec::new();
        for t in [[1.0f32, 2.0, 3.0, 4.0], [5.0, 6.0, 7.0, 8.0]] {
            for v in t {
                d.extend_from_slice(&v.to_le_bytes());
            }
            d.extend_from_slice(&1i32.to_le_bytes());
        }
        d.extend_from_slice(&2i32.to_le_bytes());
        let w = parse(&d).unwrap();
        assert_eq!(w.tracks.len(), 2);
        assert_eq!(w.tracks[1].end, [7.0, 8.0]);
        assert_eq!(w.tracks[1].wave_type, 1);
        assert_eq!(w.unread, 0);
        assert!(parse(&d[..d.len() - 5]).is_err());
        assert!(parse(&[]).is_err());
    }
}

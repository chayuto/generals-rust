//! The constant tables of the Bink 1 video coder.
//!
//! The coder needs a handful of large numeric tables: the 16 Huffman codes, the quantisation
//! matrices, the coefficient scan order and the 16 run patterns. They are not part of this
//! repository. The game's own install carries them in `BINKW32.DLL` (the installed retail
//! files are read in place, like every other asset), and [`Tables::from_binkw32`] finds each by
//! its first few values and checks its shape. Only the small tables below are written out.

use crate::huff::Vlc;
use std::path::Path;

/// Run lengths of the long-run symbols (12 to 15) of the block type bundles.
pub const BLOCK_RUN_LENS: [u8; 4] = [4, 8, 12, 32];

/// Run lengths selected by the 4-bit code of the audio coefficient runs.
pub const AUDIO_RUN_LENS: [u8; 16] = [2, 3, 4, 5, 6, 8, 9, 10, 11, 12, 13, 14, 15, 16, 32, 64];

/// The critical band edges of the audio coder, in Hz (the usual 25 band Bark scale).
pub const CRITICAL_FREQS: [u32; 25] = [
    100, 200, 300, 400, 510, 630, 770, 920, 1080, 1270, 1480, 1720, 2000, 2320, 2700, 3150, 3700,
    4400, 5300, 6400, 7700, 9500, 12000, 15500, 24500,
];

/// The tables read from the install.
pub struct Tables {
    pub vlcs: [Vlc; 16],
    /// Intra quantisation, 16 levels of 64 raster positions, 16.16 fixed point.
    pub intra_quant: Vec<[u32; 64]>,
    pub inter_quant: Vec<[u32; 64]>,
    /// Scan index to raster position.
    pub scan: [u8; 64],
    /// The 16 pixel orders of run blocks.
    pub patterns: Vec<[u8; 64]>,
}

fn find(hay: &[u8], needle: &[u8], from: usize) -> Option<usize> {
    if needle.is_empty() || hay.len() < needle.len() {
        return None;
    }
    (from..=hay.len() - needle.len()).find(|&i| &hay[i..i + needle.len()] == needle)
}

fn words(w: &[u32]) -> Vec<u8> {
    w.iter().flat_map(|x| x.to_le_bytes()).collect()
}

fn is_permutation(s: &[u8]) -> bool {
    let mut seen = [false; 64];
    s.len() == 64
        && s.iter()
            .all(|&b| b < 64 && !std::mem::replace(&mut seen[b as usize], true))
}

fn read_quant(dll: &[u8], at: usize) -> Result<Vec<[u32; 64]>, String> {
    let end = at + 16 * 256;
    if end > dll.len() {
        return Err("quantisation table runs past the end of the file".into());
    }
    Ok((0..16)
        .map(|q| {
            std::array::from_fn(|i| {
                let o = at + q * 256 + i * 4;
                u32::from_le_bytes(dll[o..o + 4].try_into().unwrap())
            })
        })
        .collect())
}

impl Tables {
    /// Find the tables in the bytes of `BINKW32.DLL`.
    pub fn from_binkw32(dll: &[u8]) -> Result<Tables, String> {
        // 16 trees of 16 code lengths, anchored on the first three trees
        let mut anchor = vec![4u8; 16];
        anchor.extend([1, 4]);
        anchor.extend([5u8; 14]);
        anchor.extend([2, 2, 4, 4]);
        anchor.extend([5u8; 12]);
        let lens_at = find(dll, &anchor, 0).ok_or("Huffman code lengths not found")?;
        let bits_at = lens_at + 0x108;
        if bits_at + 256 > dll.len() {
            return Err("Huffman codes run past the end of the file".into());
        }
        let vlcs: [Vlc; 16] = std::array::from_fn(|t| {
            Vlc::new(
                &dll[lens_at + 16 * t..lens_at + 16 * t + 16],
                &dll[bits_at + 16 * t..bits_at + 16 * t + 16],
            )
        });

        let intra_at = find(
            dll,
            &words(&[0x10000, 0x16315, 0x14E7B, 0x16577, 0x10000, 0xEEDA]),
            0,
        )
        .ok_or("intra quantisation matrices not found")?;
        let inter_at = find(
            dll,
            &words(&[0x10000, 0x17946, 0x16363, 0x152A7, 0x12000, 0xE248]),
            0,
        )
        .ok_or("inter quantisation matrices not found")?;

        let scan_head = [0u8, 1, 8, 9, 2, 3, 10, 11, 4, 5, 12, 13, 6, 7, 14, 15];
        let mut from = 0;
        let scan_at = loop {
            let at = find(dll, &scan_head, from).ok_or("coefficient scan order not found")?;
            if at + 64 <= dll.len() && is_permutation(&dll[at..at + 64]) {
                break at;
            }
            from = at + 1;
        };
        let mut scan = [0u8; 64];
        scan.copy_from_slice(&dll[scan_at..scan_at + 64]);
        // the run patterns follow the scan order after a short pad
        let pat_at = scan_at + 72;
        if pat_at + 1024 > dll.len() {
            return Err("run patterns run past the end of the file".into());
        }
        let mut patterns = Vec::new();
        for p in 0..16 {
            let s = &dll[pat_at + 64 * p..pat_at + 64 * p + 64];
            if !is_permutation(s) {
                return Err(format!("run pattern {p} is not a permutation"));
            }
            patterns.push(<[u8; 64]>::try_from(s).unwrap());
        }
        Ok(Tables {
            vlcs,
            intra_quant: read_quant(dll, intra_at)?,
            inter_quant: read_quant(dll, inter_at)?,
            scan,
            patterns,
        })
    }

    /// Read `BINKW32.DLL` from the game directory (the name is matched without case).
    pub fn load(game_dir: &Path) -> Result<Tables, String> {
        let entry = std::fs::read_dir(game_dir)
            .map_err(|e| format!("{}: {e}", game_dir.display()))?
            .flatten()
            .find(|e| {
                e.file_name()
                    .to_string_lossy()
                    .eq_ignore_ascii_case("binkw32.dll")
            })
            .ok_or_else(|| format!("no BINKW32.DLL in {}", game_dir.display()))?;
        let bytes = std::fs::read(entry.path()).map_err(|e| e.to_string())?;
        Tables::from_binkw32(&bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_bytes_without_the_tables() {
        assert!(Tables::from_binkw32(&[0u8; 4096]).is_err());
    }

    #[test]
    fn finds_a_needle() {
        assert_eq!(find(&[1, 2, 3, 4, 3, 4], &[3, 4], 3), Some(4));
        assert_eq!(find(&[1, 2], &[1, 2, 3], 0), None);
        assert!(is_permutation(&(0..64).collect::<Vec<u8>>()));
        assert!(!is_permutation(&[0u8; 64]));
    }

    #[test]
    fn tables_load_from_the_install() {
        let Some(dir) = zh_common::install_dirs::retail_data_dir() else {
            return;
        };
        let t = Tables::load(&dir).expect("tables");
        assert_eq!(t.scan[0], 0);
        assert_eq!(t.intra_quant[0][0], 0x10000);
        assert_eq!(t.inter_quant[0][0], 0x10000);
        assert_eq!(t.patterns.len(), 16);
        // the second code length of tree 1 and its code
        assert_eq!(
            t.vlcs[0].decode(&mut crate::bits::BitReader::new(&[0x00])),
            0
        );
    }
}

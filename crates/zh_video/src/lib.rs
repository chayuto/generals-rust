//! `zh_video`: Bink 1 movies (stage 5 of `docs/CLIENT_ARCHITECTURE_PLAN.md`).
//!
//! - [`container`]: the `.bik` header, frame index and the split of a frame into audio packets
//!   and video data.
//! - [`video`]: the video decoder (block bundles, Huffman codes, DCT, motion), frames as planes
//!   and as RGBA.
//! - [`audio`]: the transform based audio decoder, to 16 bit PCM.
//! - [`player`]: the [`player::MoviePlayer`] the game drives: open, play, pause, stop, the frame
//!   for a time, and the PCM that goes with it.
//! - [`bits`], [`huff`], [`idct`], [`tables`]: the building blocks. The large constant tables
//!   come from the installed game's `BINKW32.DLL`, read in place.
//!
//! No dependencies. Written from the public description of the format; floating point is used
//! freely (this is client code, not the lockstep simulation).

pub mod audio;
pub mod bits;
pub mod container;
pub mod huff;
pub mod idct;
pub mod player;
pub mod tables;
pub mod video;

pub use container::BinkFile;
pub use player::MoviePlayer;
pub use tables::Tables;

/// The installed game directory for tests that read retail files: `CNC_GENERALS_ZH_PATH`, or
/// `~/Games/generalszh`. `None` when it is not there (the retail tests then skip).
pub fn retail_dir() -> Option<std::path::PathBuf> {
    let dir = std::env::var_os("CNC_GENERALS_ZH_PATH")
        .map(std::path::PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| std::path::Path::new(&h).join("Games/generalszh")))?;
    dir.join("Data").is_dir().then_some(dir)
}

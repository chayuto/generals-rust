//! Game sound (stage 5 of `docs/CLIENT_ARCHITECTURE_PLAN.md`).
//!
//! * [`event`]: `AudioEventRTS`, one request to play a named event, and the choices made for it.
//! * [`manager`]: `AudioManager`, which requests play (the limits, the priorities, the player
//!   filters, the distance and the pan, the category volumes, the loops, the delay).
//! * [`decode`]: WAV (PCM and IMA ADPCM) and MP3 to samples, through `symphonia`.
//! * [`library`]: where the files come from and the cache of decoded buffers.
//! * [`mixer`]: the voices, summed into one stereo buffer.
//! * [`output`]: the `cpal` stream the mixer plays on, or a null output that mixes and discards.
//! * [`eva`] and [`music`]: the EVA announcer's queue (`Eva.cpp`) and the music playlist.
//!
//! This crate is presentation. It reads nothing of the simulation but what the app hands it (the
//! positions of objects, the relation of the owning player), writes nothing back, and uses the
//! audio random stream. Floating point is used freely here.

pub mod decode;
pub mod eva;
pub mod event;
pub mod library;
pub mod manager;
pub mod mixer;
pub mod music;
pub mod output;

pub use event::{AudioEventRTS, AudioHandle, Owner, Relation};
pub use manager::{Affect, AudioManager, AudioStats, SharedMixer};
pub use output::AudioOutput;

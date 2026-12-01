//! The lockstep CRC check: `GameLogic::onLogicCrc` and the validation at the end of
//! `GameLogic::processCommandList` (`GameLogicDispatch.cpp`, `GameLogic.cpp`).
//!
//! The CRC is not a network command of its own. Every `crcInterval` frames each player's game
//! logic puts a `MSG_LOGIC_CRC` game message, carrying `GameLogic::getCRC()`, in the command
//! list; it travels as an ordinary game command and every peer executes all of them on the same
//! frame. When the list for a frame holds the local player's CRC, the CRCs of all the connected
//! players in it must be there and equal. This module is that comparison, on the data the
//! network layer hands over.

/// The outcome of checking one frame's command list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CrcCheck {
    /// The frame holds no CRC of the local player, or a mismatch was already seen.
    NotChecked,
    /// All connected players' CRCs are there and equal.
    Match,
    /// A connected player's CRC is missing from the frame ("Not enough CRCs").
    Missing,
    /// Two connected players' CRCs differ.
    Mismatch,
}

/// `Network::m_sawCRCMismatch` and the per-frame check.
#[derive(Debug, Clone, Default)]
pub struct CrcValidator {
    saw_mismatch: bool,
    mismatch_frame: Option<u32>,
}

impl CrcValidator {
    pub fn new() -> CrcValidator {
        CrcValidator::default()
    }

    /// `Network::sawCRCMismatch`.
    pub fn saw_mismatch(&self) -> bool {
        self.saw_mismatch
    }

    /// The game frame at which the mismatch was found.
    pub fn mismatch_frame(&self) -> Option<u32> {
        self.mismatch_frame
    }

    /// `processCommandList`'s validation. `crcs` are the `(slot, crc)` of the `MSG_LOGIC_CRC`
    /// messages in the frame's command list (a repeated slot keeps its last, as the reference's
    /// map does); `connected` is `Network::isPlayerConnected`. A CRC of a player that is not
    /// connected is ignored (`onLogicCrc` drops it).
    pub fn check_frame(
        &mut self,
        game_frame: u32,
        local_slot: i32,
        crcs: &[(i32, u32)],
        connected: &dyn Fn(i32) -> bool,
    ) -> CrcCheck {
        // `m_cachedCRCs`: a map by player.
        let mut cached: Vec<(i32, u32)> = Vec::new();
        let mut local_present = false;
        for &(slot, crc) in crcs {
            if !connected(slot) {
                continue;
            }
            if slot == local_slot {
                local_present = true;
            }
            match cached.iter_mut().find(|(s, _)| *s == slot) {
                Some(e) => e.1 = crc,
                None => cached.push((slot, crc)),
            }
        }
        cached.sort_by_key(|&(s, _)| s);
        if !local_present || self.saw_mismatch {
            return CrcCheck::NotChecked;
        }
        let num_players = (0..8).filter(|&i| connected(i)).count();
        let result = if cached.len() < num_players {
            CrcCheck::Missing
        } else {
            let reference = cached[0].1;
            if cached.iter().any(|&(_, c)| c != reference) {
                CrcCheck::Mismatch
            } else {
                CrcCheck::Match
            }
        };
        if matches!(result, CrcCheck::Missing | CrcCheck::Mismatch) {
            self.saw_mismatch = true;
            self.mismatch_frame = Some(game_frame);
        }
        result
    }
}

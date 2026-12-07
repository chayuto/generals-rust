//! The saved-game file and the blocks `GameState` itself writes (`GameState.cpp`,
//! packet `PKT-007`, `packets/phase2/PKT-007_GameState.md`; golden test
//! `crates/zh_logic/tests/world/golden_save_game.rs`).
//!
//! A file is a run of blocks, each an ascii token, a 32-bit size and the payload,
//! closed by the token `SG_EOF`. The order is the order `GameState::init` registers
//! its `SNAPSHOT_SAVELOAD` snapshots. `CampaignManager::xfer`, one of the two blocks
//! of a mission save, is here too. Reading back covers the framing only.

use super::{Snapshot, Xfer, XferError, XferLoad, XferSave};
use crate::types::{Bool, Int, UnsignedShort, FALSE};

/// `SAVE_FILE_EOF`.
pub const SAVE_FILE_EOF: &str = "SG_EOF";

/// The `SNAPSHOT_SAVELOAD` block list, in file order. A subsystem that does not
/// exist is not registered: the headless engine has no particle system, terrain
/// visual or ghost object manager and writes the other fourteen.
pub const SAVE_LOAD_BLOCKS: [&str; 17] = [
    "CHUNK_GameState",
    "CHUNK_Campaign",
    "CHUNK_GameStateMap",
    "CHUNK_TerrainLogic",
    "CHUNK_TeamFactory",
    "CHUNK_Players",
    "CHUNK_GameLogic",
    "CHUNK_Radar",
    "CHUNK_ScriptEngine",
    "CHUNK_SidesList",
    "CHUNK_TacticalView",
    "CHUNK_GameClient",
    "CHUNK_InGameUI",
    "CHUNK_Partition",
    "CHUNK_ParticleSystem",
    "CHUNK_TerrainVisual",
    "CHUNK_GhostObject",
];

/// `SaveFileType`. A mission save keeps only the first two blocks.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum SaveFileType {
    #[default]
    Normal = 0,
    Mission = 1,
}

impl SaveFileType {
    /// Whether `GameState::xferSaveData` writes the block.
    pub fn writes(self, block: &str) -> bool {
        self == Self::Normal
            || block.eq_ignore_ascii_case("CHUNK_GameState")
            || block.eq_ignore_ascii_case("CHUNK_Campaign")
    }
}

/// `SaveDate`. The reference reads the wall clock while saving; here the caller
/// supplies it, so the simulation has no clock.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SaveDate {
    pub year: UnsignedShort,
    pub month: UnsignedShort,
    pub day: UnsignedShort,
    pub day_of_week: UnsignedShort,
    pub hour: UnsignedShort,
    pub minute: UnsignedShort,
    pub second: UnsignedShort,
    pub milliseconds: UnsignedShort,
}

/// `SaveGameInfo`, as far as `GameState::xfer` stores it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SaveGameInfo {
    pub save_file_type: SaveFileType,
    /// The campaign's current map in a mission save, else empty.
    pub mission_map_name: String,
    pub date: SaveDate,
    pub description: Vec<u16>,
    /// The map's `mapName` from its world dict, or the map file's leaf name.
    pub map_label: String,
    /// The current campaign's name, empty without one.
    pub campaign_side: String,
    /// `CampaignManager::INVALID_MISSION_NUMBER` without a campaign.
    pub mission_number: Int,
}

impl Default for SaveGameInfo {
    fn default() -> Self {
        Self {
            save_file_type: SaveFileType::Normal,
            mission_map_name: String::new(),
            date: SaveDate::default(),
            description: Vec::new(),
            map_label: String::new(),
            campaign_side: String::new(),
            mission_number: -1,
        }
    }
}

impl Snapshot for SaveGameInfo {
    fn crc(&self, _xfer: &mut dyn Xfer) {}

    /// `GameState::xfer`, version 2.
    fn xfer(&mut self, xfer: &mut dyn Xfer) -> Result<(), XferError> {
        let mut version = 2;
        xfer.xfer_version(&mut version, 2)?;
        if version >= 2 {
            let mut kind = (self.save_file_type as i32).to_le_bytes();
            xfer.xfer_user(&mut kind)?;
            self.save_file_type = match i32::from_le_bytes(kind) {
                0 => SaveFileType::Normal,
                1 => SaveFileType::Mission,
                _ => return Err(XferError::InvalidData),
            };
            xfer.xfer_ascii_string(&mut self.mission_map_name)?;
        }
        let date = &mut self.date;
        for field in [
            &mut date.year,
            &mut date.month,
            &mut date.day,
            &mut date.day_of_week,
            &mut date.hour,
            &mut date.minute,
            &mut date.second,
            &mut date.milliseconds,
        ] {
            xfer.xfer_unsigned_short(field)?;
        }
        xfer.xfer_unicode_string(&mut self.description)?;
        xfer.xfer_ascii_string(&mut self.map_label)?;
        xfer.xfer_ascii_string(&mut self.campaign_side)?;
        xfer.xfer_int(&mut self.mission_number)
    }
}

/// What `CampaignManager::xfer` stores. The defaults are a game outside a campaign
/// at normal difficulty.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CampaignState {
    pub campaign: String,
    pub mission: String,
    pub rank_points: Int,
    /// `GameDifficulty`.
    pub difficulty: Int,
    pub is_challenge: Bool,
    /// `TheChallengeGenerals->getCurrentPlayerTemplateNum()`.
    pub challenge_template: Int,
}

impl Default for CampaignState {
    fn default() -> Self {
        Self {
            campaign: String::new(),
            mission: String::new(),
            rank_points: 0,
            difficulty: 1,
            is_challenge: FALSE,
            challenge_template: 0,
        }
    }
}

impl Snapshot for CampaignState {
    fn crc(&self, _xfer: &mut dyn Xfer) {}

    /// `CampaignManager::xfer`, version 5. A challenge campaign also stores its
    /// `SkirmishGameInfo`, which has no port: that is an error.
    fn xfer(&mut self, xfer: &mut dyn Xfer) -> Result<(), XferError> {
        let mut version = 5;
        xfer.xfer_version(&mut version, 5)?;
        xfer.xfer_ascii_string(&mut self.campaign)?;
        xfer.xfer_ascii_string(&mut self.mission)?;
        if version >= 2 {
            xfer.xfer_int(&mut self.rank_points)?;
        }
        if version >= 3 {
            xfer.xfer_int(&mut self.difficulty)?;
        }
        if version >= 4 {
            xfer.xfer_bool(&mut self.is_challenge)?;
            if self.is_challenge != FALSE {
                return Err(XferError::InvalidData);
            }
        }
        if version >= 5 {
            xfer.xfer_int(&mut self.challenge_template)?;
        }
        Ok(())
    }
}

/// `GameState::xferSaveData` in `XFER_SAVE`, one block at a time.
#[derive(Debug, Default)]
pub struct SaveWriter {
    xfer: XferSave,
}

impl SaveWriter {
    pub fn new() -> Self {
        Self::default()
    }

    /// A file as a macOS or Linux engine writes it, with a four-byte `WideChar`.
    pub fn with_wide_chars_32() -> Self {
        Self {
            xfer: XferSave::with_wide_chars_32(),
        }
    }

    /// Writes one block. `payload` transfers what the block's snapshot would.
    pub fn block(
        &mut self,
        token: &str,
        payload: impl FnOnce(&mut dyn Xfer) -> Result<(), XferError>,
    ) -> Result<(), XferError> {
        self.xfer.xfer_ascii_string(&mut token.to_owned())?;
        self.xfer.begin_block()?;
        payload(&mut self.xfer)?;
        self.xfer.end_block()
    }

    /// Closes the file with `SG_EOF`.
    pub fn finish(mut self) -> Result<Vec<u8>, XferError> {
        self.xfer.xfer_ascii_string(&mut SAVE_FILE_EOF.to_owned())?;
        Ok(self.xfer.into_bytes())
    }
}

/// The blocks of a saved game, `(token, payload)`, up to `SG_EOF`.
pub fn read_blocks(data: &[u8]) -> Result<Vec<(String, &[u8])>, XferError> {
    let mut load = XferLoad::new(data);
    let mut blocks = Vec::new();
    loop {
        let mut token = String::new();
        load.xfer_ascii_string(&mut token)?;
        if token.eq_ignore_ascii_case(SAVE_FILE_EOF) {
            return Ok(blocks);
        }
        let size = load.begin_block()?;
        let start = load.position();
        load.skip(size)?;
        blocks.push((token, &data[start..load.position()]));
    }
}

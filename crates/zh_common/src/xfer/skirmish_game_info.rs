//! `SkirmishGameInfo::xfer` (`Core/GameEngine/Source/GameNetwork/GameInfo.cpp`), the lobby a
//! skirmish game was started from, which `GameStateMap::xfer` writes at the end of a skirmish
//! game's `CHUNK_GameStateMap` (packet `PKT-008`, `packets/phase2/PKT-008_GameStateMap.md`;
//! golden test `crates/zh_common/tests/golden_skirmish_game_info.rs`, vectors from
//! `tests/cpp_harness/gen_skirmish_game_info.cpp`).
//!
//! The starting cash is a `Money` snapshot, written here from its fields: `zh_common` does not
//! see `zh_logic::economy::Money`. Loading keeps what `GameSlot::setState` and the setters do
//! to a slot ([`SkirmishGameInfo::load`]), except the name of a slot that is not a human's,
//! which the reference replaces with its localized label (`GUI:Open`, `GUI:EasyAI` and the
//! others) and which is kept as read here: the caller has the game text.

use super::game_state_map::{portable_map_path, MapDirs};
use super::{Xfer, XferError, XferVersion};
use crate::io::recorder::{slot_state, GameOptions, ReplaySlot, MAX_SLOTS};
use crate::types::{Bool, Int, UnsignedInt, UnsignedShort, FALSE, TRUE};

/// `PLAYERTEMPLATE_MIN` (`PLAYERTEMPLATE_OBSERVER`): a template at or below it has no
/// start position (`GameSlot::setPlayerTemplate`).
pub const PLAYERTEMPLATE_MIN: Int = -2;

/// `Money::m_incomeBuckets`.
pub const INCOME_BUCKETS: usize = 60;

/// One `GameSlot` as the info saves it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SavedSlot {
    /// `SlotState` ([`slot_state`]).
    pub state: Int,
    pub name: Vec<u16>,
    pub accepted: Bool,
    pub muted: Bool,
    pub color: Int,
    pub start_pos: Int,
    pub player_template: Int,
    pub team_number: Int,
    /// `saveOriginalSetup`: the choices before the game rolled the random ones.
    pub orig_color: Int,
    pub orig_start_pos: Int,
    pub orig_player_template: Int,
}

impl Default for SavedSlot {
    /// `GameSlot::reset`, the slot of a fresh info (`clearSlotList` accepts it, and the
    /// `reset` after it takes that back).
    fn default() -> Self {
        Self {
            state: slot_state::CLOSED,
            name: Vec::new(),
            accepted: FALSE,
            muted: FALSE,
            color: -1,
            start_pos: -1,
            player_template: -1,
            team_number: -1,
            orig_color: -1,
            orig_start_pos: -1,
            orig_player_template: -1,
        }
    }
}

impl SavedSlot {
    fn is_ai(state: Int) -> bool {
        (slot_state::EASY_AI..=slot_state::BRUTAL_AI).contains(&state)
    }

    /// What `SkirmishGameInfo::xfer` does to a slot of a fresh info on load: `mute`, then
    /// `setState` (which resets a human's slot, mute included), `setAccept`, the original
    /// setup and the current one through the setters.
    fn loaded(&mut self, read: SavedSlot) {
        self.muted = read.muted;
        if !(Self::is_ai(self.state) && Self::is_ai(read.state)) {
            self.color = -1;
            self.start_pos = -1;
            self.player_template = -1;
            self.team_number = -1;
        }
        if read.state == slot_state::PLAYER {
            // `GameSlot::reset`.
            *self = SavedSlot::default();
        } else {
            self.accepted = TRUE;
        }
        self.state = read.state;
        self.name = read.name;
        if read.accepted != FALSE {
            self.accepted = TRUE;
        }
        self.set_player_template(read.orig_player_template);
        self.start_pos = read.orig_start_pos;
        self.color = read.orig_color;
        self.orig_player_template = self.player_template;
        self.orig_start_pos = self.start_pos;
        self.orig_color = self.color;
        self.team_number = read.team_number;
        self.color = read.color;
        self.start_pos = read.start_pos;
        self.set_player_template(read.player_template);
    }

    /// `GameSlot::setPlayerTemplate`.
    fn set_player_template(&mut self, template: Int) {
        self.player_template = template;
        if template <= PLAYERTEMPLATE_MIN {
            self.start_pos = -1;
        }
    }
}

/// `GameInfo::m_startingCash`, a `Money`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StartingCash {
    pub money: UnsignedInt,
    pub income_buckets: [UnsignedInt; INCOME_BUCKETS],
    pub current_bucket: UnsignedInt,
}

impl StartingCash {
    /// `Money::setStartingCash`.
    pub fn new(money: UnsignedInt) -> Self {
        Self {
            money,
            income_buckets: [0; INCOME_BUCKETS],
            current_bucket: 0,
        }
    }

    /// `Money::xfer`: version 2, or 1 under `retail-xfer-save`.
    fn xfer(&mut self, xfer: &mut dyn Xfer) -> Result<(), XferError> {
        let current: XferVersion = if cfg!(feature = "retail-xfer-save") {
            1
        } else {
            2
        };
        let mut version = current;
        xfer.xfer_version(&mut version, current)?;
        xfer.xfer_unsigned_int(&mut self.money)?;
        if version <= 1 {
            *self = Self::new(self.money);
            return Ok(());
        }
        let mut raw = [0u8; INCOME_BUCKETS * 4];
        for (chunk, value) in raw.chunks_exact_mut(4).zip(&self.income_buckets) {
            chunk.copy_from_slice(&value.to_le_bytes());
        }
        xfer.xfer_user(&mut raw)?;
        for (value, chunk) in self.income_buckets.iter_mut().zip(raw.chunks_exact(4)) {
            *value = UnsignedInt::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
        }
        xfer.xfer_unsigned_int(&mut self.current_bucket)
    }
}

/// `SkirmishGameInfo`: the `GameInfo` fields its `xfer` writes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkirmishGameInfo {
    pub preorder_mask: Int,
    pub crc_interval: Int,
    pub in_game: Bool,
    pub in_progress: Bool,
    pub surrendered: Bool,
    pub game_id: Int,
    pub slots: [SavedSlot; MAX_SLOTS],
    pub local_ip: UnsignedInt,
    /// `m_mapName`. A save writes its portable form (`Xfer::xferMapName`); a load gives the
    /// portable form as read, which `portableMapPathToRealMapPath` would turn back.
    pub map_name: String,
    pub map_crc: UnsignedInt,
    pub map_size: UnsignedInt,
    pub map_mask: Int,
    pub seed: Int,
    pub superweapon_restriction: UnsignedShort,
    pub starting_cash: StartingCash,
}

impl SkirmishGameInfo {
    /// `init`, `clearSlotList` and `reset`, as `GameStateMap::xfer` makes one to load into:
    /// `NET_CRC_INTERVAL`, `"NOMAP"`, and the seed and starting cash the caller gives for
    /// `GetTickCount()` and `TheGlobalData->m_defaultStartingCash`.
    pub fn fresh(seed: Int, default_starting_cash: UnsignedInt) -> Self {
        Self {
            preorder_mask: 0,
            crc_interval: 100,
            in_game: FALSE,
            in_progress: FALSE,
            surrendered: FALSE,
            game_id: 0,
            slots: std::array::from_fn(|_| SavedSlot::default()),
            local_ip: 0,
            map_name: "NOMAP".to_owned(),
            map_crc: 0,
            map_size: 0,
            map_mask: 0,
            seed,
            superweapon_restriction: 0,
            starting_cash: StartingCash::new(default_starting_cash),
        }
    }

    /// The info of a game started from `options`: the lobby has entered the game and started
    /// it (`enterGame`, `startGame(0)`), and every slot nobody holds is a new closed one
    /// (`closeOpenSlots`). Each slot holds its choices as the options give them, a random
    /// faction or start position (`-1`) included, as both the current and the original setup:
    /// the reference saves what `startNewGame` rolled, with the choices as the original
    /// setup, and a game started again from these options rolls the same from the same seed.
    /// The preorder mask and the local address are 0, as in an offline game: only an online
    /// account marks a preorder (`didPlayerPreorder`), and `startNewGame` reads the address
    /// in commented-out code only. A slot that is not a human's keeps the name the options
    /// give it; the reference's label for it is game text, which the lobby screen shows.
    pub fn from_options(options: &GameOptions) -> Self {
        let mut info = Self::fresh(options.seed, options.starting_cash);
        info.in_game = TRUE;
        info.in_progress = TRUE;
        info.crc_interval = options.crc_interval;
        for (slot, from) in info.slots.iter_mut().zip(&options.slots) {
            *slot = SavedSlot {
                accepted: TRUE,
                ..SavedSlot::default()
            };
            if !(from.is_human() || from.is_ai()) {
                continue;
            }
            slot.state = from.state;
            slot.name = from
                .name
                .iter()
                .map(|&c| u16::try_from(c).unwrap_or(u16::from(b'?')))
                .collect();
            slot.accepted = Bool::from(from.accepted);
            slot.color = from.color;
            slot.start_pos = from.start_pos;
            slot.player_template = from.player_template;
            slot.team_number = from.team_number;
            slot.orig_color = from.color;
            slot.orig_start_pos = from.start_pos;
            slot.orig_player_template = from.player_template;
        }
        info.map_name = String::from_utf8_lossy(&options.map).into_owned();
        info.map_crc = options.map_crc;
        info.map_size = options.map_size;
        info.map_mask = options.map_contents_mask;
        info.superweapon_restriction = options.superweapon_restriction;
        info
    }

    /// The options to start the game of a loaded info again, as `GameLogic::startNewGame`
    /// reads `TheSkirmishGameInfo`: the map is its portable name, which the map lookup takes.
    pub fn to_options(&self) -> GameOptions {
        let mut options = GameOptions {
            map: self.map_name.clone().into_bytes(),
            map_crc: self.map_crc,
            map_size: self.map_size,
            map_contents_mask: self.map_mask,
            seed: self.seed,
            crc_interval: self.crc_interval,
            superweapon_restriction: self.superweapon_restriction,
            starting_cash: self.starting_cash.money,
            ..GameOptions::default()
        };
        for (to, slot) in options.slots.iter_mut().zip(&self.slots) {
            *to = ReplaySlot {
                state: slot.state,
                accepted: slot.accepted != FALSE,
                color: slot.color,
                start_pos: slot.start_pos,
                player_template: slot.player_template,
                team_number: slot.team_number,
                name: slot.name.iter().map(|&c| u32::from(c)).collect(),
                ..ReplaySlot::default()
            };
        }
        options
    }

    /// Version 4.
    pub fn save(&self, xfer: &mut dyn Xfer, dirs: MapDirs<'_>) -> Result<(), XferError> {
        let mut info = self.clone();
        info.map_name = portable_map_path(&self.map_name, dirs);
        info.xfer(xfer, None)
    }

    /// Version 4 (2 and 3 read too), into `into`: a fresh info ([`Self::fresh`]), as the
    /// reference loads into the one it makes or the one it has.
    pub fn load(xfer: &mut dyn Xfer, into: &mut Self) -> Result<(), XferError> {
        let mut read = into.clone();
        read.xfer(xfer, Some(into))
    }

    /// `SkirmishGameInfo::xfer`. On load `slots_of` is the info loaded into, whose slots
    /// take the read values through the setters; `self` is then that info.
    fn xfer(&mut self, xfer: &mut dyn Xfer, slots_of: Option<&mut Self>) -> Result<(), XferError> {
        let mut version: XferVersion = 4;
        xfer.xfer_version(&mut version, 4)?;
        xfer.xfer_int(&mut self.preorder_mask)?;
        xfer.xfer_int(&mut self.crc_interval)?;
        xfer.xfer_bool(&mut self.in_game)?;
        xfer.xfer_bool(&mut self.in_progress)?;
        xfer.xfer_bool(&mut self.surrendered)?;
        xfer.xfer_int(&mut self.game_id)?;
        let mut count = MAX_SLOTS as Int;
        xfer.xfer_int(&mut count)?;
        // `DEBUG_ASSERTCRASH` only: the loop runs over `MAX_SLOTS` whatever was read.
        for index in 0..MAX_SLOTS {
            let slot = &mut self.slots[index];
            xfer.xfer_int(&mut slot.state)?;
            if version >= 2 {
                xfer.xfer_unicode_string(&mut slot.name)?;
            }
            xfer.xfer_bool(&mut slot.accepted)?;
            xfer.xfer_bool(&mut slot.muted)?;
            xfer.xfer_int(&mut slot.color)?;
            xfer.xfer_int(&mut slot.start_pos)?;
            xfer.xfer_int(&mut slot.player_template)?;
            xfer.xfer_int(&mut slot.team_number)?;
            xfer.xfer_int(&mut slot.orig_color)?;
            xfer.xfer_int(&mut slot.orig_start_pos)?;
            xfer.xfer_int(&mut slot.orig_player_template)?;
        }
        xfer.xfer_unsigned_int(&mut self.local_ip)?;
        xfer.xfer_ascii_string(&mut self.map_name)?;
        xfer.xfer_unsigned_int(&mut self.map_crc)?;
        xfer.xfer_unsigned_int(&mut self.map_size)?;
        xfer.xfer_int(&mut self.map_mask)?;
        xfer.xfer_int(&mut self.seed)?;
        if version >= 3 {
            xfer.xfer_unsigned_short(&mut self.superweapon_restriction)?;
            if version == 3 {
                let mut obsolete: Bool = FALSE;
                xfer.xfer_bool(&mut obsolete)?;
            }
            self.starting_cash.xfer(xfer)?;
        }
        if let Some(into) = slots_of {
            let default_cash = into.starting_cash.money;
            let mut slots = std::mem::replace(
                &mut into.slots,
                std::array::from_fn(|_| SavedSlot::default()),
            );
            for (slot, read) in slots.iter_mut().zip(self.slots.iter()) {
                slot.loaded(read.clone());
            }
            *into = Self {
                slots,
                ..self.clone()
            };
            if version < 3 {
                into.superweapon_restriction = 0;
                into.starting_cash = StartingCash::new(default_cash);
            }
        }
        Ok(())
    }
}

//! `GameInfo`, `GameSlot` and `LANGameInfo` (`GameInfo.cpp`, `LANGameInfo.cpp`).
//!
//! The options string, the part of `GameInfo` that goes over the wire and into the replay
//! header, is not written again here: [`GameOptions`] in `zh_common::io::recorder` already
//! parses it (`ParseAsciiStringToGameInfo`) and writes it (`GameInfoToAsciiString`). A
//! [`LanGameInfo`] holds one of those plus what the lobby adds to it: the game name, the time the
//! host was last heard and, per slot, the login and machine names.
//!
//! Reference: `Core/GameEngine/Source/GameNetwork/{GameInfo,LANGameInfo}.cpp`.

use zh_common::io::recorder::{slot_state, GameOptions, ReplayRules, ReplaySlot, MAX_SLOTS};

/// A wide string, as the reference's `UnicodeString` holds it.
pub type WStr = Vec<u32>;

/// `m_lanMaxOptionsLength`: the room a `LANMessage` leaves for an options string.
pub const LAN_MAX_OPTIONS_LENGTH: usize = 400;
/// `g_lanPlayerNameLength`.
pub const LAN_PLAYER_NAME_LENGTH: usize = 12;
/// `g_lanGameNameLength`.
pub const LAN_GAME_NAME_LENGTH: usize = 16;
/// `g_lanMaxChatLength`.
pub const LAN_MAX_CHAT_LENGTH: usize = 100;
/// `NETWORK_BASE_PORT_NUMBER`: the port every LAN slot plays on.
pub const NETWORK_BASE_PORT_NUMBER: u16 = 8088;
/// `PLAYERTEMPLATE_OBSERVER`.
pub const PLAYERTEMPLATE_OBSERVER: i32 = -2;

/// `LANInterfaceDevice::isLocalHostAddress`: the loopback network.
pub fn is_local_host_address(ip: u32) -> bool {
    ip >> 24 == 127
}

/// What `TheMapCache->findMap` knows about a map.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct MapMeta {
    pub crc: u32,
    pub size: u32,
    pub num_players: i32,
    pub is_official: bool,
    /// `isMapPathMatching(...) && doesFileExist(m_fileName)`: the map file is on this machine.
    pub available: bool,
    pub display_name: WStr,
}

/// The game data the lobby needs besides the options string rules.
pub trait LanRules: ReplayRules {
    /// `TheMapCache->findMap`.
    fn find_map(&self, _map: &[u8]) -> Option<MapMeta> {
        None
    }
    /// The files `GameInfo::setMap` looks for next to a map: bit 0 the map, 1 the preview, and so
    /// on. Only asked of the host of a game.
    fn map_contents_mask(&self, map: &[u8]) -> i32 {
        if self.find_map(map).is_some() {
            1
        } else {
            0
        }
    }
}

/// What `LANGameSlot` keeps next to a `GameSlot`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SlotExtra {
    pub login: Vec<u8>,
    pub host: Vec<u8>,
    pub serial: Vec<u8>,
    pub last_heard: u32,
}

/// `GameSlot::unAccept`.
pub fn un_accept(slot: &mut ReplaySlot) {
    if slot.is_human() {
        slot.accepted = false;
    }
}

/// `GameSlot::setMapAvailability`.
pub fn set_map_availability(slot: &mut ReplaySlot, has_map: bool) {
    if slot.is_human() {
        slot.has_map = has_map;
    }
}

/// `GameSlot::setPlayerTemplate`: an observer has no start position.
pub fn set_player_template(slot: &mut ReplaySlot, template: i32) {
    slot.player_template = template;
    if template <= PLAYERTEMPLATE_OBSERVER {
        slot.start_pos = -1;
    }
}

/// A fresh slot in `state`, the way the host makes one with `GameSlot::setState`.
pub fn new_slot(state: i32, name: WStr, ip: u32) -> ReplaySlot {
    let mut s = ReplaySlot::default();
    s.set_state(state, name, ip);
    s
}

/// Who the local machine is, for the tests that need `TheLAN`.
#[derive(Debug, Clone, Default)]
pub struct LocalWho {
    pub ip: u32,
    pub name: WStr,
}

/// `LANGameSlot::isLocalPlayer`.
pub fn is_local_player(slot: &ReplaySlot, who: &LocalWho) -> bool {
    if !slot.is_human() {
        return false;
    }
    if who.ip == slot.ip {
        return true;
    }
    !who.name.is_empty() && who.name == slot.name && is_local_host_address(slot.ip)
}

/// `LANGameInfo` (with the `GameInfo` under it).
#[derive(Debug, Clone)]
pub struct LanGameInfo {
    pub opts: GameOptions,
    pub extras: [SlotExtra; MAX_SLOTS],
    pub name: WStr,
    pub last_heard: u32,
    pub is_direct_connect: bool,
    pub in_game: bool,
    pub in_progress: bool,
    pub game_id: i32,
}

impl LanGameInfo {
    /// `LANGameInfo::LANGameInfo` and `GameInfo::reset`: a closed table on `NOMAP`.
    pub fn new(rules: &dyn ReplayRules, seed: i32) -> Self {
        let mut info = LanGameInfo {
            opts: GameOptions::default(),
            extras: Default::default(),
            name: Vec::new(),
            last_heard: 0,
            is_direct_connect: false,
            in_game: false,
            in_progress: false,
            game_id: 0,
        };
        info.reset(rules, seed);
        info
    }

    /// `GameInfo::reset`.
    pub fn reset(&mut self, rules: &dyn ReplayRules, seed: i32) {
        let o = &mut self.opts;
        o.crc_interval = zh_common::io::recorder::REPLAY_CRC_INTERVAL;
        o.map = b"NOMAP".to_vec();
        o.map_contents_mask = 0;
        o.seed = seed;
        o.use_stats = 1;
        o.old_factions_only = false;
        o.map_crc = 0;
        o.map_size = 0;
        o.superweapon_restriction = 0;
        o.starting_cash = rules.default_starting_cash();
        for s in o.slots.iter_mut() {
            *s = ReplaySlot::default();
        }
        self.in_game = false;
        self.in_progress = false;
        self.game_id = 0;
    }

    /// `GameInfo::enterGame`.
    pub fn enter_game(&mut self, rules: &dyn ReplayRules, seed: i32) {
        self.reset(rules, seed);
        self.in_game = true;
        self.in_progress = false;
    }

    /// `LANGameInfo::setSlot`: slot 0 is always accepted and has the map.
    pub fn set_slot(&mut self, index: usize, slot: ReplaySlot) {
        if index >= MAX_SLOTS {
            return;
        }
        self.opts.slots[index] = slot;
        if index == 0 {
            self.opts.slots[0].accepted = true;
            self.opts.slots[0].has_map = true;
        }
    }

    pub fn slot(&self, index: usize) -> Option<&ReplaySlot> {
        self.opts.slots.get(index)
    }

    pub fn slot_mut(&mut self, index: usize) -> Option<&mut ReplaySlot> {
        self.opts.slots.get_mut(index)
    }

    /// `GameInfo::getNumPlayers`.
    pub fn num_players(&self) -> i32 {
        self.opts
            .slots
            .iter()
            .filter(|s| s.is_human() || s.is_ai())
            .count() as i32
    }

    /// `LANGameInfo::getLocalSlotNum`.
    pub fn local_slot_num(&self, who: &LocalWho) -> i32 {
        if !self.in_game {
            return -1;
        }
        self.opts
            .slots
            .iter()
            .position(|s| is_local_player(s, who))
            .map_or(-1, |i| i as i32)
    }

    /// `LANGameInfo::getSlotNum`: by name, case-insensitively.
    pub fn slot_num_by_name(&self, name: &WStr) -> i32 {
        if !self.in_game {
            return -1;
        }
        self.opts
            .slots
            .iter()
            .position(|s| s.is_human() && eq_no_case(&s.name, name))
            .map_or(-1, |i| i as i32)
    }

    /// `LANGameInfo::amIHost`.
    pub fn am_i_host(&self, who: &LocalWho) -> bool {
        self.in_game && is_local_player(&self.opts.slots[0], who)
    }

    /// `LANGameInfo::getIP`.
    pub fn ip(&self, index: usize) -> u32 {
        self.opts.slots.get(index).map_or(0, |s| s.ip)
    }

    /// `LANGameInfo::getHostIP`.
    pub fn host_ip(&self) -> u32 {
        if self.opts.slots[0].is_human() {
            self.opts.slots[0].ip
        } else {
            0
        }
    }

    /// `LANGameInfo::getPlayerName`.
    pub fn player_name(&self, index: usize) -> WStr {
        self.opts
            .slots
            .get(index)
            .map_or(Vec::new(), |s| s.name.clone())
    }

    /// `LANGameInfo::getPlayerLastHeard`.
    pub fn player_last_heard(&self, index: usize) -> u32 {
        if self.opts.slots[index].is_human() {
            self.extras[index].last_heard
        } else {
            0
        }
    }

    /// `LANGameInfo::setPlayerLastHeard`.
    pub fn set_player_last_heard(&mut self, index: usize, t: u32) {
        if self.opts.slots[index].is_human() {
            self.extras[index].last_heard = t;
        }
    }

    /// `GameInfo::isColorTaken`.
    pub fn is_color_taken(&self, color: i32, ignore: Option<usize>) -> bool {
        self.opts
            .slots
            .iter()
            .enumerate()
            .any(|(i, s)| s.color == color && Some(i) != ignore)
    }

    /// `GameInfo::isStartPositionTaken`.
    pub fn is_start_position_taken(&self, pos: i32, ignore: Option<usize>) -> bool {
        self.opts
            .slots
            .iter()
            .enumerate()
            .any(|(i, s)| s.start_pos == pos && Some(i) != ignore)
    }

    /// `LANGameInfo::resetAccepted` without the `TheLAN` calls the caller makes.
    pub fn un_accept_all(&mut self) {
        for s in self.opts.slots.iter_mut() {
            un_accept(s);
        }
    }

    /// `GameInfo::closeOpenSlots`.
    pub fn close_open_slots(&mut self) {
        for i in 0..MAX_SLOTS {
            let s = &self.opts.slots[i];
            if !(s.is_human() || s.is_ai()) {
                self.set_slot(i, new_slot(slot_state::CLOSED, Vec::new(), 0));
            }
        }
    }

    /// `GameInfo::adjustSlotsForMap`: open as many empty slots as the map has players, close the
    /// rest.
    pub fn adjust_slots_for_map(&mut self, rules: &dyn LanRules) {
        let Some(meta) = rules.find_map(&self.opts.map) else {
            return;
        };
        let mut occupied = self.num_players();
        for i in 0..MAX_SLOTS {
            let s = &self.opts.slots[i];
            if s.is_human() || s.is_ai() {
                continue;
            }
            if meta.num_players > occupied {
                self.set_slot(i, new_slot(slot_state::OPEN, Vec::new(), 0));
                occupied += 1;
            } else {
                self.set_slot(i, new_slot(slot_state::CLOSED, Vec::new(), 0));
            }
        }
    }

    /// `GameInfo::startGame`.
    pub fn start_game(&mut self, game_id: i32) {
        self.game_id = game_id;
        self.close_open_slots();
        self.in_progress = true;
    }

    /// `GameInfo::setMap` for the host: the mask of files next to the map.
    pub fn set_map(&mut self, map: &[u8], who: &LocalWho, rules: &dyn LanRules) {
        self.opts.map = map.to_vec();
        if self.in_game && self.am_i_host(who) {
            self.opts.map_contents_mask = rules.map_contents_mask(map);
        }
    }

    /// The part of `setMapCRC` and `setMapSize` that tells whether the local player has the map.
    fn update_local_map_availability(
        &mut self,
        who: &LocalWho,
        rules: &dyn LanRules,
        check_size: bool,
    ) {
        let local = self.local_slot_num(who);
        if !self.in_game || local < 0 {
            return;
        }
        let has = match rules.find_map(&self.opts.map) {
            None => false,
            Some(md) => {
                self.opts.map_crc == md.crc
                    && (!check_size || self.opts.map_size == md.size)
                    && md.available
            }
        };
        set_map_availability(&mut self.opts.slots[local as usize], has);
    }

    /// `ParseGameOptionsString`'s caller side: `ParseAsciiStringToGameInfo` on this game.
    /// `false` leaves the game untouched. Returns the old and new local slot numbers the
    /// caller needs.
    pub fn apply_options(&mut self, options: &[u8], who: &LocalWho, rules: &dyn LanRules) -> bool {
        let Some(parsed) = GameOptions::parse(options, rules) else {
            return false;
        };
        // `setSlot` for each slot, `setMap`, `setMapCRC`, `setMapSize` and the setters, in order.
        // The map files mask the string carries replaces the one `setMap` found.
        for i in 0..MAX_SLOTS {
            self.set_slot(i, parsed.slots[i].clone());
        }
        self.opts.map = parsed.map.clone();
        self.opts.map_crc = parsed.map_crc;
        self.update_local_map_availability(who, rules, false);
        self.opts.map_size = parsed.map_size;
        self.update_local_map_availability(who, rules, true);
        self.opts.map_contents_mask = parsed.map_contents_mask;
        self.opts.seed = parsed.seed;
        self.opts.crc_interval = parsed
            .crc_interval
            .min(zh_common::io::recorder::REPLAY_CRC_INTERVAL);
        self.opts.use_stats = parsed.use_stats;
        self.opts.superweapon_restriction = parsed.superweapon_restriction;
        self.opts.starting_cash = parsed.starting_cash;
        self.opts.old_factions_only = parsed.old_factions_only;
        true
    }

    /// `GameInfoToAsciiString` for a LAN game: the options string, with the player names cut
    /// to fit a `LANMessage`. Empty when it cannot be made to fit.
    pub fn to_options_string(&self, rules: &dyn ReplayRules) -> Vec<u8> {
        let full = self.opts.to_ascii(rules);
        if full.len() <= LAN_MAX_OPTIONS_LENGTH {
            return full;
        }
        let names: Vec<Vec<u8>> = self
            .opts
            .slots
            .iter()
            .map(|s| {
                if s.is_human() {
                    wide_to_utf8(&s.name)
                } else {
                    Vec::new()
                }
            })
            .collect();
        let names_len: usize = names.iter().map(Vec::len).sum();
        let fixed = full.len() - names_len;
        let Some(max_names) = LAN_MAX_OPTIONS_LENGTH.checked_sub(fixed) else {
            return Vec::new();
        };
        let Some(cut) = truncate_player_names(&self.opts, &names, max_names) else {
            return Vec::new();
        };
        let mut copy = self.opts.clone();
        for (i, name) in cut.into_iter().enumerate() {
            if copy.slots[i].is_human() {
                copy.slots[i].name = String::from_utf8_lossy(&name)
                    .chars()
                    .map(u32::from)
                    .collect();
            }
        }
        let out = copy.to_ascii(rules);
        if out.len() <= LAN_MAX_OPTIONS_LENGTH {
            out
        } else {
            Vec::new()
        }
    }
}

/// `Utf8_Truncate_Len`: the longest cut at or under `max` that does not split a character.
fn utf8_truncate_len(s: &[u8], max: usize) -> usize {
    if s.len() <= max {
        return s.len();
    }
    let mut n = max;
    while n > 0 && (s[n] & 0xC0) == 0x80 {
        n -= 1;
    }
    n
}

/// `getMinPlayerNameLength`.
fn min_player_name_length(name: &[u8]) -> usize {
    for max in 1..=name.len() {
        let n = utf8_truncate_len(name, max);
        if n > 0 {
            return n;
        }
    }
    0
}

/// `truncatePlayerNames`.
fn truncate_player_names(
    opts: &GameOptions,
    names: &[Vec<u8>],
    max_total: usize,
) -> Option<Vec<Vec<u8>>> {
    let mut names = names.to_vec();
    let mut min_lengths = [0usize; MAX_SLOTS];
    let mut min_total = 0usize;
    let mut count = 0usize;
    for (i, s) in opts.slots.iter().enumerate() {
        if s.is_human() {
            min_lengths[i] = min_player_name_length(&names[i]);
            if min_lengths[i] == 0 {
                return None;
            }
            min_total += min_lengths[i];
            count += 1;
        }
    }
    if count == 0 || max_total < min_total {
        return None;
    }
    let mut remaining = max_total;
    for (i, s) in opts.slots.iter().enumerate() {
        if s.is_human() {
            let extra = (remaining - min_total) / count;
            let keep = utf8_truncate_len(&names[i], min_lengths[i] + extra);
            names[i].truncate(keep);
            remaining -= names[i].len();
            min_total -= min_lengths[i];
            count -= 1;
        }
    }
    Some(names)
}

/// `WideCharStringToMultiByte`.
pub fn wide_to_utf8(s: &[u32]) -> Vec<u8> {
    let mut out = Vec::new();
    for &c in s {
        let c = char::from_u32(c).unwrap_or(char::REPLACEMENT_CHARACTER);
        let mut b = [0u8; 4];
        out.extend_from_slice(c.encode_utf8(&mut b).as_bytes());
    }
    out
}

/// Case-insensitive equality of two wide strings (`compareNoCase`).
pub fn eq_no_case(a: &[u32], b: &[u32]) -> bool {
    cmp_no_case(a, b) == std::cmp::Ordering::Equal
}

/// `UnicodeString::compareNoCase`.
pub fn cmp_no_case(a: &[u32], b: &[u32]) -> std::cmp::Ordering {
    let lower =
        |c: u32| char::from_u32(c).map_or(c, |ch| ch.to_lowercase().next().map_or(c, u32::from));
    a.iter().map(|&c| lower(c)).cmp(b.iter().map(|&c| lower(c)))
}

/// A wide string from text.
pub fn wstr(s: &str) -> WStr {
    s.chars().map(u32::from).collect()
}

/// The text of a wide string.
pub fn wstr_to_string(s: &[u32]) -> String {
    s.iter()
        .map(|&c| char::from_u32(c).unwrap_or(char::REPLACEMENT_CHARACTER))
        .collect()
}

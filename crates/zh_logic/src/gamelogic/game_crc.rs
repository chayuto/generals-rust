//! `GameLogic::getCRC(CRC_RECALC)`: the five sections of the game state hash, in the
//! reference order, with the running value after each.
//!
//! Source: `GameLogic.cpp` and the `crc` functions of `Object`, `Weapon`,
//! `ExperienceTracker`, `PartitionManager`, `PlayerList`, `Player`, `AI`,
//! `Pathfinder`, `TAiData` and `AIGroup`. Packet: PKT-440.
//! Golden test: `crates/zh_logic/tests/golden_game_frames.rs`, through
//! `game_crc_support/mod.rs` (harness `tests/cpp_harness/gen_game_crc.py`).
//!
//! `Object::crc` hashes no behavior module: the status byte, the transform, the id,
//! the completed upgrades, the experience, the body's health and damage scalar, the
//! weapon bonus bits and the weapons.
//!
//! Not hashed here, though the reference could:
//! * `TheModuleFactory`: only in a `DEBUG_CRC` build with a command line switch.
//! * `MARKER:GameSave`: only for a deep CRC, whose transfer mode saves.
//! * `TAiData::m_next`: the port keeps one `AiData`, so an AI data override chain
//!   (a map's own `AIData`) would be missing from the AI section.

use zh_common::types::{Int, ObjectId, UnsignedInt};
use zh_common::xfer::{Snapshot, Xfer, XferCrc, XferError, XferMode};

use crate::arena::{ModuleSidecar, ObjectSlot};
use crate::sim::SimContext;

/// `REPLAY_CRC_INTERVAL`.
pub const REPLAY_CRC_INTERVAL: UnsignedInt = 100;

/// Whether `GameLogic::update` takes a CRC at `frame`, for a game that is not the
/// shell: `multiplayer_interval` is `TheGameInfo->getCRCInterval()` in a multiplayer
/// game or its replay, `None` otherwise. A retail CRC build skips frame 0 of a
/// network game.
pub fn crc_due(frame: UnsignedInt, multiplayer_interval: Option<UnsignedInt>) -> bool {
    match multiplayer_interval {
        Some(interval) => {
            !(cfg!(feature = "retail-crc") && frame == 0) && frame.checked_rem(interval) == Some(0)
        }
        None => frame % REPLAY_CRC_INTERVAL == 0,
    }
}

/// How an ascii string (the section markers and weapon names) is transferred.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CrcStrings {
    /// `XferCRC`: the bytes alone.
    Plain,
    /// `XferDeepCRC::xferAsciiString`: a 16-bit length, then the bytes. A build with
    /// `DEEP_CRC_TO_MEMORY`, as the local reference engine is, computes every
    /// `getCRC` through that class, in `XFER_CRC` mode.
    LengthPrefixed,
}

/// Why the state cannot be hashed. The reference has no such state: each is a gap
/// in the port, and the CRC would be wrong if it were skipped.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GameCrcError {
    /// `Object::crc` reads the body of every object.
    ObjectWithoutBody(ObjectId),
    /// `AI::crc` begins with the pathfinder.
    NoPathfinder,
    Xfer(XferError),
}

impl From<XferError> for GameCrcError {
    fn from(error: XferError) -> Self {
        Self::Xfer(error)
    }
}

/// The running values of one `getCRC`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GameCrc {
    /// The running value after each object, in object list order (newest first).
    pub objects: Vec<(ObjectId, u32)>,
    pub after_objects: u32,
    /// `GetGameLogicRandomSeedCRC()`.
    pub seed_value: u32,
    pub after_seed: u32,
    pub after_partition: u32,
    pub after_players: u32,
    /// Also the total: nothing follows the AI.
    pub after_ai: u32,
}

impl GameCrc {
    pub fn total(&self) -> u32 {
        self.after_ai
    }
}

/// One transfer of the hashed stream: what it belongs to, and its bytes.
pub type CrcChunk = (&'static str, u32, Vec<u8>);

/// The line of the port that made a transfer. Only meaningful in a build with the
/// `call-sites` feature; without it every transfer reports the line in `Xfer` that
/// made it.
pub type CrcSite = &'static std::panic::Location<'static>;

/// `XferCRC`, keeping the transfers when asked to, for finding a difference.
struct SectionXfer<'a> {
    crc: XferCrc,
    trace: Option<&'a mut Vec<CrcChunk>>,
    /// One entry per entry of `trace`: the line that transferred it.
    sites: Option<&'a mut Vec<CrcSite>>,
    section: &'static str,
    key: u32,
    strings: CrcStrings,
}

impl SectionXfer<'_> {
    fn enter(&mut self, section: &'static str, key: u32) {
        self.section = section;
        self.key = key;
    }

    fn marker(&mut self, text: &str) -> Result<(), XferError> {
        self.xfer_ascii_string(&mut text.to_owned())
    }
}

impl Xfer for SectionXfer<'_> {
    fn mode(&self) -> XferMode {
        XferMode::Crc
    }

    #[cfg_attr(feature = "call-sites", track_caller)]
    fn xfer_bytes(&mut self, buf: &mut [u8]) -> Result<(), XferError> {
        if let Some(trace) = self.trace.as_deref_mut() {
            trace.push((self.section, self.key, buf.to_vec()));
            if let Some(sites) = self.sites.as_deref_mut() {
                sites.push(std::panic::Location::caller());
            }
        }
        self.crc.xfer_implementation(buf);
        Ok(())
    }

    #[cfg_attr(feature = "call-sites", track_caller)]
    fn xfer_ascii_string(&mut self, s: &mut String) -> Result<(), XferError> {
        if self.strings == CrcStrings::LengthPrefixed {
            let mut length = u16::try_from(s.len()).map_err(|_| XferError::InvalidData)?;
            self.xfer_unsigned_short(&mut length)?;
        }
        if s.is_empty() {
            return Ok(());
        }
        self.xfer_bytes(&mut s.as_bytes().to_vec())
    }

    fn xfer_snapshot(&mut self, snapshot: &mut dyn Snapshot) -> Result<(), XferError> {
        snapshot.crc(self);
        Ok(())
    }
}

/// `Object::crc`.
fn object_crc(
    sim: &SimContext,
    slot: ObjectSlot,
    id: ObjectId,
    xfer: &mut dyn Xfer,
) -> Result<(), GameCrcError> {
    let Some(object) = sim.world.objects.get(slot) else {
        return Ok(());
    };
    let body = object
        .body_slot
        .ok_or(GameCrcError::ObjectWithoutBody(id))?;
    let (health, damage_scalar) = match sim.world.modules.payload(body).and_then(|p| p.as_body()) {
        Some(body) => (body.get_health(), body.get_damage_scalar()),
        None => match sim.world.modules.sidecar(body) {
            ModuleSidecar::Body {
                health,
                damage_scalar,
                ..
            } => (health, damage_scalar),
            _ => return Err(GameCrcError::ObjectWithoutBody(id)),
        },
    };

    let mut private_status = object.private_status;
    xfer.xfer_unsigned_byte(&mut private_status)?;

    // `xferUser(getTransformMatrix(), sizeof(Matrix3D))`: the twelve floats, raw.
    let mut transform = [0u8; 48];
    let cells = object.thing.get_transform_matrix().rows.iter().flatten();
    for (out, cell) in transform.chunks_exact_mut(4).zip(cells) {
        out.copy_from_slice(&cell.to_bits().to_le_bytes());
    }
    xfer.xfer_user(&mut transform)?;

    xfer.xfer_user(&mut id.0.to_le_bytes())?;

    // The raw `std::bitset`; a retail CRC build's mask is one `Int64`.
    let mut upgrades = Vec::new();
    let bits = crate::rules::upgrade::UPGRADE_MAX_COUNT;
    upgrades.resize(bits.div_ceil(64) * 8, 0u8);
    for bit in 0..bits {
        if object.upgrades_completed.test(bit as Int) != 0 {
            upgrades[bit / 8] |= 1 << (bit % 8);
        }
    }
    if cfg!(feature = "retail-crc") {
        upgrades.truncate(8);
    }
    xfer.xfer_user(&mut upgrades)?;

    object.experience_tracker.crc(xfer);

    xfer.xfer_user(&mut health.to_bits().to_le_bytes())?;
    let mut bonus: UnsignedInt = object.weapon_bonus_condition;
    xfer.xfer_unsigned_int(&mut bonus)?;
    xfer.xfer_user(&mut damage_scalar.to_bits().to_le_bytes())?;

    for weapon in object.weapon_set.weapons.iter().flatten() {
        weapon.crc(xfer);
    }
    Ok(())
}

/// `GameLogic::getCRC(CRC_RECALC)` over the state as it is. `trace` collects every
/// transfer with its section and object id (or player index).
pub fn game_crc(
    sim: &SimContext,
    strings: CrcStrings,
    trace: Option<&mut Vec<CrcChunk>>,
) -> Result<GameCrc, GameCrcError> {
    game_crc_sites(sim, strings, trace, None)
}

/// `game_crc`, also keeping the line that made each transfer in `trace`, in the same
/// order (`sites` is only filled when `trace` is given).
pub fn game_crc_sites(
    sim: &SimContext,
    strings: CrcStrings,
    trace: Option<&mut Vec<CrcChunk>>,
    sites: Option<&mut Vec<CrcSite>>,
) -> Result<GameCrc, GameCrcError> {
    let mut out = GameCrc::default();
    let mut xfer = SectionXfer {
        crc: XferCrc::new(),
        trace,
        sites,
        section: "objects",
        key: 0,
        strings,
    };

    xfer.marker("MARKER:Objects")?;
    for slot in sim.world.objects.world_iter() {
        let Some(id) = sim.world.objects.id_of(slot) else {
            continue;
        };
        xfer.enter("objects", id.0 as u32);
        object_crc(sim, slot, id, &mut xfer)?;
        out.objects.push((id, xfer.crc.get_crc()));
    }
    out.after_objects = xfer.crc.get_crc();

    xfer.enter("seed", 0);
    out.seed_value = sim.world.rng.get_game_logic_random_seed_crc();
    let mut seed = out.seed_value;
    xfer.xfer_unsigned_int(&mut seed)?;
    out.after_seed = xfer.crc.get_crc();

    xfer.enter("partition", 0);
    xfer.marker("MARKER:ThePartitionManager")?;
    sim.world.partition.crc(&mut xfer);
    out.after_partition = xfer.crc.get_crc();

    xfer.enter("players", 0);
    xfer.marker("MARKER:ThePlayerList")?;
    // `PlayerList::crc`.
    let players = &sim.world.players;
    let mut count = players.player_count();
    xfer.xfer_int(&mut count)?;
    for index in 0..players.player_count() {
        if let Some(player) = players.player(index) {
            xfer.enter("players", index as u32);
            player.crc(&mut xfer)?;
        }
    }
    out.after_players = xfer.crc.get_crc();

    xfer.enter("ai", 0);
    xfer.marker("MARKER:TheAI")?;
    // `AI::crc`.
    sim.world
        .pathfinder
        .as_deref()
        .ok_or(GameCrcError::NoPathfinder)?
        .crc(&mut xfer)?;
    xfer.enter("ai", 1);
    xfer.marker("MARKER:TAiData")?;
    sim.rules.ai_data.crc(&mut xfer);
    xfer.enter("ai", 2);
    sim.world.ai_groups.crc_groups(&mut xfer)?;
    out.after_ai = xfer.crc.get_crc();

    Ok(out)
}

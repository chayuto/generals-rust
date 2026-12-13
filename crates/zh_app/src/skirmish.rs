//! A skirmish setup: one human slot and AI slots on a map, as the `GameInfo` the lobby fills
//! (`SkirmishGameInfo`, `GameSlot`), in the form `start_new_game` takes ([`GameOptions`]).
//!
//! Reference: `vendor/GeneralsX/GeneralsMD/Code/GameEngine/Source/GameNetwork/GameInfo.cpp` and
//! `GameLogic::startNewGame` (`GameLogic.cpp`), which reads the slots into the sides list. The
//! slot's faction is an index into the player templates in INI order (`-1` is random in the
//! lobby; the lobby resolves it before the game starts, so a setup here names a template), the
//! colour an index into the multiplayer colours, the start position a waypoint index of the map.
//!
//! Not done: the shell's skirmish setup screen (U5), the saved `Skirmish.ini` options, the random
//! faction and start position the lobby would roll, and the map's own player limits.

use zh_common::io::recorder::{slot_state, GameOptions, ReplaySlot, MAX_SLOTS};
use zh_common::xfer::game_state::read_blocks;
use zh_common::xfer::game_state_map::GameStateMapLoad;
use zh_common::xfer::skirmish_game_info::PLAYERTEMPLATE_MIN;
use zh_common::xfer::XferLoad;

/// An AI's difficulty (`SLOT_EASY_AI` and its neighbours).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AiLevel {
    Easy,
    Medium,
    Hard,
}

impl AiLevel {
    fn state(self) -> i32 {
        match self {
            AiLevel::Easy => slot_state::EASY_AI,
            AiLevel::Medium => slot_state::MED_AI,
            AiLevel::Hard => slot_state::BRUTAL_AI,
        }
    }
}

/// One slot's choices.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SlotSetup {
    /// An index into the player templates (`PlayerTemplate::getNthPlayerTemplate`).
    pub player_template: i32,
    /// An index into the multiplayer colours.
    pub color: i32,
    /// The start position (`Player1Start`'s number minus one).
    pub start_pos: i32,
    /// `-1` is no team: everyone else is an enemy.
    pub team: i32,
}

/// A skirmish game before it starts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkirmishSetup {
    /// The map's name: `Tournament Desert` for `Maps\Tournament Desert\Tournament Desert.map`.
    pub map: String,
    pub seed: i32,
    pub starting_cash: u32,
    pub human: SlotSetup,
    pub ais: Vec<(SlotSetup, AiLevel)>,
}

impl SkirmishSetup {
    /// The setup of a game's options, the inverse of [`Self::to_options`]: the map's directory
    /// name, the human of the first human slot, the AIs in slot order. Observers and a second
    /// human are refused: a skirmish has neither.
    pub fn from_options(options: &GameOptions) -> Result<Self, String> {
        let portable = String::from_utf8_lossy(&options.map).replace('\\', "/");
        let mut parts = portable.rsplit('/').filter(|p| !p.is_empty());
        let leaf = parts.next().unwrap_or_default();
        let map = match leaf.to_ascii_lowercase().ends_with(".map") {
            true => parts.next().unwrap_or_default(),
            false => leaf,
        };
        if map.is_empty() {
            return Err(format!("no map in {portable}"));
        }
        let choices = |s: &ReplaySlot| SlotSetup {
            player_template: s.player_template,
            color: s.color,
            start_pos: s.start_pos,
            team: s.team_number,
        };
        let mut human = None;
        let mut ais = Vec::new();
        for slot in &options.slots {
            if slot.is_human() {
                if human.is_some() || slot.player_template <= PLAYERTEMPLATE_MIN {
                    return Err("a skirmish has one human player and no observer".into());
                }
                human = Some(choices(slot));
            } else if slot.is_ai() {
                let level = match slot.state {
                    slot_state::EASY_AI => AiLevel::Easy,
                    slot_state::MED_AI => AiLevel::Medium,
                    _ => AiLevel::Hard,
                };
                ais.push((choices(slot), level));
            }
        }
        Ok(Self {
            map: map.to_owned(),
            seed: options.seed,
            starting_cash: options.starting_cash,
            human: human.ok_or("the game has no human player")?,
            ais,
        })
    }

    /// The setup of a saved skirmish game, from the lobby its `CHUNK_GameStateMap` holds
    /// (`SkirmishGameInfo`), as `GameStateMap::xfer` gives `startNewGame` the players to
    /// start before the file loads.
    pub fn of_save(bytes: &[u8]) -> Result<Self, String> {
        let blocks = read_blocks(bytes).map_err(|e| format!("not a saved game: {e:?}"))?;
        let (_, payload) = blocks
            .iter()
            .find(|(token, _)| token == "CHUNK_GameStateMap")
            .ok_or("the saved game has no map block")?;
        let read = GameStateMapLoad::load(&mut XferLoad::with_wide_chars_32(payload))
            .map_err(|e| format!("the saved game's map block: {e:?}"))?;
        let info = read
            .skirmish
            .ok_or("the saved game is not a skirmish game")?;
        Self::from_options(&info.to_options())
    }

    /// The `GameInfo` of the setup: the human in slot 0 (the local slot), the AIs after it.
    pub fn to_options(&self) -> Result<GameOptions, String> {
        if self.ais.len() + 1 > MAX_SLOTS {
            return Err(format!("a game has at most {MAX_SLOTS} slots"));
        }
        let mut options = GameOptions {
            map: format!("Maps\\{0}\\{0}.map", self.map).into_bytes(),
            seed: self.seed,
            starting_cash: self.starting_cash,
            local_slot: 0,
            ..GameOptions::default()
        };
        let mut fill = |index: usize, state: i32, name: &str, s: &SlotSetup| {
            options.slots[index] = ReplaySlot {
                state,
                accepted: true,
                has_map: true,
                color: s.color,
                start_pos: s.start_pos,
                player_template: s.player_template,
                team_number: s.team,
                name: name.chars().map(|c| c as u32).collect(),
                ..ReplaySlot::default()
            };
        };
        fill(0, slot_state::PLAYER, "Player", &self.human);
        for (i, (slot, level)) in self.ais.iter().enumerate() {
            fill(i + 1, level.state(), "Computer", slot);
        }
        Ok(options)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn slot(template: i32, n: i32) -> SlotSetup {
        SlotSetup {
            player_template: template,
            color: n,
            start_pos: n,
            team: -1,
        }
    }

    #[test]
    fn a_setup_is_a_human_in_slot_zero_and_ais_after_it() {
        let setup = SkirmishSetup {
            map: "Tournament Desert".into(),
            seed: 7,
            starting_cash: 10_000,
            human: slot(2, 0),
            ais: vec![(slot(3, 1), AiLevel::Hard), (slot(4, 2), AiLevel::Easy)],
        };
        let o = setup.to_options().unwrap();
        assert!(o.slots[0].is_human() && !o.slots[0].is_ai());
        assert!(o.slots[1].is_ai() && o.slots[2].is_ai());
        assert_eq!(o.slots[1].state, slot_state::BRUTAL_AI);
        assert_eq!(o.slots[2].state, slot_state::EASY_AI);
        assert_eq!(o.local_slot, 0);
        assert_eq!(
            o.map,
            b"Maps\\Tournament Desert\\Tournament Desert.map".to_vec()
        );
        assert_eq!(o.slots[3].state, slot_state::CLOSED);
        assert_eq!((o.seed, o.starting_cash), (7, 10_000));
    }

    #[test]
    fn a_setup_reads_back_from_its_saved_lobby() {
        use zh_common::xfer::game_state_map::MapDirs;
        use zh_common::xfer::skirmish_game_info::SkirmishGameInfo;
        use zh_common::xfer::XferSave;
        let setup = SkirmishSetup {
            map: "Tournament Desert".into(),
            seed: 7,
            starting_cash: 10_000,
            human: slot(2, 0),
            ais: vec![(slot(3, 1), AiLevel::Hard), (slot(4, 2), AiLevel::Easy)],
        };
        let info = SkirmishGameInfo::from_options(&setup.to_options().unwrap());
        let mut xfer = XferSave::with_wide_chars_32();
        let dirs = MapDirs {
            save: "/u/Save/",
            maps: "Maps",
            user_maps: "/u/Maps",
        };
        info.save(&mut xfer, dirs).unwrap();
        let bytes = xfer.into_bytes();
        let mut loaded = SkirmishGameInfo::fresh(0, 0);
        SkirmishGameInfo::load(&mut XferLoad::with_wide_chars_32(&bytes), &mut loaded).unwrap();
        // The saved map name is the portable one, in lower case.
        let back = SkirmishSetup::from_options(&loaded.to_options()).unwrap();
        assert_eq!(back.map, "tournament desert");
        assert_eq!(
            back,
            SkirmishSetup {
                map: back.map.clone(),
                ..setup
            }
        );
    }

    #[test]
    fn too_many_slots_are_refused() {
        let setup = SkirmishSetup {
            map: "m".into(),
            seed: 0,
            starting_cash: 0,
            human: slot(0, 0),
            ais: (0..MAX_SLOTS)
                .map(|_| (slot(0, 0), AiLevel::Easy))
                .collect(),
        };
        assert!(setup.to_options().is_err());
    }
}

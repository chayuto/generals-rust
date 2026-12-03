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
    /// The setup as lines of `key=value`, kept beside a saved game so that loading it can
    /// start the same game first.
    pub fn to_text(&self) -> String {
        let slot = |s: &SlotSetup| format!("{},{},{},{}", s.player_template, s.color, s.start_pos, s.team);
        let mut out = format!(
            "map={}\nseed={}\ncash={}\nhuman={}\n",
            self.map,
            self.seed,
            self.starting_cash,
            slot(&self.human)
        );
        for (s, level) in &self.ais {
            let level = match level {
                AiLevel::Easy => "easy",
                AiLevel::Medium => "medium",
                AiLevel::Hard => "hard",
            };
            out += &format!("ai={},{level}\n", slot(s));
        }
        out
    }

    /// Reads [`Self::to_text`].
    pub fn from_text(text: &str) -> Result<Self, String> {
        fn slot(v: &str) -> Result<SlotSetup, String> {
            let n: Vec<i32> = v
                .split(',')
                .take(4)
                .map(|p| p.trim().parse().map_err(|_| format!("bad slot {v}")))
                .collect::<Result<_, _>>()?;
            match n[..] {
                [player_template, color, start_pos, team] => Ok(SlotSetup {
                    player_template,
                    color,
                    start_pos,
                    team,
                }),
                _ => Err(format!("bad slot {v}")),
            }
        }
        let mut setup = SkirmishSetup {
            map: String::new(),
            seed: 0,
            starting_cash: 0,
            human: SlotSetup {
                player_template: 0,
                color: 0,
                start_pos: 0,
                team: -1,
            },
            ais: Vec::new(),
        };
        for line in text.lines() {
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            match key {
                "map" => setup.map = value.to_owned(),
                "seed" => setup.seed = value.parse().map_err(|_| "bad seed")?,
                "cash" => setup.starting_cash = value.parse().map_err(|_| "bad cash")?,
                "human" => setup.human = slot(value)?,
                "ai" => {
                    let level = match value.rsplit(',').next() {
                        Some("easy") => AiLevel::Easy,
                        Some("hard") => AiLevel::Hard,
                        _ => AiLevel::Medium,
                    };
                    setup.ais.push((slot(value)?, level));
                }
                _ => {}
            }
        }
        if setup.map.is_empty() {
            return Err("the setup names no map".into());
        }
        Ok(setup)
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
    fn a_setup_reads_back_from_its_text() {
        let setup = SkirmishSetup {
            map: "Tournament Desert".into(),
            seed: 7,
            starting_cash: 10_000,
            human: slot(2, 0),
            ais: vec![(slot(3, 1), AiLevel::Hard), (slot(4, 2), AiLevel::Easy)],
        };
        assert_eq!(SkirmishSetup::from_text(&setup.to_text()), Ok(setup));
        assert!(SkirmishSetup::from_text("seed=1").is_err());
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

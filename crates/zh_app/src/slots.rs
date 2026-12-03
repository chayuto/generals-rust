//! The slot list of a skirmish game and its rules: what `SkirmishGameOptionsMenu.cpp` lets the
//! player change (`handlePlayerSelection`, `handleColorSelection`, `handlePlayerTemplateSelection`,
//! `handleStartPositionSelection`, `handleTeamSelection`) and checks (`startPressed`).
//!
//! The rules, as the reference has them:
//! - A colour is taken by one slot only: choosing a colour another slot has changes nothing.
//!   `-1` is "random" and may be shared.
//! - A start position is taken by one slot only, the same way; `-1` is "random".
//! - Slot 0 is the human and cannot be changed to anything else; slots 1 to 7 are open, closed or
//!   an AI of an easy, medium or brutal level (`GameSlot::setState`).
//! - A game cannot start with more players than the map has start spots (`GUI:TooManyPlayers`), or
//!   when the map is not in the list (`GUI:CantFindMap`).
//!
//! Not done: the battle honours and the preferences file the reference keeps between games (the
//! slot list is rebuilt at each visit), and the sandbox warning.

use zh_common::io::recorder::MAX_SLOTS;

use crate::skirmish::{AiLevel, SkirmishSetup, SlotSetup};

/// `SlotState`, for the slots a skirmish has.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SlotKind {
    Human,
    Open,
    Closed,
    Ai(AiLevel),
}

impl SlotKind {
    /// The `SlotState` number the combo box keeps as item data.
    pub fn state(self) -> i32 {
        use zh_common::io::recorder::slot_state as s;
        match self {
            SlotKind::Human => s::PLAYER,
            SlotKind::Open => s::OPEN,
            SlotKind::Closed => s::CLOSED,
            SlotKind::Ai(AiLevel::Easy) => s::EASY_AI,
            SlotKind::Ai(AiLevel::Medium) => s::MED_AI,
            SlotKind::Ai(AiLevel::Hard) => s::BRUTAL_AI,
        }
    }

    pub fn from_state(state: i32) -> Option<Self> {
        use zh_common::io::recorder::slot_state as s;
        Some(match state {
            s::PLAYER => SlotKind::Human,
            s::OPEN => SlotKind::Open,
            s::CLOSED => SlotKind::Closed,
            s::EASY_AI => SlotKind::Ai(AiLevel::Easy),
            s::MED_AI => SlotKind::Ai(AiLevel::Medium),
            s::BRUTAL_AI => SlotKind::Ai(AiLevel::Hard),
            _ => return None,
        })
    }

    pub fn is_playing(self) -> bool {
        matches!(self, SlotKind::Human | SlotKind::Ai(_))
    }
}

/// One row of the list. `-1` is "random" for the template, the colour and the start position,
/// and "no team" for the team.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SlotRow {
    pub kind: SlotKind,
    pub template: i32,
    pub color: i32,
    pub start_pos: i32,
    pub team: i32,
}

impl SlotRow {
    fn open() -> Self {
        Self {
            kind: SlotKind::Open,
            template: -1,
            color: -1,
            start_pos: -1,
            team: -1,
        }
    }
}

/// Why a game cannot start.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StartError {
    /// `GUI:CantFindMap`.
    NoSuchMap,
    /// `GUI:TooManyPlayers`: the map has this many start spots.
    TooManyPlayers(i32),
    /// Nobody is playing.
    NoPlayers,
}

/// The eight slots of a skirmish.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SlotList {
    pub rows: [SlotRow; MAX_SLOTS],
    /// How many colours the game has (`TheMultiplayerSettings->getNumColors`).
    pub num_colors: i32,
}

impl SlotList {
    /// What `SkirmishGameInfo::reset` and the menu's init leave: the human in slot 0, an easy AI
    /// in slot 1, the rest open.
    pub fn new(num_colors: i32, human_template: i32) -> Self {
        let mut rows = [SlotRow::open(); MAX_SLOTS];
        rows[0].kind = SlotKind::Human;
        rows[0].template = human_template;
        rows[0].color = 0;
        rows[1].kind = SlotKind::Ai(AiLevel::Easy);
        rows[1].color = 1.min(num_colors - 1);
        Self { rows, num_colors }
    }

    /// `handlePlayerSelection`: slot 0 is never changed.
    pub fn set_kind(&mut self, i: usize, kind: SlotKind) -> bool {
        if i == 0 || i >= MAX_SLOTS || kind == SlotKind::Human {
            return false;
        }
        self.rows[i].kind = kind;
        true
    }

    /// `handleColorSelection`: false when the colour is taken by another slot or out of range.
    pub fn set_color(&mut self, i: usize, color: i32) -> bool {
        if i >= MAX_SLOTS || color < -1 || color >= self.num_colors {
            return false;
        }
        if color == self.rows[i].color {
            return false;
        }
        if color != -1
            && self
                .rows
                .iter()
                .enumerate()
                .any(|(j, r)| j != i && r.color == color)
        {
            return false;
        }
        self.rows[i].color = color;
        true
    }

    /// `handleStartPositionSelection`: false when another slot has the spot.
    pub fn set_start_pos(&mut self, i: usize, pos: i32) -> bool {
        if i >= MAX_SLOTS || pos == self.rows[i].start_pos {
            return false;
        }
        if pos >= 0
            && self
                .rows
                .iter()
                .enumerate()
                .any(|(j, r)| j != i && r.start_pos == pos)
        {
            return false;
        }
        self.rows[i].start_pos = pos;
        true
    }

    /// `handlePlayerTemplateSelection`.
    pub fn set_template(&mut self, i: usize, template: i32) -> bool {
        if i >= MAX_SLOTS || template == self.rows[i].template {
            return false;
        }
        self.rows[i].template = template;
        true
    }

    /// `handleTeamSelection`.
    pub fn set_team(&mut self, i: usize, team: i32) -> bool {
        if i >= MAX_SLOTS || team == self.rows[i].team {
            return false;
        }
        self.rows[i].team = team;
        true
    }

    /// How many slots play (`GameInfo::getNumPlayers`: the human and the AIs).
    pub fn num_players(&self) -> i32 {
        self.rows.iter().filter(|r| r.kind.is_playing()).count() as i32
    }

    /// `startPressed`'s checks, and the setup the game starts from. A start spot the player left
    /// random is given out here: the lowest spot no slot has, to each random slot in order (the
    /// reference does it at the game's start with its own random pick, `populateRandomStartPosition`;
    /// the logic is not asked to).
    pub fn to_setup(
        &self,
        map: &str,
        map_players: Option<i32>,
        seed: i32,
        starting_cash: u32,
    ) -> Result<SkirmishSetup, StartError> {
        let Some(max) = map_players else {
            return Err(StartError::NoSuchMap);
        };
        if self.num_players() > max {
            return Err(StartError::TooManyPlayers(max));
        }
        let mut taken: Vec<i32> = self
            .rows
            .iter()
            .filter(|r| r.kind.is_playing() && r.start_pos >= 0)
            .map(|r| r.start_pos)
            .collect();
        let mut free_spot = |taken: &mut Vec<i32>| {
            let spot = (0..max).find(|s| !taken.contains(s)).unwrap_or(0);
            taken.push(spot);
            spot
        };
        let mut colors: Vec<i32> = self
            .rows
            .iter()
            .filter(|r| r.kind.is_playing() && r.color >= 0)
            .map(|r| r.color)
            .collect();
        let mut free_color = |colors: &mut Vec<i32>| {
            let c = (0..self.num_colors.max(1))
                .find(|c| !colors.contains(c))
                .unwrap_or(0);
            colors.push(c);
            c
        };
        let mut human = None;
        let mut ais = Vec::new();
        for r in self.rows.iter().filter(|r| r.kind.is_playing()) {
            let slot = SlotSetup {
                player_template: r.template,
                color: if r.color >= 0 {
                    r.color
                } else {
                    free_color(&mut colors)
                },
                start_pos: if r.start_pos >= 0 {
                    r.start_pos
                } else {
                    free_spot(&mut taken)
                },
                team: r.team,
            };
            match r.kind {
                SlotKind::Human => human = Some(slot),
                SlotKind::Ai(level) => ais.push((slot, level)),
                _ => {}
            }
        }
        let human = human.ok_or(StartError::NoPlayers)?;
        Ok(SkirmishSetup {
            map: map.to_owned(),
            seed,
            starting_cash,
            human,
            ais,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_colour_another_slot_has_is_refused_but_random_is_shared() {
        let mut l = SlotList::new(8, 0);
        // Slot 0 has colour 0 and slot 1 colour 1.
        assert!(!l.set_color(1, 0));
        assert_eq!(l.rows[1].color, 1);
        assert!(l.set_color(1, 5));
        assert!(l.set_color(0, 1));
        assert!(l.set_color(0, -1));
        assert!(l.set_color(1, -1));
        assert_eq!((l.rows[0].color, l.rows[1].color), (-1, -1));
        // Out of range and unchanged answers.
        assert!(!l.set_color(2, 8));
        assert!(!l.set_color(2, -2));
        assert!(!l.set_color(2, -1));
    }

    #[test]
    fn a_start_position_is_taken_by_one_slot_only() {
        let mut l = SlotList::new(8, 0);
        assert!(l.set_start_pos(0, 2));
        assert!(!l.set_start_pos(1, 2));
        assert!(l.set_start_pos(1, 3));
        assert!(l.set_start_pos(0, -1));
        assert!(l.set_start_pos(1, -1) && l.rows[1].start_pos == -1);
        assert!(l.set_start_pos(2, 2));
    }

    #[test]
    fn the_human_slot_stays_the_human() {
        let mut l = SlotList::new(8, 0);
        assert!(!l.set_kind(0, SlotKind::Closed));
        assert!(!l.set_kind(1, SlotKind::Human));
        assert!(l.set_kind(1, SlotKind::Ai(AiLevel::Hard)));
        assert_eq!(l.rows[1].kind.state(), zh_common::io::recorder::slot_state::BRUTAL_AI);
    }

    #[test]
    fn start_checks_the_map_and_the_player_count() {
        let mut l = SlotList::new(8, 0);
        assert_eq!(l.to_setup("m", None, 1, 0), Err(StartError::NoSuchMap));
        l.set_kind(2, SlotKind::Ai(AiLevel::Easy));
        l.set_kind(3, SlotKind::Ai(AiLevel::Medium));
        assert_eq!(l.num_players(), 4);
        assert_eq!(
            l.to_setup("m", Some(2), 1, 0),
            Err(StartError::TooManyPlayers(2))
        );
        let setup = l.to_setup("m", Some(4), 9, 5000).unwrap();
        assert_eq!(setup.ais.len(), 3);
        assert_eq!((setup.seed, setup.starting_cash), (9, 5000));
        assert_eq!(setup.ais[1].1, AiLevel::Easy);
    }

    #[test]
    fn closed_and_open_slots_do_not_play_and_random_spots_are_given_out_free() {
        let mut l = SlotList::new(8, 0);
        l.set_kind(2, SlotKind::Closed);
        l.set_start_pos(0, 1);
        let s = l.to_setup("m", Some(2), 1, 0).unwrap();
        assert_eq!(s.ais.len(), 1);
        // The human has spot 1, so the AI's random spot is the other one, and colours differ.
        assert_eq!(s.human.start_pos, 1);
        assert_eq!(s.ais[0].0.start_pos, 0);
        assert_ne!(s.human.color, s.ais[0].0.color);
    }
}

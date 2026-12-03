//! `CampaignManager`: the campaigns, the mission being played and what carries from one mission
//! to the next (`GameClient/System/CampaignManager.cpp`; the reference's header is
//! `GeneralsMD/Code/GameEngine/Include/GameClient/CampaignManager.h`).
//!
//! The campaigns are the `Campaign` blocks of `Data\INI\Campaign`; each lists its missions and
//! each mission names the next one (`NextMission`), so the order is the chain from
//! `FirstMission`, not the order of the blocks. A campaign and a mission are found by their
//! lower-cased names (`newCampaign`, `newMission`). The difficulty and the rank points go into a
//! new mission (`MSG_NEW_GAME` carries them), the victory flag is what the scripts' `Victory` and
//! `Defeat` set (`SetVictorious`), and the mission after a win is `gotoNextMission`.
//!
//! What the reference keeps between runs is `CampaignManager::xfer`, inside a saved game (the
//! automatic save the score screen makes after a won mission). [`CampaignManager::progress`] is
//! that part of the save on its own, in the same layout (version 5): the campaign, the mission,
//! the rank points, the difficulty, the challenge flag and the challenge general's template. It
//! is written to `CampaignProgress.dat` in the user directory. Not done: the challenge game's
//! slot list, which version 4 of the reference puts in the save (it is rebuilt from the template
//! here), and the rest of the saved game.
//!
//! Tests: the unit tests below, and `tests/retail_campaign.rs` over the installed game.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use zh_assets::client_ini::game::{Campaign, Mission};

/// `GameDifficulty`: the value is the reference's enum number.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Difficulty {
    Easy = 0,
    #[default]
    Normal = 1,
    Hard = 2,
}

impl Difficulty {
    pub fn from_int(n: i32) -> Self {
        match n {
            0 => Difficulty::Easy,
            2 => Difficulty::Hard,
            _ => Difficulty::Normal,
        }
    }
}

/// The reference's `INVALID_MISSION_NUMBER`.
pub const INVALID_MISSION_NUMBER: i32 = -1;

/// The file the position is kept in, in the user directory.
pub const PROGRESS_FILE: &str = "CampaignProgress.dat";

/// `CampaignManager::xfer`'s current version.
const PROGRESS_VERSION: u8 = 5;

/// The state of `TheCampaignManager`.
#[derive(Debug, Clone, Default)]
pub struct CampaignManager {
    /// The campaigns, by lower-cased name (`m_campaignList`).
    campaigns: BTreeMap<String, Campaign>,
    current_campaign: Option<String>,
    current_mission: Option<String>,
    /// `m_victorious`: what the last `Victory` or `Defeat` script said.
    pub victorious: bool,
    /// `m_currentRankPoints`.
    pub rank_points: i32,
    /// `m_difficulty`.
    pub difficulty: Difficulty,
    /// `m_xferChallengeGeneralsPlayerTemplateNum`: the general the challenge is played as.
    pub challenge_template: i32,
}

/// What a campaign keeps on disk: [`CampaignManager::progress`] and back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Progress {
    pub campaign: String,
    pub mission: String,
    pub rank_points: i32,
    pub difficulty: Difficulty,
    pub is_challenge: bool,
    pub challenge_template: i32,
}

impl CampaignManager {
    /// `CampaignManager::init`: the campaigns of the INI files. A later block of the same name
    /// replaces an earlier one, and a mission repeated in a campaign is replaced and moved to the
    /// end (`newMission`).
    pub fn new(campaigns: &BTreeMap<String, Campaign>) -> Self {
        let mut m = Self::default();
        for (name, c) in campaigns {
            let name = name.to_ascii_lowercase();
            let mut campaign = Campaign {
                name: name.clone(),
                ..c.clone()
            };
            campaign.missions.clear();
            for mission in &c.missions {
                let lower = mission.name.to_ascii_lowercase();
                campaign.missions.retain(|x| x.name != lower);
                campaign.missions.push(Mission {
                    name: lower,
                    ..mission.clone()
                });
            }
            m.campaigns.insert(name, campaign);
        }
        m
    }

    /// A campaign by name, any case.
    pub fn campaign(&self, name: &str) -> Option<&Campaign> {
        self.campaigns.get(&name.to_ascii_lowercase())
    }

    pub fn campaign_names(&self) -> impl Iterator<Item = &str> {
        self.campaigns.keys().map(String::as_str)
    }

    /// `getCurrentCampaign`.
    pub fn current_campaign(&self) -> Option<&Campaign> {
        self.campaign(self.current_campaign.as_deref()?)
    }

    /// `getCurrentMission`.
    pub fn current_mission(&self) -> Option<&Mission> {
        let name = self.current_mission.as_deref()?;
        self.current_campaign()?
            .missions
            .iter()
            .find(|m| m.name == name)
    }

    /// `Campaign::getNextMission`: the mission named `NextMission` (`None` for `current` is the
    /// first mission). Missing or empty names end the campaign.
    pub fn next_of(campaign: &Campaign, current: Option<&str>) -> Option<String> {
        let name = match current {
            None => campaign.first_mission.to_ascii_lowercase(),
            Some(c) => campaign
                .missions
                .iter()
                .find(|m| m.name == c)?
                .next_mission
                .to_ascii_lowercase(),
        };
        if name.is_empty() {
            return None;
        }
        campaign
            .missions
            .iter()
            .find(|m| m.name == name)
            .map(|m| m.name.clone())
    }

    /// `setCampaign`: the first mission of the campaign. An unknown name (and the empty one)
    /// leaves no campaign and resets the rank points and the difficulty.
    pub fn set_campaign(&mut self, name: &str) {
        let lower = name.to_ascii_lowercase();
        if let Some(c) = self.campaigns.get(&lower) {
            self.current_mission = Self::next_of(c, None);
            self.current_campaign = Some(lower);
            return;
        }
        self.current_campaign = None;
        self.current_mission = None;
        self.rank_points = 0;
        self.difficulty = Difficulty::Normal;
    }

    /// `setCampaignAndMission`: an empty mission is `setCampaign`; an unknown campaign changes
    /// nothing, an unknown mission leaves the campaign with no mission.
    pub fn set_campaign_and_mission(&mut self, campaign: &str, mission: &str) {
        if mission.is_empty() {
            return self.set_campaign(campaign);
        }
        let lower = campaign.to_ascii_lowercase();
        if let Some(c) = self.campaigns.get(&lower) {
            let mission = mission.to_ascii_lowercase();
            self.current_mission = c
                .missions
                .iter()
                .find(|m| m.name == mission)
                .map(|m| m.name.clone());
            self.current_campaign = Some(lower);
        }
    }

    /// `gotoNextMission`: `None` after the last mission.
    pub fn goto_next_mission(&mut self) -> Option<&Mission> {
        let campaign = self.current_campaign()?;
        let current = self.current_mission.clone()?;
        self.current_mission = Self::next_of(campaign, Some(&current));
        self.current_mission()
    }

    /// `getCurrentMap`: the map file of the current mission, empty when there is none.
    pub fn current_map(&self) -> String {
        self.current_mission()
            .map(|m| m.map_name.clone())
            .unwrap_or_default()
    }

    /// `getCurrentMissionNumber`: the position among the campaign's missions as listed, from 0.
    pub fn current_mission_number(&self) -> i32 {
        let (Some(c), Some(name)) = (self.current_campaign(), self.current_mission.as_deref())
        else {
            return INVALID_MISSION_NUMBER;
        };
        c.missions
            .iter()
            .position(|m| m.name == name)
            .map_or(INVALID_MISSION_NUMBER, |i| i as i32)
    }

    /// The missions of the current campaign in play order: the chain from the first mission.
    pub fn mission_order(&self) -> Vec<String> {
        let Some(c) = self.current_campaign() else {
            return Vec::new();
        };
        let mut out = Vec::new();
        let mut at = Self::next_of(c, None);
        while let Some(name) = at {
            if out.contains(&name) {
                break;
            }
            at = Self::next_of(c, Some(&name));
            out.push(name);
        }
        out
    }

    pub fn is_challenge(&self) -> bool {
        self.current_campaign()
            .is_some_and(|c| c.is_challenge_campaign != 0)
    }

    /// The part of the manager a save keeps; `None` with no campaign.
    pub fn progress(&self) -> Option<Progress> {
        Some(Progress {
            campaign: self.current_campaign.clone()?,
            mission: self.current_mission.clone().unwrap_or_default(),
            rank_points: self.rank_points,
            difficulty: self.difficulty,
            is_challenge: self.is_challenge(),
            challenge_template: self.challenge_template,
        })
    }

    /// What `xfer` does when loading: the campaign and mission are looked up again.
    pub fn restore(&mut self, p: &Progress) {
        self.set_campaign_and_mission(&p.campaign, &p.mission);
        self.rank_points = p.rank_points;
        self.difficulty = p.difficulty;
        self.challenge_template = p.challenge_template;
    }

    /// `CampaignProgress.dat` in `user_dir`.
    pub fn progress_path(user_dir: &str) -> PathBuf {
        Path::new(user_dir).join(PROGRESS_FILE)
    }

    /// Writes the position (nothing is written with no campaign).
    pub fn save(&self, user_dir: &str) -> std::io::Result<()> {
        match self.progress() {
            Some(p) => std::fs::write(Self::progress_path(user_dir), p.to_bytes()),
            None => Ok(()),
        }
    }

    /// The saved position, if there is a readable one.
    pub fn load_progress(user_dir: &str) -> Option<Progress> {
        Progress::from_bytes(&std::fs::read(Self::progress_path(user_dir)).ok()?)
    }
}

impl Progress {
    /// `CampaignManager::xfer` in save mode, version 5: the version byte, the campaign and the
    /// mission as length-prefixed strings, the rank points, the difficulty (four bytes,
    /// `xferUser`), the challenge flag and the template number.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = vec![PROGRESS_VERSION];
        for s in [&self.campaign, &self.mission] {
            let b = s.as_bytes();
            out.push(b.len().min(255) as u8);
            out.extend_from_slice(&b[..b.len().min(255)]);
        }
        out.extend_from_slice(&self.rank_points.to_le_bytes());
        out.extend_from_slice(&(self.difficulty as i32).to_le_bytes());
        out.push(self.is_challenge as u8);
        out.extend_from_slice(&self.challenge_template.to_le_bytes());
        out
    }

    /// Reads what [`Progress::to_bytes`] wrote; versions 1 to 4 lack the later fields, as in the
    /// reference.
    pub fn from_bytes(bytes: &[u8]) -> Option<Self> {
        struct Cursor<'b>(&'b [u8]);
        impl<'b> Cursor<'b> {
            fn take(&mut self, n: usize) -> Option<&'b [u8]> {
                let (head, rest) = self.0.split_at_checked(n)?;
                self.0 = rest;
                Some(head)
            }
            fn int(&mut self) -> Option<i32> {
                let b = self.take(4)?;
                Some(i32::from_le_bytes([b[0], b[1], b[2], b[3]]))
            }
            fn string(&mut self) -> Option<String> {
                let len = self.take(1)?[0] as usize;
                Some(String::from_utf8_lossy(self.take(len)?).into_owned())
            }
        }
        let mut c = Cursor(bytes);
        let version = c.take(1)?[0];
        if version == 0 || version > PROGRESS_VERSION {
            return None;
        }
        let campaign = c.string()?;
        let mission = c.string()?;
        let rank_points = if version >= 2 { c.int()? } else { 0 };
        let difficulty = if version >= 3 {
            Difficulty::from_int(c.int()?)
        } else {
            Difficulty::Normal
        };
        let is_challenge = version >= 4 && c.take(1)?[0] != 0;
        let challenge_template = if version >= 5 { c.int()? } else { 0 };
        Some(Self {
            campaign,
            mission,
            rank_points,
            difficulty,
            is_challenge,
            challenge_template,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mission(name: &str, next: &str, map: &str) -> Mission {
        Mission {
            name: name.into(),
            next_mission: next.into(),
            map_name: map.into(),
            ..Mission::default()
        }
    }

    fn manager() -> CampaignManager {
        let mut campaigns = BTreeMap::new();
        // Listed out of order: the chain decides the order, not the listing.
        campaigns.insert(
            "USA".to_owned(),
            Campaign {
                name: "USA".into(),
                first_mission: "Mission01".into(),
                missions: vec![
                    mission("Mission03", "", "Maps\\Three\\Three.map"),
                    mission("Mission01", "Mission02", "Maps\\One\\One.map"),
                    mission("Mission02", "Mission03", "Maps\\Two\\Two.map"),
                ],
                ..Campaign::default()
            },
        );
        CampaignManager::new(&campaigns)
    }

    #[test]
    fn the_missions_run_in_the_chain_from_the_first() {
        let mut m = manager();
        assert!(m.current_campaign().is_none());
        m.set_campaign("usa");
        assert_eq!(m.mission_order(), ["mission01", "mission02", "mission03"]);
        assert_eq!(m.current_map(), "Maps\\One\\One.map");
        assert_eq!(m.current_mission_number(), 1, "the listing's position");
        assert_eq!(m.goto_next_mission().unwrap().name, "mission02");
        assert_eq!(m.goto_next_mission().unwrap().name, "mission03");
        assert!(m.goto_next_mission().is_none());
        assert_eq!(m.current_map(), "", "no map after the last mission");
        assert_eq!(m.current_mission_number(), INVALID_MISSION_NUMBER);
    }

    #[test]
    fn an_unknown_campaign_clears_the_state() {
        let mut m = manager();
        m.set_campaign("USA");
        m.rank_points = 9;
        m.difficulty = Difficulty::Hard;
        m.set_campaign("");
        assert!(m.current_campaign().is_none() && m.current_mission().is_none());
        assert_eq!((m.rank_points, m.difficulty), (0, Difficulty::Normal));
    }

    #[test]
    fn progress_round_trips_through_its_file() {
        let mut m = manager();
        m.set_campaign_and_mission("USA", "Mission02");
        m.rank_points = 7;
        m.difficulty = Difficulty::Hard;
        m.challenge_template = 5;
        let dir = std::env::temp_dir().join(format!("zh_campaign_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let dir_s = dir.to_str().unwrap();
        m.save(dir_s).unwrap();
        let p = CampaignManager::load_progress(dir_s).unwrap();
        assert_eq!(p, m.progress().unwrap());
        let mut again = manager();
        again.restore(&p);
        assert_eq!(again.current_mission().unwrap().name, "mission02");
        assert_eq!(
            (again.rank_points, again.difficulty, again.challenge_template),
            (7, Difficulty::Hard, 5)
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_saved_layout_is_the_references() {
        let p = Progress {
            campaign: "usa".into(),
            mission: "m1".into(),
            rank_points: 3,
            difficulty: Difficulty::Easy,
            is_challenge: false,
            challenge_template: 0,
        };
        let b = p.to_bytes();
        assert_eq!(&b[..8], &[5, 3, b'u', b's', b'a', 2, b'm', b'1']);
        assert_eq!(b.len(), 8 + 4 + 4 + 1 + 4);
        assert!(Progress::from_bytes(&b[..10]).is_none(), "cut short");
        assert!(Progress::from_bytes(&[9, 0, 0]).is_none(), "a newer version");
    }
}

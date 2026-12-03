//! `Eva`: the announcer's queue (`vendor/GeneralsX/GeneralsMD/Code/GameEngine/Source/GameClient/
//! Eva.cpp`).
//!
//! The game says "should play" for a message (`TheEva->setShouldPlay`); each client frame
//! `Eva::update` turns the messages that are due (not played within `TimeBetweenChecksMS`) into
//! checks, drops the ones that played and the ones that waited longer than `ExpirationTimeMS`,
//! and, when the announcer is not speaking, plays the waiting check with the highest priority,
//! choosing at random among the sounds of the local player's side.

use std::collections::{BTreeMap, BTreeSet};

use zh_assets::client_ini::game::EvaCheckInfo;

/// One message in the queue (`EvaCheck`).
#[derive(Debug, Clone)]
struct Check {
    message: String,
    triggered_on: u32,
    next_check: u32,
    already_played: bool,
}

/// What the game tells the announcer each frame.
pub struct EvaFrame<'a> {
    pub frame: u32,
    /// The local (or observed) player's side, as `Player::getSide`: "America", "China", "GLA".
    pub side: &'a str,
    /// `!getEnergy()->hasSufficientPower()`.
    pub low_power: bool,
    /// `m_evaSpeech.isCurrentlyPlaying()`.
    pub speech_playing: bool,
}

/// `Eva`.
#[derive(Debug, Default)]
pub struct Eva {
    /// The `EvaEvent` blocks, by lower case message name.
    infos: BTreeMap<String, EvaCheckInfo>,
    checks: Vec<Check>,
    should_play: BTreeSet<String>,
    pub enabled: bool,
    /// The messages played, in order, for tests and the headless report.
    pub played: Vec<String>,
}

impl Eva {
    pub fn new(events: &BTreeMap<String, EvaCheckInfo>) -> Self {
        Eva {
            infos: events
                .iter()
                .map(|(k, v)| (k.to_ascii_lowercase(), v.clone()))
                .collect(),
            enabled: true,
            ..Eva::default()
        }
    }

    /// `setShouldPlay`: the message is wanted at the next update.
    pub fn set_should_play(&mut self, message: &str) {
        self.should_play.insert(message.to_ascii_lowercase());
    }

    /// `reset`.
    pub fn reset(&mut self) {
        self.checks.clear();
        self.should_play.clear();
        self.enabled = true;
    }

    /// `Eva::update`: the sound event to play now, if the announcer is free and a message is
    /// waiting. `pick(n)` chooses an index below `n` (the client random stream).
    pub fn update(
        &mut self,
        now: &EvaFrame<'_>,
        pick: &mut dyn FnMut(usize) -> usize,
    ) -> Option<String> {
        if !self.enabled || now.frame < 2 {
            return None;
        }
        let frame = now.frame;
        let messages: Vec<String> = self.infos.keys().cloned().collect();
        for message in messages {
            if self.checks.iter().any(|c| c.message == message) {
                continue;
            }
            let wanted = if message == "lowpower" {
                now.low_power
            } else {
                self.should_play.remove(&message)
            };
            if !wanted {
                continue;
            }
            let info = &self.infos[&message];
            self.checks.push(Check {
                message,
                triggered_on: frame,
                next_check: frame + info.frames_between_checks,
                already_played: false,
            });
        }
        // `processPlayingMessages`.
        let infos = &self.infos;
        self.checks.retain(|c| {
            let info = &infos[&c.message];
            !((c.next_check <= frame + 1 && c.already_played)
                || (c.triggered_on + info.frames_to_expire <= frame && !c.already_played))
        });
        self.should_play.clear();
        if self.checks.is_empty() || now.speech_playing {
            return None;
        }
        let mut best: Option<usize> = None;
        let mut highest = 0;
        for (i, c) in self.checks.iter().enumerate() {
            let priority = self.infos[&c.message].priority;
            if priority > highest && !c.already_played {
                best = Some(i);
                highest = priority;
            }
        }
        let i = best?;
        let info = &self.infos[&self.checks[i].message];
        let sounds = info
            .eva_side_sounds
            .iter()
            .find(|s| s.side.eq_ignore_ascii_case(now.side))
            .map(|s| &s.sound_names)
            .filter(|n| !n.is_empty());
        let event = sounds.map(|n| n[pick(n.len()).min(n.len() - 1)].clone());
        let frames_between = info.frames_between_checks;
        let check = &mut self.checks[i];
        check.already_played = true;
        check.next_check = frame + frames_between;
        let message = check.message.clone();
        let event = event?;
        self.played.push(message);
        Some(event)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use zh_assets::client_ini::game::EvaSideSounds;

    fn info(message: &str, priority: u32, between: u32, expire: u32) -> (String, EvaCheckInfo) {
        let mut i = EvaCheckInfo::new(message);
        i.priority = priority;
        i.frames_between_checks = between;
        i.frames_to_expire = expire;
        i.eva_side_sounds = vec![EvaSideSounds {
            side: "America".into(),
            sound_names: vec![format!("{message}A"), format!("{message}B")],
        }];
        (message.to_ascii_lowercase(), i)
    }

    fn frame(frame: u32, speech: bool) -> EvaFrame<'static> {
        EvaFrame {
            frame,
            side: "America",
            low_power: false,
            speech_playing: speech,
        }
    }

    #[test]
    fn the_highest_priority_message_plays_first_and_waits_for_the_speaker() {
        let events = BTreeMap::from([
            info("BaseUnderAttack", 5, 900, 150),
            info("UnitLost", 2, 900, 150),
        ]);
        let mut eva = Eva::new(&events);
        eva.set_should_play("UNITLOST");
        eva.set_should_play("BASEUNDERATTACK");
        let mut first = |_: usize| 1;
        assert_eq!(
            eva.update(&frame(10, true), &mut first),
            None,
            "the speaker is busy"
        );
        // The flags were consumed by the update, the checks wait.
        let got = eva.update(&frame(11, false), &mut first);
        assert_eq!(got.as_deref(), Some("BaseUnderAttackB"));
        let got = eva.update(&frame(12, false), &mut first);
        assert_eq!(got.as_deref(), Some("UnitLostB"));
        assert_eq!(eva.played, ["baseunderattack", "unitlost"]);
    }

    #[test]
    fn a_message_is_not_repeated_within_its_time_and_expires_when_it_waits_too_long() {
        let events = BTreeMap::from([info("UnitLost", 2, 100, 20)]);
        let mut eva = Eva::new(&events);
        let mut pick = |_: usize| 0;
        eva.set_should_play("unitlost");
        assert!(eva.update(&frame(10, false), &mut pick).is_some());
        eva.set_should_play("unitlost");
        assert!(
            eva.update(&frame(50, false), &mut pick).is_none(),
            "100 frames between"
        );
        // After the time between checks it can be asked for again.
        eva.set_should_play("unitlost");
        let _ = eva.update(&frame(111, false), &mut pick);
        eva.set_should_play("unitlost");
        assert!(eva.update(&frame(115, false), &mut pick).is_some());
        // A message that waited past its expiry is dropped without playing.
        let mut eva = Eva::new(&events);
        eva.set_should_play("unitlost");
        assert!(eva.update(&frame(10, true), &mut pick).is_none());
        assert!(eva.update(&frame(40, false), &mut pick).is_none());
        assert!(eva.played.is_empty());
    }

    #[test]
    fn low_power_plays_while_the_power_is_short() {
        let events = BTreeMap::from([info("LowPower", 3, 50, 100)]);
        let mut eva = Eva::new(&events);
        let mut pick = |_: usize| 0;
        let mut f = frame(5, false);
        f.low_power = true;
        assert_eq!(eva.update(&f, &mut pick).as_deref(), Some("LowPowerA"));
        let mut f = frame(20, false);
        f.low_power = true;
        assert!(
            eva.update(&f, &mut pick).is_none(),
            "not again before 50 frames"
        );
    }

    #[test]
    fn another_side_has_no_line() {
        let events = BTreeMap::from([info("UnitLost", 2, 100, 20)]);
        let mut eva = Eva::new(&events);
        eva.set_should_play("unitlost");
        let mut f = frame(10, false);
        f.side = "China";
        assert!(eva.update(&f, &mut |_| 0).is_none());
    }
}

//! `FiringTracker::shotFired` reads the fired weapon's next shot frame after the faerie
//! fire bonus has moved it.
//!
//! `FiringTracker::shotFired`
//! (`vendor/GeneralsX/GeneralsMD/Code/GameEngine/Source/GameLogic/Object/FiringTracker.cpp`
//! lines 85-127) first sets or clears `WEAPONBONUSCONDITION_TARGET_FAERIE_FIRE`, which
//! changes the rate of fire and so the weapon's `m_whenWeCanFireAgain`, and only then
//! takes `weaponFired->getPossibleNextShotFrame() + coast` as the frame to start the
//! cool-down. The port took the frame from a copy made before the call, so a minigunner
//! shooting a marked target woke its tracker three frames late (`g1_178`, frame 19486).

use zh_common::types::{Bool, NameKeyType, ObjectId, UnsignedInt, UpdateSleepTime, FALSE, TRUE};
use zh_logic::combat::firing_tracker::{FiredWeaponInfo, FiringTracker, FiringTrackerHost};
use zh_logic::gamelogic::global_data::WeaponBonusConditionType;
use zh_logic::rules::model_state::ModelConditionFlags;

struct Host {
    faerie: bool,
    next_shot: UnsignedInt,
    wake: Option<UnsignedInt>,
}

impl FiringTrackerHost for Host {
    fn current_frame(&self) -> UnsignedInt {
        19485
    }
    fn object_id(&self) -> ObjectId {
        ObjectId(3491)
    }
    fn victim_has_faerie_fire(&self, _victim_id: ObjectId) -> Bool {
        TRUE
    }
    fn test_weapon_bonus_condition(&self, cond: WeaponBonusConditionType) -> Bool {
        if cond == WeaponBonusConditionType::TargetFaerieFire && self.faerie {
            TRUE
        } else {
            FALSE
        }
    }
    fn set_weapon_bonus_condition(&mut self, cond: WeaponBonusConditionType) {
        if cond == WeaponBonusConditionType::TargetFaerieFire {
            // The faster rate of fire brings the next shot forward.
            self.faerie = true;
            self.next_shot = 19492;
        }
    }
    fn clear_weapon_bonus_condition(&mut self, _cond: WeaponBonusConditionType) {}
    fn clear_and_set_model_condition_flags(
        &mut self,
        _clr: &ModelConditionFlags,
        _set: &ModelConditionFlags,
    ) {
    }
    fn reload_all_ammo(&mut self, _now: Bool) {}
    fn is_audio_playing(&self, _handle: UnsignedInt) -> Bool {
        FALSE
    }
    fn add_fire_sound(&mut self, _sound_key: NameKeyType, _object_id: ObjectId) -> UnsignedInt {
        0
    }
    fn add_rapid_fire_voice(&mut self, _object_id: ObjectId) -> UnsignedInt {
        0
    }
    fn remove_audio_event(&mut self, _handle: UnsignedInt) {}
    fn set_wake_frame(&mut self, wake_delay: UpdateSleepTime) {
        self.wake = Some(wake_delay.0);
    }
    fn current_weapon_possible_next_shot_frame(&self) -> Option<UnsignedInt> {
        Some(self.next_shot)
    }
}

#[test]
fn cooldown_starts_from_the_next_shot_the_bonus_left() {
    let mut host = Host {
        faerie: false,
        next_shot: 19495,
        wake: None,
    };
    let fired = FiredWeaponInfo {
        auto_reload_when_idle_frames: 0,
        continuous_fire_coast_frames: 30,
        possible_next_shot_frame: 19495,
        continuous_fire_one_shots_needed: 5,
        continuous_fire_two_shots_needed: 10,
        fire_sound_loop_time: 0,
        fire_sound_key: NameKeyType::INVALID,
    };
    let mut tracker = FiringTracker::new(NameKeyType::INVALID, 19485);
    tracker.shot_fired(&mut host, &fired, ObjectId(4000));
    assert_eq!(tracker.frame_to_start_cooldown(), 19522);
    assert_eq!(host.wake, Some(37));
}

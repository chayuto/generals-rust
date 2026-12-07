//! What the simulation reads of `W3DModelDrawModuleData`: the condition states with
//! their models, animations and bone names (`buildFieldParse`,
//! `parseConditionState`, `parseAnimation`, `parseWeaponBoneName`,
//! `parseBoneNameKey` in `W3DModelDraw.cpp`).
//!
//! No name keys are made here; `ModuleRegistry` interns them as it skips the block.
//! Keys are kept as the lower-case names they intern (two keys are equal when their
//! names are). Transition states are kept for the client's `setModelState`
//! (`crates/zh_client_core`); logic queries go through `findBestInfo`.
//!
//! This is device code with no packet. Golden test:
//! `crates/zh_logic/tests/data/golden_model_bones.rs`.

use zh_common::ini::{IniError, IniReader, SEPS_DEFAULT};
use zh_common::types::{Int, NameKeyType, Real, UnsignedInt};

use crate::arena::FacetMask;
use crate::modules::module::{ModuleData, StubModuleData};
use crate::player::sparse_match_finder::{SparseMatchFinder, SparseMatchable};
use crate::rules::model_state::{ModelConditionFlags, MODEL_CONDITION_NAMES};
use crate::scheduler::SleepyUpdatePhase;

/// `WEAPONSLOT_COUNT`.
pub const WEAPON_SLOTS: usize = 3;
/// `MAX_TURRETS`.
pub const MAX_TURRETS: usize = 2;

const WEAPON_SLOT_NAMES: [&str; WEAPON_SLOTS] = ["PRIMARY", "SECONDARY", "TERTIARY"];

const ANIM_FLAG_NAMES: [&str; 10] = [
    "RANDOMSTART",
    "START_FRAME_FIRST",
    "START_FRAME_LAST",
    "ADJUST_HEIGHT_BY_CONSTRUCTION_PERCENT",
    "PRISTINE_BONE_POS_IN_FINAL_FRAME",
    "MAINTAIN_FRAME_ACROSS_STATES",
    "RESTART_ANIM_WHEN_COMPLETE",
    "MAINTAIN_FRAME_ACROSS_STATES2",
    "MAINTAIN_FRAME_ACROSS_STATES3",
    "MAINTAIN_FRAME_ACROSS_STATES4",
];
const PRISTINE_BONE_POS_IN_FINAL_FRAME: UnsignedInt = 1 << 4;

/// `TheAnimModeNames`, in `RenderObjClass::AnimMode` order.
const ANIM_MODE_NAMES: [&str; 6] = [
    "MANUAL",
    "LOOP",
    "ONCE",
    "LOOP_PINGPONG",
    "LOOP_BACKWARDS",
    "ONCE_BACKWARDS",
];
/// `RenderObjClass::ANIM_MODE_ONCE`.
const ANIM_MODE_ONCE: Int = 2;

/// The `ModelConditionInfo::m_flags` bits (`ACBitsNames`).
pub mod anim_flags {
    use zh_common::types::UnsignedInt;
    pub const RANDOMIZE_START_FRAME: UnsignedInt = 1 << 0;
    pub const START_FRAME_FIRST: UnsignedInt = 1 << 1;
    pub const START_FRAME_LAST: UnsignedInt = 1 << 2;
    pub const ADJUST_HEIGHT_BY_CONSTRUCTION_PERCENT: UnsignedInt = 1 << 3;
    pub const PRISTINE_BONE_POS_IN_FINAL_FRAME: UnsignedInt = 1 << 4;
    pub const MAINTAIN_FRAME_ACROSS_STATES: UnsignedInt = 1 << 5;
    pub const RESTART_ANIM_WHEN_COMPLETE: UnsignedInt = 1 << 6;
    pub const MAINTAIN_FRAME_ACROSS_STATES2: UnsignedInt = 1 << 7;
    pub const MAINTAIN_FRAME_ACROSS_STATES3: UnsignedInt = 1 << 8;
    pub const MAINTAIN_FRAME_ACROSS_STATES4: UnsignedInt = 1 << 9;
    /// `ALL_MAINTAIN_FRAME_FLAGS`.
    pub const ALL_MAINTAIN_FRAME_FLAGS: UnsignedInt = MAINTAIN_FRAME_ACROSS_STATES
        | MAINTAIN_FRAME_ACROSS_STATES2
        | MAINTAIN_FRAME_ACROSS_STATES3
        | MAINTAIN_FRAME_ACROSS_STATES4;
}

/// The draw modules derived from `W3DModelDraw`.
pub const MODEL_DRAW_MODULES: [&str; 11] = [
    "W3DModelDraw",
    "W3DTankDraw",
    "W3DTruckDraw",
    "W3DTankTruckDraw",
    "W3DPoliceCarDraw",
    "W3DOverlordTankDraw",
    "W3DOverlordTruckDraw",
    "W3DOverlordAircraftDraw",
    "W3DScienceModelDraw",
    "W3DSupplyDraw",
    "W3DDependencyModelDraw",
];

/// The bone names of one weapon slot; empty when not given.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WeaponSlotBones {
    pub fire_fx: String,
    pub recoil: String,
    pub muzzle_flash: String,
    pub launch: String,
}

/// `ModelConditionInfo::TurretInfo`, the parts read from INI.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TurretSpec {
    /// Empty for `NAMEKEY_INVALID`.
    pub angle_bone: String,
    pub pitch_bone: String,
    pub art_angle: Real,
    pub art_pitch: Real,
}

/// One `ModelConditionInfo`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ModelConditionBoneSpec {
    pub conditions_yes: Vec<ModelConditionFlags>,
    /// Lower case; empty for `NONE`.
    pub model_name: String,
    /// `m_animations.front()`.
    pub first_animation: Option<String>,
    /// `m_animations`, lower case, in order, each as often as its repeat count says.
    pub animations: Vec<String>,
    /// For each of `animations`: `W3DAnimationInfo::isIdleAnim`.
    pub animation_idle: Vec<bool>,
    /// For each of `animations`: `W3DAnimationInfo::getDistanceCovered`.
    pub animation_distance: Vec<Real>,
    /// `AnimationMode` as an index into `TheAnimModeNames` (`ONCE` when not given).
    anim_mode: Option<Int>,
    /// `AnimationSpeedFactorRange`; `1 1` when not given.
    anim_speed_range: Option<(Real, Real)>,
    /// `m_transitionKey`; empty for `NAMEKEY_INVALID`.
    pub transition_key: String,
    /// `m_allowToFinishKey`; empty for `NAMEKEY_INVALID`.
    pub allow_to_finish_key: String,
    flags: UnsignedInt,
    /// `m_publicBones`, without the module's `ExtraPublicBone`s.
    pub public_bones: Vec<String>,
    /// `m_particleSysBones`: each `ParticleSysBone` as the lower-case bone name and the
    /// particle system template's name (`None` is kept as written). The client makes the
    /// systems (`W3DModelDraw::recalcBonesForClientParticleSystems`); the logic only parses them.
    pub particle_bones: Vec<(String, String)>,
    pub weapons: [WeaponSlotBones; WEAPON_SLOTS],
    pub turrets: [TurretSpec; MAX_TURRETS],
    anims_copied_from_default: bool,
    /// `m_hideShowVec`: each `HideSubObject` / `ShowSubObject` name, lower case, and whether it
    /// hides, in the order first named (`parseShowHideSubObject`; `None` empties it).
    pub hide_show: Vec<(String, bool)>,
}

impl ModelConditionBoneSpec {
    /// `PRISTINE_BONE_POS_IN_FINAL_FRAME`.
    pub fn pristine_bones_in_final_frame(&self) -> bool {
        self.flags & PRISTINE_BONE_POS_IN_FINAL_FRAME != 0
    }

    /// `m_flags` (see [`anim_flags`]).
    pub fn flags(&self) -> UnsignedInt {
        self.flags
    }

    /// `m_mode`, a `RenderObjClass::AnimMode` value.
    pub fn anim_mode(&self) -> Int {
        self.anim_mode.unwrap_or(ANIM_MODE_ONCE)
    }

    /// `m_animMinSpeedFactor` and `m_animMaxSpeedFactor`.
    pub fn anim_speed_range(&self) -> (Real, Real) {
        self.anim_speed_range.unwrap_or((1.0, 1.0))
    }

    /// `addPublicBone`.
    fn add_public_bone(&mut self, name: &str) {
        add_public_bone(&mut self.public_bones, name);
    }
}

/// `parseShowHideSubObject`: every name on the line, lower case; a name already listed only
/// changes whether it hides. `None` first empties the list.
fn parse_show_hide_sub_object(
    list: &mut Vec<(String, bool)>,
    ini: &mut IniReader<'_>,
    hide: bool,
) -> Result<(), IniError> {
    let mut name = ini.next_ascii_string()?.to_ascii_lowercase();
    if name == "none" {
        list.clear();
        return Ok(());
    }
    while !name.is_empty() {
        let mut found = false;
        for entry in list.iter_mut().filter(|e| e.0 == name) {
            entry.1 = hide;
            found = true;
        }
        if !found {
            list.push((name, hide));
        }
        name = ini.next_ascii_string()?.to_ascii_lowercase();
    }
    Ok(())
}

/// `ModelConditionInfo::addPublicBone`.
pub fn add_public_bone(list: &mut Vec<String>, name: &str) {
    if name.is_empty() || name.eq_ignore_ascii_case("none") {
        return;
    }
    let name = name.to_ascii_lowercase();
    if !list.contains(&name) {
        list.push(name);
    }
}

impl SparseMatchable<ModelConditionFlags> for ModelConditionBoneSpec {
    fn get_conditions_yes_count(&self) -> Int {
        self.conditions_yes.len() as Int
    }

    fn get_nth_conditions_yes(&self, i: Int) -> &ModelConditionFlags {
        &self.conditions_yes[i as usize]
    }
}

/// A `TransitionState`: its `buildTransitionSig(from, to)` and `ModelConditionInfo`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TransitionSpec {
    pub from: String,
    pub to: String,
    pub info: ModelConditionBoneSpec,
}

/// One state of a draw module: a condition state or a transition state. States
/// are identified as the reference does by pointer, so equal ids are one state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StateId {
    Condition(usize),
    Transition(usize),
}

/// The bone related data of one `W3DModelDrawModuleData`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ModelDrawSpec {
    pub extra_public_bones: Vec<String>,
    pub ignore_condition_states: ModelConditionFlags,
    pub default_state: Option<usize>,
    pub condition_states: Vec<ModelConditionBoneSpec>,
    /// `m_transitionMap`: the transition states, by their `(from, to)` key names.
    /// A repeated pair replaces the earlier state, as the map assignment does.
    pub transitions: Vec<TransitionSpec>,
    /// `AttachToBoneInAnotherModule`, lower case.
    pub attach_to_drawable_bone: String,
    /// `W3DSupplyDraw`'s `SupplyBonePrefix` as written; empty for the other draw modules.
    pub supply_bone_prefix: String,
}

impl ModelDrawSpec {
    /// Reads a draw module block up to its `End`.
    pub fn parse(ini: &mut IniReader<'_>) -> Result<Self, IniError> {
        let mut spec = Self::default();
        ini.read_block_fields(|field, ini| match field {
            "DefaultConditionState" => spec.parse_default_state(ini),
            "ConditionState" => spec.parse_state(ini),
            "AliasConditionState" => spec.parse_alias(ini),
            "TransitionState" => spec.parse_transition(ini),
            "ExtraPublicBone" => ini.parse_ascii_string_vector_append(&mut spec.extra_public_bones),
            "IgnoreConditionStates" => spec
                .ignore_condition_states
                .parse_from_ini(ini, &MODEL_CONDITION_NAMES),
            "AttachToBoneInAnotherModule" => {
                spec.attach_to_drawable_bone = ini.next_ascii_string()?.to_ascii_lowercase();
                Ok(())
            }
            "SupplyBonePrefix" => {
                spec.supply_bone_prefix = ini.next_ascii_string()?;
                Ok(())
            }
            _ => Ok(()),
        })?;
        Ok(spec)
    }

    /// `findBestInfo`: the index of the state for these condition flags.
    pub fn find_best_info(&self, conditions: &ModelConditionFlags) -> Option<usize> {
        let mut bits = conditions.clone();
        bits.clear_flags(&self.ignore_condition_states);
        SparseMatchFinder::<ModelConditionBoneSpec, ModelConditionFlags>::find_best_info_slow_index(
            &self.condition_states,
            &bits,
        )
    }

    /// The state with this id.
    pub fn state(&self, id: StateId) -> &ModelConditionBoneSpec {
        match id {
            StateId::Condition(i) => &self.condition_states[i],
            StateId::Transition(i) => &self.transitions[i].info,
        }
    }

    /// `findTransitionForSig(buildTransitionSig(from, to))`.
    pub fn find_transition(&self, from: &str, to: &str) -> Option<usize> {
        self.transitions
            .iter()
            .position(|t| t.from == from && t.to == to)
    }

    fn parse_transition(&mut self, ini: &mut IniReader<'_>) -> Result<(), IniError> {
        let from = ini.next_token(SEPS_DEFAULT)?.to_ascii_lowercase();
        let to = ini.next_token(SEPS_DEFAULT)?.to_ascii_lowercase();
        let mut info = match self
            .default_state
            .and_then(|i| self.condition_states.get(i))
        {
            Some(default) => {
                let mut info = default.clone();
                info.anims_copied_from_default = true;
                info.transition_key.clear();
                info.allow_to_finish_key.clear();
                info
            }
            None => ModelConditionBoneSpec::default(),
        };
        ini.read_block_fields(|field, ini| parse_state_field(&mut info, field, ini))?;
        if info.model_name == "none" {
            info.model_name.clear();
        }
        let t = TransitionSpec { from, to, info };
        match self.find_transition(&t.from, &t.to) {
            Some(i) => self.transitions[i] = t,
            None => self.transitions.push(t),
        }
        Ok(())
    }

    // The reference also rejects ill-formed module data (a second default state,
    // repeated or ignored condition bits, a state without a model); retail data has
    // none, and the loader does not judge unported module data.
    fn parse_default_state(&mut self, ini: &mut IniReader<'_>) -> Result<(), IniError> {
        self.default_state = Some(self.condition_states.len());
        let mut info = ModelConditionBoneSpec::default();
        info.conditions_yes.push(ModelConditionFlags::default());
        self.finish_state(ini, info)
    }

    fn parse_state(&mut self, ini: &mut IniReader<'_>) -> Result<(), IniError> {
        let mut info = match self
            .default_state
            .and_then(|i| self.condition_states.get(i))
        {
            Some(default) => {
                let mut info = default.clone();
                info.anims_copied_from_default = true;
                info.conditions_yes.clear();
                info
            }
            None => ModelConditionBoneSpec::default(),
        };
        info.conditions_yes.push(parse_conditions(ini)?);
        self.finish_state(ini, info)
    }

    fn parse_alias(&mut self, ini: &mut IniReader<'_>) -> Result<(), IniError> {
        let conditions = parse_conditions(ini)?;
        if let Some(previous) = self.condition_states.last_mut() {
            previous.conditions_yes.push(conditions);
        }
        Ok(())
    }

    fn finish_state(
        &mut self,
        ini: &mut IniReader<'_>,
        mut info: ModelConditionBoneSpec,
    ) -> Result<(), IniError> {
        ini.read_block_fields(|field, ini| parse_state_field(&mut info, field, ini))?;
        if info.model_name == "none" {
            info.model_name.clear();
        }
        self.condition_states.push(info);
        Ok(())
    }
}

/// The flags of a state line.
fn parse_conditions(ini: &mut IniReader<'_>) -> Result<ModelConditionFlags, IniError> {
    let mut flags = ModelConditionFlags::default();
    flags.parse_from_ini(ini, &MODEL_CONDITION_NAMES)?;
    Ok(flags)
}

fn parse_state_field(
    info: &mut ModelConditionBoneSpec,
    field: &str,
    ini: &mut IniReader<'_>,
) -> Result<(), IniError> {
    match field {
        "Model" => info.model_name = ini.next_ascii_string()?.to_ascii_lowercase(),
        "Turret" => info.turrets[0].angle_bone = bone_name_key(info, ini)?,
        "TurretPitch" => info.turrets[0].pitch_bone = bone_name_key(info, ini)?,
        "AltTurret" => info.turrets[1].angle_bone = bone_name_key(info, ini)?,
        "AltTurretPitch" => info.turrets[1].pitch_bone = bone_name_key(info, ini)?,
        "TurretArtAngle" => ini.parse_angle_real(&mut info.turrets[0].art_angle)?,
        "TurretArtPitch" => ini.parse_angle_real(&mut info.turrets[0].art_pitch)?,
        "AltTurretArtAngle" => ini.parse_angle_real(&mut info.turrets[1].art_angle)?,
        "AltTurretArtPitch" => ini.parse_angle_real(&mut info.turrets[1].art_pitch)?,
        "ParticleSysBone" => {
            let bone = ini.next_ascii_string()?.to_ascii_lowercase();
            let system = ini.next_token(SEPS_DEFAULT)?.to_owned();
            info.particle_bones.push((bone, system));
        }
        "WeaponFireFXBone" => {
            let (slot, name) = weapon_bone_name(info, ini)?;
            info.weapons[slot].fire_fx = name;
        }
        "WeaponRecoilBone" => {
            let (slot, name) = weapon_bone_name(info, ini)?;
            info.weapons[slot].recoil = name;
        }
        "WeaponMuzzleFlash" => {
            let (slot, name) = weapon_bone_name(info, ini)?;
            info.weapons[slot].muzzle_flash = name;
        }
        "WeaponLaunchBone" => {
            let (slot, name) = weapon_bone_name(info, ini)?;
            info.weapons[slot].launch = name;
        }
        // Only its public bone matters here.
        "WeaponHideShowBone" => {
            weapon_bone_name(info, ini)?;
        }
        "Animation" | "IdleAnimation" => {
            let name = ini.next_ascii_string()?.to_ascii_lowercase();
            // `<distance covered> <times to repeat>`: a repeat count weights the random
            // choice among a state's animations by listing the animation that often.
            let distance = match ini.next_token_or_null(SEPS_DEFAULT) {
                Some(t) => IniReader::scan_real(t)?,
                None => 0.0,
            };
            let repeat = ini
                .next_token_or_null(SEPS_DEFAULT)
                .map_or(1, |t| IniReader::scan_int(t).unwrap_or(0))
                .max(1);
            if info.anims_copied_from_default {
                info.anims_copied_from_default = false;
                info.first_animation = None;
                info.animations.clear();
                info.animation_idle.clear();
                info.animation_distance.clear();
            }
            if !name.is_empty() && name != "none" {
                if info.first_animation.is_none() {
                    info.first_animation = Some(name.clone());
                }
                for _ in 0..repeat {
                    info.animations.push(name.clone());
                    info.animation_idle.push(field == "IdleAnimation");
                    info.animation_distance.push(distance);
                }
            }
        }
        "TransitionKey" => info.transition_key = ini.next_token(SEPS_DEFAULT)?.to_ascii_lowercase(),
        "WaitForStateToFinishIfPossible" => {
            info.allow_to_finish_key = ini.next_token(SEPS_DEFAULT)?.to_ascii_lowercase()
        }
        "AnimationMode" => {
            info.anim_mode = Some(IniReader::scan_index_list(
                ini.next_token(SEPS_DEFAULT)?,
                &ANIM_MODE_NAMES,
            )?)
        }
        "AnimationSpeedFactorRange" => {
            let lo = IniReader::scan_real(ini.next_token(SEPS_DEFAULT)?)?;
            let hi = IniReader::scan_real(ini.next_token(SEPS_DEFAULT)?)?;
            info.anim_speed_range = Some((lo, hi));
        }
        "Flags" => ini.parse_bit_string32(&mut info.flags, &ANIM_FLAG_NAMES)?,
        "ShowSubObject" => parse_show_hide_sub_object(&mut info.hide_show, ini, false)?,
        "HideSubObject" => parse_show_hide_sub_object(&mut info.hide_show, ini, true)?,
        _ => {}
    }
    Ok(())
}

/// `parseBoneNameKey`.
fn bone_name_key(
    info: &mut ModelConditionBoneSpec,
    ini: &mut IniReader<'_>,
) -> Result<String, IniError> {
    let name = ini.next_token(SEPS_DEFAULT)?.to_ascii_lowercase();
    info.add_public_bone(&name);
    Ok(if name == "none" { String::new() } else { name })
}

/// `parseWeaponBoneName`: the slot and the lower-case bone name.
fn weapon_bone_name(
    info: &mut ModelConditionBoneSpec,
    ini: &mut IniReader<'_>,
) -> Result<(usize, String), IniError> {
    let slot = IniReader::scan_index_list(ini.next_token(SEPS_DEFAULT)?, &WEAPON_SLOT_NAMES)?;
    let mut name = ini.next_ascii_string()?.to_ascii_lowercase();
    if name == "none" {
        name.clear();
    }
    info.add_public_bone(&name);
    Ok((slot as usize, name))
}

/// The module data of a `W3DModelDraw` family module.
#[derive(Debug, Clone, PartialEq)]
pub struct ModelDrawModuleData {
    pub base: StubModuleData,
    pub spec: ModelDrawSpec,
}

impl ModuleData for ModelDrawModuleData {
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn tag_key(&self) -> NameKeyType {
        self.base.tag_key
    }

    fn module_name_key(&self) -> NameKeyType {
        self.base.module_name_key
    }

    fn facet_mask(&self) -> FacetMask {
        self.base.facet_mask
    }

    fn update_phase(&self) -> SleepyUpdatePhase {
        self.base.update_phase
    }
}

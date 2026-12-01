//! `FXList` blocks: `TheFXListFieldParse` and the eight nugget tables of
//! `vendor/GeneralsX/Core/GameEngine/Source/GameClient/FXList.cpp` (line 779 and each
//! nugget's `parse`), and `FXListStore::parseFXListDefinition` (line 875).
//!
//! A block lists nuggets, each opened by its keyword and closed by its own `End`.

use zh_common::ini::{GameClientRandomVariable, IniError, IniReader, LookupListRec};
use zh_common::math::{Coord3D, RGBColor};
use zh_common::random_value::DistributionType;
use zh_common::types::{Bool, Int, Real, UnsignedInt};

/// `shakeTypeNames` of `ViewShakeFXNugget::parseShakeType`.
pub const SHAKE_TYPE_NAMES: [LookupListRec; 6] = [
    LookupListRec {
        name: "SUBTLE",
        value: 0,
    },
    LookupListRec {
        name: "NORMAL",
        value: 1,
    },
    LookupListRec {
        name: "STRONG",
        value: 2,
    },
    LookupListRec {
        name: "SEVERE",
        value: 3,
    },
    LookupListRec {
        name: "CINE_EXTREME",
        value: 4,
    },
    LookupListRec {
        name: "CINE_INSANE",
        value: 5,
    },
];
/// `scorchTypeNames` of `TerrainScorchFXNugget::parseScorchType`.
pub const SCORCH_TYPE_NAMES: [LookupListRec; 6] = [
    LookupListRec {
        name: "SCORCH_1",
        value: 0,
    },
    LookupListRec {
        name: "SCORCH_2",
        value: 1,
    },
    LookupListRec {
        name: "SCORCH_3",
        value: 2,
    },
    LookupListRec {
        name: "SCORCH_4",
        value: 3,
    },
    LookupListRec {
        name: "SHADOW_SCORCH",
        value: 4,
    },
    LookupListRec {
        name: "RANDOM",
        value: -1,
    },
];

ini_block! {
    /// `SoundFXNugget`.
    pub struct SoundFxNugget {
        "Name" => sound_name: String = string,
    }
}

ini_block! {
    /// `TracerFXNugget`.
    pub struct TracerFxNugget {
        "TracerName" => tracer_name: String = string,
        "BoneName" => bone_name: String = string,
        "Speed" => speed: Real = velocity,
        "DecayAt" => decay_at: Real = real,
        "Length" => length: Real = real,
        "Width" => width: Real = real,
        "Color" => color: RGBColor = rgb,
        "Probability" => probability: Real = real,
    }
}

impl TracerFxNugget {
    pub fn new() -> Self {
        Self {
            tracer_name: "GenericTracer".to_owned(),
            speed: 0.0,
            decay_at: 1.0,
            length: 10.0,
            width: 1.0,
            color: RGBColor {
                red: 1.0,
                green: 1.0,
                blue: 1.0,
            },
            probability: 1.0,
            ..Self::default()
        }
    }
}

ini_block! {
    /// `RayEffectFXNugget`.
    pub struct RayEffectFxNugget {
        "Name" => template_name: String = string,
        "PrimaryOffset" => primary_offset: Coord3D = coord3d,
        "SecondaryOffset" => secondary_offset: Coord3D = coord3d,
    }
}

ini_block! {
    /// `LightPulseFXNugget`.
    pub struct LightPulseFxNugget {
        "Color" => color: RGBColor = rgb,
        "Radius" => radius: Real = real,
        "RadiusAsPercentOfObjectSize" => bounding_circle_pct: Real = percent,
        "IncreaseTime" => increase_frames: UnsignedInt = duration_uint,
        "DecreaseTime" => decrease_frames: UnsignedInt = duration_uint,
    }
}

ini_block! {
    /// `ViewShakeFXNugget`; `shake` is a `View::ShakeIntensities` value.
    pub struct ViewShakeFxNugget {
        "Type" => shake: Int = lookup(SHAKE_TYPE_NAMES),
    }
}

impl ViewShakeFxNugget {
    pub fn new() -> Self {
        Self { shake: 1 }
    }
}

ini_block! {
    /// `TerrainScorchFXNugget`; `scorch` is a `Scorches` value or -1 for random.
    pub struct TerrainScorchFxNugget {
        "Type" => scorch: Int = lookup(SCORCH_TYPE_NAMES),
        "Radius" => radius: Real = real,
    }
}

impl TerrainScorchFxNugget {
    pub fn new() -> Self {
        Self {
            scorch: -1,
            radius: 0.0,
        }
    }
}

ini_block! {
    /// `ParticleSystemFXNugget`.
    pub struct ParticleSystemFxNugget {
        "Name" => name: String = string,
        "Count" => count: Int = int,
        "Offset" => offset: Coord3D = coord3d,
        "Radius" => radius: GameClientRandomVariable = random,
        "Height" => height: GameClientRandomVariable = random,
        "InitialDelay" => delay: GameClientRandomVariable = random,
        "RotateX" => rotate_x: Real = angle,
        "RotateY" => rotate_y: Real = angle,
        "RotateZ" => rotate_z: Real = angle,
        "OrientToObject" => orient_to_object: Bool = bool,
        "Ricochet" => ricochet: Bool = bool,
        "AttachToObject" => attach_to_object: Bool = bool,
        "CreateAtGroundHeight" => create_at_ground_height: Bool = bool,
        "UseCallersRadius" => use_callers_radius: Bool = bool,
    }
}

impl ParticleSystemFxNugget {
    pub fn new() -> Self {
        let mut n = Self {
            count: 1,
            ..Self::default()
        };
        n.radius.set_range(0.0, 0.0, DistributionType::Constant);
        n.height.set_range(0.0, 0.0, DistributionType::Constant);
        n.delay.set_range(-1.0, -1.0, DistributionType::Constant);
        n
    }
}

ini_block! {
    /// `FXListAtBonePosFXNugget`; `fx` is the name of the nested list.
    pub struct FxListAtBonePosFxNugget {
        "FX" => fx: String = string,
        "BoneName" => bone_name: String = string,
        "OrientToBone" => orient_to_bone: Bool = bool,
    }
}

impl FxListAtBonePosFxNugget {
    pub fn new() -> Self {
        Self {
            orient_to_bone: 1,
            ..Self::default()
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum FxNugget {
    Sound(SoundFxNugget),
    RayEffect(RayEffectFxNugget),
    Tracer(TracerFxNugget),
    LightPulse(LightPulseFxNugget),
    ViewShake(ViewShakeFxNugget),
    TerrainScorch(TerrainScorchFxNugget),
    ParticleSystem(ParticleSystemFxNugget),
    FxListAtBonePos(FxListAtBonePosFxNugget),
}

impl FxNugget {
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Sound(_) => "Sound",
            Self::RayEffect(_) => "RayEffect",
            Self::Tracer(_) => "Tracer",
            Self::LightPulse(_) => "LightPulse",
            Self::ViewShake(_) => "ViewShake",
            Self::TerrainScorch(_) => "TerrainScorch",
            Self::ParticleSystem(_) => "ParticleSystem",
            Self::FxListAtBonePos(_) => "FXListAtBonePos",
        }
    }
}

/// `FXList`: its nuggets in file order.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct FxList {
    pub nuggets: Vec<FxNugget>,
}

impl FxList {
    /// `initFromINI(&fxl, TheFXListFieldParse)` over a cleared list.
    pub fn parse_block(&mut self, ini: &mut IniReader<'_>) -> Result<(), IniError> {
        self.nuggets.clear();
        ini.read_block_fields(|field, ini| {
            macro_rules! nugget {
                ($variant:ident, $ty:ident) => {{
                    let mut n = $ty::new();
                    n.init_from_ini(ini)?;
                    self.nuggets.push(FxNugget::$variant(n));
                }};
            }
            macro_rules! nugget_default {
                ($variant:ident, $ty:ident) => {{
                    let mut n = $ty::default();
                    n.init_from_ini(ini)?;
                    self.nuggets.push(FxNugget::$variant(n));
                }};
            }
            let is = |k: &str| field.eq_ignore_ascii_case(k);
            match () {
                _ if is("Sound") => nugget_default!(Sound, SoundFxNugget),
                _ if is("RayEffect") => nugget_default!(RayEffect, RayEffectFxNugget),
                _ if is("Tracer") => nugget!(Tracer, TracerFxNugget),
                _ if is("LightPulse") => nugget_default!(LightPulse, LightPulseFxNugget),
                _ if is("ViewShake") => nugget!(ViewShake, ViewShakeFxNugget),
                _ if is("TerrainScorch") => nugget!(TerrainScorch, TerrainScorchFxNugget),
                _ if is("ParticleSystem") => nugget!(ParticleSystem, ParticleSystemFxNugget),
                _ if is("FXListAtBonePos") => nugget!(FxListAtBonePos, FxListAtBonePosFxNugget),
                _ => return Err(IniError::UnknownToken),
            }
            Ok(())
        })
    }
}

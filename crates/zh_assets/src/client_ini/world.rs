//! Video, detail level, water and weather blocks: `Video` (`VideoPlayer::
//! m_videoFieldParseTable`, `vendor/GeneralsX/Core/GameEngine/Source/GameClient/
//! VideoPlayer.cpp` line 505), `StaticGameLOD`, `DynamicGameLOD`, `LODPreset`,
//! `BenchProfile` and `ReallyLowMHz` (`GeneralsMD/Code/GameEngine/Source/Common/GameLOD.cpp`
//! lines 52, 113, 150 to 200), `WaterSet` and `WaterTransparency` (`GameClient/Water.cpp`
//! lines 41 and 62, `Common/INI/INIWater.cpp`) and `Weather` (`GameClient/Snow.cpp` line 106).
//!
//! `LODPreset`, `BenchProfile` and `ReallyLowMHz` are one-line blocks: their values follow
//! the keyword on the header line and there is no `End`.

use zh_common::ini::{IniError, IniReader, SEPS_DEFAULT};
use zh_common::math::{RGBAColorInt, RGBColor};
use zh_common::types::{Bool, Int, Real};

use super::particle::PARTICLE_PRIORITY_NAMES;

ini_block! {
    /// `Video`.
    pub struct Video {
        "Filename" => filename: String = string,
        "Comment" => comment_for_wb: String = string;
        internal_name: String
    }
}

/// `StaticGameLODNames`.
pub const STATIC_GAME_LOD_NAMES: [&str; 5] = ["Low", "Medium", "High", "VeryHigh", "Custom"];
/// `DynamicGameLODNames`.
pub const DYNAMIC_GAME_LOD_NAMES: [&str; 4] = ["Low", "Medium", "High", "VeryHigh"];
pub const CPU_NAMES: [&str; 4] = ["XX", "P3", "P4", "K7"];
pub const VIDEO_NAMES: [&str; 15] = [
    "XX", "V2", "V3", "V4", "V5", "TNT", "TNT2", "GF2", "R100", "PS11", "GF3", "GF4", "PS14",
    "R200", "PS20",
];

ini_block! {
    /// `StaticGameLODInfo`; the defaults are those of `initStaticLODLevels` for `VeryHigh`
    /// in the reference, the other levels start from `StaticGameLODInfo::StaticGameLODInfo`.
    pub struct StaticGameLodInfo {
        "MinimumFPS" => min_fps: Int = int,
        "MinimumProcessorFps" => min_processor_fps: Int = int,
        "SampleCount2D" => sample_count_2d: Int = int,
        "SampleCount3D" => sample_count_3d: Int = int,
        "StreamCount" => stream_count: Int = int,
        "MaxParticleCount" => max_particle_count: Int = int,
        "UseShadowVolumes" => use_shadow_volumes: Bool = bool,
        "UseShadowDecals" => use_shadow_decals: Bool = bool,
        "UseCloudMap" => use_cloud_map: Bool = bool,
        "UseLightMap" => use_light_map: Bool = bool,
        "ShowSoftWaterEdge" => show_soft_water_edge: Bool = bool,
        "MaxTankTrackEdges" => max_tank_track_edges: Int = int,
        "MaxTankTrackOpaqueEdges" => max_tank_track_opaque_edges: Int = int,
        "MaxTankTrackFadeDelay" => max_tank_track_fade_delay: Int = int,
        "UseBuildupScaffolds" => use_buildup_scaffolds: Bool = bool,
        "UseTreeSway" => use_tree_sway: Bool = bool,
        "UseEmissiveNightMaterials" => use_emissive_night_materials: Bool = bool,
        "UseHeatEffects" => use_heat_effects: Bool = bool,
        "TextureReductionFactor" => texture_reduction: Int = int;
        name: String
    }
}

ini_block! {
    /// `DynamicGameLODInfo`.
    pub struct DynamicGameLodInfo {
        "MinimumFPS" => min_fps: Int = int,
        "ParticleSkipMask" => dynamic_particle_skip_mask: Int = int,
        "DebrisSkipMask" => dynamic_debris_skip_mask: Int = int,
        "SlowDeathScale" => slow_death_scale: Real = real,
        "MinParticlePriority" => min_dynamic_particle_priority: Int = index(PARTICLE_PRIORITY_NAMES),
        "MinParticleSkipPriority" => min_dynamic_particle_skip_priority: Int = index(PARTICLE_PRIORITY_NAMES);
        name: String
    }
}

/// `LODPresetInfo`, one `LODPreset` line: `Level CPU MHz Video Memory`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct LodPresetInfo {
    pub level: String,
    pub cpu_type: Int,
    pub mhz: Int,
    pub video_type: Int,
    pub memory: Int,
}

impl LodPresetInfo {
    pub fn parse_line(ini: &mut IniReader<'_>) -> Result<Self, IniError> {
        let level = ini.next_token(SEPS_DEFAULT)?.to_owned();
        let mut p = Self {
            level,
            ..Self::default()
        };
        ini.parse_index_list(&mut p.cpu_type, &CPU_NAMES)?;
        ini.parse_int(&mut p.mhz)?;
        ini.parse_index_list(&mut p.video_type, &VIDEO_NAMES)?;
        ini.parse_int(&mut p.memory)?;
        Ok(p)
    }
}

/// `BenchProfile`, one line: `CPU MHz int float mem`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct BenchProfile {
    pub cpu_type: Int,
    pub mhz: Int,
    pub int_bench_index: Real,
    pub float_bench_index: Real,
    pub mem_bench_index: Real,
}

impl BenchProfile {
    pub fn parse_line(ini: &mut IniReader<'_>) -> Result<Self, IniError> {
        let mut p = Self::default();
        ini.parse_index_list(&mut p.cpu_type, &CPU_NAMES)?;
        ini.parse_int(&mut p.mhz)?;
        ini.parse_real(&mut p.int_bench_index)?;
        ini.parse_real(&mut p.float_bench_index)?;
        ini.parse_real(&mut p.mem_bench_index)?;
        Ok(p)
    }
}

/// `TimeOfDayNames`; `WaterSet` is keyed by these.
pub const TIME_OF_DAY_NAMES: [&str; 5] = ["NONE", "MORNING", "AFTERNOON", "EVENING", "NIGHT"];

ini_block! {
    /// `WaterSetting`, one time of day.
    pub struct WaterSetting {
        "SkyTexture" => sky_texture_file: String = string,
        "WaterTexture" => water_texture_file: String = string,
        "Vertex00Color" => vertex00_diffuse: RGBAColorInt = rgba_int,
        "Vertex10Color" => vertex10_diffuse: RGBAColorInt = rgba_int,
        "Vertex01Color" => vertex01_diffuse: RGBAColorInt = rgba_int,
        "Vertex11Color" => vertex11_diffuse: RGBAColorInt = rgba_int,
        "DiffuseColor" => water_diffuse_color: RGBAColorInt = rgba_int,
        "TransparentDiffuseColor" => transparent_water_diffuse: RGBAColorInt = rgba_int,
        "UScrollPerMS" => u_scroll_per_ms: Real = real,
        "VScrollPerMS" => v_scroll_per_ms: Real = real,
        "SkyTexelsPerUnit" => sky_texels_per_unit: Real = real,
        "WaterRepeatCount" => water_repeat_count: Int = int,
    }
}

ini_block! {
    /// `WaterTransparencySetting`.
    pub struct WaterTransparencySetting {
        "TransparentWaterDepth" => transparent_water_depth: Real = real,
        "TransparentWaterMinOpacity" => min_water_opacity: Real = real,
        "StandingWaterColor" => standing_water_color: RGBColor = rgb,
        "StandingWaterTexture" => standing_water_texture: String = string,
        "AdditiveBlending" => additive_blend: Bool = bool,
        "RadarWaterColor" => radar_color: RGBColor = rgb,
        "SkyboxTextureN" => skybox_texture_n: String = string,
        "SkyboxTextureE" => skybox_texture_e: String = string,
        "SkyboxTextureS" => skybox_texture_s: String = string,
        "SkyboxTextureW" => skybox_texture_w: String = string,
        "SkyboxTextureT" => skybox_texture_t: String = string,
    }
}

ini_block! {
    /// `WeatherSetting`.
    pub struct WeatherSetting {
        "SnowTexture" => snow_texture: String = string,
        "SnowFrequencyScaleX" => snow_frequency_scale_x: Real = real,
        "SnowFrequencyScaleY" => snow_frequency_scale_y: Real = real,
        "SnowAmplitude" => snow_amplitude: Real = real,
        "SnowPointSize" => snow_point_size: Real = real,
        "SnowMaxPointSize" => snow_max_point_size: Real = real,
        "SnowMinPointSize" => snow_min_point_size: Real = real,
        "SnowQuadSize" => snow_quad_size: Real = real,
        "SnowBoxDimensions" => snow_box_dimensions: Real = real,
        "SnowBoxDensity" => snow_box_density: Real = real,
        "SnowVelocity" => snow_velocity: Real = real,
        "SnowPointSprites" => use_point_sprites: Bool = bool,
        "SnowEnabled" => snow_enabled: Bool = bool,
    }
}

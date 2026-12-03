//! `WP-5.4`: `UpdateModule` leaf modules.

pub mod ai_update;
pub mod auto_deposit_update;
pub mod base_renerate_update;
pub mod battle_plan_update;
pub mod missile_launcher_building_update;
pub mod point_defense_laser_update;
pub mod assisted_targeting_update;
pub mod auto_find_healing_update;
pub mod command_button_hunt_update;
pub mod helicopter_slow_death_update;
pub mod ocl_update;
pub mod slaved_update;
pub mod special_ability_update;
pub mod spectre_gunship_deployment_update;
pub mod horde_update;
pub mod default_production_exit_update;
pub mod deletion_update;
pub mod dock_update;
pub mod repair_dock_update;
pub mod supply_center_dock_update;
pub mod supply_warehouse_dock_update;
pub mod dynamic_geometry_info_update;
pub mod dynamic_shroud_clearing_range_update;
pub mod float_update;
pub mod height_die_update;
pub mod fire_spread_update;
pub mod fire_weapon_update;
pub mod flammable_update;
pub mod lifetime_update;
pub mod physics_update;
pub mod projectile_stream_update;
pub mod power_plant_update;
pub mod production_update;
pub mod prone_update;
pub mod queue_production_exit_update;
pub mod radar_update;
pub mod radius_decal_update;
pub mod smart_bomb_target_homing_update;
pub mod spawn_point_production_exit_update;
pub mod special_power_update_module;
pub mod spy_vision_update;
pub mod stealth_detector_update;
pub mod stealth_update;
pub mod supply_center_production_exit_update;
pub mod structure_topple_update;
pub mod tensile_formation_update;
pub mod topple_update;
pub mod weapon_bonus_update;
pub mod animation_steering_update;
pub mod assault_transport_ai_update;
pub mod bone_fx_update;
pub mod checkpoint_update;
pub mod chinook_ai_update;
pub mod cleanup_hazard_update;
pub mod deliver_payload_ai_update;
pub mod demo_trap_update;
pub mod deploy_style_ai_update;
pub mod dozer_ai_update;
pub mod emp_update;
pub mod enemy_near_update;
pub mod fire_ocl_after_weapon_cooldown_update;
pub mod firestorm_dynamic_geometry_info_update;
pub mod hack_internet_ai_update;
pub mod hijacker_update;
pub mod jet_ai_update;
pub mod laser_update;
pub mod missile_ai_update;
pub mod mob_member_slaved_update;
pub mod neutron_missile_slow_death_update;
pub mod neutron_missile_update;
pub mod particle_uplink_cannon_update;
pub mod pilot_find_vehicle_update;
pub mod railed_transport_ai_update;
pub mod railed_transport_dock_update;
pub mod railroad_guide_ai_update;
pub mod railroad_train;
pub mod spectre_gunship_update;
pub mod sticky_bomb_update;
pub mod structure_collapse_update;
pub mod supply_truck_ai_update;
pub mod transport_ai_update;
pub mod wander_ai_update;
pub mod wave_guide_update;
pub mod worker_ai_update;

use crate::arena::FacetMask;
use crate::modules::module::ModuleType;
use crate::modules::module_data::parse_data;
use crate::modules::module_factory::{ModuleCreateFn, ModuleDataParseFn, ModuleRegistry};
use crate::scheduler::SleepyUpdatePhase;
use zh_common::core::name_key_generator::NameKeyGenerator;

/// Replaces the built-in stubs of the ported update modules.
pub fn register_update_modules(reg: &mut ModuleRegistry, nk: &mut NameKeyGenerator) {
    reg.register_module(
        nk,
        "CheckpointUpdate",
        ModuleType::Behavior,
        FacetMask(0x001),
        SleepyUpdatePhase::Normal,
        false,
        crate::modules::module_data::parse_data::<checkpoint_update::CheckpointUpdateModuleData>,
        checkpoint_update::create_checkpoint_update,
    );
    reg.register_module(
        nk,
        "FireOCLAfterWeaponCooldownUpdate",
        ModuleType::Behavior,
        FacetMask(0x001),
        SleepyUpdatePhase::Normal,
        false,
        crate::modules::module_data::parse_data::<fire_ocl_after_weapon_cooldown_update::FireOCLAfterWeaponCooldownUpdateModuleData>,
        fire_ocl_after_weapon_cooldown_update::create_fire_ocl_after_weapon_cooldown_update,
    );
    reg.register_module(
        nk,
        "CleanupHazardUpdate",
        ModuleType::Behavior,
        FacetMask(0x001),
        SleepyUpdatePhase::Normal,
        false,
        crate::modules::module_data::parse_data::<cleanup_hazard_update::CleanupHazardUpdateModuleData>,
        cleanup_hazard_update::create_cleanup_hazard_update,
    );
    reg.register_module(
        nk,
        "ParticleUplinkCannonUpdate",
        ModuleType::Behavior,
        FacetMask(0x001 | FacetMask::SPECIAL_POWER_UPDATE.0),
        SleepyUpdatePhase::Normal,
        false,
        crate::modules::module_data::parse_data::<particle_uplink_cannon_update::ParticleUplinkCannonUpdateModuleData>,
        particle_uplink_cannon_update::create_particle_uplink_cannon_update,
    );
    reg.register_module(
        nk,
        "SpectreGunshipUpdate",
        ModuleType::Behavior,
        FacetMask(0x001 | FacetMask::SPECIAL_POWER_UPDATE.0),
        SleepyUpdatePhase::Normal,
        false,
        crate::modules::module_data::parse_data::<spectre_gunship_update::SpectreGunshipUpdateModuleData>,
        spectre_gunship_update::create_spectre_gunship_update,
    );
    reg.register_module(
        nk,
        "PilotFindVehicleUpdate",
        ModuleType::Behavior,
        FacetMask(0x001),
        SleepyUpdatePhase::Normal,
        false,
        crate::modules::module_data::parse_data::<pilot_find_vehicle_update::PilotFindVehicleUpdateModuleData>,
        pilot_find_vehicle_update::create_pilot_find_vehicle_update,
    );
    reg.register_module(
        nk,
        "AnimationSteeringUpdate",
        ModuleType::Behavior,
        FacetMask(0x001),
        SleepyUpdatePhase::Normal,
        false,
        crate::modules::module_data::parse_data::<
            animation_steering_update::AnimationSteeringUpdateModuleData,
        >,
        animation_steering_update::create_animation_steering_update,
    );
    reg.register_module(
        nk,
        "WaveGuideUpdate",
        ModuleType::Behavior,
        FacetMask(0x001),
        SleepyUpdatePhase::Normal,
        false,
        crate::modules::module_data::parse_data::<wave_guide_update::WaveGuideUpdateModuleData>,
        wave_guide_update::create_wave_guide_update,
    );
    reg.register_module(
        nk,
        "EnemyNearUpdate",
        ModuleType::Behavior,
        FacetMask(0x001),
        SleepyUpdatePhase::Normal,
        false,
        crate::modules::module_data::parse_data::<enemy_near_update::EnemyNearUpdateModuleData>,
        enemy_near_update::create_enemy_near_update,
    );
    reg.register_module(
        nk,
        "HijackerUpdate",
        ModuleType::Behavior,
        FacetMask(0x001),
        SleepyUpdatePhase::Normal,
        false,
        crate::modules::module_data::parse_data::<hijacker_update::HijackerUpdateModuleData>,
        hijacker_update::create_hijacker_update,
    );
    reg.register_module(
        nk,
        "DemoTrapUpdate",
        ModuleType::Behavior,
        FacetMask(0x001),
        SleepyUpdatePhase::Normal,
        false,
        crate::modules::module_data::parse_data::<demo_trap_update::DemoTrapUpdateModuleData>,
        demo_trap_update::create_demo_trap_update,
    );
    reg.register_module(
        nk,
        "StickyBombUpdate",
        ModuleType::Behavior,
        FacetMask(0x001),
        SleepyUpdatePhase::Normal,
        false,
        crate::modules::module_data::parse_data::<sticky_bomb_update::StickyBombUpdateModuleData>,
        sticky_bomb_update::create_sticky_bomb_update,
    );
    reg.register_module(
        nk,
        "AIUpdateInterface",
        ModuleType::Behavior,
        FacetMask(0x001 | FacetMask::AI_UPDATE.0),
        SleepyUpdatePhase::Initial,
        true,
        ai_update::parse_ai_update_data,
        ai_update::create_ai_update,
    );
    reg.register_module(
        nk,
        "MissileAIUpdate",
        ModuleType::Behavior,
        FacetMask(0x001 | FacetMask::AI_UPDATE.0 | FacetMask::PROJECTILE_UPDATE.0),
        SleepyUpdatePhase::Initial,
        true,
        parse_data::<missile_ai_update::MissileAIUpdateModuleData>,
        missile_ai_update::create_missile_ai_update,
    );
    reg.register_module(
        nk,
        "FlightDeckBehavior",
        ModuleType::Behavior,
        FacetMask(0x003 | FacetMask::AI_UPDATE.0 | FacetMask::PARKING_PLACE.0 | FacetMask::EXIT_INTERFACE.0),
        SleepyUpdatePhase::Initial,
        true,
        parse_data::<crate::modules::behavior::flight_deck_behavior::FlightDeckBehaviorModuleData>,
        crate::modules::behavior::flight_deck_behavior::create_flight_deck_behavior,
    );
    let derived_ai: [(&str, ModuleDataParseFn, ModuleCreateFn); 12] = [
        (
            "DozerAIUpdate",
            parse_data::<dozer_ai_update::DozerAIUpdateModuleData>,
            dozer_ai_update::create_dozer_ai_update,
        ),
        (
            "WorkerAIUpdate",
            parse_data::<worker_ai_update::WorkerAIUpdateModuleData>,
            worker_ai_update::create_worker_ai_update,
        ),
        (
            "SupplyTruckAIUpdate",
            parse_data::<supply_truck_ai_update::SupplyTruckAIUpdateModuleData>,
            supply_truck_ai_update::create_supply_truck_ai_update,
        ),
        (
            "ChinookAIUpdate",
            parse_data::<chinook_ai_update::ChinookAIUpdateModuleData>,
            chinook_ai_update::create_chinook_ai_update,
        ),
        (
            "JetAIUpdate",
            parse_data::<jet_ai_update::JetAIUpdateModuleData>,
            jet_ai_update::create_jet_ai_update,
        ),
        (
            "WanderAIUpdate",
            parse_data::<wander_ai_update::WanderAIUpdateModuleData>,
            wander_ai_update::create_wander_ai_update,
        ),
        (
            "TransportAIUpdate",
            parse_data::<transport_ai_update::TransportAIUpdateModuleData>,
            transport_ai_update::create_transport_ai_update,
        ),
        (
            "HackInternetAIUpdate",
            parse_data::<hack_internet_ai_update::HackInternetAIUpdateModuleData>,
            hack_internet_ai_update::create_hack_internet_ai_update,
        ),
        (
            "DeliverPayloadAIUpdate",
            parse_data::<deliver_payload_ai_update::DeliverPayloadAIUpdateModuleData>,
            deliver_payload_ai_update::create_deliver_payload_ai_update,
        ),
        (
            "DeployStyleAIUpdate",
            parse_data::<deploy_style_ai_update::DeployStyleAIUpdateModuleData>,
            deploy_style_ai_update::create_deploy_style_ai_update,
        ),
        (
            "RailedTransportAIUpdate",
            parse_data::<railed_transport_ai_update::RailedTransportAIUpdateModuleData>,
            railed_transport_ai_update::create_railed_transport_ai_update,
        ),
        (
            "AssaultTransportAIUpdate",
            parse_data::<assault_transport_ai_update::AssaultTransportAIUpdateModuleData>,
            assault_transport_ai_update::create_assault_transport_ai_update,
        ),
    ];
    for (name, parse, create) in derived_ai {
        reg.register_module(
            nk,
            name,
            ModuleType::Behavior,
            FacetMask(0x001 | FacetMask::AI_UPDATE.0),
            SleepyUpdatePhase::Initial,
            true,
            parse,
            create,
        );
    }
    reg.register_module(
        nk,
        "NeutronMissileUpdate",
        ModuleType::Behavior,
        neutron_missile_update::NEUTRON_MISSILE_FACETS,
        SleepyUpdatePhase::Normal,
        false,
        parse_data::<neutron_missile_update::NeutronMissileUpdateModuleData>,
        neutron_missile_update::create_neutron_missile_update,
    );
    reg.register_module(
        nk,
        "NeutronMissileSlowDeathBehavior",
        ModuleType::Behavior,
        FacetMask(0x003 | FacetMask::SLOW_DEATH.0),
        SleepyUpdatePhase::Normal,
        false,
        parse_data::<neutron_missile_slow_death_update::NeutronMissileSlowDeathBehaviorModuleData>,
        neutron_missile_slow_death_update::create_neutron_missile_slow_death_behavior,
    );
    reg.register_module(
        nk,
        "BattlePlanUpdate",
        ModuleType::Behavior,
        FacetMask(0x001 | FacetMask::SPECIAL_POWER_UPDATE.0),
        SleepyUpdatePhase::Normal,
        false,
        battle_plan_update::parse_battle_plan_update_data,
        battle_plan_update::create_battle_plan_update,
    );
    reg.register_module(
        nk,
        "MissileLauncherBuildingUpdate",
        ModuleType::Behavior,
        FacetMask(0x001 | FacetMask::SPECIAL_POWER_UPDATE.0),
        SleepyUpdatePhase::Normal,
        false,
        missile_launcher_building_update::parse_missile_launcher_building_update_data,
        missile_launcher_building_update::create_missile_launcher_building_update,
    );
    reg.register_module(
        nk,
        "PointDefenseLaserUpdate",
        ModuleType::Behavior,
        FacetMask(0x001),
        SleepyUpdatePhase::Normal,
        false,
        point_defense_laser_update::parse_point_defense_laser_update_data,
        point_defense_laser_update::create_point_defense_laser_update,
    );
    reg.register_module(
        nk,
        "HelicopterSlowDeathBehavior",
        ModuleType::Behavior,
        FacetMask(0x003 | FacetMask::SLOW_DEATH.0),
        SleepyUpdatePhase::Normal,
        false,
        helicopter_slow_death_update::parse_helicopter_slow_death_behavior_data,
        helicopter_slow_death_update::create_helicopter_slow_death_behavior,
    );
    reg.register_module(
        nk,
        "OCLUpdate",
        ModuleType::Behavior,
        FacetMask(0x001),
        SleepyUpdatePhase::Normal,
        false,
        ocl_update::parse_ocl_update_data,
        ocl_update::create_ocl_update,
    );
    reg.register_module(
        nk,
        "TensileFormationUpdate",
        ModuleType::Behavior,
        FacetMask(0x001),
        SleepyUpdatePhase::Normal,
        false,
        tensile_formation_update::parse_tensile_formation_update_data,
        tensile_formation_update::create_tensile_formation_update,
    );
    reg.register_module(
        nk,
        "SlavedUpdate",
        ModuleType::Behavior,
        FacetMask(0x001 | FacetMask::SLAVED_UPDATE.0),
        SleepyUpdatePhase::Normal,
        false,
        slaved_update::parse_slaved_update_data,
        slaved_update::create_slaved_update,
    );
    reg.register_module(
        nk,
        "MobMemberSlavedUpdate",
        ModuleType::Behavior,
        FacetMask(0x001 | FacetMask::SLAVED_UPDATE.0),
        SleepyUpdatePhase::Normal,
        false,
        parse_data::<mob_member_slaved_update::MobMemberSlavedUpdateModuleData>,
        mob_member_slaved_update::create_mob_member_slaved_update,
    );
    reg.register_module(
        nk,
        "SpecialAbilityUpdate",
        ModuleType::Behavior,
        FacetMask(0x001 | FacetMask::SPECIAL_POWER_UPDATE.0),
        SleepyUpdatePhase::Normal,
        false,
        special_ability_update::parse_special_ability_update_data,
        special_ability_update::create_special_ability_update,
    );
    reg.register_module(
        nk,
        "CommandButtonHuntUpdate",
        ModuleType::Behavior,
        FacetMask(0x001),
        SleepyUpdatePhase::Normal,
        false,
        command_button_hunt_update::parse_command_button_hunt_update_data,
        command_button_hunt_update::create_command_button_hunt_update,
    );
    reg.register_module(
        nk,
        "ToppleUpdate",
        ModuleType::Behavior,
        FacetMask(0x011),
        SleepyUpdatePhase::Normal,
        false,
        topple_update::parse_topple_update_data,
        topple_update::create_topple_update,
    );
    reg.register_module(
        nk,
        "BoneFXUpdate",
        ModuleType::Behavior,
        FacetMask(0x001),
        SleepyUpdatePhase::Normal,
        false,
        bone_fx_update::parse_bone_fx_update_data,
        bone_fx_update::create_bone_fx_update,
    );
    reg.register_module(
        nk,
        "StructureToppleUpdate",
        ModuleType::Behavior,
        FacetMask(0x003),
        SleepyUpdatePhase::Normal,
        false,
        structure_topple_update::parse_structure_topple_update_data,
        structure_topple_update::create_structure_topple_update,
    );
    reg.register_module(
        nk,
        "StructureCollapseUpdate",
        ModuleType::Behavior,
        FacetMask(0x003),
        SleepyUpdatePhase::Normal,
        false,
        structure_collapse_update::parse_structure_collapse_update_data,
        structure_collapse_update::create_structure_collapse_update,
    );
    reg.register_module(
        nk,
        "EMPUpdate",
        ModuleType::Behavior,
        FacetMask(0x001),
        SleepyUpdatePhase::Normal,
        false,
        emp_update::parse_emp_update_data,
        emp_update::create_emp_update,
    );
    reg.register_module(
        nk,
        "LeafletDropBehavior",
        ModuleType::Behavior,
        FacetMask(0x003),
        SleepyUpdatePhase::Normal,
        false,
        emp_update::parse_leaflet_drop_behavior_data,
        emp_update::create_leaflet_drop_behavior,
    );
    reg.register_module(
        nk,
        "AutoDepositUpdate",
        ModuleType::Behavior,
        FacetMask(0x001),
        SleepyUpdatePhase::Normal,
        false,
        auto_deposit_update::parse_auto_deposit_update_data,
        auto_deposit_update::create_auto_deposit_update,
    );
    reg.register_module(
        nk,
        "HordeUpdate",
        ModuleType::Behavior,
        FacetMask(0x001 | FacetMask::HORDE_UPDATE.0),
        SleepyUpdatePhase::Normal,
        false,
        horde_update::parse_horde_update_data,
        horde_update::create_horde_update,
    );
    reg.register_module(
        nk,
        "SpectreGunshipDeploymentUpdate",
        ModuleType::Behavior,
        FacetMask(0x001 | FacetMask::SPECIAL_POWER_UPDATE.0),
        SleepyUpdatePhase::Normal,
        false,
        spectre_gunship_deployment_update::parse_spectre_gunship_deployment_update_data,
        spectre_gunship_deployment_update::create_spectre_gunship_deployment_update,
    );
    reg.register_module(
        nk,
        "AutoFindHealingUpdate",
        ModuleType::Behavior,
        FacetMask(0x001),
        SleepyUpdatePhase::Normal,
        false,
        auto_find_healing_update::parse_auto_find_healing_update_data,
        auto_find_healing_update::create_auto_find_healing_update,
    );
    reg.register_module(
        nk,
        "AssistedTargetingUpdate",
        ModuleType::Behavior,
        FacetMask(0x001),
        SleepyUpdatePhase::Normal,
        false,
        assisted_targeting_update::parse_assisted_targeting_update_data,
        assisted_targeting_update::create_assisted_targeting_update,
    );
    reg.register_module(
        nk,
        "SupplyWarehouseDockUpdate",
        ModuleType::Behavior,
        dock_update::DockUpdateModuleData::FACET_MASK,
        SleepyUpdatePhase::Normal,
        false,
        supply_warehouse_dock_update::parse_supply_warehouse_dock_update_data,
        supply_warehouse_dock_update::create_supply_warehouse_dock_update,
    );
    reg.register_module(
        nk,
        "SupplyCenterDockUpdate",
        ModuleType::Behavior,
        dock_update::DockUpdateModuleData::FACET_MASK,
        SleepyUpdatePhase::Normal,
        false,
        supply_center_dock_update::parse_supply_center_dock_update_data,
        supply_center_dock_update::create_supply_center_dock_update,
    );
    reg.register_module(
        nk,
        "RailedTransportDockUpdate",
        ModuleType::Behavior,
        dock_update::DockUpdateModuleData::FACET_MASK,
        SleepyUpdatePhase::Normal,
        false,
        parse_data::<railed_transport_dock_update::RailedTransportDockUpdateModuleData>,
        railed_transport_dock_update::create_railed_transport_dock_update,
    );
    reg.register_module(
        nk,
        "RepairDockUpdate",
        ModuleType::Behavior,
        dock_update::DockUpdateModuleData::FACET_MASK,
        SleepyUpdatePhase::Normal,
        false,
        repair_dock_update::parse_repair_dock_update_data,
        repair_dock_update::create_repair_dock_update,
    );
    reg.register_module(
        nk,
        "DefaultProductionExitUpdate",
        ModuleType::Behavior,
        FacetMask(0x001 | FacetMask::EXIT_INTERFACE.0),
        SleepyUpdatePhase::Normal,
        false,
        default_production_exit_update::parse_default_production_exit_update_data,
        default_production_exit_update::create_default_production_exit_update,
    );
    reg.register_module(
        nk,
        "SupplyCenterProductionExitUpdate",
        ModuleType::Behavior,
        FacetMask(0x001 | FacetMask::EXIT_INTERFACE.0),
        SleepyUpdatePhase::Normal,
        false,
        supply_center_production_exit_update::parse_supply_center_production_exit_update_data,
        supply_center_production_exit_update::create_supply_center_production_exit_update,
    );
    reg.register_module(
        nk,
        "QueueProductionExitUpdate",
        ModuleType::Behavior,
        FacetMask(0x001 | FacetMask::EXIT_INTERFACE.0),
        SleepyUpdatePhase::Normal,
        false,
        queue_production_exit_update::parse_queue_production_exit_update_data,
        queue_production_exit_update::create_queue_production_exit_update,
    );
    reg.register_module(
        nk,
        "SpawnPointProductionExitUpdate",
        ModuleType::Behavior,
        FacetMask(0x001 | FacetMask::EXIT_INTERFACE.0),
        SleepyUpdatePhase::Normal,
        false,
        spawn_point_production_exit_update::parse_spawn_point_production_exit_update_data,
        spawn_point_production_exit_update::create_spawn_point_production_exit_update,
    );
    reg.register_module(
        nk,
        "PhysicsBehavior",
        ModuleType::Behavior,
        FacetMask(0x011 | FacetMask::PHYSICS_UPDATE.0),
        SleepyUpdatePhase::Physics,
        false,
        physics_update::parse_physics_behavior_data,
        physics_update::create_physics_behavior,
    );
    reg.register_module(
        nk,
        "RailroadBehavior",
        ModuleType::Behavior,
        FacetMask(0x011 | FacetMask::PHYSICS_UPDATE.0),
        SleepyUpdatePhase::Physics,
        false,
        crate::modules::module_data::parse_data::<
            railroad_guide_ai_update::RailroadBehaviorModuleData,
        >,
        railroad_guide_ai_update::create_railroad_behavior,
    );
    reg.register_module(
        nk,
        "StealthDetectorUpdate",
        ModuleType::Behavior,
        FacetMask(0x001),
        SleepyUpdatePhase::Normal,
        false,
        stealth_detector_update::parse_stealth_detector_update_data,
        stealth_detector_update::create_stealth_detector_update,
    );
    reg.register_module(
        nk,
        "StealthUpdate",
        ModuleType::Behavior,
        FacetMask(0x001 | FacetMask::STEALTH_UPDATE.0),
        SleepyUpdatePhase::Normal,
        false,
        stealth_update::parse_stealth_update_data,
        stealth_update::create_stealth_update,
    );
    reg.register_module(
        nk,
        "BaseRegenerateUpdate",
        ModuleType::Behavior,
        FacetMask(0x005),
        SleepyUpdatePhase::Normal,
        false,
        base_renerate_update::parse_base_regenerate_update_data,
        base_renerate_update::create_base_regenerate_update,
    );
    reg.register_module(
        nk,
        "DeletionUpdate",
        ModuleType::Behavior,
        FacetMask(0x001),
        SleepyUpdatePhase::Normal,
        false,
        deletion_update::parse_deletion_update_data,
        deletion_update::create_deletion_update,
    );
    reg.register_module(
        nk,
        "FireWeaponUpdate",
        ModuleType::Behavior,
        FacetMask(0x001),
        SleepyUpdatePhase::Normal,
        false,
        fire_weapon_update::parse_fire_weapon_update_data,
        fire_weapon_update::create_fire_weapon_update,
    );
    reg.register_module(
        nk,
        "FireSpreadUpdate",
        ModuleType::Behavior,
        FacetMask(0x001),
        SleepyUpdatePhase::Normal,
        false,
        fire_spread_update::parse_fire_spread_update_data,
        fire_spread_update::create_fire_spread_update,
    );
    reg.register_module(
        nk,
        "FlammableUpdate",
        ModuleType::Behavior,
        FacetMask(0x005),
        SleepyUpdatePhase::Normal,
        false,
        flammable_update::parse_flammable_update_data,
        flammable_update::create_flammable_update,
    );
    reg.register_module(
        nk,
        "FloatUpdate",
        ModuleType::Behavior,
        FacetMask(0x001),
        SleepyUpdatePhase::Normal,
        false,
        float_update::parse_float_update_data,
        float_update::create_float_update,
    );
    reg.register_module(
        nk,
        "LifetimeUpdate",
        ModuleType::Behavior,
        FacetMask(0x001),
        SleepyUpdatePhase::Normal,
        false,
        lifetime_update::parse_lifetime_update_data,
        lifetime_update::create_lifetime_update,
    );
    reg.register_module(
        nk,
        "ProneUpdate",
        ModuleType::Behavior,
        FacetMask(0x001),
        SleepyUpdatePhase::Normal,
        false,
        prone_update::parse_prone_update_data,
        prone_update::create_prone_update,
    );
    reg.register_module(
        nk,
        "SmartBombTargetHomingUpdate",
        ModuleType::Behavior,
        FacetMask(0x001),
        SleepyUpdatePhase::Normal,
        false,
        smart_bomb_target_homing_update::parse_smart_bomb_target_homing_update_data,
        smart_bomb_target_homing_update::create_smart_bomb_target_homing_update,
    );
    reg.register_module(
        nk,
        "DynamicGeometryInfoUpdate",
        ModuleType::Behavior,
        FacetMask(0x001),
        SleepyUpdatePhase::Normal,
        false,
        dynamic_geometry_info_update::parse_dynamic_geometry_info_update_data,
        dynamic_geometry_info_update::create_dynamic_geometry_info_update,
    );
    reg.register_module(
        nk,
        "FirestormDynamicGeometryInfoUpdate",
        ModuleType::Behavior,
        FacetMask(0x001),
        SleepyUpdatePhase::Normal,
        false,
        firestorm_dynamic_geometry_info_update::parse_firestorm_data,
        firestorm_dynamic_geometry_info_update::create_firestorm,
    );
    reg.register_module(
        nk,
        "ProjectileStreamUpdate",
        ModuleType::Behavior,
        FacetMask(0x001),
        SleepyUpdatePhase::Normal,
        false,
        projectile_stream_update::parse_projectile_stream_update_data,
        projectile_stream_update::create_projectile_stream_update,
    );
    reg.register_module(
        nk,
        "RadiusDecalUpdate",
        ModuleType::Behavior,
        FacetMask(0x001),
        SleepyUpdatePhase::Normal,
        false,
        radius_decal_update::parse_radius_decal_update_data,
        radius_decal_update::create_radius_decal_update,
    );
    reg.register_module(
        nk,
        "HeightDieUpdate",
        ModuleType::Behavior,
        FacetMask(0x001),
        SleepyUpdatePhase::Normal,
        false,
        height_die_update::parse_height_die_update_data,
        height_die_update::create_height_die_update,
    );
    reg.register_module(
        nk,
        "WeaponBonusUpdate",
        ModuleType::Behavior,
        FacetMask(0x001),
        SleepyUpdatePhase::Normal,
        false,
        weapon_bonus_update::parse_weapon_bonus_update_data,
        weapon_bonus_update::create_weapon_bonus_update,
    );
    reg.register_module(
        nk,
        "DynamicShroudClearingRangeUpdate",
        ModuleType::Behavior,
        FacetMask(0x001),
        SleepyUpdatePhase::Normal,
        false,
        dynamic_shroud_clearing_range_update::parse_dynamic_shroud_clearing_range_update_data,
        dynamic_shroud_clearing_range_update::create_dynamic_shroud_clearing_range_update,
    );
    reg.register_module(
        nk,
        "RadarUpdate",
        ModuleType::Behavior,
        FacetMask(0x001),
        SleepyUpdatePhase::Normal,
        false,
        radar_update::parse_radar_update_data,
        radar_update::create_radar_update,
    );
    reg.register_module(
        nk,
        "PowerPlantUpdate",
        ModuleType::Behavior,
        FacetMask(0x001 | FacetMask::POWER_PLANT_UPDATE.0),
        SleepyUpdatePhase::Normal,
        false,
        power_plant_update::parse_power_plant_update_data,
        power_plant_update::create_power_plant_update,
    );
    reg.register_module(
        nk,
        "ProductionUpdate",
        ModuleType::Behavior,
        production_update::ProductionUpdateModuleData::FACET_MASK,
        SleepyUpdatePhase::Normal,
        false,
        production_update::parse_production_update_data,
        production_update::create_production_update,
    );
    reg.register_module(
        nk,
        "SpyVisionUpdate",
        ModuleType::Behavior,
        FacetMask(0x081),
        SleepyUpdatePhase::Normal,
        false,
        spy_vision_update::parse_spy_vision_update_data,
        spy_vision_update::create_spy_vision_update,
    );
}

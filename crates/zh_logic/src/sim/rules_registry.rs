//! Inherent methods of `RulesRegistry`.
//!
//! Moved out of `sim/mod.rs` without change.

use super::{NoopGameText, RulesRegistry};
use crate::combat::armor::ArmorStore;
use crate::combat::damage_fx::DamageFXStore;
use crate::combat::locomotor::LocomotorStore;
use crate::gamelogic::global_data::GlobalData;
use crate::modules::module_factory::ModuleParseContext;
use crate::modules::{ModuleDataStore, ModuleRegistry};
use crate::object::thing_factory::ThingFactory;
use crate::object::thing_template::{DefaultModuleMaskLookup, ThingTemplateParseContext};
use crate::object::weapon::WeaponStore;
use crate::rules::command_button::CommandStore;
use crate::rules::science::ScienceStore;
use crate::rules::special_power::SpecialPowerStore;
use crate::rules::upgrade::UpgradeCenter;
use crate::spatial::crate_system::CrateSystem;
use std::collections::BTreeSet;
use zh_common::core::name_key_generator::NameKeyGenerator;
use zh_common::ini::{IniError, IniReader};
use zh_common::types::UnsignedInt;

impl RulesRegistry {
    pub fn new() -> Self {
        let mut rules = Self::without_startup_names();
        rules.register_module_factory();
        rules.upgrade_center.init(&mut rules.name_keys);
        rules
    }

    /// `ModuleFactory::init`.
    pub(crate) fn register_module_factory(&mut self) {
        let name_keys = &mut self.name_keys;
        let mut module_registry = ModuleRegistry::with_builtin_zh_modules(name_keys);
        // Preserve C++ 1..=198 decorated key interning order by running category registrars
        // strictly after `with_builtin_zh_modules`.
        crate::modules::body::register_body_modules(&mut module_registry, name_keys);
        crate::modules::create::register_create_modules(&mut module_registry, name_keys);
        crate::modules::damage::register_damage_modules(&mut module_registry, name_keys);
        crate::modules::destroy::register_destroy_modules(&mut module_registry, name_keys);
        crate::modules::die::register_die_modules(&mut module_registry, name_keys);
        crate::modules::upgrade::register_upgrade_modules(&mut module_registry, name_keys);
        crate::modules::special_power::register_special_power_modules(
            &mut module_registry,
            name_keys,
        );
        crate::modules::collide::register_collide_modules(&mut module_registry, name_keys);
        crate::modules::behavior::register_behavior_modules(&mut module_registry, name_keys);
        crate::modules::contain::register_contain_modules(&mut module_registry, name_keys);
        crate::modules::update::register_update_modules(&mut module_registry, name_keys);
        crate::modules::module_data::register_data_only_modules(&mut module_registry, name_keys);
        self.module_registry = module_registry;
    }

    /// The registry before any name has been interned: the data loader runs
    /// the module factory and `UpgradeCenter::init` where the engine's start
    /// does, which fixes the `NameKeyType` numbers.
    pub(crate) fn without_startup_names() -> Self {
        let mut name_keys = NameKeyGenerator::new();
        name_keys.init();
        let mut science_store = ScienceStore::new();
        science_store.init();
        let upgrade_center = UpgradeCenter::new();
        let mut crate_system = CrateSystem::new();
        crate_system.init();
        Self {
            name_keys,
            thing_factory: ThingFactory::new(),
            module_registry: ModuleRegistry::new(),
            module_data_store: ModuleDataStore::new(),
            armor_store: ArmorStore::new(),
            weapon_store: WeaponStore::new(),
            locomotor_store: LocomotorStore::new(),
            science_store,
            ranks: Default::default(),
            upgrade_center,
            command_sets: Default::default(),
            damage_fx_store: DamageFXStore::new(),
            special_power_store: SpecialPowerStore::new(),
            crate_system,
            global_data: GlobalData::new(),
            ai_data: Default::default(),
            ocl_store: Default::default(),
            terrain_roads: Default::default(),
            fx_list_names: BTreeSet::new(),
            damage_fx_names: BTreeSet::new(),
            ocl_names: BTreeSet::new(),
            particle_system_names: BTreeSet::new(),
            command_store: CommandStore::default(),
            model_bones: None,
        }
    }

    /// Parses `Object ... End` INI definitions into [`Self::thing_factory`] and
    /// [`Self::module_data_store`] with all registered module parsers active.
    pub fn load_thing_templates_from_ini(
        &mut self,
        ini: &mut IniReader<'_>,
    ) -> Result<UnsignedInt, IniError> {
        let default_masks = DefaultModuleMaskLookup;
        let mut game_text = NoopGameText;
        let mut ctx = ThingTemplateParseContext {
            name_keys: &mut self.name_keys,
            armor_store: &self.armor_store,
            weapon_store: &self.weapon_store,
            science_store: &self.science_store,
            fx_list_names: &self.fx_list_names,
            damage_fx_names: &self.damage_fx_names,
            game_text: &mut game_text,
            module_masks: &default_masks,
            default_occlusion_delay: self.global_data.default_occlusion_delay,
            locomotor_store: Some(&self.locomotor_store),
            module_registry: Some(&self.module_registry),
            module_data_store: Some(&mut self.module_data_store),
            upgrade_center: Some(&self.upgrade_center),
            ocl_names: Some(&self.ocl_names),
            particle_system_names: Some(&self.particle_system_names),
            special_power_store: Some(&self.special_power_store),
            crate_system: Some(&self.crate_system),
        };
        self.thing_factory.load_from_ini(ini, &mut ctx)
    }

    /// Snapshots base INI boundary before loading map-local overrides.
    pub fn mark_base_loaded(&mut self) {
        self.module_data_store.mark_base_loaded();
    }

    /// Cleans up map-local overrides between matches (`ThingFactory::reset` + `ModuleDataStore::reset`).
    pub fn reset(&mut self) {
        self.thing_factory.reset();
        self.module_data_store.reset();
        self.crate_system.reset();
    }

    /// Constructs a standalone [`ModuleParseContext`] for direct module INI parser invocation.
    pub fn module_parse_context(&mut self) -> ModuleParseContext<'_> {
        ModuleParseContext {
            name_keys: &mut self.name_keys,
            science_store: &self.science_store,
            upgrade_center: &self.upgrade_center,
            armor_store: &self.armor_store,
            weapon_store: &self.weapon_store,
            fx_list_names: &self.fx_list_names,
            damage_fx_names: &self.damage_fx_names,
            ocl_names: &self.ocl_names,
            particle_system_names: &self.particle_system_names,
            special_power_store: &self.special_power_store,
            crate_system: &self.crate_system,
        }
    }
}

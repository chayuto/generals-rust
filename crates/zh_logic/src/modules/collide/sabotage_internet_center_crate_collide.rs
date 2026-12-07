//! `PKT-234`: `SabotageInternetCenterCrateCollide`
//! (`SabotageInternetCenterCrateCollide.h` / `SabotageInternetCenterCrateCollide.cpp`).

use crate::arena::{FacetMask, ModuleContext, ObjectSlot};
use crate::modules::collide::crate_collide::{
    impl_crate_collide_behavior, parse_crate_collide_data_with, sabotage_goal_matches,
    sabotage_is_valid_to_execute, CrateCollide, CrateCollideData, CrateCollideImpl,
    SabotageVictimType,
};
use crate::modules::module::{BehaviorModule, ModuleData};
use crate::modules::module_factory::ModuleParseContext;
use crate::rules::disabled_types::DisabledType;
use crate::rules::kind_of::KindOfType;
use crate::sim::{RadarEventCall, SimApi, SimView};
use zh_common::ini::{IniError, IniReader};
use zh_common::types::{Bool, NameKeyType, UnsignedInt, FALSE, TRUE};

/// Template configuration parsed for `SabotageInternetCenterCrateCollide`.
#[derive(Debug, Clone, PartialEq)]
pub struct SabotageInternetCenterCrateCollideModuleData {
    pub crate_data: CrateCollideData,
    pub sabotage_frames: UnsignedInt,
}

impl ModuleData for SabotageInternetCenterCrateCollideModuleData {
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn tag_key(&self) -> NameKeyType {
        self.crate_data.tag_key
    }

    fn module_name_key(&self) -> NameKeyType {
        self.crate_data.module_name_key
    }

    fn facet_mask(&self) -> FacetMask {
        FacetMask::COLLIDE
    }
}

pub fn parse_sabotage_internet_center_crate_collide_data(
    ini: &mut IniReader<'_>,
    tag_key: NameKeyType,
    module_name_key: NameKeyType,
    parse_ctx: &mut ModuleParseContext<'_>,
) -> Result<Box<dyn ModuleData>, IniError> {
    let mut sabotage_frames: UnsignedInt = 0;
    let crate_data = parse_crate_collide_data_with(
        ini,
        tag_key,
        module_name_key,
        parse_ctx,
        |field, reader, _ctx| {
            if field.eq_ignore_ascii_case("SabotageDuration") {
                reader.parse_duration_unsigned_int(&mut sabotage_frames)
            } else {
                Err(IniError::UnknownToken)
            }
        },
    )?;
    Ok(Box::new(SabotageInternetCenterCrateCollideModuleData {
        crate_data,
        sabotage_frames,
    }))
}

#[derive(Debug, Clone)]
pub struct SabotageInternetCenterCrateCollide {
    base: CrateCollide,
    sabotage_frames: UnsignedInt,
}

impl SabotageInternetCenterCrateCollide {
    pub fn create(data: &dyn ModuleData, _ctx: ModuleContext) -> Box<dyn BehaviorModule> {
        let typed = data
            .as_any()
            .downcast_ref::<SabotageInternetCenterCrateCollideModuleData>()
            .expect("SabotageInternetCenterCrateCollideModuleData mismatch");
        Box::new(Self {
            base: CrateCollide::new(typed.crate_data.clone()),
            sabotage_frames: typed.sabotage_frames,
        })
    }
}

impl CrateCollideImpl for SabotageInternetCenterCrateCollide {
    fn crate_base(&self) -> &CrateCollide {
        &self.base
    }

    fn crate_base_mut(&mut self) -> &mut CrateCollide {
        &mut self.base
    }

    fn is_valid_to_execute(
        &self,
        sim: &dyn SimView,
        ctx: ModuleContext,
        other: Option<ObjectSlot>,
    ) -> Bool {
        sabotage_is_valid_to_execute(&self.base, sim, ctx, other, |s, slot| {
            s.object_is_kind_of(slot, KindOfType::FsInternetCenter)
        })
    }

    fn execute_crate_behavior(
        &mut self,
        sim: &mut dyn SimApi,
        ctx: ModuleContext,
        other: ObjectSlot,
    ) -> Bool {
        if sabotage_goal_matches(sim, ctx.owner_slot, other) == FALSE {
            return FALSE;
        }
        sim.radar_event(RadarEventCall::Infiltration(other));
        sim.radar_event(RadarEventCall::Eva {
            object: other,
            message: "BUILDINGSABOTAGED",
        });
        self.base
            .do_sabotage_feedback_fx(sim, ctx, other, SabotageVictimType::InternetCenter);

        let until_frame = sim.frame().saturating_add(self.sabotage_frames);
        sim.disable_internet_center_spy_vision(other, until_frame);
        sim.set_disabled_until(other, DisabledType::Hacked, until_frame);

        let contained: Vec<ObjectSlot> = sim
            .world_object_slots()
            .into_iter()
            .filter(|&slot| {
                sim.object(slot)
                    .is_some_and(|o| o.container(|c| sim.object_generation(c)) == Some(other))
            })
            .collect();
        for slot in contained {
            sim.set_disabled_until(slot, DisabledType::Hacked, until_frame);
        }
        TRUE
    }

    fn is_sabotage_building_crate_collide(&self) -> Bool {
        TRUE
    }
}

impl_crate_collide_behavior!(SabotageInternetCenterCrateCollide);

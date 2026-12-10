//! Declares and implements `CoreView` / `CoreApi`, the part of `SimView` / `SimApi` that
//! reads the frame, the rules, the object arena and the terrain, and draws from the
//! random streams.

use super::{ClientSink, ObjectRecord, RulesRegistry, SimContext};
use crate::ai::seams::SharedAiSeams;
use crate::arena::ObjectSlot;
use crate::object::thing::ThingTerrainAccess;
use zh_common::math::{Coord3D, Region3D};
use zh_common::math::geometry::GeometryInfo;
use zh_common::types::{Bool, Int, ObjectId, Real, UnsignedInt};

/// The `SimView` queries about the frame, the rules, the object arena, the terrain and the random streams.
pub trait CoreView {
    /// `GameLogic::getDrawIconUI`.
    fn draw_icon_ui(&self) -> Bool;
    /// `TerrainLogic::getExtent`.
    fn terrain_extent(&self) -> Region3D;
    fn frame(&self) -> UnsignedInt;
    /// `GameLogic::getFrameObjectsChangedTriggerAreas`, which an area guard asks.
    fn frame_objects_changed_trigger_areas(&self) -> UnsignedInt;
    /// Whether the port's own file is being written, or loaded to play on as it was saved
    /// ([`SimWorld::port_save`], [`SimWorld::exact_load`]).
    fn exact_xfer(&self) -> bool;
    fn rules(&self) -> &RulesRegistry;
    fn find_object(&self, id: ObjectId) -> Option<ObjectSlot>;
    fn object(&self, slot: ObjectSlot) -> Option<&ObjectRecord>;
    fn terrain(&self) -> &dyn ThingTerrainAccess;
    fn world_object_slots(&self) -> Vec<ObjectSlot>;
    fn slow_death_scale(&self) -> Real;
    fn hulk_max_lifetime_override(&self) -> Int;
    /// `Object::getDrawable() != nullptr`: drawables are bound after `onObjectCreated`.
    fn object_has_drawable(&self, owner: ObjectSlot) -> Bool;
    /// Whether `ThingFactory::findTemplate` knows the name.
    fn thing_template_exists(&self, name: &str) -> Bool;
    /// The AI seams, for [`crate::ai::seams::ai_seams`].
    fn shared_ai_seams(&self) -> SharedAiSeams;
    /// The generation of a live slot, for the debug checks of kept slots
    /// ([`crate::arena::HeldGeneration`]).
    fn object_generation(&self, slot: ObjectSlot) -> Option<u32>;
}

/// The `SimApi` calls about the frame, the rules, the object arena, the terrain and the random streams.
pub trait CoreApi {
    /// `GeometryInfo::makeRandomOffsetWithinFootprint` on the logic stream.
    fn random_offset_within_footprint(&mut self, geometry: &GeometryInfo, offset: &mut Coord3D);
    #[cfg_attr(feature = "call-sites", track_caller)]
    fn rng_logic_int(&mut self, lo: Int, hi: Int) -> Int;
    #[cfg_attr(feature = "call-sites", track_caller)]
    fn rng_logic_real(&mut self, lo: Real, hi: Real) -> Real;
    fn object_mut(&mut self, slot: ObjectSlot) -> Option<&mut ObjectRecord>;
    /// `GameClientRandomValueReal`.
    fn rng_client_real(&mut self, lo: Real, hi: Real) -> Real;
    fn client(&mut self) -> &mut dyn ClientSink;
    /// `GameClientRandomValue`.
    fn rng_client_int(&mut self, lo: Int, hi: Int) -> Int;
}

impl CoreView for SimContext {
    fn draw_icon_ui(&self) -> Bool {
        self.world.draw_icon_ui
    }
    fn terrain_extent(&self) -> Region3D {
        *self.world.partition.world_extents()
    }
    fn frame(&self) -> UnsignedInt {
        self.world.frame
    }
    fn frame_objects_changed_trigger_areas(&self) -> UnsignedInt {
        self.world.trigger_areas_changed_frame
    }
    fn exact_xfer(&self) -> bool {
        self.world.port_save || self.world.exact_load
    }
    fn rules(&self) -> &RulesRegistry {
        &self.rules
    }
    fn find_object(&self, id: ObjectId) -> Option<ObjectSlot> {
        self.world.objects.slot_by_id(id)
    }
    fn object(&self, slot: ObjectSlot) -> Option<&ObjectRecord> {
        self.world.objects.get(slot)
    }
    fn terrain(&self) -> &dyn ThingTerrainAccess {
        self.terrain.as_ref()
    }
    fn world_object_slots(&self) -> Vec<ObjectSlot> {
        self.world.objects.world_iter().collect()
    }
    fn slow_death_scale(&self) -> Real {
        self.world.slow_death_scale
    }
    fn hulk_max_lifetime_override(&self) -> Int {
        self.world.hulk_max_lifetime_override
    }
    fn object_has_drawable(&self, owner: ObjectSlot) -> Bool {
        Bool::from(self.world.objects.is_in_world_list(owner))
    }
    fn thing_template_exists(&self, name: &str) -> Bool {
        Bool::from(self.rules.thing_factory.find_template_id(name).is_some())
    }
    fn shared_ai_seams(&self) -> SharedAiSeams {
        self.ai_seams.clone()
    }
    fn object_generation(&self, slot: ObjectSlot) -> Option<u32> {
        self.world.objects.generation(slot)
    }
}

impl ObjectRecord {
    /// `Object::getContainedBy`: `contained_by`, which debug builds check against
    /// `generation`, the generation a slot has now ([`CoreView::object_generation`]).
    #[inline]
    #[track_caller]
    pub fn container(
        &self,
        generation: impl FnOnce(ObjectSlot) -> Option<u32>,
    ) -> Option<ObjectSlot> {
        let container = self.contained_by?;
        self.contained_by_generation
            .assert_current(container, || generation(container), "contained_by");
        Some(container)
    }
}

/// `Object::getContainedBy` of `slot`'s object, checked in debug builds
/// ([`ObjectRecord::container`]).
#[inline]
#[track_caller]
pub fn container_of<S: CoreView + ?Sized>(sim: &S, slot: ObjectSlot) -> Option<ObjectSlot> {
    sim.object(slot)?.container(|c| sim.object_generation(c))
}

impl CoreApi for SimContext {
    fn random_offset_within_footprint(&mut self, geometry: &GeometryInfo, offset: &mut Coord3D) {
        geometry.make_random_offset_within_footprint(offset, &mut self.world.rng);
    }
    #[cfg_attr(feature = "call-sites", track_caller)]
    fn rng_logic_int(&mut self, lo: Int, hi: Int) -> Int {
        self.world.rng.get_game_logic_random_value(lo, hi)
    }
    #[cfg_attr(feature = "call-sites", track_caller)]
    fn rng_logic_real(&mut self, lo: Real, hi: Real) -> Real {
        self.world.rng.get_game_logic_random_value_real(lo, hi)
    }
    fn object_mut(&mut self, slot: ObjectSlot) -> Option<&mut ObjectRecord> {
        self.world.objects.get_mut(slot)
    }
    fn rng_client_real(&mut self, lo: Real, hi: Real) -> Real {
        self.world.rng.get_game_client_random_value_real(lo, hi)
    }
    fn client(&mut self) -> &mut dyn ClientSink {
        self.client.as_mut()
    }
    fn rng_client_int(&mut self, lo: Int, hi: Int) -> Int {
        self.world.rng.get_game_client_random_value(lo, hi)
    }
}

use super::*;
use zh_common::math::geometry::GeometryType;
use zh_common::math::Region3D;

#[test]
fn find_position_around_ignores_dirty_objects_after_partition_update() {
    let mut sim = SimContext::new();
    sim.init_partition(
        20.0,
        Region3D {
            lo: Coord3D::new(0.0, 0.0, 0.0),
            hi: Coord3D::new(200.0, 200.0, 100.0),
        },
    );
    let center_a = Coord3D::new(50.0, 50.0, 0.0);
    let center_b = Coord3D::new(100.0, 100.0, 0.0);
    let opts = FindPositionOptions {
        flags: FPF_NONE,
        min_radius: 0.0,
        max_radius: 0.0,
        start_angle: Some(0.0),
        ..FindPositionOptions::default()
    };
    let geom = GeometryInfo::new(GeometryType::Sphere, TRUE, 10.0, 10.0, 10.0);

    // Before `update_partition()` has ever run, the synthetic fallback detects objects.
    let early = sim.spawn_object_with_status(
        ThingTemplateId(1),
        TeamId(1),
        center_a,
        0.0,
        ObjectStatusMaskType::new(),
    );
    LifecycleApi::set_geometry_info(&mut sim, early, &geom);
    assert!(!sim.world.partition.updated_since_last_reset());
    assert_eq!(sim.find_position_around(&center_a, &opts), None);

    // Once `update_partition()` runs, newly spawned dirty objects are ignored until updated.
    sim.update_partition();
    assert!(sim.world.partition.updated_since_last_reset());
    let late = sim.spawn_object_with_status(
        ThingTemplateId(1),
        TeamId(1),
        center_b,
        0.0,
        ObjectStatusMaskType::new(),
    );
    LifecycleApi::set_geometry_info(&mut sim, late, &geom);
    assert_eq!(sim.find_position_around(&center_b, &opts), Some(center_b));

    sim.update_partition();
    assert_eq!(sim.find_position_around(&center_b, &opts), None);
}

/// `PartitionManager::tryPosition` (PartitionManager.cpp:3862) has no `isDestroyed` test:
/// an object waiting in the destroy list still blocks a spot. A dying vehicle's hulk
/// that is already marked destroyed made a salvage crate land on its own spot.
#[test]
fn find_position_around_is_blocked_by_destroyed_object() {
    let mut sim = SimContext::new();
    sim.init_partition(
        20.0,
        Region3D {
            lo: Coord3D::new(0.0, 0.0, 0.0),
            hi: Coord3D::new(200.0, 200.0, 100.0),
        },
    );
    let center = Coord3D::new(100.0, 100.0, 0.0);
    let opts = FindPositionOptions {
        flags: FPF_NONE,
        min_radius: 0.0,
        max_radius: 0.0,
        start_angle: Some(0.0),
        ..FindPositionOptions::default()
    };
    let geom = GeometryInfo::new(GeometryType::Sphere, TRUE, 10.0, 10.0, 10.0);
    let mut status = ObjectStatusMaskType::new();
    status.set(ObjectStatusType::Destroyed.as_i32(), 1);
    let hulk =
        sim.spawn_object_with_status(ThingTemplateId(1), TeamId(1), center, 0.0, status);
    LifecycleApi::set_geometry_info(&mut sim, hulk, &geom);
    sim.update_partition();
    assert!(sim.world.objects.get(hulk).is_some_and(ObjectRecord::is_destroyed));
    assert_eq!(sim.find_position_around(&center, &opts), None);
}

/// `PartitionManager::tryPosition` has no test for containment: a rider still in the
/// partition (a parachute's, `ParachuteContain::isEnclosingContainerFor` is FALSE)
/// blocks the spot, as a tank dropped by a parachute blocks a salvage crate in
/// generated game g1_015. An enclosed rider left the partition and does not.
#[test]
fn find_position_around_is_blocked_by_a_rider_still_in_the_partition() {
    for (registered, want_blocked) in [(TRUE, true), (FALSE, false)] {
        let mut sim = SimContext::new();
        sim.init_partition(
            20.0,
            Region3D {
                lo: Coord3D::new(0.0, 0.0, 0.0),
                hi: Coord3D::new(200.0, 200.0, 100.0),
            },
        );
        let center = Coord3D::new(100.0, 100.0, 0.0);
        let opts = FindPositionOptions {
            flags: FPF_NONE,
            min_radius: 0.0,
            max_radius: 0.0,
            start_angle: Some(0.0),
            ..FindPositionOptions::default()
        };
        let geom = GeometryInfo::new(GeometryType::Sphere, TRUE, 10.0, 10.0, 10.0);
        let status = ObjectStatusMaskType::new();
        let chute = sim.spawn_object_with_status(
            ThingTemplateId(1),
            TeamId(1),
            Coord3D::new(10.0, 10.0, 0.0),
            0.0,
            status.clone(),
        );
        let rider =
            sim.spawn_object_with_status(ThingTemplateId(1), TeamId(1), center, 0.0, status);
        LifecycleApi::set_geometry_info(&mut sim, rider, &geom);
        ContainApi::set_contained_by(&mut sim, rider, Some(chute));
        PartitionApi::set_in_partition(&mut sim, rider, registered);
        sim.update_partition();
        assert_eq!(
            sim.find_position_around(&center, &opts).is_none(),
            want_blocked,
            "rider in the partition: {registered}"
        );
    }
}

/// Debug builds panic on a kept slot whose object is gone and whose slot holds another object
/// (`arena::HeldGeneration`); a release build pays nothing and does not check.
#[cfg(debug_assertions)]
mod stale_slots {
    use super::*;

    fn two_objects(sim: &mut SimContext) -> (ObjectSlot, ObjectSlot) {
        let status = ObjectStatusMaskType::new();
        let at = Coord3D::new(10.0, 10.0, 0.0);
        let a =
            sim.spawn_object_with_status(ThingTemplateId(1), TeamId(1), at, 0.0, status.clone());
        let b = sim.spawn_object_with_status(ThingTemplateId(1), TeamId(1), at, 0.0, status);
        (a, b)
    }

    /// Frees `slot` without the destroy path and puts a new object in it.
    fn reuse(sim: &mut SimContext, slot: ObjectSlot) {
        let _ = sim.world.objects.despawn(slot);
        let (again, _) = two_objects(sim);
        assert_eq!(again, slot, "the arena reuses the freed slot");
    }

    #[test]
    fn a_current_container_passes() {
        let mut sim = SimContext::new();
        let (container, rider) = two_objects(&mut sim);
        ContainApi::set_contained_by(&mut sim, rider, Some(container));
        assert_eq!(container_of(&sim, rider), Some(container));
    }

    #[test]
    #[should_panic(expected = "stale ObjectSlot")]
    fn a_reused_container_slot_panics() {
        let mut sim = SimContext::new();
        let (container, rider) = two_objects(&mut sim);
        ContainApi::set_contained_by(&mut sim, rider, Some(container));
        reuse(&mut sim, container);
        let _ = container_of(&sim, rider);
    }

    #[test]
    #[should_panic(expected = "stale ObjectSlot")]
    fn a_reused_team_member_slot_panics() {
        let mut sim = SimContext::new();
        let (member, _) = two_objects(&mut sim);
        sim.world.team_member_prepend(TeamId(7), member);
        assert_eq!(sim.world.team_member_list(&TeamId(7)), Some(&vec![member]));
        reuse(&mut sim, member);
        let _ = sim.world.team_member_list(&TeamId(7));
    }
}

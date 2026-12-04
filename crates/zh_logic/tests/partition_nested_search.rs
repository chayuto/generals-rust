//! `PartitionManager::getClosestObjects`
//! (`vendor/GeneralsX/GeneralsMD/Code/GameEngine/Source/GameLogic/Object/PartitionManager.cpp`)
//! marks each object it reaches with `static Int theIterFlag` and reads the counter
//! again for every object. A search that runs inside another's filter raises the
//! counter, so the outer search then skips every object the inner one reached. That
//! happens in play: `AI::findClosestEnemy` for a terrorist (a contact weapon) next to
//! a structure checks the range with `iteratePotentialCollisions`. Without it, game
//! `g1_189` hunted the tank next to the terrorist where the reference, never seeing
//! it, chose a listening outpost farther off.

use zh_common::math::geometry::{GeometryInfo, GeometryType};
use zh_common::math::{Coord3D, Region3D};
use zh_common::types::ObjectId;
use zh_logic::spatial::partition_grid::{PartitionGrid, PartitionObject};
use zh_logic::spatial::partition_query::{DistanceCalculationType, IterOrderType, QueryCenter};

fn object(id: i32, x: f32, y: f32) -> PartitionObject {
    PartitionObject {
        id: ObjectId(id),
        pos: Coord3D { x, y, z: 0.0 },
        angle: 0.0,
        geometry: GeometryInfo::new(GeometryType::Sphere, 0, 0.0, 5.0, 5.0),
        is_immobile: 0,
        build_cost: 0,
    }
}

fn search(
    grid: &PartitionGrid,
    objects: &[PartitionObject],
    at: (f32, f32),
    range: f32,
    filter: &mut dyn FnMut(ObjectId) -> bool,
) -> Vec<i32> {
    let lookup = |id: ObjectId| objects.iter().find(|o| o.id == id).cloned();
    grid.iterate_objects_in_range(
        QueryCenter::Position(Coord3D {
            x: at.0,
            y: at.1,
            z: 0.0,
        }),
        range,
        DistanceCalculationType::FromCenter2d,
        IterOrderType::SortedNearToFar,
        &lookup,
        filter,
    )
    .into_iter()
    .map(|(id, _)| id.0)
    .collect()
}

#[test]
fn a_search_inside_a_filter_hides_what_it_reached() {
    let extent = Region3D {
        lo: Coord3D {
            x: 0.0,
            y: 0.0,
            z: 0.0,
        },
        hi: Coord3D {
            x: 1000.0,
            y: 1000.0,
            z: 100.0,
        },
    };
    let mut grid = PartitionGrid::new(40.0, extent);
    // 1 sits on the searcher; 2 and 3 are near it; 4 is far away.
    let objects = vec![
        object(1, 100.0, 100.0),
        object(2, 130.0, 100.0),
        object(3, 100.0, 140.0),
        object(4, 700.0, 700.0),
    ];
    for o in &objects {
        grid.register(o.id);
    }
    grid.update(&|id| objects.iter().find(|o| o.id == id).cloned());

    let mut plain = |_| true;
    assert_eq!(
        search(&grid, &objects, (100.0, 100.0), 2000.0, &mut plain),
        vec![1, 2, 3, 4]
    );

    // The filter of object 1 searches around the searcher itself, as the contact
    // weapon's collision check does: the outer search no longer sees 2 and 3.
    let mut nested = |id: ObjectId| {
        if id.0 == 1 {
            let mut all = |_| true;
            search(&grid, &objects, (100.0, 100.0), 60.0, &mut all);
        }
        true
    };
    assert_eq!(
        search(&grid, &objects, (100.0, 100.0), 2000.0, &mut nested),
        vec![1, 4]
    );

    // The next search starts afresh.
    assert_eq!(
        search(&grid, &objects, (100.0, 100.0), 2000.0, &mut plain),
        vec![1, 2, 3, 4]
    );
}

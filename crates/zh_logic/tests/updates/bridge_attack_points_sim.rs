//! `TerrainLogic::getBridgeAttackPoints`: a bridge is aimed at two points, half the deck
//! width in from each end (`Weapon::getAbleToAttack...`, `AIUpdateInterface`'s attack
//! path and the weapon's aim all ask). A game answers them from the bridge record; only a
//! world with no record falls back to the seams, whose default is the object's position
//! twice. No vector holds this; the deck is written below.

use zh_common::math::Coord3D;
use zh_common::types::ObjectId;
use zh_logic::ai::seams::bridge_attack_points;
use zh_logic::sim::{prelude::*, SimContext};
use zh_logic::terrain::{Bridge, BridgeGeometry, TerrainLogic};

fn world() -> SimContext {
    let mut sim = SimContext::new();
    sim.terrain = Box::new(TerrainLogic::new());
    // A deck at height 30 from x 40 to x 160, 30 wide.
    let corner = |x, y| Coord3D::new(x, y, 30.0);
    let geometry = BridgeGeometry::from_corners(
        corner(40.0, 55.0),
        corner(160.0, 55.0),
        corner(40.0, 70.0),
        corner(40.0, 40.0),
        corner(160.0, 70.0),
        corner(160.0, 40.0),
    );
    sim.add_bridge_to_logic(Bridge::new(geometry, "road", ObjectId(7)));
    sim
}

#[test]
fn a_bridge_is_aimed_at_a_half_width_in_from_each_end() {
    let sim = world();
    let at = Coord3D::new(100.0, 55.0, 30.0);
    let [first, second] = bridge_attack_points(&sim, ObjectId(7), &at);
    assert_eq!((first.x, first.y, first.z), (55.0, 55.0, 30.0));
    assert_eq!((second.x, second.y, second.z), (145.0, 55.0, 30.0));
}

#[test]
fn an_object_that_is_no_bridge_is_aimed_at_where_it_stands_twice() {
    let sim = world();
    assert!(sim.bridge_attack_points_of(ObjectId(8)).is_none());
    let at = Coord3D::new(100.0, 55.0, 30.0);
    let [first, second] = bridge_attack_points(&sim, ObjectId(8), &at);
    assert_eq!((first.x, first.y), (100.0, 55.0));
    assert_eq!((second.x, second.y), (100.0, 55.0));
}

//! An object's shroud status from its cells (`PartitionData::getShroudedStatus`,
//! vendor/GeneralsX `PartitionManager.cpp:1610`).
//!
//! An object is clear only when none of its cells is fogged or shrouded; with some cells
//! clear and others not it is `OBJECTSHROUD_PARTIAL_CLEAR`, which
//! `PartitionFilterFreeOfFog` does not let through. A computer Spectre gunship's targeting
//! (filtered free of fog) passed over a partly seen airfield in stock and shot at it in the
//! port (g1_147 frame 17145).

use zh_logic::sim::ObjectShroud;
use zh_logic::spatial::partition_shroud::CellShroudStatus::{Clear, Fogged, Shrouded};

#[test]
fn object_shroud_follows_the_reference_counts() {
    assert_eq!(ObjectShroud::from_cells(&[]), Some(ObjectShroud::Shrouded));
    assert_eq!(
        ObjectShroud::from_cells(&[Shrouded, Shrouded]),
        Some(ObjectShroud::Shrouded)
    );
    assert_eq!(
        ObjectShroud::from_cells(&[Clear, Clear]),
        Some(ObjectShroud::Clear)
    );
    assert_eq!(
        ObjectShroud::from_cells(&[Clear, Fogged]),
        Some(ObjectShroud::PartialClear)
    );
    assert_eq!(
        ObjectShroud::from_cells(&[Shrouded, Clear]),
        Some(ObjectShroud::PartialClear)
    );
    // Fogged (or fogged and shrouded): the object's kind decides.
    assert_eq!(ObjectShroud::from_cells(&[Fogged, Shrouded]), None);
    assert_eq!(ObjectShroud::from_cells(&[Fogged]), None);
}

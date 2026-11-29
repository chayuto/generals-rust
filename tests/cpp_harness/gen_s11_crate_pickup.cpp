// SPDX-License-Identifier: GPL-3.0-or-later
// Golden trace vectors for `AIPickUpCrateState` in the attack-move sub machine:
// the movement trace of gen_s10_movement_states.cpp, all attack moves, with
// money crates about and units told of them at random.
//
//   python3 scripts/build_oracle.py tests/cpp_harness/gen_s11_crate_pickup.cpp -o /tmp/gen
//   /tmp/gen docs/golden_vectors/S11_CratePickup.json
//
// oracle-wrap: GeneralsMD/Code/GameEngine/libz_gameengine.a AIUpdate.cpp.o __ZN17AIUpdateInterface10doPathfindEP25PathfindServicesInterface
// oracle-wrap: GeneralsMD/Code/GameEngine/libz_gameengine.a AIPathfind.cpp.o __ZN10Pathfinder19getMoveAwayFromPathEP6ObjectS1_P4PathS1_S3_
// oracle-wrap: GeneralsMD/Code/GameEngine/libz_gameengine.a PartitionManager.cpp.o __ZN16PartitionManager26getGroundOrStructureHeightEff
// oracle-wrap: GeneralsMD/Code/GameEngine/libz_gameengine.a AIUpdate.cpp.o __ZN17AIUpdateInterface17getNextMoodTargetEbb
//
// Not covered: the pickup state of the hunt and guard machines (held only by
// the whole-replay comparison), loading a save.
#define S10_CRATE 1
#include "gen_s10_movement_states.cpp"

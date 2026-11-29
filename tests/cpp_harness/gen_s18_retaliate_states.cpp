// Golden trace vectors for the guard retaliation (`AIGuardRetaliate` and
// `AIGuardRetaliateState`): the guard trace of gen_s18_guard_states.cpp with
// mostly `aiGuardRetaliate` orders against enemies (now and then a friend), from
// the unit's own position or another, some given again while one is under way,
// among other guard orders, and with a building of each side in some scenes. The
// AI save bytes and checksum of each unit hold the retaliation machine.
//
//   python3 scripts/build_oracle.py tests/cpp_harness/gen_s18_retaliate_states.cpp -o /tmp/gen
//   /tmp/gen docs/golden_vectors/S18_RetaliateStates.json
//
// oracle-wrap: GeneralsMD/Code/GameEngine/libz_gameengine.a AIUpdate.cpp.o __ZN17AIUpdateInterface10doPathfindEP25PathfindServicesInterface
// oracle-wrap: GeneralsMD/Code/GameEngine/libz_gameengine.a AIPathfind.cpp.o __ZN10Pathfinder19getMoveAwayFromPathEP6ObjectS1_P4PathS1_S3_
// oracle-wrap: GeneralsMD/Code/GameEngine/libz_gameengine.a PartitionManager.cpp.o __ZN16PartitionManager26getGroundOrStructureHeightEff
// oracle-wrap: GeneralsMD/Code/GameEngine/libz_gameengine.a AIUpdate.cpp.o __ZN17AIUpdateInterface17getNextMoodTargetEbb
//
// Not covered: retaliators that enter or hijack, crates, a retaliator that has
// lost its nemesis before the first state (only a loaded game does), aircraft
// that run out of ammunition, the body's own retaliation call, loading a save.
#define S14_HUNT 1
#define S18_GUARD 1
#define S18_RETAL 1
#include "gen_s14_attack_states.cpp"

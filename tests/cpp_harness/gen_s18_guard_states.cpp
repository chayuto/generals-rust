// Golden trace vectors for the guard states (AI plan slice S18, `AIGuard`): the
// attack-state trace of gen_s14_attack_states.cpp with orders to guard a
// position, an object or an area in each guard mode, over the common team
// targets and difficulties of the hunt trace, and with the frame objects last
// changed trigger areas set by the harness.
//
//   python3 scripts/build_oracle.py tests/cpp_harness/gen_s18_guard_states.cpp -o /tmp/gen
//   /tmp/gen docs/golden_vectors/S18_GuardStates.json
//
// oracle-wrap: GeneralsMD/Code/GameEngine/libz_gameengine.a AIUpdate.cpp.o __ZN17AIUpdateInterface10doPathfindEP25PathfindServicesInterface
// oracle-wrap: GeneralsMD/Code/GameEngine/libz_gameengine.a AIPathfind.cpp.o __ZN10Pathfinder19getMoveAwayFromPathEP6ObjectS1_P4PathS1_S3_
// oracle-wrap: GeneralsMD/Code/GameEngine/libz_gameengine.a PartitionManager.cpp.o __ZN16PartitionManager26getGroundOrStructureHeightEff
// oracle-wrap: GeneralsMD/Code/GameEngine/libz_gameengine.a AIUpdate.cpp.o __ZN17AIUpdateInterface17getNextMoodTargetEbb
//
// Not covered: the attack-aggressor state (the ambush scenes do not reach it),
// guards that enter or hijack, crates, the tunnel network guard,
// guard retaliation, trigger area tracking itself, loading a save.
#define S14_HUNT 1
#define S18_GUARD 1
#include "gen_s14_attack_states.cpp"

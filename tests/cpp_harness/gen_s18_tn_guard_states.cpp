// Golden trace vectors for the tunnel network guard (`AITNGuard` and
// `AITunnelNetworkGuardState`): the guard trace of gen_s18_guard_states.cpp with
// one or two tunnels a side, orders to guard the tunnel network, units that
// attack the tunnels, and after every frame each player's tunnel tracker and the
// container of every unit. The AI save bytes and checksum of each unit hold the
// guard machine.
//
//   python3 scripts/build_oracle.py tests/cpp_harness/gen_s18_tn_guard_states.cpp -o /tmp/gen
//   /tmp/gen docs/golden_vectors/S18_TnGuardStates.json
//
// oracle-wrap: GeneralsMD/Code/GameEngine/libz_gameengine.a AIUpdate.cpp.o __ZN17AIUpdateInterface10doPathfindEP25PathfindServicesInterface
// oracle-wrap: GeneralsMD/Code/GameEngine/libz_gameengine.a AIPathfind.cpp.o __ZN10Pathfinder19getMoveAwayFromPathEP6ObjectS1_P4PathS1_S3_
// oracle-wrap: GeneralsMD/Code/GameEngine/libz_gameengine.a PartitionManager.cpp.o __ZN16PartitionManager26getGroundOrStructureHeightEff
// oracle-wrap: GeneralsMD/Code/GameEngine/libz_gameengine.a AIUpdate.cpp.o __ZN17AIUpdateInterface17getNextMoodTargetEbb
//
// The unit templates see (`ShroudClearingRange`) and take one transport slot,
// without which nothing enters a tunnel.
//
// Not covered: crates, loading a save, caves, the team save of a stored target.
#define S14_HUNT 1
#define S18_GUARD 1
#define S18_TUNNEL 1
#include "gen_s14_attack_states.cpp"

// Golden trace vectors for the hunt, attack area and attack squad states (AI plan
// slice S14, third part): the attack-state trace of gen_s14_attack_states.cpp
// with hunt, attack-area and attack-team orders, team common targets, players
// whose units should hunt, every difficulty of the computer player and each
// team's common target after every frame.
//
//   python3 scripts/build_oracle.py tests/cpp_harness/gen_s14_hunt_states.cpp -o /tmp/gen
//   /tmp/gen docs/golden_vectors/S14_HuntStates.json
//
// oracle-wrap: GeneralsMD/Code/GameEngine/libz_gameengine.a AIUpdate.cpp.o __ZN17AIUpdateInterface10doPathfindEP25PathfindServicesInterface
// oracle-wrap: GeneralsMD/Code/GameEngine/libz_gameengine.a AIPathfind.cpp.o __ZN10Pathfinder19getMoveAwayFromPathEP6ObjectS1_P4PathS1_S3_
// oracle-wrap: GeneralsMD/Code/GameEngine/libz_gameengine.a PartitionManager.cpp.o __ZN16PartitionManager26getGroundOrStructureHeightEff
// oracle-wrap: GeneralsMD/Code/GameEngine/libz_gameengine.a AIUpdate.cpp.o __ZN17AIUpdateInterface17getNextMoodTargetEbb
//
// Not covered: attack priority sets, crates, a global difficulty other than
// normal, `ChooseVictimAlwaysUsesNormal`, turrets, garrisons, loading a save.
#define S14_HUNT 1
#include "gen_s14_attack_states.cpp"
